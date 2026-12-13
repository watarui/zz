//! タブの操作（キー・メニュー・パレットから送る Action と、Vim のタブのコマンド）。
//!
//! タブの並びの決まり（どこに開く・閉じたらどれを選ぶ）は `zz-core` の `app::tabs` のテストにある。
//! ここでは、Action とキーが選んでいるタブに届くこと・閉じる前の確認・ファイルを開く入口を確かめる。

use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    AnyWindowHandle, ExternalPaths, FileDropEvent, Pixels, Point, TestAppContext,
    VisualTestContext, point, px,
};

use super::{
    PaletteScope, act, empty_tabs, file, input, last_notice, notices_shown, open, open_path,
    open_with, pinned, press, primary, render, selected, selected_document_text, selected_path,
    session, set_clipboard, shown, tab_ids, untitled, wait_for_persist, with_vim,
};
use crate::actions::{
    CloseOtherTabs, CloseTab, CloseTabsToRight, CompareWithClipboard, CopyPath, NewTab, OpenFile,
    OpenLog, OpenRecent, OpenSettings, SelectTab1, SelectTab2, SelectTab5, TogglePin,
};
use crate::host::memory::MemoryHost;
use crate::test_support::{capture_log, keys, settle_frames};

// ---- 選ぶ ----

/// `Cmd-1`〜`Cmd-8`（Linux は Ctrl）はその番号のタブ、`Cmd-9` は最後のタブを選ぶ。ないタブの番号では変えない
#[gpui_kit::test]
fn number_shortcuts_select_tabs_by_their_position(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open(cx, &host, Some(empty_tabs(4, 4)));
    press(cx, &primary("1"));
    assert_eq!(selected(&workspace, cx), 1);
    press(cx, &primary("3"));
    assert_eq!(selected(&workspace, cx), 3);
    act(cx, SelectTab2);
    assert_eq!(selected(&workspace, cx), 2);
    act(cx, SelectTab5);
    assert_eq!(selected(&workspace, cx), 2);
    press(cx, &primary("9"));
    assert_eq!(selected(&workspace, cx), 4);
}

/// 次 / 前のタブ（`Ctrl-Tab` / `Ctrl-Shift-Tab`）は、端まで行くと反対の端へ回る
#[gpui_kit::test]
fn next_and_previous_tab_wrap_around_the_ends(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open(cx, &host, Some(empty_tabs(3, 3)));
    press(cx, "ctrl-tab");
    assert_eq!(selected(&workspace, cx), 1);
    press(cx, "ctrl-shift-tab");
    assert_eq!(selected(&workspace, cx), 3);
    press(cx, "ctrl-shift-tab");
    assert_eq!(selected(&workspace, cx), 2);
}

/// ラベルジャンプの途中にタブを替えて戻ったら、跳ぶ途中はやめてある（ラベルが残ったまま、次の 1 打で跳ばない）
#[gpui_kit::test]
fn switching_tabs_stops_a_label_jump(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let tabs = vec![untitled(1, "foo bar\nbaz bar\n"), untitled(2, "")];
    let (workspace, cx) = open_with(cx, &host, Some(session(tabs, 1)), with_vim());
    render(cx);
    let cursor = |cx: &mut VisualTestContext| {
        workspace.read_with(cx, |workspace, cx| {
            let summary = workspace
                .selected_document()
                .map_or_else(String::new, |view| view.read(cx).summary(cx));
            summary
                .split_whitespace()
                .find_map(|word| word.strip_prefix("cursor="))
                .unwrap_or_default()
                .to_string()
        })
    };
    // 画面が描けていて跳べる（「b」のラベルは s・d・f）
    keys(cx, "gsbd");
    assert_eq!(cursor(cx), "8");
    keys(cx, "gggsb");
    press(cx, "ctrl-tab");
    assert_eq!(selected(&workspace, cx), 2);
    press(cx, "ctrl-shift-tab");
    assert_eq!(selected(&workspace, cx), 1);
    render(cx);
    // 跳ぶ途中なら「w」は探す文字になり（「bw」はない）、カーソルは動かない
    keys(cx, "w");
    assert_eq!(cursor(cx), "4");
}

/// ウインドウのタイトルは、選んでいるタブの名前
#[gpui_kit::test]
fn the_window_title_follows_the_selected_tab(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", "alpha\n"));
    let (workspace, cx) = open(cx, &host, Some(session(vec![untitled(1, "abc")], 1)));
    render(cx);
    assert_eq!(cx.window_title().as_deref(), Some("abc — zz"));
    open_path(&workspace, cx, "/w/a.txt");
    render(cx);
    assert_eq!(cx.window_title().as_deref(), Some("a.txt — zz"));
    act(cx, SelectTab1);
    set_clipboard(cx, "abd");
    act(cx, CompareWithClipboard);
    render(cx);
    assert_eq!(cx.window_title().as_deref(), Some("Clipboard ↔ abc — zz"));
}

