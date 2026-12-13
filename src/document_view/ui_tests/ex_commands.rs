//! Vim の Ex コマンドのうち、ファイル・外部コマンド・エディタの設定に触れるもの
//! （`:sav` `:w 名前` `:e!` `:pwd` `:!` `:{範囲}!` `:r !` `:set ts`）と、読み取り専用のタブの保存。
//! 行ごとに当てるコマンド（`:norm` `:m` `:t`）も置く。
//!
//! 外界は記憶だけの [`MemoryHost`]。外部コマンドは動かさず、結果はテストが渡す。

use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::app::document::Access;
use zz_core::config::AppConfig;
use zz_core::vim::ModeKind;

use super::super::DocumentView;
use super::edit_history::{commit, mark};
use super::{
    count_close_requests, keys, message, mode, open, open_in, open_untitled, open_with_host, path,
    save, text, text_cursor, text_view,
};
use crate::actions::ToggleReadOnly;
use crate::external_command::CommandFailure;
use crate::host::memory::MemoryHost;
use crate::test_support::{LogLine, act, capture_log, summary};

/// ホームフォルダ（無題のタブの相対パスと外部コマンドの基準）。記憶の中だけに置く
const HOME: &str = "/home/u";

// MARK: `:sav`

#[gpui_kit::test]
fn saveas_writes_under_the_new_name_and_keeps_editing_that_file(cx: &mut TestAppContext) {
    let (host, view, cx) = open_with_host(cx, "/w/a.txt", "abc\n", |_| {});
    keys(cx, "x:sav b.txt<enter>");
    assert_eq!(host.bytes("/w/b.txt"), Some(b"bc\n".to_vec()));
    assert_eq!(host.bytes("/w/a.txt"), Some(b"abc\n".to_vec()));
    assert_eq!(path(&view, cx), Some(PathBuf::from("/w/b.txt")));
    assert!(!view.read_with(cx, |view, _| view.has_unsaved_changes()));
    // 続けて保存すると、新しい名前のほうに書く
    keys(cx, "x:w<enter>");
    assert_eq!(host.bytes("/w/b.txt"), Some(b"c\n".to_vec()));
    assert_eq!(host.bytes("/w/a.txt"), Some(b"abc\n".to_vec()));
}

#[gpui_kit::test]
fn saveas_that_cannot_write_keeps_the_old_name(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", "abc\n")
            .with_unwritable("/w/locked.txt"),
    );
    let (view, cx) = open_in(cx, &host, "/w/a.txt", |_| {});
    keys(cx, ":sav locked.txt<enter>");
    let (shown, error) = message(&view, cx);
    assert!(error && shown.starts_with("Cannot save"), "{shown}");
    assert_eq!(path(&view, cx), Some(PathBuf::from("/w/a.txt")));
}

/// 今のファイルと同じ名前の `:sav` は `:w` と同じ段取り: ほかで書き換えられたファイルにも、消えてほかで作り直された
/// ファイルにも、`!` なしでは書かずに知らせる。`:sav!` で書く
#[gpui_kit::test]
fn saveas_to_the_own_name_checks_the_disk_like_write(cx: &mut TestAppContext) {
    let (host, view, cx) = open_with_host(cx, "/w/a.txt", "abc\n", |_| {});
    keys(cx, "x");
    host.write_file("/w/a.txt", "from vim\n");
    keys(cx, ":sav a.txt<enter>");
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(&b"from vim\n"[..]));
    assert!(message(&view, cx).1);
    keys(cx, ":sav! a.txt<enter>");
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(&b"bc\n"[..]));
    host.remove_file("/w/a.txt");
    host.write_file("/w/a.txt", "again\n");
    keys(cx, "x:sav /w/a.txt<enter>");
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(&b"again\n"[..]));
    assert!(message(&view, cx).1);
    keys(cx, ":sav! /w/a.txt<enter>");
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(&b"c\n"[..]));
}

/// もうある名前（今のファイルでない）には、`!` なしでは書かずに知らせる（Neovim の E13）。タブは今のファイルの
/// まま、保存していない変更も残る。`:sav!` なら上書きする。今のファイルと同じ名前は `!` なしでも書く（`:w` と同じ）
#[gpui_kit::test]
fn saveas_to_a_name_that_exists_needs_a_bang(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", "abc\n")
            .with_file("/w/b.txt", "other\n"),
    );
    let (view, cx) = open_in(cx, &host, "/w/a.txt", |_| {});
    keys(cx, "x:sav b.txt<enter>");
    assert_eq!(host.bytes("/w/b.txt"), Some(b"other\n".to_vec()));
    assert_eq!(
        message(&view, cx),
        ("E13: File exists (add ! to override)".to_string(), true)
    );
    assert_eq!(path(&view, cx), Some(PathBuf::from("/w/a.txt")));
    assert!(view.read_with(cx, |view, _| view.has_unsaved_changes()));
    keys(cx, ":sav a.txt<enter>");
    assert_eq!(host.bytes("/w/a.txt"), Some(b"bc\n".to_vec()));
    keys(cx, "x:sav! b.txt<enter>");
    assert_eq!(host.bytes("/w/b.txt"), Some(b"c\n".to_vec()));
    assert_eq!(path(&view, cx), Some(PathBuf::from("/w/b.txt")));
}

/// 無題のタブからも、もうある名前には `!` なしでは書かない（フォルダの名前も同じ）
#[gpui_kit::test]
fn saveas_from_an_untitled_tab_to_a_name_that_exists_needs_a_bang(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_home(HOME)
            .with_file("/home/u/memo.txt", "old\n")
            .with_file("/home/u/notes/a.txt", "a\n"),
    );
    let (view, cx) = open_untitled(cx, &host, "memo\n");
    for name in ["memo.txt", "~/memo.txt", "/home/u/memo.txt", "notes"] {
        keys(cx, &format!(":sav {name}<enter>"));
        assert_eq!(
            message(&view, cx),
            ("E13: File exists (add ! to override)".to_string(), true),
            "{name}"
        );
        assert_eq!(path(&view, cx), None, "{name}");
    }
    assert_eq!(host.bytes("/home/u/memo.txt"), Some(b"old\n".to_vec()));
    keys(cx, ":sav! memo.txt<enter>");
    assert_eq!(host.bytes("/home/u/memo.txt"), Some(b"memo\n".to_vec()));
}

/// 無題のタブに名前を付けると、そのファイルのタブになる（相対パスはホームフォルダから。`:pwd` と同じ）
#[gpui_kit::test]
fn saveas_on_an_untitled_tab_turns_it_into_that_file(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_home(HOME));
    let (view, cx) = open_untitled(cx, &host, "memo\n");
    keys(cx, ":sav memo.txt<enter>");
    assert_eq!(host.bytes("/home/u/memo.txt"), Some(b"memo\n".to_vec()));
    assert_eq!(path(&view, cx), Some(PathBuf::from("/home/u/memo.txt")));
    assert_eq!(view.read_with(cx, DocumentView::title), "memo.txt");
}

// MARK: `:w 名前`

/// `:w 名前` は、テキストをそのファイルに書く。タブは今のファイルのままで、保存していない変更も残る（Neovim と
/// 同じ）。続けて `:w` を打つと、今のファイルに書く
#[gpui_kit::test]
fn write_with_a_name_writes_a_copy_and_keeps_the_tab(cx: &mut TestAppContext) {
    let (host, view, cx) = open_with_host(cx, "/w/a.txt", "abc\n", |_| {});
    keys(cx, "x:w b.txt<enter>");
    assert_eq!(host.bytes("/w/b.txt"), Some(b"bc\n".to_vec()));
    assert_eq!(host.bytes("/w/a.txt"), Some(b"abc\n".to_vec()));
    assert_eq!(path(&view, cx), Some(PathBuf::from("/w/a.txt")));
    assert_eq!(view.read_with(cx, DocumentView::title), "a.txt");
    assert!(view.read_with(cx, |view, _| view.has_unsaved_changes()));
    assert!(!message(&view, cx).1);
    keys(cx, ":w<enter>");
    assert_eq!(host.bytes("/w/a.txt"), Some(b"bc\n".to_vec()));
    assert!(!view.read_with(cx, |view, _| view.has_unsaved_changes()));
}

/// もうある名前（今のファイルでない）には、`!` なしでは書かずに知らせる（Neovim の E13）。`:w!` なら上書きする。
/// 今のファイルと同じ名前は `:w` と同じ
#[gpui_kit::test]
fn write_with_a_name_that_exists_needs_a_bang(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", "abc\n")
            .with_file("/w/b.txt", "other\n"),
    );
    let (view, cx) = open_in(cx, &host, "/w/a.txt", |_| {});
    keys(cx, "x:w b.txt<enter>");
    assert_eq!(host.bytes("/w/b.txt"), Some(b"other\n".to_vec()));
    assert_eq!(
        message(&view, cx),
        ("E13: File exists (add ! to override)".to_string(), true)
    );
    keys(cx, ":w! b.txt<enter>");
    assert_eq!(host.bytes("/w/b.txt"), Some(b"bc\n".to_vec()));
    assert_eq!(path(&view, cx), Some(PathBuf::from("/w/a.txt")));
    assert!(view.read_with(cx, |view, _| view.has_unsaved_changes()));
    keys(cx, ":w a.txt<enter>");
    assert_eq!(host.bytes("/w/a.txt"), Some(b"bc\n".to_vec()));
    assert!(!view.read_with(cx, |view, _| view.has_unsaved_changes()));
}

/// 無題のタブの `:w 名前` は `:sav 名前` と同じく、そのファイルのタブにして保存済みにする（Neovim と同じ）
#[gpui_kit::test]
fn write_with_a_name_from_an_untitled_tab_turns_it_into_that_file(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_home(HOME));
    let (view, cx) = open_untitled(cx, &host, "memo\n");
    keys(cx, ":w memo.txt<enter>");
    assert_eq!(host.bytes("/home/u/memo.txt"), Some(b"memo\n".to_vec()));
    assert_eq!(path(&view, cx), Some(PathBuf::from("/home/u/memo.txt")));
    assert_eq!(view.read_with(cx, DocumentView::title), "memo.txt");
    assert!(!unsaved(&view, cx));
}

