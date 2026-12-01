//! 拼音输入法引擎。
//!
//! 只处理按键，不碰窗口与平台：按下字母开始组合，退格修改，空格 / 回车 / 数字选词提交，
//! Esc 取消，`-` / `=` 翻页。只提交候选里的汉字，累积在 [`Ime::committed`] 里交给模型。
//!
//! 词典后端是可替换的 [`Lookup`]：生产环境用 [`RimeLookup`]（librime 词典数据），
//! 测试用固定候选表。用户选过的词会给同一个组合加分，实现最基本的词频学习。

use std::collections::HashMap;
use std::time::{Duration, Instant};

use crate::keys::{Edge, Key, KeyEvent, NamedKey};
use crate::rime::Candidate;

/// 每页显示多少条候选。
pub const PAGE_SIZE: usize = 5;
/// 最多翻几页。
const MAX_PAGES: usize = 4;
/// 提交内容在多久没有按键后清空。
const COMMITTED_HOLD: Duration = Duration::from_secs(8);
/// 提交内容最多保留多少个字符。
const COMMITTED_LIMIT: usize = 120;
/// 用户每选过一次，候选加多少分（对数增长，避免一次误选永久霸榜）。
const LEARN_BONUS: f64 = 2.0;

/// 候选来源。
pub trait Lookup {
    /// 返回 `letters`（只含小写 ASCII 字母）的前 `limit` 个候选。
    fn lookup(&self, letters: &str, limit: usize) -> Vec<Candidate>;
}

/// 生产环境的候选来源：librime 的 `luna_pinyin` / `essay.txt`。
pub struct RimeLookup;

impl Lookup for RimeLookup {
    fn lookup(&self, letters: &str, limit: usize) -> Vec<Candidate> {
        crate::rime::candidates(letters, limit)
    }
}

/// 输入法引擎。持有当前组合、候选页与已提交的文本。
pub struct Ime<L = RimeLookup> {
    lookup: L,
    /// 正在组合的字母。
    input: String,
    /// 当前输入的全部候选（跨页）。
    candidates: Vec<Candidate>,
    page: usize,
    /// 已提交、等待界面显示的文本。
    committed: String,
    last_key: Option<Instant>,
    /// `(组合, 候选文本) -> 被选次数`。
    learned: HashMap<(String, String), u32>,
}

impl Ime<RimeLookup> {
    pub fn new() -> Self {
        Self::with_lookup(RimeLookup)
    }
}

impl Default for Ime<RimeLookup> {
    fn default() -> Self {
        Self::new()
    }
}

impl<L: Lookup> Ime<L> {
    pub fn with_lookup(lookup: L) -> Self {
        Self {
            lookup,
            input: String::new(),
            candidates: Vec::new(),
            page: 0,
            committed: String::new(),
            last_key: None,
            learned: HashMap::new(),
        }
    }

    /// 是否正在组合拼音。
    pub fn composing(&self) -> bool {
        !self.input.is_empty()
    }

    /// 当前页的候选。
    pub fn page_candidates(&self) -> &[Candidate] {
        let start = (self.page * PAGE_SIZE).min(self.candidates.len());
        let end = (start + PAGE_SIZE).min(self.candidates.len());
        &self.candidates[start..end]
    }

    /// 已提交的文本。
    pub fn committed(&self) -> &str {
        &self.committed
    }

    /// 处理一次按键边沿。返回按下是否被引擎消费。
    ///
    /// 未组合时的普通字母会开启组合并被消费；其余按键交给调用方（仍然做按键反馈）。
    pub fn handle(&mut self, event: KeyEvent, now: Instant) -> bool {
        if event.edge != Edge::Down {
            return false;
        }
        let key = event.key;

        if !self.composing() {
            return match key {
                Key::Char(character) if character.is_ascii_alphabetic() => {
                    self.last_key = Some(now);
                    self.input.push(character.to_ascii_lowercase());
                    self.refresh();
                    true
                }
                _ => false,
            };
        }

        self.last_key = Some(now);
        match key {
            Key::Char(character) if character.is_ascii_alphabetic() => {
                self.input.push(character.to_ascii_lowercase());
                self.refresh();
            }
            Key::Char(character @ '1'..='9') => self.select(character as usize - '1' as usize),
            Key::Named(NamedKey::Numpad(digit @ 1..=9)) => self.select(digit as usize - 1),
            Key::Named(NamedKey::Space) | Key::Char(' ') | Key::Named(NamedKey::Enter) => {
                self.commit_first();
            }
            Key::Char('-') => self.turn_page(-1),
            Key::Char('=') => self.turn_page(1),
            Key::Named(NamedKey::Backspace) => {
                self.input.pop();
                if self.input.is_empty() {
                    self.reset();
                } else {
                    self.refresh();
                }
            }
            Key::Named(NamedKey::Escape) => self.reset(),
            Key::Char(character) if character.is_ascii_graphic() => {
                // 标点：先把当前候选落下，再追加标点。
                self.commit_first();
                self.committed.push(character);
                self.trim_committed();
            }
            _ => {
                // 其他功能键（方向键、修饰键等）不影响组合。
                return false;
            }
        }
        true
    }