// ---- ピン留め ----

/// ピン留めしたタブはピン留めの並びの右端へ、外したタブはピン留めの並びのすぐ右へ移る（選んだまま）
#[gpui_kit::test]
fn pinning_and_unpinning_move_the_tab_to_the_edge_of_the_pinned_tabs(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let session = session(
        vec![
            pinned(untitled(1, "")),
            untitled(2, ""),
            untitled(3, ""),
            untitled(4, ""),
        ],
        4,
    );
    let (workspace, cx) = open(cx, &host, Some(session));
    act(cx, TogglePin);
    assert_eq!(tab_ids(&workspace, cx), [1, 4, 2, 3]);
    act(cx, SelectTab1);
    act(cx, TogglePin);
    assert_eq!(tab_ids(&workspace, cx), [4, 1, 2, 3]);
    assert_eq!(selected(&workspace, cx), 1);
}

// ---- まとめて閉じる ----

/// ほかのタブを閉じるとき、失うもののないタブはすぐ閉じ、中身のあるタブは 1 度だけまとめて確かめる
#[gpui_kit::test]
fn closing_other_tabs_asks_once_for_those_with_content(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let session = session(
        vec![
            untitled(1, ""),
            untitled(2, "memo"),
            untitled(3, "note"),
            untitled(4, ""),
        ],
        4,
    );
    let (workspace, cx) = open(cx, &host, Some(session));
    act(cx, CloseOtherTabs);
    assert_eq!(tab_ids(&workspace, cx), [2, 3, 4]);
    assert_eq!(
        cx.pending_prompt(),
        Some((
            "2 tabs have unsaved changes. Close them?".to_string(),
            "Unsaved changes and the contents of untitled tabs will be lost.".to_string()
        ))
    );
    cx.simulate_prompt_answer("Close");
    cx.run_until_parked();
    assert!(!cx.has_pending_prompt());
    assert_eq!(tab_ids(&workspace, cx), [4]);
}

#[gpui_kit::test]
fn cancelling_closing_other_tabs_keeps_those_with_content(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let session = session(
        vec![
            untitled(1, ""),
            untitled(2, "memo"),
            untitled(3, "note"),
            untitled(4, ""),
        ],
        4,
    );
    let (workspace, cx) = open(cx, &host, Some(session));
    act(cx, CloseOtherTabs);
    cx.simulate_prompt_answer("Cancel");
    cx.run_until_parked();
    assert_eq!(tab_ids(&workspace, cx), [2, 3, 4]);
    assert_eq!(selected(&workspace, cx), 4);
}

/// まとめて閉じるタブのうち中身のあるものが 1 つだけなら、そのタブの名前で確かめる（1 つのタブを閉じるときと同じ）
#[gpui_kit::test]
fn closing_others_with_one_tab_to_confirm_names_that_tab(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let session = session(
        vec![untitled(1, "memo"), untitled(2, ""), untitled(3, "")],
        3,
    );
    let (workspace, cx) = open(cx, &host, Some(session));
    act(cx, CloseOtherTabs);
    assert_eq!(
        cx.pending_prompt(),
        Some((
            "Close \"memo\"?".to_string(),
            "The contents of this untitled tab will be lost.".to_string()
        ))
    );
    cx.simulate_prompt_answer("Close");
    cx.run_until_parked();
    assert_eq!(tab_ids(&workspace, cx), [3]);
}

/// 閉じる前に尋ねたことは、失うタブの数と失うものの種類だけを `debug` の行に書き、答えも書く。
/// タブの名前（無題のタブの中身の始め）は書かない
#[gpui_kit::test]
fn the_close_prompt_logs_the_count_the_loss_and_the_answer(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let session = session(
        vec![
            untitled(1, "secret memo"),
            untitled(2, "secret note"),
            untitled(3, ""),
        ],
        3,
    );
    let (workspace, cx) = open(cx, &host, Some(session));
    let lines = capture_log(|| {
        act(cx, CloseOtherTabs);
        cx.simulate_prompt_answer("Cancel");
        cx.run_until_parked();
        act(cx, SelectTab1);
        act(cx, CloseTab);
        cx.simulate_prompt_answer("Close");
        cx.run_until_parked();
    });
    assert_eq!(tab_ids(&workspace, cx), [2, 3]);
    let texts: Vec<(log::Level, &str)> = lines
        .iter()
        .filter(|line| line.text.starts_with("tabs.close_"))
        .map(|line| (line.level, line.text.as_str()))
        .collect();
    assert_eq!(
        texts,
        [
            (log::Level::Debug, "tabs.close_asked count=2 loss=several"),
            (log::Level::Debug, "tabs.close_answered close=false"),
            (log::Level::Debug, "tabs.close_asked count=1 loss=untitled"),
            (log::Level::Debug, "tabs.close_answered close=true"),
        ]
    );
    // trace の行は利用者の文字を書いてよい（選んで読み込んだタブの本文が、読み終えた行に載る）
    assert!(
        lines
            .iter()
            .all(|line| line.level == log::Level::Trace || !line.text.contains("secret")),
        "{lines:#?}"
    );
}

