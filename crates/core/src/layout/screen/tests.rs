use proptest::prelude::*;

use super::*;

#[test]
fn screen_lines_keep_the_margin_inside_the_visible_lines() {
    let visible = VisibleLines::uniform(10..=31);
    assert_eq!(visible.keep_margin(10, 99, 3), 13);
    assert_eq!(visible.keep_margin(31, 99, 3), 28);
    assert_eq!(visible.keep_margin(20, 99, 3), 20);
    assert_eq!(visible.keep_margin(10, 99, 0), 10);
    // 見えている一番上がテキストの頭なら上には、最後の行が見えていれば下には残さない
    assert_eq!(VisibleLines::uniform(0..=21).keep_margin(0, 99, 3), 0);
    assert_eq!(VisibleLines::uniform(79..=100).keep_margin(99, 99, 3), 99);
    // 見えている行が足りなければ、下と上から交互に削った所（5 行なら真ん中）
    assert_eq!(VisibleLines::uniform(10..=14).keep_margin(10, 99, 3), 12);
}

/// `first` 行から、行ごとに `rows` 段ずつ見える（0 段の行は畳んで隠れた行）
fn shown(first: usize, rows: &[usize], head_hidden: bool) -> VisibleLines {
    let lines = rows
        .iter()
        .enumerate()
        .flat_map(|(index, &count)| std::iter::repeat_n(first + index, count));
    VisibleLines::from_rows(lines, head_hidden).expect("some line has rows")
}

/// 畳んで隠れた行へは動かない。畳んだ所は頭の行の 1 段だけを余白に数え、行き先が畳んだ所の中なら頭の行へ寄せる
#[test]
fn screen_lines_skip_the_folded_lines() {
    let folded = |first: usize, last: usize| {
        VisibleLines::from_rows((first..=100).chain(2101..=last), false).expect("rows are given")
    };
    assert_eq!(folded(98, 2120).keep_margin(98, 9999, 3), 2101);
    assert_eq!(folded(80, 2102).keep_margin(2102, 9999, 3), 99);
    assert_eq!(folded(90, 2120).keep_margin(500, 9999, 3), 100);
}

#[test]
fn screen_lines_count_the_margin_in_screen_rows() {
    // 一番上の 8 段の行だけで上の余白が足りる（23 段の画面で、Neovim の `H` と同じ 2 行目）
    let mut rows = vec![8];
    rows.extend([1; 15]);
    assert_eq!(shown(49, &rows, false).keep_margin(49, 199, 3), 50);
}

#[test]
fn a_line_whose_head_is_hidden_counts_only_as_the_margin_above() {
    let mut rows = vec![5];
    rows.extend([1; 41]);
    assert_eq!(shown(0, &rows, true).keep_margin(0, 199, 3), 1);
}

#[test]
fn a_long_line_over_the_margin_is_kept_by_the_rows_around_its_head() {
    // 短い 3 行と、下の余白にかかる 20 段の行（23 段の画面）。頭の段の上に 3 段が残る長い行へ
    let rows = [1, 1, 1, 20];
    assert_eq!(shown(49, &rows, false).keep_margin(49, 199, 3), 52);
    // どの行の頭の段の上下にも余白が残らなければ、下と上から交互に削った所（Neovim と同じ）
    let rows = [20, 1, 1, 1];
    assert_eq!(shown(49, &rows, false).keep_margin(49, 199, 3), 50);
}

proptest! {
    /// 寄せた行き先は、見えている段のある行（テキストの中にある分）のどれか
    #[test]
    fn keeping_the_margin_lands_on_a_line_with_rows(
        start in 0usize..200,
        rows in prop::collection::vec(0usize..12, 1..60),
        head_hidden: bool,
        last_line in 0usize..300,
        line in 0usize..300,
        margin in 0usize..20,
    ) {
        prop_assume!(rows.iter().any(|&count| count > 0));
        let visible = shown(start, &rows, head_hidden);
        let kept = visible.keep_margin(line, last_line, margin);
        let in_text: Vec<usize> = visible
            .shown()
            .iter()
            .map(|&(shown_line, _)| shown_line)
            .filter(|&shown_line| shown_line <= last_line)
            .collect();
        if in_text.is_empty() {
            prop_assert_eq!(kept, last_line);
        } else {
            prop_assert!(in_text.contains(&kept), "{line} → {kept}");
        }
    }
}
