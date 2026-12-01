//! 键盘活动状态：输入速度、最近输入的可打印文本，以及洛琪希的反应台词。
//!
//! 文本回显只服务于气泡显示：保存在进程内存里，最多 120 个字符，
//! 气泡消失后立刻清空；不写日志、不落盘、不联网。

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use crate::keys::{Edge, Key, KeyEvent, NamedKey};

/// 计算输入速度的时间窗口。
const SPEED_WINDOW: Duration = Duration::from_secs(3);
/// 多久没有按键就不算「正在输入」。
const TYPING_WINDOW: Duration = Duration::from_millis(1500);
/// 连续退格达到这个次数就视为卡住。
const BACKSPACE_HINT: usize = 3;
/// 气泡完全显示多久后开始淡出。
const BUBBLE_HOLD: Duration = Duration::from_secs(3);
/// 淡入、淡出的时长。
const BUBBLE_FADE: Duration = Duration::from_millis(400);
/// 内存里最多保留多少个字符。
const TYPED_LIMIT: usize = 120;

/// 一次气泡的内容。
pub struct Bubble<'a> {
    /// 最近输入的可打印文本，可能为空（例如只按了修饰键）。
    pub typed: &'a str,
    /// 洛琪希的反应台词。
    pub persona: &'static str,
    pub alpha: f32,
}

#[derive(Default)]
pub struct Activity {
    last: Option<Key>,
    last_edge: Option<Edge>,
    last_down: Option<Instant>,
    recent: VecDeque<Instant>,
    backspaces: VecDeque<Instant>,
    /// 最近输入的可打印文本。
    typed: String,
    shift_left: bool,
    shift_right: bool,
    caps: bool,
}

impl Activity {
    pub fn apply(&mut self, event: KeyEvent, now: Instant) {
        if event.edge == Edge::Down {
            self.last_down = Some(now);
            self.recent.push_back(now);
            if event.key == Key::Named(NamedKey::Backspace) {
                self.backspaces.push_back(now);
            }
        }
        self.track_modifiers(event);
        self.track_text(event);
        self.last = Some(event.key);
        self.last_edge = Some(event.edge);
    }

    /// 丢掉速度窗口之外的历史样本，并在气泡消失后清掉输入缓存。
    pub fn expire(&mut self, now: Instant) {
        while let Some(front) = self.recent.front() {
            if now.duration_since(*front) > SPEED_WINDOW {
                self.recent.pop_front();
            } else {
                break;
            }
        }
        while let Some(front) = self.backspaces.front() {
            if now.duration_since(*front) > SPEED_WINDOW {
                self.backspaces.pop_front();
            } else {
                break;
            }
        }
        if self
            .idle_for(now)
            .is_some_and(|idle| idle > BUBBLE_HOLD + BUBBLE_FADE)
        {
            self.typed.clear();
        }
    }

    pub fn idle_for(&self, now: Instant) -> Option<Duration> {
        self.last_down.map(|last| now.duration_since(last))
    }

    /// 按键触发的气泡：回显文本、台词和不透明度。没有输入时不产生气泡。
    pub fn bubble(&self, now: Instant) -> Option<Bubble<'_>> {
        let idle = self.idle_for(now)?;
        let fade = BUBBLE_FADE.as_secs_f32();
        let alpha = if idle < BUBBLE_FADE {
            idle.as_secs_f32() / fade
        } else if idle <= BUBBLE_HOLD {
            1.0
        } else {
            let after = idle - BUBBLE_HOLD;
            if after >= BUBBLE_FADE {
                return None;
            }
            1.0 - after.as_secs_f32() / fade
        };
        Some(Bubble {
            typed: &self.typed,
            persona: self.line(now),
            alpha: alpha.clamp(0.0, 1.0),
        })
    }

    /// Shift / CapsLock 状态，用来把字母还原成用户看到的大小写。
    fn track_modifiers(&mut self, event: KeyEvent) {
        let down = event.edge == Edge::Down;
        match event.key {
            Key::Named(NamedKey::LeftShift) => self.shift_left = down,
            Key::Named(NamedKey::RightShift) => self.shift_right = down,
            Key::Named(NamedKey::CapsLock) if down => self.caps = !self.caps,
            _ => {}
        }
    }

    /// 把按键拼回一段短文本，供气泡显示。
    fn track_text(&mut self, event: KeyEvent) {
        if event.edge != Edge::Down {
            return;
        }
        match event.key {
            Key::Char(character) => {
                let shift = self.shift_left || self.shift_right;
                self.push(typed_character(character, shift, self.caps));
            }
            Key::Named(NamedKey::Space) => self.push(' '),
            Key::Named(NamedKey::Enter) | Key::Named(NamedKey::NumpadEnter) => self.push('\n'),
            Key::Named(NamedKey::Backspace) => {
                self.typed.pop();
            }
            _ => {}
        }
    }

    fn push(&mut self, character: char) {
        self.typed.push(character);
        while self.typed.chars().count() > TYPED_LIMIT {
            let first = self.typed.chars().next().map(char::len_utf8).unwrap_or(0);
            self.typed.drain(..first);
        }
    }

    fn is_typing(&self, now: Instant) -> bool {
        self.idle_for(now).is_some_and(|idle| idle < TYPING_WINDOW)
    }
    /// 最近三秒的按键数换算成每分钟次数。
    fn speed_per_minute(&self) -> u32 {
        self.recent.len() as u32 * 20
    }

    /// 当前情境下洛琪希该说的话，取自 `docs/roxy/persona-roxy.md` 的触发映射。
    fn line(&self, now: Instant) -> &'static str {
        if self.last_edge == Some(Edge::Down) && self.last == Some(Key::Named(NamedKey::Enter)) {
            return "…写完了？";
        }
        if self.backspaces.len() >= BACKSPACE_HINT {
            return "写不下去也没关系，先停一下？";
        }
        if self.speed_per_minute() >= 240 {
            return "唔…手速不错呢。";
        }
        if self.is_typing(now) {
            return "嗯，我在听着呢。";
        }
        "…我在这儿，慢慢来。"
    }
}