#[gpui_kit::test]
fn closing_tabs_to_the_right_keeps_the_selected_tab_and_those_on_its_left(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open(cx, &host, Some(empty_tabs(4, 2)));
    act(cx, CloseTabsToRight);
    assert!(!cx.has_pending_prompt());
    assert_eq!(tab_ids(&workspace, cx), [1, 2]);
    assert_eq!(selected(&workspace, cx), 2);
}

/// 最後のタブを閉じると、ウインドウを閉じ、空のセッションを 1 度だけ書く（閉じたときに書き、ウインドウが
/// 消えるときにも同じ中身をもう 1 度書いていた）
#[gpui_kit::test]
fn closing_the_last_tab_closes_the_window_and_writes_an_empty_session_once(
    cx: &mut TestAppContext,
) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open(cx, &host, None);
    let before = host.sessions().len();
    // ウインドウが消えたら `Workspace` も消えるように、テストの持つ参照を手放す
    drop(workspace);
    act(cx, CloseTab);
    assert_eq!(cx.windows(), Vec::<AnyWindowHandle>::new());
    let written = host.sessions().split_off(before);
    assert_eq!(written.len(), 1, "{written:?}");
    assert_eq!(written[0].tabs, Vec::<u128>::new());
}

/// 大きいテキストに折り返しを入れるのを待っている間（知らせを描くまで）にタブを閉じても、待っている仕事はタブの
/// 画面をつかまない（閉じたタブの画面はすぐ捨てられ、あとのフレームで折り返しを入れることはない）
#[gpui_kit::test]
fn closing_a_tab_waiting_to_wrap_lets_its_view_go(cx: &mut TestAppContext) {
    let mut large = format!("{}\n", "word ".repeat(400));
    while large.len() <= zz_core::app::document::LARGE_TEXT_BYTES {
        large.push_str("line of text\n");
    }
    let host = Arc::new(MemoryHost::default().with_file("/w/large.txt", &large));
    let (workspace, cx) = open_with(cx, &host, None, with_vim());
    open_path(&workspace, cx, "/w/large.txt");
    let view = workspace.read_with(cx, |workspace, _| {
        workspace
            .selected_document()
            .expect("the large file is open")
            .downgrade()
    });
    keys(cx, ":set wrap<enter>");
    keys(cx, ":q<enter>");
    assert_eq!(selected_path(&workspace, cx), None);
    assert!(view.upgrade().is_none(), "閉じたタブの画面が残っている");
    settle_frames(cx);
}

// ---- パス ----

#[gpui_kit::test]
fn copy_path_puts_the_file_path_on_the_clipboard(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", "alpha\n"));
    let (workspace, cx) = open(cx, &host, None);
    open_path(&workspace, cx, "/w/a.txt");
    act(cx, CopyPath);
    let copied = cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(copied.as_deref(), Some("/w/a.txt"));
    assert_eq!(
        last_notice(&workspace, cx).as_deref(),
        Some("Copied path: /w/a.txt")
    );
}

#[gpui_kit::test]
fn copy_path_does_nothing_for_an_untitled_tab(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open(cx, &host, Some(session(vec![untitled(1, "memo")], 1)));
    act(cx, CopyPath);
    assert_eq!(cx.read_from_clipboard(), None);
    assert_eq!(notices_shown(&workspace, cx), Vec::<String>::new());
}

// ---- ファイルを開く ----

/// 「開く」はファイルをいくつでも選ばせ、選んだものをそれぞれ新しいタブで開く
#[gpui_kit::test]
fn open_file_asks_for_files_and_opens_each_in_a_tab(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", "alpha\n")
            .with_file("/w/b.txt", "beta\n"),
    );
    let (workspace, cx) = open(cx, &host, None);
    act(cx, OpenFile);
    let mut asked = None;
    cx.simulate_path_prompt_response(|options| {
        asked = Some((options.files, options.directories, options.multiple));
        Some(vec![PathBuf::from("/w/a.txt"), PathBuf::from("/w/b.txt")])
    });
    cx.run_until_parked();
    assert_eq!(asked, Some((true, false, true)));
    assert_eq!(tab_ids(&workspace, cx), [1, 2, 3]);
    assert_eq!(
        selected_path(&workspace, cx),
        Some(PathBuf::from("/w/b.txt"))
    );
}

