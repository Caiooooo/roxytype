//! 拼音输入法的词典后端。
//!
//! 不链接 librime 的 C++ 库，而是读取随 librime 分发的两份纯文本，按 Rime 的思路
//! 做音节切分与候选打分：
//!
//! - `luna_pinyin.dict.yaml`：汉字到读音的映射，用来得到合法音节；
//! - `essay.txt`：预设词频表，用来给候选打分。
//!
//! 词典默认在编译期内嵌（`assets/rime`），exe 复制到任何目录都能直接用拼音。
//! 运行时仍按以下顺序查找外部数据，找到就优先使用，方便替换词典：
//!
//! 1. `ROXY_RIME_DATA` 指向的目录；
//! 2. 可执行文件附近的 `data/rime`、`docs/reference/librime-master/data/minimal`；
//! 3. 工作目录下的同名目录。
//!
//! 外部数据都不存在时退回内置词典，所以候选列表不会因为 exe 被移动而变空。

mod lexicon;

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use lexicon::Lexicon;

/// 一条候选。
#[derive(Clone, Debug, PartialEq)]
pub struct Candidate {
    /// 提交的文本（简体）。
    pub text: String,
    /// 切分后的读音，作为候选注释显示。
    pub pinyin: String,
    /// unigram 分数，越大越靠前。
    pub score: f64,
}

/// 取拼音 `letters` 的前 `limit` 个候选。
///
/// `letters` 必须只含小写 ASCII 字母；其他输入返回空列表。
pub fn candidates(letters: &str, limit: usize) -> Vec<Candidate> {
    data().lexicon.candidates(letters, limit)
}

/// 提前加载词典，避免第一次按键时才解析几 MB 的词频表。
pub fn warm_up() {
    let _ = data();
}

fn data() -> &'static RimeData {
    static DATA: OnceLock<RimeData> = OnceLock::new();
    DATA.get_or_init(RimeData::discover)
}

/// 内置词典，来源是 librime 自带的最小数据，许可证见 `assets/rime/LICENSE`。
const EMBEDDED_DICT: &str = include_str!("../../assets/rime/luna_pinyin.dict.yaml");
const EMBEDDED_ESSAY: &str = include_str!("../../assets/rime/essay.txt");

struct RimeData {
    lexicon: Lexicon,
}

impl RimeData {
    fn discover() -> Self {
        for directory in candidate_dirs() {
            let dict = directory.join("luna_pinyin.dict.yaml");
            let essay = directory.join("essay.txt");
            if !dict.is_file() || !essay.is_file() {
                continue;
            }
            match Self::load(&dict, &essay) {
                Ok(data) => {
                    eprintln!("rime: 已加载外部拼音词典 {}", directory.display());
                    return data;
                }
                Err(error) => eprintln!("rime: 读取 {} 失败：{error}", directory.display()),
            }
        }
        eprintln!("rime: 未找到外部词典，使用内置拼音词典");
        Self::embedded()
    }

    fn load(dict: &Path, essay: &Path) -> std::io::Result<Self> {
        let dict = fs::read_to_string(dict)?;
        let essay = fs::read_to_string(essay)?;
        Ok(Self {
            lexicon: Lexicon::build(&dict, &essay),
        })
    }

    fn embedded() -> Self {
        Self {
            lexicon: Lexicon::build(EMBEDDED_DICT, EMBEDDED_ESSAY),
        }
    }
}

/// 按优先级列出可能存放 Rime 数据的目录，保持顺序去重。
fn candidate_dirs() -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut push = |path: PathBuf| {
        if !found.contains(&path) {
            found.push(path);
        }
    };

    if let Some(path) = env::var_os("ROXY_RIME_DATA") {
        push(PathBuf::from(path));
    }

    if let Ok(executable) = env::current_exe() {
        for ancestor in executable.ancestors().skip(1).take(4) {
            push(ancestor.join("data").join("rime"));
            push(reference_dir(ancestor));
        }
    }

    if let Ok(current) = env::current_dir() {
        push(current.join("data").join("rime"));
        push(reference_dir(&current));
    }

    found
}

fn reference_dir(base: &Path) -> PathBuf {
    base.join("docs")
        .join("reference")
        .join("librime-master")
        .join("data")
        .join("minimal")
}

#[cfg(test)]
mod tests {
    use super::{RimeData, lexicon::Lexicon};

    /// 与 `luna_pinyin.dict.yaml` 同格式的小词典。
    const DICT: &str = "\
# Rime dictionary
---
name: test
...
你\tni
泥\tni
我\two
好\thao
现\txian
現\txian
在\tzai
要\tyao
拼\tpin
音\tyin
言\tyin\t0%
转\tzhuan
轉\tzhuan
文\twen
字\tzi
先\txian
";

    // 词频比例参考真实的 essay.txt：用一条大词频把总频次拉到同一量级，
    // 否则 unigram 的整词惩罚会偏小，逐字匹配反而会赢。
    const ESSAY: &str = "\
的\t203000000
我\t1000000
你\t900000
泥\t300000
好\t400000
在\t900000
要\t400000
先\t80000
拼\t3088
音\t4125
言\t5336
現在\t246842
你好\t21493
拼音\t3332
文字\t12587
轉\t17525
";

    fn lexicon() -> Lexicon {
        Lexicon::build(DICT, ESSAY)
    }

    #[test]
    fn ranks_whole_words_before_characters() {
        let candidates = lexicon().candidates("nihao", 5);
        assert_eq!(candidates[0].text, "你好");
        assert_eq!(candidates[0].pinyin, "ni hao");
        assert!(candidates.len() >= 2, "同音词也要作为候选列出");
    }

    #[test]
    fn returns_several_candidates_per_syllable() {
        let candidates = lexicon().candidates("ni", 5);
        assert!(candidates.len() >= 2, "同音字要都列出来");
        assert_eq!(candidates[0].text, "你");
        assert!(candidates.iter().any(|candidate| candidate.text == "泥"));
    }

    #[test]
    fn ignores_zero_percent_readings() {
        let candidates = lexicon().candidates("yin", 5);
        assert_eq!(candidates[0].text, "音", "0% 的「言」不应抢走「音」");
        assert!(!candidates.iter().any(|candidate| candidate.text == "言"));
    }

    #[test]
    fn keeps_the_unfinished_tail() {
        let candidates = lexicon().candidates("nih", 5);
        assert!(candidates.iter().any(|candidate| candidate.text == "你h"));
    }

    #[test]
    fn rejects_non_letters() {
        assert!(lexicon().candidates("ni1", 5).is_empty());
        assert!(lexicon().candidates("NI", 5).is_empty());
        assert!(lexicon().candidates("", 5).is_empty());
    }

    /// 内置词典随二进制分发，exe 移动到任何目录都应能出候选。
    #[test]
    fn embedded_dictionary_matches_expected_sentences() {
        let data = RimeData::embedded();
        assert_eq!(data.lexicon.candidates("nihao", 1)[0].text, "你好");
        assert_eq!(data.lexicon.candidates("shurufa", 1)[0].text, "输入法");
        assert_eq!(
            data.lexicon.candidates("woxianzaiyaopinyinzhuanwenzi", 1)[0].text,
            "我现在要拼音转文字"
        );
    }
}
