//! AI とのチャット: タブのテキストの全体を送る・待っている間の知らせ・返事を末尾に足す・断るとき。
//!
//! コマンドは記憶だけの外界が受け、結果はテストが渡す。

use std::sync::Arc;

use gpui_kit::base::input::Undo;
use gpui_kit::{
    AppContext as _, Entity, EntityInputHandler as _, Focusable as _, TestAppContext,
    VisualTestContext,
};
use zz_core::vim::ModeKind;

use super::super::DocumentView;
use super::{TABLE, ask_ai, colored, keys, open_in, selected, show, table, text, text_cursor};
use crate::actions::{SelectNextOccurrence, SendChat, ShowFind, StopChat, ToggleReadOnly};
use crate::host::memory::MemoryHost;
use crate::test_support::{act, render, summary};

const QUESTION: &str = "## You\n\nhello\n";
const REPLIED: &str = "## You\n\nhello\n\n## AI\n\nhi!\n\n## You\n\n";

/// ステータスバーのモード表示の右に出ている文
fn status(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> String {
    view.read_with(cx, DocumentView::status)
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

// MARK: 書き始めの行へマウスで戻る

/// 本文の `offset` の所を押す
fn click_at(view: &Entity<DocumentView>, cx: &mut VisualTestContext, offset: usize) {
    render(cx);
    let point = view.read_with(cx, |view, cx| {
        view.state
            .read(cx)
            .range_to_bounds(&(offset..offset))
            .expect("the line is laid out")
            .center()
    });
    cx.simulate_click(point, gpui_kit::Modifiers::none());
    cx.run_until_parked();
}

/// 新しいチャットの書き始めの行（見出しの下の、改行で終わるテキストの後ろの空の行）から離れても、押せば戻れる。
/// ほかのテキストの後ろの空の行のように、上の行へ置き直さない
#[gpui_kit::test]
fn a_click_returns_to_the_line_to_write_in_a_new_chat(cx: &mut TestAppContext) {
    const NEW: &str = "## You\n\n";
    let host: Arc<dyn crate::host::Host> = Arc::new(MemoryHost::default());
    let (view, cx) = show(
        cx,
        zz_core::config::AppConfig::default(),
        |config, window, cx| DocumentView::chat(config, host, window, cx),
    );
    keys(cx, "gg");
    assert_eq!(text_cursor(&view, cx), 0);
    click_at(&view, cx, NEW.len());
    assert_eq!(text_cursor(&view, cx), NEW.len(), "{}", summary(&view, cx));
    assert_eq!(vim_mode(&view, cx), ModeKind::Normal);
    keys(cx, "ihello<esc>");
    assert_eq!(text(&view, cx), "## You\n\nhello");
}

/// 返事を足したあとの、次の発言を書く行も同じ（チャットを始めるタブでなく、ファイルのタブでも）
#[gpui_kit::test]
fn a_click_returns_to_the_line_for_the_next_turn_after_a_reply(cx: &mut TestAppContext) {
    let (host, view, cx) = send(cx, QUESTION, |_| {});
    reply(&host, cx);
    assert_eq!(text(&view, cx), REPLIED);
    keys(cx, "gg");
    click_at(&view, cx, REPLIED.len());
    assert_eq!(
        text_cursor(&view, cx),
        REPLIED.len(),
        "{}",
        summary(&view, cx)
    );
    keys(cx, "imore<esc>");
    assert_eq!(text(&view, cx), format!("{REPLIED}more"));
}

// MARK: 返事が届いたときに、利用者がしていることを邪魔しない

/// `text` のファイルを開いて送る（返事はまだ）
fn send<'a>(
    cx: &'a mut TestAppContext,
    text: &str,
    configure: impl FnOnce(&mut zz_core::config::AppConfig),
) -> (
    Arc<MemoryHost>,
    Entity<DocumentView>,
    &'a mut VisualTestContext,
) {
    let host = Arc::new(MemoryHost::default().with_file("/w/chat.md", text));
    let (view, cx) = open_in(cx, &host, "/w/chat.md", |config| {
        colored(config);
        configure(config);
    });
    act(cx, SendChat);
    (host, view, cx)
}

/// 返事 `hi!` が届く
fn reply(host: &MemoryHost, cx: &mut VisualTestContext) {
    assert!(host.finish_command(0, Ok("hi!".to_string())));
    cx.run_until_parked();
}

/// `text` の末尾に足される返事
fn replied(text: &str) -> String {
    format!("{text}\n## AI\n\nhi!\n\n## You\n\n")
}

fn vim_mode(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> ModeKind {
    view.read_with(cx, |view, _| view.vim.mode())
}

/// 日本語入力の変換を始める（未確定の文字 `text` を置く）
fn compose(view: &Entity<DocumentView>, cx: &mut VisualTestContext, text: &str) {
    let state = view.read_with(cx, |view, _| view.state.clone());
    cx.update(|window, cx| {
        state.update(cx, |state, cx| {
            state.replace_and_mark_text_in_range(None, text, None, window, cx);
        });
    });
    cx.run_until_parked();
    assert!(state.read_with(cx, |state, _| state.is_composing()));
}

/// 変換を確定する（未確定の文字が `text` になる）
fn commit(view: &Entity<DocumentView>, cx: &mut VisualTestContext, text: &str) {
    let state = view.read_with(cx, |view, _| view.state.clone());
    cx.update(|window, cx| {
        state.update(cx, |state, cx| {
            state.replace_text_in_range(None, text, window, cx);
        });
    });
    cx.run_until_parked();
}

/// 検索バーの欄で打っている間に返事が届いても、フォーカスは欄に残り、続けて打った字は欄に入る
/// （本文に Normal モードのコマンドとして当たらない）
#[gpui_kit::test]
fn reply_leaves_the_focus_in_the_find_field(cx: &mut TestAppContext) {
    let (host, view, cx) = send(cx, QUESTION, |_| {});
    act(cx, ShowFind);
    keys(cx, "he");
    reply(&host, cx);
    assert_eq!(text(&view, cx), REPLIED);
    let field = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| view.read(cx).find.pattern_field(window, cx))
    };
    assert_eq!(field(cx), ("he".to_string(), true));
    keys(cx, "lx");
    assert_eq!(field(cx), ("helx".to_string(), true));
    assert_eq!(text(&view, cx), REPLIED, "{}", summary(&view, cx));
}

