//! セッションから戻したタブの遅延: 選んでいるタブだけ読み込んで画面を作り、ほかは選ばれたときに作る。
//!
//! 読んだ回数は [`MemoryHost::loads`] で、画面を作ったかは `Workspace` の中身（[`TabSlot`]）で確かめる。
//! まだ作っていないタブが、書き出し・同じファイルを開く・閉じる前の確認・比較・`:wa` で、
//! 作ったタブと同じに振る舞うことも確かめる。

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::app::document::{Access, Changes};
use zz_core::app::tabs::TabId;
use zz_core::encoding::{DefaultLineEndings, LineEnding, TextEncoding};

use super::{
    act, file, input, notices_shown, open, open_arguments, open_path, open_with, pinned, press,
    primary, save_skipped_lines, selected, selected_diff, selected_document_text, selected_path,
    session, tab_ids, untitled, wait_for_persist, with_vim, without_vim,
};
use crate::actions::{CloseOtherTabs, SelectLastTab, SelectTab1, SelectTab2};
use crate::host::memory::MemoryHost;
use crate::registry::Compare;
use crate::session::{Session, SessionTab, SessionText};
use crate::test_support::capture_log;
use crate::workspace::Workspace;
use crate::workspace::tab_slot::TabSlot;

/// 画面を作ってあるタブ（並びの順）
fn created(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<u128> {
    workspace.read_with(cx, |workspace, _| {
        workspace
            .slots_in_order()
            .filter(|(_, slot)| matches!(slot, TabSlot::Shown { .. }))
            .map(|(tab, _)| tab.id.get())
            .collect()
    })
}

/// タブの名前と、保存していない変更の印（並びの順）
fn labels(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<(String, bool)> {
    workspace.read_with(cx, |workspace, cx| {
        workspace
            .slots_in_order()
            .map(|(_, slot)| (slot.title(cx), slot.has_unsaved_changes(cx)))
            .collect()
    })
}

/// 終了するときと同じく、すぐに書き出す
fn persist_now(
    workspace: &Entity<Workspace>,
    host: &MemoryHost,
    cx: &mut VisualTestContext,
) -> Session {
    cx.update(|_, cx| workspace.update(cx, |workspace, cx| workspace.persist_now(cx)));
    host.last_session().expect("the session is written")
}

fn loads(host: &MemoryHost, path: &str) -> usize {
    host.loads(Path::new(path))
}

/// 3 つのファイルのタブ（`b` を選んでいる）
fn three_files() -> (Arc<MemoryHost>, Session) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", "alpha\n")
            .with_file("/w/b.txt", "beta\n")
            .with_file("/w/c.txt", "gamma\n"),
    );
    let session = session(
        vec![
            file(1, "/w/a.txt"),
            file(2, "/w/b.txt"),
            file(3, "/w/c.txt"),
        ],
        2,
    );
    (host, session)
}

/// 戻したとき、選んでいるタブだけ読んで画面を作る。ほかのタブは選ばれたときに 1 回だけ読む
#[gpui_kit::test]
fn only_the_selected_tab_is_read_and_created_until_others_are_selected(cx: &mut TestAppContext) {
    let (host, session) = three_files();
    let (workspace, cx) = open(cx, &host, Some(session));
    assert_eq!(tab_ids(&workspace, cx), [1, 2, 3]);
    assert_eq!(created(&workspace, cx), [2]);
    assert_eq!(
        [
            loads(&host, "/w/a.txt"),
            loads(&host, "/w/b.txt"),
            loads(&host, "/w/c.txt")
        ],
        [0, 1, 0]
    );
    act(cx, SelectTab1);
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("alpha\n")
    );
    assert_eq!(created(&workspace, cx), [1, 2]);
    assert_eq!(loads(&host, "/w/a.txt"), 1);
    // 作ったタブは、選び直しても読み直さない
    act(cx, SelectTab2);
    act(cx, SelectTab1);
    assert_eq!(loads(&host, "/w/a.txt"), 1);
    assert_eq!(loads(&host, "/w/c.txt"), 0);
}

/// まだ作っていないタブも、名前と保存していない変更の印をタブバーに出す（読まずに）
#[gpui_kit::test]
fn tabs_not_yet_created_show_their_names_and_unsaved_marks(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", "alpha\n"));
    let mut edited = file(3, "/w/a.txt");
    edited.snapshot.changes = Changes::Unsaved;
    edited.text = Some("edited\n".into());
    let session = session(
        vec![
            untitled(1, "\n  first line  \nsecond"),
            untitled(2, ""),
            edited,
        ],
        2,
    );
    let (workspace, cx) = open(cx, &host, Some(session));
    assert_eq!(created(&workspace, cx), [2]);
    assert_eq!(
        labels(&workspace, cx),
        [
            ("first line".to_string(), false),
            ("Untitled".to_string(), false),
            ("a.txt".to_string(), true),
        ]
    );
    assert_eq!(loads(&host, "/w/a.txt"), 0);
}

