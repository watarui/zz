//! いちばん長い行がとても長いファイル（`zz_core::layout::HUGE_LINE_BYTES` 以上）を、開く前に尋ねる。
//!
//! 尋ねるのは利用者が開いたとき（開く・落とす・コマンドラインの引数）だけで、セッションから戻すとき・`:e!` では
//! 尋ねない。本文は上限を少しだけ超える 1 行（4 MiB ほど）にして、テストのメモリーを抑える

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::layout::HUGE_LINE_BYTES;

use super::{
    file, input, open, open_arguments, open_path, open_with, press, selected_document_text,
    selected_path, session, tab_ids, with_vim,
};
use crate::host::memory::MemoryHost;
use crate::workspace::Workspace;

/// 上限を少し超える 1 行目と、短い 2 行目
fn huge() -> String {
    format!("{}\nend\n", "x".repeat(HUGE_LINE_BYTES + 10))
}

/// `/w/huge.txt`（とても長い行がある）と `/w/small.txt` のある外界
fn host() -> Arc<MemoryHost> {
    Arc::new(
        MemoryHost::default()
            .with_file("/w/huge.txt", &huge())
            .with_file("/w/small.txt", "small\n"),
    )
}

/// 最近使ったファイル
fn recent(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<PathBuf> {
    workspace.read_with(cx, |workspace, _| workspace.recent.paths().to_vec())
}

/// いくつかのファイルを続けて開く（ファイルを開くダイアログで選ぶ・落とすのと同じ）
fn open_paths(workspace: &Entity<Workspace>, cx: &mut VisualTestContext, paths: &[&str]) {
    let paths: Vec<_> = paths.iter().map(PathBuf::from).collect();
    cx.update(|window, cx| {
        workspace.update(cx, |workspace, cx| workspace.open_paths(&paths, window, cx));
    });
    cx.run_until_parked();
}

/// 尋ねて答える
fn answer(cx: &mut VisualTestContext, button: &str) {
    assert!(cx.has_pending_prompt(), "開く前に尋ねる");
    cx.simulate_prompt_answer(button);
    cx.run_until_parked();
}

/// とても長い行のあるファイルは、開く前に尋ね、やめたら何も開かない（最近使ったファイルにも載せない）
#[gpui_kit::test]
fn cancelling_opens_nothing(cx: &mut TestAppContext) {
    let (workspace, cx) = open(cx, &host(), None);
    open_path(&workspace, cx, "/w/huge.txt");
    assert_eq!(tab_ids(&workspace, cx), [1], "答えるまで開かない");
    answer(cx, "Cancel");
    assert_eq!(tab_ids(&workspace, cx), [1]);
    assert!(!cx.has_pending_prompt());
    assert_eq!(recent(&workspace, cx), Vec::<PathBuf>::new());
}

/// 「開く」を選べば、タブで開く
#[gpui_kit::test]
fn choosing_open_opens_the_file(cx: &mut TestAppContext) {
    let (workspace, cx) = open(cx, &host(), None);
    open_path(&workspace, cx, "/w/huge.txt");
    answer(cx, "Open");
    // 読み終えるまで出した読み込み中のタブ（2）は、尋ねる前に閉じた
    assert_eq!(tab_ids(&workspace, cx), [1, 3]);
    assert_eq!(
        selected_path(&workspace, cx).as_deref(),
        Some(Path::new("/w/huge.txt"))
    );
    assert_eq!(
        selected_document_text(&workspace, cx).map(|text| text.len()),
        Some(huge().len())
    );
    assert_eq!(recent(&workspace, cx), [PathBuf::from("/w/huge.txt")]);
}

/// テキストのタブ（設定 `text_pane`）でも、「開く」を選べばテキストのタブで開き、最近使ったファイルに載せる
#[gpui_kit::test]
fn choosing_open_opens_the_file_in_a_text_tab(cx: &mut TestAppContext) {
    let config = crate::text_tab::testing::text_pane_config();
    let (workspace, cx) = open_with(cx, &host(), None, config);
    open_path(&workspace, cx, "/w/huge.txt");
    answer(cx, "Open");
    assert_eq!(tab_ids(&workspace, cx), [1, 3]);
    let tab = crate::text_tab::testing::selected_tab(&workspace, cx);
    assert_eq!(
        tab.read_with(cx, |tab, _| tab.path().map(Path::to_path_buf)),
        Some(PathBuf::from("/w/huge.txt"))
    );
    assert_eq!(recent(&workspace, cx), [PathBuf::from("/w/huge.txt")]);
}

/// いくつか続けて開くときは、尋ねるのは 1 つずつ。とても長い行のないファイルは尋ねずに開く
#[gpui_kit::test]
fn files_opened_together_are_asked_about_one_at_a_time(cx: &mut TestAppContext) {
    let host = host();
    host.write_file(
        "/w/huge.json",
        &format!("[{}1]\n", "1,".repeat(HUGE_LINE_BYTES / 2)),
    );
    let (workspace, cx) = open(cx, &host, None);
    open_paths(
        &workspace,
        cx,
        &["/w/huge.txt", "/w/small.txt", "/w/huge.json"],
    );
    // 読み終えるまで 3 つとも読み込み中のタブ（2・3・4）を出し、尋ねるもの（2・4）は尋ねる前に閉じた
    assert_eq!(tab_ids(&workspace, cx), [1, 3], "small.txt だけ開いた");
    answer(cx, "Cancel");
    answer(cx, "Open");
    assert!(!cx.has_pending_prompt());
    assert_eq!(tab_ids(&workspace, cx), [1, 3, 5]);
    assert_eq!(
        selected_path(&workspace, cx).as_deref(),
        Some(Path::new("/w/huge.json"))
    );
}

/// コマンドラインの引数でも尋ねる。開くなら引数の行にカーソルを置き、起動のときの空の無題のタブを閉じる
/// （ふつうのファイルを開いたときと同じ）。答えるまでは閉じない
#[gpui_kit::test]
fn a_file_given_at_launch_is_asked_about_too(cx: &mut TestAppContext) {
    let (workspace, cx) = open(cx, &host(), None);
    open_arguments(&workspace, cx, &["/w/huge.txt:2"]);
    assert_eq!(tab_ids(&workspace, cx), [1]);
    answer(cx, "Open");
    // 読み込み中のタブが 2 番を使った
    assert_eq!(tab_ids(&workspace, cx), [3]);
    let cursor = workspace.read_with(cx, |workspace, cx| {
        workspace
            .selected_document()
            .map(|view| view.read(cx).editor().read(cx).cursor())
    });
    assert_eq!(cursor, Some(HUGE_LINE_BYTES + 11), "2 行目の頭");
}

/// 起動の引数で尋ねたものを全部やめたら、起動のときの無題のタブを残す（タブがなくならないように）
#[gpui_kit::test]
fn cancelling_every_file_given_at_launch_keeps_the_untitled_tab(cx: &mut TestAppContext) {
    let host = host();
    host.write_file(
        "/w/huge.json",
        &format!("[{}1]\n", "1,".repeat(HUGE_LINE_BYTES / 2)),
    );
    let (workspace, cx) = open(cx, &host, None);
    open_arguments(&workspace, cx, &["/w/huge.txt", "/w/huge.json"]);
    answer(cx, "Cancel");
    answer(cx, "Cancel");
    assert_eq!(tab_ids(&workspace, cx), [1]);
    assert!(!cx.has_pending_prompt());
}

/// 起動の引数で尋ねている間に、端末の `zz` からとても長い行のファイルだけを渡されても、起動のときの無題のタブを
/// 預かったままにし、「開く」と答えたら閉じる
#[gpui_kit::test]
fn a_handoff_while_asking_about_the_launch_files_keeps_the_untitled_tab_held(
    cx: &mut TestAppContext,
) {
    let host = host();
    host.write_file(
        "/w/huge.json",
        &format!("[{}1]\n", "1,".repeat(HUGE_LINE_BYTES / 2)),
    );
    let (workspace, cx) = open(cx, &host, None);
    open_arguments(&workspace, cx, &["/w/huge.txt"]);
    // 動いている zz への受け渡しも、同じ入口で開く
    open_arguments(&workspace, cx, &["/w/huge.json"]);
    assert_eq!(tab_ids(&workspace, cx), [1]);
    answer(cx, "Open");
    answer(cx, "Open");
    assert!(!cx.has_pending_prompt());
    let ids = tab_ids(&workspace, cx);
    assert!(!ids.contains(&1), "起動のときの無題のタブを閉じた: {ids:?}");
    assert_eq!(ids.len(), 2, "{ids:?}");
}

/// 尋ねている間に同じファイルをまた開いても、尋ねるのは 1 回。位置は新しいほう
#[gpui_kit::test]
fn the_same_file_opened_again_while_asking_is_asked_about_once(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = open(cx, &host, None);
    open_paths(&workspace, cx, &["/w/huge.txt", "/w/huge.txt"]);
    open_arguments(&workspace, cx, &["/w/huge.txt:2"]);
    assert_eq!(
        host.loads(Path::new("/w/huge.txt")),
        1,
        "尋ねている間は読み直さない"
    );
    answer(cx, "Open");
    assert!(!cx.has_pending_prompt());
    assert_eq!(
        tab_ids(&workspace, cx),
        // 読み終えるまで出した読み込み中のタブ（2）は、尋ねる前に閉じた
        [3],
        "引数で開けたので、起動のときの無題のタブを閉じた"
    );
    let cursor = workspace.read_with(cx, |workspace, cx| {
        workspace
            .selected_document()
            .map(|view| view.read(cx).editor().read(cx).cursor())
    });
    assert_eq!(cursor, Some(HUGE_LINE_BYTES + 11), "あとから渡した位置");
}

/// セッションから戻すときは尋ねない（前に開いたもの）
#[gpui_kit::test]
fn a_file_restored_from_the_session_opens_without_asking(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = open(cx, &host, Some(session(vec![file(1, "/w/huge.txt")], 1)));
    assert!(!cx.has_pending_prompt());
    assert_eq!(
        selected_document_text(&workspace, cx).map(|text| text.len()),
        Some(huge().len())
    );
}

/// 開いているファイルを `:e!` で読み直して、とても長い行ができても尋ねない
#[gpui_kit::test]
fn reading_an_open_file_again_does_not_ask(cx: &mut TestAppContext) {
    let host = host();
    let (workspace, cx) = open_with(cx, &host, None, with_vim());
    open_path(&workspace, cx, "/w/small.txt");
    host.write_file("/w/small.txt", &huge());
    press(cx, ":");
    input(cx, "e!");
    press(cx, "enter");
    cx.run_until_parked();
    assert!(!cx.has_pending_prompt());
    assert_eq!(
        selected_document_text(&workspace, cx).map(|text| text.len()),
        Some(huge().len())
    );
}
