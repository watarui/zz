//! 表の検索の色付け: 見えているセルのうち、検索の一致を含むセル。
//!
//! 一致は検索バーが探したテキストのバイト範囲（昇順で重ならず、空でない。
//! [`crate::pattern::Pattern::find_all`] の結果）。セルの範囲は [`Sheet::cell_range`]（クォートも含む、テキストにあるそのまま）。
//! 一致がセルの範囲と 1 バイトでも重なれば、そのセルは一致を含む:
//! - 2 つ以上のセルにまたがる一致（正規表現の `a,b` など）は、またがるセルすべてに含める
//! - 区切り・改行だけに一致したもの（`,` で探したときの区切りなど）は、どのセルにも含めない（表には描かない文字のため）
//!
//! テキストの一致をそのまま使うので、検索バーの数（「2/5」）・次へ（`n`）で動く先と食い違わない。
//!
//! 手間は見えている所の広さで決まる（10 MB の表で一致が多くても）。調べるのは渡された範囲（[`Viewport`]）の
//! セルだけで、1 つのセルは一致の一覧を二分探索して調べる。

use std::collections::HashMap;
use std::ops::Range;

use super::shown::Shown;
use super::{CellPos, Sheet};

/// セルが含む一致
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Hit {
    /// 一致を含む
    Match,
    /// 選んでいる一致（検索バーの「2/5」の 2 つ目）を含む。ほかの一致も含んでいても、こちらにする
    Current,
}

/// 調べる範囲: 見えている行と列。
///
/// 行は、画面に並べる行（絞り込みで隠した行を除く）のうち、固定して描く見出しの行と、スクロールする本体の
/// `body` 番目の行。本体の番号は、固定した行を除いて数える（[`Shown::nth_without`]。表のコンポーネントが
/// 描く行の番号と同じ）。
///
/// 列は、左に固定した `frozen` 個の列（いつも見えている）と、横にスクロールする所の `columns` の列
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Viewport<'a> {
    pub displayed: &'a Shown,
    pub header_row: Option<usize>,
    pub body: Range<usize>,
    pub frozen: usize,
    pub columns: Range<usize>,
}

impl Viewport<'_> {
    /// 調べる行: 固定した行（表にあれば）と、本体の範囲の行
    fn rows(&self, sheet: &Sheet) -> impl Iterator<Item = usize> {
        let header_row = self.header_row.filter(|&row| row < sheet.row_count());
        let end = self
            .body
            .end
            .min(self.displayed.len_without(self.header_row));
        let body = (self.body.start..end)
            .filter_map(|index| self.displayed.nth_without(index, self.header_row));
        header_row.into_iter().chain(body)
    }
}

/// 検索の一致: 一覧（昇順で重ならず、空でない）と、選んでいる一致の番号
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Matches<'a> {
    pub ranges: &'a [Range<usize>],
    pub current: Option<usize>,
}

/// 一致を含むセル（調べた範囲の中だけ）と、調べた範囲
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Found {
    cells: HashMap<CellPos, Hit>,
    body: Range<usize>,
    columns: Range<usize>,
}

impl Found {
    /// そのセルが含む一致（調べた範囲の外のセルは `None`）
    #[must_use]
    pub fn get(&self, pos: CellPos) -> Option<Hit> {
        self.cells.get(&pos).copied()
    }

    /// 一致を含むセル（順不同）
    pub fn iter(&self) -> impl Iterator<Item = (CellPos, Hit)> + '_ {
        self.cells.iter().map(|(&pos, &hit)| (pos, hit))
    }

    /// 本体の行 `body` と列 `columns` を、調べた範囲が覆っているか（スクロールして出ていたら調べ直す）
    #[must_use]
    pub fn covers(&self, body: &Range<usize>, columns: &Range<usize>) -> bool {
        let within = |inner: &Range<usize>, outer: &Range<usize>| {
            inner.is_empty() || (outer.start <= inner.start && inner.end <= outer.end)
        };
        within(body, &self.body) && within(columns, &self.columns)
    }
}

