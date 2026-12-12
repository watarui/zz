//! Vim の検索の強調表示（'hlsearch'）: 見えている行の一致を範囲の装飾で塗り、`:noh` で消し、
//! スクロール・テキストの変更・検索の状態についていく。
#![expect(
    clippy::single_range_in_vec_init,
    reason = "一致が 1 つだけの期待値をそのまま書く"
)]

use std::ops::Range;

use gpui_kit::{Entity, TestAppContext, VisualTestContext, point, px, size};
use zz_core::config::AppConfig;

use super::super::DocumentView;
use super::super::layout_memo::{text_left, text_left_by_search};
use super::{act, keys, open, selected, text};
use crate::actions::OpenFind;
use crate::test_support::{render, settle_frames};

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

/// 1 行がとても長いテキスト（改行のない JSON など）では、行の中の一致をすべては塗らず、見えている所の近くの
/// 一致だけを塗る。行の途中へ飛んだら、そこの一致を塗る（行の先頭から上限の数までしか塗らない、にはしない）
#[gpui_kit::test]
fn a_very_long_line_marks_only_the_matches_near_the_visible_bytes(cx: &mut TestAppContext) {
    const UNIT: usize = 8;
    const COUNT: usize = 40_000;
    let (view, cx) = open(cx, "a.txt", &"fox bar ".repeat(COUNT), |_| {});
    let matched = |index: usize| index * UNIT..index * UNIT + 3;
    // 塗っている一致は、行の中の一致の、続いた一部
    let in_a_row = |painted: &[Range<usize>]| {
        let first = painted.first().map_or(0, |range| range.start / UNIT);
        painted
            .iter()
            .enumerate()
            .all(|(index, range)| *range == matched(first + index))
    };

    keys(cx, "/fox<enter>");
    let start = marks(&view, cx);
    assert!(start.contains(&matched(0)) && start.contains(&matched(1)));
    assert!(start.len() < COUNT / 8, "{}", start.len());
    assert!(in_a_row(&start));

    // 行の途中（先頭から数えて上限の数を超えた、一致 10,001 個目）へ
    keys(cx, "80001|");
    let middle = marks(&view, cx);
    assert!(middle.contains(&matched(10_000)), "カーソルのある一致");
    assert!(!middle.contains(&matched(0)), "見えていない先頭は塗らない");
    assert!(middle.len() < COUNT / 8, "{}", middle.len());
    assert!(in_a_row(&middle));

    keys(cx, "$");
    let end = marks(&view, cx);
    assert!(end.contains(&matched(COUNT - 1)), "行の最後の一致");
    assert!(in_a_row(&end));

    keys(cx, "0");
    assert_eq!(marks(&view, cx), start, "先頭に戻れば、また先頭の近く");
}

// MARK: 折り返さないときの長い行（行番号の欄あり・横スクロール）

const UNIT: usize = 8;
/// 改行のない 1 行に入れる一致の数（160 KB。先頭から数えた上限の数より多い）
const COUNT: usize = 20_000;
/// Vim の回数の上限（99999）で届く、上限の数より後ろの一致
const MIDDLE: usize = 12_499;

fn unwrapped(config: &mut AppConfig) {
    config.editor.soft_wrap = false;
}

/// `fox bar ` を並べた行の、`index` 個目の一致
fn fox(index: usize) -> Range<usize> {
    index * UNIT..index * UNIT + 3
}

/// 塗っている一致が、`at` 個目の一致とその左右の続いた一致で、画面の幅ほどの数であること
/// （行の先頭から上限の数まで、ではない。右端の 1 つだけ、でもない）
#[track_caller]
fn assert_marked_around(painted: &[Range<usize>], at: usize) {
    // 長い一覧を失敗の文に並べない
    let (count, ends) = (painted.len(), (painted.first(), painted.last()));
    assert!(painted.contains(&fox(at)), "{at}: {count} marks {ends:?}");
    assert!((4..400).contains(&count), "{count} marks {ends:?}");
    let first = painted.first().map_or(0, |range| range.start / UNIT);
    for (index, range) in painted.iter().enumerate() {
        assert_eq!(*range, fox(first + index), "続いた一致");
    }
}