/// `:` のコマンドラインを打っている途中に返事が届いても、打ちかけは残り、続きを打てる
#[gpui_kit::test]
fn reply_keeps_the_command_line_being_typed(cx: &mut TestAppContext) {
    let (host, view, cx) = send(cx, QUESTION, |_| {});
    keys(cx, "jj:s/hel");
    reply(&host, cx);
    assert_eq!(vim_mode(&view, cx), ModeKind::Command);
    keys(cx, "lo/bye<enter>");
    assert_eq!(
        text(&view, cx),
        REPLIED.replace("hello", "bye"),
        "{}",
        summary(&view, cx)
    );
}

/// オペレータのあとの移動を待っている間（`d` のあと）に返事が届いても、待ちは残る
#[gpui_kit::test]
fn reply_keeps_a_pending_operator(cx: &mut TestAppContext) {
    let (host, view, cx) = send(cx, "hello world\n", |_| {});
    keys(cx, "d");
    reply(&host, cx);
    keys(cx, "w");
    assert_eq!(
        text(&view, cx),
        replied("world\n"),
        "{}",
        summary(&view, cx)
    );
    assert_eq!(text_cursor(&view, cx), 0);
}

/// Visual モードで選んでいる間に返事が届いても、Visual モードと選択は残る
#[gpui_kit::test]
fn reply_keeps_visual_mode_and_its_selection(cx: &mut TestAppContext) {
    let (host, view, cx) = send(cx, "hello world\n", |_| {});
    keys(cx, "wve");
    let selection = selected(&view, cx);
    reply(&host, cx);
    assert_eq!(vim_mode(&view, cx), ModeKind::Visual);
    assert_eq!(selected(&view, cx), selection, "{}", summary(&view, cx));
    keys(cx, "d");
    assert_eq!(
        text(&view, cx),
        replied("hello \n"),
        "{}",
        summary(&view, cx)
    );
}