/// 無題のタブからも、`:w 名前` はもうある名前には `!` なしでは書かず、タブも無題のまま。`:w!` なら上書きして、
/// そのファイルのタブにする
#[gpui_kit::test]
fn write_with_a_name_that_exists_from_an_untitled_tab_needs_a_bang(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_home(HOME)
            .with_file("/home/u/memo.txt", "old\n"),
    );
    let (view, cx) = open_untitled(cx, &host, "memo\n");
    keys(cx, ":w memo.txt<enter>");
    assert_eq!(
        message(&view, cx),
        ("E13: File exists (add ! to override)".to_string(), true)
    );
    assert_eq!(host.bytes("/home/u/memo.txt"), Some(b"old\n".to_vec()));
    assert_eq!(path(&view, cx), None);
    keys(cx, ":w! memo.txt<enter>");
    assert_eq!(host.bytes("/home/u/memo.txt"), Some(b"memo\n".to_vec()));
    assert_eq!(path(&view, cx), Some(PathBuf::from("/home/u/memo.txt")));
}

/// `"%` はファイルの名前（絶対パス）。名前を付けて保存したら新しい名前になる
#[gpui_kit::test]
fn percent_register_follows_the_file_name(cx: &mut TestAppContext) {
    let (_, view, cx) = open_with_host(cx, "/w/a.txt", "x\n", |_| {});
    keys(cx, "\"%p");
    assert_eq!(text(&view, cx), "x/w/a.txt\n");
    keys(cx, ":sav b.txt<enter>0\"%P");
    assert_eq!(text(&view, cx), "/w/b.txtx/w/a.txt\n");
}

// MARK: 読み取り専用のタブの保存

const SAVE_BLOCKED: &str = "Cannot save: the tab is read-only";

