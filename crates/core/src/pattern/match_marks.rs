//! 検索の一致の塗り分け: 今いる一致（濃く塗る）と、ほかの一致。
//!
//! どれを「今いる一致」にするかは、ここと呼び出し側の状態機械が決める（Vim の検索は
//! `vim::SearchHighlight::marks`、検索・置換バーは `app::find::FindBar::marks`）。画面は返った [`MatchMark`] を、
//! 種類ごとの色でそのまま塗る。
//!
//! 範囲はすべてテキスト全体の UTF-8 のバイトオフセット。

use std::ops::Range;

use crate::text::TextSource;

/// 一致の塗り方
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MatchMarkKind {
    /// ほかの一致
    Match,
    /// 今いる一致（ほかの一致より濃く塗る）
    Current,
}

/// 塗る一致 1 つ
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MatchMark {
    pub range: Range<usize>,
    pub kind: MatchMarkKind,
}

/// 一致（重ならず昇順）を塗る形にする。
///
/// `current` が空でなければ、それを今いる一致にし、ほかの一致からはそれと重なる所を除く（Neovim の
/// `IncSearch` と同じく、今いる一致の色をほかの一致の色より上にする。飛ぶ先がほかの一致とずれていることがある）。
/// 空の範囲は塗らない。返す範囲は重ならず、昇順で、空でなく、今いる一致は多くても 1 つ
#[must_use]
pub fn marks(ranges: &[Range<usize>], current: Option<Range<usize>>) -> Vec<MatchMark> {
    let ranges = ranges.iter().filter(|range| !range.is_empty());
    let mark = |range: Range<usize>, kind| MatchMark { range, kind };
    let Some(current) = current.filter(|current| !current.is_empty()) else {
        return ranges
            .map(|range| mark(range.clone(), MatchMarkKind::Match))
            .collect();
    };
    let mut out = Vec::new();
    // 今いる一致より前の部分・今いる一致・後ろの部分の順に並べる（どれも昇順で重ならない）
    for range in ranges.clone().filter(|range| range.start < current.start) {
        out.push(mark(
            range.start..range.end.min(current.start),
            MatchMarkKind::Match,
        ));
    }
    out.push(mark(current.clone(), MatchMarkKind::Current));
    for range in ranges.filter(|range| range.end > current.end) {
        out.push(mark(
            range.start.max(current.end)..range.end,
            MatchMarkKind::Match,
        ));
    }
    out
}

/// 一致（重ならず昇順）のうち、`offset` を含むもの（`start <= offset < end`）。
///
/// カーソルのある一致を今いる一致にするとき（Neovim の `CurSearch`）に使う。カーソルが一致の途中にあっても含む
#[must_use]
pub fn containing(ranges: &[Range<usize>], offset: usize) -> Option<Range<usize>> {
    let index = ranges.partition_point(|range| range.end <= offset);
    ranges
        .get(index)
        .filter(|range| range.start <= offset)
        .cloned()
}

/// 一致（重ならず昇順。重なっていても、頭と終わりがどちらも昇順ならよい）のうち、`bytes` にかかるもの。
///
/// 端で接するだけの一致（`end == bytes.start` か `start == bytes.end`）は含まない。二分探索で切り出すので、
/// 見えている所の一致だけを塗るとき（Shell の文書の一致の塗りと、2 文字で跳ぶの一致）に、一致の数によらず速い
#[must_use]
pub fn touching<'a>(ranges: &'a [Range<usize>], bytes: &Range<usize>) -> &'a [Range<usize>] {
    let first = ranges.partition_point(|range| range.end <= bytes.start);
    let end = ranges
        .partition_point(|range| range.start < bytes.end)
        .max(first);
    ranges.get(first..end).unwrap_or_default()
}

/// 見えている範囲（行・段・列）に、前後 1 画面分ずつ足した範囲。一致を求めるのをここまで広げておき、
/// 少しのスクロールでは求め直さない（Shell の文書の一致の塗りと、表の一致を含むセル）
#[must_use]
pub fn padded(visible: &Range<usize>) -> Range<usize> {
    let page = visible.len().max(1);
    visible.start.saturating_sub(page)..visible.end.saturating_add(page)
}

