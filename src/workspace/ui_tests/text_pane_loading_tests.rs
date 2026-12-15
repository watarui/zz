//! テキストのタブ（設定 `text_pane`）で開くときの、ファイルを開く途中と、戻したタブ（後回しのタブ）を読む途中。
//!
//! 文書の画面で開くときの同じ場面は `deferred_loading_tests`・`held_lane_tests`・`populate_tests` にある。ここでは、
//! 読み終えたらテキストのタブになり、`:wa` と比べる相手にしたときも、読み終えたテキストのタブで書く・比べることを
//! 確かめる。読むのを待たせるのは [`MemoryHost::hold_lane`]（読むファイルのレーンと、セッションの本文のファイルの
//! フォルダ `/s` のレーン）。

use std::sync::Arc;

use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::app::document::{Changes, KnownDisk};
use zz_core::app::tabs::TabId;

use super::deferred_loading_tests::{compare_with_tab, edited, host, release_reads, run_command};
use super::{file, last_notice, open_with, selected, selected_diff, session, tab_ids, untitled};
use crate::host::Session;
use crate::host::memory::MemoryHost;
use crate::tab_content::TabContent;
use crate::text_tab::testing::text_pane_config;
use crate::workspace::Workspace;
use crate::workspace::tab_slot::TabSlot;

/// タブに載せているものの種類
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// テキストのタブ
    Text,
    /// 文書の画面
    Document,
    /// 差分のタブ
    Diff,
    /// まだ画面を作っていない後回しのタブ
    NotYetCreated,
}

/// タブ `id` に載せているものの種類
fn kind(workspace: &Entity<Workspace>, cx: &mut VisualTestContext, id: u128) -> Option<Kind> {
    workspace.read_with(cx, |workspace, _| {
        let slot = workspace.slots.get(&TabId::new(id))?;
        Some(match slot {
            TabSlot::Deferred(_) => Kind::NotYetCreated,
            TabSlot::Shown { content, .. } | TabSlot::Loading { content, .. } => match content {
                TabContent::Text(_) => Kind::Text,
                TabContent::Document(_) => Kind::Document,
                TabContent::Diff(_) => Kind::Diff,
            },
        })
    })
}

/// タブ `id` のテキストのタブの中身
fn text_of(workspace: &Entity<Workspace>, cx: &mut VisualTestContext, id: u128) -> Option<String> {
    workspace.read_with(cx, |workspace, cx| {
        match workspace.content(TabId::new(id))? {
            TabContent::Text(tab) => Some(tab.read(cx).text()),
            TabContent::Document(_) | TabContent::Diff(_) => None,
        }
    })
}

/// テキストのタブで開くウインドウ（Vim のキー）を、セッション `session` から開く
fn open_text_pane<'a>(
    cx: &'a mut TestAppContext,
    host: &Arc<MemoryHost>,
    session: Option<Session>,
) -> (Entity<Workspace>, &'a mut VisualTestContext) {
    open_with(cx, host, session, text_pane_config())
}

// MARK: 読み終えてから書く（`:wa`）

/// `:wa` は、まだ読んでいない戻したタブを裏で読み、テキストのタブにしてから書く（選ばない）
#[gpui_kit::test]
fn write_all_writes_a_restored_tab_as_a_text_tab_once_read(cx: &mut TestAppContext) {
    let host = host();
    let session = session(
        vec![
            file(1, "/w/a.txt"),
            edited(&host, 2, "/w/b.txt", "changed\n"),
        ],
        1,
    );
    let (workspace, cx) = open_text_pane(cx, &host, Some(session));
    assert_eq!(kind(&workspace, cx, 2), Some(Kind::NotYetCreated));
    host.hold_lane("/s");
    run_command(cx, "wa");
    assert_eq!(host.bytes("/w/b.txt").as_deref(), Some(&b"beta\n"[..]));
    release_reads(&host, &["/s"], cx);
    assert_eq!(host.bytes("/w/b.txt").as_deref(), Some(&b"changed\n"[..]));
    assert_eq!(kind(&workspace, cx, 2), Some(Kind::Text));
    assert_eq!(text_of(&workspace, cx, 2).as_deref(), Some("changed\n"));
    assert_eq!(selected(&workspace, cx), 1);
    assert_eq!(last_notice(&workspace, cx), None);
}