/// 一度も選ばずに書き出しても（変わってから少し待って・終了するとき）、まだ作っていないタブの中身
/// （保存していない本文・場所・カーソル・文字コード・改行コード・ピン留め）は、戻したときのまま残る
#[gpui_kit::test]
fn writing_the_session_keeps_tabs_not_yet_created_as_they_were(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", "on disk\n"));
    let mut edited = file(1, "/w/a.txt");
    edited.snapshot.changes = Changes::Unsaved;
    edited.snapshot.encoding = TextEncoding::Utf16Le;
    edited.snapshot.line_endings = DefaultLineEndings::uniform(LineEnding::Crlf);
    edited.text = Some("unsaved\ntext\n".into());
    edited.cursor = 9;
    let mut memo = untitled(2, "memo\n");
    memo.cursor = 2;
    let untouched: Vec<SessionTab> = vec![pinned(edited), memo];
    let mut tabs = untouched.clone();
    tabs.push(untitled(3, ""));
    let (workspace, cx) = open_with(cx, &host, Some(session(tabs, 3)), without_vim());
    assert_eq!(created(&workspace, cx), [3]);
    // 選んでいるタブで打つと、少し待って書き出す
    input(cx, "x");
    wait_for_persist(cx);
    let written = host.last_session().expect("the session is written");
    assert_eq!(written.tabs[..2], untouched[..]);
    assert_eq!(written.tabs[2].text, Some(SessionText::from("x")));
    // 本文は写さず、戻したときのものをそのまま渡す
    let stored = |session_tab: &SessionTab| match &session_tab.text {
        Some(SessionText::Stored(text)) => Some(text.clone()),
        _ => None,
    };
    assert!(Arc::ptr_eq(
        &stored(&written.tabs[1]).expect("memo"),
        &stored(&untouched[1]).expect("memo")
    ));
    // 終了するときの書き出しでも同じ
    let at_quit = persist_now(&workspace, &host, cx);
    assert_eq!(at_quit.tabs[..2], untouched[..]);
    assert_eq!(created(&workspace, cx), [3]);
    assert_eq!(loads(&host, "/w/a.txt"), 0);
    // 書き出したものから戻すと、中身はそのまま
    let (workspace, cx) = open_with(cx, &host, Some(at_quit), without_vim());
    act(cx, SelectTab1);
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("unsaved\ntext\n")
    );
    assert_eq!(
        selected_path(&workspace, cx),
        Some(PathBuf::from("/w/a.txt"))
    );
}

/// まだ作っていないタブのファイルを開くと（ファイルを開く・最近使ったファイル・`:e`）、
/// タブを増やさずにそのタブを選び、読み込んで画面を作る。別の名前（シンボリックリンク）で開いても同じ
#[gpui_kit::test]
fn opening_the_file_of_a_tab_not_yet_created_selects_that_tab(cx: &mut TestAppContext) {
    let (_, session) = three_files();
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", "alpha\n")
            .with_file("/w/b.txt", "beta\n")
            .with_file("/w/c.txt", "gamma\n")
            .with_symlink("/link/c.txt", "/w/c.txt"),
    );
    let (workspace, cx) = open(cx, &host, Some(session));
    open_path(&workspace, cx, "/w/a.txt");
    assert_eq!(tab_ids(&workspace, cx), [1, 2, 3]);
    assert_eq!(selected(&workspace, cx), 1);
    assert_eq!(created(&workspace, cx), [1, 2]);
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("alpha\n")
    );
    assert_eq!(loads(&host, "/w/a.txt"), 1);
    open_path(&workspace, cx, "/link/c.txt");
    assert_eq!(tab_ids(&workspace, cx), [1, 2, 3]);
    assert_eq!(selected(&workspace, cx), 3);
    assert_eq!(
        selected_path(&workspace, cx),
        Some(PathBuf::from("/w/c.txt"))
    );
    assert_eq!(loads(&host, "/w/c.txt"), 1);
}

/// 起動のときに渡されたファイルが、まだ作っていないタブのものなら、タブを増やさずにそれを選ぶ。
/// 保存していない本文を持つタブは、ファイルを読まずにその本文で作る
#[gpui_kit::test]
fn a_startup_file_of_a_tab_not_yet_created_selects_that_tab(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", "on disk\n")
            .with_file("/w/b.txt", "beta\n"),
    );
    let mut edited = file(1, "/w/a.txt");
    edited.snapshot.changes = Changes::Unsaved;
    edited.text = Some("unsaved\n".into());
    let (workspace, cx) = open(
        cx,
        &host,
        Some(session(vec![edited, file(2, "/w/b.txt")], 2)),
    );
    let failures = open_arguments(&workspace, cx, &["/w/a.txt"]);
    assert!(failures.is_empty(), "{failures:?}");
    assert_eq!(tab_ids(&workspace, cx), [1, 2]);
    assert_eq!(selected(&workspace, cx), 1);
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("unsaved\n")
    );
    // タブを開くためには読まない。読んだ 1 回は、変更箇所の印が比べる相手（保存済みの中身）を読んだもの
    assert_eq!(loads(&host, "/w/a.txt"), 1);
}