/// 折り返さない設定で、改行のない長い 1 行の行末へ行くと、行末の近くの見えている一致を塗る
#[gpui_kit::test]
fn an_unwrapped_long_line_marks_the_matches_at_its_end(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", &"fox bar ".repeat(COUNT), unwrapped);
    keys(cx, "/fox<enter>$");
    assert_marked_around(&marks(&view, cx), COUNT - 1);
    keys(cx, "0");
    assert_marked_around(&marks(&view, cx), 0);
}

/// 同じ行の途中へ横にスクロールしたら、そこで見えている一致を塗る
#[gpui_kit::test]
fn an_unwrapped_long_line_marks_the_matches_in_its_middle(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", &"fox bar ".repeat(COUNT), unwrapped);
    keys(cx, &format!("/fox<enter>{}|", MIDDLE * UNIT + 1));
    assert_marked_around(&marks(&view, cx), MIDDLE);
}

/// 長い行の末尾の近くにいて、下が短い行でも、長い行の見えている一致を塗る。短い行は、見えている桁に何もない
#[gpui_kit::test]
fn an_unwrapped_long_line_above_short_lines_marks_the_matches_at_its_end(cx: &mut TestAppContext) {
    let text = format!("{}\nfox\nfox bar fox\n", "fox bar ".repeat(COUNT));
    let (view, cx) = open(cx, "a.txt", &text, unwrapped);
    keys(cx, "/fox<enter>gg$");
    assert_marked_around(&marks(&view, cx), COUNT - 1);
    // 行をまたぐ一致も、見えている所にかかれば塗る
    keys(cx, "/bar \\nfox<enter>gg$");
    assert_eq!(marks(&view, cx), [COUNT * UNIT - 4..COUNT * UNIT + 4]);
    keys(cx, "/fox<enter>gg$");
    // 行頭に戻れば、短い行の一致も見えている
    keys(cx, "0");
    let painted = marks(&view, cx);
    let below = COUNT * UNIT + 1;
    for range in [
        fox(0),
        below..below + 3,
        below + 4..below + 7,
        below + 12..below + 15,
    ] {
        assert!(painted.contains(&range), "{range:?}");
    }
}

/// 長い行が見えている間は、行ごとに次の行までしか読まずに一致を求めるので、3 行以上にまたがる一致は塗らない
/// （制限。2 行にまたがる一致は塗る）。長い行のないテキストの同じ一致は塗る
/// （`ordinary_lines_mark_a_match_across_three_lines`）
#[gpui_kit::test]
fn a_match_across_three_lines_is_not_marked_on_a_long_line(cx: &mut TestAppContext) {
    let text = format!("{}\nx\nfox\n", "fox bar ".repeat(COUNT));
    let (view, cx) = open(cx, "a.txt", &text, unwrapped);
    let end = COUNT * UNIT;
    keys(cx, "/bar \\nx<enter>gg$");
    assert_eq!(marks(&view, cx), [end - 4..end + 2]);
    keys(cx, "/bar \\nx\\nfox<enter>gg$");
    assert_eq!(marks(&view, cx), NONE);
}

/// 長い行のないテキストでは、3 行にまたがる一致も塗る
#[gpui_kit::test]
fn ordinary_lines_mark_a_match_across_three_lines(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "fox bar \nx\nfox\n", unwrapped);
    keys(cx, "/bar \\nx\\nfox<enter>gg$");
    assert_eq!(marks(&view, cx), [4..14]);
}

/// CSV は既定で折り返さない。幅のとても広い行をテキストのまま横にスクロールしても、見えている一致を塗る
#[gpui_kit::test]
fn a_very_wide_csv_row_marks_the_matches_scrolled_into_view(cx: &mut TestAppContext) {
    let row = "fox,bar,".repeat(COUNT);
    let text = format!("{row}\n{row}\n");
    let (view, cx) = open(cx, "a.csv", &text, |config| config.csv.table = false);
    keys(cx, "/fox<enter>$");
    let painted = marks(&view, cx);
    let second = COUNT * UNIT + 1;
    let (above, below): (Vec<_>, Vec<_>) = painted
        .iter()
        .cloned()
        .partition(|range| range.end < second);
    assert_marked_around(&above, COUNT - 1);
    // 下の行も同じ桁が見えている
    let below: Vec<_> = below
        .iter()
        .map(|range| range.start - second..range.end - second)
        .collect();
    assert_eq!(below, above);
}

