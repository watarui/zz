//! 差分ビューアだけを見えないウインドウに出し、上のバーのボタン・キー・スクロールを確かめるテスト。
//!
//! 見せる一覧の中身そのもの（行の並べ方）は `zz-core` の `app::diff` のテストにある。ここでは、切り替えたときに
//! Core の差分と画面の一覧がそろうこと・左右の画面のつなぎ込みを確かめる。
//! タブとしての動き（開く・閉じる・セッションに残さない）は `workspace::ui_tests::compare_tests` にある。

use std::sync::Arc;

use gpui_kit::test::TestWindowExt;
use gpui_kit::{Action, Entity, EntityId, Pixels, ScrollDelta, TestAppContext, VisualTestContext};
use zz_core::app::diff::{Diff, Direction, Layout, Listings, Scope, Side};
use zz_core::config::AppConfig;

use super::{DiffView, Half, ToggleDiffLayout, ToggleDiffScope};
use crate::host::memory::MemoryHost;

// ---- 補助 ----

fn side(title: &str, text: &str) -> Side {
    Side {
        title: title.to_string(),
        text: text.to_string(),
    }
}

/// `old.txt`（変更前）と `new.txt`（変更後）を比べる差分ビューアを、見えないウインドウに出す
fn open<'a>(
    cx: &'a mut TestAppContext,
    old: &str,
    new: &str,
) -> (Entity<DiffView>, &'a mut VisualTestContext) {
    open_with(cx, old, new, AppConfig::default())
}

fn open_with<'a>(
    cx: &'a mut TestAppContext,
    old: &str,
    new: &str,
    config: AppConfig,
) -> (Entity<DiffView>, &'a mut VisualTestContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::keymap::bind(cx);
        crate::theme::load(cx);
    });
    let host: Arc<dyn crate::host::Host> = Arc::new(MemoryHost::default());
    let diff = Diff::new(side("old.txt", old), side("new.txt", new));
    let (view, cx) = cx.add_window_view(|window, cx| DiffView::new(diff, config, host, window, cx));
    cx.update(|window, cx| {
        window.activate_window();
        view.update(cx, |view, cx| view.activate(window, cx));
    });
    cx.run_until_parked();
    (view, cx)
}

fn click(cx: &mut VisualTestContext, id: &'static str) {
    cx.update(|window, cx| window.click(id, cx));
    cx.run_until_parked();
}

fn act(cx: &mut VisualTestContext, action: impl Action) {
    cx.update(|window, cx| window.dispatch_action(Box::new(action), cx));
    cx.run_until_parked();
}

/// 今の並べ方・どこまで出すか・向き
fn state(view: &Entity<DiffView>, cx: &mut VisualTestContext) -> (Layout, Scope, Direction) {
    view.read_with(cx, |view, _| {
        (view.diff.layout(), view.diff.scope(), view.diff.direction())
    })
}

/// 画面に出している一覧の中身（上下なら 1 つ、左右なら左・右）
fn shown(view: &Entity<DiffView>, cx: &mut VisualTestContext) -> Vec<String> {
    view.read_with(cx, |view, cx| {
        view.views()
            .iter()
            .map(|listing| listing.read(cx).text(cx))
            .collect()
    })
}

/// 今の差分から Core が作る一覧（画面に出しているものと同じはず）
fn expected(view: &Entity<DiffView>, cx: &mut VisualTestContext) -> Vec<String> {
    view.read_with(cx, |view, _| {
        match view.diff.listings(crate::i18n::language()) {
            Listings::Unified(listing) => vec![listing.text().to_string()],
            Listings::Split { left, right } => {
                vec![left.text().to_string(), right.text().to_string()]
            }
        }
    })
}

/// 一覧の画面（作り直したかを ID で見分ける）
fn view_ids(view: &Entity<DiffView>, cx: &mut VisualTestContext) -> Vec<EntityId> {
    view.read_with(cx, |view, _| {
        view.views().iter().map(Entity::entity_id).collect()
    })
}

