//! 閉じたタブを開き直す（`ReopenClosedTab`）。
//!
//! 覚える規則（新しい順・同じファイルは 1 つ・上限）は `zz-core` の `app::closed` のテストにある。
//! ここでは、どのタブを覚えるか（ファイルのあるタブだけ。まだ画面を作っていないタブも）・まとめて閉じたときの順・
//! 開き直せないときの知らせ・キーが Vim と表表示に取られないこと・一覧がウインドウごとに分かれていることを確かめる。

use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::{AnyWindowHandle, Entity, TestAppContext, VisualTestContext};
use zz_core::config::AppConfig;

use super::{
    act, file, input, last_notice, open, open_path, open_with, palette_open, pinned, press,
    primary, select_tab, selected_document_text, selected_path, session, tab_ids, untitled,
    with_vim, without_vim,
};
use crate::actions::{
    CloseOtherTabs, CloseTab, CloseTabsToRight, CompareWithClipboard, NewTab, OpenFind,
    ReopenClosedTab, SaveAs, ToggleSearchEverywhere,
};
use crate::host::memory::MemoryHost;
use crate::test_support::set_clipboard;
use crate::workspace::Workspace;

const NOTHING: &str = "No closed tab to reopen";

/// `/w/a.txt` `/w/b.txt` `/w/c.txt` を持つ外界
fn three_files() -> Arc<MemoryHost> {
    Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", "alpha\n")
            .with_file("/w/b.txt", "beta\n")
            .with_file("/w/c.txt", "gamma\n"),
    )
}