fn access(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> Access {
    view.read_with(cx, |view, _| view.document.access())
}

fn unsaved(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> bool {
    view.read_with(cx, |view, _| view.has_unsaved_changes())
}

/// 書き換えてから読み取り専用にしたタブを開く（`/w/a.txt` の中身は `abc`、タブは `bc`）
fn edited_read_only(
    cx: &mut TestAppContext,
) -> (
    Arc<MemoryHost>,
    Entity<DocumentView>,
    &mut VisualTestContext,
) {
    let (host, view, cx) = open_with_host(cx, "/w/a.txt", "abc\n", |_| {});
    keys(cx, "x");
    act(cx, ToggleReadOnly);
    (host, view, cx)
}

/// 読み取り専用のタブは、保存（Cmd-S・メニュー・パレット）でも `:w` でも、自分のファイルに書かない
#[gpui_kit::test]
fn saving_a_read_only_tab_does_not_overwrite_its_file(cx: &mut TestAppContext) {
    let (host, view, cx) = edited_read_only(cx);
    save(&view, cx);
    assert_eq!(host.bytes("/w/a.txt"), Some(b"abc\n".to_vec()));
    assert_eq!(message(&view, cx), (SAVE_BLOCKED.to_string(), true));
    assert!(
        unsaved(&view, cx),
        "書いていないので、保存していない変更のまま"
    );
    keys(cx, ":w<enter>");
    assert_eq!(host.bytes("/w/a.txt"), Some(b"abc\n".to_vec()));
    assert_eq!(message(&view, cx), (SAVE_BLOCKED.to_string(), true));
    // 読み取り専用を解けば書ける
    act(cx, ToggleReadOnly);
    save(&view, cx);
    assert_eq!(host.bytes("/w/a.txt"), Some(b"bc\n".to_vec()));
}

/// `:w!` は読み取り専用でも書く（Neovim と同じ）。タブは読み取り専用のまま
#[gpui_kit::test]
fn write_with_a_bang_overwrites_the_file_of_a_read_only_tab(cx: &mut TestAppContext) {
    let (host, view, cx) = edited_read_only(cx);
    keys(cx, ":w!<enter>");
    assert_eq!(host.bytes("/w/a.txt"), Some(b"bc\n".to_vec()));
    assert!(!unsaved(&view, cx));
    assert_eq!(access(&view, cx), Access::ReadOnly);
}

/// 読み取り専用のタブでも、ほかのファイルへの `:w 名前` は書く（`:sav` と同じ）。タブは読み取り専用のまま、自分の
/// ファイルにも書かない
#[gpui_kit::test]
fn write_with_a_name_from_a_read_only_tab_writes_the_other_file(cx: &mut TestAppContext) {
    let (host, view, cx) = edited_read_only(cx);
    keys(cx, ":w b.txt<enter>");
    assert_eq!(host.bytes("/w/b.txt"), Some(b"bc\n".to_vec()));
    assert_eq!(host.bytes("/w/a.txt"), Some(b"abc\n".to_vec()));
    assert_eq!(access(&view, cx), Access::ReadOnly);
    assert!(unsaved(&view, cx));
}

/// 読み取り専用で変更があれば、`:wq` `:x` `ZZ` は書かず、閉じもしない。`:wq!` `:x!` は書いて閉じる
#[gpui_kit::test]
fn write_quit_on_a_read_only_tab_neither_saves_nor_closes_without_a_bang(cx: &mut TestAppContext) {
    let (host, view, cx) = edited_read_only(cx);
    let closes = count_close_requests(&view, cx);
    for command in [":wq<enter>", ":x<enter>", "ZZ"] {
        keys(cx, command);
        assert_eq!(host.bytes("/w/a.txt"), Some(b"abc\n".to_vec()), "{command}");
        assert_eq!(closes.get(), 0, "{command}");
        assert_eq!(message(&view, cx), (SAVE_BLOCKED.to_string(), true));
    }
    keys(cx, ":wq!<enter>");
    assert_eq!(host.bytes("/w/a.txt"), Some(b"bc\n".to_vec()));
    assert_eq!(closes.get(), 1);
    keys(cx, ":x!<enter>");
    assert_eq!(closes.get(), 2);
}

/// 置換モードのまま読み取り専用にすると、打った文字は上書きせず（Vim を通るので止まる）、保存もしない。
/// Esc で抜けたあとの `:w` `:wq` `:x` `ZZ` も書かず、`:wq!` は書いて閉じる
#[gpui_kit::test]
fn read_only_set_during_replace_mode_blocks_typing_and_saving(cx: &mut TestAppContext) {
    let (host, view, cx) = open_with_host(cx, "/w/a.txt", "abc\n", |_| {});
    let mode = |cx: &mut VisualTestContext| view.read_with(cx, |view, _| view.vim.mode());
    keys(cx, "Rx");
    act(cx, ToggleReadOnly);
    keys(cx, "yz");
    assert_eq!(text(&view, cx), "xbc\n");
    assert_eq!(mode(cx), zz_core::vim::ModeKind::Replace);
    save(&view, cx);
    assert_eq!(host.bytes("/w/a.txt"), Some(b"abc\n".to_vec()));
    assert_eq!(message(&view, cx), (SAVE_BLOCKED.to_string(), true));
    keys(cx, "<esc>");
    assert_eq!(mode(cx), zz_core::vim::ModeKind::Normal);
    let closes = count_close_requests(&view, cx);
    for command in [":w<enter>", ":wq<enter>", ":x<enter>", "ZZ"] {
        keys(cx, command);
        assert_eq!(host.bytes("/w/a.txt"), Some(b"abc\n".to_vec()), "{command}");
        assert_eq!(closes.get(), 0, "{command}");
        assert_eq!(message(&view, cx), (SAVE_BLOCKED.to_string(), true));
    }
    keys(cx, ":wq!<enter>");
    assert_eq!(host.bytes("/w/a.txt"), Some(b"xbc\n".to_vec()));
    assert_eq!(closes.get(), 1);
}

/// 読み取り専用で変更がなければ、`:x` `ZZ` は書かずに閉じる（書くものがない。Vim の `:x` と同じ）
#[gpui_kit::test]
fn write_quit_on_an_unchanged_read_only_tab_closes_without_writing(cx: &mut TestAppContext) {
    let (host, view, cx) = open_with_host(cx, "/w/a.txt", "abc\n", |_| {});
    act(cx, ToggleReadOnly);
    let closes = count_close_requests(&view, cx);
    // ほかのアプリが消した。書いたらファイルができる（作り直さずに閉じ、閉じたことを知らせる）
    host.remove_file("/w/a.txt");
    keys(cx, "ZZ");
    assert_eq!(closes.get(), 1);
    keys(cx, ":x<enter>");
    assert_eq!(closes.get(), 2);
    assert_eq!(host.bytes("/w/a.txt"), None);
}

/// 読み取り専用のタブも、`:sav` で別のファイルには書ける（タブはそのファイルの読み取り専用のタブになる）。
/// 自分のファイルへの `:sav` は上書きなので止め、`:sav!` なら書く
#[gpui_kit::test]
fn saveas_from_a_read_only_tab_writes_other_files_but_not_its_own(cx: &mut TestAppContext) {
    let (host, view, cx) = edited_read_only(cx);
    keys(cx, ":sav ./a.txt<enter>");
    assert_eq!(host.bytes("/w/a.txt"), Some(b"abc\n".to_vec()));
    assert_eq!(message(&view, cx), (SAVE_BLOCKED.to_string(), true));
    keys(cx, ":sav b.txt<enter>");
    assert_eq!(host.bytes("/w/b.txt"), Some(b"bc\n".to_vec()));
    assert_eq!(path(&view, cx), Some(PathBuf::from("/w/b.txt")));
    assert_eq!(access(&view, cx), Access::ReadOnly);
    // 新しいファイルが自分のファイルになる
    act(cx, ToggleReadOnly);
    keys(cx, "x");
    act(cx, ToggleReadOnly);
    keys(cx, ":w<enter>");
    assert_eq!(host.bytes("/w/b.txt"), Some(b"bc\n".to_vec()));
    keys(cx, ":sav! b.txt<enter>");
    assert_eq!(host.bytes("/w/b.txt"), Some(b"c\n".to_vec()));
    assert_eq!(host.bytes("/w/a.txt"), Some(b"abc\n".to_vec()));
}

/// 名前を付けて保存（ダイアログ）も、別のファイルには書き、自分のファイル（シンボリックリンク越しも）には書かない
#[gpui_kit::test]
fn save_as_dialog_from_a_read_only_tab_refuses_its_own_file(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", "abc\n")
            .with_symlink("/w/link.txt", "/w/a.txt"),
    );
    let (view, cx) = open_in(cx, &host, "/w/a.txt", |_| {});
    keys(cx, "x");
    act(cx, ToggleReadOnly);
    let save_as = |cx: &mut VisualTestContext, to: &str| {
        cx.update(|window, cx| view.update(cx, |view, cx| view.save_as(window, cx)));
        // ダイアログは、基準のフォルダが届いてから出る
        cx.run_until_parked();
        let to = PathBuf::from(to);
        cx.simulate_new_path_selection(move |_| Some(to));
        cx.run_until_parked();
    };
    save_as(cx, "/w/a.txt");
    save_as(cx, "/w/link.txt");
    assert_eq!(host.bytes("/w/a.txt"), Some(b"abc\n".to_vec()));
    assert_eq!(message(&view, cx), (SAVE_BLOCKED.to_string(), true));
    save_as(cx, "/w/b.txt");
    assert_eq!(host.bytes("/w/b.txt"), Some(b"bc\n".to_vec()));
    assert_eq!(path(&view, cx), Some(PathBuf::from("/w/b.txt")));
}

/// 読み取り専用の無題のタブも、保存先を選べば書ける（自分のファイルはまだない）
#[gpui_kit::test]
fn saving_a_read_only_untitled_tab_writes_where_chosen(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (view, cx) = open_untitled(cx, &host, "memo\n");
    act(cx, ToggleReadOnly);
    save(&view, cx);
    cx.simulate_new_path_selection(|_| Some(PathBuf::from("/w/memo.txt")));
    cx.run_until_parked();
    assert_eq!(host.bytes("/w/memo.txt"), Some(b"memo\n".to_vec()));
    assert_eq!(path(&view, cx), Some(PathBuf::from("/w/memo.txt")));
}

// MARK: `:e!`

#[gpui_kit::test]
fn revert_on_an_untitled_tab_says_there_is_no_file_to_read(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (view, cx) = open_untitled(cx, &host, "memo\n");
    keys(cx, "x:e!<enter>");
    assert_eq!(
        message(&view, cx),
        ("The file has not been saved".to_string(), true)
    );
    assert_eq!(text(&view, cx), "emo\n");
}

#[gpui_kit::test]
fn revert_of_a_removed_file_keeps_the_text_and_reports_why(cx: &mut TestAppContext) {
    let (host, view, cx) = open_with_host(cx, "/w/a.txt", "abc\n", |_| {});
    keys(cx, "x");
    host.remove_file("/w/a.txt");
    keys(cx, ":e!<enter>");
    let (shown, error) = message(&view, cx);
    assert!(error && shown.starts_with("Cannot reopen"), "{shown}");
    assert_eq!(text(&view, cx), "bc\n");
    assert!(view.read_with(cx, |view, _| view.has_unsaved_changes()));
}

/// `:e!` で読み直したら、カーソルが乗って行として覚えた終わりの空の行を忘れる（開いただけのファイルと同じく、
/// `j` `G` はそこへ行かない）
#[gpui_kit::test]
fn revert_forgets_the_empty_last_line_the_cursor_has_been_on(cx: &mut TestAppContext) {
    let (host, view, cx) = open_with_host(cx, "/w/a.txt", "abc", |_| {});
    keys(cx, "o<esc>:w<enter>kj");
    assert_eq!(host.bytes("/w/a.txt"), Some(b"abc\n".to_vec()));
    assert_eq!(text_cursor(&view, cx), 4, "覚えた終わりの空の行");
    keys(cx, ":e!<enter>");
    assert_eq!(text(&view, cx), "abc\n");
    assert_eq!(text_cursor(&view, cx), 0);
    keys(cx, "jG");
    assert_eq!(text_cursor(&view, cx), 0);
}

/// `line1 abcdefghij` から `{prefix}{count} abcdefghij` までの行（最後に改行）
fn numbered(count: usize, prefix: &str) -> String {
    let lines: Vec<String> = (1..=count)
        .map(|line| format!("{prefix}{line} abcdefghij\n"))
        .collect();
    lines.concat()
}

/// カーソルの行と列（1 から。ステータスバーと同じ）
fn place(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> String {
    view.read_with(cx, DocumentView::position)
}

/// `:e!`（と文字コードを指定して開き直す）は、読み直す前のカーソルの行と列に置く（Neovim と同じ）。列はバイトで
/// 保つ。行が減ったら最後の行に、列は行の終わりの文字に丸め、文字の途中なら文字の頭へ
#[gpui_kit::test]
fn revert_keeps_the_cursor_line_and_column(cx: &mut TestAppContext) {
    use zz_core::encoding::TextEncoding;

    use super::super::FileOp;

    let (host, view, cx) = open_with_host(cx, "/w/a.txt", &numbered(40, "line"), |_| {});
    keys(cx, "20G5l");
    assert_eq!(place(&view, cx), "20:6");
    host.write_file("/w/a.txt", &numbered(40, "other"));
    keys(cx, ":e!<enter>");
    assert_eq!(text(&view, cx), numbered(40, "other"));
    assert_eq!(place(&view, cx), "20:6");

    host.write_file("/w/a.txt", &numbered(10, "line"));
    keys(cx, ":e!<enter>");
    assert_eq!(place(&view, cx), "10:6");

    let short = numbered(40, "line").replace("line10 abcdefghij\n", "ab\n");
    host.write_file("/w/a.txt", &short);
    keys(cx, ":e!<enter>");
    assert_eq!(place(&view, cx), "10:2");

    host.write_file("/w/a.txt", &numbered(40, "line"));
    let reopen = FileOp::Reopen(TextEncoding::Utf8);
    cx.update(|window, cx| view.update(cx, |view, cx| view.file_op(reopen, window, cx)));
    cx.run_until_parked();
    assert_eq!(place(&view, cx), "10:2");

    // 7 バイト目（`g`）は、読み直したテキストでは 2 文字目の頭からの 1 バイト目（`語` の頭）
    host.write_file("/w/a.txt", "abcdefghijkl\n");
    keys(cx, ":e!<enter>0fg");
    host.write_file("/w/a.txt", "日本語日本語\n");
    keys(cx, ":e!<enter>");
    assert_eq!(text_cursor(&view, cx), "日本".len());
}

/// `:e!` のあとは、カーソルの行を画面の真ん中に置く（Neovim と同じ。`zz` と同じ所）
#[gpui_kit::test]
fn revert_puts_the_cursor_line_at_the_center(cx: &mut TestAppContext) {
    use crate::test_support::room_at;

    let (_, view, cx) = open_with_host(cx, "/w/a.txt", &numbered(100, "line"), |_| {});
    keys(cx, "50Gzt");
    let top = room_at(&view, cx, DocumentView::shown_cursor).top;
    keys(cx, ":e!<enter>");
    assert_eq!(place(&view, cx), "50:1");
    let reverted = room_at(&view, cx, DocumentView::shown_cursor).top;
    keys(cx, "zz");
    let centered = room_at(&view, cx, DocumentView::shown_cursor).top;
    assert_ne!(top, centered);
    assert_eq!(reverted, centered);
}

// MARK: `:pwd`

#[gpui_kit::test]
fn pwd_shows_the_folder_of_the_file(cx: &mut TestAppContext) {
    let (_, view, cx) = open_with_host(cx, "/w/sub/a.txt", "abc\n", |_| {});
    keys(cx, ":pwd<enter>");
    assert_eq!(message(&view, cx), ("/w/sub".to_string(), false));
}

#[gpui_kit::test]
fn pwd_shows_the_home_folder_for_an_untitled_tab(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_home(HOME));
    let (view, cx) = open_untitled(cx, &host, "memo\n");
    keys(cx, ":pwd<enter>");
    assert_eq!(message(&view, cx), ("~/".to_string(), false));
}

/// ファイルのフォルダが消えていたら、ホームフォルダ（外部コマンドもそこで動かす）
#[gpui_kit::test]
fn pwd_falls_back_to_the_home_folder_when_the_folder_is_gone(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/sub/a.txt", "abc\n")
            .with_home(HOME),
    );
    let (view, cx) = open_in(cx, &host, "/w/sub/a.txt", |_| {});
    host.remove_file("/w/sub/a.txt");
    keys(cx, ":pwd<enter>");
    assert_eq!(message(&view, cx), ("~/".to_string(), false));
}

// MARK: `:!`

#[gpui_kit::test]
fn bang_runs_the_command_and_shows_its_output_on_one_line(cx: &mut TestAppContext) {
    let (host, view, cx) = open_with_host(cx, "/w/a.txt", "abc\n", |_| {});
    keys(cx, ":!ls<enter>");
    assert_eq!(host.commands(), ["ls"]);
    assert_eq!(message(&view, cx), ("Running: ls".to_string(), false));
    assert!(host.finish_command(0, Ok("a.txt\nb.txt\n".to_string())));
    cx.run_until_parked();
    assert_eq!(message(&view, cx), ("a.txt ⏎ b.txt".to_string(), false));
    assert_eq!(text(&view, cx), "abc\n");
}

#[gpui_kit::test]
fn bang_with_no_output_says_so(cx: &mut TestAppContext) {
    let (host, view, cx) = open_with_host(cx, "/w/a.txt", "abc\n", |_| {});
    keys(cx, ":!true<enter>");
    assert!(host.finish_command(0, Ok(String::new())));
    cx.run_until_parked();
    assert_eq!(message(&view, cx), ("(no output)".to_string(), false));
}

#[gpui_kit::test]
fn bang_reports_a_failed_command_as_an_error(cx: &mut TestAppContext) {
    let (host, view, cx) = open_with_host(cx, "/w/a.txt", "abc\n", |_| {});
    keys(cx, ":!false<enter>");
    assert!(host.finish_command(0, Err(CommandFailure::new("exit status: 1", Some(1)))));
    cx.run_until_parked();
    assert_eq!(
        message(&view, cx),
        ("false: exit status: 1".to_string(), true)
    );
}

// MARK: `:{範囲}!`

