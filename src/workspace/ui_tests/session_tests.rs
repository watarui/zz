//! セッションの書き出し（タブが変わった少しあとに書く・保存していない本文・本文を写さずに渡す・書けないときの知らせ）。

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::{Entity, EntityInputHandler as _, TestAppContext, VisualTestContext};
use zz_core::app::document::DocumentEvent;

use super::{
    AFTER_PERSIST, act, file, input, notices_shown, open, open_path, open_with, press, primary,
    select_last_tab, select_tab, selected_document_text, selected_path, session, untitled,
    wait_for_persist, with_vim, without_vim,
};
use crate::actions::{NewTab, ToggleHighlight, TogglePreview};
use crate::host::memory::{MemoryHost, PersistedSession};
use crate::host::{Session, SessionText};
use crate::text_tab::testing::selected_tab;
use crate::workspace::Workspace;

#[gpui_kit::test]
fn session_is_written_shortly_after_tabs_change(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open(cx, &host, None);
    act(cx, NewTab);
    act(cx, NewTab);
    cx.executor().advance_clock(AFTER_PERSIST);
    cx.run_until_parked();
    // 続けて変わったぶんは、まとめて 1 回書く
    assert_eq!(
        host.sessions().last(),
        Some(&PersistedSession {
            tabs: vec![1, 2, 3],
            selected: Some(3),
        })
    );
    let count = host.sessions().len();
    select_tab(&workspace, cx, 1);
    cx.executor().advance_clock(AFTER_PERSIST);
    cx.run_until_parked();
    assert_eq!(host.sessions().len(), count + 1);
    assert_eq!(
        host.sessions().last().and_then(|session| session.selected),
        Some(1)
    );
}

/// 前回の書き出しが遅かったら（大きい本文）、次の書き出しまで、かかった時間の 10 倍待つ
#[gpui_kit::test]
fn session_waits_longer_after_a_slow_write(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open(cx, &host, None);
    wait_for_persist(cx);
    let count = host.sessions().len();
    workspace.read_with(cx, |workspace, _| {
        workspace
            .session_persister
            .set_last_took(Duration::from_secs(1));
    });
    act(cx, NewTab);
    cx.executor().advance_clock(AFTER_PERSIST);
    cx.run_until_parked();
    assert_eq!(host.sessions().len(), count, "0.5 秒では書かない");
    // 書き出しを予約してから 10 秒（0.6 秒はもう進めた）
    cx.executor().advance_clock(Duration::from_millis(9_400));
    cx.run_until_parked();
    assert_eq!(host.sessions().len(), count + 1, "10 秒たったら書く");
}

/// 保存していないファイルの本文はセッションに書き出され、そのセッションから戻すと同じ本文で開く
/// （ディスクのファイルは古いまま）。カーソルを動かしただけでは書き出さない
#[gpui_kit::test]
fn unsaved_text_is_written_to_the_session_and_restored(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", "alpha\n"));
    let session = {
        let (workspace, cx) = open_with(
            cx,
            &host,
            Some(session(vec![file(1, "/w/a.txt")], 1)),
            without_vim(),
        );
        wait_for_persist(cx);
        let written = host.sessions().len();
        press(cx, "right");
        wait_for_persist(cx);
        assert_eq!(host.sessions().len(), written, "カーソルだけで書き出した");
        input(cx, "X");
        wait_for_persist(cx);
        assert_eq!(
            selected_document_text(&workspace, cx).as_deref(),
            Some("aXlpha\n")
        );
        host.last_session().expect("the session is written")
    };
    let texts: Vec<Option<SessionText>> = session.tabs.iter().map(|tab| tab.text.clone()).collect();
    assert_eq!(texts, [Some(SessionText::from("aXlpha\n"))]);
    assert_eq!(session.tabs[0].cursor, 2);
    let (workspace, cx) = open_with(cx, &host, Some(session), without_vim());
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("aXlpha\n")
    );
    assert_eq!(
        selected_path(&workspace, cx),
        Some(PathBuf::from("/w/a.txt"))
    );
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(&b"alpha\n"[..]));
    // 本文はセッションにあるので、タブを開くためには最初に開いたときの 1 回しか読まない。もう 1 回は、保存していない
    // 変更のある戻したタブで、変更箇所の印が比べる相手（保存済みの中身）を読んだもの
    assert_eq!(host.loads(Path::new("/w/a.txt")), 2);
}