/// Insert モードで打っている間に返事が届いても、Insert モードのまま、打っている所に続きが入る
#[gpui_kit::test]
fn reply_keeps_insert_mode_and_the_typing_position(cx: &mut TestAppContext) {
    let (host, view, cx) = send(cx, "hello world\n", |_| {});
    keys(cx, "wibig ");
    reply(&host, cx);
    assert_eq!(vim_mode(&view, cx), ModeKind::Insert);
    let on_editor = cx.update(|window, cx| {
        let view = view.read(cx);
        view.state.read(cx).focus_handle(cx).is_focused(window)
    });
    assert!(on_editor);
    keys(cx, "blue ");
    assert_eq!(
        text(&view, cx),
        replied("hello big blue world\n"),
        "{}",
        summary(&view, cx)
    );
}

/// 送ってからカーソルを動かしただけ（テキストは同じ）でも、カーソルは動かさない
#[gpui_kit::test]
fn reply_does_not_move_a_cursor_moved_while_waiting(cx: &mut TestAppContext) {
    let (host, view, cx) = send(cx, "hello world\n", |_| {});
    keys(cx, "w");
    reply(&host, cx);
    assert_eq!(text_cursor(&view, cx), 6, "{}", summary(&view, cx));
}

// MARK: 日本語入力の変換中

/// 変換中（未確定の文字がある間）に返事が届いたら、変換が終わるまで持っておき、終わってから末尾に足す
/// （未確定の文字を返事で置き換えない）。持っている間は、待ちの知らせを出したまま
#[gpui_kit::test]
fn reply_waits_for_the_composition_to_end(cx: &mut TestAppContext) {
    let (host, view, cx) = send(cx, "hello\n", |_| {});
    keys(cx, "i");
    compose(&view, cx, "あ");
    reply(&host, cx);
    assert_eq!(text(&view, cx), "あhello\n", "{}", summary(&view, cx));
    assert_eq!(status(&view, cx), "Asking AI…");

    commit(&view, cx, "亜");
    assert_eq!(
        text(&view, cx),
        replied("亜hello\n"),
        "{}",
        summary(&view, cx)
    );
    assert_eq!(status(&view, cx), "");
    assert_eq!(vim_mode(&view, cx), ModeKind::Insert);
    keys(cx, "x");
    assert_eq!(text(&view, cx), replied("亜xhello\n"));
}

/// 変換中に届いた返事を持っている間に止めたら、返事は捨てる
#[gpui_kit::test]
fn stopping_drops_the_reply_held_during_a_composition(cx: &mut TestAppContext) {
    let (host, view, cx) = send(cx, "hello\n", |_| {});
    keys(cx, "i");
    compose(&view, cx, "あ");
    reply(&host, cx);
    act(cx, StopChat);
    assert_eq!(status(&view, cx), "AI: Stopped waiting for the reply");
    commit(&view, cx, "亜");
    assert_eq!(text(&view, cx), "亜hello\n");
}

// MARK: 画面と選択を動かさない

/// 200 行
fn many_lines() -> String {
    let lines: Vec<_> = (1..=200).map(|number| format!("l{number}")).collect();
    lines.join("\n") + "\n"
}

/// 待っている間に編集していたら、返事が届いても画面のスクロールは動かない
#[gpui_kit::test]
fn reply_does_not_scroll_the_text_being_edited(cx: &mut TestAppContext) {
    let (host, view, cx) = send(cx, &many_lines(), |_| {});
    // カーソルの行を画面の下の端に置く（末尾へ行って戻ると、上の端に来てしまう位置）
    keys(cx, "50Gzbix<esc>");
    let scroll = |cx: &mut VisualTestContext| {
        render(cx);
        view.read_with(cx, |view, cx| view.state.read(cx).scroll_offset())
    };
    let (before, cursor) = (scroll(cx), text_cursor(&view, cx));
    assert!(before.y < gpui_kit::px(0.), "{before:?}");
    reply(&host, cx);
    assert!(text(&view, cx).ends_with("## You\n\n"));
    assert_eq!(text_cursor(&view, cx), cursor);
    assert_eq!(scroll(cx), before, "{}", summary(&view, cx));
}