/// 選んでいたタブのファイルが消えていたら、起動のときにそのタブを閉じて次のタブを作り、引数を開き終えたときに
/// そこで知らせる。どのタブも読めなければ、空の無題のタブで始める
#[gpui_kit::test]
fn a_selected_file_that_is_gone_is_told_at_startup(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", "alpha\n"));
    let some_gone = session(
        vec![
            file(1, "/w/a.txt"),
            file(2, "/w/gone.txt"),
            file(3, "/w/also-gone.txt"),
        ],
        2,
    );
    let (workspace, cx) = open(cx, &host, Some(some_gone));
    // 本物の起動と同じく、引数（ここではなし）を開き終えたときに知らせる
    assert_eq!(notices_shown(&workspace, cx), Vec::<String>::new());
    open_arguments(&workspace, cx, &[]);
    // 右隣（3）も読めないので閉じ、残った 1 を作る
    assert_eq!(tab_ids(&workspace, cx), [1]);
    assert_eq!(selected(&workspace, cx), 1);
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("alpha\n")
    );
    let messages = notices_shown(&workspace, cx);
    assert!(
        messages
            .iter()
            .any(|text| text.contains("/w/gone.txt") && text.contains("/w/also-gone.txt")),
        "{messages:?}"
    );

    let all_gone = session(vec![file(1, "/w/gone.txt"), file(2, "/w/also-gone.txt")], 1);
    let (workspace, cx) = open(cx, &host, Some(all_gone));
    open_arguments(&workspace, cx, &[]);
    assert_eq!(tab_ids(&workspace, cx).len(), 1);
    assert_eq!(selected_path(&workspace, cx), None);
    assert_eq!(selected_document_text(&workspace, cx).as_deref(), Some(""));
    assert!(
        notices_shown(&workspace, cx)
            .iter()
            .any(|text| text.contains("/w/gone.txt"))
    );
}

/// `tabs`（`selected` を選んでいる）のセッションを戻し、その間に書いた Event → Effect の行（`tabs.handled`。どれも
/// debug）と、戻したあとのタブ（並びの順）
fn restored_tabs_handled(
    cx: &mut TestAppContext,
    host: &Arc<MemoryHost>,
    tabs: Vec<SessionTab>,
    selected: u128,
) -> (Vec<String>, Vec<u128>) {
    let mut ids = Vec::new();
    let lines = capture_log(|| {
        let (workspace, cx) = open_with(cx, host, Some(session(tabs, selected)), without_vim());
        ids = tab_ids(&workspace, cx);
    });
    let handled = lines
        .iter()
        .filter(|line| line.text.starts_with("tabs.handled "))
        .map(|line| {
            assert_eq!(line.level, log::Level::Debug, "{}", line.text);
            line.text.clone()
        })
        .collect();
    (handled, ids)
}

/// 戻す途中でタブの並びを変える所（開けないタブを閉じる・今は読めないタブの代わりにほかのタブを選ぶ・無題のタブを
/// 開く）は、返った依頼を当てずに捨てるが、Event → Effect の行（`tabs.handled`）はほかの操作と同じ形で debug に書く
#[gpui_kit::test]
fn restoring_writes_the_tab_events_it_handles_on_the_way(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", "alpha\n")
            .with_session_text("/s/1.txt", b"one\n"),
    );
    host.set_session_text_error("/s/1.txt", Some(std::io::ErrorKind::PermissionDenied));
    let unreadable = || with_text_file(untitled(1, ""), "/s/1.txt", 4, "one\n");

    // 開けないタブを閉じて、隣のタブを選ぶ
    let tabs = vec![file(1, "/w/a.txt"), file(2, "/w/gone.txt")];
    let (handled, _) = restored_tabs_handled(cx, &host, tabs, 2);
    assert_eq!(
        handled,
        ["tabs.handled Close(TabId(2), Force) -> [Discard(TabId(2)), Show(TabId(1))]"]
    );

    // 開けないタブしかなければ、無題のタブを開いて選んでから閉じる
    let (handled, ids) = restored_tabs_handled(cx, &host, vec![file(1, "/w/gone.txt")], 1);
    let [new] = ids[..] else {
        unreachable!("無題のタブだけが残る: {ids:?}");
    };
    assert_eq!(
        handled,
        [
            format!("tabs.handled Open(TabId({new})) -> [Show(TabId({new}))]"),
            "tabs.handled Close(TabId(1), Force) -> [Discard(TabId(1))]".to_string(),
        ]
    );

    // 今は読めない本文のタブは残して、ほかのタブを選ぶ
    let tabs = vec![unreadable(), file(2, "/w/a.txt")];
    let (handled, _) = restored_tabs_handled(cx, &host, tabs, 1);
    assert_eq!(
        handled,
        ["tabs.handled Select(TabId(2)) -> [Show(TabId(2))]"]
    );

    // ほかに選べるタブがなければ、無題のタブを開く
    let (handled, ids) = restored_tabs_handled(cx, &host, vec![unreadable()], 1);
    let [1, new] = ids[..] else {
        unreachable!("無題のタブが 1 つ増える: {ids:?}");
    };
    assert_eq!(
        handled,
        [format!(
            "tabs.handled Open(TabId({new})) -> [Show(TabId({new}))]"
        )]
    );
}

