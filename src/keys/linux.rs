//! Linux 后端：X11 XRecord 全局按键记录。
//!
//! BongoCat 目前只支持 Windows / macOS，Linux 侧在这里用等价的「服务器端事件录制」
//! 方案：XRecord 在 X 服务器上录制 KeyPress / KeyRelease，因此不需要窗口焦点。
//!
//! 限制：只覆盖 X11。纯 Wayland 会话里 XRecord 看不到原生 Wayland 客户端，
//! 需要 XWayland；连不上 X 显示时会返回明确错误供界面展示。

use std::os::raw::{c_char, c_int, c_uchar, c_ulong};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};

use x11_dl::{keysym, xlib, xrecord};

use super::{Edge, Emitter, Key, KeyEvent, NamedKey, Status};

const KEY_PRESS: c_int = 2;
const KEY_RELEASE: c_int = 3;
/// 一个核心事件至少 32 字节；记录数据可能比 `XEvent` 短，先做长度检查。
const MIN_EVENT_BYTES: c_ulong = 32;

struct RecordContext {
    emitter: Emitter,
    xtst: xrecord::Xf86vmode,
    display: *mut xlib::Display,
    xlib: xlib::Xlib,
}

pub(super) fn run(
    sender: Sender<KeyEvent>,
    status: Arc<Mutex<Status>>,
    wake: Box<dyn Fn() + Send>,
) -> Result<(), &'static str> {
    let xlib = xlib::Xlib::open().map_err(|_| "无法加载 libX11")?;
    let xtst = xrecord::Xf86vmode::open().map_err(|_| "无法加载 libXtst（XRecord 扩展）")?;

    // 独立连接：录制线程独占，避免和窗口线程互相阻塞。
    let display = unsafe { (xlib.XOpenDisplay)(std::ptr::null()) };
    if display.is_null() {
        return Err("无法连接 X11 显示（Wayland 会话需要 XWayland）");
    }

    let mut major = 0;
    let mut minor = 0;
    if unsafe { (xtst.XRecordQueryVersion)(display, &mut major, &mut minor) } == 0 {
        return Err("X 服务器不支持 RECORD 扩展");
    }

    let range = unsafe { (xtst.XRecordAllocRange)() };
    if range.is_null() {
        return Err("无法分配 XRecord 事件范围");
    }
    unsafe {
        (*range).device_events = xrecord::XRecordRange8 {
            first: KEY_PRESS as c_uchar,
            last: KEY_RELEASE as c_uchar,
        };
    }

    let mut ranges = [range];
    let context = unsafe {
        (xtst.XRecordCreateContext)(
            display,
            xrecord::XRecordAllClients as c_int,
            std::ptr::null_mut(),
            0,
            ranges.as_mut_ptr(),
            1,
        )
    };
    if context == 0 {
        return Err("无法创建 XRecord 上下文");
    }

    // 自动重复改成连续按下，避免界面上的按键闪烁。
    let mut supported = 0;
    unsafe {
        (xlib.XkbSetDetectableAutoRepeat)(display, 1, &mut supported);
        (xlib.XSync)(display, 0);
    }

    let mut state = Box::new(RecordContext {
        emitter: Emitter::new(sender, wake),
        xtst,
        display,
        xlib,
    });
    // 上下文活到进程退出；回调只借用它，不转移所有权。
    let closure = (&mut *state) as *mut RecordContext as *mut c_char;

    *super::lock(&status) = Status::Running;
    // 阻塞在 X 服务器推送的事件流上，不轮询、不占 CPU。
    unsafe { (state_xtst_enable)(&state.xtst, display, context, closure) };
    Ok(())
}

/// 把阻塞式 `XRecordEnableContext` 单独包一层，避免借用冲突。
unsafe fn state_xtst_enable(
    xtst: &xrecord::Xf86vmode,
    display: *mut xlib::Display,
    context: xrecord::XRecordContext,
    closure: *mut c_char,
) -> c_int {
    unsafe { (xtst.XRecordEnableContext)(display, context, Some(intercept), closure) }
}

unsafe extern "C" fn intercept(closure: *mut c_char, data: *mut xrecord::XRecordInterceptData) {
    // 回调跨越 FFI 边界，panic 不能向外扩散。
    let _ = catch_unwind(AssertUnwindSafe(|| unsafe { handle_record(closure, data) }));
}

unsafe fn handle_record(closure: *mut c_char, data: *mut xrecord::XRecordInterceptData) {
    if closure.is_null() || data.is_null() {
        return;
    }
    let context = unsafe { &mut *(closure as *mut RecordContext) };
    let record = unsafe { &*data };

    if record.category == xrecord::XRecordFromServer && record.data_len >= MIN_EVENT_BYTES {
        let event = record.data as *const xlib::XEvent;
        let event_type = unsafe { (*event).type_ };
        if event_type == KEY_PRESS || event_type == KEY_RELEASE {
            let keycode = unsafe { (*event).key.keycode };
            let symbol = unsafe {
                (context.xlib.XkbKeycodeToKeysym)(context.display, keycode as c_uchar, 0, 0)
            };
            if let Some(key) = key_from_keysym(symbol) {
                let edge = if event_type == KEY_PRESS {
                    Edge::Down
                } else {
                    Edge::Up
                };
                context.emitter.emit(key, edge);
            }
        }
    }

    unsafe { (context.xtst.XRecordFreeData)(data) };
}

