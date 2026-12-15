//! 差分ビューアだけを見えないウインドウに出し、上のバーのボタン・キー・スクロールを確かめるテスト。
//!
//! 見せる一覧の中身そのもの（行の並べ方）は `zz-core` の `app::diff` のテストにある。ここでは、切り替えたときに
//! Core の差分と画面の一覧がそろうこと・左右の画面のつなぎ込みを確かめる。一覧の画面（文書の画面とテキストのタブ）に
//! よらないものは、本体を一覧の画面の種類を受け取る関数にし、種類ごとに `#[test]` を作る（`document_view`・`text_tab`）。
//! タブとしての動き（開く・閉じる・セッションに残さない）は `workspace::ui_tests::compare_tests` にある。

use std::sync::Arc;

use gpui_kit::test::TestWindowExt;
use gpui_kit::{App, Entity, EntityId, ScrollDelta, TestAppContext, VisualTestContext};
use zz_core::app::diff::{
    CompareDirection, DiffInput, DiffLayout, DiffProgress, DiffScope, Granularity, Listings,
};
use zz_core::config::AppConfig;
use zz_core::sheet::Delimiter;
use zz_core::transform::line_diff::Precision;

use super::listing_view::{ListingKind, ListingView};
use super::{
    DiffView, Half, NextDiffChange, PreviousDiffChange, ToggleDiffLayout, ToggleDiffScope,
};
use crate::diff_view::toolbar::DiffToolbar as _;
use crate::host::memory::MemoryHost;
use crate::test_support::{
    Room, act, capture_log, click, clipboard, clipboard_key, keys, press, render, room_at,
    settle_frames,
};

/// 一覧の画面の種類ごとに `#[test]` を作る（本体は、種類を受け取る同じ名前の関数）
macro_rules! on_each_listing_view {
    ($($name:ident,)*) => {
        mod document_view {
            use gpui_kit::TestAppContext;
            $(
                #[gpui_kit::test]
                fn $name(cx: &mut TestAppContext) {
                    super::$name(super::ListingKind::Document, cx);
                }
            )*
        }

        mod text_tab {
            use gpui_kit::TestAppContext;
            $(
                #[gpui_kit::test]
                fn $name(cx: &mut TestAppContext) {
                    super::$name(super::ListingKind::Text, cx);
                }
            )*
        }
    };
}

on_each_listing_view! {
    starts_as_one_unified_listing_of_the_changes,
    the_split_button_shows_old_and_new_side_by_side,
    the_unified_button_goes_back_to_one_listing,
    clicking_the_shown_layout_again_keeps_the_listing,
    the_layout_action_toggles_between_unified_and_split,
    the_scope_button_shows_all_lines_and_back,
    the_scope_action_toggles_the_scope_side_by_side_too,
    the_reverse_button_swaps_old_and_new_but_keeps_the_names_in_place,
    reversing_side_by_side_keeps_each_text_on_its_side,
    the_wrap_button_toggles_wrapping_of_the_unified_listing,
    a_csv_diff_is_not_wrapped_unless_chosen,
    a_large_listing_is_not_wrapped_unless_chosen,
    a_large_listing_is_rebuilt_without_wrapping_even_after_choosing_to_wrap,
    an_ordinary_listing_wraps_at_once_without_a_notice,
    the_chosen_wrapping_survives_rebuilding_the_listing,
    side_by_side_never_wraps_and_the_wrap_button_is_disabled,
    reloaded_settings_reach_the_listing,
    scrolling_one_side_scrolls_the_other_to_the_same_line,
    the_status_bar_follows_the_focused_side,
    the_status_bar_shows_the_line_in_the_file,
    switching_shows_computing_until_the_new_diff_is_ready,
    switching_the_layout_does_not_compute_again,
    layout_toggles_that_arrive_together_are_applied_once,
    a_listing_for_the_new_layout_is_made_in_the_background,
    moving_while_the_new_layout_is_made_keeps_the_moved_line,
    wrap_toggles_that_arrive_together_are_applied_once,
    switching_while_computing_shows_only_the_latest_result,
    bracket_c_and_the_palette_jump_between_changes,
    the_palette_shows_a_change_off_the_screen_with_the_margin,
    switching_keeps_the_line_of_the_cursor,
    switching_from_a_skipped_line_goes_to_the_first_skipped_line,
    switching_while_computing_keeps_the_line_of_the_cursor,
    copying_leaves_out_skipped_lines_and_fillers,
    a_missing_final_newline_is_shown_with_a_marker_that_is_not_copied,
}

// ---- 補助 ----

fn side(title: &str, text: &str) -> DiffInput {
    DiffInput {
        title: title.into(),
        text: text.into(),
    }
}

/// `old.txt`（変更前）と `new.txt`（変更後）を比べる差分ビューアを、一覧の画面を `kind` で作る設定にして、
/// 見えないウインドウに出す
fn open<'a>(
    kind: ListingKind,
    cx: &'a mut TestAppContext,
    old: &str,
    new: &str,
) -> (Entity<DiffView>, &'a mut VisualTestContext) {
    open_with(kind, cx, old, new, AppConfig::default())
}

fn open_with<'a>(
    kind: ListingKind,
    cx: &'a mut TestAppContext,
    old: &str,
    new: &str,
    config: AppConfig,
) -> (Entity<DiffView>, &'a mut VisualTestContext) {
    open_as(kind, cx, old, new, Granularity::Characters, config)
}

/// CSV どうしを比べる（比較のコマンドと同じく、行の中はセルごとに比べる）
fn open_csv<'a>(
    kind: ListingKind,
    cx: &'a mut TestAppContext,
    old: &str,
    new: &str,
    config: AppConfig,
) -> (Entity<DiffView>, &'a mut VisualTestContext) {
    open_as(
        kind,
        cx,
        old,
        new,
        Granularity::Cells(Delimiter::Comma),
        config,
    )
}

fn open_as<'a>(
    kind: ListingKind,
    cx: &'a mut TestAppContext,
    old: &str,
    new: &str,
    granularity: Granularity,
    mut config: AppConfig,
) -> (Entity<DiffView>, &'a mut VisualTestContext) {
    config.editor.text_pane = kind == ListingKind::Text;
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::shortcuts::bind(cx);
        crate::theme::load(cx);
    });
    let host: Arc<dyn crate::host::Host> = Arc::new(MemoryHost::default());
    let (old, new) = (side("old.txt", old), side("new.txt", new));
    let (view, cx) = cx.add_window_view(|window, cx| {
        DiffView::with_granularity(old, new, granularity, config, host, window, cx)
    });
    cx.update(|window, cx| {
        window.activate_window();
        view.update(cx, |view, cx| view.on_selected(window, cx));
    });
    cx.run_until_parked();
    (view, cx)
}

/// 今の並べ方・どこまで出すか・向き
fn state(
    view: &Entity<DiffView>,
    cx: &mut VisualTestContext,
) -> (DiffLayout, DiffScope, CompareDirection) {
    view.read_with(cx, |view, _| {
        (view.diff.layout(), view.diff.scope(), view.diff.direction())
    })
}

/// 一覧の画面のテキスト
fn text_of(listing: &ListingView, cx: &App) -> String {
    match listing {
        ListingView::Document(view) => view.read(cx).text(cx).to_string(),
        ListingView::Text(tab) => tab.read(cx).text(),
    }
}

/// 画面に出している一覧の中身（上下なら 1 つ、左右なら左・右）
fn shown(view: &Entity<DiffView>, cx: &mut VisualTestContext) -> Vec<String> {
    view.read_with(cx, |view, cx| {
        view.views()
            .iter()
            .map(|listing| text_of(listing, cx))
            .collect()
    })
}

/// 今の差分から Core が作る一覧（画面に出しているものと同じはず）
fn expected(view: &Entity<DiffView>, cx: &mut VisualTestContext) -> Vec<String> {
    view.read_with(cx, |view, _| match view.diff.listings() {
        Some(Listings::Unified(listing)) => vec![listing.text().to_string()],
        Some(Listings::Split { left, right }) => {
            vec![left.text().to_string(), right.text().to_string()]
        }
        None => Vec::new(),
    })
}

