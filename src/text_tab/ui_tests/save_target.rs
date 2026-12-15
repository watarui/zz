//! 保存先が自分のファイルか: `:sav 名前`・`:w 名前`・名前を付けて保存のダイアログの保存先は、別の名前（シンボリック
//! リンク・`..` を含むパス）で自分のファイルを指していても、解いてから比べて自分のファイルとみなす。自分のファイルなら、
//! 保存と同じ段取りで書く（ほかで書き換えられていれば止め、読み取り専用なら書かない）。
//!
//! 自分のファイルのレーンが止まっている間の動きは、ウインドウのテスト（`workspace/ui_tests/held_lane_tests.rs`）。

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::app::document::{DocumentEvent, DocumentNotice};
use zz_core::config::KeyStyle;
use zz_core::i18n::Message;

use super::super::TextTab;
use super::super::testing::{open_window, selected_tab, summary, text_pane_config};
use super::{file_text, message, open_path, unsaved};
use crate::actions::Save;
use crate::host::memory::MemoryHost;
use crate::notices::Shown;
use crate::test_support::{act, keys};

/// ほかのアプリが書いた中身
const ELSEWHERE: &str = "from vim\n";

/// `abc` の `/w/a.txt` と、それを指すシンボリックリンク `/w/link.txt` を置いた外界で、`/w/a.txt` をテキストのタブで
/// 開く
fn open_linked(
    cx: &mut TestAppContext,
) -> (Arc<MemoryHost>, Entity<TextTab>, &mut VisualTestContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", "abc\n")
            .with_symlink("/w/link.txt", "/w/a.txt"),
    );
    let (workspace, cx) = open_window(cx, &host, None, text_pane_config());
    open_path(&workspace, cx, "/w/a.txt");
    let tab = selected_tab(&workspace, cx);
    (host, tab, cx)
}

