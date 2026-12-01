//! macOS 后端：CGEventTap（只监听，不拦截）。
//!
//! 与 BongoCat 的 `macos.rs` 一致：在 HID 层头部插入 ListenOnly tap，
//! 这样修饰键也能拿到完整的按下/抬起配对。需要辅助功能授权。

use std::cell::RefCell;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};

use core_foundation::runloop::{CFRunLoop, kCFRunLoopCommonModes};
use core_graphics::event::{
    CGEvent, CGEventFlags, CGEventTap, CGEventTapLocation, CGEventTapOptions, CGEventTapPlacement,
    CGEventType, EventField,
};

use super::{Edge, Emitter, Key, KeyEvent, NamedKey, Status};

pub(super) fn run(
    sender: Sender<KeyEvent>,
    status: Arc<Mutex<Status>>,
    wake: Box<dyn Fn() + Send>,
) -> Result<(), &'static str> {
    let emitter = RefCell::new(Emitter::new(sender, wake));

    let tap = CGEventTap::new(
        CGEventTapLocation::HID,
        CGEventTapPlacement::HeadInsertEventTap,
        CGEventTapOptions::ListenOnly,
        vec![
            CGEventType::KeyDown,
            CGEventType::KeyUp,
            CGEventType::FlagsChanged,
        ],
        move |_proxy, event_type, event| {
            if let Some((key, edge)) = decode(event_type, event) {
                emitter.borrow_mut().emit(key, edge);
            }
            // 只观察，不修改、不吞掉事件。
            None
        },
    )
    .map_err(|_| "创建 CGEventTap 失败（需要在系统设置里授予辅助功能权限）")?;

    let source = tap
        .mach_port
        .create_runloop_source(0)
        .map_err(|_| "无法创建 run loop source")?;
    CFRunLoop::get_current().add_source(&source, unsafe { kCFRunLoopCommonModes });
    tap.enable();

    *super::lock(&status) = Status::Running;
    CFRunLoop::run_current();
    Ok(())
}

fn decode(event_type: CGEventType, event: &CGEvent) -> Option<(Key, Edge)> {
    let code = event.get_integer_value_field(EventField::KEYBOARD_EVENT_KEYCODE) as u32;
    match event_type {
        CGEventType::KeyDown | CGEventType::KeyUp => {
            let key = key_from_keycode(code)?;
            let edge = if event_type == CGEventType::KeyDown {
                Edge::Down
            } else {
                Edge::Up
            };
            Some((key, edge))
        }
        CGEventType::FlagsChanged => {
            // 修饰键只发 FlagsChanged，按下还是抬起要看当前修饰位。
            let (key, flag) = modifier(code)?;
            let edge = if event.get_flags().contains(flag) {
                Edge::Down
            } else {
                Edge::Up
            };
            Some((key, edge))
        }
        _ => None,
    }
}

fn modifier(code: u32) -> Option<(Key, CGEventFlags)> {
    let (named, flag) = match code {
        0x38 => (NamedKey::LeftShift, CGEventFlags::CGEventFlagShift),
        0x3C => (NamedKey::RightShift, CGEventFlags::CGEventFlagShift),
        0x3B => (NamedKey::LeftControl, CGEventFlags::CGEventFlagControl),
        0x3E => (NamedKey::RightControl, CGEventFlags::CGEventFlagControl),
        0x3A => (NamedKey::LeftAlt, CGEventFlags::CGEventFlagAlternate),
        0x3D => (NamedKey::RightAlt, CGEventFlags::CGEventFlagAlternate),
        0x37 => (NamedKey::LeftMeta, CGEventFlags::CGEventFlagCommand),
        0x36 => (NamedKey::RightMeta, CGEventFlags::CGEventFlagCommand),
        0x39 => (NamedKey::CapsLock, CGEventFlags::CGEventFlagAlphaShift),
        0x3F => (NamedKey::Fn, CGEventFlags::CGEventFlagSecondaryFn),
        _ => return None,
    };
    Some((Key::Named(named), flag))
}