#[gpui_kit::test]
fn filter_replaces_the_lines_with_the_command_output(cx: &mut TestAppContext) {
    let (host, view, cx) = open_with_host(cx, "/w/a.txt", "b\na\nc\n", |_| {});
    keys(cx, "G:%!sort<enter>");
    assert_eq!(host.commands(), ["sort"]);
    assert_eq!(host.command_input(0).as_deref(), Some("b\na\nc\n"));
    assert!(host.finish_command(0, Ok("a\nb\nc\n".to_string())));
    cx.run_until_parked();
    assert_eq!(text(&view, cx), "a\nb\nc\n");
    assert_eq!(text_cursor(&view, cx), 0, "置き換えた範囲の先頭へ");
}

#[gpui_kit::test]
fn filter_on_some_lines_leaves_the_other_lines(cx: &mut TestAppContext) {
    let (host, view, cx) = open_with_host(cx, "/w/a.txt", "z\nb\na\nc\n", |_| {});
    keys(cx, ":2,3!sort<enter>");
    assert_eq!(host.command_input(0).as_deref(), Some("b\na\n"));
    assert!(host.finish_command(0, Ok("a\nb\n".to_string())));
    cx.run_until_parked();
    assert_eq!(text(&view, cx), "z\na\nb\nc\n");
    assert_eq!(text_cursor(&view, cx), 2);
}

/// Visual モードから開いた `:` は入力欄に `'<,'>` を入れて開くので、続けて打った `!sort -r` は選んだ行だけを
/// コマンドに通して置き換える（`:'<,'>!sort -r`。カーソルは置き換えた範囲の先頭。Neovim 0.13 と同じ）
#[gpui_kit::test]
fn filter_from_visual_mode_replaces_the_selected_lines(cx: &mut TestAppContext) {
    let (host, view, cx) = open_with_host(cx, "/w/a.txt", "a\nb\nc\n", |_| {});
    keys(cx, "jVj:");
    let line = view.read_with(cx, |view, cx| view.vim.command_line.read(cx).value());
    assert_eq!(line.as_str(), "'<,'>");
    keys(cx, "!sort -r<enter>");
    assert_eq!(host.commands(), ["sort -r"]);
    assert_eq!(host.command_input(0).as_deref(), Some("b\nc\n"));
    assert!(host.finish_command(0, Ok("c\nb\n".to_string())));
    cx.run_until_parked();
    assert_eq!(text(&view, cx), "a\nc\nb\n");
    assert_eq!(text_cursor(&view, cx), 2, "置き換えた範囲の先頭へ");
}

/// 入力と同じ中身を返したフィルタも、やり直せる段を捨てる（Neovim は何も変えなくても段を作り、やり直せる段を
/// 捨てる。zz は段を作らない）。期待値は Neovim で確かめた
#[gpui_kit::test]
fn filter_that_changes_nothing_drops_the_steps_to_redo(cx: &mut TestAppContext) {
    let (host, view, cx) = open_with_host(cx, "/w/a.txt", "ba\nc\n", |_| {});
    keys(cx, "xu:%!cat<enter>");
    assert!(host.finish_command(0, Ok("ba\nc\n".to_string())));
    cx.run_until_parked();
    keys(cx, "<c-r>");
    assert_eq!(text(&view, cx), "ba\nc\n");
}

/// 待っている間に読み取り専用にしたら、入力と同じ中身を返したフィルタも、ほかの出力のときと同じく止めたと知らせ、
/// やり直せる段を捨てず、カーソルも動かさない
#[gpui_kit::test]
fn filter_that_changes_nothing_after_turning_read_only_while_waiting_keeps_the_steps_to_redo(
    cx: &mut TestAppContext,
) {
    let (host, view, cx) = open_with_host(cx, "/w/a.txt", "c\nba\n", |_| {});
    keys(cx, "jxu:1!cat<enter>");
    act(cx, ToggleReadOnly);
    assert!(host.finish_command(0, Ok("c\n".to_string())));
    cx.run_until_parked();
    assert_eq!(
        message(&view, cx),
        ("Cannot edit: the tab is read-only".to_string(), true),
        "{}",
        summary(&view, cx)
    );
    assert_eq!(text_cursor(&view, cx), 2, "{}", summary(&view, cx));
    act(cx, ToggleReadOnly);
    keys(cx, "<c-r>");
    assert_eq!(text(&view, cx), "c\na\n");
}

/// 出力の末尾に改行がなくても、次の行とつながらない
#[gpui_kit::test]
fn filter_output_without_a_final_newline_keeps_the_next_line_apart(cx: &mut TestAppContext) {
    let (host, view, cx) = open_with_host(cx, "/w/a.txt", "b\na\nc\n", |_| {});
    keys(cx, ":1,2!head -1<enter>");
    assert!(host.finish_command(0, Ok("b".to_string())));
    cx.run_until_parked();
    assert_eq!(text(&view, cx), "b\nc\n");
}

/// 待っている間にその行を書き換えたら、出力は当てない（書いたものを消さない）
#[gpui_kit::test]
fn filter_is_not_applied_when_the_lines_changed_while_waiting(cx: &mut TestAppContext) {
    let (host, view, cx) = open_with_host(cx, "/w/a.txt", "b\na\n", |_| {});
    keys(cx, ":%!sort<enter>");
    keys(cx, "x");
    assert!(host.finish_command(0, Ok("a\nb\n".to_string())));
    cx.run_until_parked();
    assert_eq!(text(&view, cx), "\na\n");
    assert_eq!(
        message(&view, cx),
        (
            "The text changed while waiting, so the result was not applied".to_string(),
            true
        )
    );
}

/// Insert モードで打っている途中に出力が届いても、出力は打った分とも、そのあとで打つ分とも別の段。カーソルは
/// 打っている所のまま（出力の頭へ動かさない）
#[gpui_kit::test]
fn filter_output_arriving_while_typing_is_an_undo_step_of_its_own(cx: &mut TestAppContext) {
    let (host, view, cx) = open_with_host(cx, "/w/a.txt", "b\nz\n", |_| {});
    keys(cx, ":1!sort<enter>jAabc");
    assert!(host.finish_command(0, Ok("a\n".to_string())));
    cx.run_until_parked();
    assert_eq!(text(&view, cx), "a\nzabc\n");
    keys(cx, "x<esc>");
    assert_eq!(text(&view, cx), "a\nzabcx\n");
    keys(cx, "u");
    assert_eq!(text(&view, cx), "a\nzabc\n");
    keys(cx, "u");
    assert_eq!(text(&view, cx), "b\nzabc\n");
    keys(cx, "u");
    assert_eq!(text(&view, cx), "b\nz\n");
}

// MARK: `:r !`

/// Insert モードで打っている途中に出力が届いても、出力は打った分とも、そのあとで打つ分とも別の段。カーソルは
/// 打っている所のまま（差し込んだ最初の行へ動かさない）
#[gpui_kit::test]
fn read_command_output_arriving_while_typing_is_an_undo_step_of_its_own(cx: &mut TestAppContext) {
    let (host, view, cx) = open_with_host(cx, "/w/a.txt", "one\ntwo\n", |_| {});
    keys(cx, ":r !date<enter>jAabc");
    assert!(host.finish_command(0, Ok("today\n".to_string())));
    cx.run_until_parked();
    assert_eq!(text(&view, cx), "one\ntoday\ntwoabc\n");
    keys(cx, "x<esc>");
    assert_eq!(text(&view, cx), "one\ntoday\ntwoabcx\n");
    keys(cx, "u");
    assert_eq!(text(&view, cx), "one\ntoday\ntwoabc\n");
    keys(cx, "u");
    assert_eq!(text(&view, cx), "one\ntwoabc\n");
    keys(cx, "u");
    assert_eq!(text(&view, cx), "one\ntwo\n");
}

/// 待っている間に差し込む位置より前を書き換えたら、出力は差し込まない（行の途中に入れない）
#[gpui_kit::test]
fn read_command_output_is_not_inserted_when_the_text_above_changed_while_waiting(
    cx: &mut TestAppContext,
) {
    let (host, view, cx) = open_with_host(cx, "/w/a.txt", "one\ntwo\n", |_| {});
    keys(cx, ":r !date<enter>");
    keys(cx, "x");
    assert!(host.finish_command(0, Ok("today\n".to_string())));
    cx.run_until_parked();
    assert_eq!(text(&view, cx), "ne\ntwo\n");
    assert_eq!(
        message(&view, cx),
        (
            "The text changed while waiting, so the result was not applied".to_string(),
            true
        )
    );
}

/// 差し込む位置より後ろを書き換えただけなら、そのまま差し込む
#[gpui_kit::test]
fn read_command_output_is_inserted_when_only_the_text_below_changed(cx: &mut TestAppContext) {
    let (host, view, cx) = open_with_host(cx, "/w/a.txt", "one\ntwo\n", |_| {});
    keys(cx, ":r !date<enter>");
    keys(cx, "jx");
    assert!(host.finish_command(0, Ok("today\n".to_string())));
    cx.run_until_parked();
    assert_eq!(text(&view, cx), "one\ntoday\nwo\n");
}

// MARK: `:set ts`

#[gpui_kit::test]
fn set_tabstop_changes_how_far_tab_indents_in_insert_mode(cx: &mut TestAppContext) {
    let (_, view, cx) = open_with_host(cx, "/w/a.txt", "a\n", |_| {});
    keys(cx, ":set ts=2<enter>");
    keys(cx, "i<tab><esc>");
    assert_eq!(text(&view, cx), "  a\n");
}

#[gpui_kit::test]
fn set_tabstop_also_changes_the_shift_width(cx: &mut TestAppContext) {
    let (_, view, cx) = open_with_host(cx, "/w/a.txt", "a\n", |_| {});
    keys(cx, ":set ts=2<enter>>>");
    assert_eq!(text(&view, cx), "  a\n");
}

/// このタブで決めたタブの幅は、設定ファイルを読み直しても保つ（折り返しなどの切り替えと同じ）
#[gpui_kit::test]
fn set_tabstop_survives_a_settings_reload(cx: &mut TestAppContext) {
    let (_, view, cx) = open_with_host(cx, "/w/a.txt", "a\nb\n", |_| {});
    keys(cx, ":set ts=2<enter>");
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.set_config(AppConfig::default(), window, cx);
        });
    });
    cx.run_until_parked();
    keys(cx, ">>ji<tab><esc>");
    assert_eq!(text(&view, cx), "  a\n  b\n");
}

