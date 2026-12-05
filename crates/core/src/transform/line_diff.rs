//! 行単位の差分（AI の結果の確認と、タブの差分ビューアに使う）。
//!
//! 「種類 + 変更前の行番号（Optional）+ 変更後の行番号（Optional）」の struct で表すと、
//! 「変わっていない行なのに行番号がない」のようなありえない値も作れる。ここでは種類ごとに持つものが違う
//! sum type にして、ありえない値を作れないようにした（Make Illegal States Unrepresentable）。
//!
//! 行は文字列を写さず、比べたテキストの中の範囲（UTF-8 のバイトオフセット。行末の改行は含めない）で持つ。
//! どちらのテキストを指すかは種類で決まる（変わっていない行と削除した行は変更前、追加した行は変更後）。
//!
//! 行番号は 1 始まり。行の中の「変わった文字」の範囲は行の先頭からのバイトオフセットで、
//! 書記素（見た目の 1 文字）の境目にそろう。
//!
//! 大きなテキストでは比べるのに時間がかかるので、上限の時刻（`deadline`）を渡せる。過ぎたら、比べきれなかった所を
//! まとめて置き換えにした粗い差分（[`Precision::Coarse`]）にする。粗い差分でも、変更前に当てると変更後になる。

use std::ops::Range;
use std::time::Instant;

use similar::algorithms::IdentifyDistinct;
use similar::{Algorithm, DiffTag, capture_diff_deadline, capture_diff_slices_deadline};
use unicode_segmentation::UnicodeSegmentation as _;

/// 変更の前後に残す、変わっていない行の数
pub const DEFAULT_CONTEXT: usize = 3;

/// 対になる 2 行の文字を比べる上限（書記素の数の合計）。長すぎる行は重いので行ごと色を付けるだけにする
const CHARACTER_DIFF_LIMIT: usize = 4000;

/// 差分の細かさ
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Precision {
    /// 最後まで比べた
    Exact,
    /// 上限の時刻を過ぎたので、比べきれなかった所をまとめて置き換えにした（変わった文字の印も、過ぎてからは付けない）
    Coarse,
}

impl Precision {
    /// 比べ終わったときに上限の時刻を過ぎていれば粗い（途中で過ぎていれば、終わったときにも過ぎている）
    fn after(deadline: Option<Instant>) -> Self {
        if passed(deadline) {
            Self::Coarse
        } else {
            Self::Exact
        }
    }
}

fn passed(deadline: Option<Instant>) -> bool {
    deadline.is_some_and(|deadline| Instant::now() >= deadline)
}

/// `source` の中の 1 行（範囲が外れていれば空。ここで作る範囲は外れない）
#[must_use]
pub fn line_text<'a>(source: &'a str, line: &Range<usize>) -> &'a str {
    source.get(line.clone()).unwrap_or_default()
}

/// 1 行の差分
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LineChange {
    /// 変わっていない行（`line` は変更前のテキストの中。変更後も同じ中身）
    Same {
        old: usize,
        new: usize,
        line: Range<usize>,
    },
    /// 削除した行（`line` は変更前のテキストの中）
    Removed { old: usize, line: Range<usize> },
    /// 追加した行（`line` は変更後のテキストの中）
    Added { new: usize, line: Range<usize> },
}