/// 調べる範囲（`viewport`）のセルのうち、一致を含むセル（total function。一致の一覧が昇順でなければ、
/// 結果は正しくないが止まらない）
#[must_use]
pub fn found_cells(sheet: &Sheet, viewport: &Viewport<'_>, matches: Matches<'_>) -> Found {
    let current = matches.current.and_then(|index| matches.ranges.get(index));
    let mut cells = HashMap::new();
    // スクロールする所の列は、固定した列と重ならないように、そのあとから
    let frozen = viewport.frozen;
    let scrolled = viewport.columns.start.max(frozen)..viewport.columns.end;
    for row in viewport.rows(sheet) {
        let in_row = sheet.row_cell_count(row);
        let columns = (0..frozen).chain(scrolled.clone());
        for column in columns.take_while(|&column| column < in_row) {
            let pos = CellPos::new(row, column);
            let Some(cell) = sheet.cell_range(pos) else {
                continue;
            };
            let hit = if current.is_some_and(|range| overlaps(range, &cell)) {
                Hit::Current
            } else if contains_match(matches.ranges, &cell) {
                Hit::Match
            } else {
                continue;
            };
            cells.insert(pos, hit);
        }
    }
    Found {
        cells,
        body: viewport.body.clone(),
        columns: viewport.columns.clone(),
    }
}

/// 2 つの範囲が 1 バイトでも重なるか（空の範囲は、両側に 1 バイト以上はみ出す範囲とだけ重なる）
fn overlaps(a: &Range<usize>, b: &Range<usize>) -> bool {
    a.start < b.end && b.start < a.end
}

