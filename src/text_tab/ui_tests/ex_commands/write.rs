//! ファイルに書く Ex コマンド（`:sav 名前`・`:w 名前`）と、読み取り専用のタブの保存（保存・`:w`・`:w!`・`:wq`・`:x`・
//! `ZZ`）。
//!
//! 書く前に確かめること（ほかで書き換えられた・もうある名前・読み取り専用）の決まりは Core の付帯情報のテスト
//! （`app/document/tests.rs`）。ここでは、テキストのタブがその決まりで書く・書かない・知らせる・タブの名前を
//! 変えることを確かめる。自分のファイルを別の名前で指したときは `save_target.rs`。

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::app::document::DocumentEvent;
use zz_core::app::status_notice::Severity;
use zz_core::vim::ModeKind;

use super::super::super::testing::{open_window, selected_tab, summary, text_pane_config};
use super::super::super::{TextTab, TextTabEvent};
use super::super::{file_text, open_path, text, unsaved, untitled_session};
use crate::host::memory::MemoryHost;
use crate::test_support::keys;

/// ホームフォルダ（無題のタブの相対パスの基準）。記憶の中だけに置く
const HOME: &str = "/home/u";

/// もうある名前に `!` なしで書こうとしたときの知らせ
const FILE_EXISTS: &str = "E13: File exists (add ! to override)";

/// 読み取り専用のタブを保存しようとしたときの知らせ
const SAVE_BLOCKED: &str = "Cannot save: the tab is read-only";

/// 外界 `host` のファイル `path` をテキストのタブで開く
fn open_in<'a>(
    cx: &'a mut TestAppContext,
    host: &Arc<MemoryHost>,
    path: &str,
) -> (Entity<TextTab>, &'a mut VisualTestContext) {
    let (workspace, cx) = open_window(cx, host, None, text_pane_config());
    open_path(&workspace, cx, path);
    let tab = selected_tab(&workspace, cx);
    (tab, cx)
}

/// `path`（中身 `text`）だけを置いた外界で、`path` をテキストのタブで開く
fn open_with_host<'a>(
    cx: &'a mut TestAppContext,
    path: &str,
    text: &str,
) -> (Arc<MemoryHost>, Entity<TextTab>, &'a mut VisualTestContext) {
    let host = Arc::new(MemoryHost::default().with_file(path, text));
    let (tab, cx) = open_in(cx, &host, path);
    (host, tab, cx)
}

/// 外界 `host` で、中身 `text` の無題のタブをテキストのタブで開く
fn open_untitled<'a>(
    cx: &'a mut TestAppContext,
    host: &Arc<MemoryHost>,
    text: &str,
) -> (Entity<TextTab>, &'a mut VisualTestContext) {
    let (workspace, cx) = open_window(cx, host, Some(untitled_session(text)), text_pane_config());
    let tab = selected_tab(&workspace, cx);
    (tab, cx)
}