/// まだ作っていないタブも、閉じると失うもの（無題のタブの中身）があれば、閉じる前に確かめる
#[gpui_kit::test]
fn closing_a_tab_not_yet_created_asks_if_something_would_be_lost(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let session = session(
        vec![untitled(1, ""), untitled(2, "memo"), untitled(3, "")],
        3,
    );
    let (workspace, cx) = open(cx, &host, Some(session));
    act(cx, CloseOtherTabs);
    // 空の無題のタブはそのまま閉じ、中身のあるものは尋ねる
    assert!(cx.has_pending_prompt());
    cx.simulate_prompt_answer("Cancel");
    cx.run_until_parked();
    assert_eq!(tab_ids(&workspace, cx), [2, 3]);
    assert_eq!(created(&workspace, cx), [3]);
}

/// 番号・最後のタブで選んでも、選ばれたタブを作る
#[gpui_kit::test]
fn the_last_tab_selected_by_index_is_created(cx: &mut TestAppContext) {
    let (host, session) = three_files();
    let (workspace, cx) = open(cx, &host, Some(session));
    act(cx, SelectLastTab);
    assert_eq!(created(&workspace, cx), [2, 3]);
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("gamma\n")
    );
}

/// まだ作っていないタブと比べると、そのタブを（選ばずに）読み込んで作り、今の中身を変更前にする
#[gpui_kit::test]
fn comparing_with_a_tab_not_yet_created_reads_it_without_selecting_it(cx: &mut TestAppContext) {
    let (host, session) = three_files();
    let (workspace, cx) = open(cx, &host, Some(session));
    cx.update(|window, cx| {
        workspace.update(cx, |workspace, cx| {
            workspace.compare(Compare::Tab(TabId::new(3)), window, cx);
        });
    });
    cx.run_until_parked();
    // 差分のタブ（4）は選んでいたタブの右に開く
    assert_eq!(created(&workspace, cx), [2, 4, 3]);
    assert_eq!(loads(&host, "/w/c.txt"), 1);
    let diff = selected_diff(&workspace, cx).expect("the diff tab is selected");
    let (old, new) = diff.read_with(cx, |view, _| {
        (view.diff().old().clone(), view.diff().new_side().clone())
    });
    assert_eq!((&*old.text, &*new.text), ("gamma\n", "beta\n"));
}

/// `:wa` は、まだ作っていないタブの保存していない変更も保存する（本文は持っているので、ファイルは読まない）
#[gpui_kit::test]
fn write_all_saves_tabs_not_yet_created(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", "on disk\n")
            .with_file("/w/b.txt", "beta\n"),
    );
    let mut edited = file(1, "/w/a.txt");
    edited.snapshot.changes = Changes::Unsaved;
    edited.text = Some("unsaved\n".into());
    let session = session(vec![edited, file(2, "/w/b.txt"), file(3, "/w/b.txt")], 2);
    // 変更箇所の印は、保存したファイルを比べる相手として読み直すので、出さない（数えるのは、タブを読む所だけ）
    let mut config = with_vim();
    config.editor.change_marks = false;
    let (workspace, cx) = open_with(cx, &host, Some(session), config);
    press(cx, ":");
    input(cx, "wa");
    press(cx, "enter");
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(&b"unsaved\n"[..]));
    assert_eq!(loads(&host, "/w/a.txt"), 0);
    assert_eq!(selected(&workspace, cx), 2);
    // 変更のないタブは作らない
    assert_eq!(created(&workspace, cx), [1, 2]);
    // 選ばずに作ったタブはフォーカスを取らない（キーは選んでいるタブに届く）
    press(cx, "x");
    assert_eq!(
        workspace.read_with(cx, |workspace, cx| workspace
            .selected_document()
            .map(|view| view.read(cx).text(cx).to_string())),
        Some("eta\n".to_string())
    );
}

/// 書き換えて保存していない、読み取り専用のファイルのタブ
fn read_only_edited(id: u128, path: &str, text: &str) -> SessionTab {
    let mut session_tab = file(id, path);
    session_tab.snapshot.changes = Changes::Unsaved;
    session_tab.snapshot.access = Access::ReadOnly;
    session_tab.text = Some(text.into());
    session_tab
}