/// 把按键的基字符还原成用户实际看到的字符。
///
/// 字母受 Shift 与 CapsLock 共同影响；标点只受 Shift 影响（按美式布局的常用映射，
/// 其他布局下基字符本身就不同）。
fn typed_character(character: char, shift: bool, caps: bool) -> char {
    if character.is_ascii_alphabetic() {
        return if shift != caps {
            character.to_ascii_uppercase()
        } else {
            character.to_ascii_lowercase()
        };
    }
    if !shift {
        return character;
    }
    match character {
        '`' => '~',
        '1' => '!',
        '2' => '@',
        '3' => '#',
        '4' => '$',
        '5' => '%',
        '6' => '^',
        '7' => '&',
        '8' => '*',
        '9' => '(',
        '0' => ')',
        '-' => '_',
        '=' => '+',
        '[' => '{',
        ']' => '}',
        '\\' => '|',
        ';' => ':',
        '\'' => '"',
        ',' => '<',
        '.' => '>',
        '/' => '?',
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::{Activity, BUBBLE_FADE, BUBBLE_HOLD, typed_character};
    use crate::keys::{Edge, Key, KeyEvent, NamedKey};
    use std::time::{Duration, Instant};

    fn key(key: Key, edge: Edge) -> KeyEvent {
        KeyEvent { key, edge }
    }

    #[test]
    fn bubble_appears_on_input_and_fades_out() {
        let start = Instant::now();
        let mut activity = Activity::default();
        assert!(activity.bubble(start).is_none(), "没有输入时不该有气泡");

        activity.apply(key(Key::Char('a'), Edge::Down), start);
        let bubble = activity.bubble(start).expect("按下后立刻有气泡");
        assert!(bubble.alpha <= 0.001, "刚按下时应当淡入中");

        let bubble = activity
            .bubble(start + Duration::from_millis(600))
            .expect("按住期间气泡保持显示");
        assert!(bubble.alpha > 0.99);
        assert!(!bubble.persona.is_empty());

        assert!(
            activity
                .bubble(start + BUBBLE_HOLD + BUBBLE_FADE + Duration::from_millis(100))
                .is_none(),
            "静止几秒后气泡应消失"
        );
    }

    #[test]
    fn echoes_typed_text_with_shift_and_backspace() {
        let now = Instant::now();
        let mut activity = Activity::default();

        activity.apply(key(Key::Char('h'), Edge::Down), now);
        activity.apply(key(Key::Char('i'), Edge::Down), now);
        assert_eq!(activity.bubble(now).expect("有气泡").typed, "hi");

        activity.apply(key(Key::Named(NamedKey::LeftShift), Edge::Down), now);
        activity.apply(key(Key::Char('a'), Edge::Down), now);
        assert_eq!(activity.bubble(now).expect("有气泡").typed, "hiA");

        activity.apply(key(Key::Named(NamedKey::LeftShift), Edge::Up), now);
        activity.apply(key(Key::Char('!'), Edge::Down), now);
        assert_eq!(activity.bubble(now).expect("有气泡").typed, "hiA!");

        activity.apply(key(Key::Named(NamedKey::Backspace), Edge::Down), now);
        assert_eq!(activity.bubble(now).expect("有气泡").typed, "hiA");

        activity.apply(key(Key::Named(NamedKey::Space), Edge::Down), now);
        activity.apply(key(Key::Named(NamedKey::Enter), Edge::Down), now);
        assert_eq!(activity.bubble(now).expect("有气泡").typed, "hiA \n");
    }

    #[test]
    fn restores_shifted_punctuation() {
        assert_eq!(typed_character('1', true, false), '!');
        assert_eq!(typed_character('1', false, false), '1');
        assert_eq!(typed_character('[', true, false), '{');
        assert_eq!(typed_character('a', false, true), 'A');
        assert_eq!(typed_character('a', true, true), 'a');
    }

    #[test]
    fn clears_typed_text_after_the_bubble_is_gone() {
        let start = Instant::now();
        let mut activity = Activity::default();
        activity.apply(key(Key::Char('x'), Edge::Down), start);
        assert_eq!(activity.bubble(start).expect("有气泡").typed, "x");

        let later = start + Duration::from_secs(10);
        activity.expire(later);
        activity.apply(key(Key::Named(NamedKey::LeftControl), Edge::Down), later);
        let bubble = activity.bubble(later).expect("刚按过键");
        assert!(bubble.typed.is_empty(), "气泡消失后输入缓存应清空");
    }

    #[test]
    fn reacts_to_backspaces() {
        let now = Instant::now();
        let mut activity = Activity::default();
        for _ in 0..3 {
            activity.apply(key(Key::Named(NamedKey::Backspace), Edge::Down), now);
        }
        let bubble = activity.bubble(now).expect("退格同样触发气泡");
        assert_eq!(bubble.persona, "写不下去也没关系，先停一下？");
    }

    #[test]
    fn expires_stale_samples() {
        let start = Instant::now();
        let mut activity = Activity::default();
        activity.apply(key(Key::Char('x'), Edge::Down), start);
        assert_eq!(activity.speed_per_minute(), 20);

        activity.expire(start + Duration::from_secs(10));
        assert_eq!(activity.speed_per_minute(), 0);
    }
}
