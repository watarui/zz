//! Markdown のプレビューのラベルジャンプ（`gs`）: ラベルを打つと、その所が画面の上の端に来る。Vim を使わない設定でも
//! 同じキーで使え、設定 `vim.label_jump` を切ると使えない。
//!
//! ラベルの決め方とキーの受け方は `zz_core::app::preview::jump` のテスト。

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    Background, Bounds, Entity, Hsla, Pixels, ScrollDelta, ScrollEvent, TestAppContext,
    VisualTestContext, point, rgb,
};

use super::super::label_jump::MATCH_ALPHA;
use super::super::{Body, DocumentView};
use super::{message, open, without_vim};
use crate::test_support::{keys, press};

/// 表示の切り替えのショートカット（macOS は Ctrl-Cmd、Linux は Ctrl-Alt）
fn toggle_key() -> &'static str {
    if cfg!(target_os = "macos") {
        "ctrl-cmd-m"
    } else {
        "ctrl-alt-m"
    }
}

/// 段落が `count` 個の Markdown。`unique` 番目の段落だけ `Zebra` を含む
fn notes(count: usize, unique: usize) -> String {
    (0..count)
        .map(|n| {
            if n == unique {
                format!("Paragraph {n} Zebra.\n\n")
            } else {
                format!("Paragraph {n}.\n\n")
            }
        })
        .collect()
}

/// 描いて、プレビューの状態を読む
fn read_pane<R>(
    view: &Entity<DocumentView>,
    cx: &mut VisualTestContext,
    read: impl FnOnce(&super::super::preview::PreviewPane, &mut gpui_kit::Window, &gpui_kit::App) -> R,
) -> R {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.refresh();
        window.render_frame(cx);
        let Body::Preview(pane) = &view.read(cx).body else {
            unreachable!("プレビューで見せていない");
        };
        read(pane.read(cx), window, cx)
    })
}

/// 描いているラベルと、その枠
fn labels(
    view: &Entity<DocumentView>,
    cx: &mut VisualTestContext,
) -> Vec<(String, Bounds<Pixels>)> {
    read_pane(view, cx, super::super::preview::PreviewPane::jump_labels)
}

/// ブロック `ix` の頭が、見えている所の上からどれだけ下にあるか（見えていなければ `None`）
fn block_top(view: &Entity<DocumentView>, cx: &mut VisualTestContext, ix: usize) -> Option<f32> {
    read_pane(view, cx, |pane, _, cx| {
        pane.item_top(ix, cx).0.map(f32::from)
    })
}

fn jumping(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> bool {
    read_pane(view, cx, |pane, _, _| pane.is_jumping())
}

/// 開いて、プレビューに切り替えて描く
fn preview<'a>(
    cx: &'a mut TestAppContext,
    text: &str,
    vim: bool,
) -> (Entity<DocumentView>, &'a mut VisualTestContext) {
    let (view, cx) = open(cx, "a.md", text, |config| {
        if !vim {
            without_vim(config);
        }
    });
    press(cx, toggle_key());
    read_pane(&view, cx, |_, _, _| ());
    (view, cx)
}

#[gpui_kit::test]
fn a_label_scrolls_its_place_to_the_top(cx: &mut TestAppContext) {
    let (view, cx) = preview(cx, &notes(200, 8), true);
    assert_eq!(block_top(&view, cx, 0), Some(0.));
    keys(cx, "gsZe");
    let shown = labels(&view, cx);
    assert_eq!(
        shown
            .iter()
            .map(|(label, _)| label.as_str())
            .collect::<Vec<_>>(),
        ["a"],
        "{shown:?}"
    );
    keys(cx, "a");
    assert!(!jumping(&view, cx));
    let top = block_top(&view, cx, 8).expect("跳んだ段落が見えていない");
    assert!(top.abs() < 1., "跳んだ段落が上の端にない: {top}");
}

