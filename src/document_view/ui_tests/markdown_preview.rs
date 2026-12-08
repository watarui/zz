//! Markdown のプレビュー: 切り替え（キー・`<Leader>m`・`:set preview`・メニューの Action）、Markdown でないタブ、
//! プレビューのキー（スクロール・`q`・打っても変わらない）、コピー、キーの台帳のような使い捨てのタブ。
//!
//! キーの意味（どのキーでどれだけ動くか）は `zz_core::app::preview` のテスト。

use std::sync::Arc;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::app::document::DocumentEvent;
use zz_core::vim::{Toggle, VimOption};

use super::super::DocumentView;
use super::{count_close_requests, message, open, show, text, without_vim};
use crate::actions::TogglePreview;
use crate::host::memory::MemoryHost;
use crate::test_support::{act, clipboard, keys, press, primary};

const NOTES: &str = "# Title\n\nSome *text*.\n";

/// 表示の切り替えのショートカット（macOS は Ctrl-Cmd、Linux は Ctrl-Alt）
fn toggle_key() -> &'static str {
    if cfg!(target_os = "macos") {
        "ctrl-cmd-m"
    } else {
        "ctrl-alt-m"
    }
}

fn previews(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> bool {
    view.read_with(cx, |view, _| view.shows_preview())
}

/// プレビューのスクロールの位置（どのブロックの何 px 下から見せているか）。描いてから読む
fn scroll_top(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> (usize, f32) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.render_frame(cx);
        let super::super::Body::Preview(pane) = &view.read(cx).body else {
            unreachable!("プレビューで見せていない");
        };
        let top = pane.read(cx).scroll_top(cx);
        (top.item_ix, f32::from(top.offset_in_item))
    })
}

/// 長い Markdown（段落が `count` 個）
fn long_notes(count: usize) -> String {
    (0..count)
        .map(|n| ["Paragraph ", &n.to_string(), ".\n\n"].concat())
        .collect()
}

#[gpui_kit::test]
fn the_toggle_key_switches_a_markdown_tab_to_the_preview_and_back(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.md", NOTES, |_| {});
    assert!(!previews(&view, cx));
    press(cx, toggle_key());
    assert!(previews(&view, cx));
    press(cx, toggle_key());
    assert!(!previews(&view, cx));
    // メニュー・パレットの Action も同じ
    act(cx, TogglePreview);
    assert!(previews(&view, cx));
}

/// Markdown でないタブでは、切り替えずに知らせる（メニューとパレットには出しているので）
#[gpui_kit::test]
fn a_tab_that_is_not_markdown_only_tells(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", NOTES, |_| {});
    act(cx, TogglePreview);
    assert!(!previews(&view, cx));
    assert_eq!(
        message(&view, cx),
        ("Only Markdown files can be previewed".to_string(), true)
    );
    keys(cx, ":set preview<enter>");
    assert!(!previews(&view, cx));
    assert_eq!(
        message(&view, cx),
        ("Only Markdown files can be previewed".to_string(), true)
    );
}

#[gpui_kit::test]
fn leader_m_and_set_preview_switch_and_q_goes_back_to_the_text(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.md", NOTES, |_| {});
    keys(cx, "<space>m");
    assert!(previews(&view, cx));
    keys(cx, "q");
    assert!(!previews(&view, cx));
    keys(cx, ":set preview<enter>");
    assert!(previews(&view, cx));
    // プレビューの中でも `:` でコマンドラインを開ける
    keys(cx, ":set nopreview<enter>");
    assert!(!previews(&view, cx));
}

/// プレビューでは打ってもテキストは変わらない（Vim のキーも、Vim を使わないときの文字も）
#[gpui_kit::test]
fn typing_in_the_preview_does_not_change_the_text(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.md", NOTES, |_| {});
    press(cx, toggle_key());
    keys(cx, "ddixyz<esc>x");
    assert_eq!(text(&view, cx), NOTES);
    assert!(previews(&view, cx));
    let (view, cx) = open(cx, "a.md", NOTES, without_vim);
    press(cx, toggle_key());
    keys(cx, "abc<enter><backspace>");
    assert_eq!(text(&view, cx), NOTES);
    // Vim を使わないときも、`q` で戻る
    keys(cx, "q");
    assert!(!previews(&view, cx));
}

#[gpui_kit::test]
fn keys_scroll_the_preview(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.md", &long_notes(200), |_| {});
    press(cx, toggle_key());
    assert_eq!(scroll_top(&view, cx), (0, 0.));
    keys(cx, "G");
    let bottom = scroll_top(&view, cx);
    assert!(bottom.0 > 100, "{bottom:?}");
    keys(cx, "gg");
    assert_eq!(scroll_top(&view, cx), (0, 0.));
    keys(cx, "j");
    let line = scroll_top(&view, cx);
    assert!(line > (0, 0.), "{line:?}");
    keys(cx, "<space>");
    let page = scroll_top(&view, cx);
    assert!(page.0 > line.0 + 3, "{line:?} {page:?}");
    keys(cx, "k");
    assert!(scroll_top(&view, cx) < page);
}

/// コピーとすべてを選ぶは、プレビューの文字に当たる（下に隠したエディタのテキストには当たらない）
#[gpui_kit::test]
fn copy_takes_the_previewed_text(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.md", NOTES, |_| {});
    press(cx, toggle_key());
    scroll_top(&view, cx);
    press(cx, &primary("a"));
    press(cx, &primary("c"));
    let copied = clipboard(cx).unwrap_or_default();
    assert!(copied.contains("Title"), "{copied:?}");
    assert!(!copied.contains('#'), "{copied:?}");
}

/// 使い捨てのタブ（キーの台帳）の `q` は、タブを閉じる
#[gpui_kit::test]
fn q_closes_a_disposable_tab(cx: &mut TestAppContext) {
    let host: Arc<dyn crate::host::Host> = Arc::new(MemoryHost::default());
    let (view, cx) = show(
        cx,
        zz_core::config::AppConfig::default(),
        |config, window, cx| {
            let markdown = crate::languages::current().by_name("Markdown").unwrap();
            let mut view =
                DocumentView::disposable(config, host, NOTES.to_string(), markdown, window, cx);
            view.send_document(
                DocumentEvent::SetOption(VimOption::Preview, Toggle::On),
                window,
                cx,
            );
            view
        },
    );
    assert!(previews(&view, cx));
    let closes = count_close_requests(&view, cx);
    keys(cx, "q");
    assert_eq!(closes.get(), 1);
}
