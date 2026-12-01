//! 键盘活动状态：只记录最后一次按键时间，用来判断用户是否停下来。
//!
//! 不重建、不保存用户输入的文本；提交的汉字由 [`crate::ime`] 直接交给模型。

use std::time::{Duration, Instant};

use crate::keys::{Edge, KeyEvent};

#[derive(Default)]
pub struct Activity {
    last_down: Option<Instant>,
}

impl Activity {
    pub fn apply(&mut self, event: KeyEvent, now: Instant) {
        if event.edge == Edge::Down {
            self.last_down = Some(now);
        }
    }

    /// 距离最后一次按键过了多久；从未按键时为 `None`。
    pub fn idle_for(&self, now: Instant) -> Option<Duration> {
        self.last_down.map(|last| now.duration_since(last))
    }
}

#[cfg(test)]
mod tests {
    use super::Activity;
    use crate::keys::{Edge, Key, KeyEvent};
    use std::time::{Duration, Instant};

    fn key(key: Key, edge: Edge) -> KeyEvent {
        KeyEvent { key, edge }
    }

    #[test]
    fn tracks_idle_time_from_the_last_press() {
        let start = Instant::now();
        let mut activity = Activity::default();
        assert_eq!(activity.idle_for(start), None, "还没按过键");

        activity.apply(key(Key::Char('a'), Edge::Down), start);
        assert_eq!(activity.idle_for(start), Some(Duration::ZERO));

        // 抬起不刷新计时。
        activity.apply(
            key(Key::Char('a'), Edge::Up),
            start + Duration::from_millis(200),
        );
        assert_eq!(
            activity.idle_for(start + Duration::from_millis(500)),
            Some(Duration::from_millis(500))
        );
    }
}