    /// 到达时间后清空已经过期的提交内容。
    pub fn expire(&mut self, now: Instant) {
        if self
            .last_key
            .is_some_and(|last| now.duration_since(last) > COMMITTED_HOLD)
        {
            self.committed.clear();
        }
    }

    fn refresh(&mut self) {
        let limit = PAGE_SIZE * MAX_PAGES;
        let mut candidates = self.lookup.lookup(&self.input, limit);
        for candidate in &mut candidates {
            if let Some(count) = self
                .learned
                .get(&(self.input.clone(), candidate.text.clone()))
            {
                candidate.score += LEARN_BONUS + f64::from(*count).ln_1p();
            }
        }
        candidates.sort_by(|a, b| b.score.total_cmp(&a.score));

        // 换词之后原来的页码可能越界。
        let pages = candidates.len().div_ceil(PAGE_SIZE).max(1);
        self.page = self.page.min(pages - 1);
        self.candidates = candidates;
    }

    /// 提交当前页的第 `index` 条；没有候选就丢弃这次输入。
    fn select(&mut self, index: usize) {
        if let Some(candidate) = self.page_candidates().get(index).cloned() {
            self.learn(&candidate.text);
            self.push_committed(&candidate.text);
        }
        self.reset();
    }

    fn commit_first(&mut self) {
        if let Some(candidate) = self.page_candidates().first().cloned() {
            self.learn(&candidate.text);
            self.push_committed(&candidate.text);
        }
        self.reset();
    }

    fn push_committed(&mut self, text: &str) {
        self.committed.push_str(text);
        self.trim_committed();
    }

    fn trim_committed(&mut self) {
        while self.committed.chars().count() > COMMITTED_LIMIT {
            let first = self
                .committed
                .chars()
                .next()
                .map(char::len_utf8)
                .unwrap_or_default();
            self.committed.drain(..first);
        }
    }

    fn learn(&mut self, text: &str) {
        if text.is_empty() || self.input.is_empty() {
            return;
        }
        *self
            .learned
            .entry((self.input.clone(), text.to_owned()))
            .or_default() += 1;
    }

    fn turn_page(&mut self, delta: isize) {
        let pages = self.candidates.len().div_ceil(PAGE_SIZE).max(1);
        let next = self.page as isize + delta;
        if next >= 0 && (next as usize) < pages {
            self.page = next as usize;
        }
    }