/// [`lines`] の結果
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineDiff {
    pub changes: Vec<LineChange>,
    pub precision: Precision,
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
pub fn lines(old: &str, new: &str, deadline: Option<Instant>) -> LineDiff {
    let old_lines = split(old);
    let new_lines = split(new);
    let old_texts: Vec<&str> = old_lines.iter().map(|line| line_text(old, line)).collect();
    let new_texts: Vec<&str> = new_lines.iter().map(|line| line_text(new, line)).collect();
    // 同じ中身の行に同じ番号を振ってから比べる（Myers の内側で文字列を比べず、整数を比べる）
    let ids = IdentifyDistinct::<u32>::new(
        &old_texts[..],
        0..old_texts.len(),
        &new_texts[..],
        0..new_texts.len(),
    );
    let ops = capture_diff_deadline(
        Algorithm::Myers,
        ids.old_lookup(),
        ids.old_range(),
        ids.new_lookup(),
        ids.new_range(),
        deadline,
    );
    let mut removed = vec![false; old_lines.len()];
    let mut inserted = vec![false; new_lines.len()];
    for op in ops {
        let (tag, old_range, new_range) = op.as_tag_tuple();
        if matches!(tag, DiffTag::Delete | DiffTag::Replace) {
            removed[old_range].fill(true);
        }
        if matches!(tag, DiffTag::Insert | DiffTag::Replace) {
            inserted[new_range].fill(true);
        }
    }
    let precision = Precision::after(deadline);

    let mut changes = Vec::with_capacity(old_lines.len().max(new_lines.len()));
    let mut old_lines = old_lines.into_iter().zip(removed).enumerate().peekable();
    let mut new_lines = new_lines.into_iter().zip(inserted).enumerate().peekable();
    loop {
        if let Some((o, (line, _))) = old_lines.next_if(|(_, (_, removed))| *removed) {
            changes.push(LineChange::Removed { old: o + 1, line });
        } else if let Some((n, (line, _))) = new_lines.next_if(|(_, (_, inserted))| *inserted) {
            changes.push(LineChange::Added { new: n + 1, line });
        } else if let (Some((o, (line, _))), Some((n, _))) = (old_lines.next(), new_lines.next()) {
            changes.push(LineChange::Same {
                old: o + 1,
                new: n + 1,
                line,
            });
        } else {
            break;
        }
    }
    LineDiff { changes, precision }
}

/// 変更の前後 `context` 行だけを残し、それ以外の変わっていない行は [`Hunk::Skipped`] にまとめる。
/// 変更がなければ空。
#[must_use]
pub fn hunks(all: Vec<LineChange>, context: usize) -> Vec<Hunk> {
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

/// 左右の片側の 1 行。`line` は、左（削除した行）なら変更前、右（追加した行）なら変更後のテキストの中
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Side {
    /// 1 始まり
    pub number: usize,
    pub line: Range<usize>,
    /// 変わった文字の範囲（行の先頭からのバイトオフセット）。左右で対になる行があるときだけ
    pub highlights: Vec<Range<usize>>,
}

impl Side {
    /// この行の中身。`source` はこの行のある側のテキスト
    #[must_use]
    pub fn text<'a>(&self, source: &'a str) -> &'a str {
        line_text(source, &self.line)
    }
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
    /// 変わっていない行（`line` は変更前のテキストの中）
    Same {
        old: usize,
        new: usize,
        line: Range<usize>,
    },
    Changed(Pair),
    /// 変わっていない行を省いた（行数）
    Skipped(usize),
}

/// [`side_by_side`] の結果
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SideBySide {
    pub rows: Vec<Row>,
    pub precision: Precision,
}

/// 変更前を左、変更後を右に並べる。変更のまとまりの中では削除と追加を順に対にする。
#[must_use]
pub fn side_by_side(old: &str, new: &str, context: usize, deadline: Option<Instant>) -> SideBySide {
    let mut pairing = Pairing {
        old,
        new,
        deadline,
        rows: Vec::new(),
        removed: Vec::new(),
        added: Vec::new(),
    };
    for hunk in hunks(lines(old, new, deadline).changes, context) {
        match hunk {
            Hunk::Line(LineChange::Removed { old, line }) => pairing.removed.push((old, line)),
            Hunk::Line(LineChange::Added { new, line }) => pairing.added.push((new, line)),
            Hunk::Line(LineChange::Same { old, new, line }) => {
                pairing.flush();
                pairing.rows.push(Row::Same { old, new, line });
            }
            Hunk::Skipped(count) => {
                pairing.flush();
                pairing.rows.push(Row::Skipped(count));
            }
        }
    }
    pairing.flush();
    SideBySide {
        rows: pairing.rows,
        precision: Precision::after(deadline),
    }
}

/// 左右に並べている途中（たまった削除と追加）
struct Pairing<'a> {
    old: &'a str,
    new: &'a str,
    deadline: Option<Instant>,
    rows: Vec<Row>,
    removed: Vec<(usize, Range<usize>)>,
    added: Vec<(usize, Range<usize>)>,
}

