//! Vim の検索の強調表示（'hlsearch'）: 見えている行の一致を範囲の装飾で塗り、`:noh` で消し、
//! スクロール・テキストの変更・検索の状態についていく。
#![expect(
    clippy::single_range_in_vec_init,
    reason = "一致が 1 つだけの期待値をそのまま書く"
)]

use std::ops::Range;

use gpui_kit::base::input::{EditorState, InputHitArea, RopeExt as _};
use gpui_kit::{Entity, Pixels, TestAppContext, VisualTestContext, point, px};
use zz_core::config::AppConfig;

use super::super::DocumentView;
use super::super::invisibles::text_left;
use super::{keys, open, text};
use crate::test_support::render;

const NONE: [Range<usize>; 0] = [];

/// 描いてから、塗っている範囲を読む
fn marks(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> Vec<Range<usize>> {
    render(cx);
    view.read_with(cx, DocumentView::match_mark_ranges)
}

/// エディタコンポーネントが最後に配置した、少しでも見えている行（0 始まり。終わりを含まない）
fn visible(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> Range<usize> {
    view.read_with(cx, |view, cx| view.editor.read(cx).visible_row_range())
        .expect("the editor has been laid out")
}

#[gpui_kit::test]
fn searching_marks_the_matches_and_nohlsearch_clears_them(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "foo bar foo\nbaz Foo\n", |_| {});
    assert_eq!(marks(&view, cx), NONE, "まだ探していない");
    keys(cx, "/foo<enter>");
    assert_eq!(marks(&view, cx), [0..3, 8..11, 16..19]);
    keys(cx, ":nohl<enter>");
    assert_eq!(marks(&view, cx), NONE);
    // 探し直したらまた出す
    keys(cx, "n");
    assert_eq!(marks(&view, cx), [0..3, 8..11, 16..19]);
    // 大文字があれば区別する（smartcase）
    keys(cx, "/Foo<enter>");
    assert_eq!(marks(&view, cx), [16..19]);
}

/// 打っている間は入力中のパターン。取り消したら元に戻す
#[gpui_kit::test]
fn typing_a_search_marks_the_typed_pattern(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "foo bar foo\nbaz\n", |_| {});
    keys(cx, "/foo<enter>");
    keys(cx, "/");
    assert_eq!(
        marks(&view, cx),
        [0..3, 8..11],
        "開いただけなら直前の検索のまま"
    );
    keys(cx, "ba");
    assert_eq!(marks(&view, cx), [4..6, 12..14]);
    keys(cx, "<esc>");
    assert_eq!(marks(&view, cx), [0..3, 8..11]);
}

#[gpui_kit::test]
fn marks_follow_text_changes(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "foo foo\n", |_| {});
    keys(cx, "/foo<enter>");
    assert_eq!(marks(&view, cx), [0..3, 4..7]);
    keys(cx, "x");
    assert_eq!(text(&view, cx), "foo oo\n");
    assert_eq!(marks(&view, cx), [0..3]);
    keys(cx, "u");
    assert_eq!(marks(&view, cx), [0..3, 4..7]);
}

/// 空の所にも一致するパターン（`^` `a*`）で落ちず、空の一致は塗らない
#[gpui_kit::test]
fn patterns_matching_the_empty_string_do_not_break(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "baa\nab\n", |_| {});
    keys(cx, "/^<enter>");
    assert_eq!(marks(&view, cx), NONE);
    keys(cx, "/a*<enter>");
    assert_eq!(marks(&view, cx), [1..3, 4..5]);
    keys(cx, "/(<enter>");
    assert_eq!(marks(&view, cx), NONE, "読めないパターン");
}

