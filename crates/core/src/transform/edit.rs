//! 生成・変換と AI の結果を、テキストの置き換えと置き換え後の選択に直す。
//!
//! 状態に触れない純粋関数としてここに置き、
//! 結果は effects as data（[`Edit`]: 置き換えと選択の値）で返す。
//! ビジュアルモードを抜ける・ステータスに出す・ビープは呼ぶ側の仕事。
//! 範囲はすべて UTF-8 のバイトオフセット。

// 範囲を 1 つだけ持つ Vec を、わざと作っている（選択が 1 つの場合）
#![allow(clippy::single_range_in_vec_init)]

use std::ops::Range;

use super::text_transform::{Environment, TextTransform, TransformError};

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
    /// `text` に置き換えを当てた結果。画面側がエディタ部品に渡す代わりに、テストで結果を確かめるのにも使う。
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
    /// エディタ部品は 1 回の置き換えを 1 回の「元に戻す」にするので、複数の範囲の生成・変換も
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

/// 置き換えが 1 か所のとき、カーソルをどこに置くか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Cursor {
    /// 入れた文字の先頭（変換・AI の結果）
    Start,
    /// 入れた文字の後ろ（生成。続けて打てるように）
    End,
}

/// 選択範囲に生成・変換をかける。
///
/// - `selections` が空なら `current`（今の選択）を使う。範囲はテキストの中に収め、文字の境目にそろえる。
/// - 変換は、どれも何も選んでいなければファイル全体にかける。
/// - 置き換えが 1 か所なら、生成は入れた文字の後ろ、変換は先頭にカーソルを置く。
///   複数なら置き換えたそれぞれを選ぶ。
///
/// # Errors
///
/// 変換できなかったときは [`TransformError`] を返す（テキストは変えない）。
pub fn transform_edit(
    transform: TextTransform,
    text: &str,
    selections: &[Range<usize>],
    current: Range<usize>,
    environment: &Environment,
) -> Result<Edit, TransformError> {
    let mut ranges: Vec<Range<usize>> = if selections.is_empty() {
        vec![clamp(text, &current)]
    } else {
        selections.iter().map(|range| clamp(text, range)).collect()
    };
    ranges.sort_by_key(|range| range.start);
    let cursor = match transform {
        TextTransform::Generate(_) => Cursor::End,
        TextTransform::Convert(_) => {
            // 変換は、選択していなければファイル全体
            if ranges.iter().all(Range::is_empty) {
                ranges = vec![0..text.len()];
            }
            Cursor::Start
        }
    };
    let inputs: Vec<&str> = ranges
        .iter()
        .map(|range| text.get(range.clone()).unwrap_or_default())
        .collect();
    let outputs = transform.apply(&inputs, environment)?;
    Ok(replace(ranges, outputs, cursor))
}

/// AI の結果を適用できなかった（頼んだ後にテキストが変わった）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextChanged;

impl std::fmt::Display for TextChanged {
    /// 利用者に見せる文
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("テキストが変わったため適用できませんでした")
    }
}

impl std::error::Error for TextChanged {}

/// AI の書き換えの結果を `range` に入れる。カーソルは入れた文字の先頭に置く。
///
/// # Errors
///
/// `range` の今の中身が、AI に渡したとき（`original`）と違えば [`TextChanged`] を返す。
pub fn ai_result_edit(
    text: &str,
    range: Range<usize>,
    original: &str,
    replacement: String,
) -> Result<Edit, TextChanged> {
    if text.get(range.clone()) != Some(original) {
        return Err(TextChanged);
    }
    Ok(replace(vec![range], vec![replacement], Cursor::Start))
}

/// テキストの中に収め、文字の境目にそろえる（後ろが前より前なら空の範囲にする）
fn clamp(text: &str, range: &Range<usize>) -> Range<usize> {
    let start = text.floor_char_boundary(range.start);
    let end = text.floor_char_boundary(range.end).max(start);
    start..end
}

/// 前から順の置き換えと、置き換えた後のテキストでの範囲（前の置き換えで伸び縮みした分だけずらす）
fn replace(ranges: Vec<Range<usize>>, outputs: Vec<String>, cursor: Cursor) -> Edit {
    let (replacements, new_ranges): (Vec<_>, Vec<_>) = ranges
        .into_iter()
        .zip(outputs)
        .scan(0isize, |shift, (range, text)| {
            let start = range.start.saturating_add_signed(*shift);
            *shift += signed(text.len()) - signed(range.len());
            let new_range = start..start + text.len();
            Some((Replacement { range, text }, new_range))
        })
        .unzip();
    let selection = match (new_ranges.as_slice(), cursor) {
        ([only], Cursor::Start) => SelectionAfter::Cursor(only.start),
        ([only], Cursor::End) => SelectionAfter::Cursor(only.end),
        _ => SelectionAfter::Ranges(new_ranges),
    };
    Edit {
        replacements,
        selection,
    }
}

