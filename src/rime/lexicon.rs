//! 用 Rime 的词典数据构建「拼音 → 汉字」词图。
//!
//! 输入两份 librime 自带文本：
//! - `luna_pinyin.dict.yaml`：汉字到读音的映射，用来得到合法音节；
//! - `essay.txt`：预设词频表，词频只用于给候选打分。
//!
//! 打分是最简单的 unigram 语言模型：`ln(词频) - ln(总词频)`。每多一个词条就多减一次
//! `ln(总词频)`，所以只要整词词频不算太低，整词匹配就会胜过逐字匹配。
//!
//! 输出不是「最优一条」而是按分数取前 N 条：输入法需要把同音词都列为候选，
//! 由用户挑选并学习。

use std::collections::{HashMap, HashSet};

use crate::rime::Candidate;

/// 词图里最多接受几个字的词条。
const MAX_WORD_CHARS: usize = 4;
/// 多音字组合的上限，避免个别词条把组合数撑爆。
const MAX_READING_COMBOS: usize = 32;
/// 每个读音最多保留多少个同音词。
const MAX_WORDS_PER_NODE: usize = 8;
/// 每个输入位置最多保留多少条切分假设。
const BEAM: usize = 24;

struct Node {
    children: Vec<(Box<str>, u32)>,
    /// 这个读音下的同音词，按词频从高到低。
    words: Vec<(String, f64)>,
}

impl Node {
    fn empty() -> Self {
        Self {
            children: Vec::new(),
            words: Vec::new(),
        }
    }
}

/// 一条覆盖了部分输入的分词假设。
#[derive(Clone)]
struct Hypothesis {
    score: f64,
    /// 已经切出的词，以及它们对应的读音（用空格分隔）。
    words: Vec<(String, String)>,
}

impl Hypothesis {
    fn extend(&self, word: &str, syllables: &[&str], score: f64) -> Self {
        let mut words = self.words.clone();
        words.push((word.to_owned(), syllables.join(" ")));
        Self {
            score: self.score + score,
            words,
        }
    }

    fn text(&self) -> String {
        self.words.iter().map(|(word, _)| word.as_str()).collect()
    }

    fn pinyin(&self) -> String {
        self.words
            .iter()
            .map(|(_, reading)| reading.as_str())
            .collect::<Vec<_>>()
            .join(" ")
    }
}

pub(crate) struct Lexicon {
    nodes: Vec<Node>,
}

impl Lexicon {
    /// 从词典与词频表构建词图。解析失败的行直接跳过，不阻止其余数据生效。
    pub(crate) fn build(dict: &str, essay: &str) -> Self {
        let readings = parse_readings(dict);
        let (essay_words, total) = parse_essay(essay);
        let ln_total = total.max(1.0).ln();

        // 同一个读音下保留多个同音词：输入法要把它们都列为候选，由用户挑选。
        let mut entries: HashMap<String, Vec<(String, f64)>> = HashMap::new();
        for (word, freq) in essay_words {
            let score = (freq as f64).ln() - ln_total;
            for key in reading_keys(&word, &readings) {
                entries.entry(key).or_default().push((word.clone(), score));
            }
        }

        let mut nodes = vec![Node::empty()];
        for (key, mut words) in entries {
            let mut index = 0;
            for syllable in key.split(' ') {
                let existing = nodes[index]
                    .children
                    .iter()
                    .find(|(name, _)| name.as_ref() == syllable)
                    .map(|(_, child)| *child as usize);
                index = match existing {
                    Some(child) => child,
                    None => {
                        let child = nodes.len();
                        nodes.push(Node::empty());
                        nodes[index].children.push((syllable.into(), child as u32));
                        child
                    }
                };
            }
            words.sort_by(|a, b| b.1.total_cmp(&a.1));
            words.truncate(MAX_WORDS_PER_NODE);
            nodes[index].words = words;
        }

        Self { nodes }
    }

    /// 按分数返回最多 `limit` 个候选。
    ///
    /// 输入没有完全切完时（例如只敲了 `nih`），返回「最长可切分前缀 + 剩余字母」的组合，
    /// 与输入法在未完成音节上给出候选的行为一致。
    pub(crate) fn candidates(&self, letters: &str, limit: usize) -> Vec<Candidate> {
        if letters.is_empty() || limit == 0 || !letters.bytes().all(|c| c.is_ascii_lowercase()) {
            return Vec::new();
        }

        let bytes = letters.as_bytes();
        let mut beams: Vec<Vec<Hypothesis>> = (0..=bytes.len()).map(|_| Vec::new()).collect();
        beams[0].push(Hypothesis {
            score: 0.0,
            words: Vec::new(),
        });

        for start in 0..bytes.len() {
            // 复制而不是移走：后面「没切完」的回退还要用最长前缀的假设。
            let hypotheses = beams[start].clone();
            for hypothesis in &hypotheses {
                self.walk(start, hypothesis, bytes, &mut beams);
            }
        }

        if !beams[bytes.len()].is_empty() {
            return rank(&beams[bytes.len()], limit);
        }

        // 没切完：用最长的可切分前缀，剩余字母原样接在后面。
        let Some(tail) = (0..bytes.len()).rev().find(|at| !beams[*at].is_empty()) else {
            return Vec::new();
        };
        let remainder = &letters[tail..];
        let mut partial = rank(&beams[tail], limit);
        for candidate in &mut partial {
            candidate.text.push_str(remainder);
            candidate.pinyin.push(' ');
            candidate.pinyin.push_str(remainder);
        }
        partial
    }