#[gpui_kit::test]
fn cancelling_open_file_opens_nothing(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", "alpha\n"));
    let (workspace, cx) = open(cx, &host, None);
    act(cx, OpenFile);
    cx.simulate_path_prompt_response(|_| None);
    cx.run_until_parked();
    assert_eq!(tab_ids(&workspace, cx), [1]);
}

/// 開けないファイルは知らせて飛ばし、残りは開く
#[gpui_kit::test]
fn files_that_cannot_be_opened_are_reported_and_the_rest_open(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", "alpha\n"));
    let (workspace, cx) = open(cx, &host, None);
    act(cx, OpenFile);
    cx.simulate_path_prompt_response(|_| {
        Some(vec![
            PathBuf::from("/w/missing.txt"),
            PathBuf::from("/w/a.txt"),
        ])
    });
    cx.run_until_parked();
    // 開けなかったファイルも、読み終えるまで読み込み中のタブを出した（2 はそのタブが使った）
    assert_eq!(tab_ids(&workspace, cx), [1, 3]);
    assert_eq!(
        selected_path(&workspace, cx),
        Some(PathBuf::from("/w/a.txt"))
    );
    let notices_shown = notices_shown(&workspace, cx);
    assert!(
        notices_shown
            .iter()
            .any(|text| text.starts_with("Cannot open /w/missing.txt: ")),
        "{notices_shown:?}"
    );
}

/// ファイルを `position` に落とす（Finder などから落とすのと同じ）
fn drop_files(cx: &mut VisualTestContext, position: Point<Pixels>, paths: &[&str]) {
    cx.simulate_event(FileDropEvent::Entered {
        position,
        paths: ExternalPaths(paths.iter().map(PathBuf::from).collect()),
    });
    cx.simulate_event(FileDropEvent::Submit { position });
    cx.run_until_parked();
}

/// Finder などからファイルを落とすと、それぞれ新しいタブで開く
#[gpui_kit::test]
fn dropping_files_on_the_window_opens_each_in_a_tab(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", "alpha\n")
            .with_file("/w/b.txt", "beta\n"),
    );
    let (workspace, cx) = open(cx, &host, None);
    render(cx);
    drop_files(cx, point(px(400.), px(300.)), &["/w/a.txt", "/w/b.txt"]);
    assert_eq!(tab_ids(&workspace, cx), [1, 2, 3]);
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("beta\n")
    );
}

/// CSV の表の上に落としても開く（表の層は下のエディタへのマウスを遮るが、落としたファイルは通す）
#[gpui_kit::test]
fn dropping_files_on_a_table_opens_each_in_a_tab(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.csv", "a,b\nc,d\n")
            .with_file("/w/b.txt", "beta\n"),
    );
    let (workspace, cx) = open(cx, &host, None);
    open_path(&workspace, cx, "/w/a.csv");
    render(cx);
    let table = cx.update(|window, _| window.find("table-pane").bounds());
    drop_files(cx, table.center(), &["/w/b.txt"]);
    assert_eq!(tab_ids(&workspace, cx), [1, 2, 3]);
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("beta\n")
    );
}

/// 差分のタブの上に落としても開く
#[gpui_kit::test]
fn dropping_files_on_a_diff_tab_opens_each_in_a_tab(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/b.txt", "beta\n"));
    let (workspace, cx) = open(cx, &host, Some(session(vec![untitled(1, "abc")], 1)));
    set_clipboard(cx, "abd");
    act(cx, CompareWithClipboard);
    assert_eq!(tab_ids(&workspace, cx), [1, 2]);
    render(cx);
    drop_files(cx, point(px(400.), px(300.)), &["/w/b.txt"]);
    assert_eq!(tab_ids(&workspace, cx), [1, 2, 3]);
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("beta\n")
    );
}

/// メニューの「最近使ったファイル」から開く
#[gpui_kit::test]
fn a_recent_file_from_the_menu_opens_in_a_tab(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", "alpha\n"));
    let (workspace, cx) = open(cx, &host, None);
    act(
        cx,
        OpenRecent {
            path: PathBuf::from("/w/a.txt"),
        },
    );
    assert_eq!(
        selected_path(&workspace, cx),
        Some(PathBuf::from("/w/a.txt"))
    );
}

/// 設定ファイル・ログを開けないときは、理由を知らせる
#[gpui_kit::test]
fn settings_and_log_that_cannot_be_opened_are_reported(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open(cx, &host, None);
    act(cx, OpenSettings);
    assert_eq!(
        last_notice(&workspace, cx).as_deref(),
        Some("no settings file in tests")
    );
    // ログを書く場所はアプリを起動したときに決まるので、テストではない
    act(cx, OpenLog);
    assert_eq!(
        last_notice(&workspace, cx).as_deref(),
        Some("Logging is not available")
    );
    assert_eq!(tab_ids(&workspace, cx), [1]);
}