/// 一覧の画面（作り直したかを ID で見分ける）
fn view_ids(view: &Entity<DiffView>, cx: &mut VisualTestContext) -> Vec<EntityId> {
    view.read_with(cx, |view, _| {
        view.views()
            .iter()
            .map(|listing| match listing {
                ListingView::Document(view) => view.entity_id(),
                ListingView::Text(tab) => tab.entity_id(),
            })
            .collect()
    })
}

/// それぞれの一覧を折り返しているか
fn soft_wraps(view: &Entity<DiffView>, cx: &mut VisualTestContext) -> Vec<bool> {
    view.read_with(cx, |view, cx| {
        view.views()
            .iter()
            .map(|listing| listing.soft_wraps(cx))
            .collect()
    })
}

/// 行ごとに中身の違う `count` 行（左右に並べても省く行がない）
fn lines(prefix: &str, count: usize) -> String {
    (1..=count)
        .map(|n| format!("{prefix} {n}\n"))
        .collect::<Vec<_>>()
        .concat()
}

// ---- 並べ方 ----

fn starts_as_one_unified_listing_of_the_changes(kind: ListingKind, cx: &mut TestAppContext) {
    let (view, cx) = open(kind, cx, "a\nb\nc\n", "a\nB\nc\n");
    assert_eq!(
        state(&view, cx),
        (
            DiffLayout::Unified,
            DiffScope::Changes,
            CompareDirection::LeftToRight
        )
    );
    assert_eq!(shown(&view, cx).len(), 1);
    assert_eq!(shown(&view, cx), expected(&view, cx));
    assert_eq!(
        view.read_with(cx, |view, _| view.title()),
        "old.txt ↔ new.txt"
    );
}

fn the_split_button_shows_old_and_new_side_by_side(kind: ListingKind, cx: &mut TestAppContext) {
    let (view, cx) = open(kind, cx, "a\nb\nc\n", "a\nB\nc\n");
    click(cx, "diff-split");
    assert_eq!(state(&view, cx).0, DiffLayout::Split);
    let shown = shown(&view, cx);
    assert_eq!(shown, expected(&view, cx));
    // 左が変更前、右が変更後
    assert!(
        shown[0].contains('b') && !shown[0].contains('B'),
        "{shown:?}"
    );
    assert!(
        shown[1].contains('B') && !shown[1].contains('b'),
        "{shown:?}"
    );
}

fn the_unified_button_goes_back_to_one_listing(kind: ListingKind, cx: &mut TestAppContext) {
    let (view, cx) = open(kind, cx, "a\nb\nc\n", "a\nB\nc\n");
    click(cx, "diff-split");
    click(cx, "diff-unified");
    assert_eq!(state(&view, cx).0, DiffLayout::Unified);
    assert_eq!(shown(&view, cx), expected(&view, cx));
}

/// 選ばれている並べ方のボタンを押しても、作り直さない（カーソルやスクロールの位置を失わない）
fn clicking_the_shown_layout_again_keeps_the_listing(kind: ListingKind, cx: &mut TestAppContext) {
    let (view, cx) = open(kind, cx, "a\nb\nc\n", "a\nB\nc\n");
    let before = view_ids(&view, cx);
    click(cx, "diff-unified");
    assert_eq!(view_ids(&view, cx), before);
    click(cx, "diff-split");
    let split = view_ids(&view, cx);
    click(cx, "diff-split");
    assert_eq!(view_ids(&view, cx), split);
}

/// キー・パレットから送る Action でも切り替わる
fn the_layout_action_toggles_between_unified_and_split(kind: ListingKind, cx: &mut TestAppContext) {
    let (view, cx) = open(kind, cx, "a\nb\nc\n", "a\nB\nc\n");
    act(cx, ToggleDiffLayout);
    assert_eq!(state(&view, cx).0, DiffLayout::Split);
    assert_eq!(shown(&view, cx), expected(&view, cx));
    act(cx, ToggleDiffLayout);
    assert_eq!(state(&view, cx).0, DiffLayout::Unified);
    assert_eq!(shown(&view, cx), expected(&view, cx));
}

// ---- 変更箇所だけ / 全行 ----

fn the_scope_button_shows_all_lines_and_back(kind: ListingKind, cx: &mut TestAppContext) {
    let old = lines("line", 20);
    let new = old.replace("line 10\n", "changed\n");
    let (view, cx) = open(kind, cx, &old, &new);
    // 変更から離れた行は省いている
    assert!(shown(&view, cx)[0].contains('⋯'), "{:?}", shown(&view, cx));
    click(cx, "diff-scope");
    assert_eq!(state(&view, cx).1, DiffScope::All);
    assert_eq!(shown(&view, cx), expected(&view, cx));
    assert!(!shown(&view, cx)[0].contains('⋯'));
    assert!(shown(&view, cx)[0].contains("line 1\n"));
    click(cx, "diff-scope");
    assert_eq!(state(&view, cx).1, DiffScope::Changes);
    assert_eq!(shown(&view, cx), expected(&view, cx));
}

fn the_scope_action_toggles_the_scope_side_by_side_too(kind: ListingKind, cx: &mut TestAppContext) {
    let old = lines("line", 20);
    let new = old.replace("line 10\n", "changed\n");
    let (view, cx) = open(kind, cx, &old, &new);
    click(cx, "diff-split");
    act(cx, ToggleDiffScope);
    assert_eq!(state(&view, cx).0, DiffLayout::Split);
    assert_eq!(state(&view, cx).1, DiffScope::All);
    assert_eq!(shown(&view, cx), expected(&view, cx));
}

// ---- 向き ----

/// 向きを逆にすると変更前と変更後が入れ替わるが、名前の並び（左・右）とタブの名前は変えない
fn the_reverse_button_swaps_old_and_new_but_keeps_the_names_in_place(
    kind: ListingKind,
    cx: &mut TestAppContext,
) {
    let (view, cx) = open(kind, cx, "a\nb\nc\n", "a\nB\nc\n");
    let before = shown(&view, cx);
    click(cx, "diff-reverse");
    assert_eq!(state(&view, cx).2, CompareDirection::RightToLeft);
    let (left, old) = view.read_with(cx, |view, _| {
        (
            view.diff.left().title.clone(),
            view.diff.old().title.clone(),
        )
    });
    assert_eq!((left.name(), old.name()), ("old.txt", "new.txt"));
    assert_eq!(
        view.read_with(cx, |view, _| view.title()),
        "old.txt ↔ new.txt"
    );
    // 消した行と足した行が入れ替わる
    assert_ne!(shown(&view, cx), before);
    assert_eq!(shown(&view, cx), expected(&view, cx));
    click(cx, "diff-reverse");
    assert_eq!(state(&view, cx).2, CompareDirection::LeftToRight);
    assert_eq!(shown(&view, cx), before);
}

/// 左右に並べているときは、逆にしてもそれぞれの側のテキストは同じ側に残る
fn reversing_side_by_side_keeps_each_text_on_its_side(kind: ListingKind, cx: &mut TestAppContext) {
    let (view, cx) = open(kind, cx, "a\nb\nc\n", "a\nB\nc\n");
    click(cx, "diff-split");
    click(cx, "diff-reverse");
    let shown = shown(&view, cx);
    assert_eq!(shown, expected(&view, cx));
    assert!(
        shown[0].contains('b') && !shown[0].contains('B'),
        "{shown:?}"
    );
    assert!(
        shown[1].contains('B') && !shown[1].contains('b'),
        "{shown:?}"
    );
}

// ---- 折り返し ----

fn the_wrap_button_toggles_wrapping_of_the_unified_listing(
    kind: ListingKind,
    cx: &mut TestAppContext,
) {
    let (view, cx) = open(kind, cx, "a\nb\nc\n", "a\nB\nc\n");
    // 既定の設定は折り返す
    assert_eq!(soft_wraps(&view, cx), [true]);
    click(cx, "diff-wrap");
    assert_eq!(soft_wraps(&view, cx), [false]);
    click(cx, "diff-wrap");
    assert_eq!(soft_wraps(&view, cx), [true]);
}

