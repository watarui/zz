//! AI の結果を、テキストの置き換えと置き換え後の選択に直す。
//!
//! 状態に触れない純粋関数としてここに置き、
//! 結果は effects as data（[`Edit`]: 置き換えと選択の値）で返す。
//! ビジュアルモードを抜ける・ステータスに出すのは呼ぶ側の仕事。
//! 範囲はすべて UTF-8 のバイトオフセット。

use std::ops::Range;

use crate::i18n::Message;

/// テキストの一部の置き換え。`range` は置き換える前のテキストでの範囲。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Replacement {
    pub range: Range<usize>,
    pub text: String,
}

/// 置き換えた後の選択。カーソルだけか範囲を選ぶかで扱いが違うので sum type にした。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SelectionAfter {
    /// カーソルだけ（範囲を選ばない）
    Cursor(usize),
    /// 置き換えた範囲をそれぞれ選ぶ（置き換えた後のテキストでの範囲）
    Ranges(Vec<Range<usize>>),
}

/// 置き換え（前から順、重ならない）と、その後の選択
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edit {
    pub replacements: Vec<Replacement>,
    pub selection: SelectionAfter,
}

impl Edit {
    /// `text` に置き換えを当てた結果。画面側がエディタコンポーネントに渡す代わりに、テストで結果を確かめるのにも使う。
    #[must_use]
    pub fn apply(&self, text: &str) -> String {
        let (mut output, rest) = self.replacements.iter().fold(
            (String::with_capacity(text.len()), 0),
            |(mut output, from), replacement| {
                output.push_str(text.get(from..replacement.range.start).unwrap_or_default());
                output.push_str(&replacement.text);
                (output, replacement.range.end)
            },
        );
        output.push_str(text.get(rest..).unwrap_or_default());
        output
    }

    /// 置き換えを 1 つにまとめる（最初の置き換えの先頭から最後の置き換えの末尾まで）。
    ///
    /// エディタコンポーネントは 1 回の置き換えを 1 回の「元に戻す」にするので、複数の置き換えも
    /// 1 回で戻せるように、まとめてから渡す。置き換えがなければ `None`。
    #[must_use]
    pub fn merged(&self, text: &str) -> Option<Replacement> {
        let first = self.replacements.first()?;
        let last = self.replacements.last()?;
        let range = first.range.start..last.range.end;
        let inner = Self {
            replacements: self
                .replacements
                .iter()
                .map(|replacement| Replacement {
                    range: replacement.range.start - range.start
                        ..replacement.range.end - range.start,
                    text: replacement.text.clone(),
                })
                .collect(),
            selection: SelectionAfter::Cursor(0),
        };
        let text = inner.apply(text.get(range.clone()).unwrap_or_default());
        Some(Replacement { range, text })
    }
}

/// AI の結果を適用できなかった（頼んだ後にテキストが変わった）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextChanged;

impl TextChanged {
    /// 利用者に見せる文（Shell が今の言語にする）
    #[must_use]
    #[expect(
        clippy::unused_self,
        reason = "ほかのエラー型と同じ呼び方（`error.message()`）にそろえる"
    )]
    pub const fn message(self) -> Message {
        Message::new("The text has changed, so the result was not applied")
    }
}

/// 英語の文
impl std::fmt::Display for TextChanged {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.message())
    }
}

impl std::error::Error for TextChanged {}

/// AI の書き換えの結果を `range` に入れる。カーソルは入れた文字の先頭に置く。
///
/// # Errors
///
/// `range` の今の中身が、AI に渡したとき（`original`）と違えば [`TextChanged`] を返す。
pub(crate) fn ai_result_edit(
    text: &str,
    range: Range<usize>,
    original: &str,
    replacement: String,
) -> Result<Edit, TextChanged> {
    if text.get(range.clone()) != Some(original) {
        return Err(TextChanged);
    }
    let start = range.start;
    Ok(Edit {
        replacements: vec![Replacement {
            range,
            text: replacement,
        }],
        selection: SelectionAfter::Cursor(start),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn replacement(range: Range<usize>, text: &str) -> Replacement {
        Replacement {
            range,
            text: text.to_string(),
        }
    }

    #[test]
    fn applies_replacements_in_order() {
        let edit = Edit {
            replacements: vec![replacement(0..3, "<あ>"), replacement(4..8, "x")],
            selection: SelectionAfter::Cursor(0),
        };
        assert_eq!(edit.apply("あ,😀"), "<あ>,x");
    }

    #[test]
    fn applies_ai_result() {
        assert_eq!(
            ai_result_edit("hello world", 6..11, "world", "zz".to_string()),
            Ok(Edit {
                replacements: vec![replacement(6..11, "zz")],
                selection: SelectionAfter::Cursor(6),
            })
        );
        let changed = ai_result_edit("hello world", 6..11, "WORLD", "x".to_string());
        assert_eq!(changed, Err(TextChanged));
        assert_eq!(
            TextChanged.to_string(),
            "The text has changed, so the result was not applied"
        );
        assert_eq!(
            ai_result_edit("hello", 3..9, "lo", "x".to_string()),
            Err(TextChanged),
            "テキストの外"
        );
    }

    proptest! {
        /// まとめた置き換えを当てても、1 つずつ当てたのと同じ結果になる
        #[test]
        fn merged_replacement_gives_same_result(
            text in "[a-z,]{0,30}",
            raw in prop::collection::vec((0usize..30, 0usize..30, "[a-zあ]{0,3}"), 1..5),
        ) {
            // 重ならない範囲にする
            let mut bounds: Vec<usize> =
                raw.iter().flat_map(|(a, b, _)| [*a, *b]).map(|n| n.min(text.len())).collect();
            bounds.sort_unstable();
            let replacements = bounds
                .chunks(2)
                .zip(&raw)
                .map(|(pair, (_, _, inserted))| replacement(pair[0]..pair[1], inserted))
                .collect();
            let edit = Edit { replacements, selection: SelectionAfter::Cursor(0) };
            let single = Edit {
                replacements: vec![edit.merged(&text).unwrap()],
                selection: SelectionAfter::Cursor(0),
            };
            prop_assert_eq!(single.apply(&text), edit.apply(&text));
        }
    }

    #[test]
    fn nothing_to_merge_without_replacements() {
        let edit = Edit {
            replacements: Vec::new(),
            selection: SelectionAfter::Cursor(0),
        };
        assert_eq!(edit.merged("abc"), None);
    }
}