// MARK: 外部コマンド

/// `:r !` で外部コマンドを動かし、その結果をテストが渡す（外部コマンドは記憶だけの外界が受ける）
#[gpui_kit::test]
fn read_command_inserts_the_command_output(cx: &mut TestAppContext) {
    let (host, view, cx) = open_with_host(cx, "/w/a.txt", "one\n", |_| {});
    keys(cx, ":r !echo hi<enter>");
    assert_eq!(host.commands(), ["echo hi"]);
    assert!(host.finish_command(0, Ok("hi\n".to_string())));
    cx.run_until_parked();
    assert_eq!(text(&view, cx), "one\nhi\n");
    // 失敗はエラーとして知らせ、テキストは変えない
    keys(cx, ":r !nope<enter>");
    assert!(host.finish_command(1, Err(CommandFailure::new("not found", Some(127)))));
    cx.run_until_parked();
    assert_eq!(text(&view, cx), "one\nhi\n");
    let (shown, error) = message(&view, cx);
    assert!(error && shown.contains("not found"), "{shown}");
}

/// 次のコマンドを動かすと、前のコマンドは止まり、その結果は当たらない
#[gpui_kit::test]
fn a_new_command_replaces_the_running_one(cx: &mut TestAppContext) {
    let (host, view, cx) = open_with_host(cx, "/w/a.txt", "one\n", |_| {});
    keys(cx, ":r !first<enter>");
    keys(cx, ":r !second<enter>");
    // 前のコマンドを待っていた側は、もういない（捨てられて、プロセスも止まる）
    assert!(!host.finish_command(0, Ok("first\n".to_string())));
    assert!(host.finish_command(1, Ok("second\n".to_string())));
    cx.run_until_parked();
    assert_eq!(text(&view, cx), "one\nsecond\n");
}

// MARK: `:norm` `:m` `:t`

#[gpui_kit::test]
fn norm_runs_keys_on_each_line(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "a\nb\nc\n", text_view);
    keys(cx, ":%norm A;<enter>");
    assert_eq!(text(&view, cx), "a;\nb;\nc;\n");
    assert_eq!(mode(&view, cx), ModeKind::Normal);
    // 行が増えても、次はずれた先の元の行で押す
    keys(cx, ":%norm yyp<enter>");
    assert_eq!(text(&view, cx), "a;\na;\nb;\nb;\nc;\nc;\n");
    // 行が減っても同じ（元の 1〜4 行目をそれぞれ消す）
    keys(cx, ":1,4norm dd<enter>");
    assert_eq!(text(&view, cx), "c;\nc;\n");
}

/// Insert モードの `Ctrl-O` で打った `:norm` は、キーを押し終えたら Insert モードへ戻る（Neovim と同じ）
#[gpui_kit::test]
fn norm_typed_after_ctrl_o_comes_back_to_insert_mode(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\n", text_view);
    keys(cx, "li");
    crate::test_support::press(cx, "ctrl-o");
    keys(cx, ":norm x<enter>");
    assert_eq!(mode(&view, cx), ModeKind::Insert);
    keys(cx, "y");
    crate::test_support::press(cx, "escape");
    assert_eq!(text(&view, cx), "ayc\n");
    assert_eq!(mode(&view, cx), ModeKind::Normal);
}

/// 範囲のない `:norm` は、今のカーソルのままキーを押す（行頭へ動かない。`$` で決めた上下に動く列も保つ）。範囲が
/// あれば（`:.norm` `:1norm` `:%norm`、Visual モードから開いた `:norm`、`:g/…/norm`）、各行の行頭から押す。
/// `@:` で繰り返しても同じ。期待値は Neovim で確かめた
#[gpui_kit::test]
fn norm_without_a_range_presses_the_keys_at_the_cursor(cx: &mut TestAppContext) {
    let text = "abc\ndefgh\nij\n";
    let cases = [
        ("$:norm x<enter>", "ab\ndefgh\nij\n", "1:2"),
        ("$:norm jx<enter>", "abc\ndefg\nij\n", "2:4"),
        ("$:norm j<enter>", text, "2:5"),
        // Insert モードを抜けたあとの桁（行の終わりを越えた所から 1 つ戻る）
        ("$:norm ay<enter>", "abcy\ndefgh\nij\n", "1:4"),
        ("$:norm a<enter>", text, "1:3"),
        ("$:norm A<enter>j", text, "2:3"),
        ("l:norm a<enter>", text, "1:2"),
        ("$:norm x<enter>j$@:", "ab\ndefg\nij\n", "2:4"),
        ("$:norm x<enter>u", text, "1:3"),
        // `''` とジャンプリストは `G` で覚えたまま
        ("jG$:norm x<enter>''", "abc\ndefgh\ni\n", "2:1"),
        ("jG$:norm x<enter><c-o>", "abc\ndefgh\ni\n", "2:1"),
        ("$:norm x<enter><c-o>", "ab\ndefgh\nij\n", "1:2"),
        // 範囲があれば行頭から
        ("$:.norm x<enter>", "bc\ndefgh\nij\n", "1:1"),
        ("j$:1norm x<enter>", "bc\ndefgh\nij\n", "1:1"),
        ("$:3norm x<enter>", "abc\ndefgh\nj\n", "3:1"),
        ("$:%norm x<enter>", "bc\nefgh\nj\n", "3:1"),
        ("lvj:norm x<enter>", "bc\nefgh\nij\n", "2:1"),
        ("l:g/e/norm x<enter>", "abc\nefgh\nij\n", "2:1"),
        ("$:.norm x<enter>j$@:", "bc\nefgh\nij\n", "2:1"),
        ("jG$:.norm x<enter><c-o>", "abc\ndefgh\nj\n", "2:1"),
        // 元に戻すと、範囲があってもなくても `:` を打つ前のカーソル（Visual モードから開いたなら `v` の前）
        ("$:.norm x<enter>u", text, "1:3"),
        ("$:3norm x<enter>u", text, "1:3"),
        ("$:norm hx<enter>u", text, "1:3"),
        ("lvj:norm x<enter>u", text, "1:2"),
        ("l:g/e/norm x<enter>u", text, "1:2"),
    ];
    let actual: Vec<_> = cases
        .iter()
        .map(|&(keys_to_send, ..)| {
            let (view, cx) = open(cx, "a.txt", text, text_view);
            keys(cx, keys_to_send);
            (keys_to_send, super::text(&view, cx), place(&view, cx))
        })
        .collect();
    let expected: Vec<_> = cases
        .iter()
        .map(|&(keys_to_send, text, place)| (keys_to_send, text.to_string(), place.to_string()))
        .collect();
    assert_eq!(actual, expected);
}

/// `:norm` が各行の行頭へ動くのは、飛ぶ移動として覚えない（`Ctrl-O` で戻らない。Neovim と同じ）
#[gpui_kit::test]
fn norm_keeps_its_moves_to_the_lines_out_of_the_jump_list(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "a\nb\nc\n", text_view);
    keys(cx, ":%norm A;<enter>");
    let after = text_cursor(&view, cx);
    keys(cx, "<c-o>");
    assert_eq!(text_cursor(&view, cx), after);
}

/// `:g/pattern/norm` は始める前の位置を 1 度だけ覚え、中のキーの飛ぶ移動（`gg`）は覚えない（Neovim と同じ）
#[gpui_kit::test]
fn global_norm_keeps_the_jumps_of_its_keys_out_of_the_jump_list(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "a\nb\nc\n", text_view);
    keys(cx, ":g/c/norm gg<enter>");
    assert_eq!(text_cursor(&view, cx), 0);
    keys(cx, "<c-o>");
    assert_eq!(text_cursor(&view, cx), 0);
    // `:norm` だけなら、中のキーの飛ぶ移動は覚える
    keys(cx, ":3norm gg<enter><c-o>");
    assert_eq!(text_cursor(&view, cx), "a\nb\n".len());
}

/// `text` を開いて `keys_to_send` を打ったあとの、本文とカーソルの行（0 始まり）
fn after_keys(cx: &mut TestAppContext, text: &str, keys_to_send: &str) -> (String, usize) {
    let (view, cx) = open(cx, "a.txt", text, text_view);
    keys(cx, keys_to_send);
    let after = super::text(&view, cx);
    let line = after[..text_cursor(&view, cx)].matches('\n').count();
    (after, line)
}

/// `:g/pattern/norm` のあとの `''`: 最初の行の最初のコマンドを打ち終えたときのカーソルが始める前の位置と同じなら、
/// `''` は 1 つ前のものに戻る（Neovim の `checkpcmark`。最後のカーソルとは比べない）。期待値は Neovim で確かめた
#[gpui_kit::test]
fn global_norm_settles_the_context_mark_after_its_first_command(cx: &mut TestAppContext) {
    for (keys_to_send, text, line) in [
        // 始めた 3 行目で `0` を打つと同じ位置なので、`''` は `3G` の前の 1 行目
        ("3G:g/c/norm 0<enter>''", "a\nb\nc\n", 0),
        // 1 行目へ動いたので、`''` は始めた 3 行目
        ("3G:g/a/norm 0<enter>''", "a\nb\nc\n", 2),
        // 最初のコマンド `j` で始めた位置へ戻る（そのあとの `k` で離れても、比べるのは `j` のあと）
        ("3G:g/b/norm jk<enter>''", "a\nb\nc\n", 0),
        // Insert モードのコマンドは抜けてから比べる（`ix` のあとのカーソルは始めた位置）
        ("3G:g/c/norm ix<enter>''", "a\nb\nxc\n", 0),
        ("3G:g/c/norm Ax<enter>''", "a\nb\ncx\n", 2),
        // 比べるのは最初の行だけ（1 行目で同じ位置なので、`''` は `gg` の前の 3 行目）
        ("3Ggg:g/[ab]/norm 0<enter>''", "a\nb\nc\n", 2),
    ] {
        let after = after_keys(cx, "a\nb\nc\n", keys_to_send);
        assert_eq!(after, (text.to_string(), line), "{keys_to_send}");
    }
}