fn key_from_keysym(symbol: c_ulong) -> Option<Key> {
    let value = symbol as u32;
    // NoSymbol：这个键位在当前布局里没有定义，直接忽略，别当成 Key::Other(0)。
    if value == 0 {
        return None;
    }
    let named = match value {
        keysym::XK_BackSpace => NamedKey::Backspace,
        keysym::XK_Tab => NamedKey::Tab,
        keysym::XK_Return => NamedKey::Enter,
        keysym::XK_KP_Enter => NamedKey::NumpadEnter,
        keysym::XK_Escape => NamedKey::Escape,
        keysym::XK_Delete => NamedKey::Delete,
        keysym::XK_Insert => NamedKey::Insert,
        keysym::XK_Home => NamedKey::Home,
        keysym::XK_End => NamedKey::End,
        keysym::XK_Prior => NamedKey::PageUp,
        keysym::XK_Next => NamedKey::PageDown,
        keysym::XK_Left => NamedKey::ArrowLeft,
        keysym::XK_Up => NamedKey::ArrowUp,
        keysym::XK_Right => NamedKey::ArrowRight,
        keysym::XK_Down => NamedKey::ArrowDown,
        keysym::XK_Shift_L => NamedKey::LeftShift,
        keysym::XK_Shift_R => NamedKey::RightShift,
        keysym::XK_Control_L => NamedKey::LeftControl,
        keysym::XK_Control_R => NamedKey::RightControl,
        keysym::XK_Alt_L | keysym::XK_Meta_L => NamedKey::LeftAlt,
        keysym::XK_Alt_R | keysym::XK_Meta_R => NamedKey::RightAlt,
        keysym::XK_Super_L => NamedKey::LeftMeta,
        keysym::XK_Super_R => NamedKey::RightMeta,
        keysym::XK_Caps_Lock => NamedKey::CapsLock,
        keysym::XK_Num_Lock => NamedKey::NumLock,
        keysym::XK_Scroll_Lock => NamedKey::ScrollLock,
        keysym::XK_Print => NamedKey::PrintScreen,
        keysym::XK_Pause => NamedKey::Pause,
        keysym::XK_Menu => NamedKey::Menu,
        keysym::XK_space => NamedKey::Space,
        keysym::XK_KP_Add => NamedKey::NumpadAdd,
        keysym::XK_KP_Subtract => NamedKey::NumpadSubtract,
        keysym::XK_KP_Multiply => NamedKey::NumpadMultiply,
        keysym::XK_KP_Divide => NamedKey::NumpadDivide,
        keysym::XK_KP_Decimal | keysym::XK_KP_Separator => NamedKey::NumpadDecimal,
        keysym::XK_KP_0..=keysym::XK_KP_9 => NamedKey::Numpad((value - keysym::XK_KP_0) as u8),
        keysym::XK_F1..=keysym::XK_F24 => NamedKey::Function((value - keysym::XK_F1 + 1) as u8),
        _ => return printable(value),
    };
    Some(Key::Named(named))
}

fn printable(value: u32) -> Option<Key> {
    if (0x20..=0x7E).contains(&value) {
        return Some(Key::Char(value as u8 as char));
    }
    // Unicode keysym：0x01000000 + 码位。
    if let Some(codepoint) = value.checked_sub(0x0100_0000)
        && let Some(character) = char::from_u32(codepoint)
    {
        return Some(Key::Char(character));
    }
    Some(Key::Other(value))
}

#[cfg(test)]
mod tests {
    use super::key_from_keysym;
    use crate::keys::{Key, NamedKey};
    use x11_dl::keysym;

    #[test]
    fn maps_ascii_and_named_keysyms() {
        assert_eq!(key_from_keysym(keysym::XK_a as u64), Some(Key::Char('a')));
        assert_eq!(
            key_from_keysym(keysym::XK_Shift_L as u64),
            Some(Key::Named(NamedKey::LeftShift))
        );
        assert_eq!(
            key_from_keysym(keysym::XK_F5 as u64),
            Some(Key::Named(NamedKey::Function(5)))
        );
        assert_eq!(
            key_from_keysym(keysym::XK_KP_7 as u64),
            Some(Key::Named(NamedKey::Numpad(7)))
        );
    }

    #[test]
    fn maps_unicode_keysyms() {
        assert_eq!(key_from_keysym(0x0100_4E2D), Some(Key::Char('中')),);
    }
}
