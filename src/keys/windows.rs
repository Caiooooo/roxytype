//! Windows 后端：Raw Input + 隐藏消息窗口。
//!
//! 与 BongoCat 的 `windows.rs` 同一思路：
//! 1. 在工作线程里注册一个永不显示的窗口；
//! 2. 用 `RIDEV_INPUTSINK` 注册键盘设备，窗口不在前台也能收到 `WM_INPUT`；
//! 3. 从 Raw Input 包里的扫描码/虚拟键码算出按键，只上报边沿。

use std::cell::RefCell;
use std::ffi::c_void;
use std::mem::size_of;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};

use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::{
    GetRawInputData, HRAWINPUT, RAWINPUTDEVICE, RAWINPUTHEADER, RID_INPUT, RIDEV_INPUTSINK,
    RegisterRawInputDevices,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, HMENU, MSG, RegisterClassW,
    TranslateMessage, WINDOW_EX_STYLE, WINDOW_STYLE, WM_INPUT, WNDCLASSW,
};
use windows::core::{PCWSTR, w};

use super::{Edge, Emitter, Key, KeyEvent, NamedKey, Status};

/// 扩展键前缀：0xE0 / 0xE1。
const RI_KEY_BREAK: u16 = 0x0001;
const RI_KEY_E0: u16 = 0x0002;
const RI_KEY_E1: u16 = 0x0004;

/// `RAWINPUTHEADER::dwType` 的键盘取值。
const RIM_TYPEKEYBOARD: u32 = 1;

const CLASS_NAME: PCWSTR = w!("RoxyGlobalKeyListener");

thread_local! {
    /// 只在创建窗口的线程上访问，窗口回调也在同一线程执行。
    static CAPTURE: RefCell<Option<Emitter>> = const { RefCell::new(None) };
}

struct KeyPacket {
    make_code: u16,
    flags: u16,
    virtual_key: u16,
}

pub(super) fn run(
    sender: Sender<KeyEvent>,
    status: Arc<Mutex<Status>>,
    wake: Box<dyn Fn() + Send>,
) -> Result<(), &'static str> {
    let module = unsafe { GetModuleHandleW(PCWSTR::null()) }.map_err(|_| "无法获取当前模块句柄")?;
    let instance = HINSTANCE(module.0);

    let class = WNDCLASSW {
        lpfnWndProc: Some(window_proc),
        hInstance: instance,
        lpszClassName: CLASS_NAME,
        ..Default::default()
    };
    if unsafe { RegisterClassW(&class) } == 0 {
        return Err("无法注册监听窗口类");
    }

    let window = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            CLASS_NAME,
            w!("Roxy Global Key Listener"),
            WINDOW_STYLE::default(),
            0,
            0,
            0,
            0,
            HWND::default(),
            HMENU::default(),
            instance,
            None,
        )
    }
    .map_err(|_| "无法创建监听窗口")?;

    // 键盘使用页 0x01、用法 0x06；INPUTSINK 让窗口不在前台也收得到输入。
    let devices = [RAWINPUTDEVICE {
        usUsagePage: 0x01,
        usUsage: 0x06,
        dwFlags: RIDEV_INPUTSINK,
        hwndTarget: window,
    }];
    unsafe { RegisterRawInputDevices(&devices, size_of::<RAWINPUTDEVICE>() as u32) }
        .map_err(|_| "无法注册 Raw Input 键盘设备")?;

    CAPTURE.with(|slot| *slot.borrow_mut() = Some(Emitter::new(sender, wake)));
    *super::lock(&status) = Status::Running;

    // 只处理本线程创建的这个窗口的消息；进程退出时线程随之终止。
    let mut message = MSG::default();
    loop {
        let result = unsafe { GetMessageW(&mut message, HWND::default(), 0, 0) };
        if result.0 <= 0 {
            break;
        }
        unsafe {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }

    CAPTURE.with(|slot| slot.borrow_mut().take());
    Ok(())
}