/// 開いているファイル（タブの並びの順。無題のタブと差分は除く）
fn open_files(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<PathBuf> {
    workspace.read_with(cx, |workspace, cx| {
        workspace
            .slots_in_order()
            .filter_map(|(_, slot)| slot.path(cx))
            .collect()
    })
}

fn paths(names: &[&str]) -> Vec<PathBuf> {
    names.iter().map(PathBuf::from).collect()
}

/// 選んでいるタブが表表示か（表のカーソルがある）
fn shows_table(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> bool {
    workspace.read_with(cx, |workspace, cx| {
        workspace
            .selected_document()
            .is_some_and(|view| !view.read(cx).summary(cx).contains("table=-"))
    })
}

#[gpui_kit::test]
fn a_closed_file_tab_is_reopened_and_selected(cx: &mut TestAppContext) {
    let host = three_files();
    let (workspace, cx) = open(cx, &host, None);
    open_path(&workspace, cx, "/w/a.txt");
    open_path(&workspace, cx, "/w/b.txt");
    act(cx, CloseTab);
    assert_eq!(open_files(&workspace, cx), paths(&["/w/a.txt"]));
    act(cx, ReopenClosedTab);
    assert_eq!(open_files(&workspace, cx), paths(&["/w/a.txt", "/w/b.txt"]));
    assert_eq!(
        selected_path(&workspace, cx),
        Some(PathBuf::from("/w/b.txt"))
    );
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("beta\n")
    );
}

/// 2 つ閉じたら、あとに閉じたものから戻る。戻し終えたら知らせる
#[gpui_kit::test]
fn two_closed_tabs_come_back_newest_first(cx: &mut TestAppContext) {
    let host = three_files();
    let (workspace, cx) = open(cx, &host, None);
    open_path(&workspace, cx, "/w/a.txt");
    open_path(&workspace, cx, "/w/b.txt");
    act(cx, CloseTab);
    act(cx, CloseTab);
    assert_eq!(open_files(&workspace, cx), paths(&[]));
    act(cx, ReopenClosedTab);
    assert_eq!(
        selected_path(&workspace, cx),
        Some(PathBuf::from("/w/a.txt"))
    );
    act(cx, ReopenClosedTab);
    assert_eq!(
        selected_path(&workspace, cx),
        Some(PathBuf::from("/w/b.txt"))
    );
    assert_eq!(last_notice(&workspace, cx), None);
    act(cx, ReopenClosedTab);
    assert_eq!(last_notice(&workspace, cx).as_deref(), Some(NOTHING));
    assert_eq!(open_files(&workspace, cx), paths(&["/w/a.txt", "/w/b.txt"]));
}

/// 閉じたあとに自分で開き直していたファイルは飛ばして、その前に閉じたものを開く
#[gpui_kit::test]
fn a_file_that_is_already_open_is_skipped(cx: &mut TestAppContext) {
    let host = three_files();
    let (workspace, cx) = open(cx, &host, None);
    open_path(&workspace, cx, "/w/a.txt");
    act(cx, CloseTab);
    open_path(&workspace, cx, "/w/b.txt");
    act(cx, CloseTab);
    open_path(&workspace, cx, "/w/b.txt");
    act(cx, ReopenClosedTab);
    assert_eq!(
        selected_path(&workspace, cx),
        Some(PathBuf::from("/w/a.txt"))
    );
    assert_eq!(open_files(&workspace, cx), paths(&["/w/b.txt", "/w/a.txt"]));
    // 飛ばしたものは残っていない
    act(cx, ReopenClosedTab);
    assert_eq!(last_notice(&workspace, cx).as_deref(), Some(NOTHING));
}

/// 同じファイルを 2 度閉じても、戻るのは 1 回（覚える規則そのものは Core のテスト）
#[gpui_kit::test]
fn a_file_closed_twice_comes_back_once(cx: &mut TestAppContext) {
    let host = three_files();
    let (workspace, cx) = open(cx, &host, None);
    open_path(&workspace, cx, "/w/a.txt");
    act(cx, CloseTab);
    open_path(&workspace, cx, "/w/a.txt");
    act(cx, CloseTab);
    act(cx, ReopenClosedTab);
    assert_eq!(open_files(&workspace, cx), paths(&["/w/a.txt"]));
    assert_eq!(last_notice(&workspace, cx), None);
    act(cx, ReopenClosedTab);
    assert_eq!(last_notice(&workspace, cx).as_deref(), Some(NOTHING));
    assert_eq!(open_files(&workspace, cx), paths(&["/w/a.txt"]));
}

/// 無題のタブは覚えない
#[gpui_kit::test]
fn an_untitled_tab_is_not_remembered(cx: &mut TestAppContext) {
    let host = three_files();
    let (workspace, cx) = open(cx, &host, None);
    act(cx, NewTab);
    act(cx, CloseTab);
    assert_eq!(tab_ids(&workspace, cx).len(), 1);
    act(cx, ReopenClosedTab);
    assert_eq!(tab_ids(&workspace, cx).len(), 1);
    assert_eq!(last_notice(&workspace, cx).as_deref(), Some(NOTHING));
}

/// 差分のタブは覚えない
#[gpui_kit::test]
fn a_diff_tab_is_not_remembered(cx: &mut TestAppContext) {
    let host = three_files();
    let (workspace, cx) = open(cx, &host, None);
    open_path(&workspace, cx, "/w/a.txt");
    set_clipboard(cx, "other\n");
    act(cx, CompareWithClipboard);
    assert_eq!(tab_ids(&workspace, cx).len(), 3);
    act(cx, CloseTab);
    assert_eq!(tab_ids(&workspace, cx).len(), 2);
    act(cx, ReopenClosedTab);
    assert_eq!(tab_ids(&workspace, cx).len(), 2);
    assert_eq!(last_notice(&workspace, cx).as_deref(), Some(NOTHING));
}

/// 何も閉じていなければ知らせるだけ
#[gpui_kit::test]
fn nothing_to_reopen_is_reported(cx: &mut TestAppContext) {
    let host = three_files();
    let (workspace, cx) = open(cx, &host, None);
    act(cx, ReopenClosedTab);
    assert_eq!(tab_ids(&workspace, cx).len(), 1);
    assert_eq!(last_notice(&workspace, cx).as_deref(), Some(NOTHING));
}

/// 「ほかを閉じる」は左から順に積むので、開き直すと右のものから戻る。
/// セッションから戻して、まだ画面を作っていないタブを閉じたときも覚える
#[gpui_kit::test]
fn tabs_closed_together_come_back_from_the_right_even_if_never_shown(cx: &mut TestAppContext) {
    let host = three_files();
    let session = session(
        vec![
            untitled(1, ""),
            file(2, "/w/a.txt"),
            file(3, "/w/b.txt"),
            file(4, "/w/c.txt"),
        ],
        1,
    );
    let (workspace, cx) = open(cx, &host, Some(session));
    act(cx, CloseOtherTabs);
    assert_eq!(tab_ids(&workspace, cx), [1]);
    // 一度も選んでいないので、読んでもいない
    assert_eq!(host.loads(&PathBuf::from("/w/c.txt")), 0);
    for expected in ["/w/c.txt", "/w/b.txt", "/w/a.txt"] {
        act(cx, ReopenClosedTab);
        assert_eq!(selected_path(&workspace, cx), Some(PathBuf::from(expected)));
    }
    assert_eq!(
        open_files(&workspace, cx),
        paths(&["/w/c.txt", "/w/b.txt", "/w/a.txt"])
    );
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("alpha\n")
    );
}

