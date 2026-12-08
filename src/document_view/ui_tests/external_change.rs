//! 読んだあとにほかのアプリが書き換えたファイルを、黙って上書き保存しない（保存のときに確かめる）。
//!
//! 外界は記憶だけの [`MemoryHost`]。ほかのアプリの書き込みは [`MemoryHost::write_file`]（更新時刻も進む）。
//! 保存の道（Cmd-S・メニュー・パレットの保存）は [`DocumentView::save`] を、Vim の道は `:w` などを打って確かめる。
//! ウインドウの Action（Cmd-S のキー・パレットの「保存（ほかの変更を上書き）」・`:wa`）は `workspace` の
//! `external_change_tests`。

use std::path::Path;
use std::sync::Arc;

use gpui_kit::{Entity, TestAppContext, VisualTestContext};

use super::super::DocumentView;
use super::{count_close_requests, keys, message, open_in, save, text};
use crate::actions::ToggleReadOnly;
use crate::host::memory::MemoryHost;
use crate::test_support::act;

/// 止めたときの知らせ（Vim を使っているとき。仮の文言）
const CHANGED_ELSEWHERE: &str =
    "This file was changed elsewhere after it was opened. To overwrite: :w!, to reload: :e!";

/// 読み取り専用で止めたときの知らせ
const SAVE_BLOCKED: &str = "Cannot save: the tab is read-only";

/// ほかのアプリが書いた中身
const ELSEWHERE: &[u8] = b"from vim\n";

/// `abc` の `/w/a.txt` を開き、`x` で 1 文字消し、そのあとでほかのアプリが書き換えた
fn edited_then_changed_elsewhere(
    cx: &mut TestAppContext,
) -> (
    Arc<MemoryHost>,
    Entity<DocumentView>,
    &mut VisualTestContext,
) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", "abc\n"));
    let (view, cx) = open_in(cx, &host, "/w/a.txt", |_| {});
    keys(cx, "x");
    host.write_file("/w/a.txt", "from vim\n");
    (host, view, cx)
}

fn unsaved(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> bool {
    view.read_with(cx, |view, _| view.has_unsaved_changes())
}

/// 保存（Cmd-S・メニュー・パレット）は書かずに止め、誤りとして知らせる。ディスクにはほかのアプリの中身が残り、
/// タブの編集も保存していないまま残る
#[gpui_kit::test]
fn saving_a_file_changed_elsewhere_keeps_the_other_changes(cx: &mut TestAppContext) {
    let (host, view, cx) = edited_then_changed_elsewhere(cx);
    save(&view, cx);
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(ELSEWHERE));
    assert_eq!(message(&view, cx), (CHANGED_ELSEWHERE.to_string(), true));
    assert_eq!(text(&view, cx), "bc\n");
    assert!(unsaved(&view, cx));
}

/// `:w` も止まる。`:w!` は上書きし、そのあとは続けて保存できる（書いたときの印と比べる）。
/// また書き換えられたら、また止まる
#[gpui_kit::test]
fn write_stops_and_write_with_a_bang_overwrites(cx: &mut TestAppContext) {
    let (host, view, cx) = edited_then_changed_elsewhere(cx);
    keys(cx, ":w<enter>");
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(ELSEWHERE));
    assert_eq!(message(&view, cx), (CHANGED_ELSEWHERE.to_string(), true));

    keys(cx, ":w!<enter>");
    assert_eq!(host.bytes("/w/a.txt"), Some(b"bc\n".to_vec()));
    let (shown, error) = message(&view, cx);
    assert!(shown.starts_with("Saved") && !error, "{shown}");
    assert!(!unsaved(&view, cx));

    keys(cx, "x:w<enter>");
    assert_eq!(host.bytes("/w/a.txt"), Some(b"c\n".to_vec()));
    save(&view, cx);
    assert!(message(&view, cx).0.starts_with("Saved"));

    host.write_file("/w/a.txt", "again\n");
    keys(cx, "x:w<enter>");
    assert_eq!(host.bytes("/w/a.txt"), Some(b"again\n".to_vec()));
    assert_eq!(message(&view, cx), (CHANGED_ELSEWHERE.to_string(), true));
}

/// `:e!` はほかのアプリの中身を読み直し（編集は捨てる）、そのあとは読み直したものと比べる: 読み直したあとに
/// また書き換えられたら止まり、書き換えられていなければ保存できる
#[gpui_kit::test]
fn revert_reads_the_other_changes_and_saving_works_again(cx: &mut TestAppContext) {
    let (host, view, cx) = edited_then_changed_elsewhere(cx);
    keys(cx, ":w<enter>");
    keys(cx, ":e!<enter>");
    assert_eq!(text(&view, cx), "from vim\n");
    assert!(!unsaved(&view, cx));

    host.write_file("/w/a.txt", "again\n");
    keys(cx, "x:w<enter>");
    assert_eq!(host.bytes("/w/a.txt"), Some(b"again\n".to_vec()));
    assert_eq!(message(&view, cx), (CHANGED_ELSEWHERE.to_string(), true));

    keys(cx, ":e!<enter>");
    keys(cx, "x:w<enter>");
    assert_eq!(host.bytes("/w/a.txt"), Some(b"gain\n".to_vec()));
    assert!(message(&view, cx).0.starts_with("Saved"));
}