unsafe extern "system" fn window_proc(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if message == WM_INPUT {
        if let Some(packet) = unsafe { read_key_packet(HRAWINPUT(lparam.0 as *mut c_void)) } {
            CAPTURE.with(|slot| {
                if let Some(emitter) = slot.borrow_mut().as_mut() {
                    let edge = if packet.flags & RI_KEY_BREAK == 0 {
                        Edge::Down
                    } else {
                        Edge::Up
                    };
                    if let Some(key) = key_from(&packet) {
                        emitter.emit(key, edge);
                    }
                }
            });
        }
        // 文档要求处理完 WM_INPUT 后交给 DefWindowProc 做清理。
        return unsafe { DefWindowProcW(window, message, wparam, lparam) };
    }

    unsafe { DefWindowProcW(window, message, wparam, lparam) }
}

/// 从 Raw Input 包头 + 键盘包体里取出原始字段。
///
/// 按字节解码而不是直接 cast，避免依赖结构体的对齐和填充。
unsafe fn read_key_packet(raw: HRAWINPUT) -> Option<KeyPacket> {
    let header = size_of::<RAWINPUTHEADER>() as u32;
    let mut size = 0_u32;
    let queried = unsafe { GetRawInputData(raw, RID_INPUT, None, &mut size, header) };
    if queried == u32::MAX || size < header {
        return None;
    }

    let words = (size as usize).div_ceil(size_of::<usize>());
    let mut storage = vec![0_usize; words];
    let read = unsafe {
        GetRawInputData(
            raw,
            RID_INPUT,
            Some(storage.as_mut_ptr().cast()),
            &mut size,
            header,
        )
    };
    if read == u32::MAX || read < header {
        return None;
    }

    let bytes = unsafe { std::slice::from_raw_parts(storage.as_ptr().cast::<u8>(), read as usize) };
    decode_key_packet(bytes, header as usize)
}

fn decode_key_packet(bytes: &[u8], header: usize) -> Option<KeyPacket> {
    let kind = u32::from_le_bytes(bytes.get(0..4)?.try_into().ok()?);
    if kind != RIM_TYPEKEYBOARD {
        return None;
    }
    // RAWINPUTHEADER + RAWKEYBOARD 的前 8 字节足够取到三个字段。
    let body = bytes.get(header..header.checked_add(8)?)?;
    Some(KeyPacket {
        make_code: u16::from_le_bytes(body[0..2].try_into().ok()?),
        flags: u16::from_le_bytes(body[2..4].try_into().ok()?),
        virtual_key: u16::from_le_bytes(body[6..8].try_into().ok()?),
    })
}

/// 修饰键在 Raw Input 里只带通用虚拟键码（Shift/Ctrl/Alt），
/// 必须结合扫描码和扩展位才能分清左右。
fn normalize_virtual_key(packet: &KeyPacket) -> u32 {
    match (packet.make_code, packet.flags & RI_KEY_E0 != 0) {
        (0x2A, _) => 0xA0,
        (0x36, _) => 0xA1,
        (0x1D, false) => 0xA2,
        (0x1D, true) => 0xA3,
        (0x38, false) => 0xA4,
        (0x38, true) => 0xA5,
        _ => u32::from(packet.virtual_key),
    }
}