// ---- Vim のタブのコマンド ----

/// `:wa` は保存先のあるタブの変更をすべて保存する。無題のタブは保存先を尋ねないので除く
#[gpui_kit::test]
fn vim_write_all_saves_changed_files_but_not_untitled_tabs(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", "abc\n")
            .with_file("/w/b.txt", "def\n"),
    );
    let (workspace, cx) = open_with(
        cx,
        &host,
        Some(session(vec![untitled(1, "memo")], 1)),
        with_vim(),
    );
    open_path(&workspace, cx, "/w/a.txt");
    input(cx, "x");
    open_path(&workspace, cx, "/w/b.txt");
    input(cx, "x");
    press(cx, ":");
    input(cx, "wa");
    press(cx, "enter");
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(&b"bc\n"[..]));
    assert_eq!(host.bytes("/w/b.txt").as_deref(), Some(&b"ef\n"[..]));
    assert!(!cx.did_prompt_for_new_path());
}

/// `:qa` はピン留めしていないタブをすべて閉じる（中身のあるタブは確かめる）
#[gpui_kit::test]
fn vim_quit_all_closes_every_unpinned_tab(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let session = session(
        vec![
            pinned(untitled(1, "keep")),
            untitled(2, "memo"),
            untitled(3, ""),
        ],
        3,
    );
    let (workspace, cx) = open_with(cx, &host, Some(session), with_vim());
    press(cx, ":");
    input(cx, "qa");
    press(cx, "enter");
    assert!(cx.has_pending_prompt());
    cx.simulate_prompt_answer("Close");
    cx.run_until_parked();
    assert_eq!(tab_ids(&workspace, cx), [1]);
}

/// `:q!` `ZQ` は、保存していない変更（無題のタブの中身も）を捨てて、尋ねずにタブを閉じる。尋ねて「閉じる」と
/// 答えたときと同じく、セッションにも残らない。ディスクのファイルは変えない
#[gpui_kit::test]
fn vim_quit_with_a_bang_and_zq_close_without_asking(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", "abc\n"));
    let session = session(
        vec![file(1, "/w/a.txt"), untitled(2, "memo"), untitled(3, "")],
        1,
    );
    let (workspace, cx) = open_with(cx, &host, Some(session), with_vim());
    let lines = capture_log(|| {
        keys(cx, "x:q!<enter>");
        assert!(!cx.has_pending_prompt());
        assert_eq!(tab_ids(&workspace, cx), [2, 3]);
        act(cx, SelectTab1);
        keys(cx, "ZQ");
        assert!(!cx.has_pending_prompt());
        assert_eq!(tab_ids(&workspace, cx), [3]);
    });
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(&b"abc\n"[..]));
    let closing: Vec<&str> = lines
        .iter()
        .filter(|line| line.text.starts_with("tabs."))
        .map(|line| line.text.as_str())
        .filter(|text| text.contains("discarded") || text.contains("close_"))
        .collect();
    assert_eq!(
        closing,
        ["tabs.discarded count=1", "tabs.discarded count=1"]
    );
    wait_for_persist(cx);
    assert_eq!(
        host.sessions().last().map(|s| s.tabs.clone()),
        Some(vec![3])
    );
}

/// `:qa!` は、ピン留めしていないタブをすべて、尋ねずに閉じる。ピン留めしたタブは `:q!` でも閉じない（`:q` と同じ。
/// 閉じないので、捨てたともログに書かない）
#[gpui_kit::test]
fn vim_quit_all_with_a_bang_closes_every_unpinned_tab_without_asking(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let session = session(
        vec![
            pinned(untitled(1, "keep")),
            untitled(2, "memo"),
            untitled(3, ""),
        ],
        3,
    );
    let (workspace, cx) = open_with(cx, &host, Some(session), with_vim());
    act(cx, SelectTab1);
    let lines = capture_log(|| keys(cx, ":q!<enter>"));
    assert!(!cx.has_pending_prompt());
    assert_eq!(tab_ids(&workspace, cx), [1, 2, 3]);
    // 閉じなかったタブを、捨てたとログに書かない
    assert!(
        lines
            .iter()
            .all(|line| !line.text.starts_with("tabs.discarded")),
        "{lines:#?}"
    );
    keys(cx, ":qa!<enter>");
    assert!(!cx.has_pending_prompt());
    assert_eq!(tab_ids(&workspace, cx), [1]);
}