/// 選んでいるテキストのタブをプレビューで見せているか
fn previews(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> bool {
    workspace.read_with(cx, |workspace, cx| {
        workspace
            .selected_text_tab()
            .is_some_and(|tab| tab.read(cx).shows_preview())
    })
}

/// Markdown のタブをプレビューで見せていれば、セッションから戻してもプレビューで開く
#[gpui_kit::test]
fn a_previewed_markdown_tab_is_restored_as_a_preview(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.md", "# A\n"));
    let session = {
        let (workspace, cx) = open_with(cx, &host, None, without_vim());
        open_path(&workspace, cx, "/w/a.md");
        act(cx, TogglePreview);
        assert!(previews(&workspace, cx));
        wait_for_persist(cx);
        host.last_session().expect("the session is written")
    };
    let (workspace, cx) = open_with(cx, &host, Some(session), without_vim());
    assert!(previews(&workspace, cx));
}

/// プレビューで見せていた Markdown のタブを選ばずに（裏のタブのまま）セッションを書いても、戻してからそのタブを
/// 選ぶとプレビューで開く
#[gpui_kit::test]
fn a_previewed_markdown_tab_in_the_background_is_restored_as_a_preview(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.md", "# A\n")
            .with_file("/w/b.txt", "b\n"),
    );
    let session = {
        let (workspace, cx) = open_with(cx, &host, None, without_vim());
        open_path(&workspace, cx, "/w/a.md");
        act(cx, TogglePreview);
        assert!(previews(&workspace, cx));
        open_path(&workspace, cx, "/w/b.txt");
        assert_eq!(
            selected_path(&workspace, cx),
            Some(PathBuf::from("/w/b.txt"))
        );
        wait_for_persist(cx);
        host.last_session().expect("the session is written")
    };
    let (workspace, cx) = open_with(cx, &host, Some(session), without_vim());
    assert_eq!(
        selected_path(&workspace, cx),
        Some(PathBuf::from("/w/b.txt"))
    );
    assert!(!previews(&workspace, cx));
    // 1 つ目は、窓を開いたときの無題のタブ
    select_tab(&workspace, cx, 2);
    assert_eq!(
        selected_path(&workspace, cx),
        Some(PathBuf::from("/w/a.md"))
    );
    assert!(previews(&workspace, cx));
}

/// Excel 型の CSV（行は CRLF・セルの中は LF）を開いてから言語をプレーンテキストに変え、保存していない変更の
/// あるままセッションから戻しても、セルの中の改行は読み込んだときのまま LF で保存する（改行の見分けは読み込んだ
/// ときの言語の区切り文字でして、あとで言語を変えても判定し直さない。セッションをまたいでも同じ）
#[gpui_kit::test]
fn an_excel_style_csv_turned_into_plain_text_keeps_its_line_endings_after_a_restore(
    cx: &mut TestAppContext,
) {
    let on_disk = b"a,\"x\ny\"\r\nb,c\r\n";
    let host = Arc::new(MemoryHost::default().with_bytes("/w/a.csv", on_disk));
    let session = {
        let (workspace, cx) = open_with(cx, &host, None, without_vim());
        open_path(&workspace, cx, "/w/a.csv");
        let plain = crate::languages::current().plain();
        let tab = selected_tab(&workspace, cx);
        cx.update(|window, cx| {
            tab.update(cx, |tab, cx| {
                tab.send_document(DocumentEvent::SetLanguage(plain), window, cx);
            });
        });
        cx.run_until_parked();
        input(cx, "X");
        wait_for_persist(cx);
        assert_eq!(
            selected_document_text(&workspace, cx).as_deref(),
            Some("Xa,\"x\ny\"\nb,c\n")
        );
        host.last_session().expect("the session is written")
    };
    let (workspace, cx) = open_with(cx, &host, Some(session), without_vim());
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("Xa,\"x\ny\"\nb,c\n")
    );
    press(cx, &primary("s"));
    assert_eq!(
        host.bytes("/w/a.csv").as_deref(),
        Some(&b"Xa,\"x\ny\"\r\nb,c\r\n"[..])
    );
}