/// 待っている間に「次の同じ語を選ぶ」で選択を足していたら、返事が届いても選択は 1 つにならない
#[gpui_kit::test]
fn reply_keeps_the_added_selections(cx: &mut TestAppContext) {
    let (host, view, cx) = send(cx, "foo bar foo baz foo\n", |config| {
        config.keymap = zz_core::config::Keymap::Plain;
    });
    act(cx, SelectNextOccurrence);
    act(cx, SelectNextOccurrence);
    act(cx, SelectNextOccurrence);
    reply(&host, cx);
    keys(cx, "qux");
    assert_eq!(
        text(&view, cx),
        replied("qux bar qux baz qux\n"),
        "{}",
        summary(&view, cx)
    );
}

/// 待っている間に矩形選択（Visual ブロック）をしていたら、返事が届いても行ごとの選択は残る
#[gpui_kit::test]
fn reply_keeps_a_block_selection(cx: &mut TestAppContext) {
    let (host, view, cx) = send(cx, "abc\nabc\nabc\n", |_| {});
    keys(cx, "<c-v>jj");
    reply(&host, cx);
    keys(cx, "d");
    assert_eq!(
        text(&view, cx),
        replied("bc\nbc\nbc\n"),
        "{}",
        summary(&view, cx)
    );
}

/// 待っている間に編集してから、カーソルの見えない所までスクロールして読んでいても、返事が届いて画面は動かない
#[gpui_kit::test]
fn reply_does_not_scroll_back_to_the_cursor(cx: &mut TestAppContext) {
    let (host, view, cx) = send(cx, &many_lines(), |config| {
        config.keymap = zz_core::config::Keymap::Plain;
    });
    keys(cx, "x");
    render(cx);
    view.update(cx, |view, cx| view.scroll_lines(100, cx));
    let scroll = |cx: &mut VisualTestContext| {
        render(cx);
        view.read_with(cx, |view, cx| view.state.read(cx).scroll_offset())
    };
    let before = scroll(cx);
    assert!(before.y < gpui_kit::px(0.), "{before:?}");
    reply(&host, cx);
    assert!(text(&view, cx).ends_with("## You\n\n"));
    assert_eq!(text_cursor(&view, cx), 1);
    assert_eq!(scroll(cx), before);
}

/// 後ろ向きに選んでいた（動く側の端が前にある）選択は、返事が届いても向きが残る（続けて伸ばせる）
#[gpui_kit::test]
fn reply_keeps_the_direction_of_the_selection(cx: &mut TestAppContext) {
    let (host, view, cx) = send(cx, "hello world\n", |config| {
        config.keymap = zz_core::config::Keymap::Plain;
    });
    keys(cx, "<right><right><right><s-left>");
    assert_eq!(selected(&view, cx), 2..3);
    reply(&host, cx);
    keys(cx, "<s-left>");
    assert_eq!(selected(&view, cx), 1..3, "{}", summary(&view, cx));
}

// MARK: チャットを始めたタブの Enter

/// 新しいチャットのタブ（`configure` した設定で）
fn new_chat(
    cx: &mut TestAppContext,
    configure: impl FnOnce(&mut zz_core::config::AppConfig),
) -> (
    Arc<MemoryHost>,
    Entity<DocumentView>,
    &mut VisualTestContext,
) {
    let host = Arc::new(MemoryHost::default());
    let memory: Arc<dyn crate::host::Host> = host.clone();
    let mut config = zz_core::config::AppConfig::default();
    configure(&mut config);
    let (view, cx) = show(cx, config, |config, window, cx| {
        DocumentView::chat(config, memory, window, cx)
    });
    (host, view, cx)
}

/// Vim: Insert モードの Enter で送り（テキストもモードも変えない）、Shift-Enter で改行する（リストの項目なら
/// 続ける）。待っている間の Enter は `:chat` と同じく断る。Normal モードの Enter は Vim のキー（下の行へ）のまま
#[gpui_kit::test]
fn enter_in_insert_mode_sends_a_new_chat(cx: &mut TestAppContext) {
    const WRITTEN: &str = "## You\n\nhello\n- a\n- b";
    let (host, view, cx) = new_chat(cx, |_| {});
    keys(cx, "ihello<s-enter>- a<s-enter>b");
    assert_eq!(text(&view, cx), WRITTEN, "{}", summary(&view, cx));
    assert_eq!(host.commands(), Vec::<String>::new());

    keys(cx, "<enter>");
    assert_eq!(host.commands().len(), 1);
    let prompt = host.command_input(0).unwrap_or_default();
    assert!(prompt.contains(WRITTEN), "{prompt}");
    assert_eq!(text(&view, cx), WRITTEN);
    assert_eq!(vim_mode(&view, cx), ModeKind::Insert);
    keys(cx, "<enter>");
    assert_eq!(host.commands().len(), 1);
    let status = status(&view, cx);
    assert!(
        status.contains("AI: Still waiting for the reply"),
        "{status}"
    );
    reply(&host, cx);
    assert_eq!(text(&view, cx), replied(&format!("{WRITTEN}\n")));

    keys(cx, "<esc>gg<enter>");
    assert_eq!(host.commands().len(), 1);
    assert_eq!(text_cursor(&view, cx), "## You\n".len());
}