/// それぞれの一覧を折り返しているか
fn wraps(view: &Entity<DiffView>, cx: &mut VisualTestContext) -> Vec<bool> {
    view.read_with(cx, |view, cx| {
        view.views()
            .iter()
            .map(|listing| listing.read(cx).wraps())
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

#[gpui_kit::test]
fn starts_as_one_unified_listing_of_the_changes(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a\nb\nc\n", "a\nB\nc\n");
    assert_eq!(
        state(&view, cx),
        (Layout::Unified, Scope::Changes, Direction::LeftToRight)
    );
    assert_eq!(shown(&view, cx).len(), 1);
    assert_eq!(shown(&view, cx), expected(&view, cx));
    assert_eq!(
        view.read_with(cx, |view, _| view.title()),
        "old.txt ↔ new.txt"
    );
}

#[gpui_kit::test]
fn the_split_button_shows_old_and_new_side_by_side(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a\nb\nc\n", "a\nB\nc\n");
    click(cx, "diff-split");
    assert_eq!(state(&view, cx).0, Layout::Split);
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

#[gpui_kit::test]
fn the_unified_button_goes_back_to_one_listing(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a\nb\nc\n", "a\nB\nc\n");
    click(cx, "diff-split");
    click(cx, "diff-unified");
    assert_eq!(state(&view, cx).0, Layout::Unified);
    assert_eq!(shown(&view, cx), expected(&view, cx));
}

/// 選ばれている並べ方のボタンを押しても、作り直さない（カーソルやスクロールの位置を失わない）
#[gpui_kit::test]
fn clicking_the_shown_layout_again_keeps_the_listing(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a\nb\nc\n", "a\nB\nc\n");
    let before = view_ids(&view, cx);
    click(cx, "diff-unified");
    assert_eq!(view_ids(&view, cx), before);
    click(cx, "diff-split");
    let split = view_ids(&view, cx);
    click(cx, "diff-split");
    assert_eq!(view_ids(&view, cx), split);
}

/// キー・パレットから送る Action でも切り替わる
#[gpui_kit::test]
fn the_layout_action_toggles_between_unified_and_split(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a\nb\nc\n", "a\nB\nc\n");
    act(cx, ToggleDiffLayout);
    assert_eq!(state(&view, cx).0, Layout::Split);
    assert_eq!(shown(&view, cx), expected(&view, cx));
    act(cx, ToggleDiffLayout);
    assert_eq!(state(&view, cx).0, Layout::Unified);
    assert_eq!(shown(&view, cx), expected(&view, cx));
}

// ---- 変更箇所だけ / 全行 ----

#[gpui_kit::test]
fn the_scope_button_shows_all_lines_and_back(cx: &mut TestAppContext) {
    let old = lines("line", 20);
    let new = old.replace("line 10\n", "changed\n");
    let (view, cx) = open(cx, &old, &new);
    // 変更から離れた行は省いている
    assert!(shown(&view, cx)[0].contains('⋯'), "{:?}", shown(&view, cx));
    click(cx, "diff-scope");
    assert_eq!(state(&view, cx).1, Scope::All);
    assert_eq!(shown(&view, cx), expected(&view, cx));
    assert!(!shown(&view, cx)[0].contains('⋯'));
    assert!(shown(&view, cx)[0].contains("line 1\n"));
    click(cx, "diff-scope");
    assert_eq!(state(&view, cx).1, Scope::Changes);
    assert_eq!(shown(&view, cx), expected(&view, cx));
}

#[gpui_kit::test]
fn the_scope_action_toggles_the_scope_side_by_side_too(cx: &mut TestAppContext) {
    let old = lines("line", 20);
    let new = old.replace("line 10\n", "changed\n");
    let (view, cx) = open(cx, &old, &new);
    click(cx, "diff-split");
    act(cx, ToggleDiffScope);
    assert_eq!(state(&view, cx).0, Layout::Split);
    assert_eq!(state(&view, cx).1, Scope::All);
    assert_eq!(shown(&view, cx), expected(&view, cx));
}

// ---- 向き ----

/// 向きを逆にすると変更前と変更後が入れ替わるが、名前の並び（左・右）とタブの名前は変えない
#[gpui_kit::test]
fn the_reverse_button_swaps_old_and_new_but_keeps_the_names_in_place(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a\nb\nc\n", "a\nB\nc\n");
    let before = shown(&view, cx);
    click(cx, "diff-reverse");
    assert_eq!(state(&view, cx).2, Direction::RightToLeft);
    let (left, old) = view.read_with(cx, |view, _| {
        (
            view.diff.left().title.clone(),
            view.diff.old().title.clone(),
        )
    });
    assert_eq!((left.as_str(), old.as_str()), ("old.txt", "new.txt"));
    assert_eq!(
        view.read_with(cx, |view, _| view.title()),
        "old.txt ↔ new.txt"
    );
    // 消した行と足した行が入れ替わる
    assert_ne!(shown(&view, cx), before);
    assert_eq!(shown(&view, cx), expected(&view, cx));
    click(cx, "diff-reverse");
    assert_eq!(state(&view, cx).2, Direction::LeftToRight);
    assert_eq!(shown(&view, cx), before);
}

/// 左右に並べているときは、逆にしてもそれぞれの側のテキストは同じ側に残る
#[gpui_kit::test]
fn reversing_side_by_side_keeps_each_text_on_its_side(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a\nb\nc\n", "a\nB\nc\n");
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

#[gpui_kit::test]
fn the_wrap_button_toggles_wrapping_of_the_unified_listing(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a\nb\nc\n", "a\nB\nc\n");
    // 既定の設定は折り返す
    assert_eq!(wraps(&view, cx), [true]);
    click(cx, "diff-wrap");
    assert_eq!(wraps(&view, cx), [false]);
    click(cx, "diff-wrap");
    assert_eq!(wraps(&view, cx), [true]);
}

/// ボタンで選んだ折り返しは、変更箇所だけ / 全行・向き・並べ方を切り替えて一覧を作り直しても保つ
#[gpui_kit::test]
fn the_chosen_wrapping_survives_rebuilding_the_listing(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a\nb\nc\n", "a\nB\nc\n");
    click(cx, "diff-wrap");
    assert_eq!(wraps(&view, cx), [false]);
    click(cx, "diff-scope");
    assert_eq!(wraps(&view, cx), [false]);
    click(cx, "diff-reverse");
    assert_eq!(wraps(&view, cx), [false]);
    click(cx, "diff-split");
    click(cx, "diff-unified");
    assert_eq!(wraps(&view, cx), [false]);
    // 選んだものは、設定を読み直しても保つ（文書のタブの折り返しと同じ）
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.set_config(AppConfig::default(), window, cx);
        });
    });
    cx.run_until_parked();
    assert_eq!(wraps(&view, cx), [false]);
}

/// 左右に並べているときは、行の高さをそろえるために折り返さない（ボタンも押せない）
#[gpui_kit::test]
fn side_by_side_never_wraps_and_the_wrap_button_is_disabled(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a\nb\nc\n", "a\nB\nc\n");
    click(cx, "diff-split");
    assert_eq!(wraps(&view, cx), [false, false]);
    let disabled = cx.update(|window, cx| {
        window.render_frame(cx);
        window.find("diff-wrap").disabled()
    });
    assert_eq!(disabled, Some(true));
    // 設定を読み直しても（既定は折り返す）、折り返さないまま
    let config = AppConfig::default();
    cx.update(|window, cx| view.update(cx, |view, cx| view.set_config(config, window, cx)));
    cx.run_until_parked();
    assert_eq!(wraps(&view, cx), [false, false]);
}

// ---- 設定 ----

/// 読み直した設定は一覧にも当たる（折り返しを選んでいなければ、設定に従う）
#[gpui_kit::test]
fn reloaded_settings_reach_the_listing(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a\nb\nc\n", "a\nB\nc\n");
    assert_eq!(wraps(&view, cx), [true]);
    let mut config = AppConfig::default();
    config.editor.soft_wrap = false;
    cx.update(|window, cx| view.update(cx, |view, cx| view.set_config(config, window, cx)));
    cx.run_until_parked();
    assert_eq!(wraps(&view, cx), [false]);
}

// ---- 左右のつなぎ込み ----

/// 一覧の縦のスクロール位置
fn scroll_y(view: &Entity<DiffView>, cx: &mut VisualTestContext) -> Vec<Pixels> {
    cx.update(TestWindowExt::render_frame);
    cx.run_until_parked();
    view.read_with(cx, |view, cx| {
        view.views()
            .iter()
            .map(|listing| listing.read(cx).editor().read(cx).scroll_offset().y)
            .collect()
    })
}

/// 片方をスクロールすると、もう片方も同じ位置に付いてくる（左右は同じ行数なので、同じ行が並ぶ）
#[gpui_kit::test]
fn scrolling_one_side_scrolls_the_other_to_the_same_line(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, &lines("old", 300), &lines("new", 300));
    click(cx, "diff-split");
    assert_eq!(scroll_y(&view, cx), [Pixels::ZERO, Pixels::ZERO]);
    cx.update(|window, cx| {
        window.within("diff-left").scroll(
            "input-state",
            ScrollDelta::Lines(gpui_kit::point(0., -20.)),
            cx,
        );
    });
    let after_left = scroll_y(&view, cx);
    assert!(after_left[0] < Pixels::ZERO, "{after_left:?}");
    assert_eq!(after_left[1], after_left[0]);
    // 右をスクロールすると左が付いてくる（さっき左から合わせたことに引きずられない）
    cx.update(|window, cx| {
        window.within("diff-right").scroll(
            "input-state",
            ScrollDelta::Lines(gpui_kit::point(0., -20.)),
            cx,
        );
    });
    let after_right = scroll_y(&view, cx);
    assert!(after_right[1] < after_left[1], "{after_right:?}");
    assert_eq!(after_right[0], after_right[1]);
}

/// 左右に並べているときのステータスバーは、最後にフォーカスを置いた側のもの
#[gpui_kit::test]
fn the_status_bar_follows_the_focused_side(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a\nb\nc\n", "a\nB\nc\n");
    click(cx, "diff-split");
    let active = |view: &Entity<DiffView>, cx: &mut VisualTestContext| {
        cx.update(TestWindowExt::render_frame);
        view.read_with(cx, |view, _| view.active)
    };
    assert!(matches!(active(&view, cx), Half::Left));
    cx.update(|window, cx| window.within("diff-right").click("input-state", cx));
    cx.run_until_parked();
    assert!(matches!(active(&view, cx), Half::Right));
    cx.update(|window, cx| window.within("diff-left").click("input-state", cx));
    cx.run_until_parked();
    assert!(matches!(active(&view, cx), Half::Left));
}