/// 変更のない `ZZ` は、ファイルが消えていないかを調べる仕事が届いてから閉じる（応答しないディスクでも画面は
/// 止まらず、タブは開いたまま）。待っている間に打ったら、閉じない（打った文字を失わない）
#[gpui_kit::test]
fn exit_waits_for_the_check_of_the_file_and_keeps_what_is_typed_meanwhile(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", "abc\n")
            .with_file("/w/b.txt", "def\n"),
    );
    let session = session(vec![file(1, "/w/a.txt"), file(2, "/w/b.txt")], 1);
    let (workspace, cx) = open_with(cx, &host, Some(session), with_vim());
    host.hold_lane("/w/a.txt");
    keys(cx, "ZZ");
    assert_eq!(tab_ids(&workspace, cx), [1, 2]);
    host.release_lane("/w/a.txt");
    cx.run_until_parked();
    assert_eq!(tab_ids(&workspace, cx), [2]);

    act(cx, SelectTab1);
    host.hold_lane("/w/b.txt");
    keys(cx, "ZZx");
    host.release_lane("/w/b.txt");
    cx.run_until_parked();
    assert_eq!(tab_ids(&workspace, cx), [2]);
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("ef\n")
    );
}

/// 読んだファイルがほかで消えていたら、変更のない `ZZ` `:x` は、ファイルを作り直さずにタブを閉じ、閉じたあとに
/// 選ばれたタブに知らせる（Neovim の E211 と同じ考え。名前は出さない）。ピン留めしたタブは閉じず、知らせもしない
#[gpui_kit::test]
fn exit_on_a_file_deleted_elsewhere_closes_without_creating_it(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", "abc\n")
            .with_file("/w/b.txt", "def\n")
            .with_file("/w/c.txt", "ghi\n"),
    );
    let session = session(
        vec![
            file(1, "/w/a.txt"),
            pinned(file(2, "/w/b.txt")),
            file(3, "/w/c.txt"),
        ],
        1,
    );
    let (workspace, cx) = open_with(cx, &host, Some(session), with_vim());
    let gone = "Closed without writing: the file was deleted elsewhere";
    // ピン留めしたタブが先
    assert_eq!(tab_ids(&workspace, cx), [2, 1, 3]);
    host.remove_file("/w/a.txt");
    keys(cx, "ZZ");
    assert!(!cx.has_pending_prompt());
    assert_eq!(tab_ids(&workspace, cx), [2, 3]);
    assert_eq!(host.bytes("/w/a.txt"), None, "作り直さない");
    assert_eq!(last_notice(&workspace, cx).as_deref(), Some(gone));
    // ピン留めしたタブは閉じないので、閉じたとも知らせない
    act(cx, SelectTab1);
    let shown_before = notices_shown(&workspace, cx).len();
    host.remove_file("/w/b.txt");
    keys(cx, "ZZ");
    assert_eq!(tab_ids(&workspace, cx), [2, 3]);
    assert_eq!(notices_shown(&workspace, cx).len(), shown_before);
    act(cx, SelectTab2);
    host.remove_file("/w/c.txt");
    keys(cx, ":x<enter>");
    assert!(!cx.has_pending_prompt());
    assert_eq!(tab_ids(&workspace, cx), [2]);
    assert_eq!(host.bytes("/w/c.txt"), None, "作り直さない");
    assert_eq!(last_notice(&workspace, cx).as_deref(), Some(gone));
}

/// 最後のタブの `:q!` は、尋ねずに閉じて、`:q` で「閉じる」と答えたときと同じく空のセッションを書いてウインドウを
/// 閉じる
#[gpui_kit::test]
fn vim_quit_with_a_bang_on_the_last_tab_closes_the_window(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", "abc\n"));
    let session = session(vec![file(1, "/w/a.txt")], 1);
    let (workspace, cx) = open_with(cx, &host, Some(session), with_vim());
    // ウインドウが消えたら `Workspace` も消える（セッションはそのときに書く）ように、テストの持つ参照を手放す
    drop(workspace);
    keys(cx, "x:q!<enter>");
    assert!(!cx.has_pending_prompt());
    assert_eq!(cx.windows(), Vec::<AnyWindowHandle>::new());
    let session = host.sessions().pop().expect("the session is written");
    assert_eq!(session.tabs, Vec::<u128>::new());
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(&b"abc\n"[..]));
}

/// `:e 名前` は今のファイルのフォルダから開く（基準のフォルダは `:sav` `:r` と同じ）
#[gpui_kit::test]
fn vim_edit_opens_a_file_relative_to_the_current_one(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", "alpha\n")
            .with_file("/w/b.txt", "beta\n"),
    );
    let (workspace, cx) = open_with(cx, &host, None, with_vim());
    open_path(&workspace, cx, "/w/a.txt");
    press(cx, ":");
    input(cx, "e b.txt");
    press(cx, "enter");
    assert_eq!(tab_ids(&workspace, cx), [1, 2, 3]);
    assert_eq!(
        selected_path(&workspace, cx),
        Some(PathBuf::from("/w/b.txt"))
    );
}

