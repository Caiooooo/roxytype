//! 与平台无关的按键模型。
//!
//! 平台适配层只负责把原生事件翻译成 [`Key`] + [`Edge`]，UI 不接触任何平台类型。

use std::fmt;

/// 一次按键边沿：按下或抬起。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    Down,
    Up,
}

/// 按键通常由哪只手按下。
///
/// BongoCat 为每个物理键绑一个 `HandSide`，再按这一侧切换手臂图层；
/// 这里用它决定立绘往哪边倾。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HandSide {
    Left,
    Right,
}

/// 单个按键事件。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyEvent {
    pub key: Key,
    pub edge: Edge,
}

/// 可显示的按键标识。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Key {
    /// 可打印字符，字母统一为小写（大小写由 Shift 决定，显示器不需要区分）。
    Char(char),
    /// 有固定名字的功能键。
    Named(NamedKey),
    /// 平台给出的、尚未命名的键码，直接展示原始值。
    Other(u32),
}

/// 功能键。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum NamedKey {
    Escape,
    Tab,
    CapsLock,
    Backspace,
    Enter,
    Space,
    Insert,
    Delete,
    Home,
    End,
    PageUp,
    PageDown,
    ArrowUp,
    ArrowDown,
    ArrowLeft,
    ArrowRight,
    LeftShift,
    RightShift,
    LeftControl,
    RightControl,
    LeftAlt,
    RightAlt,
    LeftMeta,
    RightMeta,
    // Fn 键只在 macOS 上出现（CGEventTap 的 FlagsChanged）。
    #[allow(dead_code)]
    Fn,
    PrintScreen,
    ScrollLock,
    Pause,
    Menu,
    NumLock,
    Numpad(u8),
    NumpadAdd,
    NumpadSubtract,
    NumpadMultiply,
    NumpadDivide,
    NumpadDecimal,
    // Windows 的小键盘回车与主回车共用 VK_RETURN，因此这里只由其他平台构造。
    #[allow(dead_code)]
    NumpadEnter,
    Function(u8),
}

impl Key {
    /// 这个键通常由哪只手按，用来决定立绘的倾斜方向。
    pub fn hand(self) -> Option<HandSide> {
        match self {
            Key::Char(character) => match character.to_ascii_lowercase() {
                // 左手：反引号、1-5、qwert / asdfg / zxcvb。
                '`' | '1' | '2' | '3' | '4' | '5' | 'q' | 'w' | 'e' | 'r' | 't' | 'a' | 's'
                | 'd' | 'f' | 'g' | 'z' | 'x' | 'c' | 'v' | 'b' => Some(HandSide::Left),
                // 右手：6-0、- =、yuiop / hjkl / nm 以及右侧标点。
                '6' | '7' | '8' | '9' | '0' | '-' | '=' | 'y' | 'u' | 'i' | 'o' | 'p' | 'h'
                | 'j' | 'k' | 'l' | 'n' | 'm' | ',' | '.' | '/' | '[' | ']' | ';' | '\'' | '\\' => {
                    Some(HandSide::Right)
                }
                _ => None,
            },
            Key::Named(named) => match named {
                NamedKey::LeftShift
                | NamedKey::LeftControl
                | NamedKey::LeftAlt
                | NamedKey::LeftMeta
                | NamedKey::Tab
                | NamedKey::CapsLock => Some(HandSide::Left),
                NamedKey::RightShift
                | NamedKey::RightControl
                | NamedKey::RightAlt
                | NamedKey::RightMeta
                | NamedKey::Enter
                | NamedKey::Backspace
                | NamedKey::Menu
                | NamedKey::ArrowUp
                | NamedKey::ArrowDown
                | NamedKey::ArrowLeft
                | NamedKey::ArrowRight
                | NamedKey::Insert
                | NamedKey::Delete
                | NamedKey::Home
                | NamedKey::End
                | NamedKey::PageUp
                | NamedKey::PageDown
                | NamedKey::PrintScreen
                | NamedKey::ScrollLock
                | NamedKey::Pause
                | NamedKey::NumLock
                | NamedKey::Numpad(_)
                | NamedKey::NumpadAdd
                | NamedKey::NumpadSubtract
                | NamedKey::NumpadMultiply
                | NamedKey::NumpadDivide
                | NamedKey::NumpadDecimal
                | NamedKey::NumpadEnter => Some(HandSide::Right),
                // 空格、Esc、功能键两只手都可能按，不改变倾斜。
                NamedKey::Escape | NamedKey::Space | NamedKey::Function(_) | NamedKey::Fn => None,
            },
            Key::Other(_) => None,
        }
    }
}

