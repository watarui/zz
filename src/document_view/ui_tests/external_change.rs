//! 読んだあとにほかのアプリが書き換えたファイルを、黙って上書き保存しない（保存のときに確かめる）。
//! タブに戻ったときにも気づき、保存していない変更もやり直せる段もなければ読み直し、あれば知らせる。
//!
//! 外界は記憶だけの [`MemoryHost`]。ほかのアプリの書き込みは [`MemoryHost::write_file`]（更新時刻も進む）。
//! 保存の道（Cmd-S・メニュー・パレットの保存）は [`DocumentView::save`] を、Vim の道は `:w` などを打って確かめる。
//! タブに戻ったことは [`DocumentView::returned`] を呼んで確かめる。
//! ウインドウの Action（Cmd-S のキー・パレットの「保存（ほかの変更を上書き）」・`:wa`）と、戻る道（タブを選ぶ・
//! ウインドウにフォーカスが戻る・起動して選んでいるタブを見せる）は `workspace` の `external_change_tests`。

use std::cell::Cell;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::app::save_method::{FailedStep, SaveMethod};
use zz_core::config::{AppConfig, FinalNewline};
use zz_core::i18n::Message;
use zz_core::vim::ModeKind;

use super::super::{DocumentView, Shown};
use super::edit_history::{commit, mark, replace, watch_edits};
use super::{
    count_close_requests, keys, message, mode, open_in, open_with_host, save, text, text_cursor,
    without_vim,
};
use crate::actions::{OpenFind, ToggleReadOnly};
use crate::host::JobKind;
use crate::host::memory::MemoryHost;
use crate::table_pane::TablePane;
use crate::test_support::{act, capture_log, primary};

/// 止めたときの知らせ（Vim を使っているとき）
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
    let (host, view, cx) = open_with_host(cx, "/w/a.txt", "abc\n", |_| {});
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
    let (host, view, cx) = open_with_host(cx, "/w/a.txt", "abc\n", |_| {});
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

/// 名前を替えて保存すると、ファイルの番号が新しくなるが、保存のあとの印は名前を替えたファイルのものなので、自分の
/// 保存をほかでの書き換えと取り違えない（続けて保存でき、タブに戻っても読み直さない）
#[gpui_kit::test]
fn a_rename_save_is_not_taken_for_a_change_elsewhere(cx: &mut TestAppContext) {
    let (host, view, cx) = open_with_host(cx, "/w/a.txt", "abc\n", |_| {});
    let before = host.inode("/w/a.txt");
    keys(cx, "x:w<enter>");
    assert_ne!(host.inode("/w/a.txt"), before);
    assert_eq!(host.save_methods(), [SaveMethod::Rename]);
    let loads = host.loads(Path::new("/w/a.txt"));
    return_to(&view, cx);
    assert_eq!(host.loads(Path::new("/w/a.txt")), loads);
    keys(cx, "x:w<enter>");
    assert_eq!(host.bytes("/w/a.txt"), Some(b"c\n".to_vec()));
    let (shown, error) = message(&view, cx);
    assert!(shown.starts_with("Saved") && !error, "{shown}");
}

/// 名前を替える保存で一時ファイルに書けなかったら（ディスクがいっぱいなど）、その場で書かずに保存を失敗にする。
/// ファイルは前のまま残るので、次の `:w` は「ほかで書き換えられた」と止まらずに書ける
#[gpui_kit::test]
fn a_save_that_cannot_write_its_temporary_fails_and_the_next_write_works(cx: &mut TestAppContext) {
    let (host, view, cx) = open_with_host(cx, "/w/a.txt", "abc\n", |_| {});
    host.fail_next_save(
        "/w/a.txt",
        FailedStep::WriteTemporary,
        std::io::ErrorKind::StorageFull,
    );
    keys(cx, "x:w<enter>");
    assert_eq!(host.bytes("/w/a.txt"), Some(b"abc\n".to_vec()));
    let (shown, error) = message(&view, cx);
    assert!(shown.starts_with("Cannot save") && error, "{shown}");
    assert!(unsaved(&view, cx));
    keys(cx, ":w<enter>");
    assert_eq!(host.bytes("/w/a.txt"), Some(b"bc\n".to_vec()));
    let (shown, error) = message(&view, cx);
    assert!(shown.starts_with("Saved") && !error, "{shown}");
    assert_eq!(host.save_methods(), [SaveMethod::Rename]);
}

/// ハードリンクのある（その場で書く）`/w/a.txt`（`abcdef`）を開いて 1 文字消し、`:w` を頭の 2 バイトを書いた
/// ところで失敗させる。ディスクには書きかけが残る
fn tear_an_in_place_save(
    cx: &mut TestAppContext,
) -> (
    Arc<MemoryHost>,
    Entity<DocumentView>,
    &mut VisualTestContext,
) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", "abcdef\n")
            .with_hard_link("/w/a.txt"),
    );
    let (view, cx) = open_in(cx, &host, "/w/a.txt", |_| {});
    host.tear_next_write("/w/a.txt", 2);
    keys(cx, "x:w<enter>");
    assert_eq!(host.bytes("/w/a.txt"), Some(b"bc".to_vec()));
    assert_eq!(
        message(&view, cx),
        ("Cannot save: no storage space".to_string(), true)
    );
    assert!(unsaved(&view, cx));
    (host, view, cx)
}

/// その場で書く保存が途中で失敗して、ファイルが書きかけで変わっても、次の `:w` は「ほかで書き換えられた」と止めず
/// に書き直す（書く直前に確かめたあとの変化は、自分の書きかけ）
#[gpui_kit::test]
fn the_write_after_a_torn_in_place_save_rewrites_the_file(cx: &mut TestAppContext) {
    let (host, view, cx) = tear_an_in_place_save(cx);
    keys(cx, ":w<enter>");
    assert_eq!(host.bytes("/w/a.txt"), Some(b"bcdef\n".to_vec()));
    let (shown, error) = message(&view, cx);
    assert!(shown.starts_with("Saved") && !error, "{shown}");
    assert!(!unsaved(&view, cx));
}

/// 途中で失敗した保存のあとに、ほかのアプリがファイルを書き換えたら、次の `:w` は止める（印は失敗したときに
/// 取り直したもので、そのあとの変化は見る）
#[gpui_kit::test]
fn a_change_elsewhere_after_a_torn_save_still_stops_the_write(cx: &mut TestAppContext) {
    let (host, view, cx) = tear_an_in_place_save(cx);
    host.write_file("/w/a.txt", "from vim\n");
    keys(cx, ":w<enter>");
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(ELSEWHERE));
    assert_eq!(message(&view, cx), (CHANGED_ELSEWHERE.to_string(), true));
}

/// 末尾に改行を足す設定でも、ほかで書き換えられて止めた保存では本文を変えない（足すのは書くと決めたあと）。
/// `:w!` で書くときに足す。変更のないタブに戻って読み直すときは足さない（ファイルのまま）
#[gpui_kit::test]
fn a_blocked_save_does_not_add_a_final_newline(cx: &mut TestAppContext) {
    let (host, view, cx) = open_with_host(cx, "/w/a.txt", "abc", |config| {
        config.files.final_newline = FinalNewline::Add;
    });
    keys(cx, "x");
    host.write_file("/w/a.txt", "from vim");
    keys(cx, ":w<enter>");
    save(&view, cx);
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(&b"from vim"[..]));
    assert_eq!(message(&view, cx), (CHANGED_ELSEWHERE.to_string(), true));
    assert_eq!(text(&view, cx), "bc");

    keys(cx, ":w!<enter>");
    assert_eq!(host.bytes("/w/a.txt"), Some(b"bc\n".to_vec()));
    assert_eq!(text(&view, cx), "bc\n");

    host.write_file("/w/a.txt", "again");
    return_to(&view, cx);
    assert_eq!(text(&view, cx), "again");
    assert_eq!(host.bytes("/w/a.txt"), Some(b"again".to_vec()));
}