/// 昇順で重ならない一致の一覧に、`cell` と重なるものがあるか（二分探索）
fn contains_match(ranges: &[Range<usize>], cell: &Range<usize>) -> bool {
    // セルより前で終わる一致を飛ばした、最初の一致
    let first = ranges.partition_point(|range| range.end <= cell.start);
    ranges.get(first).is_some_and(|range| overlaps(range, cell))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pattern::{CaseSensitivity, Pattern, PatternKind};
    use crate::sheet::Delimiter;
    use proptest::prelude::*;

    /// 見出しの行（0 行目）を固定し、すべての行を見せる表で、本体の行と列を調べる
    fn search(
        text: &str,
        pattern: &str,
        current: Option<usize>,
        body: Range<usize>,
        columns: Range<usize>,
    ) -> Vec<(usize, usize, Hit)> {
        let sheet = Sheet::parse(text, Delimiter::Comma);
        let query = Pattern::new(pattern, PatternKind::Regex, CaseSensitivity::Sensitive).unwrap();
        let ranges = query.find_all(text);
        let shown = Shown::all(sheet.row_count());
        let viewport = Viewport {
            displayed: &shown,
            header_row: Some(0),
            body,
            frozen: 0,
            columns,
        };
        sorted(&found_cells(
            &sheet,
            &viewport,
            Matches {
                ranges: &ranges,
                current,
            },
        ))
    }

    fn sorted(found: &Found) -> Vec<(usize, usize, Hit)> {
        let mut cells: Vec<_> = found
            .iter()
            .map(|(pos, hit)| (pos.row, pos.column, hit))
            .collect();
        cells.sort_unstable_by_key(|&(row, column, _)| (row, column));
        cells
    }

    const TABLE: &str = "name,city\nann,tokyo\nbob,osaka\ncid,tokyo\n";

    #[test]
    fn marks_cells_containing_a_match() {
        assert_eq!(
            search(TABLE, "tokyo", None, 0..3, 0..2),
            [(1, 1, Hit::Match), (3, 1, Hit::Match)]
        );
        assert_eq!(
            search(TABLE, "o", None, 0..3, 0..2),
            [
                (1, 1, Hit::Match),
                (2, 0, Hit::Match),
                (2, 1, Hit::Match),
                (3, 1, Hit::Match)
            ]
        );
    }

    #[test]
    fn current_match_is_marked_apart() {
        // 一致は ann の tokyo（0 番）と cid の tokyo（1 番）
        assert_eq!(
            search(TABLE, "tokyo", Some(1), 0..3, 0..2),
            [(1, 1, Hit::Match), (3, 1, Hit::Current)]
        );
        // 番号が一覧の外なら、選んでいる一致はない
        assert_eq!(
            search(TABLE, "tokyo", Some(9), 0..3, 0..2),
            [(1, 1, Hit::Match), (3, 1, Hit::Match)]
        );
    }

    #[test]
    fn only_rows_and_columns_in_view_are_searched() {
        // 本体の 1 番目（2 行目の bob,osaka）だけと、固定した見出しの行
        assert_eq!(
            search(TABLE, "a", None, 1..2, 0..2),
            [(0, 0, Hit::Match), (2, 1, Hit::Match)]
        );
        // 2 列目だけ
        assert_eq!(search(TABLE, "n", None, 0..3, 1..2), []);
        assert_eq!(
            search(TABLE, "n", None, 0..3, 0..1),
            [(0, 0, Hit::Match), (1, 0, Hit::Match)]
        );
        // 範囲が表をはみ出しても止まらない
        assert_eq!(
            search(TABLE, "cid", None, 0..99, 0..99),
            [(3, 0, Hit::Match)]
        );
    }

    #[test]
    fn frozen_columns_are_searched_wherever_the_view_scrolls() {
        let sheet = Sheet::parse("a,b,c,d\na,b,a,b\n", Delimiter::Comma);
        let shown = Shown::all(sheet.row_count());
        // 1 列目を固定して、スクロールする所は 3〜4 列目
        let viewport = Viewport {
            displayed: &shown,
            header_row: None,
            body: 0..2,
            frozen: 1,
            columns: 2..4,
        };
        let found = found_cells(
            &sheet,
            &viewport,
            Matches {
                ranges: &[0..1, 2..3, 8..9, 12..13],
                current: None,
            },
        );
        // 0 行目と 1 行目の a（固定した列）と、1 行目の 3 列目の a。スクロールの外の 2 列目（0 行目の b）は
        // 調べない
        assert_eq!(
            sorted(&found),
            [(0, 0, Hit::Match), (1, 0, Hit::Match), (1, 2, Hit::Match)]
        );
    }

    #[test]
    fn hidden_rows_are_not_searched() {
        let sheet = Sheet::parse(TABLE, Delimiter::Comma);
        let ranges = [14..19, 34..39];
        // 絞り込みで 2 行目（osaka）だけを見せる。見出しの行は固定
        let shown = Shown::only([0, 2], sheet.row_count());
        let viewport = Viewport {
            displayed: &shown,
            header_row: Some(0),
            body: 0..9,
            frozen: 0,
            columns: 0..2,
        };
        let found = found_cells(
            &sheet,
            &viewport,
            Matches {
                ranges: &ranges,
                current: Some(0),
            },
        );
        assert_eq!(found.iter().count(), 0, "{found:?}");
    }

    #[test]
    fn match_spanning_cells_marks_each_of_them() {
        assert_eq!(
            search(TABLE, "ann,to", None, 0..3, 0..2),
            [(1, 0, Hit::Match), (1, 1, Hit::Match)]
        );
        // 行をまたいでも
        assert_eq!(
            search(TABLE, "tokyo\nbob", Some(0), 0..3, 0..2),
            [(1, 1, Hit::Current), (2, 0, Hit::Current)]
        );
    }

    #[test]
    fn delimiters_and_newlines_alone_mark_nothing() {
        assert_eq!(search(TABLE, ",", None, 0..3, 0..2), []);
        assert_eq!(search(TABLE, "\n", None, 0..3, 0..2), []);
        // クォートの中の区切りはセルの中身
        assert_eq!(
            search("a,\"b,c\"\n", ",", None, 0..1, 0..2),
            [(0, 1, Hit::Match)]
        );
    }

    #[test]
    fn empty_cell_inside_a_spanning_match_is_marked() {
        // a,,b の真ん中の空のセルは、またがる一致の中にある。a, で終わる一致には含まない
        assert_eq!(
            search("a,,b\n", "a,,b", None, 0..1, 0..3),
            [(0, 0, Hit::Match), (0, 1, Hit::Match), (0, 2, Hit::Match)]
        );
        assert_eq!(
            search("a,,b\n", "a,", None, 0..1, 0..3),
            [(0, 0, Hit::Match)]
        );
    }

    #[test]
    fn covers_the_searched_range() {
        let sheet = Sheet::parse(TABLE, Delimiter::Comma);
        let shown = Shown::all(sheet.row_count());
        let viewport = Viewport {
            displayed: &shown,
            header_row: None,
            body: 2..10,
            frozen: 0,
            columns: 1..4,
        };
        let found = found_cells(
            &sheet,
            &viewport,
            Matches {
                ranges: &[],
                current: None,
            },
        );
        assert!(found.covers(&(2..10), &(1..4)));
        assert!(found.covers(&(3..5), &(2..3)));
        assert!(!found.covers(&(1..5), &(1..4)), "上へはみ出した");
        assert!(!found.covers(&(2..11), &(1..4)), "下へはみ出した");
        assert!(!found.covers(&(2..10), &(0..2)), "左へはみ出した");
        assert!(
            found.covers(&(0..0), &(0..0)),
            "見えている所がなければ覆っている"
        );
        assert!(Found::default().covers(&(0..0), &(0..0)));
    }

    // MARK: 法則

    fn delimiter() -> impl Strategy<Value = Delimiter> {
        prop_oneof![Just(Delimiter::Comma), Just(Delimiter::Tab)]
    }

    /// テキストの中の、昇順で重ならない空でない範囲
    fn ranges_in(len: usize) -> impl Strategy<Value = Vec<Range<usize>>> {
        prop::collection::btree_set(0..=len, 0..12).prop_map(|bounds| {
            let bounds: Vec<usize> = bounds.into_iter().collect();
            bounds
                .as_chunks::<2>()
                .0
                .iter()
                .map(|&[start, end]| start..end)
                .collect()
        })
    }

    /// 法則を確かめる入力: 表と、見せる行・固定する行・調べる範囲・一致
    #[derive(Debug, Clone)]
    struct Case {
        text: String,
        delimiter: Delimiter,
        shown: Shown,
        header_row: Option<usize>,
        body: Range<usize>,
        frozen: usize,
        columns: Range<usize>,
        ranges: Vec<Range<usize>>,
        current: Option<usize>,
    }

    fn case() -> impl Strategy<Value = Case> {
        ("[ab,\t\"\n]{0,40}", delimiter()).prop_flat_map(|(text, delimiter)| {
            let sheet = Sheet::parse(&text, delimiter);
            let rows = sheet.row_count();
            let len = text.len();
            let shown = prop_oneof![
                Just(Shown::all(rows)),
                prop::collection::vec(0..rows, 0..=rows)
                    .prop_map(move |chosen| Shown::only(chosen, rows)),
            ];
            (
                Just(text),
                Just(delimiter),
                shown,
                prop::option::of(0..rows + 1),
                (0..rows + 2, 0..rows + 2),
                (0..4_usize, 0..6_usize, 0..6_usize),
                ranges_in(len),
                prop::option::of(0..8_usize),
            )
                .prop_map(
                    |(
                        text,
                        delimiter,
                        shown,
                        header_row,
                        (a, b),
                        (frozen, c, d),
                        ranges,
                        current,
                    )| {
                        Case {
                            text,
                            delimiter,
                            shown,
                            header_row,
                            body: a.min(b)..a.max(b),
                            frozen,
                            columns: c.min(d)..c.max(d),
                            ranges,
                            current,
                        }
                    },
                )
        })
    }

    proptest! {
        /// 返すセルは調べる範囲の中にあり、本当に一致を含む。調べる範囲のセルで一致を含むものは漏らさない。
        /// 選んでいる一致を含むセルだけが `Current`
        #[test]
        fn found_cells_are_exactly_the_cells_in_view_containing_a_match(case in case()) {
            let Case { text, delimiter, shown, header_row, body, frozen, columns, ranges, current } = case;
            let sheet = Sheet::parse(&text, delimiter);
            let viewport = Viewport { displayed: &shown, header_row, body: body.clone(), frozen, columns: columns.clone() };
            let found = found_cells(&sheet, &viewport, Matches { ranges: &ranges, current });

            // 見えているセル: 固定した行（表にあれば）と、本体の範囲の見せる行の、固定した列と範囲の列のうち
            // 行にあるもの
            let body_rows: Vec<usize> = (0..shown.len_without(header_row))
                .filter(|index| body.contains(index))
                .filter_map(|index| shown.nth_without(index, header_row))
                .collect();
            let in_view = |pos: CellPos| {
                let row_in_view = header_row.is_some_and(|row| row == pos.row && row < sheet.row_count())
                    || body_rows.contains(&pos.row);
                let column_in_view = pos.column < frozen || columns.contains(&pos.column);
                row_in_view && column_in_view && pos.column < sheet.row_cell_count(pos.row)
            };
            let selected = current.and_then(|index| ranges.get(index));
            for (pos, hit) in found.iter() {
                prop_assert!(in_view(pos), "{pos:?} は見えていない");
                // 固定した見出しの行は、絞り込みに関わらず描く
                prop_assert!(header_row == Some(pos.row) || shown.contains(pos.row), "{pos:?} は隠した行");
                let cell = sheet.cell_range(pos).unwrap();
                prop_assert!(ranges.iter().any(|range| overlaps(range, &cell)), "{pos:?} {cell:?} に一致がない");
                let expected = if selected.is_some_and(|range| overlaps(range, &cell)) {
                    Hit::Current
                } else {
                    Hit::Match
                };
                prop_assert_eq!(hit, expected, "{:?}", pos);
            }
            for row in 0..sheet.row_count() {
                for column in 0..sheet.row_cell_count(row) {
                    let pos = CellPos::new(row, column);
                    let cell = sheet.cell_range(pos).unwrap();
                    if in_view(pos) && ranges.iter().any(|range| overlaps(range, &cell)) {
                        prop_assert!(found.get(pos).is_some(), "{pos:?} {cell:?} を漏らした");
                    }
                }
            }
            prop_assert!(found.covers(&body, &columns));
        }

        /// 検索バーの一致（[`Pattern::find_all`]）でも同じ: 一致を含むセルは、テキストで一致を含む
        #[test]
        fn search_matches_mark_cells_whose_text_matches(
            text in "[ab,\"\n]{0,40}",
            pattern in prop::sample::select(vec!["a", "b", "ab", ",", "\"", "a,b", "b\n", "a+", "[^,\n]+"]),
        ) {
            let sheet = Sheet::parse(&text, Delimiter::Comma);
            let query = Pattern::new(pattern, PatternKind::Regex, CaseSensitivity::Sensitive).unwrap();
            let ranges = query.find_all(&text);
            let shown = Shown::all(sheet.row_count());
            let viewport = Viewport { displayed: &shown, header_row: None, body: 0..usize::MAX, frozen: 0, columns: 0..usize::MAX };
            let found = found_cells(&sheet, &viewport, Matches { ranges: &ranges, current: None });
            for row in 0..sheet.row_count() {
                for column in 0..sheet.row_cell_count(row) {
                    let pos = CellPos::new(row, column);
                    let cell = sheet.cell_range(pos).unwrap();
                    let marked = found.get(pos).is_some();
                    let matching = ranges.iter().any(|range| overlaps(range, &cell));
                    prop_assert_eq!(marked, matching, "{:?} {:?} {:?}", pos, cell, ranges);
                }
            }
        }
    }

    /// 一致を含むセルは、セルごとに 1 つ（一致がなければ 1 つもない）
    #[test]
    fn counts_the_cells_containing_a_match() {
        let sheet = Sheet::parse(TABLE, Delimiter::Comma);
        let shown = Shown::all(sheet.row_count());
        let viewport = Viewport {
            displayed: &shown,
            header_row: Some(0),
            body: 0..3,
            frozen: 0,
            columns: 0..2,
        };
        let found = |ranges: &[Range<usize>]| {
            let matches = Matches {
                ranges,
                current: None,
            };
            found_cells(&sheet, &viewport, matches)
        };
        // ann の tokyo と cid の tokyo
        let two = found(&[14..19, 34..39]);
        assert_eq!(two.iter().count(), 2);
        let none = found(&[]);
        assert_eq!(none.iter().count(), 0);
    }
}