/// `:e ~/名前` の `~` は、外界（[`Host`](crate::host::Host)）のホームフォルダ（利用者の `$HOME` ではない）
#[gpui_kit::test]
fn vim_edit_expands_the_tilde_to_the_home_folder_of_the_host(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", "alpha\n")
            .with_file("/home/u/notes/b.txt", "beta\n")
            .with_home("/home/u"),
    );
    let (workspace, cx) = open_with(cx, &host, None, with_vim());
    open_path(&workspace, cx, "/w/a.txt");
    press(cx, ":");
    input(cx, "e ~/notes/b.txt");
    press(cx, "enter");
    assert_eq!(
        selected_path(&workspace, cx),
        Some(PathBuf::from("/home/u/notes/b.txt"))
    );
}

/// 無題のタブからの `:e 名前` は、`:sav` `:r` と同じくホームフォルダから開く
#[gpui_kit::test]
fn vim_edit_from_an_untitled_tab_opens_relative_to_the_home_folder(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/home/u/notes/b.txt", "beta\n")
            .with_home("/home/u"),
    );
    let (workspace, cx) = open_with(cx, &host, None, with_vim());
    press(cx, ":");
    input(cx, "e notes/b.txt");
    press(cx, "enter");
    assert_eq!(
        selected_path(&workspace, cx),
        Some(PathBuf::from("/home/u/notes/b.txt"))
    );
}

/// ファイルのフォルダが消えていたら、`:e 名前` はホームフォルダから開く
#[gpui_kit::test]
fn vim_edit_opens_relative_to_the_home_folder_when_the_folder_is_gone(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/sub/a.txt", "alpha\n")
            .with_file("/home/u/b.txt", "beta\n")
            .with_home("/home/u"),
    );
    let (workspace, cx) = open_with(cx, &host, None, with_vim());
    open_path(&workspace, cx, "/w/sub/a.txt");
    host.remove_file("/w/sub/a.txt");
    press(cx, ":");
    input(cx, "e b.txt");
    press(cx, "enter");
    assert_eq!(
        selected_path(&workspace, cx),
        Some(PathBuf::from("/home/u/b.txt"))
    );
}

/// ホームフォルダが決まっていなければ、無題のタブからの `:e 名前` は `/` から開く
#[gpui_kit::test]
fn vim_edit_from_an_untitled_tab_without_a_home_folder_opens_relative_to_the_root(
    cx: &mut TestAppContext,
) {
    let host = Arc::new(MemoryHost::default().with_file("/b.txt", "beta\n"));
    let (workspace, cx) = open_with(cx, &host, None, with_vim());
    press(cx, ":");
    input(cx, "e b.txt");
    press(cx, "enter");
    assert_eq!(selected_path(&workspace, cx), Some(PathBuf::from("/b.txt")));
}

/// `:b 番号` はその番号のタブを選び、`:ls` はファイルの検索（開いているタブの一覧）を開く
#[gpui_kit::test]
fn vim_buffer_commands_select_and_list_tabs(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open_with(cx, &host, Some(empty_tabs(3, 3)), with_vim());
    press(cx, ":");
    input(cx, "b 1");
    press(cx, "enter");
    assert_eq!(selected(&workspace, cx), 1);
    press(cx, ":");
    input(cx, "ls");
    press(cx, "enter");
    assert!(shown(&workspace, cx, |scope| matches!(
        scope,
        PaletteScope::Files
    )));
}

/// `:b#` と `Ctrl-^`（`Ctrl-6`）は前にいたタブへ戻る（行き来する）。選んでいるタブを閉じても戻る先は残り、
/// 戻る先のタブを閉じたら何もしない
#[gpui_kit::test]
fn vim_alternate_tab_goes_back_to_the_tab_you_came_from(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open_with(cx, &host, Some(empty_tabs(4, 4)), with_vim());
    let ex = |cx: &mut VisualTestContext, command: &str| {
        press(cx, ":");
        input(cx, command);
        press(cx, "enter");
    };
    ex(cx, "b 1");
    assert_eq!(selected(&workspace, cx), 1);
    ex(cx, "b#");
    assert_eq!(selected(&workspace, cx), 4);
    press(cx, "ctrl-6");
    assert_eq!(selected(&workspace, cx), 1);
    press(cx, "ctrl-6");
    assert_eq!(selected(&workspace, cx), 4);
    act(cx, CloseTab);
    assert_eq!(selected(&workspace, cx), 3);
    press(cx, "ctrl-6");
    assert_eq!(selected(&workspace, cx), 1);
    // 戻る先（3）を閉じた
    ex(cx, "b 3");
    ex(cx, "b 2");
    act(cx, CloseTabsToRight);
    assert_eq!(tab_ids(&workspace, cx), [1, 2]);
    press(cx, "ctrl-6");
    assert_eq!(selected(&workspace, cx), 2);
}