/// ほかのアプリが消したファイルは、今までどおり保存して作り直す（知らせない）
#[gpui_kit::test]
fn saving_a_file_removed_elsewhere_creates_it_again(cx: &mut TestAppContext) {
    let (host, view, cx) = open_with_host(cx, "/w/a.txt", "abc\n", |_| {});
    keys(cx, "x");
    host.remove_file("/w/a.txt");
    save(&view, cx);
    assert_eq!(host.bytes("/w/a.txt"), Some(b"bc\n".to_vec()));
    assert!(message(&view, cx).0.starts_with("Saved"));
}

/// 消えたあとでほかのアプリが作り直したファイルは、書き換えられたものとして止める
#[gpui_kit::test]
fn a_file_created_again_elsewhere_counts_as_changed(cx: &mut TestAppContext) {
    let (host, view, cx) = open_with_host(cx, "/w/a.txt", "abc\n", |_| {});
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
    let (host, view, cx) = open_with_host(cx, "/w/a.txt", "abc\n", |_| {});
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

/// 押し切る保存（`:w!`・パレットの「保存（ほかの変更を上書き）」）は、画面のスレッドではディスクの印を取らない。
/// 書く仕事が、書く直前の印（押し切ったかをログに書く）と、書いたあとの印（次の保存で比べるもの）を 1 回ずつ取る
#[gpui_kit::test]
fn forced_saves_read_the_disk_only_after_writing(cx: &mut TestAppContext) {
    let (host, view, cx) = open_with_host(cx, "/w/a.txt", "abc\n", |_| {});
    let path = Path::new("/w/a.txt");

    host.write_file("/w/a.txt", "from vim\n");
    let before = host.stamps(path);
    keys(cx, "x:w!<enter>");
    assert_eq!(host.bytes("/w/a.txt"), Some(b"bc\n".to_vec()));
    assert_eq!(host.stamps(path) - before, 2, ":w!");

    host.write_file("/w/a.txt", "from vim\n");
    let before = host.stamps(path);
    keys(cx, "x");
    save_overwriting(&view, cx);
    assert_eq!(host.bytes("/w/a.txt"), Some(b"c\n".to_vec()));
    assert_eq!(host.stamps(path) - before, 2, "saving overwriting");
}

/// ログが debug なら、押し切る保存も書く前にディスクの印を取り、ほかの変更を押し切ったことをログに書く
#[gpui_kit::test]
fn a_forced_save_logs_overwriting_other_changes_at_debug(cx: &mut TestAppContext) {
    let (host, _view, cx) = edited_then_changed_elsewhere(cx);
    let lines = capture_log(|| keys(cx, ":w!<enter>"));
    assert!(
        lines
            .iter()
            .any(|line| line.text == "external_change.overwritten"),
        "{lines:#?}"
    );
    assert_ne!(host.bytes("/w/a.txt").as_deref(), Some(ELSEWHERE));
}

/// 止めた保存も、ディスクの印は 1 度だけ取る（ログに書く今の印は、判定に使ったもの）
#[gpui_kit::test]
fn a_blocked_save_reads_the_disk_stamp_once(cx: &mut TestAppContext) {
    let (host, _view, cx) = edited_then_changed_elsewhere(cx);
    let path = Path::new("/w/a.txt");
    let before = host.stamps(path);
    // ログを捕まえて、行の引数も求めさせる（細かさはプロセスに 1 つなので、テストで `log::set_max_level` を
    // 呼ぶと、ほかのテストが捕まえている行が欠ける）
    let lines = capture_log(|| keys(cx, ":w<enter>"));
    assert!(
        lines.iter().any(|line| line
            .text
            .starts_with("external_change.save_refused name=a.txt ")),
        "{lines:#?}"
    );
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(ELSEWHERE));
    assert_eq!(host.stamps(path) - before, 1);
}

/// `:e!` で読み直すとき、読む仕事はディスクの印を 1 度だけ取る（読み直したあとの印と、ほかで書き換えられていたかの
/// ログは、同じ印から出す）。もう 1 度は、読み直したあとにアクセス権を読み直す調べる仕事（どちらも I/O ワーカーで）
#[gpui_kit::test]
fn revert_reads_the_disk_stamp_once(cx: &mut TestAppContext) {
    let (host, view, cx) = edited_then_changed_elsewhere(cx);
    let path = Path::new("/w/a.txt");
    let before = host.stamps(path);
    keys(cx, ":e!<enter>");
    assert_eq!(text(&view, cx), "from vim\n");
    assert_eq!(host.stamps(path) - before, 2);
}

/// 読んだ本文の全部を持つ Event（`:e!` の `Loaded`）でも、Event → Effect の行（`document.handled`）は、Event と
/// Effect のそれぞれが上限で切れ、本文の長さに比例して伸びない
#[gpui_kit::test]
fn the_handled_line_of_a_large_reading_is_cut_at_the_limit(cx: &mut TestAppContext) {
    use crate::logger::{CUT, SHAPE_LIMIT};

    let (host, view, cx) = open_with_host(cx, "/w/a.txt", "abc\n", |_| {});
    let long = format!("{}\n", "0123456789".repeat(10)).repeat(2000);
    host.write_file("/w/a.txt", &long);
    let lines = capture_log(|| keys(cx, ":e!<enter>"));
    assert_eq!(text(&view, cx), long);
    let loaded: Vec<&str> = lines
        .iter()
        .filter(|line| line.text.starts_with("document.handled Loaded "))
        .map(|line| line.text.as_str())
        .collect();
    assert_eq!(loaded.len(), 1, "{lines:#?}");
    let (event, effects) = loaded[0]
        .strip_prefix("document.handled ")
        .and_then(|shown| shown.split_once(" -> "))
        .expect("Event と Effect の形");
    for shown in [event, effects] {
        assert!(shown.ends_with(CUT), "上限で切れていない: {shown}");
        assert!(
            shown.len() - CUT.len() <= SHAPE_LIMIT,
            "{} バイト",
            shown.len()
        );
    }
}

/// 設定ファイルのタブも同じく止める（ほかのエディタで書き換えた設定を、古い中身で上書きしない）
#[gpui_kit::test]
fn the_settings_file_blocks_saves_the_same_way(cx: &mut TestAppContext) {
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

/// 名前を付けて保存のダイアログで選ぶ
fn save_as_dialog(view: &Entity<DocumentView>, cx: &mut VisualTestContext, to: &str) {
    cx.update(|window, cx| view.update(cx, |view, cx| view.save_as(window, cx)));
    // ダイアログは、基準のフォルダが届いてから出る
    cx.run_until_parked();
    let to = std::path::PathBuf::from(to);
    cx.simulate_new_path_selection(move |_| Some(to));
    cx.run_until_parked();
}

/// 止めた保存のあと、名前を付けて保存のダイアログで今のファイルを選んでも（別の名前で指しても）、保存と同じく
/// 書かずに止める（`:sav` で今のファイルを指したときと同じ）。別のファイルを選べば書く
#[gpui_kit::test]
fn the_save_as_dialog_on_its_own_file_stops_like_saving(cx: &mut TestAppContext) {
    let (host, view, cx) = edited_then_changed_elsewhere(cx);
    save(&view, cx);
    assert_eq!(message(&view, cx), (CHANGED_ELSEWHERE.to_string(), true));
    show_other_notice(&view, cx);
    save_as_dialog(&view, cx, "/w/a.txt");
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(ELSEWHERE));
    assert_eq!(message(&view, cx), (CHANGED_ELSEWHERE.to_string(), true));
    show_other_notice(&view, cx);
    save_as_dialog(&view, cx, "/w/sub/../a.txt");
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(ELSEWHERE));
    assert_eq!(message(&view, cx), (CHANGED_ELSEWHERE.to_string(), true));
    assert!(unsaved(&view, cx));

    save_as_dialog(&view, cx, "/w/b.txt");
    assert_eq!(host.bytes("/w/b.txt"), Some(b"bc\n".to_vec()));
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(ELSEWHERE));
}

/// 名前を付けて保存のダイアログで、今のファイルを指すシンボリックリンクを選んでも、今のファイルとして保存と同じく
/// 止める
#[gpui_kit::test]
fn the_save_as_dialog_on_a_link_to_its_own_file_stops_like_saving(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", "abc\n")
            .with_symlink("/w/link.txt", "/w/a.txt"),
    );
    let (view, cx) = open_in(cx, &host, "/w/a.txt", |_| {});
    keys(cx, "x");
    host.write_file("/w/a.txt", "from vim\n");
    save_as_dialog(&view, cx, "/w/link.txt");
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(ELSEWHERE));
    assert_eq!(message(&view, cx), (CHANGED_ELSEWHERE.to_string(), true));
    assert!(unsaved(&view, cx));
}