/// ほかで書き換えられていなければ、今までどおり保存し、続けて保存できる
#[gpui_kit::test]
fn saving_an_untouched_file_works_as_before(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", "abc\n"));
    let (view, cx) = open_in(cx, &host, "/w/a.txt", |_| {});
    keys(cx, "x");
    save(&view, cx);
    assert_eq!(host.bytes("/w/a.txt"), Some(b"bc\n".to_vec()));
    keys(cx, "x:w<enter>");
    assert_eq!(host.bytes("/w/a.txt"), Some(b"c\n".to_vec()));
    // 変更がなくても書ける（Vim の `:w` と同じ）
    save(&view, cx);
    let (shown, error) = message(&view, cx);
    assert!(shown.starts_with("Saved") && !error, "{shown}");
}

/// ほかのアプリが消したファイルは、今までどおり保存して作り直す（知らせない）
#[gpui_kit::test]
fn saving_a_file_removed_elsewhere_creates_it_again(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", "abc\n"));
    let (view, cx) = open_in(cx, &host, "/w/a.txt", |_| {});
    keys(cx, "x");
    host.remove_file("/w/a.txt");
    save(&view, cx);
    assert_eq!(host.bytes("/w/a.txt"), Some(b"bc\n".to_vec()));
    assert!(message(&view, cx).0.starts_with("Saved"));
}

/// 消えたあとでほかのアプリが作り直したファイルは、書き換えられたものとして止める
#[gpui_kit::test]
fn a_file_created_again_elsewhere_counts_as_changed(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", "abc\n"));
    let (view, cx) = open_in(cx, &host, "/w/a.txt", |_| {});
    keys(cx, "x");
    host.remove_file("/w/a.txt");
    host.write_file("/w/a.txt", "from vim\n");
    save(&view, cx);
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(ELSEWHERE));
    assert_eq!(message(&view, cx), (CHANGED_ELSEWHERE.to_string(), true));
}

/// 変更があれば、`:wq` `:x` `ZZ` は書かず、閉じもしない。`:wq!` は上書きして閉じる
#[gpui_kit::test]
fn write_quit_with_changes_neither_overwrites_nor_closes(cx: &mut TestAppContext) {
    let (host, view, cx) = edited_then_changed_elsewhere(cx);
    let closes = count_close_requests(&view, cx);
    for command in [":wq<enter>", ":x<enter>", "ZZ"] {
        keys(cx, command);
        assert_eq!(
            host.bytes("/w/a.txt").as_deref(),
            Some(ELSEWHERE),
            "{command}"
        );
        assert_eq!(closes.get(), 0, "{command}");
        assert_eq!(message(&view, cx), (CHANGED_ELSEWHERE.to_string(), true));
    }
    keys(cx, ":wq!<enter>");
    assert_eq!(host.bytes("/w/a.txt"), Some(b"bc\n".to_vec()));
    assert_eq!(closes.get(), 1);
}

/// 変更がなければ、`:x` `ZZ` `:wq` は書かずに閉じる（書くものがない。ディスクのほかの変更はそのまま）
#[gpui_kit::test]
fn write_quit_without_changes_closes_without_writing(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", "abc\n"));
    let (view, cx) = open_in(cx, &host, "/w/a.txt", |_| {});
    host.write_file("/w/a.txt", "from vim\n");
    let closes = count_close_requests(&view, cx);
    for (count, command) in [":x<enter>", "ZZ", ":wq<enter>"].into_iter().enumerate() {
        keys(cx, command);
        assert_eq!(closes.get(), count + 1, "{command}");
    }
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(ELSEWHERE));
}

/// 読み取り専用のタブは、まず読み取り専用で止める（ほかで書き換えられた知らせと混ぜない）。
/// `:w!` は両方を押し切って書く（Vim と同じ）。タブは読み取り専用のまま
#[gpui_kit::test]
fn a_read_only_tab_reports_read_only_first_and_write_with_a_bang_overrides_both(
    cx: &mut TestAppContext,
) {
    let (host, view, cx) = edited_then_changed_elsewhere(cx);
    act(cx, ToggleReadOnly);
    save(&view, cx);
    assert_eq!(message(&view, cx), (SAVE_BLOCKED.to_string(), true));
    keys(cx, ":w<enter>");
    assert_eq!(message(&view, cx), (SAVE_BLOCKED.to_string(), true));
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(ELSEWHERE));
    keys(cx, ":w!<enter>");
    assert_eq!(host.bytes("/w/a.txt"), Some(b"bc\n".to_vec()));
}