/// 書く前（見出しの下が空）の Enter は送らず、改行もしない
#[gpui_kit::test]
fn enter_before_writing_sends_nothing(cx: &mut TestAppContext) {
    let (host, view, cx) = new_chat(cx, |_| {});
    keys(cx, "i<enter>");
    assert_eq!(text(&view, cx), "## You\n\n");
    assert_eq!(status(&view, cx), "AI: Nothing to send");
    assert_eq!(host.commands(), Vec::<String>::new());
}

/// Vim を使わないとき: Enter で送り、Shift-Enter で改行する（リストの項目なら続ける）
#[gpui_kit::test]
fn without_vim_enter_sends_and_shift_enter_breaks_the_line(cx: &mut TestAppContext) {
    const WRITTEN: &str = "## You\n\nhello\n- a\n- b";
    let (host, view, cx) = new_chat(cx, |config| {
        config.keymap = zz_core::config::Keymap::Plain;
    });
    keys(cx, "hello<s-enter>- a<s-enter>b");
    assert_eq!(text(&view, cx), WRITTEN, "{}", summary(&view, cx));
    assert_eq!(host.commands(), Vec::<String>::new());
    keys(cx, "<enter>");
    assert_eq!(host.commands().len(), 1);
    assert_eq!(text(&view, cx), WRITTEN);
}

/// 日本語入力の確定の Enter では送らない（変換中に届いた Enter は何もしない）。確定してからの Enter で送る
#[gpui_kit::test]
fn the_enter_that_commits_japanese_input_does_not_send(cx: &mut TestAppContext) {
    let (host, view, cx) = new_chat(cx, |_| {});
    keys(cx, "i");
    compose(&view, cx, "にほんご");
    keys(cx, "<enter>");
    assert_eq!(host.commands(), Vec::<String>::new());
    commit(&view, cx, "日本語");
    assert_eq!(
        text(&view, cx),
        "## You\n\n日本語",
        "{}",
        summary(&view, cx)
    );
    keys(cx, "<enter>");
    assert_eq!(host.commands().len(), 1);
    assert_eq!(text(&view, cx), "## You\n\n日本語");
}

/// チャットを始めたタブでなければ（ファイルのタブ）、Insert モードの Enter は改行のまま
#[gpui_kit::test]
fn enter_in_a_file_tab_breaks_the_line(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/chat.md", QUESTION));
    let (view, cx) = open_in(cx, &host, "/w/chat.md", colored);
    keys(cx, "GA!<enter>more<esc>");
    assert_eq!(text(&view, cx), "## You\n\nhello!\nmore\n");
    assert_eq!(host.commands(), Vec::<String>::new());
}

/// チャットを始めたタブでも、検索バーと AI に頼むバーの欄の Enter はそれぞれのもの（チャットを送らない）
#[gpui_kit::test]
fn enter_in_the_bars_of_a_chat_tab_does_not_send_the_chat(cx: &mut TestAppContext) {
    let (host, view, cx) = new_chat(cx, |_| {});
    keys(cx, "ihello<esc>");
    act(cx, ShowFind);
    keys(cx, "hel<enter>");
    assert_eq!(host.commands(), Vec::<String>::new());
    ask_ai(cx, "translate");
    assert_eq!(host.commands().len(), 1);
    let prompt = host.command_input(0).unwrap_or_default();
    assert!(
        prompt.contains("translate") && !prompt.contains("<conversation>"),
        "{prompt}"
    );
    assert_eq!(text(&view, cx), "## You\n\nhello");
}
