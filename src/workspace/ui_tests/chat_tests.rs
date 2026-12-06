//! AI とのチャット: パレットから新しいチャットのタブを開く・送る・セッションに残る。
//!
//! 送ったあとの流れ（返事を末尾に足す・断るとき）は、タブの画面のテスト（`document_view` の `chat`）にある。

use std::sync::Arc;

use gpui_kit::{TestAppContext, VisualTestContext};

use super::{
    act, active_text, input, last_told, open, open_with, press, tab_ids, wait_for_persist,
    with_vim, without_vim,
};
use crate::actions::TogglePalette;
use crate::host::memory::MemoryHost;

/// コマンドパレットを開き、`command` を打って実行する
fn run_from_palette(cx: &mut VisualTestContext, command: &str) {
    act(cx, TogglePalette);
    input(cx, command);
    press(cx, "enter");
}

/// パレットの `ai: new chat` は Markdown のスクラッチパッドを新しいタブで開き、`ai: send chat` は
/// そのテキストの全体を送って返事を末尾に足す。チャットはふつうのタブとしてセッションに残る
#[gpui_kit::test]
fn a_chat_is_an_ordinary_tab_opened_and_sent_from_the_palette(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let saved = {
        let (workspace, cx) = open_with(cx, &host, None, without_vim());
        run_from_palette(cx, "ai: new chat");
        assert_eq!(tab_ids(&workspace, cx).len(), 2);
        assert_eq!(active_text(&workspace, cx).as_deref(), Some("## You\n\n"));
        input(cx, "hello");
        run_from_palette(cx, "ai: send chat");
        let prompt = host.command_input(0).unwrap_or_default();
        assert!(prompt.contains("## You\n\nhello"), "{prompt}");
        assert!(host.finish_command(0, Ok("hi!".to_string())));
        cx.run_until_parked();
        assert_eq!(
            active_text(&workspace, cx).as_deref(),
            Some("## You\n\nhello\n\n## AI\n\nhi!\n\n## You\n\n")
        );
        // 次の発言を書く行にカーソルがあるので、そのまま続きを打てる
        input(cx, "more");
        wait_for_persist(cx);
        host.last_session().expect("the session is written")
    };
    let chat = saved.tabs.last().expect("the chat tab is saved");
    assert_eq!(chat.snapshot.language.name(), "Markdown");
    let (workspace, cx) = open(cx, &host, Some(saved));
    assert_eq!(
        active_text(&workspace, cx).as_deref(),
        Some("## You\n\nhello\n\n## AI\n\nhi!\n\n## You\n\nmore")
    );
}

/// 新しいチャットのタブを開くと、送り方をステータスバーで知らせる（Vim なら Insert モードの Enter）
#[gpui_kit::test]
fn a_new_chat_tells_how_to_send_it(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open_with(cx, &host, None, with_vim());
    run_from_palette(cx, "ai: new chat");
    assert_eq!(
        last_told(&workspace, cx).as_deref(),
        Some("Enter in Insert mode sends it to the AI. Shift-Enter breaks the line")
    );
}

#[gpui_kit::test]
fn a_new_chat_without_vim_tells_enter_sends_it(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open_with(cx, &host, None, without_vim());
    run_from_palette(cx, "ai: new chat");
    assert_eq!(
        last_told(&workspace, cx).as_deref(),
        Some("Enter sends it to the AI. Shift-Enter breaks the line")
    );
}

/// Vim の `:chat` は、パレットの `ai: send chat` と同じくタブのテキストの全体を送る
#[gpui_kit::test]
fn colon_chat_sends_the_chat(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open_with(cx, &host, None, with_vim());
    run_from_palette(cx, "ai: new chat");
    press(cx, "i");
    input(cx, "hello");
    press(cx, "escape");
    press(cx, ":");
    input(cx, "chat");
    press(cx, "enter");
    let prompt = host.command_input(0).unwrap_or_default();
    assert!(prompt.contains("## You\n\nhello"), "{prompt}");
    assert!(host.finish_command(0, Ok("hi!".to_string())));
    cx.run_until_parked();
    assert_eq!(
        active_text(&workspace, cx).as_deref(),
        Some("## You\n\nhello\n\n## AI\n\nhi!\n\n## You\n\n")
    );
}

/// パレットで開いた新しいチャットは、知らせのとおり Insert モードの Enter で送れる
#[gpui_kit::test]
fn a_new_chat_is_sent_with_enter(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open_with(cx, &host, None, with_vim());
    run_from_palette(cx, "ai: new chat");
    press(cx, "i");
    input(cx, "hello");
    press(cx, "enter");
    let prompt = host.command_input(0).unwrap_or_default();
    assert!(prompt.contains("## You\n\nhello"), "{prompt}");
    assert_eq!(
        active_text(&workspace, cx).as_deref(),
        Some("## You\n\nhello")
    );
}