/// ステータスバーの知らせと、それがエラーか
fn message(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> (String, bool) {
    let shown = cx.update(|_, cx| tab.read(cx).message_text());
    shown.map_or((String::new(), false), |(text, severity)| {
        (text, severity == Severity::Error)
    })
}

fn path(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> Option<PathBuf> {
    cx.update(|_, cx| tab.read(cx).path().map(Path::to_path_buf))
}

fn title(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> String {
    cx.update(|_, cx| tab.read(cx).title())
}

fn read_only(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> bool {
    cx.update(|_, cx| tab.read(cx).is_read_only())
}

fn toggle_read_only(tab: &Entity<TextTab>, cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        tab.update(cx, |tab, cx| {
            tab.send_document(DocumentEvent::ToggleReadOnly, window, cx);
        });
    });
    cx.run_until_parked();
}

/// 保存（Cmd-S・メニュー・パレットと同じ）
fn save(tab: &Entity<TextTab>, cx: &mut VisualTestContext) {
    cx.update(|window, cx| tab.update(cx, |tab, cx| tab.save(window, cx)));
    cx.run_until_parked();
}

/// タブが閉じたいと知らせた回数を数える（閉じたあとの知らせを添えたものも）
fn count_close_requests(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> Rc<Cell<usize>> {
    let count = Rc::new(Cell::new(0));
    let counter = count.clone();
    cx.update(|_, cx| {
        cx.subscribe(tab, move |_, event: &TextTabEvent, _| {
            if matches!(
                event,
                TextTabEvent::CloseRequested | TextTabEvent::CloseWithNotice(_)
            ) {
                counter.set(counter.get() + 1);
            }
        })
        .detach();
    });
    count
}

// ---- `:sav` ----

/// `:sav 名前` は新しい名前に書いてそのファイルのタブになり、続けて `:w` を打つと新しい名前のほうに書く
#[gpui_kit::test]
fn saveas_writes_under_the_new_name_and_keeps_editing_that_file(cx: &mut TestAppContext) {
    let (host, tab, cx) = open_with_host(cx, "/w/a.txt", "abc\n");
    keys(cx, "x:sav b.txt<enter>");
    assert_eq!(file_text(&host, "/w/b.txt").as_deref(), Some("bc\n"));
    assert_eq!(file_text(&host, "/w/a.txt").as_deref(), Some("abc\n"));
    assert_eq!(path(&tab, cx), Some(PathBuf::from("/w/b.txt")));
    assert!(!unsaved(&tab, cx), "{}", summary(&tab, cx));
    keys(cx, "x:w<enter>");
    assert_eq!(file_text(&host, "/w/b.txt").as_deref(), Some("c\n"));
    assert_eq!(file_text(&host, "/w/a.txt").as_deref(), Some("abc\n"));
}

#[gpui_kit::test]
fn saveas_that_cannot_write_keeps_the_old_name(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", "abc\n")
            .with_unwritable("/w/locked.txt"),
    );
    let (tab, cx) = open_in(cx, &host, "/w/a.txt");
    keys(cx, ":sav locked.txt<enter>");
    let (shown, error) = message(&tab, cx);
    assert!(error && shown.starts_with("Cannot save"), "{shown}");
    assert_eq!(path(&tab, cx), Some(PathBuf::from("/w/a.txt")));
}

/// 今のファイルと同じ名前の `:sav` は `:w` と同じ段取り: ほかで書き換えられたファイルにも、消えてほかで作り直された
/// ファイルにも、`!` なしでは書かずに知らせる。`:sav!` で書く
#[gpui_kit::test]
fn saveas_to_the_own_name_checks_the_disk_like_write(cx: &mut TestAppContext) {
    let (host, tab, cx) = open_with_host(cx, "/w/a.txt", "abc\n");
    keys(cx, "x");
    host.write_file("/w/a.txt", "from vim\n");
    keys(cx, ":sav a.txt<enter>");
    assert_eq!(file_text(&host, "/w/a.txt").as_deref(), Some("from vim\n"));
    assert!(message(&tab, cx).1, "{}", summary(&tab, cx));
    keys(cx, ":sav! a.txt<enter>");
    assert_eq!(file_text(&host, "/w/a.txt").as_deref(), Some("bc\n"));
    host.remove_file("/w/a.txt");
    host.write_file("/w/a.txt", "again\n");
    keys(cx, "x:sav /w/a.txt<enter>");
    assert_eq!(file_text(&host, "/w/a.txt").as_deref(), Some("again\n"));
    assert!(message(&tab, cx).1, "{}", summary(&tab, cx));
    keys(cx, ":sav! /w/a.txt<enter>");
    assert_eq!(file_text(&host, "/w/a.txt").as_deref(), Some("c\n"));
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
    let (tab, cx) = open_in(cx, &host, "/w/a.txt");
    keys(cx, "x:sav b.txt<enter>");
    assert_eq!(file_text(&host, "/w/b.txt").as_deref(), Some("other\n"));
    assert_eq!(message(&tab, cx), (FILE_EXISTS.to_string(), true));
    assert_eq!(path(&tab, cx), Some(PathBuf::from("/w/a.txt")));
    assert!(unsaved(&tab, cx));
    keys(cx, ":sav a.txt<enter>");
    assert_eq!(file_text(&host, "/w/a.txt").as_deref(), Some("bc\n"));
    keys(cx, "x:sav! b.txt<enter>");
    assert_eq!(file_text(&host, "/w/b.txt").as_deref(), Some("c\n"));
    assert_eq!(path(&tab, cx), Some(PathBuf::from("/w/b.txt")));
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
    let (tab, cx) = open_untitled(cx, &host, "memo\n");
    for name in ["memo.txt", "~/memo.txt", "/home/u/memo.txt", "notes"] {
        keys(cx, &format!(":sav {name}<enter>"));
        assert_eq!(message(&tab, cx), (FILE_EXISTS.to_string(), true), "{name}");
        assert_eq!(path(&tab, cx), None, "{name}");
    }
    assert_eq!(
        file_text(&host, "/home/u/memo.txt").as_deref(),
        Some("old\n")
    );
    keys(cx, ":sav! memo.txt<enter>");
    assert_eq!(
        file_text(&host, "/home/u/memo.txt").as_deref(),
        Some("memo\n")
    );
}

/// 無題のタブに名前を付けると、そのファイルのタブになる（相対パスはホームフォルダから）
#[gpui_kit::test]
fn saveas_on_an_untitled_tab_turns_it_into_that_file(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_home(HOME));
    let (tab, cx) = open_untitled(cx, &host, "memo\n");
    keys(cx, ":sav memo.txt<enter>");
    assert_eq!(
        file_text(&host, "/home/u/memo.txt").as_deref(),
        Some("memo\n")
    );
    assert_eq!(path(&tab, cx), Some(PathBuf::from("/home/u/memo.txt")));
    assert_eq!(title(&tab, cx), "memo.txt");
}

// ---- `:w 名前` ----

/// `:w 名前` は、テキストをそのファイルに書く。タブは今のファイルのままで、保存していない変更も残る（Neovim と
/// 同じ）。続けて `:w` を打つと、今のファイルに書く
#[gpui_kit::test]
fn write_with_a_name_writes_a_copy_and_keeps_the_tab(cx: &mut TestAppContext) {
    let (host, tab, cx) = open_with_host(cx, "/w/a.txt", "abc\n");
    keys(cx, "x:w b.txt<enter>");
    assert_eq!(file_text(&host, "/w/b.txt").as_deref(), Some("bc\n"));
    assert_eq!(file_text(&host, "/w/a.txt").as_deref(), Some("abc\n"));
    assert_eq!(path(&tab, cx), Some(PathBuf::from("/w/a.txt")));
    assert_eq!(title(&tab, cx), "a.txt");
    assert!(unsaved(&tab, cx));
    assert!(!message(&tab, cx).1, "{}", summary(&tab, cx));
    keys(cx, ":w<enter>");
    assert_eq!(file_text(&host, "/w/a.txt").as_deref(), Some("bc\n"));
    assert!(!unsaved(&tab, cx));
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
    let (tab, cx) = open_in(cx, &host, "/w/a.txt");
    keys(cx, "x:w b.txt<enter>");
    assert_eq!(file_text(&host, "/w/b.txt").as_deref(), Some("other\n"));
    assert_eq!(message(&tab, cx), (FILE_EXISTS.to_string(), true));
    keys(cx, ":w! b.txt<enter>");
    assert_eq!(file_text(&host, "/w/b.txt").as_deref(), Some("bc\n"));
    assert_eq!(path(&tab, cx), Some(PathBuf::from("/w/a.txt")));
    assert!(unsaved(&tab, cx));
    keys(cx, ":w a.txt<enter>");
    assert_eq!(file_text(&host, "/w/a.txt").as_deref(), Some("bc\n"));
    assert!(!unsaved(&tab, cx), "{}", summary(&tab, cx));
}

/// 無題のタブの `:w 名前` は `:sav 名前` と同じく、そのファイルのタブにして保存済みにする（Neovim と同じ）
#[gpui_kit::test]
fn write_with_a_name_from_an_untitled_tab_turns_it_into_that_file(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_home(HOME));
    let (tab, cx) = open_untitled(cx, &host, "memo\n");
    keys(cx, ":w memo.txt<enter>");
    assert_eq!(
        file_text(&host, "/home/u/memo.txt").as_deref(),
        Some("memo\n")
    );
    assert_eq!(path(&tab, cx), Some(PathBuf::from("/home/u/memo.txt")));
    assert_eq!(title(&tab, cx), "memo.txt");
    assert!(!unsaved(&tab, cx), "{}", summary(&tab, cx));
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
    let (tab, cx) = open_untitled(cx, &host, "memo\n");
    keys(cx, ":w memo.txt<enter>");
    assert_eq!(message(&tab, cx), (FILE_EXISTS.to_string(), true));
    assert_eq!(
        file_text(&host, "/home/u/memo.txt").as_deref(),
        Some("old\n")
    );
    assert_eq!(path(&tab, cx), None);
    keys(cx, ":w! memo.txt<enter>");
    assert_eq!(
        file_text(&host, "/home/u/memo.txt").as_deref(),
        Some("memo\n")
    );
    assert_eq!(path(&tab, cx), Some(PathBuf::from("/home/u/memo.txt")));
}