/// `:e!` で読み直し、`u` で読み直す前のテキストに戻してから `:w` すると、読み直したファイルと比べる: 読み直した
/// あとにまた書き換えられていれば止め、書き換えられていなければ書く（ほかの変更は読み直したときに見ている。
/// Neovim も警告せずに書く）
#[gpui_kit::test]
fn writing_after_undoing_a_revert_compares_with_the_reread_file(cx: &mut TestAppContext) {
    let (host, view, cx) = edited_then_changed_elsewhere(cx);
    keys(cx, ":e!<enter>");
    assert_eq!(text(&view, cx), "from vim\n");
    keys(cx, "u");
    assert_eq!(text(&view, cx), "bc\n");
    assert!(unsaved(&view, cx));
    host.write_file("/w/a.txt", "again\n");
    keys(cx, ":w<enter>");
    assert_eq!(host.bytes("/w/a.txt"), Some(b"again\n".to_vec()));
    assert_eq!(message(&view, cx), (CHANGED_ELSEWHERE.to_string(), true));

    keys(cx, ":e!<enter>");
    assert_eq!(text(&view, cx), "again\n");
    keys(cx, "u");
    assert_eq!(text(&view, cx), "bc\n");
    keys(cx, ":w<enter>");
    assert_eq!(host.bytes("/w/a.txt"), Some(b"bc\n".to_vec()));
    let (shown, error) = message(&view, cx);
    assert!(shown.starts_with("Saved") && !error, "{shown}");
}

// MARK: タブに戻ったとき

/// 戻ったときに読み直した知らせ
const RELOADED: &str = "Reloaded: the file was changed elsewhere";

/// タブ（ウインドウ）に戻った
fn return_to(view: &Entity<DocumentView>, cx: &mut VisualTestContext) {
    cx.update(|window, cx| view.update(cx, |view, cx| view.returned(window, cx)));
    cx.run_until_parked();
}

/// ほかの知らせを出しておく（同じ知らせを出し直したかを見分ける）
fn show_other_notice(view: &Entity<DocumentView>, cx: &mut VisualTestContext) {
    view.update(cx, |view, cx| {
        view.post_notice(Shown::info(&Message::from("other")), cx);
    });
}

/// 保存していない変更のないタブは、戻ったときに黙って読み直して知らせる。カーソルは同じ行と列に残り
/// （オフセットではない）、読み直したものと比べるので、そのあとは保存できる。同じ中身のままなら読み直さない
#[gpui_kit::test]
fn returning_reloads_a_tab_without_changes_and_keeps_the_cursor(cx: &mut TestAppContext) {
    let (host, view, cx) = open_with_host(cx, "/w/a.txt", "one\ntwo\nthree\n", |_| {});
    keys(cx, "jl");
    assert_eq!(text_cursor(&view, cx), 5);
    host.write_file("/w/a.txt", "first line\nsecond\n");
    return_to(&view, cx);
    assert_eq!(text(&view, cx), "first line\nsecond\n");
    assert_eq!(text_cursor(&view, cx), 11 + 1);
    assert_eq!(message(&view, cx), (RELOADED.to_string(), false));
    assert!(!unsaved(&view, cx));

    let loads = host.loads(Path::new("/w/a.txt"));
    show_other_notice(&view, cx);
    return_to(&view, cx);
    assert_eq!(host.loads(Path::new("/w/a.txt")), loads);
    assert_eq!(message(&view, cx).0, "other");

    keys(cx, "x:w<enter>");
    assert_eq!(
        host.bytes("/w/a.txt"),
        Some(b"first line\nscond\n".to_vec())
    );
}

/// 選んだまま戻ったときの読み直しで確かめる中身（読み直す前と、ほかで書き換えた後。行の長さは同じ）
const SHAPED: (&str, &str) = ("one\ntwo\nthree\n", "ONE\nTWO\nTHREE\n");

/// `SHAPED` のファイルを開き、`select` で選んでから、ほかで書き換えて戻る。選んでいたときと読み直した後の
/// ステータスバーの行・列と、読み直した後のモードを返す
fn reload_selected(
    cx: &mut TestAppContext,
    configure: impl FnOnce(&mut AppConfig),
    select: impl FnOnce(&mut VisualTestContext),
) -> (String, String, ModeKind) {
    let (host, view, cx) = open_with_host(cx, "/w/a.txt", SHAPED.0, configure);
    select(cx);
    assert!(!selected_range(&view, cx).is_empty());
    let before = view.read_with(cx, DocumentView::position);
    host.write_file("/w/a.txt", SHAPED.1);
    return_to(&view, cx);
    assert_eq!(text(&view, cx), SHAPED.1);
    let after = view.read_with(cx, DocumentView::position);
    (before, after, mode(&view, cx))
}

/// エディタの選択
fn selected_range(
    view: &Entity<DocumentView>,
    cx: &mut VisualTestContext,
) -> std::ops::Range<usize> {
    view.read_with(cx, |view, cx| view.editor().read(cx).selected_range())
}

/// 前へ選んだ Visual モードのまま戻って読み直すと、Vim のカーソル（選択の動かしていた側の端、`n`）の行と列を
/// 保つ。エディタコンポーネントのカーソル（選択の後ろの端、`w` の後ろ）ではない
#[gpui_kit::test]
fn returning_reloads_and_keeps_the_moving_end_of_a_backward_visual_selection(
    cx: &mut TestAppContext,
) {
    let (before, after, mode) = reload_selected(cx, |_| {}, |cx| keys(cx, "jlvk"));
    assert_eq!(before, "1:2");
    assert_eq!((after.as_str(), mode), ("1:2", ModeKind::Normal));
}

/// 後ろへ選んだ Visual モードのまま戻って読み直すと、Vim のカーソル（動かしていた側の端の `w`）の行と列を保つ。
/// エディタコンポーネントのカーソル（`w` の後ろ）ではない
#[gpui_kit::test]
fn returning_reloads_and_keeps_the_moving_end_of_a_forward_visual_selection(
    cx: &mut TestAppContext,
) {
    let (before, after, mode) = reload_selected(cx, |_| {}, |cx| keys(cx, "jvl"));
    assert_eq!(before, "2:2");
    assert_eq!((after.as_str(), mode), ("2:2", ModeKind::Normal));
}

/// 検索バーで一致を選んだまま（Normal モードで選択がある）戻って読み直すと、Vim のカーソル（一致の頭）の行と列を
/// 保つ
#[gpui_kit::test]
fn returning_reloads_and_keeps_the_head_of_a_selected_match(cx: &mut TestAppContext) {
    let (before, after, mode) = reload_selected(
        cx,
        |_| {},
        |cx| {
            act(cx, OpenFind);
            keys(cx, "three<esc>");
        },
    );
    assert_eq!(before, "3:1");
    assert_eq!((after.as_str(), mode), ("3:1", ModeKind::Normal));
}

/// Vim を使わないときは、エディタコンポーネントのカーソル（一致の後ろ）の行と列を保つ
#[gpui_kit::test]
fn without_vim_returning_reloads_and_keeps_the_cursor_after_a_selected_match(
    cx: &mut TestAppContext,
) {
    let (before, after, _) = reload_selected(cx, without_vim, |cx| {
        act(cx, OpenFind);
        keys(cx, "three<esc>");
    });
    assert_eq!(before, "3:6");
    assert_eq!(after, "3:6");
}