/// 読み取り専用のタブ（並びの順。タブの隅の印に使う）
fn read_only(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<u128> {
    workspace.read_with(cx, |workspace, cx| {
        workspace
            .slots_in_order()
            .filter(|(_, slot)| slot.is_read_only(cx))
            .map(|(tab, _)| tab.id.get())
            .collect()
    })
}

/// 読み取り専用は、まだ画面を作っていないタブでも、保存しておいた付帯情報で分かる（作ったあとも同じ）
#[gpui_kit::test]
fn a_read_only_tab_is_known_before_it_is_created(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", "a\n")
            .with_file("/w/b.txt", "b\n"),
    );
    let mut read_only_tab = file(2, "/w/b.txt");
    read_only_tab.snapshot.access = Access::ReadOnly;
    let (workspace, cx) = open(
        cx,
        &host,
        Some(session(vec![file(1, "/w/a.txt"), read_only_tab], 1)),
    );
    assert_eq!(created(&workspace, cx), [1]);
    assert_eq!(read_only(&workspace, cx), [2]);
    act(cx, SelectTab2);
    assert_eq!(created(&workspace, cx), [1, 2]);
    assert_eq!(read_only(&workspace, cx), [2]);
}

/// 選んでいるタブの画面の要約（ステータスバーの知らせも入る）
fn selected_summary(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> String {
    workspace.read_with(cx, |workspace, cx| {
        workspace
            .selected_document()
            .map_or_else(String::new, |view| view.read(cx).summary(cx))
    })
}

/// 戻した読み取り専用のタブに保存していない変更があっても、保存のショートカットではファイルに書かない
#[gpui_kit::test]
fn saving_a_restored_read_only_tab_does_not_overwrite_its_file(cx: &mut TestAppContext) {
    for config in [with_vim(), without_vim()] {
        let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", "on disk\n"));
        let session = session(vec![read_only_edited(1, "/w/a.txt", "unsaved\n")], 1);
        let (workspace, cx) = open_with(cx, &host, Some(session), config);
        assert_eq!(
            selected_document_text(&workspace, cx).as_deref(),
            Some("unsaved\n")
        );
        press(cx, &primary("s"));
        assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(&b"on disk\n"[..]));
        assert_eq!(labels(&workspace, cx), [("a.txt".to_string(), true)]);
        let summary = selected_summary(&workspace, cx);
        assert!(
            summary.contains("Cannot save: the tab is read-only"),
            "{summary}"
        );
    }
}

/// `:wa` は読み取り専用のタブ（まだ作っていないタブも）を書かずに飛ばし、飛ばしたタブを知らせる（ログにも 1 つずつ
/// 書く）。`:wa!` なら書く
#[gpui_kit::test]
fn write_all_skips_read_only_tabs_unless_forced(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", "a on disk\n")
            .with_file("/w/b.txt", "b on disk\n")
            .with_file("/w/c.txt", "c on disk\n"),
    );
    let mut editable = file(2, "/w/b.txt");
    editable.snapshot.changes = Changes::Unsaved;
    editable.text = Some("b unsaved\n".into());
    let session = session(
        vec![
            read_only_edited(1, "/w/a.txt", "a unsaved\n"),
            editable,
            read_only_edited(3, "/w/c.txt", "c unsaved\n"),
        ],
        3,
    );
    let (workspace, cx) = open_with(cx, &host, Some(session), with_vim());
    let write_all = |cx: &mut VisualTestContext, command: &str| {
        press(cx, ":");
        input(cx, command);
        press(cx, "enter");
    };
    let logged = capture_log(|| write_all(cx, "wa"));
    assert_eq!(
        save_skipped_lines(&logged),
        [
            "file.save_skipped name=a.txt reason=read_only",
            "file.save_skipped name=c.txt reason=read_only",
        ]
    );
    assert_eq!(host.bytes("/w/b.txt").as_deref(), Some(&b"b unsaved\n"[..]));
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(&b"a on disk\n"[..]));
    assert_eq!(host.bytes("/w/c.txt").as_deref(), Some(&b"c on disk\n"[..]));
    // 書かない読み取り専用のタブは、画面も作らない
    assert_eq!(created(&workspace, cx), [2, 3]);
    assert_eq!(
        notices_shown(&workspace, cx).last().map(String::as_str),
        Some("Read-only tabs were not saved: a.txt, c.txt")
    );
    write_all(cx, "wa!");
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(&b"a unsaved\n"[..]));
    assert_eq!(host.bytes("/w/c.txt").as_deref(), Some(&b"c unsaved\n"[..]));
    assert_eq!(
        labels(&workspace, cx),
        [
            ("a.txt".to_string(), false),
            ("b.txt".to_string(), false),
            ("c.txt".to_string(), false),
        ]
    );
}

