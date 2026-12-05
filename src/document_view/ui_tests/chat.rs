//! AI とのチャット: タブのテキストの全体を送る・待っている間の知らせ・返事を末尾に足す・断るとき。
//!
//! コマンドは記憶だけの外界が受け、結果はテストが渡す。

use std::sync::Arc;

use gpui_kit::base::input::Undo;
use gpui_kit::{AppContext as _, Entity, TestAppContext, VisualTestContext};

use super::super::{DocumentView, SendChat, StopChat, ToggleReadOnly};
use super::{TABLE, colored, keys, open_in, show, table, text};
use crate::host::memory::MemoryHost;
use crate::test_support::{act, summary};

const QUESTION: &str = "## You\n\nhello\n";
const REPLIED: &str = "## You\n\nhello\n\n## AI\n\nhi!\n\n## You\n\n";

/// ステータスバーのモード表示の右に出ている文
fn status(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> String {
    view.read_with(cx, |view, _| view.status())
}

/// 送ると、テキストの全体が AI のコマンドに渡り、待っている間はステータスバーに出る。
/// 返事は見出しを付けて末尾に入り、次の発言を書く行にカーソルが来る。「元に戻す」1 回で返事が消える
#[gpui_kit::test]
fn sending_appends_the_reply_and_one_undo_removes_it(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/chat.md", QUESTION));
    let (view, cx) = open_in(cx, &host, "/w/chat.md", colored);
    act(cx, SendChat);
    let commands = host.commands();
    assert_eq!(commands.len(), 1, "{commands:?}");
    // AI に頼むバーと同じコマンド（設定の `[ai] command`）
    assert!(commands[0].starts_with("claude -p"), "{commands:?}");
    let prompt = host.command_input(0).unwrap_or_default();
    assert!(prompt.contains(QUESTION), "{prompt}");
    // 待っている間、テキストは変えない。知らせは時間で消えない
    assert_eq!(text(&view, cx), QUESTION);
    assert_eq!(status(&view, cx), "Asking AI…");
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(60));
    cx.run_until_parked();
    assert_eq!(status(&view, cx), "Asking AI…");

    assert!(host.finish_command(0, Ok("hi!\n".to_string())));
    cx.run_until_parked();
    assert_eq!(text(&view, cx), REPLIED, "{}", summary(&view, cx));
    assert_eq!(status(&view, cx), "");
    let cursor = view.read_with(cx, |view, cx| view.state.read(cx).cursor());
    assert_eq!(cursor, REPLIED.len(), "{}", summary(&view, cx));

    act(cx, Undo);
    assert_eq!(text(&view, cx), QUESTION);
}

/// 返事のあとに書き足して送ると、それまでの会話の全体が渡る（会話の状態はテキストだけ）
#[gpui_kit::test]
fn the_next_turn_sends_the_whole_conversation(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/chat.md", QUESTION));
    let (view, cx) = open_in(cx, &host, "/w/chat.md", colored);
    act(cx, SendChat);
    assert!(host.finish_command(0, Ok("hi!".to_string())));
    cx.run_until_parked();
    // カーソルは次の発言を書く行にある
    keys(cx, "imore<esc>");
    assert_eq!(text(&view, cx), format!("{REPLIED}more"));
    act(cx, SendChat);
    let prompt = host.command_input(1).unwrap_or_default();
    assert!(prompt.contains(&format!("{REPLIED}more")), "{prompt}");
}

/// 待っている間に利用者が編集していても壊さない: 返事は今のテキストの末尾に足し、カーソルは動かさない
#[gpui_kit::test]
fn reply_goes_to_the_end_of_the_text_edited_while_waiting(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/chat.md", "hello\n"));
    let (view, cx) = open_in(cx, &host, "/w/chat.md", colored);
    act(cx, SendChat);
    keys(cx, "ggiOh, <esc>");
    assert_eq!(text(&view, cx), "Oh, hello\n");
    let cursor = view.read_with(cx, |view, cx| view.state.read(cx).cursor());
    assert!(host.finish_command(0, Ok("hi!".to_string())));
    cx.run_until_parked();
    assert_eq!(
        text(&view, cx),
        "Oh, hello\n\n## AI\n\nhi!\n\n## You\n\n",
        "{}",
        summary(&view, cx)
    );
    assert_eq!(
        view.read_with(cx, |view, cx| view.state.read(cx).cursor()),
        cursor,
        "{}",
        summary(&view, cx)
    );
}

/// 待っている間にもう一度送っても断る（コマンドは 1 つのまま。待っている回の返事は入る）
#[gpui_kit::test]
fn a_second_send_while_waiting_is_refused(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/chat.md", QUESTION));
    let (view, cx) = open_in(cx, &host, "/w/chat.md", colored);
    act(cx, SendChat);
    act(cx, SendChat);
    assert_eq!(host.commands().len(), 1);
    let status = status(&view, cx);
    assert!(
        status.contains("AI: Still waiting for the reply"),
        "{status}"
    );
    assert!(host.finish_command(0, Ok("hi!".to_string())));
    cx.run_until_parked();
    assert_eq!(text(&view, cx), REPLIED);
}