/// `:g/pattern/norm` の最初のコマンドが `@q` か `.` なら、zz は再生し終えたカーソルで `''` を決める（台帳の
/// 「Neovim と違う所」。Neovim は再生の前のカーソルで比べるので、どちらも `''` は `G` の前の行: 1 つめは 1 行目、
/// 2 つめは 2 行目。Neovim で確かめた）。打ったキーで同じに動けば、Neovim と同じ
#[gpui_kit::test]
fn global_norm_starting_with_a_replay_settles_the_context_mark_after_the_replay(
    cx: &mut TestAppContext,
) {
    for (keys_to_send, text, line) in [
        // マクロ q は `k`。再生して 2 行目へ動いたので、`''` は始めた 3 行目
        ("jqqkq3G:g/c/norm @q<enter>''", "a\nb\nc\n", 2),
        // `.` は `ox<Esc>`。再生して足した 5 行目へ動いたので、`''` は始めた 4 行目。打ったキーなら Neovim と同じ
        ("ox<esc>4G:g/c/norm .<enter>''", "a\nx\nb\nc\nx\n", 3),
        ("ox<esc>4G:g/c/norm ox<enter>''", "a\nx\nb\nc\nx\n", 3),
    ] {
        let after = after_keys(cx, "a\nb\nc\n", keys_to_send);
        assert_eq!(after, (text.to_string(), line), "{keys_to_send}");
    }
}

/// `:norm` で `c)` のあとに Insert モードを抜けた `''` は、次の行へ動く前のカーソルで決める（抜けたあとのカーソルが
/// `''` と同じなので、どの行でも 1 つ前のものに戻る）。期待値は Neovim で確かめた
#[gpui_kit::test]
fn norm_settles_the_context_mark_before_moving_to_the_next_line(cx: &mut TestAppContext) {
    let text = "a. b\nc. d\ne. f\ng. h\n";
    for (keys_to_send, changed, line) in [
        ("2G4G:1,3norm c)x<enter>''", "xb\nxd\nxf\ng. h\n", 1),
        ("2G4G:%norm c)x<enter>''", "xb\nxd\nxf\nxh\n", 1),
        ("3G4G:1,2norm c)x<enter>''", "xb\nxd\ne. f\ng. h\n", 2),
    ] {
        let after = after_keys(cx, text, keys_to_send);
        assert_eq!(after, (changed.to_string(), line), "{keys_to_send}");
    }
}

/// `:norm` の中で開くコマンドラインのテストで開く本文
const NORM_TEXT: &str = "x a\nb a\nc b\n";

/// [`NORM_TEXT`] を開いて `keys_to_send` を打ったあとの、本文・カーソル（`行:列`。1 から）・モード・
/// コマンドラインが開いているか
fn after_norm(cx: &mut TestAppContext, keys_to_send: &str) -> (String, String, ModeKind, bool) {
    let (view, cx) = open(cx, "a.txt", NORM_TEXT, text_view);
    keys(cx, keys_to_send);
    let open = view.read_with(cx, |view, _| view.vim.machine.command_line().is_some());
    (text(&view, cx), place(&view, cx), mode(&view, cx), open)
}

/// `:norm` のキーの中で開いたコマンドライン（`:` `/` `?`）が行のキーの終わりまで開いていれば、取りやめる
/// （`:help :normal`。Enter で確定していないので走らせない）。そのあとの文字は本文に入れず、打ち終えたら Normal
/// モードで、コマンドラインは開いていない。開く前のキーは押し、Insert モードの中の `:` `/` `?` は文字として入る。
/// 期待値は Neovim で確かめた
#[gpui_kit::test]
fn norm_cancels_a_command_line_left_open_by_its_keys(cx: &mut TestAppContext) {
    let cases = [
        (":%norm :s/a/x/<enter>", NORM_TEXT, "3:1"),
        (":1,2norm /b<enter>", NORM_TEXT, "2:1"),
        (":2,3norm ?b<enter>", NORM_TEXT, "3:1"),
        (":g/b/norm :s/a/x/<enter>", NORM_TEXT, "3:1"),
        (":%norm x/b<enter>", " a\n a\n b\n", "3:1"),
        // Visual モードから開いたコマンドラインも取りやめ、抜ける Esc で Normal モードへ
        (":%norm wv:s/a/x/<enter>", NORM_TEXT, "3:3"),
        (
            ":%norm ia:b/c?d<enter>",
            "a:b/c?dx a\na:b/c?db a\na:b/c?dc b\n",
            "3:7",
        ),
    ];
    let actual: Vec<_> = cases
        .iter()
        .map(|&(keys_to_send, ..)| (keys_to_send, after_norm(cx, keys_to_send)))
        .collect();
    let expected: Vec<_> = cases
        .iter()
        .map(|&(keys_to_send, text, place)| {
            let after = (text.to_string(), place.to_string(), ModeKind::Normal, false);
            (keys_to_send, after)
        })
        .collect();
    assert_eq!(actual, expected);
}

/// `:norm` で取りやめたコマンドラインは、`''` も最後の検索（`n` で探すもの）も変えない（`:g` の中なら、最初の
/// コマンドを打ち終えたときに `''` を決める）。`@:` で繰り返した `:norm` の中で取りやめたあとも、続けて打つキーは
/// Vim に届く。期待値は Neovim で確かめた
#[gpui_kit::test]
fn norm_cancelling_a_command_line_keeps_the_context_mark_and_the_last_search(
    cx: &mut TestAppContext,
) {
    let cases = [
        ("3Ggg:1,2norm /b<enter>''", NORM_TEXT, "3:1"),
        ("3Ggg:1,2norm :s/a/x/<enter>''", NORM_TEXT, "3:1"),
        ("2Ggg:g/x/norm :s/a/b/<enter>''", NORM_TEXT, "2:1"),
        // 最後の検索は `c` のまま（`b` なら 3 行目の `b` へ）
        ("/c<enter>gg:1,2norm /b<enter>n", NORM_TEXT, "3:1"),
        // フォーカスを描いていない入力欄に残さない（残すと `x` が Vim に届かない）
        (":1,2norm /b<enter>gg@:x", "x a\n a\nc b\n", "2:1"),
    ];
    let actual: Vec<_> = cases
        .iter()
        .map(|&(keys_to_send, ..)| {
            let (text, place, ..) = after_norm(cx, keys_to_send);
            (keys_to_send, text, place)
        })
        .collect();
    let expected: Vec<_> = cases
        .iter()
        .map(|&(keys_to_send, text, place)| (keys_to_send, text.to_string(), place.to_string()))
        .collect();
    assert_eq!(actual, expected);
}

/// `:` をパレットに出すタブでも、`:norm` の中で開いたコマンドラインはパレットに出さず（出してほしいと知らせるのは、
/// 打った `:` の分だけ）、打ち終えたらパレットを閉じた形（`ExUi::Palette { open: false }`）に戻っている。
/// 続けて打つキーは Vim に届く
#[gpui_kit::test]
fn norm_does_not_ask_for_the_palette_for_a_command_line_in_its_keys(cx: &mut TestAppContext) {
    use super::super::DocumentViewEvent;
    use super::super::command_line::ExUi;

    let (view, cx) = open(cx, "a.txt", NORM_TEXT, text_view);
    view.update(cx, |view, _| view.use_ex_palette());
    let asked = std::rc::Rc::new(std::cell::Cell::new(0));
    let counter = asked.clone();
    cx.update(|_, cx| {
        cx.subscribe(&view, move |_, event: &DocumentViewEvent, _| {
            if matches!(event, DocumentViewEvent::ExPalette(_)) {
                counter.set(counter.get() + 1);
            }
        })
        .detach();
    });
    for (typed, command) in ["%norm :s/a/x/", "1,2norm /b", "g/b/norm ?b"]
        .into_iter()
        .enumerate()
    {
        keys(cx, ":");
        cx.update(|window, cx| {
            view.update(cx, |view, cx| view.submit_ex_palette(command, window, cx));
        });
        cx.run_until_parked();
        let shown = summary(&view, cx);
        assert_eq!(asked.get(), typed + 1, "{command}\n{shown}");
        assert_eq!(text(&view, cx), NORM_TEXT, "{command}\n{shown}");
        assert_eq!(mode(&view, cx), ModeKind::Normal, "{command}\n{shown}");
        view.read_with(cx, |view, _| {
            assert!(view.vim.machine.command_line().is_none(), "{command}");
            assert_eq!(view.vim.ex_ui, ExUi::Palette { open: false }, "{command}");
        });
    }
    keys(cx, "x");
    assert_eq!(text(&view, cx), "x a\nb a\n b\n");
}

/// マクロを記録している間に走った `:norm`・`:g/…/norm` は、打った `:norm …` の確定だけを記録に残し、`:norm` が
/// 押したキーは残さない。`:norm` の中で始めた記録も、`:norm` が押したキーは残さず、そのあとに打ったキーから残す。
/// `:norm` の中の `q` で止めた記録には、打った `:norm …` の確定までが残る。`:norm` のあとの `.` は、`:norm` が
/// 押した変更を繰り返す（今までどおり）。期待値は Neovim で確かめた（レジスタは、`q` が `:norm Ax^M` か
/// `:g/b/norm Ax^M`、`w` が `@q`・`jAz^[`・空・`x:norm q^M`・`x:norm jq^M`）
#[gpui_kit::test]
fn macros_keep_the_typed_norm_but_not_the_keys_it_presses(cx: &mut TestAppContext) {
    let cases = [
        ("qq:norm Ax<enter>qj@q", "ax\nbx\nc\n", "2:2"),
        (
            "qq:norm Ax<enter>q:2,3norm @q<enter>",
            "ax\nbx\ncx\n",
            "3:2",
        ),
        ("qq:g/b/norm Ax<enter>qG@q", "a\nbxx\nc\n", "2:3"),
        ("qq:norm Ax<enter>qjqw@qqj@w", "ax\nbx\ncx\n", "3:2"),
        ("qq:norm Ax<enter>qj.", "ax\nbx\nc\n", "2:2"),
        ("qq:norm Ax<enter>qj@q.", "ax\nbxx\nc\n", "2:3"),
        (":norm qwAy<enter>jAz<esc>qgg@w", "ay\nbzz\nc\n", "2:3"),
        (":norm qwxq<enter>j@w", "\nb\nc\n", "2:1"),
        ("qwx:norm q<enter>j@w", "\n\nc\n", "2:1"),
        ("qwx:norm jq<enter>j@w", "\nb\n\n", "3:1"),
    ];
    let actual: Vec<_> = cases
        .iter()
        .map(|&(keys_to_send, ..)| {
            let (view, cx) = open(cx, "a.txt", "a\nb\nc\n", text_view);
            keys(cx, keys_to_send);
            (keys_to_send, text(&view, cx), place(&view, cx))
        })
        .collect();
    let expected: Vec<_> = cases
        .iter()
        .map(|&(keys_to_send, text, place)| (keys_to_send, text.to_string(), place.to_string()))
        .collect();
    assert_eq!(actual, expected);
}