/// 戻ったときの黙った読み直しは、`:e!` と同じく列をバイトで保ち（文字の途中なら文字の頭へ）、画面の位置は
/// 動かさない（Neovim の 'autoread' と同じ。`:e!` と違い、カーソルの行を真ん中へ寄せない）
#[gpui_kit::test]
fn returning_reloads_without_moving_the_screen(cx: &mut TestAppContext) {
    use crate::test_support::room_at;

    let numbered = |prefix: &str| -> String {
        let lines: Vec<String> = (1..=100).map(|line| format!("{prefix}{line}")).collect();
        lines.join("\n") + "\n"
    };
    let (host, view, cx) = open_with_host(cx, "/w/a.txt", &numbered("line"), |_| {});
    keys(cx, "50Gzt");
    let top = room_at(&view, cx, DocumentView::shown_cursor).top;
    host.write_file("/w/a.txt", &numbered("other"));
    return_to(&view, cx);
    assert_eq!(text(&view, cx), numbered("other"));
    assert_eq!(view.read_with(cx, DocumentView::position), "50:1");
    assert_eq!(room_at(&view, cx, DocumentView::shown_cursor).top, top);

    // 7 バイト目（`g`）は、読み直したテキストでは `語` の頭
    host.write_file("/w/a.txt", "abcdefghijkl\n");
    keys(cx, ":e!<enter>0fg");
    host.write_file("/w/a.txt", "日本語日本語\n");
    return_to(&view, cx);
    assert_eq!(text_cursor(&view, cx), "日本".len());
}

/// 保存していない変更のあるタブは、読み直さずに、保存の前に止めたときと同じ知らせを出す。同じ書き換えには
/// 1 度だけ知らせ、保存は止めたまま。また書き換えられたら、また知らせる
#[gpui_kit::test]
fn returning_tells_a_tab_with_changes_once_and_keeps_its_text(cx: &mut TestAppContext) {
    let (host, view, cx) = edited_then_changed_elsewhere(cx);
    return_to(&view, cx);
    assert_eq!(text(&view, cx), "bc\n");
    assert!(unsaved(&view, cx));
    assert_eq!(message(&view, cx), (CHANGED_ELSEWHERE.to_string(), true));

    show_other_notice(&view, cx);
    return_to(&view, cx);
    assert_eq!(message(&view, cx).0, "other");
    keys(cx, ":w<enter>");
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(ELSEWHERE));
    assert_eq!(message(&view, cx), (CHANGED_ELSEWHERE.to_string(), true));

    host.write_file("/w/a.txt", "again\n");
    show_other_notice(&view, cx);
    return_to(&view, cx);
    assert_eq!(message(&view, cx), (CHANGED_ELSEWHERE.to_string(), true));
    assert_eq!(text(&view, cx), "bc\n");
}

// MARK: 裏で取る印と読み直しの順

/// 止めていた `/w/a.txt` のレーンを離し、預かっていた仕事（ディスクの印・読み直し）を実行して結果を渡す（そのあとに
/// 頼んだ仕事は、その場で実行する）
fn release_lane(host: &MemoryHost, cx: &mut VisualTestContext) {
    host.release_lane("/w/a.txt");
    cx.run_until_parked();
}

/// 止めている `/w/a.txt` のレーンの先頭の仕事だけを実行して結果を渡す（レーンは止めたまま）
fn release_next(host: &MemoryHost, cx: &mut VisualTestContext) {
    assert!(host.release_next("/w/a.txt"));
    cx.run_until_parked();
}

/// 戻ったときの印は裏で取り、届くまで画面は待たない。届いてから読み直す
#[gpui_kit::test]
fn returning_reads_the_stamp_in_the_background(cx: &mut TestAppContext) {
    let (host, view, cx) = open_with_host(cx, "/w/a.txt", "abc\n", |_| {});
    host.write_file("/w/a.txt", "from vim\n");
    host.hold_lane("/w/a.txt");
    return_to(&view, cx);
    assert_eq!(text(&view, cx), "abc\n");
    release_lane(&host, cx);
    assert_eq!(text(&view, cx), "from vim\n");
    assert_eq!(message(&view, cx), (RELOADED.to_string(), false));
}

/// 印が届く前に何度戻っても、新しく取り始めない（応答しないファイルシステムの上のファイルで、呼び出しを積み
/// 重ねない）。届いてから 1 回だけ取り直すので、その間の書き換えにも気づく
#[gpui_kit::test]
fn returning_again_before_the_stamp_arrives_does_not_take_another(cx: &mut TestAppContext) {
    let (host, view, cx) = open_with_host(cx, "/w/a.txt", "abc\n", |_| {});
    host.hold_lane("/w/a.txt");
    return_to(&view, cx);
    return_to(&view, cx);
    return_to(&view, cx);
    assert_eq!(host.queued("/w/a.txt"), [JobKind::Stamp]);
    release_next(&host, cx);
    assert_eq!(host.queued("/w/a.txt"), [JobKind::Stamp]);
    host.write_file("/w/a.txt", "from vim\n");
    release_lane(&host, cx);
    assert_eq!(text(&view, cx), "from vim\n");
}

/// 戻ったときに取り始めた印が、保存のあとで届いても、保存した自分の書き込みをほかの書き換えと見誤らない
/// （保存の前の印なので捨てる）: 読み直さず、次の保存も止めない
#[gpui_kit::test]
fn a_stamp_taken_before_a_save_is_dropped(cx: &mut TestAppContext) {
    let (host, view, cx) = open_with_host(cx, "/w/a.txt", "abc\n", |_| {});
    keys(cx, "x");
    host.hold_lane("/w/a.txt");
    return_to(&view, cx);
    // 保存は同じレーンの印を取る仕事のあとに並ぶ
    keys(cx, ":w<enter>");
    assert_eq!(host.queued("/w/a.txt"), [JobKind::Stamp, JobKind::Save]);
    let loads = host.loads(Path::new("/w/a.txt"));
    release_lane(&host, cx);
    assert_eq!(host.bytes("/w/a.txt"), Some(b"bc\n".to_vec()));
    assert_eq!(host.loads(Path::new("/w/a.txt")), loads);
    assert!(message(&view, cx).0.starts_with("Saved"));
    keys(cx, "x:w<enter>");
    assert_eq!(host.bytes("/w/a.txt"), Some(b"c\n".to_vec()));
    assert!(message(&view, cx).0.starts_with("Saved"));
}

/// 保存を頼んだあと、書く直前までにほかで書き換えられたら（同じレーンの前の仕事を待っている間）、書く仕事が
/// 書かずに返す: ほかの書き換えを上書きせず、止めたと知らせる。保存していない変更は残り、`:w!` で押し切れる
#[gpui_kit::test]
fn a_file_changed_right_before_writing_is_not_overwritten(cx: &mut TestAppContext) {
    let (host, view, cx) = open_with_host(cx, "/w/a.txt", "abc\n", |_| {});
    keys(cx, "x");
    host.hold_lane("/w/a.txt");
    return_to(&view, cx);
    keys(cx, ":w<enter>");
    assert_eq!(host.queued("/w/a.txt"), [JobKind::Stamp, JobKind::Save]);
    host.write_file("/w/a.txt", "from vim\n");
    let lines = capture_log(|| release_lane(&host, cx));
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(ELSEWHERE));
    assert_eq!(message(&view, cx), (CHANGED_ELSEWHERE.to_string(), true));
    assert!(
        lines.iter().any(|line| line
            .text
            .starts_with("external_change.save_refused name=a.txt ")),
        "{lines:#?}"
    );
    assert!(unsaved(&view, cx));
    assert_eq!(
        view.read_with(cx, |view, _| view.document.file_work()),
        None
    );
    keys(cx, ":w!<enter>");
    assert_eq!(host.bytes("/w/a.txt"), Some(b"bc\n".to_vec()));
}

/// 読み直しが届くまでに打った文字は、読み直しで消さない（届いた読み直しは捨てる）。次に戻ったときは、変更が
/// あるので知らせる
#[gpui_kit::test]
fn typing_before_a_reload_arrives_keeps_the_typed_text(cx: &mut TestAppContext) {
    let (host, view, cx) = open_with_host(cx, "/w/a.txt", "abc\n", |_| {});
    host.write_file("/w/a.txt", "from vim\n");
    host.hold_lane("/w/a.txt");
    return_to(&view, cx);
    // 印が届き、読み直しを頼んだ（読んだものはまだ届かない）
    release_next(&host, cx);
    assert_eq!(host.queued("/w/a.txt"), [JobKind::Read]);
    keys(cx, "x");
    release_lane(&host, cx);
    assert_eq!(text(&view, cx), "bc\n");
    assert!(unsaved(&view, cx));
    return_to(&view, cx);
    release_lane(&host, cx);
    assert_eq!(message(&view, cx), (CHANGED_ELSEWHERE.to_string(), true));
    assert_eq!(text(&view, cx), "bc\n");
}