/// CSV どうしの差分は、CSV のタブと同じく既定で折り返さない（行が長く数も多いので、全行を幅で測ると画面が止まる）。
/// ボタンで折り返せ、作り直しても選んだものを保つ
fn a_csv_diff_is_not_wrapped_unless_chosen(kind: ListingKind, cx: &mut TestAppContext) {
    let config = AppConfig::default();
    let (view, cx) = open_csv(
        kind,
        cx,
        "id,name\n1,a\n2,b\n",
        "id,name\n1,a\n2,B\n",
        config,
    );
    assert_eq!(soft_wraps(&view, cx), [false]);
    click(cx, "diff-wrap");
    assert_eq!(soft_wraps(&view, cx), [true]);
    click(cx, "diff-scope");
    assert_eq!(soft_wraps(&view, cx), [true]);
    click(cx, "diff-wrap");
    assert_eq!(soft_wraps(&view, cx), [false]);
}

/// 一覧のテキストが大きい（`LARGE_TEXT_BYTES` を超える）なら、設定が折り返すでも折り返さない（ファイルのタブと
/// 同じ）。一覧を作るたびに、その一覧の大きさで決める。見せている大きい一覧でボタンを押せば折り返すが、
/// 作り直した大きい一覧は折り返さない
fn a_large_listing_is_not_wrapped_unless_chosen(kind: ListingKind, cx: &mut TestAppContext) {
    let old = lines("a line of the old text", 60_000);
    assert!(old.len() > zz_core::app::document::LARGE_TEXT_BYTES);
    let new = old.replace(" 30000\n", " thirty thousand\n");
    let (view, cx) = open(kind, cx, &old, &new);
    // 変更箇所だけなら小さいので、設定のとおり折り返す
    assert_eq!(soft_wraps(&view, cx), [true]);
    click(cx, "diff-scope");
    let listing = shown(&view, cx).concat();
    assert!(listing.len() > zz_core::app::document::LARGE_TEXT_BYTES);
    assert_eq!(soft_wraps(&view, cx), [false]);
    // 設定を読み直しても（折り返さない → 折り返す）、大きいので折り返さないまま
    for soft_wrap in [false, true] {
        let mut config = AppConfig::default();
        config.editor.soft_wrap = soft_wrap;
        cx.update(|window, cx| view.update(cx, |view, cx| view.set_config(config, window, cx)));
        cx.run_until_parked();
        assert_eq!(
            soft_wraps(&view, cx),
            [false],
            "editor.soft_wrap = {soft_wrap}"
        );
    }
    click(cx, "diff-wrap");
    assert_eq!(soft_wraps(&view, cx), [true]);
    click(cx, "diff-scope");
    click(cx, "diff-scope");
    assert_eq!(
        soft_wraps(&view, cx),
        [false],
        "作り直した大きい一覧は折り返さない"
    );
}

/// 折り返しを選んだあとでも、大きい一覧は作り直すとき（範囲・向き・並べ方の切り替え）に折り返さない（作り直すたびに
/// 全行を幅で測ると、そのたびに画面が止まる）。選んだものは覚えておき、普通の大きさの一覧を作るときに当てる
fn a_large_listing_is_rebuilt_without_wrapping_even_after_choosing_to_wrap(
    kind: ListingKind,
    cx: &mut TestAppContext,
) {
    let old = lines("a line of the old text", 60_000);
    let new = old.replace(" 30000\n", " thirty thousand\n");
    let mut config = AppConfig::default();
    config.editor.soft_wrap = false;
    let (view, cx) = open_with(kind, cx, &old, &new, config);
    assert_eq!(soft_wraps(&view, cx), [false]);
    click(cx, "diff-wrap");
    assert_eq!(soft_wraps(&view, cx), [true]);
    click(cx, "diff-scope");
    assert!(shown(&view, cx).concat().len() > zz_core::app::document::LARGE_TEXT_BYTES);
    assert_eq!(soft_wraps(&view, cx), [false], "全行にした");
    click(cx, "diff-reverse");
    assert_eq!(soft_wraps(&view, cx), [false], "向きを逆にした");
    click(cx, "diff-split");
    click(cx, "diff-unified");
    assert_eq!(soft_wraps(&view, cx), [false], "左右から上下に戻した");
    click(cx, "diff-scope");
    assert_eq!(soft_wraps(&view, cx), [true], "変更箇所だけに戻した");
}

/// 上下の一覧の画面
fn unified(view: &Entity<DiffView>, cx: &mut VisualTestContext) -> ListingView {
    view.read_with(cx, |view, _| {
        let views = view.views();
        assert_eq!(views.len(), 1, "上下の一覧は 1 つ");
        views[0].clone()
    })
}

/// 上下の一覧が、本当に折り返しているか（長い行のある一覧で使う）。文書の画面は、エディタコンポーネントの描いた
/// あとの段の数が行の数より多い。テキストのタブは、最後に描いた画面に折り返した続きの行がある
fn listing_wrapped(view: &Entity<DiffView>, cx: &mut VisualTestContext) -> bool {
    render(cx);
    let listing = unified(view, cx);
    cx.update(|_, cx| match &listing {
        ListingView::Document(view) => {
            let view = view.read(cx);
            let rows = view.editor().read(cx).display_map().wrap_row_count();
            rows > view.text(cx).split('\n').count()
        }
        ListingView::Text(tab) => tab
            .read(cx)
            .pane()
            .read(cx)
            .shown_rows()
            .iter()
            .any(|row| row.number.is_none()),
    })
}

/// 上下の一覧のステータスバーに出している知らせ
fn listing_notice(view: &Entity<DiffView>, cx: &mut VisualTestContext) -> Option<String> {
    let listing = unified(view, cx);
    cx.update(|_, cx| match &listing {
        ListingView::Document(view) => view.read(cx).notice_text().map(str::to_string),
        ListingView::Text(tab) => tab.read(cx).message(),
    })
}

/// 上下の一覧の文書の画面（文書の画面だけで確かめるテスト）
fn unified_document(
    view: &Entity<DiffView>,
    cx: &mut VisualTestContext,
) -> Entity<crate::document_view::DocumentView> {
    match unified(view, cx) {
        ListingView::Document(view) => view,
        ListingView::Text(_) => unreachable!("文書の画面で開いた"),
    }
}

/// 大きい一覧に折り返しのボタンで折り返しを入れるときも、ファイルのタブと同じく、先に一覧のステータスバーに知らせを
/// 出し、折り返しは知らせを描いたあとのフレームで入れる。切るときはその場で切る。待っている間にもう一度押して切れば、
/// 折り返さない。文書の画面だけ（テキストのタブには、折り返す前に知らせを出す決まりがない）
#[gpui_kit::test]
fn wrapping_a_large_listing_shows_a_notice_first(cx: &mut TestAppContext) {
    let old = format!(
        "{}\n{}",
        "word ".repeat(400),
        lines("a line of the old text", 60_000)
    );
    let new = old.replace(" 30000\n", " thirty thousand\n");
    let (view, cx) = open(ListingKind::Document, cx, &old, &new);
    click(cx, "diff-scope");
    assert!(shown(&view, cx).concat().len() > zz_core::app::document::LARGE_TEXT_BYTES);
    assert_eq!(soft_wraps(&view, cx), [false]);
    assert!(!listing_wrapped(&view, cx));
    click(cx, "diff-wrap");
    assert_eq!(soft_wraps(&view, cx), [true], "ボタンはすぐ変わる");
    assert!(!listing_wrapped(&view, cx));
    assert_eq!(
        listing_notice(&view, cx).as_deref(),
        Some("Large text: wrapping lines may take a while")
    );
    settle_frames(cx);
    assert!(listing_wrapped(&view, cx));
    click(cx, "diff-wrap");
    assert!(!listing_wrapped(&view, cx), "切るのはその場で");
    queued(cx, &view, &[Toggle::SoftWrap]);
    cx.run_until_parked();
    queued(cx, &view, &[Toggle::SoftWrap]);
    cx.run_until_parked();
    settle_frames(cx);
    assert_eq!(soft_wraps(&view, cx), [false]);
    assert!(!listing_wrapped(&view, cx));
}