/// `cases` の `(打つキー, 本文, カーソル)` をそれぞれ `text` を開いて打ち、本文とカーソル（`行:列`。1 から）と、
/// Normal モードに戻っていることを比べる
fn assert_after_keys(cx: &mut TestAppContext, text: &str, cases: &[(&str, &str, &str)]) {
    let actual: Vec<_> = cases
        .iter()
        .map(|&(keys_to_send, ..)| {
            let (view, cx) = open(cx, "a.txt", text, text_view);
            keys(cx, keys_to_send);
            let after = (super::text(&view, cx), place(&view, cx), mode(&view, cx));
            (keys_to_send, after)
        })
        .collect();
    let expected: Vec<_> = cases
        .iter()
        .map(|&(keys_to_send, text, place)| {
            let after = (text.to_string(), place.to_string(), ModeKind::Normal);
            (keys_to_send, after)
        })
        .collect();
    assert_eq!(actual, expected);
}

/// `:norm` のキーの中の `u` は、それまでのこの `:norm` の変更を戻し、カーソルを Neovim と同じ所に置く（`:2norm` の
/// 中で戻すと、`:` を打つ前のカーソル）。期待値は Neovim で確かめた
#[gpui_kit::test]
fn undo_inside_norm_puts_the_cursor_like_neovim(cx: &mut TestAppContext) {
    let text = "abc\ndefg\nhij\n";
    assert_after_keys(
        cx,
        text,
        &[
            ("l:norm xu<enter>", text, "1:2"),
            ("l$:norm xu<enter>", text, "1:3"),
            ("ll:norm xxu<enter>", text, "1:3"),
            (":norm lxhu<enter>", text, "1:1"),
            ("lj:%norm $xu<enter>", text, "3:3"),
            ("l:2norm $xu<enter>", text, "1:2"),
            ("l:%norm xu<enter>u", text, "3:1"),
        ],
    );
}

/// `:g/pattern/norm @q` の q が Insert モードの `Ctrl-O` を含むとき。q が `Ctrl-O` のコマンドまで打ち終えるなら、
/// 打ったキーと同じ。q が `Ctrl-O` で終わる（`Ctrl-O` のあとの `q` で記録を止めた）なら、`:norm` の残りのキーは
/// Insert モードで入り、行のキーが終わったら Normal モードへ戻る。期待値は Neovim で確かめた
#[gpui_kit::test]
fn global_norm_plays_a_macro_with_insert_ctrl_o_like_neovim(cx: &mut TestAppContext) {
    let text = "a\nb1\nc\nb2\n";
    assert_after_keys(
        cx,
        text,
        &[
            (
                "qqAx<c-o>0y<esc>q:g/b/norm @q<enter>",
                "yax\nyb1x\nc\nyb2x\n",
                "4:1",
            ),
            (
                "qqAx<c-o>0y<esc>q:g/b/norm @q<enter>u",
                "yax\nb1\nc\nb2\n",
                "1:1",
            ),
            (
                "qqAx<c-o>qy<esc>:g/b/norm @q<enter>",
                "axy\nb1x\nc\nb2x\n",
                "4:3",
            ),
            (
                "qqAx<c-o>qy<esc>:g/b/norm @qZ<enter>",
                "axy\nb1xZ\nc\nb2xZ\n",
                "4:4",
            ),
            (
                "qqAx<c-o>qy<esc>:g/b/norm @q<enter>u",
                "axy\nb1\nc\nb2\n",
                "1:3",
            ),
            (
                "qqAx<c-o>qy<esc>:%norm @qZ<enter>",
                "axyxZ\nb1xZ\ncxZ\nb2xZ\n",
                "4:4",
            ),
        ],
    );
}

#[gpui_kit::test]
fn move_and_copy_lines_with_m_and_t(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "a\nb\nc\n", text_view);
    keys(cx, ":m$<enter>");
    assert_eq!(text(&view, cx), "b\nc\na\n");
    keys(cx, ":t0<enter>");
    assert_eq!(text(&view, cx), "a\nb\nc\na\n");
}

// MARK: 回数を付けた `:`

/// 回数を付けた `:` で開く本文（5 行）
const COUNTED_TEXT: &str = "abc\ndef\nghi\njkl\nmno\n";
/// 回数を付けた `:` を繰り返す（マクロ・`@:`・`.`）本文（8 行）
const COUNTED_LONG_TEXT: &str = "abc\ndef\nghi\njkl\nmno\npqr\nstu\nvwx\n";

/// 回数を付けて `:` を打つと、入力欄に範囲（`3:` は `.,.+2`、`1:` は `.`）を入れて開き、続けて打ったコマンドはその
/// 行に当たる（Neovim の `N:`）。行の数を越える範囲は当てない（E16）。Visual モードからは回数を使わず選んだ行に、
/// Esc で閉じれば回数は残らない。Insert モードの `Ctrl-O` のあとも同じ。`":` と `@:` は範囲ごと、マクロは打った
/// 回数と `:` を残す（再生すると、そのときの行から数える）。期待値は Neovim で確かめた（`":` は `.,.+2norm x`、
/// マクロのレジスタは `3:norm x^M`）
#[gpui_kit::test]
fn a_count_before_colon_puts_a_range_in_the_command_line(cx: &mut TestAppContext) {
    let cases = [
        (
            COUNTED_TEXT,
            "l3:norm x<enter>",
            "bc\nef\nhi\njkl\nmno\n",
            "3:1",
        ),
        (
            COUNTED_TEXT,
            "j1:norm x<enter>",
            "abc\nef\nghi\njkl\nmno\n",
            "2:1",
        ),
        (
            COUNTED_TEXT,
            "j4:norm x<enter>",
            "abc\nef\nhi\nkl\nno\n",
            "5:1",
        ),
        (COUNTED_TEXT, "jl9:norm x<enter>", COUNTED_TEXT, "2:2"),
        (
            COUNTED_TEXT,
            "vj3:norm x<enter>",
            "bc\nef\nghi\njkl\nmno\n",
            "2:1",
        ),
        (
            COUNTED_TEXT,
            "jl3:<esc>x",
            "abc\ndf\nghi\njkl\nmno\n",
            "2:2",
        ),
        (
            COUNTED_TEXT,
            "ji<c-o>3:s/^./Z/<enter>Y<esc>",
            "abc\nZef\nZhi\nYZkl\nmno\n",
            "4:1",
        ),
        (
            COUNTED_TEXT,
            "l3:norm x<enter>G\":p",
            "bc\nef\nhi\njkl\nm.,.+2norm xno\n",
            "5:12",
        ),
        (
            COUNTED_LONG_TEXT,
            "qa3:norm x<enter>qj@a",
            "bc\nef\nhi\nkl\nno\nqr\nstu\nvwx\n",
            "6:1",
        ),
        (
            COUNTED_LONG_TEXT,
            "qa3:norm x<enter>q@a",
            "bc\nef\ni\nkl\nno\npqr\nstu\nvwx\n",
            "5:1",
        ),
        (
            COUNTED_LONG_TEXT,
            "l3:norm x<enter>j@:",
            "bc\nef\nhi\nkl\nno\nqr\nstu\nvwx\n",
            "6:1",
        ),
        (
            COUNTED_LONG_TEXT,
            "l3:norm x<enter>j.",
            "bc\nef\nhi\nkl\nmno\npqr\nstu\nvwx\n",
            "4:1",
        ),
    ];
    let actual: Vec<_> = cases
        .iter()
        .map(|&(before, keys_to_send, ..)| {
            let (view, cx) = open(cx, "a.txt", before, text_view);
            keys(cx, keys_to_send);
            (keys_to_send, text(&view, cx), place(&view, cx))
        })
        .collect();
    let expected: Vec<_> = cases
        .iter()
        .map(|&(_, keys_to_send, text, place)| (keys_to_send, text.to_string(), place.to_string()))
        .collect();
    assert_eq!(actual, expected);
}

/// 回数を付けて開いた `:` は、入力欄（浮かせたバー）にも、パレットに頼む文字にも範囲が入っている。行の数を越える
/// 範囲を確定したら、範囲が正しくないと知らせる
#[gpui_kit::test]
fn the_range_of_a_counted_colon_shows_in_the_bar_and_the_palette(cx: &mut TestAppContext) {
    use super::super::DocumentViewEvent;

    let (view, cx) = open(cx, "a.txt", COUNTED_TEXT, text_view);
    let field = |view: &Entity<DocumentView>, cx: &mut VisualTestContext| {
        view.read_with(cx, |view, cx| {
            view.vim.command_line.read(cx).value().to_string()
        })
    };
    keys(cx, "3:");
    assert_eq!(field(&view, cx), ".,.+2");
    keys(cx, "<esc>1:");
    assert_eq!(field(&view, cx), ".");
    keys(cx, "<esc>:");
    assert_eq!(field(&view, cx), "");
    keys(cx, "<esc>9:d<enter>");
    assert_eq!(text(&view, cx), COUNTED_TEXT);
    let (shown, error) = message(&view, cx);
    assert!(error && shown.contains("Invalid range"), "{shown}");

    view.update(cx, |view, _| view.use_ex_palette());
    let asked = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let seen = asked.clone();
    cx.update(|_, cx| {
        cx.subscribe(&view, move |_, event: &DocumentViewEvent, _| {
            if let DocumentViewEvent::ExPalette(text) = event {
                seen.borrow_mut().push(text.clone());
            }
        })
        .detach();
    });
    keys(cx, "2:");
    assert_eq!(*asked.borrow(), [".,.+1"]);
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.submit_ex_palette(".,.+1norm x", window, cx);
        });
    });
    cx.run_until_parked();
    assert_eq!(text(&view, cx), "bc\nef\nghi\njkl\nmno\n");
}