/// 「すべて閉じる」（Vim の `:qa`）のあとも、右のものから順に戻る
#[gpui_kit::test]
fn tabs_closed_by_quit_all_come_back_in_order(cx: &mut TestAppContext) {
    let host = three_files();
    let session = session(vec![pinned(untitled(1, "keep"))], 1);
    let (workspace, cx) = open_with(cx, &host, Some(session), with_vim());
    open_path(&workspace, cx, "/w/a.txt");
    open_path(&workspace, cx, "/w/b.txt");
    open_path(&workspace, cx, "/w/c.txt");
    press(cx, ":");
    input(cx, "qa");
    press(cx, "enter");
    assert_eq!(tab_ids(&workspace, cx), [1]);
    for expected in ["/w/c.txt", "/w/b.txt", "/w/a.txt"] {
        act(cx, ReopenClosedTab);
        assert_eq!(selected_path(&workspace, cx), Some(PathBuf::from(expected)));
    }
    act(cx, ReopenClosedTab);
    assert_eq!(last_notice(&workspace, cx).as_deref(), Some(NOTHING));
}

/// 保存していない変更を捨てて閉じたタブは、ディスクの中身で開く
#[gpui_kit::test]
fn a_tab_closed_with_unsaved_changes_reopens_from_the_disk(cx: &mut TestAppContext) {
    let host = three_files();
    let (workspace, cx) = open_with(cx, &host, None, without_vim());
    open_path(&workspace, cx, "/w/a.txt");
    input(cx, "x");
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("xalpha\n")
    );
    act(cx, CloseTab);
    assert!(cx.has_pending_prompt());
    // 取り消したら閉じていないので、覚えない
    cx.simulate_prompt_answer("Cancel");
    cx.run_until_parked();
    act(cx, ReopenClosedTab);
    assert_eq!(last_notice(&workspace, cx).as_deref(), Some(NOTHING));
    act(cx, CloseTab);
    cx.simulate_prompt_answer("Close");
    cx.run_until_parked();
    assert_eq!(open_files(&workspace, cx), paths(&[]));
    act(cx, ReopenClosedTab);
    assert_eq!(
        selected_path(&workspace, cx),
        Some(PathBuf::from("/w/a.txt"))
    );
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("alpha\n")
    );
}

/// ファイルが消えていたら、ふつうに開けなかったときと同じく知らせて、その項目は忘れる
#[gpui_kit::test]
fn a_file_that_is_gone_is_reported_and_forgotten(cx: &mut TestAppContext) {
    let host = three_files();
    let (workspace, cx) = open(cx, &host, None);
    open_path(&workspace, cx, "/w/a.txt");
    act(cx, CloseTab);
    open_path(&workspace, cx, "/w/b.txt");
    act(cx, CloseTab);
    host.remove_file("/w/b.txt");
    act(cx, ReopenClosedTab);
    assert_eq!(open_files(&workspace, cx), paths(&[]));
    let message = last_notice(&workspace, cx).unwrap_or_default();
    assert!(message.starts_with("Cannot open /w/b.txt"), "{message}");
    // 次は、その前に閉じたもの
    act(cx, ReopenClosedTab);
    assert_eq!(
        selected_path(&workspace, cx),
        Some(PathBuf::from("/w/a.txt"))
    );
}

