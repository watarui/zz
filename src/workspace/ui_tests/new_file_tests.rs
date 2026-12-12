//! ない名前を新しいファイルとして開く: 起動の引数と `:e` は空の新しいタブで開き、保存したらファイルができる
//! （VS Code の `code` と同じ）。ほかの入口は今までどおり開けないと知らせる。
//!
//! 外界は記憶だけの `MemoryHost`。`zz` コマンドから渡されたファイルは `handoff_tests`。

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui_kit::{Entity, TestAppContext, VisualTestContext};

use super::{
    input, last_notice, open, open_arguments, open_path, open_with, press, selected_document_text,
    selected_path, tab_ids, wait_for_persist, with_vim, without_vim,
};
use crate::actions::Save;
use crate::host::memory::MemoryHost;
use crate::test_support::act;
use crate::workspace::Workspace;

/// 選んでいるタブが、新しいファイルとして開いて、まだ保存していないタブか
fn selected_is_new_file(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> bool {
    workspace.read_with(cx, |workspace, cx| {
        workspace
            .selected_document()
            .is_some_and(|view| view.read(cx).is_new_file())
    })
}

/// 選んでいるタブのステータスバーに出ている知らせ
fn selected_notice(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Option<String> {
    workspace.read_with(cx, |workspace, cx| {
        workspace
            .selected_document()
            .and_then(|view| view.read(cx).notice_text().map(str::to_string))
    })
}

/// Vim の Ex コマンドを打つ
fn ex(cx: &mut VisualTestContext, command: &str) {
    press(cx, ":");
    input(cx, command);
    press(cx, "enter");
}

/// 起動の引数のない名前は、空の新しいタブで開く。まだファイルは作らず、知らせも出さない。最近使ったファイルにも
/// 足さない（ファイルがまだないので）
#[gpui_kit::test]
fn a_missing_argument_opens_an_empty_new_file_tab(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open(cx, &host, None);
    let failures = open_arguments(&workspace, cx, &["/w/new.txt"]);
    assert_eq!(failures, Vec::<String>::new());
    assert_eq!(
        selected_path(&workspace, cx),
        Some(PathBuf::from("/w/new.txt"))
    );
    assert_eq!(selected_document_text(&workspace, cx).as_deref(), Some(""));
    assert!(selected_is_new_file(&workspace, cx));
    assert_eq!(host.bytes("/w/new.txt"), None);
    assert_eq!(last_notice(&workspace, cx), None);
    assert!(!host.recent().contains(&PathBuf::from("/w/new.txt")));
}

/// 新しいファイルのタブは、セッションを書き出したあとも最近使ったファイルに足さない（書き出すたびに、開いている
/// ファイルを足しているので）。保存せずに閉じたあとで選ぶと、開けないため
#[gpui_kit::test]
fn an_edited_new_file_is_not_remembered_as_recent_when_the_session_is_written(
    cx: &mut TestAppContext,
) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open_with(cx, &host, None, without_vim());
    open_arguments(&workspace, cx, &["/w/new.txt"]);
    input(cx, "draft");
    wait_for_persist(cx);
    assert!(host.last_session().is_some());
    assert!(!host.recent().contains(&PathBuf::from("/w/new.txt")));
}

/// 末尾が `/` の名前（フォルダのつもりの名前）は、新しいファイルとして開かずに知らせる（保存しても書けないため）
#[gpui_kit::test]
fn a_missing_name_ending_with_a_slash_is_told(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open(cx, &host, None);
    let failures = open_arguments(&workspace, cx, &["/w/newdir/"]);
    assert_eq!(tab_ids(&workspace, cx), [1]);
    assert_eq!(failures, Vec::<String>::new(), "端末には返さない");
    let notice = super::last_notice(&workspace, cx).unwrap_or_default();
    assert!(notice.starts_with("Cannot open /w/newdir/: "), "{notice}");
}

/// 同じない名前をもう 1 度渡したら、新しいタブを足さずにそのタブを選ぶ
#[gpui_kit::test]
fn the_same_missing_argument_again_selects_its_tab(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", "alpha\n"));
    let (workspace, cx) = open(cx, &host, None);
    open_arguments(&workspace, cx, &["/w/new.txt", "/w/a.txt"]);
    let tabs = tab_ids(&workspace, cx);
    open_arguments(&workspace, cx, &["/w/new.txt"]);
    assert_eq!(tab_ids(&workspace, cx), tabs);
    assert_eq!(
        selected_path(&workspace, cx),
        Some(PathBuf::from("/w/new.txt"))
    );
}

/// 新しいファイルを保存したら、ファイルができる。親のフォルダがなければ作る（途中のフォルダも。VS Code と同じ）。
/// 保存したあとは、ふつうのファイルのタブになる
#[gpui_kit::test]
fn saving_a_new_file_creates_it_and_its_parent_folders(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open_with(cx, &host, None, without_vim());
    open_arguments(&workspace, cx, &["/w/sub/dir/new.txt"]);
    input(cx, "hello");
    act(cx, Save);
    let text = selected_document_text(&workspace, cx).expect("the tab is a document");
    assert_eq!(host.bytes("/w/sub/dir/new.txt"), Some(text.into_bytes()));
    assert_eq!(host.created_folders(), [PathBuf::from("/w/sub/dir")]);
    assert!(!selected_is_new_file(&workspace, cx));
    // 2 度目の保存は、ふつうのファイルと同じ（フォルダは作らない）
    input(cx, "!");
    act(cx, Save);
    assert_eq!(host.created_folders(), [PathBuf::from("/w/sub/dir")]);
}

/// 読んだことのあるファイルの保存では、フォルダを作らない（ほかで消されたフォルダを黙って作り直さない）
#[gpui_kit::test]
fn saving_a_file_that_was_read_creates_no_folder(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", "alpha\n"));
    let (workspace, cx) = open_with(cx, &host, None, without_vim());
    open_path(&workspace, cx, "/w/a.txt");
    input(cx, "x");
    act(cx, Save);
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(&b"xalpha\n"[..]));
    assert_eq!(host.created_folders(), Vec::<PathBuf>::new());
}