fn key_from(packet: &KeyPacket) -> Option<Key> {
    // Pause/Break 是唯一使用 E1 前缀的键，扫描码无法走通用表。
    if packet.flags & RI_KEY_E1 != 0 {
        return Some(Key::Named(NamedKey::Pause));
    }
    let virtual_key = normalize_virtual_key(packet);
    let named = |key| Some(Key::Named(key));
    match virtual_key {
        0x41..=0x5A => Some(Key::Char(char::from(b'a' + (virtual_key as u8 - 0x41)))),
        0x30..=0x39 => Some(Key::Char(char::from(b'0' + (virtual_key as u8 - 0x30)))),
        0x60..=0x69 => named(NamedKey::Numpad((virtual_key - 0x60) as u8)),
        0x70..=0x87 => named(NamedKey::Function((virtual_key - 0x6F) as u8)),
        0xBA => Some(Key::Char(';')),
        0xBB => Some(Key::Char('=')),
        0xBC => Some(Key::Char(',')),
        0xBD => Some(Key::Char('-')),
        0xBE => Some(Key::Char('.')),
        0xBF => Some(Key::Char('/')),
        0xC0 => Some(Key::Char('`')),
        0xDB => Some(Key::Char('[')),
        0xDC | 0xE2 => Some(Key::Char('\\')),
        0xDD => Some(Key::Char(']')),
        0xDE => Some(Key::Char('\'')),
        _ => Some(Key::Named(match virtual_key {
            0x08 => NamedKey::Backspace,
            0x09 => NamedKey::Tab,
            0x0D => NamedKey::Enter,
            0x13 => NamedKey::Pause,
            0x14 => NamedKey::CapsLock,
            0x1B => NamedKey::Escape,
            0x20 => NamedKey::Space,
            0x21 => NamedKey::PageUp,
            0x22 => NamedKey::PageDown,
            0x23 => NamedKey::End,
            0x24 => NamedKey::Home,
            0x25 => NamedKey::ArrowLeft,
            0x26 => NamedKey::ArrowUp,
            0x27 => NamedKey::ArrowRight,
            0x28 => NamedKey::ArrowDown,
            0x2C => NamedKey::PrintScreen,
            0x2D => NamedKey::Insert,
            0x2E => NamedKey::Delete,
            0x5B => NamedKey::LeftMeta,
            0x5C => NamedKey::RightMeta,
            0x5D => NamedKey::Menu,
            0x6A => NamedKey::NumpadMultiply,
            0x6B => NamedKey::NumpadAdd,
            0x6D => NamedKey::NumpadSubtract,
            0x6E => NamedKey::NumpadDecimal,
            0x6F => NamedKey::NumpadDivide,
            0x90 => NamedKey::NumLock,
            0x91 => NamedKey::ScrollLock,
            0xA0 => NamedKey::LeftShift,
            0xA1 => NamedKey::RightShift,
            0xA2 => NamedKey::LeftControl,
            0xA3 => NamedKey::RightControl,
            0xA4 => NamedKey::LeftAlt,
            0xA5 => NamedKey::RightAlt,
            other => return Some(Key::Other(other)),
        })),
    }
}

#[cfg(test)]
mod tests {
    use super::{KeyPacket, decode_key_packet, key_from};
    use crate::keys::{Key, NamedKey};

    fn packet(make_code: u16, flags: u16, virtual_key: u16) -> KeyPacket {
        KeyPacket {
            make_code,
            flags,
            virtual_key,
        }
    }

    #[test]
    fn decodes_keyboard_packet_after_header() {
        let header = 24_usize;
        let mut bytes = vec![0_u8; header + 16];
        bytes[0..4].copy_from_slice(&1_u32.to_le_bytes());
        bytes[header] = 0x1E; // 'A' 的扫描码
        bytes[header + 2] = 0x00;
        bytes[header + 6] = 0x41;

        let decoded = decode_key_packet(&bytes, header).expect("keyboard packet");
        assert_eq!(decoded.make_code, 0x1E);
        assert_eq!(decoded.virtual_key, 0x41);
    }

    #[test]
    fn ignores_non_keyboard_payloads() {
        let header = 24_usize;
        let mut bytes = vec![0_u8; header + 16];
        bytes[0..4].copy_from_slice(&0_u32.to_le_bytes());

        assert!(decode_key_packet(&bytes, header).is_none());
        assert!(decode_key_packet(&bytes[..header + 3], header).is_none());
    }

    #[test]
    fn maps_letters_and_modifiers() {
        assert_eq!(key_from(&packet(0x1E, 0, 0x41)), Some(Key::Char('a')));
        assert_eq!(
            key_from(&packet(0x2A, 0, 0x10)),
            Some(Key::Named(NamedKey::LeftShift))
        );
        assert_eq!(
            key_from(&packet(0x36, 0, 0x10)),
            Some(Key::Named(NamedKey::RightShift))
        );
        assert_eq!(
            key_from(&packet(0x1D, 0x02, 0x11)),
            Some(Key::Named(NamedKey::RightControl))
        );
    }
}