/// 書き出す本文は、画面を作ったタブの、画面のないエディタが持つ Rope をそのまま渡す（画面のスレッドで全文を
/// 写さない）。書き出したあとに打っても、書き出した本文は変わらない。そのセッションから戻すと、どのタブの本文も戻る
#[gpui_kit::test]
fn the_session_takes_the_rope_without_copying_the_text(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let session = session(vec![untitled(1, "one\n"), untitled(2, "two\n")], 1);
    let (workspace, cx) = open_with(cx, &host, Some(session), without_vim());
    // 選んでいないタブは画面を作っていないので、選んで作ってから元のタブに戻って打つ
    select_last_tab(&workspace, cx);
    select_tab(&workspace, cx, 1);
    input(cx, "a");
    wait_for_persist(cx);
    let first = host.last_session().expect("the session is written");
    assert!(
        first
            .tabs
            .iter()
            .all(|tab| matches!(tab.text, Some(SessionText::Live(_)))),
        "本文を写した: {first:?}"
    );
    input(cx, "b");
    wait_for_persist(cx);
    let second = host.last_session().expect("the session is written");
    let text = |session: &Session, index: usize| session.tabs[index].text.clone();
    assert_eq!(text(&first, 0), Some(SessionText::from("aone\n")));
    assert_eq!(text(&second, 0), Some(SessionText::from("abone\n")));
    assert_eq!(text(&second, 1), Some(SessionText::from("two\n")));
    let (workspace, cx) = open_with(cx, &host, Some(second), without_vim());
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("abone\n")
    );
    select_last_tab(&workspace, cx);
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("two\n")
    );
}

/// 打って書き出すときに本文を書くのは、打ったタブだけ（画面を作ったタブも、まだ作っていないタブも、変わって
/// いなければ書き直さない）。タブを移っただけでは本文を書かない
#[gpui_kit::test]
fn only_the_text_of_the_tab_typed_in_is_written(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let tabs = vec![
        untitled(1, "one\n"),
        untitled(2, "two\n"),
        untitled(3, "three\n"),
    ];
    let (workspace, cx) = open_with(cx, &host, Some(session(tabs, 1)), without_vim());
    // 2 も画面を作ってから 1 に戻る（3 はまだ作らない）
    select_tab(&workspace, cx, 2);
    select_tab(&workspace, cx, 1);
    wait_for_persist(cx);
    let written = host.session_text_writes().len();
    let since = || host.session_text_writes()[written..].to_vec();
    input(cx, "a");
    wait_for_persist(cx);
    assert_eq!(since(), [1]);
    input(cx, "b");
    wait_for_persist(cx);
    assert_eq!(since(), [1, 1]);
    select_tab(&workspace, cx, 2);
    wait_for_persist(cx);
    assert_eq!(since(), [1, 1], "タブを移っただけで本文を書いた");
    input(cx, "c");
    wait_for_persist(cx);
    assert_eq!(since(), [1, 1, 2]);
}

/// 長さの変わらない変更（1 字の置き換え・元に戻す・やり直す）でも、変えたタブの本文は書き直す（控えは長さだけで
/// なく、文書の世代でも見分ける）
#[gpui_kit::test]
fn a_change_that_keeps_the_length_is_written(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let tabs = vec![untitled(1, "abc\n"), untitled(2, "two\n")];
    let (workspace, cx) = open_with(cx, &host, Some(session(tabs, 1)), with_vim());
    // 両方のタブの本文を 1 度書いてから数える
    select_tab(&workspace, cx, 2);
    select_tab(&workspace, cx, 1);
    wait_for_persist(cx);
    let written = host.session_text_writes().len();
    let since = || host.session_text_writes()[written..].to_vec();
    let saved = || {
        let session = host.last_session().unwrap_or_else(|| Session {
            tabs: Vec::new(),
            selected: None,
            save_temporaries: Vec::new(),
        });
        let text = session.tabs.first().and_then(|tab| tab.text.as_ref());
        text.and_then(SessionText::loaded)
            .map(|text| text.to_string())
    };
    press(cx, "r");
    press(cx, "x");
    wait_for_persist(cx);
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("xbc\n")
    );
    assert_eq!(since(), [1]);
    assert_eq!(saved().as_deref(), Some("xbc\n"));
    press(cx, "u");
    wait_for_persist(cx);
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("abc\n")
    );
    assert_eq!(since(), [1, 1]);
    assert_eq!(saved().as_deref(), Some("abc\n"));
    press(cx, "ctrl-r");
    wait_for_persist(cx);
    assert_eq!(since(), [1, 1, 1]);
    assert_eq!(saved().as_deref(), Some("xbc\n"));
}