/// 一致がとても多い大きなファイルでも、塗るのは見えている行の前後 1 画面分だけ。スクロールするとついていく
#[gpui_kit::test]
fn only_lines_near_the_screen_are_marked(cx: &mut TestAppContext) {
    let line = "a".repeat(40);
    let big = format!("{line}\n").repeat(5_000);
    let (view, cx) = open(cx, "big.txt", &big, |_| {});
    keys(cx, "/a<enter>");
    let first = marks(&view, cx);
    let shown = visible(&view, cx);
    let page = shown.len();
    let line_len = line.len() + 1;
    let lines: Vec<usize> = first.iter().map(|range| range.start / line_len).collect();
    assert!(lines.iter().all(|&at| at < shown.end + page), "{shown:?}");
    // 見えている行は全部塗り、前後 1 画面分より先は塗らない
    assert!(first.len() >= page * line.len(), "{}", first.len());
    assert!(first.len() <= 3 * page * line.len(), "{}", first.len());

    keys(cx, "G");
    let last = marks(&view, cx);
    let shown = visible(&view, cx);
    assert!(shown.contains(&4_999), "{shown:?}");
    let lines: Vec<usize> = last.iter().map(|range| range.start / line_len).collect();
    assert!(lines.contains(&4_999), "最後の行も塗る");
    assert!(
        lines.iter().all(|&at| at + page >= shown.start),
        "{shown:?}"
    );
}

#[gpui_kit::test]
fn turning_vim_off_clears_the_marks(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "foo\n", |_| {});
    keys(cx, "/foo<enter>");
    assert_eq!(marks(&view, cx), [0..3]);
    let mut config = AppConfig::default();
    config.keymap = zz_core::config::KeyStyle::Plain;
    cx.update(|window, cx| {
        view.update(cx, |view, cx| view.set_config(config, window, cx));
    });
    assert_eq!(marks(&view, cx), NONE);
}

// MARK: 折り返さないとき（行番号の欄あり・横スクロール）

const UNIT: usize = 8;
/// 改行のない 1 行に並べる `fox bar ` の数（160 KB）
const COUNT: usize = 20_000;
/// 行の途中の `fox bar `（`|` の回数の上限 99999 で届く所）
const MIDDLE: usize = 12_499;

fn unwrapped(config: &mut AppConfig) {
    config.editor.soft_wrap = false;
}

/// `fox bar ` を並べた行の、`index` 個目の一致
fn fox(index: usize) -> Range<usize> {
    index * UNIT..index * UNIT + 3
}

/// 3 行にまたがる一致も塗る
#[gpui_kit::test]
fn a_match_across_three_lines_is_marked(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "fox bar \nx\nfox\n", unwrapped);
    keys(cx, "/bar \\nx\\nfox<enter>gg$");
    assert_eq!(marks(&view, cx), [4..14]);
}

/// 幅の広い行（幅の広い CSV・1 段落 1 行の文章）も、見えている行の前後 1 画面分の一致をすべて塗る（見えている桁
/// だけ、にはしない）。横にスクロールした先の一致も塗る
#[gpui_kit::test]
fn wide_lines_are_marked_whole_with_the_lines_around_the_screen(cx: &mut TestAppContext) {
    const WIDTH: usize = 60;
    let row = "fox,bar,".repeat(WIDTH);
    let text = format!("{row}\n").repeat(400);
    let (view, cx) = open(cx, "a.csv", &text, |config| config.csv.table = false);
    // ファイルの途中（上にも 1 画面分ある所）で、行末へ
    keys(cx, "/fox<enter>200G$");
    let painted = marks(&view, cx);
    let shown = visible(&view, cx);
    let line = row.len() + 1;
    for (at, place) in [(199, "カーソルの行"), (shown.end + 1, "画面の下の行")] {
        for index in [0, WIDTH - 1] {
            let found = fox(index);
            let found = found.start + at * line..found.end + at * line;
            assert!(painted.contains(&found), "{place}の {index} 個目");
        }
    }
}

// MARK: 本文の左端

/// 本文の左端の x の、前の求め方（[`text_left`] の式と比べる）。
///
/// 横にスクロールしていなければ、見えている最初の行（`row`）の行頭の x。スクロールしていると行頭は枠の外なので、
/// 枠の左端から右へ、行番号の欄を抜ける所を 0.5 px まで二分して探す
fn text_left_by_search(state: &EditorState, row: usize) -> Option<Pixels> {
    if state.scroll_offset().x == px(0.) {
        let first = state.text().line_start_offset(row);
        return Some(state.range_to_bounds(&(first..first))?.left());
    }
    let input = state.input_bounds();
    let in_gutter = |x| {
        state
            .hit_test(point(x, input.top()))
            .is_some_and(|hit| matches!(hit.area, InputHitArea::Gutter { .. }))
    };
    let (mut gutter, mut text) = (input.left(), input.right());
    if !in_gutter(gutter) {
        return Some(gutter);
    }
    while text - gutter > px(0.5) {
        let middle = gutter + (text - gutter) * 0.5;
        if in_gutter(middle) {
            gutter = middle;
        } else {
            text = middle;
        }
    }
    Some(text)
}