/// 行の長さがふつうなら、行が多くて 3 画面分のバイト数が大きくても（幅の広い CSV・1 段落 1 行の文章）、今までどおり
/// 見えている行の前後 1 画面分の一致をすべて塗る（見えている桁だけ、にはしない）。横にスクロールした先の一致も塗る
#[gpui_kit::test]
fn ordinary_wide_lines_are_marked_whole_with_the_lines_around_the_screen(cx: &mut TestAppContext) {
    const WIDTH: usize = 60;
    let row = "fox,bar,".repeat(WIDTH);
    let text = format!("{row}\n").repeat(400);
    let (view, cx) = open(cx, "a.csv", &text, |config| config.csv.table = false);
    // ファイルの途中（上にも 1 画面分ある所）で、行末へ
    keys(cx, "/fox<enter>200G$");
    let painted = marks(&view, cx);
    let shown = visible(&view, cx);
    let line = row.len() + 1;
    assert!(
        shown.len() * 3 * line > 64 * 1024,
        "3 画面分は長い行の目安より大きい: {shown:?}"
    );
    for (at, place) in [(199, "カーソルの行"), (shown.end + 1, "画面の下の行")] {
        for index in [0, WIDTH - 1] {
            let found = fox(index);
            let found = found.start + at * line..found.end + at * line;
            assert!(painted.contains(&found), "{place}の {index} 個目");
        }
    }
}

// MARK: 見えているバイトの範囲の覚え

/// 描いてから、見えているバイトの範囲を求めた回数を読む
fn visible_measured(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> usize {
    settle_frames(cx);
    view.read_with(cx, |view, _| view.layout_computed().visible)
}

/// 長い行の一致を塗っている間、見えているバイトの範囲を求めるのは配置が変わったときだけ: 同じ配置を描き直しても
/// 求めず、横のスクロール・幅の変更で 1 回、編集で 2 回（描く前と、配置のあと）
#[gpui_kit::test]
fn visible_bytes_of_a_long_line_are_found_once_per_layout(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", &"fox bar ".repeat(COUNT), unwrapped);
    keys(cx, &format!("/fox<enter>{}|", MIDDLE * UNIT + 1));
    let start = visible_measured(&view, cx);
    assert!(start > 0);
    for _ in 0..3 {
        view.update(cx, |_, cx| cx.notify());
        settle_frames(cx);
    }
    assert_eq!(visible_measured(&view, cx), start, "同じ配置");
    view.update(cx, |view, cx| {
        view.editor.update(cx, |state, cx| {
            let offset = state.scroll_offset();
            state.set_scroll_offset(point(offset.x - px(50.), offset.y), cx);
        });
    });
    assert_eq!(visible_measured(&view, cx), start + 1, "横のスクロール");
    let viewport = cx.update(|window, _| window.viewport_size());
    cx.simulate_resize(size(viewport.width * 0.8, viewport.height));
    assert_eq!(visible_measured(&view, cx), start + 2, "幅の変更");
    keys(cx, "x");
    assert_eq!(visible_measured(&view, cx), start + 4, "編集");
    // 覚えた範囲で塗っても、見えている一致を塗っている
    keys(cx, "u");
    assert_marked_around(&marks(&view, cx), MIDDLE);
}

// MARK: 本文の左端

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
        title: title.to_string(),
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
    let (holder, cx) = cx.add_window_view(|_, _| super::measure::Holder(None));
    cx.update(|window, _| window.activate_window());
    let diff = cx.update(|window, cx| {
        let view = cx.new(|cx| DiffView::new(old, new, AppConfig::default(), host, window, cx));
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

/// 検索バーの一致も、折り返さない長い行の途中で、見えているものを塗る
#[gpui_kit::test]
fn the_find_bar_marks_the_matches_in_the_middle_of_an_unwrapped_long_line(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", &"fox bar ".repeat(COUNT), unwrapped);
    keys(cx, &format!("{}|", MIDDLE * UNIT + 1));
    act(cx, OpenFind);
    keys(cx, "fox");
    for _ in 0..3 {
        let chosen = selected(&view, cx);
        assert!(chosen.start >= MIDDLE * UNIT, "{chosen:?}");
        assert_marked_around(&marks(&view, cx), chosen.start / UNIT);
        keys(cx, "<enter>");
    }
}