impl Pairing<'_> {
    /// たまった削除と追加を、前から順に対にして並べる
    fn flush(&mut self) {
        let side = |(number, line): (usize, Range<usize>)| Side {
            number,
            line,
            highlights: Vec::new(),
        };
        let mut removed = std::mem::take(&mut self.removed).into_iter();
        let mut added = std::mem::take(&mut self.added).into_iter();
        loop {
            let pair = match (removed.next(), added.next()) {
                (Some(left), Some(right)) => {
                    let changes = character_changes(
                        line_text(self.old, &left.1),
                        line_text(self.new, &right.1),
                        self.deadline,
                    );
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
            self.rows.push(Row::Changed(pair));
        }
    }
}

// 上下に並べる（GitHub の Unified 表示）

/// 上下に並べた 1 行（行の範囲の指す側は [`Row`] と同じ）
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UnifiedLine {
    Same {
        old: usize,
        new: usize,
        line: Range<usize>,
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
            Row::Same { old, new, line } => {
                flush(&mut result, &mut pending);
                result.push(UnifiedLine::Same {
                    old: *old,
                    new: *new,
                    line: line.clone(),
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
/// 長すぎる行と、上限の時刻を過ぎてからは比べない（空を返す）。
#[must_use]
pub fn character_changes(old: &str, new: &str, deadline: Option<Instant>) -> CharacterChanges {
    if passed(deadline) {
        return CharacterChanges::default();
    }
    let old_graphemes: Vec<(usize, &str)> = old.grapheme_indices(true).collect();
    let new_graphemes: Vec<(usize, &str)> = new.grapheme_indices(true).collect();
    if old_graphemes.len() + new_graphemes.len() > CHARACTER_DIFF_LIMIT {
        return CharacterChanges::default();
    }
    let old_texts: Vec<&str> = old_graphemes.iter().map(|&(_, g)| g).collect();
    let new_texts: Vec<&str> = new_graphemes.iter().map(|&(_, g)| g).collect();
    let mut changes = CharacterChanges::default();
    for op in capture_diff_slices_deadline(Algorithm::Myers, &old_texts, &new_texts, deadline) {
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

/// 改行で分けた行の範囲（改行は含めない）。末尾の改行の後ろは行にしない。空のテキストは 0 行。
fn split(text: &str) -> Vec<Range<usize>> {
    let mut lines = Vec::new();
    let mut start = 0;
    for (at, _) in text.match_indices('\n') {
        lines.push(start..at);
        start = at + 1;
    }
    if start < text.len() {
        lines.push(start..text.len());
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
    use std::time::Duration;

    /// もう過ぎた上限の時刻（すぐに打ち切る）
    fn past() -> Instant {
        let now = Instant::now();
        now.checked_sub(Duration::from_secs(1)).unwrap_or(now)
    }

    /// 差分を、種類の印（`=` `-` `+`）と行の中身の並びにする（範囲を指す側のテキストから引く）
    fn described<'a>(changes: &[LineChange], old: &'a str, new: &'a str) -> Vec<(char, &'a str)> {
        changes
            .iter()
            .map(|change| match change {
                LineChange::Same { line, .. } => ('=', line_text(old, line)),
                LineChange::Removed { line, .. } => ('-', line_text(old, line)),
                LineChange::Added { line, .. } => ('+', line_text(new, line)),
            })
            .collect()
    }

    /// 左右の並びを、左の中身・右の中身の並びにする（省いた所は `⋯`）
    fn described_rows<'a>(rows: &[Row], old: &'a str, new: &'a str) -> Vec<(&'a str, &'a str)> {
        rows.iter()
            .map(|row| match row {
                Row::Same { line, .. } => (line_text(old, line), line_text(old, line)),
                Row::Changed(pair) => (
                    pair.left().map_or("", |side| side.text(old)),
                    pair.right().map_or("", |side| side.text(new)),
                ),
                Row::Skipped(_) => ("⋯", "⋯"),
            })
            .collect()
    }

    #[test]
    fn line_diff() {
        let (old, new) = ("a\nb\nc\n", "a\nB\nc\nd\n");
        let diff = lines(old, new, None);
        assert_eq!(diff.precision, Precision::Exact);
        assert_eq!(
            diff.changes,
            [
                LineChange::Same {
                    old: 1,
                    new: 1,
                    line: 0..1
                },
                LineChange::Removed { old: 2, line: 2..3 },
                LineChange::Added { new: 2, line: 2..3 },
                LineChange::Same {
                    old: 3,
                    new: 3,
                    line: 4..5
                },
                LineChange::Added { new: 4, line: 6..7 },
            ]
        );
        assert_eq!(
            described(&diff.changes, old, new),
            [('=', "a"), ('-', "b"), ('+', "B"), ('=', "c"), ('+', "d")]
        );
        assert_eq!(
            hunks(lines("x\n", "x\n", None).changes, DEFAULT_CONTEXT),
            []
        );
    }

    /// 行の範囲は改行を含まない。末尾の改行の後ろは行にしない
    #[test]
    fn splits_lines_into_ranges_without_newlines() {
        assert_eq!(split(""), Vec::<Range<usize>>::new());
        assert_eq!(split("\n"), [0..0]);
        assert_eq!(split("a\n\nbc"), [0..1, 2..2, 3..5]);
        assert_eq!(split("a\n\n"), [0..1, 2..2]);
    }

    /// 上限の時刻を過ぎていたら、共通の先頭と末尾のほかはまとめて置き換える（粗い差分だと知らせる）
    #[test]
    fn a_passed_deadline_replaces_the_changed_middle_as_a_whole() {
        let (old, new) = ("a\nb\nc\nd\ne\n", "a\nc\nX\nd\ne\n");
        let exact = lines(old, new, None);
        assert_eq!(
            described(&exact.changes, old, new),
            [
                ('=', "a"),
                ('-', "b"),
                ('=', "c"),
                ('+', "X"),
                ('=', "d"),
                ('=', "e")
            ]
        );
        let coarse = lines(old, new, Some(past()));
        assert_eq!(coarse.precision, Precision::Coarse);
        assert_eq!(
            described(&coarse.changes, old, new),
            [
                ('=', "a"),
                ('-', "b"),
                ('-', "c"),
                ('+', "c"),
                ('+', "X"),
                ('=', "d"),
                ('=', "e")
            ]
        );
        // 左右の並びも粗いと知らせ、変わった文字の印は付けない
        let rows = side_by_side(old, new, DEFAULT_CONTEXT, Some(past()));
        assert_eq!(rows.precision, Precision::Coarse);
        assert!(rows.rows.iter().all(|row| match row {
            Row::Changed(Pair::Both { left, right }) =>
                left.highlights.is_empty() && right.highlights.is_empty(),
            _ => true,
        }));
        // 時刻がまだなら細かい
        let later = Instant::now() + Duration::from_secs(3600);
        assert_eq!(lines(old, new, Some(later)), exact);
    }

    #[test]
    fn side_by_side_rows() {
        let (old, new) = ("a\n2日(月),出勤\n3日(火)\nz\n", "a\n2日(日),出勤\nz\nadd\n");
        let rows = side_by_side(old, new, DEFAULT_CONTEXT, None);
        assert_eq!(rows.precision, Precision::Exact);
        // バイトオフセットなので「月」「日」は 5..8
        assert_eq!(
            rows.rows,
            [
                Row::Same {
                    old: 1,
                    new: 1,
                    line: 0..1
                },
                Row::Changed(Pair::Both {
                    left: Side {
                        number: 2,
                        line: 2..18,
                        highlights: vec![5..8]
                    },
                    right: Side {
                        number: 2,
                        line: 2..18,
                        highlights: vec![5..8]
                    },
                }),
                Row::Changed(Pair::Removed(Side {
                    number: 3,
                    line: 19..28,
                    highlights: vec![]
                })),
                Row::Same {
                    old: 4,
                    new: 3,
                    line: 29..30
                },
                Row::Changed(Pair::Added(Side {
                    number: 4,
                    line: 21..24,
                    highlights: vec![]
                })),
            ]
        );
        assert_eq!(
            described_rows(&rows.rows, old, new),
            [
                ("a", "a"),
                ("2日(月),出勤", "2日(日),出勤"),
                ("3日(火)", ""),
                ("z", "z"),
                ("", "add")
            ]
        );
    }

    #[test]
    fn rearrange_as_unified() {
        let (old, new) = ("a\nb\nc\n", "a\nB\nC\nd\n");
        let rows = side_by_side(old, new, DEFAULT_CONTEXT, None).rows;
        let lines = unified(&rows);
        let described: Vec<(&str, &str)> = lines
            .iter()
            .map(|line| match line {
                UnifiedLine::Same { line, .. } => ("same", line_text(old, line)),
                UnifiedLine::Removed(side) => ("removed", side.text(old)),
                UnifiedLine::Added(side) => ("added", side.text(new)),
                UnifiedLine::Skipped(_) => ("skipped", ""),
            })
            .collect();
        assert_eq!(
            described,
            [
                ("same", "a"),
                ("removed", "b"),
                ("removed", "c"),
                ("added", "B"),
                ("added", "C"),
                ("added", "d")
            ]
        );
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
            None,
        );
        assert_eq!(all.rows.len(), 9, "context が大きくても全行を出す");
    }

    #[test]
    fn groups_changed_characters() {
        let changes = character_changes("abcdef", "abXYef", None);
        assert_eq!(changes.old, [2..4]);
        assert_eq!(changes.new, [2..4]);
        // 上限の時刻を過ぎていたら比べない
        assert_eq!(
            character_changes("abcdef", "abXYef", Some(past())),
            CharacterChanges::default()
        );
    }

    #[test]
    fn changed_chars_are_byte_ranges_per_grapheme() {
        // 「👍🏽」は 2 つのコードポイントで 1 つの書記素（8 バイト）。肌の色だけ変えても 1 文字ごと変わったことにする
        let changes = character_changes("a👍🏽b", "a👍🏿b", None);
        assert_eq!(changes.old, [1..9]);
        assert_eq!(changes.new, [1..9]);
        let changes = character_changes("あいう", "あう", None);
        assert_eq!(changes.old, [3..6]);
        assert_eq!(changes.new, Vec::<std::ops::Range<usize>>::new());
    }

    #[test]
    fn skips_char_diff_for_long_lines() {
        let old = "a".repeat(2000);
        let new = "b".repeat(2001);
        assert_eq!(
            character_changes(&old, &new, None),
            CharacterChanges::default()
        );
        // 上限ちょうどなら比べる
        let new = "b".repeat(2000);
        let changes = character_changes(&old, &new, None);
        assert_eq!(changes.old, [0..2000]);
        assert_eq!(changes.new, [0..2000]);
    }

    /// 続いて変わった所（置き換えのすぐあとの削除など）は 1 つの範囲にまとめる
    #[test]
    fn merges_adjacent_changes() {
        let changes = character_changes("abcd", "x", None);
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
        let hunks = hunks(lines(&old, &new, None).changes, 2);
        assert_eq!(hunks.first(), Some(&Hunk::Skipped(7)));
        let texts: Vec<&str> = hunks[1..7]
            .iter()
            .map(|hunk| match hunk {
                Hunk::Line(LineChange::Same { line, .. } | LineChange::Removed { line, .. }) => {
                    line_text(&old, line)
                }
                Hunk::Line(LineChange::Added { line, .. }) => line_text(&new, line),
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

    /// 打ち切らないか、すぐに打ち切る（粗い差分）
    fn deadline(coarse: bool) -> Option<Instant> {
        coarse.then(past)
    }

    proptest! {
        /// どの差分（粗い差分を含む）も、変更前に当てると変更後になる。変更前の側を読むと変更前に戻る
        #[test]
        fn applying_the_diff_to_old_gives_new(old in text(), new in text(), coarse: bool) {
            let old_text = join(&old.iter().map(String::as_str).collect::<Vec<_>>());
            let new_text = join(&new.iter().map(String::as_str).collect::<Vec<_>>());
            let diff = lines(&old_text, &new_text, deadline(coarse));
            if coarse {
                prop_assert_eq!(diff.precision, Precision::Coarse);
            }
            let (mut rebuilt_old, mut rebuilt_new) = (Vec::new(), Vec::new());
            for change in &diff.changes {
                match change {
                    LineChange::Same { old, new, line } => {
                        rebuilt_old.push((*old, line_text(&old_text, line)));
                        rebuilt_new.push((*new, line_text(&old_text, line)));
                    }
                    LineChange::Removed { old, line } => rebuilt_old.push((*old, line_text(&old_text, line))),
                    LineChange::Added { new, line } => rebuilt_new.push((*new, line_text(&new_text, line))),
                }
            }
            // 行番号は 1 から順に並ぶ
            prop_assert!(rebuilt_old.iter().enumerate().all(|(i, (n, _))| *n == i + 1));
            prop_assert!(rebuilt_new.iter().enumerate().all(|(i, (n, _))| *n == i + 1));
            prop_assert_eq!(join(&rebuilt_old.iter().map(|(_, t)| *t).collect::<Vec<_>>()), old_text.clone());
            prop_assert_eq!(join(&rebuilt_new.iter().map(|(_, t)| *t).collect::<Vec<_>>()), new_text.clone());

            // 左右の並びでも、context を十分に取れば同じく当てられる
            let side_by_side = side_by_side(&old_text, &new_text, usize::MAX, deadline(coarse));
            let rows = &side_by_side.rows;
            let applied: Vec<&str> = rows.iter().filter_map(|row| match row {
                Row::Same { line, .. } => Some(line_text(&old_text, line)),
                Row::Changed(pair) => pair.right().map(|side| side.text(&new_text)),
                Row::Skipped(_) => None,
            }).collect();
            // 変更がなければ何も出さない
            let expected = if old_text == new_text { String::new() } else { new_text.clone() };
            prop_assert_eq!(join(&applied), expected);
            let counts = counts(rows);
            prop_assert_eq!(counts.removed, diff.changes.iter().filter(|l| matches!(l, LineChange::Removed { .. })).count());
            prop_assert_eq!(counts.added, diff.changes.iter().filter(|l| matches!(l, LineChange::Added { .. })).count());
            // 上下に並べ直しても同じ
            let applied: Vec<&str> = unified(rows).iter().filter_map(|line| match line {
                UnifiedLine::Same { line, .. } => Some(line_text(&old_text, line)),
                UnifiedLine::Added(side) => Some(side.text(&new_text)),
                UnifiedLine::Removed(_) | UnifiedLine::Skipped(_) => None,
            }).collect();
            let expected = if old_text == new_text { String::new() } else { new_text.clone() };
            prop_assert_eq!(join(&applied), expected);
        }

        /// 行に番号を振ってから比べても、行の文字列をそのまま比べたときと同じ差分になる
        #[test]
        fn numbering_lines_keeps_the_diff(old in "[ab\n]{0,16}", new in "[ab\n]{0,16}") {
            let old_texts: Vec<&str> = split(&old).iter().map(|line| line_text(&old, line)).collect();
            let new_texts: Vec<&str> = split(&new).iter().map(|line| line_text(&new, line)).collect();
            let by_text = capture_diff_slices_deadline(Algorithm::Myers, &old_texts, &new_texts, None);
            let mut removed = vec![false; old_texts.len()];
            let mut inserted = vec![false; new_texts.len()];
            for op in by_text {
                let (tag, old_range, new_range) = op.as_tag_tuple();
                if matches!(tag, DiffTag::Delete | DiffTag::Replace) { removed[old_range].fill(true); }
                if matches!(tag, DiffTag::Insert | DiffTag::Replace) { inserted[new_range].fill(true); }
            }
            let changes = lines(&old, &new, None).changes;
            let removed_by_ids: Vec<bool> = (1..=old_texts.len()).map(|n| changes.iter().any(|c| matches!(c, LineChange::Removed { old, .. } if *old == n))).collect();
            let inserted_by_ids: Vec<bool> = (1..=new_texts.len()).map(|n| changes.iter().any(|c| matches!(c, LineChange::Added { new, .. } if *new == n))).collect();
            prop_assert_eq!(removed_by_ids, removed);
            prop_assert_eq!(inserted_by_ids, inserted);
        }

        /// 改行で終わらないテキストでも、行の範囲から両側を組み立て直せる
        #[test]
        fn line_ranges_cover_texts_without_a_final_newline(old in "[ab\n]{0,12}", new in "[ab\n]{0,12}", coarse: bool) {
            let diff = lines(&old, &new, deadline(coarse));
            let new_lines: Vec<&str> = diff.changes.iter().filter_map(|change| match change {
                LineChange::Same { line, .. } => Some(line_text(&old, line)),
                LineChange::Added { line, .. } => Some(line_text(&new, line)),
                LineChange::Removed { .. } => None,
            }).collect();
            let expected: Vec<&str> = new.lines().collect();
            prop_assert_eq!(new_lines, expected);
        }

        /// 省いた行数と残した行数を足すと全行
        #[test]
        fn skipped_plus_kept_lines_cover_all(old in text(), new in text(), context in 0usize..4) {
            let old_text = join(&old.iter().map(String::as_str).collect::<Vec<_>>());
            let new_text = join(&new.iter().map(String::as_str).collect::<Vec<_>>());
            let all = lines(&old_text, &new_text, None).changes;
            let has_change = all.iter().any(|line| !matches!(line, LineChange::Same { .. }));
            let total_lines = all.len();
            let hunks = hunks(all, context);
            let total: usize = hunks.iter().map(|hunk| match hunk {
                Hunk::Line(_) => 1,
                Hunk::Skipped(count) => *count,
            }).sum();
            prop_assert_eq!(total, if has_change { total_lines } else { 0 });
        }

        /// 変わった文字を除くと、左右で同じ文字列（共通部分）が残る
        #[test]
        fn removing_changed_chars_makes_sides_equal(old in "[abあ😀\u{301}]{0,12}", new in "[abあ😀\u{301}]{0,12}") {
            let changes = character_changes(&old, &new, None);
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