/// 読み直しが届くまでに編集して元に戻した（変更はないが、届いた読み直しは古いので捨てる）。捨てた読み直しは、次に
/// 戻ったときに同じ書き換えでも応じ直す（やり直せる段があるので、読み直さずに知らせる）
#[gpui_kit::test]
fn a_dropped_reload_is_answered_again_on_the_next_return(cx: &mut TestAppContext) {
    let (host, view, cx) = open_with_host(cx, "/w/a.txt", "abc\n", |_| {});
    host.write_file("/w/a.txt", "from vim\n");
    host.hold_lane("/w/a.txt");
    return_to(&view, cx);
    release_next(&host, cx);
    keys(cx, "xu");
    release_lane(&host, cx);
    assert_eq!(text(&view, cx), "abc\n");
    assert!(!unsaved(&view, cx));
    return_to(&view, cx);
    release_lane(&host, cx);
    assert_eq!(text(&view, cx), "abc\n");
    assert_eq!(message(&view, cx), (CHANGED_ELSEWHERE.to_string(), true));
}

/// 読み直しが届く前に、また時刻だけ変わって戻った: 同じファイルの仕事は頼んだ順に実行するので、1 度目の読み直し、
/// 新しい印、2 度目の読み直しの順に届く。覚える印は新しいもの（次の保存を止めない）
#[gpui_kit::test]
fn a_return_while_reloading_ends_with_the_newer_stamp(cx: &mut TestAppContext) {
    let (host, view, cx) = open_with_host(cx, "/w/a.txt", "abc\n", |_| {});
    host.touch_file("/w/a.txt");
    host.hold_lane("/w/a.txt");
    return_to(&view, cx);
    // 印が届き、1 度目の読み直しを頼んだ
    release_next(&host, cx);
    host.touch_file("/w/a.txt");
    return_to(&view, cx);
    assert_eq!(host.queued("/w/a.txt"), [JobKind::Read, JobKind::Stamp]);
    release_lane(&host, cx);
    keys(cx, "x:w<enter>");
    assert_eq!(host.bytes("/w/a.txt"), Some(b"bc\n".to_vec()));
}

/// 戻ったときの印が届く前に `:w` しても、`:w` の書く仕事が書く直前に今の印で確かめる（ほかの書き換えを上書き
/// しない）。届いた印は保存を挟んだので捨て、次に戻ったときに、変更のないタブなので読み直す
#[gpui_kit::test]
fn writing_before_the_stamp_arrives_still_checks_the_disk(cx: &mut TestAppContext) {
    let (host, view, cx) = open_with_host(cx, "/w/a.txt", "abc\n", |_| {});
    host.write_file("/w/a.txt", "from vim\n");
    host.hold_lane("/w/a.txt");
    return_to(&view, cx);
    keys(cx, ":w<enter>");
    assert_eq!(host.queued("/w/a.txt"), [JobKind::Stamp, JobKind::Save]);
    release_lane(&host, cx);
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(ELSEWHERE));
    assert_eq!(message(&view, cx), (CHANGED_ELSEWHERE.to_string(), true));
    assert_eq!(text(&view, cx), "abc\n");
    return_to(&view, cx);
    assert_eq!(text(&view, cx), "from vim\n");
    assert_eq!(message(&view, cx), (RELOADED.to_string(), false));
}

/// 知らせたあとに元に戻して保存していない変更がなくなっても、やり直せる段があるうちは、戻っても読み直さず
/// （打った分へ `Ctrl-R` で戻れる）、同じ書き換えには知らせ直さない。保存は止めたまま
#[gpui_kit::test]
fn returning_after_undoing_the_changes_keeps_the_redo_steps(cx: &mut TestAppContext) {
    let (host, view, cx) = edited_then_changed_elsewhere(cx);
    return_to(&view, cx);
    assert_eq!(message(&view, cx), (CHANGED_ELSEWHERE.to_string(), true));
    keys(cx, "u");
    assert_eq!(text(&view, cx), "abc\n");
    assert!(!unsaved(&view, cx));
    show_other_notice(&view, cx);
    return_to(&view, cx);
    assert_eq!(text(&view, cx), "abc\n");
    assert_eq!(message(&view, cx).0, "other");
    keys(cx, ":w<enter>");
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(ELSEWHERE));
    assert_eq!(message(&view, cx), (CHANGED_ELSEWHERE.to_string(), true));
    keys(cx, "<c-r>");
    assert_eq!(text(&view, cx), "bc\n");
    show_other_notice(&view, cx);
    return_to(&view, cx);
    assert_eq!(message(&view, cx).0, "other");
}

/// やり直せる段があっても、ほかで同じ中身のまま書き直された（`touch`・整形ツールが同じ結果を書いた）なら、戻った
/// ときに読んで比べ、黙って印だけ覚え直す（テキストも履歴も触らない）: 知らせず、`Ctrl-R` で打った分へ戻れ、
/// `:w` も書ける
#[gpui_kit::test]
fn returning_with_redo_steps_to_the_same_text_keeps_quiet(cx: &mut TestAppContext) {
    let (host, view, cx) = open_with_host(cx, "/w/a.txt", "abc\n", |_| {});
    keys(cx, "xu");
    host.write_file("/w/a.txt", "abc\n");
    show_other_notice(&view, cx);
    return_to(&view, cx);
    assert_eq!(message(&view, cx).0, "other");
    keys(cx, "<c-r>");
    assert_eq!(text(&view, cx), "bc\n");
    keys(cx, ":w<enter>");
    assert_eq!(host.bytes("/w/a.txt"), Some(b"bc\n".to_vec()));
}

/// 保存していない変更がなくても、やり直せる段があれば（打って元に戻した）、戻ったときに読み直さずに知らせる
/// （読み直すと、打った分へ `Ctrl-R` で戻れなくなる。読んで中身を比べ、違うときだけ）。`:e!` で読み直せる
#[gpui_kit::test]
fn returning_with_redo_steps_tells_instead_of_reading(cx: &mut TestAppContext) {
    let (host, view, cx) = open_with_host(cx, "/w/a.txt", "abc\n", |_| {});
    keys(cx, "xu");
    assert!(!unsaved(&view, cx));
    host.write_file("/w/a.txt", "from vim\n");
    return_to(&view, cx);
    assert_eq!(text(&view, cx), "abc\n");
    assert_eq!(message(&view, cx), (CHANGED_ELSEWHERE.to_string(), true));
    keys(cx, "<c-r>");
    assert_eq!(text(&view, cx), "bc\n");
    keys(cx, "u:e!<enter>");
    assert_eq!(text(&view, cx), "from vim\n");
}

/// 知らせたあとにやり直しを使い切って保存した版に戻ったら（保存していない変更もやり直せる段もない）、同じ書き換え
/// でも、次に戻ったときに読み直す
#[gpui_kit::test]
fn returning_after_using_up_the_redo_steps_reloads(cx: &mut TestAppContext) {
    let (host, view, cx) = open_with_host(cx, "/w/a.txt", "abc\n", |_| {});
    keys(cx, "x:w<enter>u");
    assert_eq!(text(&view, cx), "abc\n");
    host.write_file("/w/a.txt", "from vim\n");
    return_to(&view, cx);
    assert_eq!(message(&view, cx), (CHANGED_ELSEWHERE.to_string(), true));
    keys(cx, "<c-r>");
    assert_eq!(text(&view, cx), "bc\n");
    assert!(!unsaved(&view, cx));
    return_to(&view, cx);
    assert_eq!(text(&view, cx), "from vim\n");
    assert_eq!(message(&view, cx), (RELOADED.to_string(), false));
}