/// 行（0 始まり。終わりを含まない）が覆うテキストの範囲。最後の行は改行まで含む。
/// 行がテキストの外なら（空の行の範囲も）`None`
#[must_use]
pub fn line_span<T: TextSource + ?Sized>(text: &T, lines: Range<usize>) -> Option<Range<usize>> {
    let count = text.line_count();
    let (first, end) = (lines.start.min(count), lines.end.min(count));
    if first >= end {
        return None;
    }
    let stop = if end < count {
        text.line_start(end)
    } else {
        text.len()
    };
    Some(text.line_start(first)..stop)
}

#[cfg(test)]
#[expect(
    clippy::single_range_in_vec_init,
    reason = "一致が 1 つだけの期待値をそのまま書く"
)]
mod tests {
    use proptest::prelude::*;

    use super::MatchMarkKind::{Current, Match};
    use super::*;
    use crate::text::StringText;

    #[test]
    fn touching_an_empty_list_finds_nothing() {
        assert_eq!(touching(&[], &(0..10)), [] as [Range<usize>; 0]);
    }

    #[test]
    fn touching_skips_matches_wholly_before_or_after() {
        let ranges = [0..2, 4..6, 20..22];
        assert_eq!(touching(&ranges, &(10..15)), [] as [Range<usize>; 0]);
        assert_eq!(touching(&ranges, &(30..40)), [] as [Range<usize>; 0]);
        assert_eq!(touching(&ranges, &(3..12)), [4..6]);
    }

    #[test]
    fn touching_leaves_out_matches_that_only_meet_the_edge() {
        let ranges = [0..4, 8..12];
        assert_eq!(touching(&ranges, &(4..8)), [] as [Range<usize>; 0]);
    }

    #[test]
    fn touching_keeps_matches_that_partly_overlap() {
        let ranges = [0..4, 6..9, 12..16];
        assert_eq!(touching(&ranges, &(3..13)), [0..4, 6..9, 12..16]);
        assert_eq!(touching(&ranges, &(7..8)), [6..9]);
    }

    #[test]
    fn padding_adds_a_page_on_each_side() {
        assert_eq!(padded(&(10..30)), 0..50);
        assert_eq!(padded(&(30..50)), 10..70);
        assert_eq!(padded(&(0..0)), 0..1);
    }

    fn shown(marks: &[MatchMark]) -> Vec<(Range<usize>, MatchMarkKind)> {
        marks
            .iter()
            .map(|mark| (mark.range.clone(), mark.kind))
            .collect()
    }

    #[test]
    fn without_a_current_match_every_match_is_plain() {
        assert_eq!(
            shown(&marks(&[0..3, 5..7], None)),
            [(0..3, Match), (5..7, Match)]
        );
        assert_eq!(shown(&marks(&[0..3], Some(4..4))), [(0..3, Match)]);
        assert_eq!(shown(&marks(&[], None)), []);
    }

    #[test]
    fn the_current_match_is_marked_current() {
        assert_eq!(
            shown(&marks(&[0..3, 5..7, 9..10], Some(5..7))),
            [(0..3, Match), (5..7, Current), (9..10, Match)]
        );
    }

    /// 飛ぶ先がほかの一致とずれていたら（`aaaa` を `/aa` で 1 文字目から探したときなど）、重なる所は今いる一致の色
    #[test]
    fn other_matches_are_cut_where_the_current_one_overlaps() {
        assert_eq!(
            shown(&marks(&[0..2, 2..4], Some(1..3))),
            [(0..1, Match), (1..3, Current), (3..4, Match)]
        );
        assert_eq!(
            shown(&marks(&[0..10], Some(3..5))),
            [(0..3, Match), (3..5, Current), (5..10, Match)]
        );
        // 見えている一致の外にあっても、今いる一致として返す
        assert_eq!(
            shown(&marks(&[0..2], Some(8..9))),
            [(0..2, Match), (8..9, Current)]
        );
    }

