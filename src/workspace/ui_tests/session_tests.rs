//! セッションの書き出し（タブが変わった少しあとに書く・保存していない本文・写しの使い回し・書けないときの知らせ）。

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::app::document::DocumentEvent;
use zz_core::app::tabs::TabId;

use super::{
    AFTER_PERSIST, act, file, input, notices_shown, open, open_path, open_with, press, primary,
    selected_document_text, selected_path, session, untitled, wait_for_persist, without_vim,
};
use crate::actions::{NewTab, SelectLastTab, SelectTab1, TogglePreview};
use crate::host::memory::{MemoryHost, PersistedSession};
use crate::session::Session;
use crate::workspace::Workspace;

#[gpui_kit::test]
fn session_is_written_shortly_after_tabs_change(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (_workspace, cx) = open(cx, &host, None);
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
    act(cx, SelectTab1);
    cx.executor().advance_clock(AFTER_PERSIST);
    cx.run_until_parked();
    assert_eq!(host.sessions().len(), count + 1);
    assert_eq!(
        host.sessions().last().and_then(|session| session.selected),
        Some(1)
    );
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
    let texts: Vec<Option<&str>> = session.tabs.iter().map(|tab| tab.text.as_deref()).collect();
    assert_eq!(texts, [Some("aXlpha\n")]);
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
    // 本文はセッションにあるので、ファイルは最初に開いたときの 1 回しか読まない
    assert_eq!(host.loads(Path::new("/w/a.txt")), 1);
}

/// Markdown のタブをプレビューで見せていれば、セッションから戻してもプレビューで開く
#[gpui_kit::test]
fn a_previewed_markdown_tab_is_restored_as_a_preview(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.md", "# A\n"));
    let previews = |workspace: &Entity<Workspace>, cx: &mut VisualTestContext| {
        workspace.read_with(cx, |workspace, cx| {
            workspace
                .selected_document()
                .is_some_and(|view| view.read(cx).shows_preview())
        })
    };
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
        cx.update(|window, cx| {
            let view = workspace
                .read(cx)
                .selected_document()
                .cloned()
                .expect("a document tab");
            view.update(cx, |view, cx| {
                view.send_document(DocumentEvent::SetLanguage(plain), window, cx);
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

/// 書き出すたびに、変わっていないタブの本文は前に書き出したときの写し（同じ `Arc`）を渡し、写さない。
/// 変わったタブだけ新しい版の本文になり、そのセッションから戻すとどのタブの本文も戻る
#[gpui_kit::test]
fn unchanged_tabs_reuse_the_copy_written_last_time(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let session = session(vec![untitled(1, "one\n"), untitled(2, "two\n")], 1);
    let (workspace, cx) = open_with(cx, &host, Some(session), without_vim());
    // 選んでいないタブは画面を作っていないので、選んで作ってから元のタブに戻って打つ
    act(cx, SelectLastTab);
    act(cx, SelectTab1);
    input(cx, "a");
    wait_for_persist(cx);
    let first = host.last_session().expect("the session is written");
    input(cx, "b");
    wait_for_persist(cx);
    let second = host.last_session().expect("the session is written");
    let text = |session: &Session, index: usize| session.tabs[index].text.clone().unwrap();
    assert_eq!(&*text(&first, 0), "aone\n");
    assert_eq!(&*text(&second, 0), "abone\n");
    assert!(
        Arc::ptr_eq(&text(&first, 1), &text(&second, 1)),
        "変わっていないタブを写した"
    );
    // 書き出したものと、タブが今貸す写しも同じ
    let lent = workspace.read_with(cx, |workspace, cx| {
        workspace
            .documents()
            .find(|(tab, _)| tab.id == TabId::new(2))
            .map(|(_, view)| view.read(cx).text(cx))
    });
    assert!(lent.is_some_and(|lent| Arc::ptr_eq(&lent, &text(&second, 1))));
    let (workspace, cx) = open_with(cx, &host, Some(second), without_vim());
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("abone\n")
    );
    act(cx, SelectLastTab);
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("two\n")
    );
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
    act(cx, SelectTab1);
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