/// 待つのをやめると、コマンドは止まり、あとから返事が来ても入らない。もう一度送れる
#[gpui_kit::test]
fn stopping_cancels_the_running_command(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/chat.md", QUESTION));
    let (view, cx) = open_in(cx, &host, "/w/chat.md", colored);
    act(cx, SendChat);
    act(cx, StopChat);
    assert_eq!(status(&view, cx), "AI: Stopped waiting for the reply");
    assert!(!host.finish_command(0, Ok("hi!".to_string())));
    cx.run_until_parked();
    assert_eq!(text(&view, cx), QUESTION);
    act(cx, SendChat);
    assert!(host.finish_command(1, Ok("hi!".to_string())));
    cx.run_until_parked();
    assert_eq!(text(&view, cx), REPLIED);
}

/// 返事が届く前にタブが閉じられたら（画面が捨てられたら）、コマンドは止まり、返事は捨てる
#[gpui_kit::test]
fn closing_the_tab_drops_the_reply(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/chat.md", QUESTION));
    let memory: Arc<dyn crate::host::Host> = host.clone();
    let (path, loaded) = memory
        .load_file(std::path::Path::new("/w/chat.md"))
        .expect("the file is in the memory host");
    // 閉じられるように、ウインドウの根ではなく子として持つ
    let (holder, cx) = show(cx, zz_core::config::AppConfig::default(), {
        let memory = memory.clone();
        |config, window, cx| DocumentView::scratch(config, memory, String::new(), window, cx)
    });
    let chat = cx.update(|window, cx| {
        let config = zz_core::config::AppConfig::default();
        cx.new(|cx| DocumentView::file(config, memory, path, loaded, window, cx))
    });
    cx.update(|window, cx| chat.update(cx, |chat, cx| chat.send_chat(&SendChat, window, cx)));
    assert_eq!(host.commands().len(), 1);
    drop(chat);
    cx.update(|_, _| {});
    cx.run_until_parked();
    assert!(!host.finish_command(0, Ok("hi!".to_string())));
    cx.run_until_parked();
    assert_eq!(text(&holder, cx), "");
}

/// 失敗（コマンドがない・0 でない終了）は AI に頼むバーと同じ形で知らせ、テキストは変えない。送り直せる
#[gpui_kit::test]
fn failure_is_reported_and_the_text_stays(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/chat.md", QUESTION));
    let (view, cx) = open_in(cx, &host, "/w/chat.md", colored);
    act(cx, SendChat);
    assert!(host.finish_command(0, Err("claude: command not found".to_string())));
    cx.run_until_parked();
    assert_eq!(status(&view, cx), "AI: claude: command not found");
    assert!(summary(&view, cx).contains("(error)"));
    assert_eq!(text(&view, cx), QUESTION);

    act(cx, SendChat);
    assert!(host.finish_command(1, Ok(" \n".to_string())));
    cx.run_until_parked();
    assert_eq!(status(&view, cx), "AI: The reply was empty");
    assert_eq!(text(&view, cx), QUESTION);
}

/// 表表示・読み取り専用・空のタブでは送らない
#[gpui_kit::test]
fn table_view_read_only_and_blank_tabs_do_not_send(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/data.csv", TABLE)
            .with_file("/w/chat.md", QUESTION)
            .with_file("/w/blank.md", "\n"),
    );
    {
        let (view, cx) = open_in(cx, &host, "/w/data.csv", table);
        act(cx, SendChat);
        assert_eq!(
            status(&view, cx),
            "AI: Cannot send a chat from the table view"
        );
    }
    {
        let (view, cx) = open_in(cx, &host, "/w/chat.md", colored);
        act(cx, ToggleReadOnly);
        act(cx, SendChat);
        assert!(summary(&view, cx).contains("(error)"));
    }
    {
        let (view, cx) = open_in(cx, &host, "/w/blank.md", colored);
        act(cx, SendChat);
        assert_eq!(status(&view, cx), "AI: Nothing to send");
    }
    assert_eq!(host.commands(), Vec::<String>::new());
}

/// チャットを始めるタブ: Markdown のスクラッチパッドで、見出しの下の行から書き始める
#[gpui_kit::test]
fn a_new_chat_is_a_markdown_scratchpad_ready_to_type(cx: &mut TestAppContext) {
    let host: Arc<dyn crate::host::Host> = Arc::new(MemoryHost::default());
    let (view, cx) = show(
        cx,
        zz_core::config::AppConfig::default(),
        |config, window, cx| DocumentView::chat(config, host, window, cx),
    );
    assert_eq!(text(&view, cx), "## You\n\n");
    view.read_with(cx, |view, cx| {
        assert_eq!(view.document.language().name(), "Markdown");
        assert!(view.document.path().is_none());
        assert_eq!(view.state.read(cx).cursor(), "## You\n\n".len());
    });
    keys(cx, "ihello<esc>");
    assert_eq!(text(&view, cx), "## You\n\nhello");
}
