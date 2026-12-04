//! 行単位の差分（AI の結果の確認に使う）。
//!
//! 「種類 + 変更前の行番号（Optional）+ 変更後の行番号（Optional）」の struct で表すと、
//! 「変わっていない行なのに行番号がない」のようなありえない値も作れる。ここでは種類ごとに持つものが違う
//! sum type にして、ありえない値を作れないようにした（Make Illegal States Unrepresentable）。
//!
//! 行番号は 1 始まり。行の中の「変わった文字」の範囲は UTF-8 のバイトオフセットで、
//! 書記素（見た目の 1 文字）の境目にそろう。

use std::ops::Range;

use similar::{Algorithm, DiffTag, capture_diff_slices};
use unicode_segmentation::UnicodeSegmentation as _;

/// 変更の前後に残す、変わっていない行の数
pub const DEFAULT_CONTEXT: usize = 3;

/// 対になる 2 行の文字を比べる上限（書記素の数の合計）。長すぎる行は重いので行ごと色を付けるだけにする
const CHARACTER_DIFF_LIMIT: usize = 4000;

/// 1 行の差分
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LineChange {
    Same {
        old: usize,
        new: usize,
        text: String,
    },
    Removed {
        old: usize,
        text: String,
    },
    Added {
        new: usize,
        text: String,
    },
}

/// [`hunks`] の 1 行。変わっていない行をまとめて省いたところは [`Hunk::Skipped`]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Hunk {
    Line(LineChange),
    /// 省いた行数
    Skipped(usize),
}

/// 全行の差分（変わっていない行も含む）。変更のまとまりの中では、削除した行を追加した行より先に並べる。
#[must_use]
pub fn lines(old: &str, new: &str) -> Vec<LineChange> {
    let old_lines = split(old);
    let new_lines = split(new);
    let mut removed = vec![false; old_lines.len()];
    let mut inserted = vec![false; new_lines.len()];
    for op in capture_diff_slices(Algorithm::Myers, &old_lines, &new_lines) {
        let (tag, old_range, new_range) = op.as_tag_tuple();
        if matches!(tag, DiffTag::Delete | DiffTag::Replace) {
            removed[old_range].fill(true);
        }
        if matches!(tag, DiffTag::Insert | DiffTag::Replace) {
            inserted[new_range].fill(true);
        }
    }

    let mut result = Vec::with_capacity(old_lines.len().max(new_lines.len()));
    let (mut o, mut n) = (0, 0);
    loop {
        if o < old_lines.len() && removed[o] {
            result.push(LineChange::Removed {
                old: o + 1,
                text: old_lines[o].to_string(),
            });
            o += 1;
        } else if n < new_lines.len() && inserted[n] {
            result.push(LineChange::Added {
                new: n + 1,
                text: new_lines[n].to_string(),
            });
            n += 1;
        } else if o < old_lines.len() && n < new_lines.len() {
            result.push(LineChange::Same {
                old: o + 1,
                new: n + 1,
                text: old_lines[o].to_string(),
            });
            o += 1;
            n += 1;
        } else {
            break;
        }
    }
    result
}

/// 変更の前後 `context` 行だけを残し、それ以外の変わっていない行は [`Hunk::Skipped`] にまとめる。
/// 変更がなければ空。
#[must_use]
pub fn hunks(old: &str, new: &str, context: usize) -> Vec<Hunk> {
    let all = lines(old, new);
    let changed: Vec<usize> = all
        .iter()
        .enumerate()
        .filter(|(_, line)| !matches!(line, LineChange::Same { .. }))
        .map(|(index, _)| index)
        .collect();
    if changed.is_empty() {
        return Vec::new();
    }
    // 変更の前後 context 行に印を付ける。changed は昇順なので、印を付けた終わりから先だけ見ればよい
    let last = all.len() - 1;
    let mut keep = vec![false; all.len()];
    let mut marked_until = 0;
    for index in changed {
        let from = index.saturating_sub(context).max(marked_until);
        let to = index.saturating_add(context).min(last);
        if from <= to {
            keep[from..=to].fill(true);
            marked_until = to + 1;
        }
    }

    let mut result = Vec::new();
    let mut skipped = 0;
    for (line, keep) in all.into_iter().zip(keep) {
        if keep {
            if skipped > 0 {
                result.push(Hunk::Skipped(skipped));
            }
            skipped = 0;
            result.push(Hunk::Line(line));
        } else {
            skipped += 1;
        }
    }
    if skipped > 0 {
        result.push(Hunk::Skipped(skipped));
    }
    result
}