/// `:wa` で読み終えてから書くテキストのタブも、戻したあとにほかで書き換えられていれば書かずに飛ばし、ほかの
/// 飛ばしたタブとまとめて知らせる。`:wa!` は上書きする
#[gpui_kit::test]
fn write_all_skips_a_restored_text_tab_whose_file_changed_elsewhere(cx: &mut TestAppContext) {
    let host = host();
    let mut edited = file(2, "/w/a.txt");
    edited.snapshot.changes = Changes::Unsaved;
    edited.snapshot.disk = KnownDisk::from(host.stamp("/w/a.txt"));
    edited.text = Some("unsaved\n".into());
    let session = session(vec![untitled(1, ""), edited], 1);
    let (workspace, cx) = open_text_pane(cx, &host, Some(session));
    host.write_file("/w/a.txt", "from vim\n");
    run_command(cx, "wa");
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(&b"from vim\n"[..]));
    assert_eq!(kind(&workspace, cx, 2), Some(Kind::Text));
    assert_eq!(
        last_notice(&workspace, cx).as_deref(),
        Some("Files changed elsewhere were not saved (:wa! to overwrite): a.txt")
    );
    run_command(cx, "wa!");
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(&b"unsaved\n"[..]));
}

/// `:wqa` で、まだ読んでいない戻したタブに保存していない変更があっても、尋ねずに読み終えてテキストのタブで
/// 書き終えるのを待ち、書けたら閉じる
#[gpui_kit::test]
fn write_quit_all_waits_for_a_restored_text_tab_to_be_read_and_written(cx: &mut TestAppContext) {
    let host = host();
    let session = session(
        vec![
            file(1, "/w/a.txt"),
            edited(&host, 2, "/w/b.txt", "changed\n"),
        ],
        1,
    );
    let (workspace, cx) = open_text_pane(cx, &host, Some(session));
    host.hold_lane("/s");
    run_command(cx, "wqa");
    assert!(!cx.has_pending_prompt(), "{:?}", cx.pending_prompt());
    assert_eq!(tab_ids(&workspace, cx), [2]);
    drop(workspace);
    release_reads(&host, &["/s"], cx);
    assert!(!cx.has_pending_prompt(), "{:?}", cx.pending_prompt());
    assert_eq!(host.bytes("/w/b.txt").as_deref(), Some(&b"changed\n"[..]));
    assert_eq!(cx.windows(), Vec::<gpui_kit::AnyWindowHandle>::new());
}

/// `:wqa` で読み終えて書こうとしたテキストのタブが書けなかったら、そこで尋ねる
#[gpui_kit::test]
fn write_quit_all_asks_when_the_restored_text_tab_cannot_be_written(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", "alpha\n")
            .with_file("/w/b.txt", "beta\n")
            .with_unwritable("/w/b.txt"),
    );
    let session = session(
        vec![
            file(1, "/w/a.txt"),
            edited(&host, 2, "/w/b.txt", "changed\n"),
        ],
        1,
    );
    let (workspace, cx) = open_text_pane(cx, &host, Some(session));
    host.hold_lane("/s");
    run_command(cx, "wqa");
    assert!(!cx.has_pending_prompt(), "{:?}", cx.pending_prompt());
    release_reads(&host, &["/s"], cx);
    assert_eq!(
        cx.pending_prompt().map(|(message, _)| message),
        Some("Close \"b.txt\"?".to_string())
    );
    cx.simulate_prompt_answer("Cancel");
    cx.run_until_parked();
    assert_eq!(tab_ids(&workspace, cx), [2]);
    assert_eq!(kind(&workspace, cx, 2), Some(Kind::Text));
}

// MARK: 読み終えてから比べる

/// ほかのタブと比べるとき、相手がまだ読んでいない戻したタブなら、裏で読んでテキストのタブにしてから差分を開く
#[gpui_kit::test]
fn comparing_with_a_restored_tab_opens_the_diff_with_its_text_tab_once_read(
    cx: &mut TestAppContext,
) {
    let host = host();
    let session = session(vec![file(1, "/w/a.txt"), file(2, "/w/b.txt")], 1);
    let (workspace, cx) = open_text_pane(cx, &host, Some(session));
    host.hold_lane("/w/b.txt");
    compare_with_tab(&workspace, cx, 2);
    assert_eq!(tab_ids(&workspace, cx), [1, 2]);
    release_reads(&host, &["/w/b.txt"], cx);
    assert_eq!(kind(&workspace, cx, 2), Some(Kind::Text));
    let diff = selected_diff(&workspace, cx).expect("the diff tab is selected");
    let (old, new) = diff.read_with(cx, |view, _| {
        (view.diff().old().clone(), view.diff().new_side().clone())
    });
    assert_eq!((&*old.text, &*new.text), ("beta\n", "alpha\n"));
}
