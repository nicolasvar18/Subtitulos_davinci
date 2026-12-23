//! One script for Chinese. Whisper writes it in simplified or traditional characters as
//! it pleases, even within one video.

use once_cell::sync::Lazy;
use std::collections::HashMap;

/// A traditional character and its simplified one.
static SIMPLIFIED: Lazy<HashMap<char, char>> = Lazy::new(|| {
    include_str!("opencc/simplified.txt")
        .lines()
        .filter_map(|pair| {
            let mut characters = pair.chars();
            Some((characters.next()?, characters.next()?))
        })
        .collect()
});

pub fn simplified(text: &str) -> String {
    text.chars().map(|c| SIMPLIFIED.get(&c).copied().unwrap_or(c)).collect()
}

pub fn has_traditional(text: &str) -> bool {
    text.chars().any(|c| SIMPLIFIED.contains_key(&c))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn traditional_characters_become_simplified() {
        assert_eq!(simplified("執政黨西南非洲人民組織"), "执政党西南非洲人民组织");
        assert_eq!(simplified("當時來自德國、美國"), "当时来自德国、美国");
        assert!(has_traditional("執政黨"));
    }

    #[test]
    fn simplified_text_and_other_scripts_stay() {
        for text in ["这里几乎都是沙滩，游泳很安全。", "乾隆皇帝", "著名的iPhone 15", "Ñandú"] {
            assert_eq!(simplified(text), text);
            assert!(!has_traditional(text), "{text}");
        }
    }

    #[test]
    fn converting_twice_changes_nothing_more() {
        assert_eq!(SIMPLIFIED.len(), 3221 - 1, "a line of the table is missing or repeated");
        let changes_again: Vec<_> = SIMPLIFIED.values().filter(|c| SIMPLIFIED.contains_key(c)).collect();
        assert_eq!(changes_again, [&'苧'], "only 薴, of a plant that nobody names");
    }
}