/// 普通の大きさの一覧は、知らせを出さずにその場で折り返す（今までどおり）
fn an_ordinary_listing_wraps_at_once_without_a_notice(kind: ListingKind, cx: &mut TestAppContext) {
    let old = format!("{}\nb\nc\n", "word ".repeat(400));
    let new = old.replace("\nb\n", "\nB\n");
    let mut config = AppConfig::default();
    config.editor.soft_wrap = false;
    let (view, cx) = open_with(kind, cx, &old, &new, config);
    assert!(!listing_wrapped(&view, cx));
    click(cx, "diff-wrap");
    assert!(listing_wrapped(&view, cx), "フレームを進めなくても折り返す");
    assert_eq!(listing_notice(&view, cx), None);
}

/// ボタンで選んだ折り返しは、変更箇所だけ / 全行・向き・並べ方を切り替えて一覧を作り直しても保つ
fn the_chosen_wrapping_survives_rebuilding_the_listing(kind: ListingKind, cx: &mut TestAppContext) {
    let (view, cx) = open(kind, cx, "a\nb\nc\n", "a\nB\nc\n");
    click(cx, "diff-wrap");
    assert_eq!(soft_wraps(&view, cx), [false]);
    click(cx, "diff-scope");
    assert_eq!(soft_wraps(&view, cx), [false]);
    click(cx, "diff-reverse");
    assert_eq!(soft_wraps(&view, cx), [false]);
    click(cx, "diff-split");
    click(cx, "diff-unified");
    assert_eq!(soft_wraps(&view, cx), [false]);
    // 選んだものは、設定を読み直しても保つ（文書のタブの折り返しと同じ）
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.set_config(AppConfig::default(), window, cx);
        });
    });
    cx.run_until_parked();
    assert_eq!(soft_wraps(&view, cx), [false]);
}

/// 左右に並べているときは、行の高さをそろえるために折り返さない（ボタンも押せない）
fn side_by_side_never_wraps_and_the_wrap_button_is_disabled(
    kind: ListingKind,
    cx: &mut TestAppContext,
) {
    let (view, cx) = open(kind, cx, "a\nb\nc\n", "a\nB\nc\n");
    click(cx, "diff-split");
    assert_eq!(soft_wraps(&view, cx), [false, false]);
    let disabled = cx.update(|window, cx| {
        window.render_frame(cx);
        window.find("diff-wrap").disabled()
    });
    assert_eq!(disabled, Some(true));
    // 設定を読み直しても（既定は折り返す）、折り返さないまま
    let config = AppConfig::default();
    cx.update(|window, cx| view.update(cx, |view, cx| view.set_config(config, window, cx)));
    cx.run_until_parked();
    assert_eq!(soft_wraps(&view, cx), [false, false]);
}

/// 一覧を作り直して 1 回描いたあとの、上下の一覧のエディタコンポーネントの版（`DisplayMap::version`）。
/// 版は段（折り返し）を作り直すたびに進むので、最初に描くまでに何回作り直したかが分かる。
/// 段の数がテキストの行数と同じ（短い行は本当の幅では折り返さない）ことも確かめる
fn version_after_rebuilding(view: &Entity<DiffView>, cx: &mut VisualTestContext) -> usize {
    cx.update(|window, cx| view.update(cx, |view, cx| view.rebuild(window, cx)));
    render(cx);
    let listing = unified_document(view, cx);
    listing.read_with(cx, |listing, cx| {
        let map = listing.editor().read(cx).display_map();
        assert_eq!(map.wrap_row_count(), listing.text(cx).split('\n').count());
        map.version()
    })
}

/// 設定と違う折り返しを選んだまま一覧を作り直しても、最初に配置する前に折り返しを入れない。
/// エディタコンポーネントは、最初に配置する前に「折り返す」と入れられると、まだ幅がない（0）ので、
/// 最初の配置で全文を幅 0（1 文字ずつの段）で折り返してから、本当の幅で折り返し直す（大きい差分ではそれで画面が止まる）。
/// 初めから折り返す一覧（設定が折り返す）と、最初に描くまでの段の作り直しが同じ回数であることで確かめる
#[gpui_kit::test]
fn a_rebuilt_listing_is_not_wrapped_before_its_first_layout(cx: &mut TestAppContext) {
    let old = lines("a long line of the old text", 20);
    let new = old.replace(" 10\n", " ten\n");
    let (view, cx) = open_with(ListingKind::Document, cx, &old, &new, AppConfig::default());
    assert_eq!(soft_wraps(&view, cx), [true]);
    let from_the_start = version_after_rebuilding(&view, cx);
    // 設定は折り返さないが、ボタンで折り返しを選ぶ
    let mut config = AppConfig::default();
    config.editor.soft_wrap = false;
    cx.update(|window, cx| view.update(cx, |view, cx| view.set_config(config, window, cx)));
    assert_eq!(soft_wraps(&view, cx), [false]);
    click(cx, "diff-wrap");
    assert_eq!(soft_wraps(&view, cx), [true]);
    assert_eq!(version_after_rebuilding(&view, cx), from_the_start);
    assert_eq!(soft_wraps(&view, cx), [true]);
}

// ---- 設定 ----

/// 読み直した設定は一覧にも当たる（折り返しを選んでいなければ、設定に従う）
fn reloaded_settings_reach_the_listing(kind: ListingKind, cx: &mut TestAppContext) {
    let (view, cx) = open(kind, cx, "a\nb\nc\n", "a\nB\nc\n");
    assert_eq!(soft_wraps(&view, cx), [true]);
    let mut config = AppConfig::default();
    config.editor.soft_wrap = false;
    cx.update(|window, cx| view.update(cx, |view, cx| view.set_config(config, window, cx)));
    cx.run_until_parked();
    assert_eq!(soft_wraps(&view, cx), [false]);
}

// ---- 左右のつなぎ込み ----

/// それぞれの一覧を、下へどれだけスクロールしたか（同じ種類の画面どうしで比べる）。文書の画面はエディタコンポーネントの
/// スクロール位置（px）、テキストのタブはいちばん上に見えている行
fn scrolled_down(view: &Entity<DiffView>, cx: &mut VisualTestContext) -> Vec<f32> {
    cx.update(TestWindowExt::render_frame);
    cx.run_until_parked();
    view.read_with(cx, |view, cx| {
        view.views()
            .iter()
            .map(|listing| match listing {
                ListingView::Document(view) => {
                    -f32::from(view.read(cx).editor().read(cx).scroll_offset().y)
                }
                ListingView::Text(tab) => {
                    f32::from(u16::try_from(tab.read(cx).top_line(cx)).unwrap_or(u16::MAX))
                }
            })
            .collect()
    })
}

/// 一覧の画面の、キーとマウスを受ける要素（`side` の中）。文書の画面はエディタコンポーネントの入力欄、テキストの
/// タブは `side` そのもの（本文の画面が埋める）
fn listing_target(kind: ListingKind) -> Option<&'static str> {
    match kind {
        ListingKind::Document => Some("input-state"),
        ListingKind::Text => None,
    }
}

/// `side`（`diff-left` / `diff-right`）の一覧を押す
fn click_side(kind: ListingKind, cx: &mut VisualTestContext, side: &'static str) {
    cx.update(|window, cx| match listing_target(kind) {
        Some(target) => window.within(side).click(target, cx),
        None => window.click(side, cx),
    });
    cx.run_until_parked();
}

/// `side`（`diff-left` / `diff-right`）の一覧の上でホイールを回して、`lines` 行だけ下へ送る
fn scroll_side(kind: ListingKind, cx: &mut VisualTestContext, side: &'static str, lines: f32) {
    let delta = ScrollDelta::Lines(gpui_kit::point(0., -lines));
    cx.update(|window, cx| match listing_target(kind) {
        Some(target) => window.within(side).scroll(target, delta, cx),
        None => window.scroll(side, delta, cx),
    });
}