/// キー（macOS は Cmd-Shift-T、Linux は Ctrl-Shift-T）は、Vim の Normal でも、Vim を使わなくても効く。
/// Linux では修飾キーが Ctrl なので、Vim が Shift を落として `Ctrl-T` として取ると効かなくなる
#[gpui_kit::test]
fn the_key_reopens_in_vim_normal_mode_and_without_vim(cx: &mut TestAppContext) {
    for config in [with_vim(), without_vim()] {
        let host = three_files();
        let (workspace, cx) = open_with(cx, &host, None, config);
        open_path(&workspace, cx, "/w/a.txt");
        open_path(&workspace, cx, "/w/b.txt");
        press(cx, &primary("w"));
        assert_eq!(open_files(&workspace, cx), paths(&["/w/a.txt"]));
        press(cx, &primary("shift-t"));
        assert_eq!(open_files(&workspace, cx), paths(&["/w/a.txt", "/w/b.txt"]));
        assert_eq!(
            selected_path(&workspace, cx),
            Some(PathBuf::from("/w/b.txt"))
        );
        assert_eq!(
            selected_document_text(&workspace, cx).as_deref(),
            Some("beta\n")
        );
    }
}

/// 表表示（CSV）にフォーカスがあっても、キーは表に取られない
#[gpui_kit::test]
fn the_key_reopens_from_the_table_view(cx: &mut TestAppContext) {
    for config in [with_vim(), without_vim()] {
        let host = Arc::new(
            MemoryHost::default()
                .with_file("/w/a.txt", "alpha\n")
                .with_file("/w/t.csv", "a,b\n1,2\n"),
        );
        let (workspace, cx) = open_with(cx, &host, None, config);
        open_path(&workspace, cx, "/w/t.csv");
        open_path(&workspace, cx, "/w/a.txt");
        press(cx, &primary("w"));
        assert!(shows_table(&workspace, cx));
        press(cx, &primary("shift-t"));
        assert_eq!(
            selected_path(&workspace, cx),
            Some(PathBuf::from("/w/a.txt"))
        );
        assert_eq!(
            selected_document_text(&workspace, cx).as_deref(),
            Some("alpha\n")
        );
        // 表のタブを閉じて、表表示のまま開き直す
        press(cx, &primary("w"));
        press(cx, &primary("w"));
        assert_eq!(open_files(&workspace, cx), paths(&[]));
        press(cx, &primary("shift-t"));
        assert!(shows_table(&workspace, cx));
        assert_eq!(
            selected_path(&workspace, cx),
            Some(PathBuf::from("/w/t.csv"))
        );
    }
}

/// 無題のタブ（選んでいる）と `a` `b` `c` を開き、`dirty` のファイルに 1 文字足して、無題のタブに戻る
fn with_unsaved<'a>(
    cx: &'a mut TestAppContext,
    host: &Arc<MemoryHost>,
    dirty: &[&str],
) -> (Entity<Workspace>, &'a mut VisualTestContext) {
    let session = session(
        vec![
            untitled(1, ""),
            file(2, "/w/a.txt"),
            file(3, "/w/b.txt"),
            file(4, "/w/c.txt"),
        ],
        1,
    );
    let (workspace, cx) = open_with(cx, host, Some(session), without_vim());
    for path in dirty {
        open_path(&workspace, cx, path);
        input(cx, "x");
    }
    select_tab(&workspace, cx, 1);
    assert_eq!(tab_ids(&workspace, cx), [1, 2, 3, 4]);
    (workspace, cx)
}