    fn reset(&mut self) {
        self.input.clear();
        self.candidates.clear();
        self.page = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::{Ime, Lookup, PAGE_SIZE};
    use crate::keys::{Edge, Key, KeyEvent, NamedKey};
    use crate::rime::Candidate;
    use std::time::Instant;

    /// 固定候选表：`ni` 的两个同音字故意把「泥」排在前面，用来验证学习。
    struct Fake;

    impl Lookup for Fake {
        fn lookup(&self, letters: &str, limit: usize) -> Vec<Candidate> {
            let candidates = match letters {
                "ni" => vec![("泥", "ni", -1.0), ("你", "ni", -2.0), ("拟", "ni", -3.0)],
                "nihao" => vec![("你好", "ni hao", -1.0), ("你", "ni hao", -9.0)],
                "hao" => vec![("好", "hao", -1.0)],
                _ => Vec::new(),
            };
            candidates
                .into_iter()
                .take(limit)
                .map(|(text, pinyin, score)| Candidate {
                    text: text.to_owned(),
                    pinyin: pinyin.to_owned(),
                    score,
                })
                .collect()
        }
    }

    fn ime() -> Ime<Fake> {
        Ime::with_lookup(Fake)
    }

    fn press<L: Lookup>(ime: &mut Ime<L>, key: Key) -> bool {
        ime.handle(
            KeyEvent {
                key,
                edge: Edge::Down,
            },
            Instant::now(),
        )
    }

    fn type_letters<L: Lookup>(ime: &mut Ime<L>, letters: &str) {
        for character in letters.chars() {
            assert!(press(ime, Key::Char(character)));
        }
    }

    #[test]
    fn composes_letters_and_commits_with_space() {
        let mut ime = ime();
        type_letters(&mut ime, "nihao");
        assert!(ime.composing());
        assert_eq!(ime.page_candidates()[0].text, "你好");

        assert!(press(&mut ime, Key::Named(NamedKey::Space)));
        assert!(!ime.composing());
        assert_eq!(ime.committed(), "你好");
    }

    #[test]
    fn digit_selects_candidate_on_the_page() {
        let mut ime = ime();
        type_letters(&mut ime, "ni");
        assert!(press(&mut ime, Key::Char('2')));
        assert_eq!(ime.committed(), "你");
    }

    #[test]
    fn backspace_edits_and_cancel_drops_input() {
        let mut ime = ime();
        type_letters(&mut ime, "nih");
        assert!(press(&mut ime, Key::Named(NamedKey::Backspace)));
        assert_eq!(ime.page_candidates()[0].text, "泥", "退格后回到 ni");

        assert!(press(&mut ime, Key::Named(NamedKey::Escape)));
        assert!(!ime.composing());
        assert_eq!(ime.committed(), "");
    }

    #[test]
    fn punctuation_commits_before_appending() {
        let mut ime = ime();
        type_letters(&mut ime, "ni");
        assert!(press(&mut ime, Key::Char(',')));
        assert!(!ime.composing());
        assert_eq!(ime.committed(), "泥,");
    }

    #[test]
    fn learns_the_users_choice() {
        let mut ime = ime();
        type_letters(&mut ime, "ni");
        assert!(press(&mut ime, Key::Char('2')));
        assert_eq!(ime.committed(), "你");

        type_letters(&mut ime, "ni");
        assert_eq!(
            ime.page_candidates()[0].text,
            "你",
            "选过的词下次要排到前面"
        );
    }

    #[test]
    fn drops_letters_without_candidates() {
        let mut ime = ime();
        type_letters(&mut ime, "xyz");
        assert!(ime.page_candidates().is_empty());
        assert!(press(&mut ime, Key::Named(NamedKey::Enter)));
        assert_eq!(ime.committed(), "", "只提交汉字，不把原始字母写进结果");
        assert!(!ime.composing());
    }

    #[test]
    fn ignores_non_letters_when_idle() {
        let mut ime = ime();
        assert!(!press(&mut ime, Key::Named(NamedKey::Backspace)));
        assert!(!press(&mut ime, Key::Char('1')));
        assert!(!press(&mut ime, Key::Named(NamedKey::LeftControl)));
        assert!(!ime.composing());
    }

    #[test]
    fn pages_through_candidates() {
        struct Many;
        impl Lookup for Many {
            fn lookup(&self, _: &str, limit: usize) -> Vec<Candidate> {
                (0..limit)
                    .map(|index| Candidate {
                        text: format!("c{index}"),
                        pinyin: "ni".to_owned(),
                        score: -(index as f64),
                    })
                    .collect()
            }
        }

        let mut ime = Ime::with_lookup(Many);
        type_letters(&mut ime, "ni");
        assert_eq!(ime.page_candidates()[0].text, "c0");
        press(&mut ime, Key::Char('='));
        assert_eq!(ime.page_candidates()[0].text, format!("c{PAGE_SIZE}"));
        press(&mut ime, Key::Char('-'));
        assert_eq!(ime.page_candidates()[0].text, "c0");
    }

    /// 需要本机存在 librime 数据（`docs/reference` 或 `ROXY_RIME_DATA`）。
    #[test]
    #[ignore = "需要本机存在 librime 的 luna_pinyin 词典数据"]
    fn replays_input_md_through_the_engine() {
        let mut ime = Ime::new();
        for character in "nihao1".chars() {
            ime.handle(
                KeyEvent {
                    key: Key::Char(character),
                    edge: Edge::Down,
                },
                Instant::now(),
            );
        }
        assert_eq!(ime.committed(), "你好");

        // 1 既是声调数字，也是「选第一条」：doc/input.md 的写法正好逐词提交。
        for character in "woxianzai1yao1pinyin1zhuan1wenzi1".chars() {
            ime.handle(
                KeyEvent {
                    key: Key::Char(character),
                    edge: Edge::Down,
                },
                Instant::now(),
            );
        }
        assert!(ime.committed().ends_with("我现在要拼音转文字"));
    }
}
