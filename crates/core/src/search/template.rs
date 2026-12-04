//! 置換文字列。次の規則で読む。
//!
//! - `$` のあとの数字はキャプチャグループの参照（`$0` は一致した全体）。
//!   読む桁数は、グループの数を 10 進で書いたときの桁数まで（グループが 9 個以下なら 1 桁だけ。
//!   `$12` は「`$1` と `2`」）。ないグループや一致しなかったグループは空文字列になる。
//! - `$` のあとが数字でなければ、`$` はそのまま。
//! - `\` は次の 1 文字をそのまま出す（`\$` → `$`、`\\` → `\`、`\1` → `1`）。末尾の `\` は消える。
//! - `&` に特別な意味はない（Vim の `:s` の `\1` `&` は、Vim の側でこの書き方に直してから渡す）。
//!
//! `regex` crate の `Captures::expand`（`$name` `${1}` を受け付け、`\` で逃がさない）とは規則が違うので使わない。

use regex::Captures;

/// 読み取り済みの置換文字列。
///
/// Parse, Don't Validate: 置換のたびに文字列を読み直さず、[`super::SearchQuery::replacement`] で
/// 一度だけ「文字列」と「グループの参照」の並びに読む。どんな文字列も読めるので、作るのは total function。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Replacement {
    pieces: Vec<Piece>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Piece {
    Text(String),
    Group(usize),
}

impl Replacement {
    /// 文字どおりに入れる置換文字列
    pub(super) fn literal(text: &str) -> Self {
        Self {
            pieces: vec![Piece::Text(text.to_string())],
        }
    }

    /// テンプレートとして読む。`group_count` は `$0` を除くキャプチャグループの数。
    pub(super) fn template(template: &str, group_count: usize) -> Self {
        let max_digits = digit_count(group_count);
        let mut pieces = Vec::new();
        let mut text = String::new();
        let mut chars = template.chars().peekable();
        while let Some(ch) = chars.next() {
            match ch {
                '\\' => text.extend(chars.next()),
                '$' if chars.peek().is_some_and(char::is_ascii_digit) => {
                    let mut group = 0usize;
                    for _ in 0..max_digits {
                        let Some(digit) = chars.next_if(char::is_ascii_digit) else {
                            break;
                        };
                        group = group * 10 + (digit as usize - '0' as usize);
                    }
                    if !text.is_empty() {
                        pieces.push(Piece::Text(std::mem::take(&mut text)));
                    }
                    pieces.push(Piece::Group(group));
                }
                _ => text.push(ch),
            }
        }
        if !text.is_empty() {
            pieces.push(Piece::Text(text));
        }
        Self { pieces }
    }

    /// 一致した箇所に入れる文字列
    pub(super) fn expand(&self, captures: &Captures<'_>) -> String {
        self.pieces
            .iter()
            .map(|piece| match piece {
                Piece::Text(text) => text.as_str(),
                Piece::Group(group) => captures.get(*group).map_or("", |found| found.as_str()),
            })
            .collect()
    }
}

/// 10 進の桁数（0 は 1 桁）
fn digit_count(value: usize) -> usize {
    std::iter::successors(Some(value), |rest| (*rest >= 10).then_some(rest / 10)).count()
}

#[cfg(test)]
mod tests {
    use super::*;
    use regex::Regex;

    fn expanded(pattern: &str, text: &str, template: &str) -> String {
        let regex = Regex::new(pattern).unwrap();
        let captures = regex.captures(text).unwrap();
        Replacement::template(template, regex.captures_len() - 1).expand(&captures)
    }

    #[test]
    fn group_references() {
        assert_eq!(
            expanded(r"(\w+)@(\w+)", "a@b", "$2 at $1 ($0)"),
            "b at a (a@b)"
        );
    }

    #[test]
    fn backslash_escapes_next_char() {
        assert_eq!(expanded("(a)", "a", r"\$1 \\ \1 &"), r"$1 \ 1 &");
        assert_eq!(expanded("(a)", "a", "x\\"), "x");
    }

    #[test]
    fn dollar_without_digits_is_literal() {
        assert_eq!(expanded("a", "a", "$ $x ${0}"), "$ $x ${0}");
    }

    #[test]
    fn reads_digits_up_to_group_count_width() {
        // グループが 1 個なら `$12` は `$1` と `2`
        assert_eq!(expanded("(a)", "a", "$12"), "a2");
        // グループが 12 個なら 2 桁まで読む
        let pattern = "(a)(b)(c)(d)(e)(f)(g)(h)(i)(j)(k)(l)";
        assert_eq!(expanded(pattern, "abcdefghijkl", "$12$1"), "la");
        assert_eq!(expanded(pattern, "abcdefghijkl", "$123"), "l3");
    }

    #[test]
    fn missing_or_unmatched_group_is_empty() {
        assert_eq!(expanded("(a)", "a", "[$5]"), "[]");
        assert_eq!(expanded("(a)|(b)", "a", "[$2]"), "[]");
    }

    #[test]
    fn digit_count_of_numbers() {
        assert_eq!(digit_count(0), 1);
        assert_eq!(digit_count(9), 1);
        assert_eq!(digit_count(10), 2);
        assert_eq!(digit_count(123), 3);
    }

    proptest::proptest! {
        /// `\` と `$` を含まない置換文字列は、そのまま入る
        #[test]
        fn replacement_without_symbols_is_literal(text in "[^\\\\$]{0,20}", groups in 0usize..20) {
            proptest::prop_assert_eq!(
                Replacement::template(&text, groups),
                if text.is_empty() {
                    Replacement { pieces: Vec::new() }
                } else {
                    Replacement::literal(&text)
                }
            );
        }
    }
}