/// 開き直せるだけ開き直して、開いた順のパスを返す
fn reopen_all(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<PathBuf> {
    let mut reopened = Vec::new();
    loop {
        act(cx, ReopenClosedTab);
        if last_notice(workspace, cx).as_deref() == Some(NOTHING) {
            return reopened;
        }
        reopened.extend(selected_path(workspace, cx));
    }
}

/// まとめて閉じるとき、変更のないタブは先に閉じ、変更のあるタブは確かめてから閉じる。
/// それでも、開き直す順はタブの並びの右から（閉じた時の前後ではなく）
#[gpui_kit::test]
fn tabs_closed_together_after_a_confirmation_come_back_from_the_right(cx: &mut TestAppContext) {
    let host = three_files();
    let (workspace, cx) = with_unsaved(cx, &host, &["/w/a.txt", "/w/c.txt"]);
    act(cx, CloseOtherTabs);
    // 変更のない `b` だけ先に閉じる
    assert_eq!(tab_ids(&workspace, cx), [1, 2, 4]);
    assert!(cx.has_pending_prompt());
    cx.simulate_prompt_answer("Close");
    cx.run_until_parked();
    assert_eq!(tab_ids(&workspace, cx), [1]);
    assert_eq!(
        reopen_all(&workspace, cx),
        paths(&["/w/c.txt", "/w/b.txt", "/w/a.txt"])
    );
}

/// 確かめるタブが 1 つだけのとき（そのタブの名前で尋ねる）も、開き直す順は右から
#[gpui_kit::test]
fn a_single_confirmed_tab_among_tabs_closed_together_keeps_its_place(cx: &mut TestAppContext) {
    let host = three_files();
    let (workspace, cx) = with_unsaved(cx, &host, &["/w/b.txt"]);
    act(cx, CloseOtherTabs);
    assert_eq!(tab_ids(&workspace, cx), [1, 3]);
    cx.simulate_prompt_answer("Close");
    cx.run_until_parked();
    assert_eq!(tab_ids(&workspace, cx), [1]);
    assert_eq!(
        reopen_all(&workspace, cx),
        paths(&["/w/c.txt", "/w/b.txt", "/w/a.txt"])
    );
}

/// 確認を取り消したら、先に閉じた（変更のない）タブだけを覚えている。順は右から
#[gpui_kit::test]
fn cancelling_the_confirmation_remembers_only_the_tabs_that_closed(cx: &mut TestAppContext) {
    let host = three_files();
    let (workspace, cx) = with_unsaved(cx, &host, &["/w/b.txt"]);
    act(cx, CloseOtherTabs);
    cx.simulate_prompt_answer("Cancel");
    cx.run_until_parked();
    assert_eq!(tab_ids(&workspace, cx), [1, 3]);
    assert_eq!(reopen_all(&workspace, cx), paths(&["/w/c.txt", "/w/a.txt"]));
}

/// 確認が出ている間にほかのタブを閉じても、まとめて閉じたタブは閉じ終えた時にまとめて積み、右から戻る。
/// 確認の間に閉じたタブは、まとめて閉じたタブより前に閉じたものとして、そのあとに戻る
#[gpui_kit::test]
fn a_tab_closed_while_confirming_comes_back_after_the_tabs_closed_together(
    cx: &mut TestAppContext,
) {
    let host = three_files();
    let (workspace, cx) = with_unsaved(cx, &host, &["/w/b.txt"]);
    select_tab(&workspace, cx, 2);
    act(cx, CloseTabsToRight);
    // 変更のない `c` だけ先に閉じ、`b` は確かめている
    assert_eq!(tab_ids(&workspace, cx), [1, 2, 3]);
    assert!(cx.has_pending_prompt());
    // 確かめている間に、選んでいる `a` を閉じる
    act(cx, CloseTab);
    assert_eq!(tab_ids(&workspace, cx), [1, 3]);
    cx.simulate_prompt_answer("Close");
    cx.run_until_parked();
    assert_eq!(tab_ids(&workspace, cx), [1]);
    assert_eq!(
        reopen_all(&workspace, cx),
        paths(&["/w/c.txt", "/w/b.txt", "/w/a.txt"])
    );
}

/// 閉じたタブの一覧はウインドウごと: ほかのウインドウで閉じたタブは開き直さない
#[gpui_kit::test]
fn each_window_reopens_only_the_tabs_closed_in_it(cx: &mut TestAppContext) {
    let host = three_files();
    let mut other = cx.clone();
    let (first, first_cx) = open(cx, &host, None);
    let (second, second_cx) = open(&mut other, &host, None);
    open_path(&first, first_cx, "/w/a.txt");
    act(first_cx, CloseTab);
    // 2 つ目のウインドウでは、何も閉じていない
    act(second_cx, ReopenClosedTab);
    assert_eq!(last_notice(&second, second_cx).as_deref(), Some(NOTHING));
    assert_eq!(open_files(&second, second_cx), paths(&[]));
    open_path(&second, second_cx, "/w/b.txt");
    act(second_cx, CloseTab);
    // それぞれ、自分で閉じたものだけが戻る
    assert_eq!(reopen_all(&first, first_cx), paths(&["/w/a.txt"]));
    assert_eq!(open_files(&first, first_cx), paths(&["/w/a.txt"]));
    // 2 つ目のウインドウには前の知らせが残っているので、`reopen_all` は使わない
    act(second_cx, ReopenClosedTab);
    assert_eq!(
        selected_path(&second, second_cx),
        Some(PathBuf::from("/w/b.txt"))
    );
    act(second_cx, ReopenClosedTab);
    assert_eq!(open_files(&second, second_cx), paths(&["/w/b.txt"]));
}

/// 「右を閉じる」も左から順に積むので、開き直すと右のものから戻る
#[gpui_kit::test]
fn tabs_closed_to_the_right_come_back_from_the_right(cx: &mut TestAppContext) {
    let host = three_files();
    let session = session(
        vec![
            file(1, "/w/a.txt"),
            file(2, "/w/b.txt"),
            file(3, "/w/c.txt"),
        ],
        1,
    );
    let (workspace, cx) = open(cx, &host, Some(session));
    act(cx, CloseTabsToRight);
    assert_eq!(open_files(&workspace, cx), paths(&["/w/a.txt"]));
    assert_eq!(reopen_all(&workspace, cx), paths(&["/w/c.txt", "/w/b.txt"]));
    assert_eq!(
        open_files(&workspace, cx),
        paths(&["/w/a.txt", "/w/c.txt", "/w/b.txt"])
    );
}

/// 別の名前（シンボリックリンク）で開いて閉じたタブは、その名前のまま開き直す
#[gpui_kit::test]
fn a_tab_opened_through_a_symlink_is_reopened_by_the_same_name(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", "alpha\n")
            .with_symlink("/w/link.txt", "/w/a.txt"),
    );
    let (workspace, cx) = open(cx, &host, None);
    open_path(&workspace, cx, "/w/link.txt");
    act(cx, CloseTab);
    act(cx, ReopenClosedTab);
    assert_eq!(
        selected_path(&workspace, cx),
        Some(PathBuf::from("/w/link.txt"))
    );
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("alpha\n")
    );
}