/// 一致は、テキストの `gs` と同じく、ラベルの色を薄めた色で塗る
#[gpui_kit::test]
fn matches_are_painted_in_the_label_color_made_faint(cx: &mut TestAppContext) {
    let (view, cx) = preview(cx, &notes(200, 8), true);
    let badge = cx.update(|_, cx| crate::theme::label_badge(cx).expect("the theme is applied"));
    let fill = Background::from(Hsla::from(rgb(badge.background.to_u32())).opacity(MATCH_ALPHA));
    keys(cx, "gsZe");
    let painted = read_pane(&view, cx, |_, window, _| {
        window
            .painted_quads()
            .iter()
            .filter(|quad| quad.background == fill)
            .count()
    });
    assert_eq!(painted, 1);
}

/// 見えていない所の一致にはラベルを付けない（跳ぶ途中に入ったときに見えていた所だけを探す）
#[gpui_kit::test]
fn matches_off_the_screen_get_no_label(cx: &mut TestAppContext) {
    let (view, cx) = preview(cx, &notes(200, 150), true);
    keys(cx, "gsZ");
    assert_eq!(labels(&view, cx).len(), 0);
    let (shown, _) = message(&view, cx);
    assert!(shown.contains("Pattern not found: Z"), "{shown}");
}

/// ラベルは上の一致から配る（テキストの `gs` と同じ字の順）
#[gpui_kit::test]
fn labels_go_from_the_top(cx: &mut TestAppContext) {
    let (view, cx) = preview(cx, &notes(200, 200), true);
    keys(cx, "gsPa");
    let shown = labels(&view, cx);
    assert!(shown.len() > 3, "{shown:?}");
    let names: Vec<&str> = shown
        .iter()
        .take(3)
        .map(|(label, _)| label.as_str())
        .collect();
    assert_eq!(
        names,
        ["s", "d", "f"],
        "a は Pa の続く文字なので使わない: {shown:?}"
    );
    assert!(
        shown
            .windows(2)
            .all(|pair| pair[0].1.top() < pair[1].1.top()),
        "{shown:?}"
    );
}

#[gpui_kit::test]
fn the_same_keys_work_without_vim(cx: &mut TestAppContext) {
    let (view, cx) = preview(cx, &notes(200, 8), false);
    keys(cx, "gsZea");
    let top = block_top(&view, cx, 8).expect("跳んだ段落が見えていない");
    assert!(top.abs() < 1., "跳んだ段落が上の端にない: {top}");
}

#[gpui_kit::test]
fn escape_stops_jumping_without_scrolling(cx: &mut TestAppContext) {
    let (view, cx) = preview(cx, &notes(200, 8), true);
    keys(cx, "gsZe<escape>");
    assert!(!jumping(&view, cx));
    assert_eq!(labels(&view, cx).len(), 0);
    assert_eq!(block_top(&view, cx, 0), Some(0.));
}

/// 設定 `vim.label_jump` を切ると、プレビューでも `gs` は何もしない
#[gpui_kit::test]
fn gs_does_nothing_when_label_jump_is_off(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.md", &notes(200, 8), |config| {
        config.vim.label_jump = false;
    });
    press(cx, toggle_key());
    keys(cx, "gs");
    assert!(!jumping(&view, cx));
}

/// 跳ぶ途中に入ったあとでスクロールしたら、次のキーでやめて知らせる（新しく見えた所にはラベルがない）
#[gpui_kit::test]
fn scrolling_while_jumping_stops_at_the_next_key(cx: &mut TestAppContext) {
    let (view, cx) = preview(cx, &notes(200, 8), true);
    keys(cx, "gsZe");
    let middle = cx.update(|window, _| {
        let size = window.viewport_size();
        point(size.width / 2., size.height / 2.)
    });
    cx.simulate_event(ScrollEvent {
        position: middle,
        delta: ScrollDelta::Lines(point(0., -3.)),
        ..Default::default()
    });
    keys(cx, "a");
    assert!(!jumping(&view, cx));
    let (shown, _) = message(&view, cx);
    assert!(shown.contains("The view moved"), "{shown}");
}