/// 保存するまでの間に、ほかで同じ名前のファイルができていたら、上書きせずに止めて知らせる（Neovim の W13 と同じ考え）
#[gpui_kit::test]
fn a_file_made_elsewhere_before_saving_a_new_file_is_not_overwritten(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open_with(cx, &host, None, without_vim());
    open_arguments(&workspace, cx, &["/w/new.txt"]);
    input(cx, "mine");
    host.write_file("/w/new.txt", "theirs\n");
    act(cx, Save);
    assert_eq!(host.bytes("/w/new.txt").as_deref(), Some(&b"theirs\n"[..]));
    assert!(
        selected_notice(&workspace, cx).is_some_and(|text| text.contains("changed elsewhere")),
        "{:?}",
        selected_notice(&workspace, cx)
    );
}

/// `:e 名前` のない名前も、新しいファイルとして開く（Neovim の `[New]` と同じ）
#[gpui_kit::test]
fn vim_edit_opens_a_missing_name_as_a_new_file(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open_with(cx, &host, None, with_vim());
    ex(cx, "e /w/new.txt");
    assert_eq!(
        selected_path(&workspace, cx),
        Some(PathBuf::from("/w/new.txt"))
    );
    assert!(selected_is_new_file(&workspace, cx));
    assert_eq!(last_notice(&workspace, cx), None);
}

/// 起動の引数と `:e` のほか（ファイルを開く・最近使ったファイル・閉じたタブを開き直す・ドロップ）は、ない名前を
/// 今までどおり開けないと知らせる
#[gpui_kit::test]
fn opening_a_missing_file_any_other_way_is_told(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open(cx, &host, None);
    open_path(&workspace, cx, "/w/new.txt");
    assert_eq!(tab_ids(&workspace, cx), [1]);
    assert!(
        last_notice(&workspace, cx)
            .is_some_and(|text| text.starts_with("Cannot open /w/new.txt: ")),
        "{:?}",
        last_notice(&workspace, cx)
    );
}

/// 手付かずの新しいファイルのタブは、セッションに残さない（戻すときにファイルがなく、開けないため）
#[gpui_kit::test]
fn an_untouched_new_file_is_not_kept_in_the_session(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", "alpha\n"));
    let (workspace, cx) = open(cx, &host, None);
    open_arguments(&workspace, cx, &["/w/a.txt", "/w/new.txt"]);
    wait_for_persist(cx);
    let session = host.last_session().expect("the session is written");
    let paths: Vec<Option<&Path>> = session
        .tabs
        .iter()
        .map(|tab| tab.snapshot.location.path())
        .collect();
    assert_eq!(paths, [Some(Path::new("/w/a.txt"))]);
}

/// 書いた新しいファイルのタブは、本文ごとセッションに残し、戻しても新しいファイルのまま（保存すればできる）
#[gpui_kit::test]
fn an_edited_new_file_is_restored_as_a_new_file(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let session = {
        let (workspace, cx) = open_with(cx, &host, None, without_vim());
        open_arguments(&workspace, cx, &["/w/new.txt"]);
        input(cx, "draft");
        wait_for_persist(cx);
        host.last_session().expect("the session is written")
    };
    let (workspace, cx) = open_with(cx, &host, Some(session), without_vim());
    assert_eq!(
        selected_path(&workspace, cx),
        Some(PathBuf::from("/w/new.txt"))
    );
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("draft")
    );
    assert!(selected_is_new_file(&workspace, cx));
    act(cx, Save);
    assert!(host.bytes("/w/new.txt").is_some());
    assert!(!selected_is_new_file(&workspace, cx));
}