/// 閉じたファイルを別の名前（シンボリックリンク・`..` 入り）で開いていたら、同じファイルなので飛ばす
#[gpui_kit::test]
fn a_file_open_under_another_name_is_skipped(cx: &mut TestAppContext) {
    for other_name in ["/w/link.txt", "/w/sub/../a.txt"] {
        let host = Arc::new(
            MemoryHost::default()
                .with_file("/w/a.txt", "alpha\n")
                .with_symlink("/w/link.txt", "/w/a.txt"),
        );
        let (workspace, cx) = open(cx, &host, None);
        open_path(&workspace, cx, "/w/a.txt");
        act(cx, CloseTab);
        open_path(&workspace, cx, other_name);
        assert_eq!(tab_ids(&workspace, cx).len(), 2, "{other_name}");
        act(cx, ReopenClosedTab);
        assert_eq!(
            last_notice(&workspace, cx).as_deref(),
            Some(NOTHING),
            "{other_name}"
        );
        assert_eq!(tab_ids(&workspace, cx).len(), 2, "{other_name}");
    }
}

/// `..` 入りの名前で開いて閉じ、開き直したあと、ふつうの名前で開いても同じタブになる（2 つにならない）
#[gpui_kit::test]
fn a_tab_opened_by_a_dotted_path_is_reopened_as_the_same_file(cx: &mut TestAppContext) {
    let host = three_files();
    let (workspace, cx) = open(cx, &host, None);
    open_path(&workspace, cx, "/w/sub/../a.txt");
    act(cx, CloseTab);
    act(cx, ReopenClosedTab);
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("alpha\n")
    );
    assert_eq!(tab_ids(&workspace, cx).len(), 2);
    open_path(&workspace, cx, "/w/a.txt");
    assert_eq!(tab_ids(&workspace, cx).len(), 2);
    // 2 度は戻らない
    act(cx, ReopenClosedTab);
    assert_eq!(last_notice(&workspace, cx).as_deref(), Some(NOTHING));
}