/// `:wa` は固定長のレコードの形に合わないタブを、尋ねずに書かずに飛ばし、飛ばしたタブを知らせる（ほかのタブは
/// 書く）。`:wa!` なら書く
#[gpui_kit::test]
fn write_all_skips_records_that_do_not_match_unless_forced(cx: &mut TestAppContext) {
    use zz_core::app::document::DocumentEvent;
    use zz_core::syntax::{LanguageDefinition, Languages};

    let mut languages = Languages::builtin();
    languages.add(
        LanguageDefinition::parse(
            "name = \"Sample Records\"\nextensions = [\"smp\"]\n\n[records]\nwidth = 6\n\
             encoding = \"UTF-8\"\n",
        )
        .unwrap(),
    );
    let language = languages.by_name("Sample Records").unwrap();
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.smp", "02AB12\n")
            .with_file("/w/b.txt", "b on disk\n"),
    );
    let mut records = file(1, "/w/a.smp");
    records.snapshot.changes = Changes::Unsaved;
    records.text = Some("02AB1\n".into());
    let mut plain = file(2, "/w/b.txt");
    plain.snapshot.changes = Changes::Unsaved;
    plain.text = Some("b unsaved\n".into());
    let (workspace, cx) = open_with(
        cx,
        &host,
        Some(session(vec![records, plain], 1)),
        with_vim(),
    );
    let view = workspace.read_with(cx, |workspace, _| workspace.selected_document().cloned());
    let view = view.expect("the records tab");
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.send_document(DocumentEvent::SetLanguage(language), window, cx);
        });
    });
    cx.run_until_parked();
    let write_all = |cx: &mut VisualTestContext, command: &str| {
        press(cx, ":");
        input(cx, command);
        press(cx, "enter");
    };
    write_all(cx, "wa");
    assert!(!cx.has_pending_prompt(), "尋ねない");
    assert_eq!(host.bytes("/w/b.txt").as_deref(), Some(&b"b unsaved\n"[..]));
    assert_eq!(host.bytes("/w/a.smp").as_deref(), Some(&b"02AB12\n"[..]));
    assert_eq!(
        notices_shown(&workspace, cx).last().map(String::as_str),
        Some(
            "Tabs that do not match the record layout were not saved (:wa! to save anyway): a.smp"
        )
    );
    write_all(cx, "wa!");
    assert!(!cx.has_pending_prompt());
    assert_eq!(host.bytes("/w/a.smp").as_deref(), Some(&b"02AB1\n"[..]));
    // 形に合うタブを書くとき、全行を測るのは 1 度だけ（飛ばすかを決めるときに測った分で書く）
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.rewrite_text(|_| "02AB12\n".to_string(), window, cx);
        });
    });
    cx.run_until_parked();
    let lines = capture_log(|| write_all(cx, "wa"));
    let checks = lines
        .iter()
        .filter(|line| line.text.starts_with("records.save_checked"))
        .count();
    assert_eq!(checks, 1);
    assert_eq!(host.bytes("/w/a.smp").as_deref(), Some(&b"02AB12\n"[..]));
}

/// 本文のファイル `path`（書いたときの長さ `len`、読んでおいた先頭 `head`）を指すタブにする
fn with_text_file(mut session_tab: SessionTab, path: &str, len: u64, head: &str) -> SessionTab {
    let reference = crate::session::TextRef::new(path.to_string(), len);
    let file = crate::session::TextFile::new(PathBuf::from(path), reference, head);
    session_tab.text = Some(SessionText::File(file));
    session_tab
}

/// 戻したタブの本文は、選ばれたときにファイルから読む。それまでのタイトルは読んでおいた先頭で決める
#[gpui_kit::test]
fn a_restored_text_is_read_from_its_file_when_selected(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_session_text("/s/1.txt", b"one\n")
            .with_session_text("/s/2.txt", b"two\nrest\n"),
    );
    let tabs = vec![
        with_text_file(untitled(1, ""), "/s/1.txt", 4, "one\n"),
        with_text_file(untitled(2, ""), "/s/2.txt", 9, "two\n"),
    ];
    let (workspace, cx) = open_with(cx, &host, Some(session(tabs, 1)), without_vim());
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("one\n")
    );
    assert_eq!(labels(&workspace, cx)[1].0, "two");
    act(cx, SelectTab2);
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("two\nrest\n")
    );
    let messages = notices_shown(&workspace, cx);
    assert!(messages.is_empty(), "{messages:?}");
}

/// 本文のファイルがない無題のタブは、選ばれたら空で開いて知らせる（ほかのタブはそのまま戻る）
#[gpui_kit::test]
fn a_restored_untitled_tab_without_its_text_opens_empty_with_a_notice(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_session_text("/s/2.txt", b"two\n"));
    let tabs = vec![
        with_text_file(untitled(1, ""), "/s/1.txt", 4, "one\n"),
        with_text_file(untitled(2, ""), "/s/2.txt", 4, "two\n"),
    ];
    let (workspace, cx) = open_with(cx, &host, Some(session(tabs, 1)), without_vim());
    assert_eq!(tab_ids(&workspace, cx), [1, 2]);
    assert_eq!(selected_document_text(&workspace, cx).as_deref(), Some(""));
    let messages = notices_shown(&workspace, cx);
    assert!(
        messages
            .iter()
            .any(|text| text.contains("Cannot restore the text of this untitled tab")),
        "{messages:?}"
    );
    act(cx, SelectTab2);
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("two\n")
    );
}