/// 中身が同じまま時刻だけ変わった（`touch` した）ファイルは、戻ったときに読んでもテキストを置き換えず（元に戻す段を
/// 増やさない）、知らせない。読んだときの印を覚えるので、そのあとの保存も止めない
#[gpui_kit::test]
fn returning_to_a_touched_file_neither_tells_nor_adds_an_undo_step(cx: &mut TestAppContext) {
    let (host, view, cx) = open_with_host(cx, "/w/a.txt", "abc\n", |_| {});
    keys(cx, "x:w<enter>");
    host.touch_file("/w/a.txt");
    show_other_notice(&view, cx);
    let loads = host.loads(Path::new("/w/a.txt"));
    return_to(&view, cx);
    assert_eq!(host.loads(Path::new("/w/a.txt")), loads + 1);
    assert_eq!(message(&view, cx).0, "other");
    keys(cx, "u");
    assert_eq!(text(&view, cx), "abc\n");
    keys(cx, "<c-r>x:w<enter>");
    assert_eq!(host.bytes("/w/a.txt"), Some(b"c\n".to_vec()));
}

/// Insert モードで打っている途中でも、`touch` だけなら打っている段を切らない（打った分は元に戻す 1 回で戻る）
#[gpui_kit::test]
fn returning_to_a_touched_file_keeps_the_typing_step(cx: &mut TestAppContext) {
    let (host, view, cx) = open_with_host(cx, "/w/a.txt", "one\n", |_| {});
    keys(cx, "iab");
    save(&view, cx);
    host.touch_file("/w/a.txt");
    return_to(&view, cx);
    keys(cx, "c<esc>");
    assert_eq!(text(&view, cx), "abcone\n");
    keys(cx, "u");
    assert_eq!(text(&view, cx), "one\n");
}

/// ほかで BOM だけを消した（テキストは同じ）: 戻ったときに読み直したと知らせ、次の保存で BOM を書き戻さない
#[gpui_kit::test]
fn returning_after_the_bom_was_removed_elsewhere_keeps_it_removed(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_bytes("/w/a.txt", b"\xEF\xBB\xBFabc\n"));
    let (view, cx) = open_in(cx, &host, "/w/a.txt", |_| {});
    host.write_file("/w/a.txt", "abc\n");
    show_other_notice(&view, cx);
    return_to(&view, cx);
    assert_eq!(message(&view, cx), (RELOADED.to_string(), false));
    keys(cx, "x:w<enter>");
    assert_eq!(host.bytes("/w/a.txt"), Some(b"bc\n".to_vec()));
}

/// 前の書き込みと同じ時計の刻みに、同じ大きさで、名前を付け替えて書かれた（時刻と大きさは同じ）: ファイルの番号が
/// 変わるので気づき、読み直す。中身も同じなら（番号を保たないファイルシステムで番号だけが変わった）、黙って印を
/// 覚え直し、保存も止めない
#[gpui_kit::test]
fn a_file_replaced_by_renaming_in_the_same_tick_is_noticed(cx: &mut TestAppContext) {
    let (host, view, cx) = open_with_host(cx, "/w/a.txt", "abc\n", |_| {});
    host.replace_file_in_the_same_tick("/w/a.txt", "xyz\n");
    return_to(&view, cx);
    assert_eq!(text(&view, cx), "xyz\n");
    assert_eq!(message(&view, cx), (RELOADED.to_string(), false));

    host.replace_file_in_the_same_tick("/w/a.txt", "xyz\n");
    show_other_notice(&view, cx);
    let loads = host.loads(Path::new("/w/a.txt"));
    return_to(&view, cx);
    assert_eq!(host.loads(Path::new("/w/a.txt")), loads + 1);
    assert_eq!(message(&view, cx).0, "other");
    keys(cx, "x:w<enter>");
    assert_eq!(host.bytes("/w/a.txt"), Some(b"yz\n".to_vec()));
}

/// 消えたファイルには何もしない（中身も残し、知らせない。保存すれば作り直す）
#[gpui_kit::test]
fn returning_to_a_file_removed_elsewhere_does_nothing(cx: &mut TestAppContext) {
    let (host, view, cx) = open_with_host(cx, "/w/a.txt", "abc\n", |_| {});
    host.remove_file("/w/a.txt");
    show_other_notice(&view, cx);
    return_to(&view, cx);
    assert_eq!(text(&view, cx), "abc\n");
    assert_eq!(message(&view, cx).0, "other");
    assert!(!unsaved(&view, cx));
}

/// 書き換えられたが読めないファイルは、誤りとして 1 度だけ知らせ、中身はそのまま。また書き換えられて読めれば読み直す
#[gpui_kit::test]
fn returning_to_an_unreadable_file_tells_once(cx: &mut TestAppContext) {
    let (host, view, cx) = open_with_host(cx, "/w/a.txt", "abc\n", |_| {});
    host.write_file("/w/a.txt", "from vim\n");
    host.set_readable("/w/a.txt", false);
    return_to(&view, cx);
    assert_eq!(text(&view, cx), "abc\n");
    let (shown, error) = message(&view, cx);
    assert!(
        shown.starts_with("Cannot reload the file changed elsewhere:") && error,
        "{shown}"
    );

    show_other_notice(&view, cx);
    return_to(&view, cx);
    assert_eq!(message(&view, cx).0, "other");

    host.set_readable("/w/a.txt", true);
    host.write_file("/w/a.txt", "again\n");
    return_to(&view, cx);
    assert_eq!(text(&view, cx), "again\n");
}

/// 表で見せている CSV も読み直し、表のまま新しい行を並べる（読み直しは編集ではない）
#[gpui_kit::test]
fn returning_reloads_a_table(cx: &mut TestAppContext) {
    let (host, view, cx) = open_with_host(cx, "/w/a.csv", "h\n1\n", super::table);
    assert_eq!(
        super::read_table(&view, cx, TablePane::body_rows).unwrap_or_default(),
        [1]
    );
    host.write_file("/w/a.csv", "h\n1\n2\n3\n");
    return_to(&view, cx);
    assert_eq!(text(&view, cx), "h\n1\n2\n3\n");
    assert!(view.read_with(cx, |view, _| view.shows_table()));
    assert_eq!(
        super::read_table(&view, cx, TablePane::body_rows).unwrap_or_default(),
        [1, 2, 3]
    );
}

/// Markdown のプレビューで見せているタブも読み直し、プレビューのまま（読み直しは編集ではない）
#[gpui_kit::test]
fn returning_reloads_a_previewed_markdown_tab(cx: &mut TestAppContext) {
    let (host, view, cx) = open_with_host(cx, "/w/a.md", "# Old\n", |_| {});
    keys(cx, ":set preview<enter>");
    assert!(view.read_with(cx, |view, _| view.shows_preview()));
    host.write_file("/w/a.md", "# New\n");
    return_to(&view, cx);
    assert_eq!(text(&view, cx), "# New\n");
    assert!(view.read_with(cx, |view, _| view.shows_preview()));
    assert_eq!(message(&view, cx), (RELOADED.to_string(), false));
}

/// 言語のメニューで選んだ言語は、中身が変わった読み直し（戻ったとき・`:e!`・文字コードを指定して開き直す）でも
/// 保つ（読み直しは編集ではない。ファイルの名前と中身から決め直さない）。決め直すのは、今の言語がファイルの名前と
/// 読み直す前の中身から決めたものと同じとき（[`reloading_detects_the_language_again_unless_chosen`]）
#[gpui_kit::test]
fn reloading_keeps_the_chosen_language(cx: &mut TestAppContext) {
    use zz_core::app::document::{DocumentEvent, LanguageChoice};
    use zz_core::encoding::TextEncoding;

    use super::super::FileOp;

    fn language(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> String {
        view.read_with(cx, |view, _| view.document.language().name().to_string())
    }

    let (host, view, cx) = open_with_host(cx, "/w/a.txt", "{\"a\": 1}\n", |_| {});
    let json = crate::languages::current().by_name("JSON").unwrap();
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            let choice = LanguageChoice::of(&json, false);
            view.send_document(DocumentEvent::Choose(choice), window, cx);
        });
    });
    cx.run_until_parked();
    assert_eq!(language(&view, cx), "JSON");

    host.write_file("/w/a.txt", "{\"a\": 2}\n");
    return_to(&view, cx);
    assert_eq!(text(&view, cx), "{\"a\": 2}\n");
    assert_eq!(language(&view, cx), "JSON");

    host.write_file("/w/a.txt", "{\"a\": 3}\n");
    keys(cx, ":e!<enter>");
    assert_eq!(text(&view, cx), "{\"a\": 3}\n");
    assert_eq!(language(&view, cx), "JSON");

    host.write_file("/w/a.txt", "{\"a\": 4}\n");
    let reopen = FileOp::Reopen(TextEncoding::Utf8);
    cx.update(|window, cx| view.update(cx, |view, cx| view.file_op(reopen, window, cx)));
    cx.run_until_parked();
    assert_eq!(text(&view, cx), "{\"a\": 4}\n");
    assert_eq!(language(&view, cx), "JSON");
}