/// セッションを書き出せなかったと知らせた回数
fn session_failures(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> usize {
    notices_shown(workspace, cx)
        .iter()
        .filter(|text| text.contains("session"))
        .count()
}

#[gpui_kit::test]
fn a_session_that_cannot_be_written_is_reported_once(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open(cx, &host, None);
    host.set_session_writable(false);
    act(cx, NewTab);
    wait_for_persist(cx);
    assert_eq!(
        session_failures(&workspace, cx),
        1,
        "{:?}",
        notices_shown(&workspace, cx)
    );
    // 続けて書けなくても、もう知らせない
    act(cx, NewTab);
    wait_for_persist(cx);
    assert_eq!(
        session_failures(&workspace, cx),
        1,
        "{:?}",
        notices_shown(&workspace, cx)
    );
    // 書けるようになってから、また書けなくなったら知らせる
    host.set_session_writable(true);
    select_tab(&workspace, cx, 1);
    wait_for_persist(cx);
    assert_eq!(host.sessions().len(), 1);
    host.set_session_writable(false);
    act(cx, NewTab);
    wait_for_persist(cx);
    assert_eq!(
        session_failures(&workspace, cx),
        2,
        "{:?}",
        notices_shown(&workspace, cx)
    );
}

/// 色を切る大きさ（[`zz_core::app::document::LARGE_TEXT_BYTES`]）を超える Rust のテキスト
fn large_rust() -> String {
    let mut text = "fn f() {\n    g();\n}\n".to_string();
    while text.len() <= zz_core::app::document::LARGE_TEXT_BYTES {
        text.push_str("// a line of a comment\n");
    }
    text
}

/// Rust のファイルのタブ（セッションに残した言語が Rust）
fn rust_file(id: u128, path: &str) -> crate::host::SessionTab {
    let mut tab = file(id, path);
    tab.snapshot.language = zz_core::syntax::Languages::builtin()
        .by_name("Rust")
        .expect("Rust is built in");
    tab
}

/// 選んでいるテキストのタブの言語の名前と、色を付けるか
fn highlighting(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> (String, bool) {
    let tab = selected_tab(workspace, cx);
    tab.read_with(cx, |tab, _| (tab.language_name(), tab.highlights()))
}

/// Rust で色を付ける
fn colored() -> (String, bool) {
    ("Rust".to_string(), true)
}

/// Rust だが色を付けない
fn uncolored() -> (String, bool) {
    ("Rust".to_string(), false)
}

/// 色付けの選び直し（大きいファイルで色を付ける・小さいファイルで切る。Toggle Syntax Highlighting）はセッションに
/// 残り、戻したタブにも当たる。選び直していないタブは、戻したテキストの重さで決める。
///
/// `:set syntax` / `:set nosyntax` も同じ `SetOption(Highlight)` を送る（`:` のパレットを通すので、ここでは
/// メニューと同じ Action で選ぶ）
#[gpui_kit::test]
fn the_highlight_choice_is_restored_with_the_session(cx: &mut TestAppContext) {
    let large = large_rust();
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/large.rs", &large)
            .with_file("/w/small.rs", "fn f() {}\n")
            .with_file("/w/other.rs", &large),
    );
    let tabs = vec![
        rust_file(1, "/w/large.rs"),
        rust_file(2, "/w/small.rs"),
        rust_file(3, "/w/other.rs"),
    ];
    let (workspace, cx) = open_with(cx, &host, Some(session(tabs, 1)), with_vim());
    assert_eq!(highlighting(&workspace, cx), uncolored());
    act(cx, ToggleHighlight);
    assert_eq!(highlighting(&workspace, cx), colored());
    select_tab(&workspace, cx, 2);
    assert_eq!(highlighting(&workspace, cx), colored());
    act(cx, ToggleHighlight);
    assert_eq!(highlighting(&workspace, cx), uncolored());
    select_tab(&workspace, cx, 1);
    wait_for_persist(cx);
    let saved = host.last_session().expect("the session is written");

    let (workspace, cx) = open_with(cx, &host, Some(saved), with_vim());
    assert_eq!(highlighting(&workspace, cx), colored());
    select_tab(&workspace, cx, 2);
    assert_eq!(highlighting(&workspace, cx), uncolored());
    select_last_tab(&workspace, cx);
    assert_eq!(highlighting(&workspace, cx), uncolored());
}

/// 色付けを切り替える（メニュー・パレット）だけでも、セッションを書き出す
#[gpui_kit::test]
fn toggling_the_highlight_writes_the_session(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/small.rs", "fn f() {}\n"));
    let tabs = vec![rust_file(1, "/w/small.rs")];
    let (workspace, cx) = open_with(cx, &host, Some(session(tabs, 1)), without_vim());
    wait_for_persist(cx);
    let written = host.sessions().len();
    act(cx, ToggleHighlight);
    assert_eq!(highlighting(&workspace, cx), uncolored());
    wait_for_persist(cx);
    assert_eq!(host.sessions().len(), written + 1);
}

/// テキストのタブのスクロール位置（いちばん上の行）をセッションに書く。まだ画面を作っていない戻したタブは、
/// 戻したときの位置のまま書く
#[gpui_kit::test]
fn the_top_line_of_a_text_tab_is_written_to_the_session(cx: &mut TestAppContext) {
    let text = (0..300).fold(String::new(), |mut text, line| {
        let _ = writeln!(text, "{line}");
        text
    });
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", &text));
    let config = crate::text_tab::testing::vim_config();
    let (workspace, cx) = crate::text_tab::testing::open_window(cx, &host, None, config);
    open_path(&workspace, cx, "/w/a.txt");
    crate::test_support::keys(cx, "7<c-e>");
    cx.update(|_, cx| workspace.update(cx, |workspace, cx| workspace.persist_now(cx)));
    let written = host.last_session().expect("the session is written");
    let top_line = written
        .tabs
        .iter()
        .find(|tab| tab.snapshot.location.path() == Some(Path::new("/w/a.txt")))
        .map(|tab| tab.top_line);
    assert_eq!(top_line, Some(7), "{written:?}");
}

/// 選んでいるテキストのタブで、IME の変換中の文字を `text` にする
fn compose(workspace: &Entity<Workspace>, cx: &mut VisualTestContext, text: &str) {
    let tab = selected_tab(workspace, cx);
    cx.update(|window, cx| {
        tab.update(cx, |tab, cx| {
            tab.replace_and_mark_text_in_range(None, text, None, window, cx);
        });
    });
    cx.run_until_parked();
}

/// いちばん新しいセッションの、最初のタブの本文とカーソル
fn first_tab_written(host: &MemoryHost) -> (Option<SessionText>, usize) {
    let session = host.last_session().expect("the session is written");
    (session.tabs[0].text.clone(), session.tabs[0].cursor)
}

/// IME の変換中に書くセッションには、確定した文字だけを残す（カーソルは変換を始めた所）。変換中の文字のまま確定したら、
/// その文字も残す
#[gpui_kit::test]
fn the_session_has_only_the_committed_text_while_composing(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", "alpha\n"));
    let tabs = vec![file(1, "/w/a.txt")];
    let (workspace, cx) = open_with(cx, &host, Some(session(tabs, 1)), without_vim());
    input(cx, "X");
    compose(&workspace, cx, "に");
    compose(&workspace, cx, "にほ");
    wait_for_persist(cx);
    assert_eq!(
        first_tab_written(&host),
        (Some(SessionText::from("Xalpha\n")), 1)
    );
    let tab = selected_tab(&workspace, cx);
    cx.update(|window, cx| tab.update(cx, |tab, cx| tab.unmark_text(window, cx)));
    wait_for_persist(cx);
    assert_eq!(
        first_tab_written(&host),
        (Some(SessionText::from("Xにほalpha\n")), 7)
    );
}

/// 変換中に終了しても、セッションには確定した文字だけを残す
#[gpui_kit::test]
fn quitting_while_composing_keeps_only_the_committed_text(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", "alpha\n"));
    let tabs = vec![file(1, "/w/a.txt")];
    let (workspace, cx) = open_with(cx, &host, Some(session(tabs, 1)), without_vim());
    input(cx, "X");
    compose(&workspace, cx, "にほ");
    cx.update(|_, cx| workspace.update(cx, |workspace, cx| workspace.persist_now(cx)));
    assert_eq!(
        first_tab_written(&host),
        (Some(SessionText::from("Xalpha\n")), 1)
    );
}