/// ANSI 布局的虚拟键码到按键。非 ANSI 布局下字母/符号位置会有偏差，
/// 这里保持与 BongoCat 同样的取舍：只做名字显示，不重建文本。
fn key_from_keycode(code: u32) -> Option<Key> {
    let key = match code {
        0x00 => Key::Char('a'),
        0x01 => Key::Char('s'),
        0x02 => Key::Char('d'),
        0x03 => Key::Char('f'),
        0x04 => Key::Char('h'),
        0x05 => Key::Char('g'),
        0x06 => Key::Char('z'),
        0x07 => Key::Char('x'),
        0x08 => Key::Char('c'),
        0x09 => Key::Char('v'),
        0x0B => Key::Char('b'),
        0x0C => Key::Char('q'),
        0x0D => Key::Char('w'),
        0x0E => Key::Char('e'),
        0x0F => Key::Char('r'),
        0x10 => Key::Char('y'),
        0x11 => Key::Char('t'),
        0x12 => Key::Char('1'),
        0x13 => Key::Char('2'),
        0x14 => Key::Char('3'),
        0x15 => Key::Char('4'),
        0x16 => Key::Char('6'),
        0x17 => Key::Char('5'),
        0x18 => Key::Char('='),
        0x19 => Key::Char('9'),
        0x1A => Key::Char('7'),
        0x1B => Key::Char('-'),
        0x1C => Key::Char('8'),
        0x1D => Key::Char('0'),
        0x1E => Key::Char(']'),
        0x1F => Key::Char('o'),
        0x20 => Key::Char('u'),
        0x21 => Key::Char('['),
        0x22 => Key::Char('i'),
        0x23 => Key::Char('p'),
        0x25 => Key::Char('l'),
        0x26 => Key::Char('j'),
        0x27 => Key::Char('\''),
        0x28 => Key::Char('k'),
        0x29 => Key::Char(';'),
        0x2A => Key::Char('\\'),
        0x2B => Key::Char(','),
        0x2C => Key::Char('/'),
        0x2D => Key::Char('n'),
        0x2E => Key::Char('m'),
        0x2F => Key::Char('.'),
        0x32 => Key::Char('`'),
        0x24 => Key::Named(NamedKey::Enter),
        0x30 => Key::Named(NamedKey::Tab),
        0x31 => Key::Named(NamedKey::Space),
        0x33 => Key::Named(NamedKey::Backspace),
        0x35 => Key::Named(NamedKey::Escape),
        0x38 | 0x3C | 0x3B | 0x3E | 0x3A | 0x3D | 0x37 | 0x36 | 0x39 | 0x3F => {
            return modifier(code).map(|(key, _)| key);
        }
        0x41 => Key::Named(NamedKey::NumpadDecimal),
        0x43 => Key::Named(NamedKey::NumpadMultiply),
        0x45 => Key::Named(NamedKey::NumpadAdd),
        0x47 => Key::Named(NamedKey::NumLock),
        0x4B => Key::Named(NamedKey::NumpadDivide),
        0x4E => Key::Named(NamedKey::NumpadSubtract),
        0x4C => Key::Named(NamedKey::NumpadEnter),
        0x52 => Key::Named(NamedKey::Numpad(0)),
        0x53 => Key::Named(NamedKey::Numpad(1)),
        0x54 => Key::Named(NamedKey::Numpad(2)),
        0x55 => Key::Named(NamedKey::Numpad(3)),
        0x56 => Key::Named(NamedKey::Numpad(4)),
        0x57 => Key::Named(NamedKey::Numpad(5)),
        0x58 => Key::Named(NamedKey::Numpad(6)),
        0x59 => Key::Named(NamedKey::Numpad(7)),
        0x5B => Key::Named(NamedKey::Numpad(8)),
        0x5C => Key::Named(NamedKey::Numpad(9)),
        0x73 => Key::Named(NamedKey::Home),
        0x77 => Key::Named(NamedKey::End),
        0x74 => Key::Named(NamedKey::PageUp),
        0x79 => Key::Named(NamedKey::PageDown),
        0x75 => Key::Named(NamedKey::Delete),
        0x7B => Key::Named(NamedKey::ArrowLeft),
        0x7C => Key::Named(NamedKey::ArrowRight),
        0x7D => Key::Named(NamedKey::ArrowDown),
        0x7E => Key::Named(NamedKey::ArrowUp),
        0x7A => Key::Named(NamedKey::Function(1)),
        0x78 => Key::Named(NamedKey::Function(2)),
        0x63 => Key::Named(NamedKey::Function(3)),
        0x76 => Key::Named(NamedKey::Function(4)),
        0x60 => Key::Named(NamedKey::Function(5)),
        0x61 => Key::Named(NamedKey::Function(6)),
        0x62 => Key::Named(NamedKey::Function(7)),
        0x64 => Key::Named(NamedKey::Function(8)),
        0x65 => Key::Named(NamedKey::Function(9)),
        0x6D => Key::Named(NamedKey::Function(10)),
        0x67 => Key::Named(NamedKey::Function(11)),
        0x6F => Key::Named(NamedKey::Function(12)),
        other => Key::Other(other),
    };
    Some(key)
}

#[cfg(test)]
mod tests {
    use super::key_from_keycode;
    use crate::keys::{Key, NamedKey};

    #[test]
    fn maps_ansi_letters_and_named_keys() {
        assert_eq!(key_from_keycode(0x00), Some(Key::Char('a')));
        assert_eq!(key_from_keycode(0x31), Some(Key::Named(NamedKey::Space)));
        assert_eq!(key_from_keycode(0x7E), Some(Key::Named(NamedKey::ArrowUp)));
        assert_eq!(
            key_from_keycode(0x38),
            Some(Key::Named(NamedKey::LeftShift))
        );
    }
}