impl fmt::Display for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Key::Char(' ') => f.write_str("Space"),
            Key::Char(character) => write!(f, "{character}"),
            Key::Named(named) => fmt::Display::fmt(named, f),
            Key::Other(code) => write!(f, "#{code}"),
        }
    }
}

impl fmt::Display for NamedKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let label = match self {
            NamedKey::Escape => "Esc",
            NamedKey::Tab => "Tab",
            NamedKey::CapsLock => "Caps",
            NamedKey::Backspace => "Bksp",
            NamedKey::Enter => "Enter",
            NamedKey::Space => "Space",
            NamedKey::Insert => "Ins",
            NamedKey::Delete => "Del",
            NamedKey::Home => "Home",
            NamedKey::End => "End",
            NamedKey::PageUp => "PgUp",
            NamedKey::PageDown => "PgDn",
            NamedKey::ArrowUp => "↑",
            NamedKey::ArrowDown => "↓",
            NamedKey::ArrowLeft => "←",
            NamedKey::ArrowRight => "→",
            NamedKey::LeftShift => "LShift",
            NamedKey::RightShift => "RShift",
            NamedKey::LeftControl => "LCtrl",
            NamedKey::RightControl => "RCtrl",
            NamedKey::LeftAlt => "LAlt",
            NamedKey::RightAlt => "RAlt",
            NamedKey::LeftMeta => "LWin",
            NamedKey::RightMeta => "RWin",
            NamedKey::Fn => "Fn",
            NamedKey::PrintScreen => "PrtSc",
            NamedKey::ScrollLock => "ScrLk",
            NamedKey::Pause => "Pause",
            NamedKey::Menu => "Menu",
            NamedKey::NumLock => "NumLk",
            NamedKey::NumpadAdd => "Num+",
            NamedKey::NumpadSubtract => "Num-",
            NamedKey::NumpadMultiply => "Num*",
            NamedKey::NumpadDivide => "Num/",
            NamedKey::NumpadDecimal => "Num.",
            NamedKey::NumpadEnter => "NumEnter",
            NamedKey::Numpad(digit) => return write!(f, "Num{digit}"),
            NamedKey::Function(number) => return write!(f, "F{number}"),
        };
        f.write_str(label)
    }
}

#[cfg(test)]
mod tests {
    use super::{HandSide, Key, NamedKey};

    #[test]
    fn splits_letters_like_a_real_keyboard() {
        assert_eq!(Key::Char('a').hand(), Some(HandSide::Left));
        assert_eq!(Key::Char('t').hand(), Some(HandSide::Left));
        assert_eq!(Key::Char('b').hand(), Some(HandSide::Left));
        assert_eq!(Key::Char('y').hand(), Some(HandSide::Right));
        assert_eq!(Key::Char('L').hand(), Some(HandSide::Right));
        assert_eq!(Key::Char('6').hand(), Some(HandSide::Right));
        assert_eq!(Key::Char('1').hand(), Some(HandSide::Left));
    }

    #[test]
    fn separates_named_keys_and_modifiers() {
        assert_eq!(Key::Named(NamedKey::LeftShift).hand(), Some(HandSide::Left));
        assert_eq!(
            Key::Named(NamedKey::RightShift).hand(),
            Some(HandSide::Right)
        );
        assert_eq!(Key::Named(NamedKey::Enter).hand(), Some(HandSide::Right));
        assert_eq!(
            Key::Named(NamedKey::Numpad(4)).hand(),
            Some(HandSide::Right)
        );
        assert_eq!(Key::Named(NamedKey::Space).hand(), None);
        assert_eq!(Key::Named(NamedKey::Escape).hand(), None);
        assert_eq!(Key::Named(NamedKey::Function(5)).hand(), None);
    }
}