// MARK: ログの行

/// 捕まえた行のうち、細かさが `level` で `head` で始まる行の本文
fn logged<'a>(lines: &'a [LogLine], level: log::Level, head: &str) -> Vec<&'a str> {
    lines
        .iter()
        .filter(|line| line.level == level && line.text.starts_with(head))
        .map(|line| line.text.as_str())
        .collect()
}

/// `:` で確定したコマンドは、Event → Effect の行（`ex.handled`）と走った一覧の行の名前（`ex.ran`）を debug に
/// 1 行ずつ書く（確定を `vim.handled` には書かない）。キーを打つだけなら、debug には `ex.` の行も `vim.handled` も
/// 書かず、`vim.handled` を trace にだけ書く
#[gpui_kit::test]
fn a_submitted_ex_command_is_logged_at_debug_and_keys_only_at_trace(cx: &mut TestAppContext) {
    use log::Level::{Debug, Trace};

    let (host, _view, cx) = open_with_host(cx, "/w/a.txt", "abc\n", |_| {});
    let typed = capture_log(|| keys(cx, "x"));
    assert_eq!(logged(&typed, Debug, "ex."), Vec::<&str>::new());
    assert_eq!(logged(&typed, Debug, "vim.handled"), Vec::<&str>::new());
    assert_eq!(
        logged(&typed, Trace, "vim.handled Key(").len(),
        1,
        "{typed:#?}"
    );
    let written = capture_log(|| keys(cx, ":w<enter>"));
    assert_eq!(host.bytes("/w/a.txt"), Some(b"bc\n".to_vec()));
    assert_eq!(
        logged(&written, Debug, "ex."),
        [
            "ex.handled CommandLineSubmitted(\"w\") -> [MoveCursor(0), Write(Unforced)]",
            "ex.ran name=w",
        ]
    );
    assert_eq!(logged(&written, Debug, "vim.handled"), Vec::<&str>::new());
    assert_eq!(
        logged(&written, Trace, "vim.handled CommandLineSubmitted("),
        Vec::<&str>::new()
    );
    // 開いた `:` と打った文字は trace に
    assert!(
        !logged(&written, Trace, "vim.handled Key(").is_empty(),
        "{written:#?}"
    );
}

/// `/` `?` の確定は検索で、Ex コマンドではない: `ex.` の行を書かず、`vim.handled` を trace にだけ書く
#[gpui_kit::test]
fn a_submitted_search_is_not_logged_as_an_ex_command(cx: &mut TestAppContext) {
    use log::Level::{Debug, Trace};

    let (_view, cx) = open(cx, "a.txt", "abc\nfoo\n", text_view);
    let searched = capture_log(|| keys(cx, "/foo<enter>?abc<enter>"));
    assert_eq!(logged(&searched, Debug, "ex."), Vec::<&str>::new());
    assert_eq!(logged(&searched, Debug, "vim.handled"), Vec::<&str>::new());
    let submitted = logged(&searched, Trace, "vim.handled CommandLineSubmitted(");
    assert_eq!(submitted.len(), 2, "{searched:#?}");
    assert!(submitted[0].starts_with("vim.handled CommandLineSubmitted(\"foo\") "));
    assert!(submitted[1].starts_with("vim.handled CommandLineSubmitted(\"abc\") "));
}

/// `ex.ran` は打って確定したコマンドの 1 行だけ: `:g` の中で走るコマンド・`:norm` が打つキー・マクロで再生した
/// コマンドは書かない。名前に空白のある一覧の行は `"…"` で書く
#[gpui_kit::test]
fn ex_ran_names_only_the_submitted_command(cx: &mut TestAppContext) {
    use log::Level::Debug;

    let (view, cx) = open(cx, "a.txt", "a\nb\nc\n", text_view);
    let global = capture_log(|| keys(cx, ":g/[ab]/norm A;<enter>"));
    assert_eq!(text(&view, cx), "a;\nb;\nc\n");
    assert_eq!(logged(&global, Debug, "ex.ran"), ["ex.ran name=g"]);
    let normal = capture_log(|| keys(cx, ":%norm A!<enter>"));
    assert_eq!(text(&view, cx), "a;!\nb;!\nc!\n");
    assert_eq!(logged(&normal, Debug, "ex.ran"), ["ex.ran name=norm"]);
    keys(cx, "ggqq:s/!/?/<enter>jq");
    let replayed = capture_log(|| keys(cx, "@q"));
    assert_eq!(text(&view, cx), "a;?\nb;?\nc!\n");
    assert_eq!(logged(&replayed, Debug, "ex."), Vec::<&str>::new());
    let set = capture_log(|| keys(cx, ":set nowrap<enter>"));
    assert_eq!(logged(&set, Debug, "ex.ran"), ["ex.ran name=\"set wrap\""]);
}

/// 外部コマンドの行のうち、`ex.external_` で始まる行（かかった時間は毎回違うので `ms=_` にそろえる）
fn external_lines(lines: &[LogLine]) -> Vec<(log::Level, String)> {
    lines
        .iter()
        .filter(|line| line.text.starts_with("ex.external_"))
        .map(|line| {
            let text = line
                .text
                .split(' ')
                .map(|pair| {
                    if pair.starts_with("ms=") {
                        "ms=_"
                    } else {
                        pair
                    }
                })
                .collect::<Vec<_>>()
                .join(" ");
            (line.level, text)
        })
        .collect()
}

/// 外部コマンドを動かし始めた（使い方と入力の大きさ）・終わった（成否・終了コード・かかった時間・出力の大きさ）を
/// 書く。成功は debug、失敗は warn。コマンドの文・入力・出力・失敗の文は書かない
#[gpui_kit::test]
fn external_commands_are_logged_without_their_text(cx: &mut TestAppContext) {
    use log::Level::{Debug, Warn};

    let (host, _view, cx) = open_with_host(cx, "/w/a.txt", "b\na\nc\n", |_| {});
    let run = capture_log(|| {
        keys(cx, ":!echo ZZSECRET<enter>");
        assert!(host.finish_command(0, Ok("ZZSECRET\n".to_string())));
        cx.run_until_parked();
    });
    assert_eq!(
        external_lines(&run),
        [
            (
                Debug,
                "ex.external_started kind=run input_bytes=0".to_string()
            ),
            (
                Debug,
                "ex.external_finished ok=true code=0 ms=_ output_bytes=9".to_string()
            ),
        ]
    );
    let filter = capture_log(|| {
        keys(cx, ":%!sort -ZZSECRET<enter>");
        assert!(host.finish_command(
            1,
            Err(CommandFailure::new(
                "sort: invalid option ZZSECRET",
                Some(2)
            ))
        ));
        cx.run_until_parked();
    });
    assert_eq!(
        external_lines(&filter),
        [
            (
                Debug,
                "ex.external_started kind=filter input_bytes=6".to_string()
            ),
            (
                Warn,
                "ex.external_finished ok=false code=2 ms=_".to_string()
            ),
        ]
    );
    // 動かせなかった・シグナルで止まったなど、終了コードがない失敗は `code=none`
    let read = capture_log(|| {
        keys(cx, ":r !ZZSECRET<enter>");
        assert!(host.finish_command(2, Err(CommandFailure::new("Cannot start ZZSECRET", None))));
        cx.run_until_parked();
    });
    assert_eq!(
        external_lines(&read),
        [
            (
                Debug,
                "ex.external_started kind=read input_bytes=0".to_string()
            ),
            (
                Warn,
                "ex.external_finished ok=false code=none ms=_".to_string()
            ),
        ]
    );
    for line in run.iter().chain(&filter).chain(&read) {
        if line.text.starts_with("ex.external_") {
            assert!(!line.text.contains("ZZSECRET"), "{line:?}");
        }
    }
}

// MARK: 日本語入力で変換している途中

/// 変換している途中か
fn composing(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> bool {
    view.read_with(cx, |view, cx| view.editor.read(cx).is_composing())
}

/// `:r !` の出力が、日本語入力で変換している途中に届いたら差し込まず、待っている間にテキストが変わったと知らせる
/// （変換中の文字は履歴に入っていないので、差し込むと変換中の文字と入れ替わる）。変換はそのまま続けられる
#[gpui_kit::test]
fn read_bang_output_is_not_inserted_while_composing(cx: &mut TestAppContext) {
    let (host, view, cx) = open_with_host(cx, "/w/a.txt", "abc\ndef\n", |_| {});
    keys(cx, ":r !date<enter>");
    keys(cx, "GA");
    mark(&view, cx, "ね");
    assert!(host.finish_command(0, Ok("X\n".to_string())));
    cx.run_until_parked();
    assert_eq!(text(&view, cx), "abc\ndefね\n");
    assert!(composing(&view, cx));
    assert_eq!(
        message(&view, cx),
        (
            "The text changed while waiting, so the result was not applied".to_string(),
            true
        )
    );
    commit(&view, cx, "猫");
    keys(cx, "<esc>");
    assert_eq!(text(&view, cx), "abc\ndef猫\n");
}

/// `:{範囲}!` の出力も、変換している途中に届いたら当てない
#[gpui_kit::test]
fn filter_output_is_not_applied_while_composing(cx: &mut TestAppContext) {
    let (host, view, cx) = open_with_host(cx, "/w/a.txt", "b\na\nc\n", |_| {});
    keys(cx, ":1,2!sort<enter>");
    keys(cx, "GA");
    mark(&view, cx, "ね");
    assert!(host.finish_command(0, Ok("a\nb\n".to_string())));
    cx.run_until_parked();
    assert_eq!(text(&view, cx), "b\na\ncね\n");
    assert!(composing(&view, cx));
    commit(&view, cx, "猫");
    keys(cx, "<esc>");
    assert_eq!(text(&view, cx), "b\na\nc猫\n");
}