/// 保存していない変更の本文を読めないファイルのタブは、ディスクのファイルを保存済みとして開いて知らせる
#[gpui_kit::test]
fn a_restored_file_tab_without_its_text_opens_the_file_with_a_notice(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", "on disk\n"));
    let mut edited = with_text_file(file(1, "/w/a.txt"), "/s/1.txt", 7, "edited\n");
    edited.snapshot.changes = Changes::Unsaved;
    let (workspace, cx) = open_with(cx, &host, Some(session(vec![edited], 1)), without_vim());
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("on disk\n")
    );
    assert_eq!(labels(&workspace, cx), [("a.txt".to_string(), false)]);
    let messages = notices_shown(&workspace, cx);
    assert!(
        messages
            .iter()
            .any(|text| text.contains("Cannot restore the unsaved changes of /w/a.txt")),
        "{messages:?}"
    );
}

/// 戻したタブの本文を今は読めなければ（ないのではない。一時的かもしれない）、タブは開かずに残し、ほかのタブを
/// 選んで知らせる。本文のファイルは指したままで、もう 1 度選ばれたら読み直す
#[gpui_kit::test]
fn a_restored_text_that_cannot_be_read_now_leaves_its_tab_unopened(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_session_text("/s/1.txt", b"one\n")
            .with_session_text("/s/2.txt", b"two\n"),
    );
    host.set_session_text_error("/s/1.txt", Some(std::io::ErrorKind::PermissionDenied));
    let tabs = vec![
        with_text_file(untitled(1, ""), "/s/1.txt", 4, "one\n"),
        with_text_file(untitled(2, ""), "/s/2.txt", 4, "two\n"),
    ];
    let (workspace, cx) = open_with(cx, &host, Some(session(tabs, 1)), without_vim());
    // 起動のときに読めなかったタブは、引数（ここではなし）を開き終えたときに知らせる
    open_arguments(&workspace, cx, &[]);
    assert_eq!(tab_ids(&workspace, cx), [1, 2]);
    assert_eq!(selected(&workspace, cx), 2);
    let messages = notices_shown(&workspace, cx);
    assert!(
        messages
            .iter()
            .any(|text| text.contains("Cannot read the saved text of one now")),
        "{messages:?}"
    );
    wait_for_persist(cx);
    let kept = host.last_session().unwrap().tabs[0].text.clone();
    assert!(
        matches!(&kept, Some(SessionText::File(file)) if file.path() == Path::new("/s/1.txt")),
        "{kept:?}"
    );
    host.set_session_text_error("/s/1.txt", None);
    act(cx, SelectTab1);
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("one\n")
    );
}

/// 今は読めない本文のタブのあとで選んだタブも開けずに閉じたら、今は読めないタブには戻らない（同じ知らせを
/// 並べず、同じ本文を読み直さない）。ほかに選べるタブがなければ、空の無題のタブを開いて選ぶ
#[gpui_kit::test]
fn a_tab_whose_text_cannot_be_read_now_is_not_tried_twice(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_session_text("/s/1.txt", b"one\n"));
    host.set_session_text_error("/s/1.txt", Some(std::io::ErrorKind::PermissionDenied));
    let tabs = vec![
        with_text_file(untitled(1, ""), "/s/1.txt", 4, "one\n"),
        file(2, "/w/gone.txt"),
    ];
    let (workspace, cx) = open_with(cx, &host, Some(session(tabs, 1)), without_vim());
    // 起動のときに読めなかったタブは、引数（ここではなし）を開き終えたときに知らせる
    open_arguments(&workspace, cx, &[]);
    assert_eq!(host.session_text_reads("/s/1.txt"), 1);
    let ids = tab_ids(&workspace, cx);
    assert_eq!(ids.len(), 2, "{ids:?}");
    assert_eq!(ids[0], 1);
    assert_eq!(selected(&workspace, cx), ids[1]);
    assert_eq!(selected_document_text(&workspace, cx).as_deref(), Some(""));
    let shown = notices_shown(&workspace, cx).join("\n");
    assert_eq!(
        shown
            .matches("Cannot read the saved text of one now")
            .count(),
        1,
        "{shown}"
    );
    assert!(shown.contains("/w/gone.txt"), "{shown}");
}

/// 今は読めない本文のタブしかなければ、そのタブを残したまま空の無題のタブを開いて選ぶ
#[gpui_kit::test]
fn a_lone_tab_whose_text_cannot_be_read_now_stays_beside_a_new_untitled_tab(
    cx: &mut TestAppContext,
) {
    let host = Arc::new(MemoryHost::default().with_session_text("/s/1.txt", b"one\n"));
    host.set_session_text_error("/s/1.txt", Some(std::io::ErrorKind::PermissionDenied));
    let tabs = vec![with_text_file(untitled(1, ""), "/s/1.txt", 4, "one\n")];
    let (workspace, cx) = open_with(cx, &host, Some(session(tabs, 1)), without_vim());
    let ids = tab_ids(&workspace, cx);
    assert_eq!(ids.len(), 2, "{ids:?}");
    assert_eq!(ids[0], 1);
    assert_eq!(selected(&workspace, cx), ids[1]);
    assert_eq!(selected_document_text(&workspace, cx).as_deref(), Some(""));
}