// ---- 読み取り専用のタブの保存 ----

/// 書き換えてから読み取り専用にしたタブを開く（`/w/a.txt` の中身は `abc`、タブは `bc`）
fn edited_read_only(
    cx: &mut TestAppContext,
) -> (Arc<MemoryHost>, Entity<TextTab>, &mut VisualTestContext) {
    let (host, tab, cx) = open_with_host(cx, "/w/a.txt", "abc\n");
    keys(cx, "x");
    toggle_read_only(&tab, cx);
    (host, tab, cx)
}

/// 読み取り専用のタブは、保存（Cmd-S・メニュー・パレット）でも `:w` でも、自分のファイルに書かない
#[gpui_kit::test]
fn saving_a_read_only_tab_does_not_overwrite_its_file(cx: &mut TestAppContext) {
    let (host, tab, cx) = edited_read_only(cx);
    save(&tab, cx);
    assert_eq!(file_text(&host, "/w/a.txt").as_deref(), Some("abc\n"));
    assert_eq!(message(&tab, cx), (SAVE_BLOCKED.to_string(), true));
    assert!(
        unsaved(&tab, cx),
        "書いていないので、保存していない変更のまま"
    );
    keys(cx, ":w<enter>");
    assert_eq!(file_text(&host, "/w/a.txt").as_deref(), Some("abc\n"));
    assert_eq!(message(&tab, cx), (SAVE_BLOCKED.to_string(), true));
    // 読み取り専用を解けば書ける
    toggle_read_only(&tab, cx);
    save(&tab, cx);
    assert_eq!(file_text(&host, "/w/a.txt").as_deref(), Some("bc\n"));
}

