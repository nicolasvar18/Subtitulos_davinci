//! Phrase boundaries in writing that has no spaces between words.
//!
//! Japanese, Chinese and Thai give a line breaker nothing to go by, and a
//! break inside a word is hard to read. The BudouX models (`budoux/`, about
//! 170 KB) are small tables of weights for the characters around a position.
//! It is a boundary when the weights that apply add up to more than half of
//! everything in the table.

use once_cell::sync::Lazy;
use std::cmp::Ordering;
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PhraseModel {
    Japanese,
    SimplifiedChinese,
    TraditionalChinese,
    Thai,
}

/// Each table's name, where its characters start from the position, and how
/// many it looks at.
const TABLES: [(&str, isize, usize); 13] = [
    ("UW1", -3, 1),
    ("UW2", -2, 1),
    ("UW3", -1, 1),
    ("UW4", 0, 1),
    ("UW5", 1, 1),
    ("UW6", 2, 1),
    ("BW1", -2, 2),
    ("BW2", -1, 2),
    ("BW3", 0, 2),
    ("TW1", -3, 3),
    ("TW2", -2, 3),
    ("TW3", -1, 3),
    ("TW4", 0, 3),
];

type Key = [char; 3];

struct Weights {
    tables: Vec<HashMap<Key, i32>>,
    total: i32,
}

fn key(chars: impl Iterator<Item = char>) -> Key {
    let mut key = ['\0'; 3];
    for (slot, c) in key.iter_mut().zip(chars) {
        *slot = c;
    }
    key
}

impl Weights {
    fn parse(json: &str) -> Self {
        let model: HashMap<String, HashMap<String, i32>> =
            serde_json::from_str(json).expect("a bundled phrase model is valid JSON");
        let tables = TABLES
            .iter()
            .map(|(name, _, _)| {
                let table = model.get(*name).into_iter().flatten();
                table.map(|(text, weight)| (key(text.chars()), *weight)).collect()
            })
            .collect();
        let total = model.values().flat_map(HashMap::values).sum();
        Self { tables, total }
    }

    /// Above zero for a boundary before `chars[index]`; the further below, the
    /// less likely.
    fn score(&self, chars: &[char], index: usize) -> i32 {
        let applying: i32 = TABLES
            .iter()
            .zip(&self.tables)
            .filter_map(|((_, offset, len), table)| {
                let from = index.checked_add_signed(*offset)?;
                table.get(&key(chars.get(from..from + len)?.iter().copied()))
            })
            .sum();
        2 * applying - self.total
    }
}

static JAPANESE: Lazy<Weights> = Lazy::new(|| Weights::parse(include_str!("budoux/ja.json")));
static SIMPLIFIED_CHINESE: Lazy<Weights> = Lazy::new(|| Weights::parse(include_str!("budoux/zh-hans.json")));
static TRADITIONAL_CHINESE: Lazy<Weights> = Lazy::new(|| Weights::parse(include_str!("budoux/zh-hant.json")));
static THAI: Lazy<Weights> = Lazy::new(|| Weights::parse(include_str!("budoux/th.json")));

/// How likely a phrase starts at each character: above zero is a boundary.
pub(super) fn phrase_scores(model: PhraseModel, chars: &[char]) -> Vec<i32> {
    let weights = match model {
        PhraseModel::Japanese => &*JAPANESE,
        PhraseModel::SimplifiedChinese => &*SIMPLIFIED_CHINESE,
        PhraseModel::TraditionalChinese => &*TRADITIONAL_CHINESE,
        PhraseModel::Thai => &*THAI,
    };
    (0..chars.len()).map(|index| if index == 0 { i32::MAX } else { weights.score(chars, index) }).collect()
}

/// Which Chinese model suits a text, going by the characters that only one of
/// the two standards uses. `None` when it has as many of each.
pub(super) fn chinese_model(text: &str) -> Option<PhraseModel> {
    const TRADITIONAL: &str = "這個們來時會國說過對還後學沒為與開關點經現發無麼裡見長門問間體樣機並從讓給將應當實頭動種幾歲聽話錢買賣車電";
    const SIMPLIFIED: &str = "这个们来时会国说过对还后学没为与开关点经现发无么里见长门问间体样机并从让给将应当实头动种几岁听话钱买卖车电";
    let count = |set: &str, other: &str| text.chars().filter(|c| set.contains(*c) && !other.contains(*c)).count();
    match count(TRADITIONAL, SIMPLIFIED).cmp(&count(SIMPLIFIED, TRADITIONAL)) {
        Ordering::Greater => Some(PhraseModel::TraditionalChinese),
        Ordering::Less => Some(PhraseModel::SimplifiedChinese),
        Ordering::Equal => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn phrases(model: PhraseModel, text: &str) -> String {
        let chars: Vec<char> = text.chars().collect();
        let mut out = String::new();
        for (c, score) in chars.iter().zip(phrase_scores(model, &chars)) {
            if score > 0 && !out.is_empty() {
                out.push('|');
            }
            out.push(*c);
        }
        out
    }

    /// What BudouX itself gives for these sentences.
    #[test]
    fn phrases_match_the_reference_implementation() {
        for (model, expected) in [
            (PhraseModel::Japanese, "私たちに|とって、|超人主義は|最も|重要な|課題であり、|社会の|進化に|不可欠な|ものです。"),
            (PhraseModel::Japanese, "今日は|いい|天気なので|公園に|行きましょう"),
            (PhraseModel::SimplifiedChinese, "我们|需要|在|明天|早上|八点|之前|完成|这个|项目|的|所有|工作"),
            (PhraseModel::TraditionalChinese, "我們|需要|在|明天|早上|八點|之前|完成|這個|項目"),
            (PhraseModel::Thai, "วัน|นี้|อากาศ|ดี|มาก|เรา|ไป|เที่ยว|ทะเล|กัน|เถอะ"),
        ] {
            assert_eq!(phrases(model, &expected.replace('|', "")), expected);
        }
        assert!(phrase_scores(PhraseModel::Thai, &[]).is_empty());
    }

    #[test]
    fn chinese_standard_is_read_from_the_text() {
        assert_eq!(chinese_model("這是一個篇章的結束，也是新篇章的開始。"), Some(PhraseModel::TraditionalChinese));
        assert_eq!(chinese_model("这是一个篇章的结束，也是新篇章的开始。"), Some(PhraseModel::SimplifiedChinese));
        assert_eq!(chinese_model("你好"), None);
    }
}