/// 片方をスクロールすると、もう片方も同じ位置に付いてくる（左右は同じ行数なので、同じ行が並ぶ）
fn scrolling_one_side_scrolls_the_other_to_the_same_line(
    kind: ListingKind,
    cx: &mut TestAppContext,
) {
    let (view, cx) = open(kind, cx, &lines("old", 300), &lines("new", 300));
    click(cx, "diff-split");
    assert_eq!(scrolled_down(&view, cx), [0.0, 0.0]);
    scroll_side(kind, cx, "diff-left", 20.);
    let after_left = scrolled_down(&view, cx);
    assert!(after_left[0] > 0.0, "{after_left:?}");
    assert_eq!(after_left[1], after_left[0]);
    // 右をスクロールすると左が付いてくる（さっき左から合わせたことに引きずられない）
    scroll_side(kind, cx, "diff-right", 20.);
    let after_right = scrolled_down(&view, cx);
    assert!(after_right[1] > after_left[1], "{after_right:?}");
    assert_eq!(after_right[0], after_right[1]);
}

/// テキストのタブのそれぞれの一覧が、最後に描いた画面にカーソルと現在行を描いたか
fn drawn_cursors(view: &Entity<DiffView>, cx: &mut VisualTestContext) -> Vec<(bool, bool)> {
    render(cx);
    view.read_with(cx, |view, cx| {
        view.views()
            .iter()
            .map(|listing| match listing {
                ListingView::Text(tab) => {
                    let pane = tab.read(cx).pane().read(cx);
                    (
                        !pane.drawn_cursors().is_empty(),
                        pane.current_line().is_some(),
                    )
                }
                ListingView::Document(_) => unreachable!("テキストのタブで開いた"),
            })
            .collect()
    })
}

/// テキストのタブで左右に並べたら、フォーカスのある側（検索バーにフォーカスがあるときも）だけに、カーソルと現在行を
/// 描く（文書の画面と同じ）。上下の一覧はいつも描く
#[gpui_kit::test]
fn side_by_side_text_tabs_draw_the_cursor_only_on_the_focused_side(cx: &mut TestAppContext) {
    let (view, cx) = open(ListingKind::Text, cx, "a\nb\nc\n", "a\nB\nc\n");
    assert_eq!(drawn_cursors(&view, cx), [(true, true)]);
    click(cx, "diff-split");
    assert_eq!(drawn_cursors(&view, cx), [(true, true), (false, false)]);
    click_side(ListingKind::Text, cx, "diff-right");
    assert_eq!(drawn_cursors(&view, cx), [(false, false), (true, true)]);
    act(cx, crate::actions::OpenFind);
    let body_focused = cx.update(|window, cx| {
        view.read(cx)
            .views()
            .iter()
            .map(|listing| listing.has_focus(window, cx))
            .collect::<Vec<_>>()
    });
    assert_eq!(
        body_focused,
        [false, false],
        "右の検索バーにフォーカスがある"
    );
    assert_eq!(drawn_cursors(&view, cx), [(false, false), (true, true)]);
    keys(cx, "<esc>");
    click(cx, "diff-unified");
    assert_eq!(drawn_cursors(&view, cx), [(true, true)]);
}

/// 左右に並べているときのステータスバーは、最後にフォーカスを置いた側のもの
fn the_status_bar_follows_the_focused_side(kind: ListingKind, cx: &mut TestAppContext) {
    let (view, cx) = open(kind, cx, "a\nb\nc\n", "a\nB\nc\n");
    click(cx, "diff-split");
    let focused_half = |view: &Entity<DiffView>, cx: &mut VisualTestContext| {
        cx.update(TestWindowExt::render_frame);
        view.read_with(cx, |view, _| view.focused_half)
    };
    assert!(matches!(focused_half(&view, cx), Half::Left));
    click_side(kind, cx, "diff-right");
    assert!(matches!(focused_half(&view, cx), Half::Right));
    click_side(kind, cx, "diff-left");
    assert!(matches!(focused_half(&view, cx), Half::Left));
}

/// ステータスバーの行は、一覧の段でなくファイルの行（上下の変わらない行は変更後の行、削除した行は変更前の行）。
/// 左右では、その側のファイルの行。相手側にしかない行の場所を空けた段（ファイルの行がない）では何も出さない
fn the_status_bar_shows_the_line_in_the_file(kind: ListingKind, cx: &mut TestAppContext) {
    let (view, cx) = open(kind, cx, "x\na\nb\nc\n", "a\nB\nc\n");
    // フォーカスのある `side` 番目の画面（上下なら 0、左右なら 0 が左）で、上から 1 段ずつ下りて位置を読む
    let walk = |view: &Entity<DiffView>, cx: &mut VisualTestContext, side: usize, rows: usize| {
        keys(cx, "gg");
        let mut positions = Vec::new();
        for _ in 0..rows {
            positions.push(view.read_with(cx, |view, cx| match &view.views()[side] {
                ListingView::Document(view) => view.read(cx).position(cx),
                ListingView::Text(tab) => tab.read(cx).position(cx),
            }));
            keys(cx, "j");
        }
        positions
    };
    // 一覧は x（削除）・a・b（削除）・B（追加）・c
    assert_eq!(walk(&view, cx, 0, 5), ["1:1", "1:1", "3:1", "2:1", "3:1"]);
    click(cx, "diff-split");
    assert_eq!(walk(&view, cx, 0, 4), ["1:1", "2:1", "3:1", "4:1"]);
    click_side(kind, cx, "diff-right");
    // 右の 1 段目は、左の x の場所を空けた段
    assert_eq!(walk(&view, cx, 1, 4), ["", "1:1", "2:1", "3:1"]);
}

// ---- 計算中 ----
//
// タブを開いてすぐ「計算中」を出すことは `workspace::ui_tests::compare_tests` で確かめる
// （ここで使う `add_window_view` は、ウインドウを出すときに裏の計算まで済ませてしまう）。

/// 描いた画面に `id` の要素があるか（描くだけで、裏の計算は進めない）
fn shows(cx: &mut VisualTestContext, id: &'static str) -> bool {
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.try_find(id).is_some()
    })
}

fn computing(view: &Entity<DiffView>, cx: &mut VisualTestContext) -> bool {
    view.read_with(cx, |view, _| view.is_computing())
}

/// 一覧の画面にフォーカスがあるか
fn listing_focused(view: &Entity<DiffView>, cx: &mut VisualTestContext) -> bool {
    cx.update(|window, cx| {
        view.read(cx)
            .views()
            .first()
            .is_some_and(|listing| listing.has_focus(window, cx))
    })
}

/// 向きや範囲を切り替えると、「計算中」を出してから（前の一覧は消す）新しい一覧に替え、フォーカスも一覧へ戻す
fn switching_shows_computing_until_the_new_diff_is_ready(
    kind: ListingKind,
    cx: &mut TestAppContext,
) {
    let (view, cx) = open(kind, cx, "a\nb\nc\n", "a\nB\nc\n");
    assert!(!computing(&view, cx));
    assert!(!shows(cx, "diff-computing"));
    assert!(listing_focused(&view, cx));
    let before = shown(&view, cx);
    cx.update(|window, cx| view.update(cx, |view, cx| view.reverse(window, cx)));
    assert!(computing(&view, cx));
    assert_eq!(
        view.read_with(cx, |view, _| view.diff.status()),
        DiffProgress::Computing
    );
    assert!(shows(cx, "diff-computing"));
    assert_eq!(shown(&view, cx), Vec::<String>::new());
    assert_eq!(
        view.read_with(cx, |view, _| view.title()),
        "old.txt ↔ new.txt"
    );
    cx.run_until_parked();
    assert!(!computing(&view, cx));
    assert_eq!(
        view.read_with(cx, |view, _| view.diff.status()),
        DiffProgress::Ready(Precision::Exact)
    );
    assert!(!shows(cx, "diff-computing"));
    assert!(!shows(cx, "diff-partial-marks"));
    assert_ne!(shown(&view, cx), before);
    assert_eq!(shown(&view, cx), expected(&view, cx));
    assert!(listing_focused(&view, cx));
}

/// 並べ方だけの切り替えは計算し直さない（持っている行から組み直す）
fn switching_the_layout_does_not_compute_again(kind: ListingKind, cx: &mut TestAppContext) {
    let (view, cx) = open(kind, cx, "a\nb\nc\n", "a\nB\nc\n");
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.toggle_layout(&ToggleDiffLayout, window, cx);
        });
    });
    assert!(!computing(&view, cx));
    cx.run_until_parked();
    assert!(!computing(&view, cx));
    assert_eq!(shown(&view, cx).len(), 2);
}