/// 読み取り専用でなければ、パレットの「保存（ほかの変更を上書き）」は上書きする。読み取り専用のタブでは、
/// 読み取り専用で止める（`:w!` と違い、読み取り専用は押し切らない）
#[gpui_kit::test]
fn saving_overwriting_overrides_only_the_changes_elsewhere(cx: &mut TestAppContext) {
    let (host, view, cx) = edited_then_changed_elsewhere(cx);
    act(cx, ToggleReadOnly);
    save_overwriting(&view, cx);
    assert_eq!(message(&view, cx), (SAVE_BLOCKED.to_string(), true));
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(ELSEWHERE));
    act(cx, ToggleReadOnly);
    save_overwriting(&view, cx);
    assert_eq!(host.bytes("/w/a.txt"), Some(b"bc\n".to_vec()));
    assert!(!unsaved(&view, cx));
}

fn save_overwriting(view: &Entity<DocumentView>, cx: &mut VisualTestContext) {
    cx.update(|window, cx| view.update(cx, |view, cx| view.save_overwriting(window, cx)));
    cx.run_until_parked();
}

/// 押し切る保存（`:w!`・パレットの「保存（ほかの変更を上書き）」）も、ふつうの保存（`:w`）と同じ回数だけ
/// ディスクの印を取る（押し切ったかをログに書くために、取り直さない）
#[gpui_kit::test]
fn forced_saves_read_the_disk_as_often_as_a_plain_save(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", "abc\n"));
    let (view, cx) = open_in(cx, &host, "/w/a.txt", |_| {});
    let path = Path::new("/w/a.txt");
    let before = host.stamps(path);
    keys(cx, "x:w<enter>");
    assert_eq!(host.bytes("/w/a.txt"), Some(b"bc\n".to_vec()));
    let plain = host.stamps(path) - before;

    host.write_file("/w/a.txt", "from vim\n");
    let before = host.stamps(path);
    keys(cx, "x:w!<enter>");
    assert_eq!(host.bytes("/w/a.txt"), Some(b"c\n".to_vec()));
    assert_eq!(host.stamps(path) - before, plain, ":w!");

    host.write_file("/w/a.txt", "from vim\n");
    let before = host.stamps(path);
    keys(cx, "x");
    save_overwriting(&view, cx);
    assert_eq!(host.bytes("/w/a.txt"), Some(b"\n".to_vec()));
    assert_eq!(host.stamps(path) - before, plain, "saving overwriting");
}

/// `:e!` で読み直すとき、ディスクの印は 1 度だけ取る（読み直したあとの印と、ほかで書き換えられていたかの
/// ログは、同じ印から出す）
#[gpui_kit::test]
fn revert_reads_the_disk_stamp_once(cx: &mut TestAppContext) {
    let (host, view, cx) = edited_then_changed_elsewhere(cx);
    let path = Path::new("/w/a.txt");
    let before = host.stamps(path);
    keys(cx, ":e!<enter>");
    assert_eq!(text(&view, cx), "from vim\n");
    assert_eq!(host.stamps(path) - before, 1);
}

/// 設定ファイルのタブも同じく止める（ほかのエディタで書き換えた設定を、古い中身で上書きしない）
#[gpui_kit::test]
fn the_settings_file_is_guarded_the_same_way(cx: &mut TestAppContext) {
    const PATH: &str = "/home/u/.config/zz/config.toml";
    let host =
        Arc::new(MemoryHost::default().with_config_file(PATH, "[theme]\npreset = \"one\"\n"));
    let (view, cx) = open_in(cx, &host, PATH, |_| {});
    keys(cx, "x");
    host.write_config("[theme]\npreset = \"two\"\n");
    save(&view, cx);
    assert_eq!(
        host.config_text().as_deref(),
        Some("[theme]\npreset = \"two\"\n")
    );
    assert_eq!(message(&view, cx), (CHANGED_ELSEWHERE.to_string(), true));
}

/// 名前を付けて保存（`:sav`）は確かめない。書いた先のファイルのタブになり、次はそのファイルと比べる
#[gpui_kit::test]
fn save_as_does_not_check_and_follows_the_new_file(cx: &mut TestAppContext) {
    let (host, view, cx) = edited_then_changed_elsewhere(cx);
    host.write_file("/w/b.txt", "old b\n");
    keys(cx, ":sav! /w/b.txt<enter>");
    assert_eq!(host.bytes("/w/b.txt"), Some(b"bc\n".to_vec()));
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(ELSEWHERE));
    keys(cx, "x:w<enter>");
    assert_eq!(host.bytes("/w/b.txt"), Some(b"c\n".to_vec()));
    host.write_file("/w/b.txt", "from vim\n");
    keys(cx, "x:w<enter>");
    assert_eq!(host.bytes("/w/b.txt").as_deref(), Some(ELSEWHERE));
    assert_eq!(message(&view, cx), (CHANGED_ELSEWHERE.to_string(), true));
}