/// セッションを戻したことは、戻したタブの数とまだ読み込んでいないタブの数を `info` の行に書く。今は読めない
/// 本文のタブは、タブの番号だけを `warn` の行に書く。タブの名前（本文の始め）とフォルダの名前は、trace でない
/// 行に出ない
#[gpui_kit::test]
fn restoring_the_session_logs_counts_and_postponed_tabs_without_names(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_session_text("/s/1.txt", b"secret memo\n")
            .with_file("/w/secret-dir/a.txt", "a\n")
            .with_file("/w/secret-dir/b.txt", "b\n"),
    );
    host.set_session_text_error("/s/1.txt", Some(std::io::ErrorKind::PermissionDenied));
    let tabs = vec![
        with_text_file(untitled(1, ""), "/s/1.txt", 12, "secret memo\n"),
        file(2, "/w/secret-dir/a.txt"),
        file(3, "/w/secret-dir/b.txt"),
    ];
    let mut ids = Vec::new();
    let lines = capture_log(|| {
        let (workspace, cx) = open_with(cx, &host, Some(session(tabs, 1)), without_vim());
        ids = tab_ids(&workspace, cx);
    });
    assert_eq!(ids, [1, 2, 3]);
    let texts: Vec<(log::Level, &str)> = lines
        .iter()
        .filter(|line| {
            line.text.starts_with("session.restored") || line.text.starts_with("session.tab_")
        })
        .map(|line| (line.level, line.text.as_str()))
        .collect();
    assert_eq!(
        texts,
        [
            (log::Level::Warn, "session.tab_postponed tab=1"),
            (log::Level::Info, "session.restored tabs=3 deferred=2"),
        ]
    );
    let leaks: Vec<_> = lines
        .iter()
        .filter(|line| line.level != log::Level::Trace && line.text.contains("secret"))
        .collect();
    assert!(leaks.is_empty(), "{leaks:#?}");
}

/// 戻したタブの本文が壊れていたら、本文のファイルを `session.broken/` へ移してから開き、移した先を知らせる
#[gpui_kit::test]
fn a_damaged_restored_text_is_kept_aside_when_its_tab_opens(cx: &mut TestAppContext) {
    let saved = "/data/session/o/1-1.txt";
    let host = Arc::new(MemoryHost::default().with_session_text(saved, b"on"));
    let tabs = vec![with_text_file(untitled(1, ""), saved, 4, "on")];
    let (workspace, cx) = open_with(cx, &host, Some(session(tabs, 1)), without_vim());
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("on")
    );
    // 移す先は置き場と同じ決め方で作る（開発のビルドでは `session.broken` の名前が違う）
    let kept = crate::session::kept_text_path(std::path::Path::new(saved))
        .expect("a saved text in the data folder")
        .display()
        .to_string();
    assert_eq!(host.kept_session_text(&kept).as_deref(), Some(&b"on"[..]));
    let messages = notices_shown(&workspace, cx);
    assert!(
        messages
            .iter()
            .any(|text| text.contains(&format!("kept in {kept}"))),
        "{messages:?}"
    );
}

/// 戻したファイルのタブの本文が壊れていて、ディスクのファイルも開けないときは、本文を移した先と、ファイルを開け
/// ないことの両方を知らせる
#[gpui_kit::test]
fn a_damaged_restored_text_of_a_missing_file_tells_both(cx: &mut TestAppContext) {
    let saved = "/data/session/o/1-1.txt";
    let host = Arc::new(
        MemoryHost::default()
            .with_session_text(saved, b"on")
            .with_file("/w/a.txt", "a\n"),
    );
    let tabs = vec![
        file(1, "/w/a.txt"),
        with_text_file(file(2, "/w/gone.txt"), saved, 4, "on"),
    ];
    let (workspace, cx) = open_with(cx, &host, Some(session(tabs, 1)), without_vim());
    act(cx, SelectTab2);
    assert_eq!(tab_ids(&workspace, cx), [1]);
    let kept = crate::session::kept_text_path(std::path::Path::new(saved))
        .expect("a saved text in the data folder")
        .display()
        .to_string();
    assert_eq!(host.kept_session_text(&kept).as_deref(), Some(&b"on"[..]));
    let messages = notices_shown(&workspace, cx).join("\n");
    assert!(messages.contains(&format!("kept in {kept}")), "{messages}");
    assert!(
        messages.contains("Cannot restore the tab for /w/gone.txt"),
        "{messages}"
    );
}
