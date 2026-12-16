//! 大文字・小文字を変える（`gu` `gU` `g~` `g?`、Visual の `u` `U` `~`、Normal の `~`）

use unicode_segmentation::UnicodeSegmentation as _;

use crate::pattern::{lower, upper};

/// 大文字・小文字の変え方
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Case {
    Lower,
    Upper,
    Toggle,
    /// ASCII の英字を 13 文字ずらす（`g?`）
    Rot13,
}

/// 文字列の大文字・小文字を変える。Neovim の `swapchar` と同じく、書記素ごとに最初の文字だけを 1 文字どうしの対応で
/// 変える（結合文字はそのまま）。大文字にできる文字は小文字として扱う。`Rot13` は ASCII の英字だけを 13 文字ずらす
#[must_use]
pub fn convert_case(case: Case, text: &str) -> String {
    let convert: fn(char) -> char = match case {
        Case::Upper => upper,
        Case::Lower => |ch| if upper(ch) == ch { lower(ch) } else { ch },
        Case::Rot13 => rot13,
        Case::Toggle => |ch| match upper(ch) {
            unchanged if unchanged == ch => lower(ch),
            changed => changed,
        },
    };
    let mut converted = String::with_capacity(text.len());
    for grapheme in text.graphemes(true) {
        let mut chars = grapheme.chars();
        converted.extend(chars.next().map(convert));
        converted.extend(chars);
    }
    converted
}

/// ASCII の英字を 13 文字ずらす（ほかの文字は変えない。2 回で元に戻る）
const fn rot13(ch: char) -> char {
    let base = match ch {
        'a'..='z' => b'a',
        'A'..='Z' => b'A',
        _ => return ch,
    };
    // 英字なので 1 バイト
    let byte = ch as u8;
    ((byte - base + 13) % 26 + base) as char
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    proptest! {
        /// 大文字・小文字を 2 回入れ替えると、ASCII は元に戻る
        #[test]
        fn toggle_case_twice_is_identity_for_ascii(text in "[a-zA-Z0-9 _.-]{0,30}") {
            let toggle = |text: &str| convert_case(Case::Toggle, text);
            prop_assert_eq!(toggle(&toggle(&text)), text);
        }

        /// rot13 を 2 回すると元に戻る
        #[test]
        fn rot13_twice_is_identity(text in "\\PC{0,30}") {
            let rot13 = |text: &str| convert_case(Case::Rot13, text);
            prop_assert_eq!(rot13(&rot13(&text)), text);
        }
    }
}