/// `:w!` は読み取り専用でも書く（Neovim と同じ）。タブは読み取り専用のまま
#[gpui_kit::test]
fn write_with_a_bang_overwrites_the_file_of_a_read_only_tab(cx: &mut TestAppContext) {
    let (host, tab, cx) = edited_read_only(cx);
    keys(cx, ":w!<enter>");
    assert_eq!(file_text(&host, "/w/a.txt").as_deref(), Some("bc\n"));
    assert!(!unsaved(&tab, cx), "{}", summary(&tab, cx));
    assert!(read_only(&tab, cx));
}

/// 読み取り専用のタブでも、ほかのファイルへの `:w 名前` は書く（`:sav` と同じ）。タブは読み取り専用のまま、自分の
/// ファイルにも書かない
#[gpui_kit::test]
fn write_with_a_name_from_a_read_only_tab_writes_the_other_file(cx: &mut TestAppContext) {
    let (host, tab, cx) = edited_read_only(cx);
    keys(cx, ":w b.txt<enter>");
    assert_eq!(file_text(&host, "/w/b.txt").as_deref(), Some("bc\n"));
    assert_eq!(file_text(&host, "/w/a.txt").as_deref(), Some("abc\n"));
    assert!(read_only(&tab, cx));
    assert!(unsaved(&tab, cx));
}

/// 読み取り専用で変更があれば、`:wq` `:x` `ZZ` は書かず、閉じもしない。`:wq!` は書いて閉じる
#[gpui_kit::test]
fn write_quit_on_a_read_only_tab_neither_saves_nor_closes_without_a_bang(cx: &mut TestAppContext) {
    let (host, tab, cx) = edited_read_only(cx);
    let closes = count_close_requests(&tab, cx);
    for command in [":wq<enter>", ":x<enter>", "ZZ"] {
        keys(cx, command);
        assert_eq!(
            file_text(&host, "/w/a.txt").as_deref(),
            Some("abc\n"),
            "{command}"
        );
        assert_eq!(closes.get(), 0, "{command}");
        assert_eq!(message(&tab, cx), (SAVE_BLOCKED.to_string(), true));
    }
    keys(cx, ":wq!<enter>");
    assert_eq!(file_text(&host, "/w/a.txt").as_deref(), Some("bc\n"));
    assert_eq!(closes.get(), 1);
}

/// 読み取り専用で変更があっても、`:x!` は書いて閉じる
#[gpui_kit::test]
fn exit_with_a_bang_on_a_read_only_tab_saves_and_closes(cx: &mut TestAppContext) {
    let (host, tab, cx) = edited_read_only(cx);
    let closes = count_close_requests(&tab, cx);
    keys(cx, ":x!<enter>");
    assert_eq!(file_text(&host, "/w/a.txt").as_deref(), Some("bc\n"));
    assert_eq!(closes.get(), 1);
}