/// 無題のタブも、名前を付けて保存したあとはファイルのタブなので、閉じたら開き直せる
#[gpui_kit::test]
fn an_untitled_tab_saved_under_a_name_is_remembered(cx: &mut TestAppContext) {
    let host = three_files();
    let (workspace, cx) = open_with(cx, &host, None, without_vim());
    act(cx, NewTab);
    input(cx, "memo");
    act(cx, SaveAs);
    cx.run_until_parked();
    cx.simulate_new_path_selection(|_| Some(PathBuf::from("/w/memo.txt")));
    cx.run_until_parked();
    assert_eq!(
        selected_path(&workspace, cx),
        Some(PathBuf::from("/w/memo.txt"))
    );
    act(cx, CloseTab);
    assert!(!cx.has_pending_prompt());
    assert_eq!(open_files(&workspace, cx), paths(&[]));
    act(cx, ReopenClosedTab);
    assert_eq!(
        selected_path(&workspace, cx),
        Some(PathBuf::from("/w/memo.txt"))
    );
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("memo")
    );
}

/// 最後のタブがファイルのタブでも、閉じると（覚えてから）ウインドウを閉じるだけで落ちない
#[gpui_kit::test]
fn closing_the_last_file_tab_closes_the_window(cx: &mut TestAppContext) {
    let host = three_files();
    let session = session(vec![file(1, "/w/a.txt")], 1);
    let (_workspace, cx) = open(cx, &host, Some(session));
    act(cx, CloseTab);
    assert_eq!(cx.windows(), Vec::<AnyWindowHandle>::new());
}

/// `a` と `b` を開いて `b` を閉じる（`a` を選んでいる）
fn close_the_second_of_two<'a>(
    cx: &'a mut TestAppContext,
    host: &Arc<MemoryHost>,
    config: AppConfig,
) -> (Entity<Workspace>, &'a mut VisualTestContext) {
    let (workspace, cx) = open_with(cx, host, None, config);
    open_path(&workspace, cx, "/w/a.txt");
    open_path(&workspace, cx, "/w/b.txt");
    press(cx, &primary("w"));
    assert_eq!(open_files(&workspace, cx), paths(&["/w/a.txt"]));
    (workspace, cx)
}

/// Vim の Insert で打っている途中でも、キーは文字にならずに開き直す
#[gpui_kit::test]
fn the_key_reopens_in_vim_insert_mode(cx: &mut TestAppContext) {
    let host = three_files();
    let (workspace, cx) = close_the_second_of_two(cx, &host, with_vim());
    press(cx, "i");
    input(cx, "x");
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("xalpha\n")
    );
    press(cx, &primary("shift-t"));
    assert_eq!(
        selected_path(&workspace, cx),
        Some(PathBuf::from("/w/b.txt"))
    );
    // 打っていたタブの本文は、キーで変わっていない
    open_path(&workspace, cx, "/w/a.txt");
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("xalpha\n")
    );
}

/// 検索バーの入力欄にフォーカスがあっても、キーは入力欄に取られない
#[gpui_kit::test]
fn the_key_reopens_from_the_find_bar(cx: &mut TestAppContext) {
    for config in [with_vim(), without_vim()] {
        let host = three_files();
        let (workspace, cx) = close_the_second_of_two(cx, &host, config);
        // キー（Cmd-F）では開かない。Linux の Vim の Normal では、Ctrl-F を Vim が先に受けるため
        act(cx, OpenFind);
        input(cx, "al");
        // 入力欄に入っている（本文は変わらない）
        assert_eq!(
            selected_document_text(&workspace, cx).as_deref(),
            Some("alpha\n")
        );
        press(cx, &primary("shift-t"));
        assert_eq!(
            selected_path(&workspace, cx),
            Some(PathBuf::from("/w/b.txt"))
        );
    }
}

/// すべてを検索を開いていても、キーで開き直す（タブが移るのでパレットは閉じる）
#[gpui_kit::test]
fn the_key_reopens_while_the_palette_is_open(cx: &mut TestAppContext) {
    let host = three_files();
    let (workspace, cx) = close_the_second_of_two(cx, &host, with_vim());
    act(cx, ToggleSearchEverywhere);
    assert!(palette_open(&workspace, cx));
    press(cx, &primary("shift-t"));
    assert_eq!(
        selected_path(&workspace, cx),
        Some(PathBuf::from("/w/b.txt"))
    );
    assert!(!palette_open(&workspace, cx));
}