/// 止まっていた画面のスレッドに、たまったクリックが一度に届いたときと同じく、描き直さずに続けて切り替える
fn queued(cx: &mut VisualTestContext, view: &Entity<DiffView>, toggles: &[Toggle]) {
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            for toggle in toggles {
                match toggle {
                    Toggle::DiffLayout => view.on_toggle_layout(window, cx),
                    Toggle::SoftWrap => view.on_toggle_soft_wrap(window, cx),
                }
            }
        });
    });
}

/// 上のバーのボタン
#[derive(Clone, Copy)]
enum Toggle {
    DiffLayout,
    SoftWrap,
}

/// 並べ方の切り替えが一度に届いたら、最後の並べ方で 1 回だけ作り直す。行って戻っただけなら作り直さない
/// （1 回ごとに作り直すと、大きい差分では押した数だけ画面が止まり直す）
fn layout_toggles_that_arrive_together_are_applied_once(
    kind: ListingKind,
    cx: &mut TestAppContext,
) {
    let (old, new) = thirty();
    let (view, cx) = open(kind, cx, &old, &new);
    keys(cx, "]c]c");
    let before = view_ids(&view, cx);
    queued(cx, &view, &[Toggle::DiffLayout, Toggle::DiffLayout]);
    // 押した分だけ状態は変わる（ボタンの選ばれ方はすぐ変わる）が、一覧はまだ作り直さない
    assert_eq!(state(&view, cx).0, DiffLayout::Unified);
    assert_eq!(view_ids(&view, cx), before);
    cx.run_until_parked();
    assert_eq!(
        view_ids(&view, cx),
        before,
        "行って戻っただけなら作り直さない"
    );
    assert_eq!(cursor_lines(&view, cx), ["15"]);
    queued(cx, &view, &[Toggle::DiffLayout; 3]);
    assert_eq!(view_ids(&view, cx), before);
    cx.run_until_parked();
    assert_eq!(state(&view, cx).0, DiffLayout::Split);
    assert_eq!(shown(&view, cx), expected(&view, cx));
    // カーソルの行も、フォーカスも保つ
    assert_eq!(cursor_lines(&view, cx), ["15", ""]);
    assert!(listing_focused(&view, cx));
}

/// 並べ方を切り替えたら、一覧は裏で作り、済むまでは前の並べ方の一覧を見せておく。作っている間に並べ方を戻したら、
/// 作った一覧は当てない（作り直さない）。作っている間に向きや範囲を切り替えたら、その計算の結果だけを出す
fn a_listing_for_the_new_layout_is_made_in_the_background(
    kind: ListingKind,
    cx: &mut TestAppContext,
) {
    let (old, new) = thirty();
    let (view, cx) = open(kind, cx, &old, &new);
    let before = view_ids(&view, cx);
    let shown_before = shown(&view, cx);
    // 並べ方を切り替えて、一覧に当てる仕事まで済ませる（裏の仕事はまだ動かさない）
    let toggle_and_settle = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            view.update(cx, |view, cx| {
                view.toggle_layout(&ToggleDiffLayout, window, cx);
                view.settle(window, cx);
            });
        });
    };
    toggle_and_settle(cx);
    assert!(view.read_with(cx, |view, _| view.reshaping.is_some()));
    assert_eq!(view_ids(&view, cx), before, "済むまでは前の一覧のまま");
    assert_eq!(shown(&view, cx), shown_before);
    toggle_and_settle(cx);
    assert!(view.read_with(cx, |view, _| view.reshaping.is_none()));
    cx.run_until_parked();
    assert_eq!(view_ids(&view, cx), before, "行って戻ったら作り直さない");
    assert_eq!(state(&view, cx).0, DiffLayout::Unified);

    toggle_and_settle(cx);
    cx.update(|window, cx| view.update(cx, |view, cx| view.reverse(window, cx)));
    assert!(view.read_with(cx, |view, _| view.reshaping.is_none()));
    cx.run_until_parked();
    assert_eq!(
        state(&view, cx),
        (
            DiffLayout::Split,
            DiffScope::Changes,
            CompareDirection::RightToLeft
        )
    );
    assert_eq!(shown(&view, cx), expected(&view, cx));
    assert_eq!(shown(&view, cx).len(), 2);

    toggle_and_settle(cx);
    cx.run_until_parked();
    assert_eq!(state(&view, cx).0, DiffLayout::Unified);
    assert_eq!(shown(&view, cx), expected(&view, cx));
    assert!(listing_focused(&view, cx));
}

/// 並べ方を切り替えて一覧を裏で作っている間に、前の一覧でカーソルを動かしたら、作り終えた一覧では動かした先の
/// 行にカーソルを置く（押したときの行へ戻さない）
fn moving_while_the_new_layout_is_made_keeps_the_moved_line(
    kind: ListingKind,
    cx: &mut TestAppContext,
) {
    let (old, new) = thirty();
    let (view, cx) = open(kind, cx, &old, &new);
    keys(cx, "]c]c");
    assert_eq!(cursor_lines(&view, cx), ["15"]);
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.toggle_layout(&ToggleDiffLayout, window, cx);
            view.settle(window, cx);
        });
    });
    // 裏の仕事を動かさずに、前の一覧でカーソルを動かす
    cx.update(|window, cx| window.input("j", cx));
    assert_eq!(cursor_lines(&view, cx), ["16"]);
    cx.run_until_parked();
    assert_eq!(state(&view, cx).0, DiffLayout::Split);
    assert_eq!(cursor_lines(&view, cx), ["16", "16"]);
}

/// 折り返しの切り替えが一度に届いたら、最後の状態だけを当てる。並べ方の切り替えと混ざっても同じ
fn wrap_toggles_that_arrive_together_are_applied_once(kind: ListingKind, cx: &mut TestAppContext) {
    let (view, cx) = open(kind, cx, "a\nb\nc\n", "a\nB\nc\n");
    assert_eq!(soft_wraps(&view, cx), [true]);
    let before = view_ids(&view, cx);
    queued(cx, &view, &[Toggle::SoftWrap; 2]);
    cx.run_until_parked();
    assert_eq!(soft_wraps(&view, cx), [true]);
    queued(cx, &view, &[Toggle::SoftWrap; 3]);
    cx.run_until_parked();
    assert_eq!(soft_wraps(&view, cx), [false]);
    assert_eq!(view_ids(&view, cx), before, "折り返しだけなら作り直さない");
    // 折り返しを選んでから、左右・上下に行って戻る（作り直さない）。選んだものは当たる
    queued(
        cx,
        &view,
        &[Toggle::SoftWrap, Toggle::DiffLayout, Toggle::DiffLayout],
    );
    cx.run_until_parked();
    assert_eq!(soft_wraps(&view, cx), [true]);
    assert_eq!(view_ids(&view, cx), before);
    // 折り返しを選んでから左右にして上下に戻る、を作り直しを挟んで
    queued(cx, &view, &[Toggle::SoftWrap, Toggle::DiffLayout]);
    cx.run_until_parked();
    assert_eq!(soft_wraps(&view, cx), [false, false]);
    act(cx, ToggleDiffLayout);
    assert_eq!(soft_wraps(&view, cx), [false]);
}

/// 計算中に向き・範囲・並べ方を切り替えたら、最後の切り替えの結果だけを出す（前に頼んだ計算の結果は当てない）
fn switching_while_computing_shows_only_the_latest_result(
    kind: ListingKind,
    cx: &mut TestAppContext,
) {
    let old = lines("line", 20);
    let new = old.replace("line 10\n", "changed\n");
    let (view, cx) = open(kind, cx, &old, &new);
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.reverse(window, cx);
            view.toggle_scope(&ToggleDiffScope, window, cx);
            view.toggle_layout(&ToggleDiffLayout, window, cx);
        });
    });
    assert!(computing(&view, cx));
    cx.run_until_parked();
    assert_eq!(
        state(&view, cx),
        (
            DiffLayout::Split,
            DiffScope::All,
            CompareDirection::RightToLeft
        )
    );
    let shown = shown(&view, cx);
    assert_eq!(shown, expected(&view, cx));
    // 全行を左右に。名前の並びはそのまま（左が old.txt の中身）
    assert!(
        shown[0].contains("line 10\n") && shown[1].contains("changed\n"),
        "{shown:?}"
    );
    assert!(!shown[0].contains('⋯'));
    assert!(listing_focused(&view, cx));
}