/// テキストの長さは `isize::MAX` を超えない
fn signed(length: usize) -> isize {
    isize::try_from(length).unwrap_or(isize::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transform::json::JsonStyle;
    use crate::transform::text_transform::tests::environment;
    use crate::transform::text_transform::{Conversion, Direction, Generator, TimeFormat};
    use proptest::prelude::*;

    const SEQUENCE: TextTransform = TextTransform::Generate(Generator::Sequence);
    const PRETTY: TextTransform = TextTransform::Convert(Conversion::Json(JsonStyle::Pretty));
    const BASE64: TextTransform = TextTransform::Convert(Conversion::Base64(Direction::Encode));
    const URL: TextTransform = TextTransform::Convert(Conversion::Url(Direction::Encode));
    const UNIX: TextTransform = TextTransform::Generate(Generator::Time(TimeFormat::UnixSeconds));

    fn replacement(range: Range<usize>, text: &str) -> Replacement {
        Replacement {
            range,
            text: text.to_string(),
        }
    }

    #[test]
    fn 複数の選択をまとめて置き換える() {
        let text = "id: x\nid: y\n";
        let edit = transform_edit(SEQUENCE, text, &[10..11, 4..5], 0..0, &environment()).unwrap();
        assert_eq!(
            edit.replacements,
            [replacement(4..5, "1"), replacement(10..11, "2")]
        );
        assert_eq!(edit.selection, SelectionAfter::Ranges(vec![4..5, 10..11]));
        assert_eq!(edit.apply(text), "id: 1\nid: 2\n");
    }

    #[test]
    fn 変換は選択がなければファイル全体() {
        let edit = transform_edit(PRETTY, "{\"a\":1}", &[3..3], 0..0, &environment()).unwrap();
        assert_eq!(edit.replacements, [replacement(0..7, "{\n  \"a\": 1\n}")]);
        assert_eq!(edit.selection, SelectionAfter::Cursor(0));
    }

    #[test]
    fn 生成はカーソルのあとに置く() {
        let edit = transform_edit(UNIX, "ts=", &[3..3], 0..0, &environment()).unwrap();
        assert_eq!(
            edit,
            Edit {
                replacements: vec![replacement(3..3, "1764720000")],
                selection: SelectionAfter::Cursor(13),
            }
        );
    }

    #[test]
    fn 失敗したらメッセージ() {
        let error = transform_edit(PRETTY, "not json", &[], 0..0, &environment()).unwrap_err();
        assert!(error.to_string().starts_with("JSON として読めません"));
    }

    #[test]
    fn 範囲はバイトオフセットで数える() {
        // 「あ」は 3 バイト、「😀」は 4 バイト
        let text = "あ,😀";
        let edit = transform_edit(BASE64, text, &[4..8, 0..3], 0..0, &environment()).unwrap();
        assert_eq!(
            edit.replacements,
            [replacement(0..3, "44GC"), replacement(4..8, "8J+YgA==")]
        );
        // 1 つ目で 1 バイト増えるので、2 つ目は 1 バイト後ろへずれる
        assert_eq!(edit.selection, SelectionAfter::Ranges(vec![0..4, 5..13]));
        assert_eq!(edit.apply(text), "44GC,8J+YgA==");
    }

    #[test]
    fn 選択がなければ今の選択を使う_範囲は文字の境目にそろえる() {
        // 「あ」の途中からテキストの外まで
        let edit = transform_edit(URL, "xあy", &[], 2..100, &environment()).unwrap();
        assert_eq!(edit.replacements, [replacement(1..5, "%E3%81%82y")]);
        assert_eq!(edit.selection, SelectionAfter::Cursor(1));
    }

    #[test]
    fn aiの結果を適用する() {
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
            "テキストが変わったため適用できませんでした"
        );
        assert_eq!(
            ai_result_edit("hello", 3..9, "lo", "x".to_string()),
            Err(TextChanged),
            "テキストの外"
        );
    }

    proptest! {
        /// 置き換えた後の選択は、置き換えた後のテキストで、入れた文字列そのものを指す
        #[test]
        fn 置き換え後の選択は入れた文字列を指す(
            text in "[a-zあ😀,]{0,30}",
            raw in prop::collection::vec((0usize..130, 0usize..130), 2..5),
        ) {
            // 重ならない範囲にする
            let mut bounds: Vec<usize> = raw.iter().flat_map(|&(a, b)| [a, b]).collect();
            bounds.sort_unstable();
            let selections: Vec<Range<usize>> = bounds.chunks(2).map(|pair| pair[0]..pair[1]).collect();
            let edit = transform_edit(BASE64, &text, &selections, 0..0, &environment()).unwrap();
            let result = edit.apply(&text);
            let ranges = match &edit.selection {
                SelectionAfter::Ranges(ranges) => ranges.clone(),
                // どれも空だったのでファイル全体を 1 つとして変換した
                SelectionAfter::Cursor(_) => vec![0..result.len()],
            };
            for (range, replacement) in ranges.iter().zip(&edit.replacements) {
                prop_assert_eq!(&result[range.clone()], replacement.text.as_str());
            }
        }

        /// まとめた置き換えを当てても、1 つずつ当てたのと同じ結果になる
        #[test]
        fn まとめた置き換えは同じ結果になる(
            text in "[a-zあ😀,]{0,30}",
            raw in prop::collection::vec((0usize..130, 0usize..130), 2..5),
        ) {
            let mut bounds: Vec<usize> = raw.iter().flat_map(|&(a, b)| [a, b]).collect();
            bounds.sort_unstable();
            let selections: Vec<Range<usize>> = bounds.chunks(2).map(|pair| pair[0]..pair[1]).collect();
            let edit = transform_edit(BASE64, &text, &selections, 0..0, &environment()).unwrap();
            let merged = edit.merged(&text).unwrap();
            let single = Edit {
                replacements: vec![merged],
                selection: SelectionAfter::Cursor(0),
            };
            prop_assert_eq!(single.apply(&text), edit.apply(&text));
        }
    }

    #[test]
    fn 置き換えがなければまとめない() {
        let edit = Edit {
            replacements: Vec::new(),
            selection: SelectionAfter::Cursor(0),
        };
        assert_eq!(edit.merged("abc"), None);
    }
}