    #[test]
    fn empty_matches_are_not_marked() {
        assert_eq!(shown(&marks(&[0..0, 1..2], None)), [(1..2, Match)]);
        assert_eq!(shown(&marks(&[0..0, 1..2], Some(1..2))), [(1..2, Current)]);
    }

    #[test]
    fn containing_finds_the_match_under_the_offset() {
        let ranges = [0..3, 8..11, 16..19];
        assert_eq!(containing(&ranges, 0), Some(0..3));
        assert_eq!(containing(&ranges, 2), Some(0..3), "途中でも");
        assert_eq!(containing(&ranges, 3), None, "終わりは含まない");
        assert_eq!(containing(&ranges, 10), Some(8..11));
        assert_eq!(containing(&ranges, 12), None);
        assert_eq!(containing(&ranges, 18), Some(16..19));
        assert_eq!(containing(&ranges, 30), None);
        assert_eq!(containing(&[], 0), None);
        assert_eq!(containing(&[2..2, 2..4], 2), Some(2..4));
    }

    #[test]
    fn line_span_covers_whole_lines() {
        let text = StringText::new("ab\ncd\nef");
        assert_eq!(line_span(&text, 0..1), Some(0..3));
        assert_eq!(line_span(&text, 1..3), Some(3..8));
        assert_eq!(line_span(&text, 1..10), Some(3..8));
        assert_eq!(line_span(&text, 2..2), None);
        assert_eq!(line_span(&text, 5..9), None);
        assert_eq!(line_span(&StringText::new(""), 0..1), Some(0..0));
    }

    /// 重ならず昇順の範囲（空のものも混ぜる）
    fn sorted_ranges() -> impl Strategy<Value = Vec<Range<usize>>> {
        prop::collection::vec((0usize..4, 0usize..4), 0..8).prop_map(|steps| {
            let mut at = 0;
            steps
                .into_iter()
                .map(|(gap, len)| {
                    let start = at + gap;
                    at = start + len;
                    start..at
                })
                .collect()
        })
    }

    /// 塗る所（1 バイトずつ）
    fn covered(
        ranges: impl IntoIterator<Item = Range<usize>>,
    ) -> std::collections::BTreeSet<usize> {
        ranges.into_iter().flatten().collect()
    }

    proptest! {
        /// 塗る範囲は重ならず昇順で空でなく、今いる一致は渡したもの 1 つだけ。塗る所は、一致と今いる一致を
        /// 合わせた所と同じ（どの一致も消さない）。今いる一致でないものは、どれかの一致の中にある
        #[test]
        fn marks_keep_every_match_and_show_one_current(
            ranges in sorted_ranges(),
            current in proptest::option::of((0usize..30, 0usize..5).prop_map(|(start, len)| start..start + len)),
        ) {
            let marked = marks(&ranges, current.clone());
            for pair in marked.windows(2) {
                prop_assert!(pair[0].range.end <= pair[1].range.start, "{marked:?}");
            }
            prop_assert!(marked.iter().all(|mark| !mark.range.is_empty()));
            let currents: Vec<_> = marked.iter().filter(|mark| mark.kind == Current).collect();
            let wanted = current.clone().filter(|current| !current.is_empty());
            prop_assert_eq!(currents.len(), usize::from(wanted.is_some()));
            if let (Some(mark), Some(wanted)) = (currents.first(), &wanted) {
                prop_assert_eq!(&mark.range, wanted);
            }
            for mark in marked.iter().filter(|mark| mark.kind == Match) {
                prop_assert!(
                    ranges.iter().any(|range| range.start <= mark.range.start && mark.range.end <= range.end),
                    "{mark:?}"
                );
            }
            let expected = covered(ranges.iter().cloned().chain(wanted));
            prop_assert_eq!(covered(marked.into_iter().map(|mark| mark.range)), expected);
        }

        /// `containing` は、位置を含む一致があればそれ、なければ `None`（前から 1 つずつ見たのと同じ）
        #[test]
        fn containing_agrees_with_a_linear_scan(ranges in sorted_ranges(), offset in 0usize..40) {
            let expected = ranges.iter().find(|range| range.contains(&offset)).cloned();
            prop_assert_eq!(containing(&ranges, offset), expected);
        }
    }
}