// 左右に並べる（GitHub の Split 表示）

/// 左右の片側の 1 行
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Side {
    /// 1 始まり
    pub number: usize,
    pub text: String,
    /// 変わった文字の範囲（バイトオフセット）。左右で対になる行があるときだけ
    pub highlights: Vec<Range<usize>>,
}

/// 変更のまとまりの中の 1 行。左右を 2 つの `Option` で持つと両方 `None` も作れるので、
/// 「両方」「左だけ」「右だけ」の 3 つにした。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pair {
    /// 左が削除、右が追加
    Both { left: Side, right: Side },
    /// 削除だけ（右は空欄）
    Removed(Side),
    /// 追加だけ（左は空欄）
    Added(Side),
}

impl Pair {
    #[must_use]
    pub fn left(&self) -> Option<&Side> {
        match self {
            Self::Both { left, .. } | Self::Removed(left) => Some(left),
            Self::Added(_) => None,
        }
    }

    #[must_use]
    pub fn right(&self) -> Option<&Side> {
        match self {
            Self::Both { right, .. } | Self::Added(right) => Some(right),
            Self::Removed(_) => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Row {
    Same {
        old: usize,
        new: usize,
        text: String,
    },
    Changed(Pair),
    /// 変わっていない行を省いた（行数）
    Skipped(usize),
}

/// 変更前を左、変更後を右に並べる。変更のまとまりの中では削除と追加を順に対にする。
#[must_use]
pub fn side_by_side(old: &str, new: &str, context: usize) -> Vec<Row> {
    let mut rows = Vec::new();
    let mut removed = Vec::new();
    let mut added = Vec::new();
    for hunk in hunks(old, new, context) {
        match hunk {
            Hunk::Line(LineChange::Removed { old, text }) => removed.push((old, text)),
            Hunk::Line(LineChange::Added { new, text }) => added.push((new, text)),
            Hunk::Line(LineChange::Same { old, new, text }) => {
                flush(&mut rows, &mut removed, &mut added);
                rows.push(Row::Same { old, new, text });
            }
            Hunk::Skipped(count) => {
                flush(&mut rows, &mut removed, &mut added);
                rows.push(Row::Skipped(count));
            }
        }
    }
    flush(&mut rows, &mut removed, &mut added);
    rows
}

/// たまった削除と追加を、前から順に対にして並べる
fn flush(
    rows: &mut Vec<Row>,
    removed: &mut Vec<(usize, String)>,
    added: &mut Vec<(usize, String)>,
) {
    let side = |(number, text): (usize, String)| Side {
        number,
        text,
        highlights: Vec::new(),
    };
    let mut removed = std::mem::take(removed).into_iter();
    let mut added = std::mem::take(added).into_iter();
    loop {
        let pair = match (removed.next(), added.next()) {
            (Some(left), Some(right)) => {
                let changes = character_changes(&left.1, &right.1);
                Pair::Both {
                    left: Side {
                        highlights: changes.old,
                        ..side(left)
                    },
                    right: Side {
                        highlights: changes.new,
                        ..side(right)
                    },
                }
            }
            (Some(left), None) => Pair::Removed(side(left)),
            (None, Some(right)) => Pair::Added(side(right)),
            (None, None) => break,
        };
        rows.push(Row::Changed(pair));
    }
}

// 上下に並べる（GitHub の Unified 表示）

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UnifiedLine {
    Same {
        old: usize,
        new: usize,
        text: String,
    },
    Removed(Side),
    Added(Side),
    Skipped(usize),
}

/// 左右の並びを上下に直す。変更のまとまりごとに、削除した行をすべて出してから追加した行を出す。
#[must_use]
pub fn unified(rows: &[Row]) -> Vec<UnifiedLine> {
    let mut result = Vec::with_capacity(rows.len());
    let mut pending: Vec<&Pair> = Vec::new();
    let flush = |result: &mut Vec<UnifiedLine>, pending: &mut Vec<&Pair>| {
        let removed = pending
            .iter()
            .filter_map(|pair| pair.left())
            .map(|side| UnifiedLine::Removed(side.clone()));
        let added = pending
            .iter()
            .filter_map(|pair| pair.right())
            .map(|side| UnifiedLine::Added(side.clone()));
        result.extend(removed.chain(added));
        pending.clear();
    };
    for row in rows {
        match row {
            Row::Changed(pair) => pending.push(pair),
            Row::Same { old, new, text } => {
                flush(&mut result, &mut pending);
                result.push(UnifiedLine::Same {
                    old: *old,
                    new: *new,
                    text: text.clone(),
                });
            }
            Row::Skipped(count) => {
                flush(&mut result, &mut pending);
                result.push(UnifiedLine::Skipped(*count));
            }
        }
    }
    flush(&mut result, &mut pending);
    result
}

/// 追加した行数と削除した行数
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Counts {
    pub added: usize,
    pub removed: usize,
}

#[must_use]
pub fn counts(rows: &[Row]) -> Counts {
    rows.iter()
        .filter_map(|row| match row {
            Row::Changed(pair) => Some(pair),
            _ => None,
        })
        .fold(Counts::default(), |total, pair| Counts {
            added: total.added + usize::from(pair.right().is_some()),
            removed: total.removed + usize::from(pair.left().is_some()),
        })
}

/// 対になる 2 行で変わった文字の範囲（バイトオフセット）
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CharacterChanges {
    /// 変更前の行で消えた文字
    pub old: Vec<Range<usize>>,
    /// 変更後の行で増えた文字
    pub new: Vec<Range<usize>>,
}

/// 対になる 2 行で、変わった文字の範囲。書記素ごとに比べ、続いている範囲はまとめる。
/// 長すぎる行は比べない（空を返す）。
#[must_use]
pub fn character_changes(old: &str, new: &str) -> CharacterChanges {
    let old_graphemes: Vec<(usize, &str)> = old.grapheme_indices(true).collect();
    let new_graphemes: Vec<(usize, &str)> = new.grapheme_indices(true).collect();
    if old_graphemes.len() + new_graphemes.len() > CHARACTER_DIFF_LIMIT {
        return CharacterChanges::default();
    }
    let old_texts: Vec<&str> = old_graphemes.iter().map(|&(_, g)| g).collect();
    let new_texts: Vec<&str> = new_graphemes.iter().map(|&(_, g)| g).collect();
    let mut changes = CharacterChanges::default();
    for op in capture_diff_slices(Algorithm::Myers, &old_texts, &new_texts) {
        let (tag, old_range, new_range) = op.as_tag_tuple();
        if matches!(tag, DiffTag::Delete | DiffTag::Replace) {
            push_merged(
                &mut changes.old,
                byte_range(&old_graphemes, old_range, old.len()),
            );
        }
        if matches!(tag, DiffTag::Insert | DiffTag::Replace) {
            push_merged(
                &mut changes.new,
                byte_range(&new_graphemes, new_range, new.len()),
            );
        }
    }
    changes
}

/// 書記素の番号の範囲を、バイトの範囲にする
fn byte_range(graphemes: &[(usize, &str)], range: Range<usize>, length: usize) -> Range<usize> {
    let offset = |index: usize| graphemes.get(index).map_or(length, |&(offset, _)| offset);
    offset(range.start)..offset(range.end)
}

/// 前の範囲と続いていればまとめる
fn push_merged(ranges: &mut Vec<Range<usize>>, range: Range<usize>) {
    match ranges.last_mut() {
        Some(last) if last.end == range.start => last.end = range.end,
        _ => ranges.push(range),
    }
}

/// 改行で分ける。末尾の改行の後ろは行にしない。空のテキストは 0 行。
fn split(text: &str) -> Vec<&str> {
    if text.is_empty() {
        return Vec::new();
    }
    let mut lines: Vec<&str> = text.split('\n').collect();
    if text.ends_with('\n') {
        lines.pop();
    }
    lines
}

#[cfg(test)]
#[expect(
    clippy::single_range_in_vec_init,
    reason = "範囲が 1 つだけの期待値をそのまま書く"
)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn side(number: usize, text: &str, highlights: Vec<Range<usize>>) -> Side {
        Side {
            number,
            text: text.to_string(),
            highlights,
        }
    }

    fn same(old: usize, new: usize, text: &str) -> LineChange {
        LineChange::Same {
            old,
            new,
            text: text.to_string(),
        }
    }

    #[test]
    fn line_diff() {
        assert_eq!(
            lines("a\nb\nc\n", "a\nB\nc\nd\n"),
            [
                same(1, 1, "a"),
                LineChange::Removed {
                    old: 2,
                    text: "b".to_string()
                },
                LineChange::Added {
                    new: 2,
                    text: "B".to_string()
                },
                same(3, 3, "c"),
                LineChange::Added {
                    new: 4,
                    text: "d".to_string()
                },
            ]
        );
        assert_eq!(hunks("x\n", "x\n", DEFAULT_CONTEXT), []);
    }

    #[test]
    fn side_by_side_rows() {
        let rows = side_by_side(
            "a\n2日(月),出勤\n3日(火)\nz\n",
            "a\n2日(日),出勤\nz\nadd\n",
            DEFAULT_CONTEXT,
        );
        // バイトオフセットなので「月」「日」は 5..8
        assert_eq!(
            rows,
            [
                Row::Same {
                    old: 1,
                    new: 1,
                    text: "a".to_string()
                },
                Row::Changed(Pair::Both {
                    left: side(2, "2日(月),出勤", vec![5..8]),
                    right: side(2, "2日(日),出勤", vec![5..8]),
                }),
                Row::Changed(Pair::Removed(side(3, "3日(火)", vec![]))),
                Row::Same {
                    old: 4,
                    new: 3,
                    text: "z".to_string()
                },
                Row::Changed(Pair::Added(side(4, "add", vec![]))),
            ]
        );
    }

    #[test]
    fn rearrange_as_unified() {
        let rows = side_by_side("a\nb\nc\n", "a\nB\nC\nd\n", DEFAULT_CONTEXT);
        let lines = unified(&rows);
        let kinds: Vec<&str> = lines
            .iter()
            .map(|line| match line {
                UnifiedLine::Same { .. } => "same",
                UnifiedLine::Removed(_) => "removed",
                UnifiedLine::Added(_) => "added",
                UnifiedLine::Skipped(_) => "skipped",
            })
            .collect();
        assert_eq!(
            kinds,
            ["same", "removed", "removed", "added", "added", "added"]
        );
        let texts: Vec<&str> = lines
            .iter()
            .map(|line| match line {
                UnifiedLine::Same { text, .. } => text.as_str(),
                UnifiedLine::Removed(side) | UnifiedLine::Added(side) => side.text.as_str(),
                UnifiedLine::Skipped(_) => "",
            })
            .collect();
        assert_eq!(texts, ["a", "b", "c", "B", "C", "d"]);
        assert_eq!(
            counts(&rows),
            Counts {
                added: 3,
                removed: 2
            }
        );
        let all = side_by_side(
            "1\n2\n3\n4\n5\n6\n7\n8\n9\n",
            "1\n2\n3\n4\n5\n6\n7\n8\nX\n",
            usize::MAX,
        );
        assert_eq!(all.len(), 9, "context が大きくても全行を出す");
    }

    #[test]
    fn groups_changed_characters() {
        let changes = character_changes("abcdef", "abXYef");
        assert_eq!(changes.old, [2..4]);
        assert_eq!(changes.new, [2..4]);
    }

    #[test]
    fn changed_chars_are_byte_ranges_per_grapheme() {
        // 「👍🏽」は 2 つのコードポイントで 1 つの書記素（8 バイト）。肌の色だけ変えても 1 文字ごと変わったことにする
        let changes = character_changes("a👍🏽b", "a👍🏿b");
        assert_eq!(changes.old, [1..9]);
        assert_eq!(changes.new, [1..9]);
        let changes = character_changes("あいう", "あう");
        assert_eq!(changes.old, [3..6]);
        assert_eq!(changes.new, Vec::<std::ops::Range<usize>>::new());
    }

    #[test]
    fn skips_char_diff_for_long_lines() {
        let old = "a".repeat(2000);
        let new = "b".repeat(2001);
        assert_eq!(character_changes(&old, &new), CharacterChanges::default());
        // 上限ちょうどなら比べる
        let new = "b".repeat(2000);
        let changes = character_changes(&old, &new);
        assert_eq!(changes.old, [0..2000]);
        assert_eq!(changes.new, [0..2000]);
    }

    /// 続いて変わった所（置き換えのすぐあとの削除など）は 1 つの範囲にまとめる
    #[test]
    fn merges_adjacent_changes() {
        let changes = character_changes("abcd", "x");
        assert_eq!(changes.old, [0..4]);
        assert_eq!(changes.new, [0..1]);
    }

    #[test]
    fn omits_unchanged_lines() {
        let old = (1..=20)
            .map(|n| n.to_string())
            .collect::<Vec<_>>()
            .join("\n");
        let new = old.replace("\n10\n", "\nten\n");
        let hunks = hunks(&old, &new, 2);
        assert_eq!(hunks.first(), Some(&Hunk::Skipped(7)));
        let texts: Vec<&str> = hunks[1..7]
            .iter()
            .map(|hunk| match hunk {
                Hunk::Line(
                    LineChange::Same { text, .. }
                    | LineChange::Removed { text, .. }
                    | LineChange::Added { text, .. },
                ) => text.as_str(),
                Hunk::Skipped(_) => "",
            })
            .collect();
        assert_eq!(texts, ["8", "9", "10", "ten", "11", "12"]);
        assert_eq!(hunks.last(), Some(&Hunk::Skipped(8)));
    }

    /// 片側を組み立て直す（改行で終わるテキストだけを使う）
    fn join(lines: &[&str]) -> String {
        lines.iter().fold(String::new(), |mut text, line| {
            text.push_str(line);
            text.push('\n');
            text
        })
    }

    fn text() -> impl Strategy<Value = Vec<String>> {
        prop::collection::vec("[abあ😀]{0,3}", 0..12)
    }

    proptest! {
        /// 差分から両側のテキストを組み立て直せる（差分を当てると変更後のテキストになる）
        #[test]
        fn diff_rebuilds_both_sides(old in text(), new in text()) {
            let old_text = join(&old.iter().map(String::as_str).collect::<Vec<_>>());
            let new_text = join(&new.iter().map(String::as_str).collect::<Vec<_>>());
            let diff = lines(&old_text, &new_text);
            let (mut rebuilt_old, mut rebuilt_new) = (Vec::new(), Vec::new());
            for line in &diff {
                match line {
                    LineChange::Same { old, new, text } => {
                        rebuilt_old.push((*old, text.as_str()));
                        rebuilt_new.push((*new, text.as_str()));
                    }
                    LineChange::Removed { old, text } => rebuilt_old.push((*old, text.as_str())),
                    LineChange::Added { new, text } => rebuilt_new.push((*new, text.as_str())),
                }
            }
            // 行番号は 1 から順に並ぶ
            prop_assert!(rebuilt_old.iter().enumerate().all(|(i, (n, _))| *n == i + 1));
            prop_assert!(rebuilt_new.iter().enumerate().all(|(i, (n, _))| *n == i + 1));
            prop_assert_eq!(join(&rebuilt_old.iter().map(|(_, t)| *t).collect::<Vec<_>>()), old_text.clone());
            prop_assert_eq!(join(&rebuilt_new.iter().map(|(_, t)| *t).collect::<Vec<_>>()), new_text.clone());

            // 左右の並びでも、context を十分に取れば同じく組み立て直せる
            let rows = side_by_side(&old_text, &new_text, usize::MAX);
            let new_side: Vec<&str> = rows.iter().filter_map(|row| match row {
                Row::Same { text, .. } => Some(text.as_str()),
                Row::Changed(pair) => pair.right().map(|side| side.text.as_str()),
                Row::Skipped(_) => None,
            }).collect();
            // 変更がなければ何も出さない
            let expected = if old_text == new_text { String::new() } else { new_text };
            prop_assert_eq!(join(&new_side), expected);
            let counts = counts(&rows);
            prop_assert_eq!(counts.removed, diff.iter().filter(|l| matches!(l, LineChange::Removed { .. })).count());
            prop_assert_eq!(counts.added, diff.iter().filter(|l| matches!(l, LineChange::Added { .. })).count());
        }

        /// 省いた行数と残した行数を足すと全行
        #[test]
        fn skipped_plus_kept_lines_cover_all(old in text(), new in text(), context in 0usize..4) {
            let old_text = join(&old.iter().map(String::as_str).collect::<Vec<_>>());
            let new_text = join(&new.iter().map(String::as_str).collect::<Vec<_>>());
            let all = lines(&old_text, &new_text);
            let hunks = hunks(&old_text, &new_text, context);
            let total: usize = hunks.iter().map(|hunk| match hunk {
                Hunk::Line(_) => 1,
                Hunk::Skipped(count) => *count,
            }).sum();
            let has_change = all.iter().any(|line| !matches!(line, LineChange::Same { .. }));
            prop_assert_eq!(total, if has_change { all.len() } else { 0 });
        }

        /// 変わった文字を除くと、左右で同じ文字列（共通部分）が残る
        #[test]
        fn removing_changed_chars_makes_sides_equal(old in "[abあ😀\u{301}]{0,12}", new in "[abあ😀\u{301}]{0,12}") {
            let changes = character_changes(&old, &new);
            let without = |text: &str, ranges: &[Range<usize>]| -> String {
                let mut rest = String::new();
                let mut from = 0;
                for range in ranges {
                    rest.push_str(&text[from..range.start]);
                    from = range.end;
                }
                rest.push_str(&text[from..]);
                rest
            };
            prop_assert_eq!(without(&old, &changes.old), without(&new, &changes.new));
        }
    }
}