/// 言語を選んでいなければ（今の言語がファイルの名前と読み直す前の中身から決めたもの）、読み直した中身から決め直す:
/// 拡張子のない空のファイルに、ほかで `#!/usr/bin/env python` が書かれたら Python にする（戻ったとき・`:e!`）
#[gpui_kit::test]
fn reloading_detects_the_language_again_unless_chosen(cx: &mut TestAppContext) {
    fn language(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> String {
        view.read_with(cx, |view, _| view.document.language().name().to_string())
    }

    let (host, view, cx) = open_with_host(cx, "/w/script", "", |_| {});
    assert_eq!(language(&view, cx), "Plain Text");
    host.write_file("/w/script", "#!/usr/bin/env python\nprint(1)\n");
    return_to(&view, cx);
    assert_eq!(text(&view, cx), "#!/usr/bin/env python\nprint(1)\n");
    assert_eq!(language(&view, cx), "Python");

    host.write_file("/w/script", "print(2)\n");
    keys(cx, ":e!<enter>");
    assert_eq!(language(&view, cx), "Plain Text");
}

/// 読み直して言語を決め直すとき、読む前の 1 行目を写すのは、読んだ中身から決めた言語が今の言語と違い、1 行目も
/// 違うときだけ（とても長い 1 行のファイルを、読み直すたびに丸ごと写さない）。写さなくても、選んでいない言語は
/// 決め直し、選んだ言語は保つ
#[gpui_kit::test]
fn reloading_copies_the_first_line_only_when_the_language_may_change(cx: &mut TestAppContext) {
    use zz_core::app::document::{DocumentEvent, LanguageChoice};

    use super::super::external_change::first_line_copies;

    fn language(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> String {
        view.read_with(cx, |view, _| view.document.language().name().to_string())
    }

    let long = |end: &str| format!("{}{end}", "x".repeat(200_000));
    let (host, view, cx) = open_with_host(cx, "/w/a.txt", &long("1"), |_| {});
    let before = first_line_copies();
    host.write_file("/w/a.txt", &long("2"));
    return_to(&view, cx);
    assert_eq!(text(&view, cx), long("2"));
    host.write_file("/w/a.txt", &long("3"));
    keys(cx, ":e!<enter>");
    assert_eq!(text(&view, cx), long("3"));
    assert_eq!(first_line_copies() - before, 0, "言語は変わらない");
    assert_eq!(language(&view, cx), "Plain Text");

    // 選んだ言語（JSON）と読んだ中身から決めた言語（Plain Text）が違っても、1 行目が同じなら写さない
    let json = crate::languages::current().by_name("JSON").unwrap();
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            let choice = LanguageChoice::of(&json, false);
            view.send_document(DocumentEvent::Choose(choice), window, cx);
        });
    });
    cx.run_until_parked();
    host.write_file("/w/a.txt", &format!("{}\nsecond\n", long("3")));
    return_to(&view, cx);
    assert_eq!(first_line_copies() - before, 0, "1 行目は同じ");
    assert_eq!(language(&view, cx), "JSON");
    // 1 行目も違えば写して決め直し、選んだ言語を保つ
    host.write_file("/w/a.txt", &format!("{}\nsecond\n", long("4")));
    return_to(&view, cx);
    assert_eq!(first_line_copies() - before, 1);
    assert_eq!(language(&view, cx), "JSON");
}

/// 読み取り専用のタブも、変更がなければ読み直す（読み直しは編集ではない）。読み取り専用のまま
#[gpui_kit::test]
fn returning_reloads_a_read_only_tab(cx: &mut TestAppContext) {
    let (host, view, cx) = open_with_host(cx, "/w/a.txt", "abc\n", |_| {});
    act(cx, ToggleReadOnly);
    host.write_file("/w/a.txt", "from vim\n");
    return_to(&view, cx);
    assert_eq!(text(&view, cx), "from vim\n");
    assert!(view.read_with(cx, |view, _| view.is_read_only()));
}

/// 読み直しも元に戻す 1 段: 戻すと読み直す前のテキストと、読み直す前に乗っていた所（Neovim と同じく、段が覚えた
/// 変える前のカーソル）。やり直すと読み直したテキスト（Vim を使わないときも）
#[gpui_kit::test]
fn undoing_a_reload_goes_back_to_the_cursor_before_it(cx: &mut TestAppContext) {
    let (undo, redo) = (
        format!("<{}>", primary("z")),
        format!("<{}>", primary("shift-z")),
    );
    let vim = ["jjl", "u", "<c-r>"];
    let plain = ["<down><down><right>", &undo, &redo];
    for ([moves, undo, redo], configure) in
        [(vim, (|_| {}) as fn(&mut AppConfig)), (plain, without_vim)]
    {
        let (host, view, cx) = open_with_host(cx, "/w/a.txt", "one\ntwo\nthree\n", configure);
        keys(cx, moves);
        host.write_file("/w/a.txt", "first line\nsecond\n");
        return_to(&view, cx);
        assert_eq!(text(&view, cx), "first line\nsecond\n");
        keys(cx, undo);
        assert_eq!(text(&view, cx), "one\ntwo\nthree\n", "{undo}");
        assert_eq!(view.read_with(cx, DocumentView::position), "3:2", "{undo}");
        assert!(unsaved(&view, cx));
        keys(cx, redo);
        assert_eq!(text(&view, cx), "first line\nsecond\n", "{redo}");
        assert!(!unsaved(&view, cx));
    }
}

/// `one` の `/w/a.txt` を開き、Insert モードで行の頭に `typed` を打って保存し（変更なしになる）、ほかのアプリが
/// `two` に書き換えてから戻った（Insert モードのまま読み直す）
fn reloaded_while_typing<'a>(
    cx: &'a mut TestAppContext,
    typed: &str,
) -> (Entity<DocumentView>, &'a mut VisualTestContext) {
    let (host, view, cx) = open_with_host(cx, "/w/a.txt", "one\n", |_| {});
    keys(cx, "i");
    keys(cx, typed);
    save(&view, cx);
    host.write_file("/w/a.txt", "two\n");
    return_to(&view, cx);
    assert_eq!(text(&view, cx), "two\n");
    assert_eq!(mode(&view, cx), ModeKind::Insert);
    (view, cx)
}

/// Insert モードで打っている途中に戻って読み直しても、読み直しは打った分とも、そのあとで打つ分とも別の段
/// （Vim の外でカーソルを動かしたときと同じ）
#[gpui_kit::test]
fn a_reload_while_typing_is_an_undo_step_of_its_own(cx: &mut TestAppContext) {
    let (view, cx) = reloaded_while_typing(cx, "abc");
    keys(cx, "x<esc>");
    assert_eq!(text(&view, cx), "twox\n");
    keys(cx, "u");
    assert_eq!(text(&view, cx), "two\n");
    keys(cx, "u");
    assert_eq!(text(&view, cx), "abcone\n");
    keys(cx, "u");
    assert_eq!(text(&view, cx), "one\n");
}

/// Insert モードに入っただけで、まだ何も打っていなくても、読み直しのあとで打つ分は読み直しと別の段
#[gpui_kit::test]
fn typing_after_a_reload_in_insert_mode_is_a_step_of_its_own(cx: &mut TestAppContext) {
    let (view, cx) = reloaded_while_typing(cx, "");
    keys(cx, "x<esc>");
    assert_eq!(text(&view, cx), "xtwo\n");
    keys(cx, "u");
    assert_eq!(text(&view, cx), "two\n");
    keys(cx, "u");
    assert_eq!(text(&view, cx), "one\n");
}