    /// 从词图根节点出发，沿着匹配的音节边推进，把命中的词条记到对应的位置。
    fn walk(
        &self,
        start: usize,
        hypothesis: &Hypothesis,
        bytes: &[u8],
        beams: &mut [Vec<Hypothesis>],
    ) {
        let mut stack = vec![(0u32, 0usize, Vec::<&str>::new())];
        while let Some((node_index, consumed, syllables)) = stack.pop() {
            let at = start + consumed;
            let node = &self.nodes[node_index as usize];

            if !node.words.is_empty() {
                for (word, score) in &node.words {
                    let next = hypothesis.extend(word, &syllables, *score);
                    let beam = &mut beams[at];
                    beam.push(next);
                    beam.sort_by(|a, b| b.score.total_cmp(&a.score));
                    beam.truncate(BEAM);
                }
            }

            for (syllable, child) in &node.children {
                let end = at + syllable.len();
                if end <= bytes.len() && bytes.get(at..end) == Some(syllable.as_bytes()) {
                    let mut next = syllables.clone();
                    next.push(syllable);
                    stack.push((*child, consumed + syllable.len(), next));
                }
            }
        }
    }
}

/// 按分数排序、去重，并转成简体。
fn rank(hypotheses: &[Hypothesis], limit: usize) -> Vec<Candidate> {
    let mut ordered: Vec<&Hypothesis> = hypotheses.iter().collect();
    ordered.sort_by(|a, b| b.score.total_cmp(&a.score));

    let mut candidates = Vec::new();
    let mut seen = HashSet::new();
    for hypothesis in ordered {
        let text = hypothesis.text();
        // 繁简转换可能把不同的繁体写法压成同一个简体词，所以去重要在转换之后。
        let simplified = hanconv::t2s(&text);
        if !seen.insert(simplified.clone()) {
            continue;
        }
        candidates.push(Candidate {
            text: simplified,
            pinyin: hypothesis.pinyin(),
            score: hypothesis.score,
        });
        if candidates.len() >= limit {
            break;
        }
    }
    candidates
}

/// 解析词典：只保留「汉字 → 读音」的关系。多字词条按字对齐后同样能贡献读音。
fn parse_readings(dict: &str) -> HashMap<char, Vec<String>> {
    let mut readings: HashMap<char, Vec<String>> = HashMap::new();
    for line in dict.lines() {
        let line = line.trim_end();
        if line.is_empty() || line.starts_with('#') || matches!(line, "---" | "...") {
            continue;
        }

        let mut columns = line.split('\t');
        let (Some(word), Some(reading)) = (columns.next(), columns.next()) else {
            continue;
        };
        // 部分词条还带一个读音占比列（例如 `言 yin 0%`）；0% 的读音不参与候选，
        // 否则「yin」会被冷僻读音的「言」抢走。
        if columns.next().and_then(percentage) == Some(0.0) {
            continue;
        }

        let syllables: Vec<&str> = reading.split_whitespace().collect();
        let characters: Vec<char> = word.chars().collect();
        if syllables.is_empty() || syllables.len() != characters.len() {
            continue;
        }
        if !syllables
            .iter()
            .all(|syllable| syllable.bytes().all(|byte| byte.is_ascii_lowercase()))
        {
            continue;
        }

        for (character, syllable) in characters.into_iter().zip(syllables) {
            let list = readings.entry(character).or_default();
            if !list.iter().any(|existing| existing == syllable) {
                list.push(syllable.to_owned());
            }
        }
    }
    readings
}

/// 解析词典第三列的读音占比（`97.93%`）。
fn percentage(column: &str) -> Option<f64> {
    column.trim().strip_suffix('%')?.trim().parse().ok()
}

/// 解析词频表，返回可用的词条和全部词频之和（用于 unigram 归一化）。
fn parse_essay(essay: &str) -> (Vec<(String, u64)>, f64) {
    let mut words = Vec::new();
    let mut total = 0u64;
    for line in essay.lines() {
        let Some((word, frequency)) = line.split_once('\t') else {
            continue;
        };
        let Ok(frequency) = frequency.trim().parse::<u64>() else {
            continue;
        };
        total = total.saturating_add(frequency);
        let characters = word.chars().count();
        if frequency > 0 && (1..=MAX_WORD_CHARS).contains(&characters) {
            words.push((word.to_owned(), frequency));
        }
    }
    (words, total as f64)
}

/// 枚举一个词的所有读音组合，用空格连接成词图键。
fn reading_keys(word: &str, readings: &HashMap<char, Vec<String>>) -> Vec<String> {
    let mut combos = vec![String::new()];
    for character in word.chars() {
        let Some(list) = readings.get(&character) else {
            return Vec::new();
        };
        if list.is_empty() {
            return Vec::new();
        }

        let mut next = Vec::with_capacity(combos.len() * list.len());
        for base in &combos {
            for reading in list {
                if base.is_empty() {
                    next.push(reading.clone());
                } else {
                    next.push(format!("{base} {reading}"));
                }
            }
        }
        next.truncate(MAX_READING_COMBOS);
        combos = next;
    }
    combos
}