/// 置換モードのまま読み取り専用にすると、打った文字は上書きせず、保存もしない。Esc で抜けたあとの `:w` `:wq` `:x`
/// `ZZ` も書かず、`:wq!` は書いて閉じる
#[gpui_kit::test]
fn read_only_set_during_replace_mode_blocks_typing_and_saving(cx: &mut TestAppContext) {
    let (host, tab, cx) = open_with_host(cx, "/w/a.txt", "abc\n");
    let mode = |cx: &mut VisualTestContext| tab.read_with(cx, |tab, _| tab.mode());
    keys(cx, "Rx");
    toggle_read_only(&tab, cx);
    keys(cx, "yz");
    assert_eq!(text(&tab, cx), "xbc\n", "{}", summary(&tab, cx));
    assert_eq!(mode(cx), ModeKind::Replace);
    save(&tab, cx);
    assert_eq!(file_text(&host, "/w/a.txt").as_deref(), Some("abc\n"));
    assert_eq!(message(&tab, cx), (SAVE_BLOCKED.to_string(), true));
    keys(cx, "<esc>");
    assert_eq!(mode(cx), ModeKind::Normal);
    let closes = count_close_requests(&tab, cx);
    for command in [":w<enter>", ":wq<enter>", ":x<enter>", "ZZ"] {
        keys(cx, command);
        assert_eq!(
            file_text(&host, "/w/a.txt").as_deref(),
            Some("abc\n"),
            "{command}"
        );
        assert_eq!(closes.get(), 0, "{command}");
        assert_eq!(message(&tab, cx), (SAVE_BLOCKED.to_string(), true));
    }
    keys(cx, ":wq!<enter>");
    assert_eq!(file_text(&host, "/w/a.txt").as_deref(), Some("xbc\n"));
    assert_eq!(closes.get(), 1);
}

/// 読み取り専用で変更がなければ、`ZZ` は書かずに閉じる（書くものがない。Vim の `:x` と同じ）。ほかのアプリが
/// 消したファイルも作り直さない
#[gpui_kit::test]
fn write_quit_on_an_unchanged_read_only_tab_closes_without_writing(cx: &mut TestAppContext) {
    let (host, tab, cx) = open_with_host(cx, "/w/a.txt", "abc\n");
    toggle_read_only(&tab, cx);
    let closes = count_close_requests(&tab, cx);
    host.remove_file("/w/a.txt");
    keys(cx, "ZZ");
    assert_eq!(closes.get(), 1);
    assert_eq!(file_text(&host, "/w/a.txt"), None);
}

/// 読み取り専用のタブも、`:sav` で別のファイルには書ける（タブはそのファイルの読み取り専用のタブになる）。
/// 自分のファイルへの `:sav` は上書きなので止め、`:sav!` なら書く
#[gpui_kit::test]
fn saveas_from_a_read_only_tab_writes_other_files_but_not_its_own(cx: &mut TestAppContext) {
    let (host, tab, cx) = edited_read_only(cx);
    keys(cx, ":sav ./a.txt<enter>");
    assert_eq!(file_text(&host, "/w/a.txt").as_deref(), Some("abc\n"));
    assert_eq!(message(&tab, cx), (SAVE_BLOCKED.to_string(), true));
    keys(cx, ":sav b.txt<enter>");
    assert_eq!(file_text(&host, "/w/b.txt").as_deref(), Some("bc\n"));
    assert_eq!(path(&tab, cx), Some(PathBuf::from("/w/b.txt")));
    assert!(read_only(&tab, cx));
    // 新しいファイルが自分のファイルになる
    toggle_read_only(&tab, cx);
    keys(cx, "x");
    toggle_read_only(&tab, cx);
    keys(cx, ":w<enter>");
    assert_eq!(file_text(&host, "/w/b.txt").as_deref(), Some("bc\n"));
    keys(cx, ":sav! b.txt<enter>");
    assert_eq!(file_text(&host, "/w/b.txt").as_deref(), Some("c\n"));
    assert_eq!(file_text(&host, "/w/a.txt").as_deref(), Some("abc\n"));
}

/// 読み取り専用の無題のタブも、保存先を選べば書ける（自分のファイルはまだない）
#[gpui_kit::test]
fn saving_a_read_only_untitled_tab_writes_where_chosen(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (tab, cx) = open_untitled(cx, &host, "memo\n");
    toggle_read_only(&tab, cx);
    save(&tab, cx);
    cx.simulate_new_path_selection(|_| Some(PathBuf::from("/w/memo.txt")));
    cx.run_until_parked();
    assert_eq!(file_text(&host, "/w/memo.txt").as_deref(), Some("memo\n"));
    assert_eq!(path(&tab, cx), Some(PathBuf::from("/w/memo.txt")));
}