/// 読み直しで入力はそこで切れる: `Ctrl-U` は読み直したあとに打った分だけを消し、`.` は読み直したあとに打った分
/// だけを繰り返す（Vim が覚えていた入力の始まりは、読み直す前のテキストの所）
#[gpui_kit::test]
fn typing_after_a_reload_starts_a_new_input(cx: &mut TestAppContext) {
    let (view, cx) = reloaded_while_typing(cx, "abc");
    keys(cx, "x<c-u>");
    assert_eq!(text(&view, cx), "two\n");

    let (view, cx) = reloaded_while_typing(cx, "abc");
    keys(cx, "x<esc>.");
    assert_eq!(text(&view, cx), "twoxx\n");
}

// MARK: 大きなファイルの読み直し

/// 大きなファイルを読み直して 1 行だけ違うなら、エディタコンポーネントに当てるのはその行のあたりだけ（全文を入れ
/// 直させない）。読み直したテキストは保存したものと同じ
#[gpui_kit::test]
fn reloading_a_large_file_applies_only_the_changed_line(cx: &mut TestAppContext) {
    let lines: Vec<String> = (0..5_000).map(|line| format!("line {line}")).collect();
    let before = lines.join("\n") + "\n";
    let after = before.replace("line 2500\n", "changed 2500\n");
    let (host, view, cx) = open_with_host(cx, "/w/a.txt", &before, |_| {});
    let edits = watch_edits(&view, cx);
    host.write_file("/w/a.txt", &after);
    return_to(&view, cx);
    assert_eq!(text(&view, cx), after);
    assert!(!unsaved(&view, cx));
    // `line` を `changed` に（前と後のバイト数の和）
    assert_eq!(*edits.borrow(), ["line".len() + "changed".len()]);
}

/// 同じ中身を `:e!` で読み直しても（エディタコンポーネントに当てるものがない）、そのあとの編集は保存していない変更
#[gpui_kit::test]
fn editing_after_reloading_the_same_text_is_unsaved(cx: &mut TestAppContext) {
    let (_, view, cx) = open_with_host(cx, "/w/a.txt", "abc\n", |_| {});
    let edits = watch_edits(&view, cx);
    keys(cx, ":e!<enter>");
    assert!(!unsaved(&view, cx));
    assert!(edits.borrow().is_empty());
    keys(cx, "x");
    assert_eq!(text(&view, cx), "bc\n");
    assert!(unsaved(&view, cx));
    // 元に戻して同じ中身にしてからでも同じ
    keys(cx, "u:e!<enter>x");
    assert_eq!(text(&view, cx), "bc\n");
    assert!(unsaved(&view, cx));
}

/// 読み直しで違う所の端が `\r` と `\n` の間でも、読み直した中身になり（エディタコンポーネントは `\r\n` の間の位置を
/// 手前へ寄せる）、そのあとの編集は保存していない変更
#[gpui_kit::test]
fn reloading_over_a_carriage_return_before_a_newline(cx: &mut TestAppContext) {
    let (_, view, cx) = open_with_host(cx, "/w/a.txt", "abc\ndef\n", |_| {});
    replace(&view, cx, 3..3, "\r");
    assert_eq!(text(&view, cx), "abc\r\ndef\n");
    assert!(unsaved(&view, cx));
    keys(cx, ":e!<enter>");
    assert_eq!(text(&view, cx), "abc\ndef\n");
    assert!(!unsaved(&view, cx));
    keys(cx, "j0x");
    assert_eq!(text(&view, cx), "abc\nef\n");
    assert!(unsaved(&view, cx));
}

/// 何も変わっていないファイルのタブに戻っても、エディタコンポーネントを描き直させない（表示の設定は、変わった
/// ものだけ入れる。タブの幅も）
#[gpui_kit::test]
fn returning_without_changes_leaves_the_editor_alone(cx: &mut TestAppContext) {
    let (_, view, cx) = open_with_host(cx, "/w/a.txt", "abc\n", |_| {});
    let notified = Rc::new(Cell::new(0));
    cx.update(|_, cx| {
        let editor = view.read(cx).editor.clone();
        let notified = notified.clone();
        cx.observe(&editor, move |_, _| notified.set(notified.get() + 1))
            .detach();
    });
    return_to(&view, cx);
    assert_eq!(notified.get(), 0);
}

// MARK: 日本語入力で変換している途中

/// 変換している途中か
fn composing(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> bool {
    view.read_with(cx, |view, cx| view.editor.read(cx).is_composing())
}

/// 変換を取り消す（確定せずに変換中の文字を消す。日本語入力で Esc を押した）
fn cancel_composition(view: &Entity<DocumentView>, cx: &mut VisualTestContext) {
    use gpui_kit::EntityInputHandler as _;
    let state = view.read_with(cx, |view, _| view.editor.clone());
    cx.update(|window, cx| {
        state.update(cx, |state, cx| {
            state.replace_and_mark_text_in_range(None, "", None, window, cx);
            state.unmark_text(window, cx);
        });
    });
    cx.run_until_parked();
}

/// 変換が終わったかを見直すまで時計を進める
fn after_composition_poll(cx: &mut VisualTestContext) {
    cx.executor().advance_clock(Duration::from_millis(200));
    cx.run_until_parked();
}

/// 日本語入力で変換している途中にタブに戻っても、読み直さない（変換中の文字は付帯情報にも履歴にも入っていないので、
/// 読み直すと変換中の文字と入れ替わる）。確定したら保存していない変更なので、次に戻ったときは知らせる
#[gpui_kit::test]
fn returning_while_composing_does_not_reload(cx: &mut TestAppContext) {
    let (host, view, cx) = open_with_host(cx, "/w/a.txt", "abc\n", |_| {});
    keys(cx, "A");
    mark(&view, cx, "ね");
    host.write_file("/w/a.txt", "from vim\n");
    return_to(&view, cx);
    assert_eq!(text(&view, cx), "abcね\n");
    assert!(composing(&view, cx));
    commit(&view, cx, "猫");
    keys(cx, "<esc>");
    after_composition_poll(cx);
    assert_eq!(text(&view, cx), "abc猫\n");
    assert!(unsaved(&view, cx));
    return_to(&view, cx);
    assert_eq!(text(&view, cx), "abc猫\n");
    assert_eq!(message(&view, cx), (CHANGED_ELSEWHERE.to_string(), true));
}

/// 変換している途中に戻ったときの読み直しは、変換を取り消したら（テキストは変えていない）当てる
#[gpui_kit::test]
fn returning_while_composing_reloads_once_the_composition_is_cancelled(cx: &mut TestAppContext) {
    let (host, view, cx) = open_with_host(cx, "/w/a.txt", "abc\n", |_| {});
    keys(cx, "A");
    mark(&view, cx, "ね");
    host.write_file("/w/a.txt", "from vim\n");
    return_to(&view, cx);
    assert_eq!(text(&view, cx), "abcね\n");
    cancel_composition(&view, cx);
    after_composition_poll(cx);
    assert_eq!(text(&view, cx), "from vim\n");
    assert_eq!(message(&view, cx), (RELOADED.to_string(), false));
}

/// 読み直しを頼んだあと、読んだものが届く前に変換を始めても、置き換えない。取り消したら当てる（届いたものを
/// 捨てると、付帯情報の世代は変わらないので、その書き換えにはもう応じたことになり、次に戻っても読み直さない）
#[gpui_kit::test]
fn a_reload_that_arrives_while_composing_is_applied_once_the_composition_is_cancelled(
    cx: &mut TestAppContext,
) {
    let (host, view, cx) = open_with_host(cx, "/w/a.txt", "abc\n", |_| {});
    host.hold_lane("/w/a.txt");
    host.write_file("/w/a.txt", "from vim\n");
    return_to(&view, cx);
    // 印が届き、読み直しを頼む（読んだものはまだ待たせている）
    release_next(&host, cx);
    keys(cx, "A");
    mark(&view, cx, "ね");
    release_next(&host, cx);
    assert_eq!(text(&view, cx), "abcね\n");
    assert!(composing(&view, cx));
    cancel_composition(&view, cx);
    after_composition_poll(cx);
    assert_eq!(text(&view, cx), "from vim\n");
}