/// 行が広すぎて文字の印を付けきれなかったら、ツールバーの帯で知らせる（行の差分は最後まで比べているので、
/// 行の並びは細かいまま）。向きを切り替えても比べ直さないので、帯もログもそのまま
#[gpui_kit::test]
fn a_diff_with_wide_lines_shows_partial_highlights(cx: &mut TestAppContext) {
    let (old, new) = (
        format!("1\n{}\n3\n", "a".repeat(2100)),
        format!("1\n{}\n3\n", "b".repeat(2100)),
    );
    let (view, cx) = open(ListingKind::Document, cx, &old, &new);
    assert_eq!(
        view.read_with(cx, |view, _| view.diff.status()),
        DiffProgress::Ready(Precision::Coarse)
    );
    assert!(shows(cx, "diff-partial-marks"));
    let reversed = capture_log(|| {
        cx.update(|window, cx| view.update(cx, |view, cx| view.reverse(window, cx)));
        cx.run_until_parked();
    });
    assert!(
        reversed
            .iter()
            .any(|line| line.text == "diff.computed added=1 removed=1 hunks=1 partial_marks=true"),
        "{reversed:?}"
    );
    assert!(shows(cx, "diff-partial-marks"));
}

/// 計算し終えたことを、増減と行の中の印を付けきれたかと一緒に debug の行に書く
/// （向きの切り替えでは比べ直さないので、どちらも前と同じ）
#[gpui_kit::test]
fn a_finished_diff_is_logged_with_its_counts(cx: &mut TestAppContext) {
    let (view, cx) = open(ListingKind::Document, cx, "a\nb\nc\n", "a\nX\nc\n");
    let reversed = capture_log(|| {
        cx.update(|window, cx| view.update(cx, |view, cx| view.reverse(window, cx)));
        cx.run_until_parked();
    });
    let computed: Vec<(log::Level, &str)> = reversed
        .iter()
        .filter(|line| line.text.starts_with("diff.computed "))
        .map(|line| (line.level, line.text.as_str()))
        .collect();
    assert_eq!(
        computed,
        [(
            log::Level::Debug,
            "diff.computed added=1 removed=1 hunks=1 partial_marks=false"
        )]
    );
}

// ---- 変更へ飛ぶ・切り替えても行を保つ・コピー ----

/// 1〜30 行目の、2・3 行目を変え、15 行目を消し、25 行目の後ろに 1 行足したもの。
/// 変更箇所だけの上下では `1` `−2` `−3` `+2x` `+3x` `4`〜`6` `⋯` `12`〜`14` `−15` `16`〜`18` `⋯` `23`〜`25`
/// `+new` `26`〜`28` `⋯` の 25 行
fn thirty() -> (String, String) {
    let old: String = (1..=30).map(|n| n.to_string() + "\n").collect();
    let new: String = (1..=30)
        .filter(|&n| n != 15)
        .flat_map(|n| match n {
            2 | 3 => vec![format!("{n}x\n")],
            25 => vec![format!("{n}\n"), "new\n".to_string()],
            _ => vec![format!("{n}\n")],
        })
        .collect();
    (old, new)
}

/// それぞれの一覧の、カーソルのある行（0 始まり）
fn cursor_rows(view: &Entity<DiffView>, cx: &mut VisualTestContext) -> Vec<usize> {
    view.read_with(cx, |view, cx| {
        view.views()
            .iter()
            .map(|listing| listing.cursor_row(cx))
            .collect()
    })
}

/// それぞれの一覧の、カーソルのある行の中身
fn cursor_lines(view: &Entity<DiffView>, cx: &mut VisualTestContext) -> Vec<String> {
    view.read_with(cx, |view, cx| {
        view.views()
            .iter()
            .map(|listing| {
                let row = listing.cursor_row(cx);
                text_of(listing, cx)
                    .split('\n')
                    .nth(row)
                    .unwrap_or_default()
                    .to_string()
            })
            .collect()
    })
}

/// 上下の一覧で、カーソルの行の上と下に全部見えている段の数（折り返す長い行のない一覧で使う）。テキストのタブは、
/// 最後に描いた画面で全部見えている行から数える
fn room(view: &Entity<DiffView>, cx: &mut VisualTestContext) -> Room {
    match unified(view, cx) {
        ListingView::Document(listing) => {
            room_at(&listing, cx, |view, cx| view.editor().read(cx).cursor())
        }
        ListingView::Text(tab) => {
            render(cx);
            tab.read_with(cx, |tab, cx| {
                let row = tab.cursor_row(cx);
                let full = tab.pane().read(cx).full_lines().expect("一覧を描いた");
                Room {
                    row,
                    above: row - full.start(),
                    below: full.end() - row,
                    top: *full.start(),
                }
            })
        }
    }
}

fn bracket_c_and_the_palette_jump_between_changes(kind: ListingKind, cx: &mut TestAppContext) {
    let (old, new) = thirty();
    let (view, cx) = open(kind, cx, &old, &new);
    keys(cx, "]c");
    assert_eq!(cursor_rows(&view, cx), [1]);
    keys(cx, "]c");
    assert_eq!(cursor_lines(&view, cx), ["15"]);
    keys(cx, "]c");
    assert_eq!(cursor_lines(&view, cx), ["new"]);
    // 最後の変更からは動かない
    keys(cx, "]c");
    assert_eq!(cursor_lines(&view, cx), ["new"]);
    keys(cx, "2[c");
    assert_eq!(cursor_rows(&view, cx), [1]);
    // パレット（Vim を使わなくても）
    act(cx, PreviousDiffChange);
    assert_eq!(cursor_rows(&view, cx), [1]);
    act(cx, NextDiffChange);
    assert_eq!(cursor_lines(&view, cx), ["15"]);
    // 左右では、カーソルのある側で
    act(cx, ToggleDiffLayout);
    act(cx, NextDiffChange);
    // 左の 19 行目は、右に足した `new` の空き行
    assert_eq!(cursor_rows(&view, cx)[0], 18);
    assert_eq!(shown(&view, cx)[1].split('\n').nth(18), Some("new"));
}

/// パレットの次の変更 / 前の変更で画面の外の変更へ動くと、上下に 3 段を空けて見せる（Vim の `]c` `[c` と同じ）
fn the_palette_shows_a_change_off_the_screen_with_the_margin(
    kind: ListingKind,
    cx: &mut TestAppContext,
) {
    let old = lines("line", 200);
    let new = old
        .replace("line 10\n", "changed 10\n")
        .replace("line 150\n", "changed 150\n");
    let (view, cx) = open(kind, cx, &old, &new);
    // 全行を見せて、変更の間を空ける
    act(cx, ToggleDiffScope);
    act(cx, NextDiffChange);
    act(cx, NextDiffChange);
    assert_eq!(cursor_lines(&view, cx), ["line 150"]);
    let below = room(&view, cx);
    assert_eq!(below.below, 3, "{below:?}");
    act(cx, PreviousDiffChange);
    assert_eq!(cursor_lines(&view, cx), ["line 10"]);
    let above = room(&view, cx);
    assert_eq!(above.above, 3, "{above:?}");
}