/// 新しいタブは、選んでいるタブのすぐ右に開いて選ぶ
#[gpui_kit::test]
fn a_new_tab_opens_right_after_the_selected_tab(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open(cx, &host, Some(empty_tabs(3, 1)));
    act(cx, NewTab);
    assert_eq!(tab_ids(&workspace, cx), [1, 4, 2, 3]);
    assert_eq!(selected(&workspace, cx), 4);
}

/// タブを開いた Event と、返った Effect の行（`tabs.handled`）は debug に書く。ログを捕まえる道具は、GPUI の
/// テストの中で流す仕事（Action を送って当てるまで）も、同じスレッドで捕まえる
#[gpui_kit::test]
fn opening_a_tab_writes_its_event_and_effects_at_debug(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (_, cx) = open(cx, &host, Some(empty_tabs(3, 1)));
    let lines = crate::test_support::capture_log(|| act(cx, NewTab));
    let handled: Vec<_> = lines
        .iter()
        .filter(|line| line.text.starts_with("tabs.handled "))
        .collect();
    assert_eq!(handled.len(), 1, "{lines:#?}");
    assert_eq!(handled[0].level, log::Level::Debug);
    assert_eq!(
        handled[0].text,
        "tabs.handled Open(TabId(4)) -> [Show(TabId(4))]"
    );
}

/// Vim の検索の強調表示はタブごと。ほかのタブへ持ち込まず、戻れば残っている。`:noh` はそのタブだけ消す
#[gpui_kit::test]
fn match_marks_belong_to_their_own_tab(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let tabs = session(vec![untitled(1, "foo foo"), untitled(2, "foo foo")], 1);
    let (workspace, cx) = open_with(cx, &host, Some(tabs), with_vim());
    let marks = |cx: &mut gpui_kit::VisualTestContext| {
        render(cx);
        workspace.read_with(cx, |workspace, cx| {
            workspace
                .selected_document()
                .map(|view| view.read(cx).match_mark_ranges(cx))
        })
    };
    crate::test_support::keys(cx, "/foo<enter>");
    assert_eq!(marks(cx), Some(vec![0..3, 4..7]));
    act(cx, SelectTab2);
    assert_eq!(marks(cx), Some(vec![]), "探していないタブには出さない");
    act(cx, SelectTab1);
    assert_eq!(marks(cx), Some(vec![0..3, 4..7]), "戻れば残っている");
    press(cx, ":");
    input(cx, "noh");
    press(cx, "enter");
    assert_eq!(marks(cx), Some(vec![]));
}

/// キーガイド: 続きのキーを待ったままほかのタブへ移って戻ったら、間を数え直す
/// （描かれていない間に切れたタイマーで、戻ったとたんに帯を出さない）
#[gpui_kit::test]
fn returning_to_a_tab_restarts_the_pause_of_the_key_guide(cx: &mut TestAppContext) {
    use zz_core::vim::KEY_GUIDE_DELAY;
    let host = Arc::new(MemoryHost::default());
    let tabs = session(vec![untitled(1, "abc"), untitled(2, "def")], 1);
    let (workspace, cx) = open_with(cx, &host, Some(tabs), with_vim());
    let band = |cx: &mut gpui_kit::VisualTestContext| {
        use gpui_kit::test::TestWindowExt as _;
        render(cx);
        cx.update(|window, _| window.try_find("key-guide").is_some())
    };
    let wait = |cx: &mut gpui_kit::VisualTestContext, time| {
        cx.executor().advance_clock(time);
        cx.run_until_parked();
    };
    crate::test_support::keys(cx, "g");
    assert!(!band(cx));
    // 間が空く前に移り、移った先で間が過ぎる
    wait(cx, KEY_GUIDE_DELAY / 2);
    act(cx, SelectTab2);
    wait(cx, KEY_GUIDE_DELAY);
    assert!(!band(cx), "移った先のタブには待ちがない");
    act(cx, SelectTab1);
    assert_eq!(selected(&workspace, cx), 1);
    assert!(!band(cx), "戻ったとたんには出さない");
    wait(cx, KEY_GUIDE_DELAY * 9 / 10);
    assert!(!band(cx), "戻ってから数え直す");
    wait(cx, KEY_GUIDE_DELAY / 5);
    assert!(band(cx), "打ちかけのキーは残っているので、間が空けば出る");
}