/// 本文の左端の式（[`text_left`]）と、前の求め方（行頭の位置か、行番号の欄との境を探す）の差（px）。描いてから読む
fn left_gap(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> f32 {
    render(cx);
    view.read_with(cx, |view, cx| {
        let state = view.editor.read(cx);
        let rows = state
            .visible_row_range()
            .expect("the editor has been laid out");
        let formula = text_left(state).expect("the editor has been laid out");
        let searched = text_left_by_search(state, rows.start).expect("the gutter is found");
        (f32::from(formula) - f32::from(searched)).abs()
    })
}

/// 本文の左端は、式でも前の求め方と 0.5 px より近い: 行番号あり・なし、横にスクロールしていない・行の途中・行末
#[gpui_kit::test]
fn the_text_left_formula_matches_the_search_with_and_without_line_numbers(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", &"fox bar ".repeat(COUNT), unwrapped);
    let middle = format!("{}|", MIDDLE * UNIT + 1);
    for (typed, scrolled) in [
        ("", false),
        (middle.as_str(), true),
        ("$", true),
        ("0", false),
    ] {
        for numbers in [":set nu<enter>", ":set nonu<enter>"] {
            keys(cx, numbers);
            keys(cx, typed);
            let gap = left_gap(&view, cx);
            assert!(gap < 0.5, "{typed} {numbers}: {gap} px");
            let x = view.read_with(cx, |view, cx| view.editor.read(cx).scroll_offset().x);
            assert_eq!(x < gpui_kit::px(0.), scrolled, "{typed} {numbers}: {x:?}");
        }
    }
}

/// 行番号の桁が増える前後（9,999 行から 10,000 行へ。少ない桁は欄の幅が変わらない）も、式は前の求め方と 0.5 px
/// より近い
#[gpui_kit::test]
fn the_text_left_formula_follows_a_wider_line_number_column(cx: &mut TestAppContext) {
    let text = format!("{}abc", "abc\n".repeat(9_998));
    let (view, cx) = open(cx, "a.txt", &text, |_| {});
    let before = view.read_with(cx, |view, cx| text_left(view.editor.read(cx)));
    assert!(left_gap(&view, cx) < 0.5);
    keys(cx, "yyp");
    let gap = left_gap(&view, cx);
    let after = view.read_with(cx, |view, cx| text_left(view.editor.read(cx)));
    assert!(gap < 0.5, "{gap} px");
    assert!(after > before, "行番号の欄が広がる: {before:?} → {after:?}");
}

/// 差分の一覧（行番号の左に記号の欄がある）でも、式は前の求め方と 0.5 px より近い
#[gpui_kit::test]
fn the_text_left_formula_matches_the_search_in_a_diff_listing(cx: &mut TestAppContext) {
    use std::sync::Arc;

    use gpui_kit::AppContext as _;
    use zz_core::app::diff::DiffInput;

    use crate::diff_view::DiffView;
    use crate::host::memory::MemoryHost;

    let side = |title: &str, text: String| DiffInput {
        title: title.into(),
        text: text.into(),
    };
    let old = side("old.txt", "abc\n".repeat(30));
    let new = side(
        "new.txt",
        format!("{}x\n{}", "abc\n".repeat(15), "abc\n".repeat(15)),
    );
    let host: Arc<dyn crate::host::Host> = Arc::new(MemoryHost::default());
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::shortcuts::bind(cx);
        crate::theme::load(cx);
    });
    let (holder, cx) = cx.add_window_view(|_, _| crate::test_support::DiffHolder(None));
    cx.update(|window, _| window.activate_window());
    let diff = cx.update(|window, cx| {
        let view = cx.new(|cx| {
            DiffView::new(
                old,
                new,
                crate::test_support::document_view_config(),
                host,
                window,
                cx,
            )
        });
        holder.update(cx, |holder, _| holder.0 = Some(view.clone()));
        view
    });
    cx.run_until_parked();
    render(cx);
    let listings = diff.read_with(cx, |diff, _| diff.listing_views());
    assert_ne!(listings.len(), 0);
    for listing in &listings {
        let gap = left_gap(listing, cx);
        assert!(gap < 0.5, "{gap} px");
    }
}