/// 差分の一覧でも、検索バーを開いて終わりの一致へ動いてから閉じると、本文が高くなった分だけ最後の行より下の
/// 空きを詰め、カーソルの下にちょうど 3 段を残す（ふつうの文書と同じ。`document_view::ui_tests::scroll_margin`）。
/// 文書の画面だけ（テキストのタブは、最後の行より下へスクロールしない）
#[gpui_kit::test]
fn closing_the_find_bar_at_the_end_of_the_listing_keeps_just_the_margin(cx: &mut TestAppContext) {
    let old = lines("line", 200);
    let new = old.replace("line 200\n", "changed 200\n");
    let (view, cx) = open(ListingKind::Document, cx, &old, &new);
    // 全行を見せて、一覧を画面より長くする（最後の行が変えた行）
    act(cx, ToggleDiffScope);
    act(cx, crate::actions::OpenFind);
    keys(cx, "changed 200");
    let opened = room(&view, cx);
    assert_eq!(cursor_lines(&view, cx), ["changed 200"]);
    assert_eq!(opened.below, 3, "バーを開いたまま: {opened:?}");
    keys(cx, "<esc>");
    let closed = room(&view, cx);
    assert_eq!(
        (closed.row, closed.below),
        (opened.row, 3),
        "バーを閉じたあと: {closed:?}"
    );
}

fn switching_keeps_the_line_of_the_cursor(kind: ListingKind, cx: &mut TestAppContext) {
    let (old, new) = thirty();
    let (view, cx) = open(kind, cx, &old, &new);
    // 消した 15 行目に置く
    keys(cx, "]c]c");
    assert_eq!(cursor_lines(&view, cx), ["15"]);
    act(cx, ToggleDiffLayout);
    assert_eq!(state(&view, cx).0, DiffLayout::Split);
    assert_eq!(cursor_lines(&view, cx), ["15", ""]);
    let rows = cursor_rows(&view, cx);
    assert_eq!(rows[0], rows[1], "左右は同じ行");
    // 全行にしても（計算し直しても）同じ行
    act(cx, ToggleDiffScope);
    assert_eq!(state(&view, cx).1, DiffScope::All);
    assert_eq!(cursor_lines(&view, cx), ["15", ""]);
    act(cx, ToggleDiffLayout);
    assert_eq!(cursor_lines(&view, cx), ["15"]);
    assert_eq!(cursor_rows(&view, cx), [16]);
    // 向きを逆にすると、15 行目は足した行になる
    click(cx, "diff-reverse");
    assert_eq!(cursor_lines(&view, cx), ["15"]);
    // 変わっていない行も
    keys(cx, "gg5j");
    assert_eq!(cursor_lines(&view, cx), ["4"]);
    act(cx, ToggleDiffScope);
    assert_eq!(state(&view, cx).1, DiffScope::Changes);
    assert_eq!(cursor_lines(&view, cx), ["4"]);
}

fn switching_from_a_skipped_line_goes_to_the_first_skipped_line(
    kind: ListingKind,
    cx: &mut TestAppContext,
) {
    let (old, new) = thirty();
    let (view, cx) = open(kind, cx, &old, &new);
    // 9 行目は `⋯ 5 lines`（7〜11 行目を省いた）
    keys(cx, "9G");
    assert_eq!(cursor_lines(&view, cx), ["⋯ 5 lines"]);
    act(cx, ToggleDiffScope);
    assert_eq!(cursor_lines(&view, cx), ["7"]);
    // 全行から変更箇所だけへ戻ると、省いた行は省略の行へ
    keys(cx, "j");
    act(cx, ToggleDiffScope);
    assert_eq!(cursor_lines(&view, cx), ["⋯ 5 lines"]);
}

/// 計算中に何度切り替えても、最初にいた行に戻る
fn switching_while_computing_keeps_the_line_of_the_cursor(
    kind: ListingKind,
    cx: &mut TestAppContext,
) {
    let (old, new) = thirty();
    let (view, cx) = open(kind, cx, &old, &new);
    keys(cx, "]c]c");
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.toggle_scope(&ToggleDiffScope, window, cx);
            view.toggle_layout(&ToggleDiffLayout, window, cx);
        });
    });
    assert!(computing(&view, cx));
    cx.run_until_parked();
    assert_eq!(state(&view, cx).0, DiffLayout::Split);
    assert_eq!(cursor_lines(&view, cx), ["15", ""]);
}

fn copying_leaves_out_skipped_lines_and_fillers(kind: ListingKind, cx: &mut TestAppContext) {
    let (old, new) = thirty();
    let (view, cx) = open(kind, cx, &old, &new);
    // Vim のヤンク（行単位）: 省略の行を除き、末尾は改行
    keys(cx, "ggVGy");
    let copied = clipboard(cx).unwrap_or_default();
    assert!(!copied.contains('⋯'), "{copied}");
    assert_eq!(copied.lines().count(), 25 - 3);
    assert!(copied.ends_with("28\n"), "{copied}");
    // 左右の全行の左を選んでコピー（エディタのコピー）すると、空き行を除いた変更前のテキスト
    act(cx, ToggleDiffScope);
    act(cx, ToggleDiffLayout);
    keys(cx, "ggVG");
    press(cx, &clipboard_key("c"));
    assert_eq!(clipboard(cx).as_deref(), old.strip_suffix('\n'));
    // Vim のヤンクでも同じ（左の 25 行目の後ろは空き行）
    keys(cx, "<esc>ggVGy");
    assert_eq!(clipboard(cx), Some(old.clone()));
    assert_eq!(shown(&view, cx).len(), 2);
}

// ---- 最後の改行の有無だけが違う ----

/// 最後の改行の有無だけが違えば、最後の行を削除と追加にして、改行のない側に印の行を出す。
/// 増減は +1 −1。`]c` で変更へ飛べ、コピー・ヤンクに印は入らない
fn a_missing_final_newline_is_shown_with_a_marker_that_is_not_copied(
    kind: ListingKind,
    cx: &mut TestAppContext,
) {
    let (view, cx) = open(kind, cx, "a\nb\n", "a\nb");
    assert_eq!(shown(&view, cx), ["a\nb\nb\nNo newline at the end"]);
    assert_eq!(shown(&view, cx), expected(&view, cx));
    let counts = view.read_with(cx, |view, _| view.diff.counts());
    assert_eq!((counts.added, counts.removed), (1, 1));
    keys(cx, "]c");
    assert_eq!(cursor_rows(&view, cx), [1]);
    // 行単位のヤンクと、エディタのコピー
    keys(cx, "ggVGy");
    assert_eq!(clipboard(cx).as_deref(), Some("a\nb\nb\n"));
    keys(cx, "ggVG");
    press(cx, &clipboard_key("c"));
    assert_eq!(clipboard(cx).as_deref(), Some("a\nb\nb"));
    // 左右では、改行のない右に印、左は空き行。右を写すと比べたテキストそのもの
    keys(cx, "<esc>");
    act(cx, ToggleDiffLayout);
    assert_eq!(shown(&view, cx), ["a\nb\n", "a\nb\nNo newline at the end"]);
    click_side(kind, cx, "diff-right");
    keys(cx, "ggVG");
    press(cx, &clipboard_key("c"));
    assert_eq!(clipboard(cx).as_deref(), Some("a\nb"));
}

/// 印の行にカーソルを置いたまま、並べ方・範囲・向きを切り替えても、印の行にいる。文書の画面だけ（テキストのタブは
/// Vim と同じく、改行で終わるテキストの最後の空の行にカーソルを置かないので、左右にした左の最後の空き行に置けない）
#[gpui_kit::test]
fn switching_keeps_the_cursor_on_the_no_newline_marker(cx: &mut TestAppContext) {
    let (view, cx) = open(ListingKind::Document, cx, "a\nb\n", "a\nb");
    keys(cx, "G");
    assert_eq!(cursor_lines(&view, cx), ["No newline at the end"]);
    act(cx, ToggleDiffLayout);
    assert_eq!(cursor_lines(&view, cx), ["", "No newline at the end"]);
    act(cx, ToggleDiffScope);
    assert_eq!(cursor_lines(&view, cx), ["", "No newline at the end"]);
    // 向きを逆にしても、印は名前の並びの同じ側（右の new.txt）に残る
    click(cx, "diff-reverse");
    assert_eq!(shown(&view, cx), expected(&view, cx));
    assert_eq!(cursor_lines(&view, cx), ["", "No newline at the end"]);
    // 上下に戻すと、改行のない側は変更前なので、印は削除した行の後ろ
    act(cx, ToggleDiffLayout);
    assert_eq!(shown(&view, cx), ["a\nb\nNo newline at the end\nb"]);
    assert_eq!(cursor_lines(&view, cx), ["No newline at the end"]);
}