/// タブのファイル
fn path(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> Option<PathBuf> {
    cx.update(|_, cx| tab.read(cx).path().map(Path::to_path_buf))
}

/// 名前を付けて保存のダイアログで `to` を選ぶ（ダイアログは、基準のフォルダが届いてから出る）
fn save_as_dialog(tab: &Entity<TextTab>, cx: &mut VisualTestContext, to: &str) {
    cx.update(|window, cx| tab.update(cx, |tab, cx| tab.save_as(window, cx)));
    cx.run_until_parked();
    let to = PathBuf::from(to);
    cx.simulate_new_path_selection(move |_| Some(to));
    cx.run_until_parked();
}

/// ほかで書き換えられていたので止めた知らせ（Vim のキー）
fn changed_elsewhere() -> String {
    DocumentNotice::ChangedOnDisk(KeyStyle::Vim)
        .message()
        .to_string()
}

/// ほかの知らせを出しておく（次に同じ知らせが出たことを見分けるため）
fn show_other_notice(tab: &Entity<TextTab>, cx: &mut VisualTestContext) {
    cx.update(|_, cx| {
        tab.update(cx, |tab, _| {
            tab.set_notice(Shown::info(&Message::from("other")));
        });
    });
}

/// `:sav` で自分のファイルを指すリンクを書いたら、`:w` と同じく自分のファイルに書く（タブはリンクの名前にならない）
#[gpui_kit::test]
fn save_as_a_link_to_its_own_file_saves_like_write(cx: &mut TestAppContext) {
    let (host, tab, cx) = open_linked(cx);
    keys(cx, "x:sav /w/link.txt<enter>");
    cx.run_until_parked();
    assert_eq!(
        file_text(&host, "/w/a.txt").as_deref(),
        Some("bc\n"),
        "{}",
        summary(&tab, cx)
    );
    assert_eq!(path(&tab, cx).as_deref(), Some(Path::new("/w/a.txt")));
    assert!(!unsaved(&tab, cx), "{}", summary(&tab, cx));
}

/// `:w` で自分のファイルを `..` を含むパスで書いたら、写しでなく `:w` と同じく保存する
#[gpui_kit::test]
fn write_to_a_dotted_name_of_its_own_file_saves_like_write(cx: &mut TestAppContext) {
    let (host, tab, cx) = open_linked(cx);
    keys(cx, "x:w /w/sub/../a.txt<enter>");
    cx.run_until_parked();
    assert_eq!(
        file_text(&host, "/w/a.txt").as_deref(),
        Some("bc\n"),
        "{}",
        summary(&tab, cx)
    );
    assert!(!unsaved(&tab, cx), "{}", summary(&tab, cx));
}

/// 止めた保存のあと、名前を付けて保存のダイアログで今のファイルを選んでも（`..` を含むパスで指しても）、保存と同じく
/// 書かずに止める（`:sav` で今のファイルを指したときと同じ）。別のファイルを選べば書く
#[gpui_kit::test]
fn the_save_as_dialog_on_its_own_file_stops_like_saving(cx: &mut TestAppContext) {
    let (host, tab, cx) = open_linked(cx);
    keys(cx, "x");
    host.write_file("/w/a.txt", ELSEWHERE);
    act(cx, Save);
    cx.run_until_parked();
    assert_eq!(message(&tab, cx), Some(changed_elsewhere()));
    show_other_notice(&tab, cx);
    save_as_dialog(&tab, cx, "/w/a.txt");
    assert_eq!(file_text(&host, "/w/a.txt").as_deref(), Some(ELSEWHERE));
    assert_eq!(message(&tab, cx), Some(changed_elsewhere()));
    show_other_notice(&tab, cx);
    save_as_dialog(&tab, cx, "/w/sub/../a.txt");
    assert_eq!(file_text(&host, "/w/a.txt").as_deref(), Some(ELSEWHERE));
    assert_eq!(message(&tab, cx), Some(changed_elsewhere()));
    assert!(unsaved(&tab, cx), "{}", summary(&tab, cx));

    save_as_dialog(&tab, cx, "/w/b.txt");
    assert_eq!(file_text(&host, "/w/b.txt").as_deref(), Some("bc\n"));
    assert_eq!(file_text(&host, "/w/a.txt").as_deref(), Some(ELSEWHERE));
}

/// 名前を付けて保存のダイアログで、今のファイルを指すシンボリックリンクを選んでも、今のファイルとして保存と同じく
/// 止める
#[gpui_kit::test]
fn the_save_as_dialog_on_a_link_to_its_own_file_stops_like_saving(cx: &mut TestAppContext) {
    let (host, tab, cx) = open_linked(cx);
    keys(cx, "x");
    host.write_file("/w/a.txt", ELSEWHERE);
    save_as_dialog(&tab, cx, "/w/link.txt");
    assert_eq!(file_text(&host, "/w/a.txt").as_deref(), Some(ELSEWHERE));
    assert_eq!(message(&tab, cx), Some(changed_elsewhere()));
    assert!(unsaved(&tab, cx), "{}", summary(&tab, cx));
}

/// 読み取り専用のタブの名前を付けて保存（ダイアログ）は、別のファイルには書き、自分のファイル（シンボリックリンク
/// 越しも）には書かない
#[gpui_kit::test]
fn save_as_dialog_from_a_read_only_tab_refuses_its_own_file(cx: &mut TestAppContext) {
    let (host, tab, cx) = open_linked(cx);
    keys(cx, "x");
    cx.update(|window, cx| {
        tab.update(cx, |tab, cx| {
            tab.send_document(DocumentEvent::ToggleReadOnly, window, cx);
        });
    });
    save_as_dialog(&tab, cx, "/w/a.txt");
    save_as_dialog(&tab, cx, "/w/link.txt");
    assert_eq!(file_text(&host, "/w/a.txt").as_deref(), Some("abc\n"));
    let blocked = DocumentNotice::SaveBlocked.message().to_string();
    assert_eq!(message(&tab, cx), Some(blocked));
    save_as_dialog(&tab, cx, "/w/b.txt");
    assert_eq!(file_text(&host, "/w/b.txt").as_deref(), Some("bc\n"));
    assert_eq!(path(&tab, cx).as_deref(), Some(Path::new("/w/b.txt")));
}
