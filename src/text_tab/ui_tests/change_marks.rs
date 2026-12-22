//! 変更箇所の印: 比べる相手と比べた、足した・変えた・消した行の印を、行番号の左の帯とルーラーに描く。次の変更・前の
//! 変更（Vim の `]c` `[c` とパレット）は、印の始まりの行へ動く。「この変更を戻す」は、カーソルの行の印の変更を
//! 比べる相手の行に戻す。
//!
//! 比べる相手は、ファイルが HEAD にあれば HEAD の中身、なければ開いた・保存した・読み直した時点のテキスト（保存済みの
//! 中身。保存していない変更を残して戻したタブは、ディスクのファイル）。git の情報と HEAD の中身は `MemoryHost` に
//! 置く（`with_git_status`・`with_git_head`。置かなければリポジトリの外）。
#![expect(
    clippy::single_range_in_vec_init,
    reason = "印が 1 つだけの期待値をそのまま書く"
)]

use std::ops::Range;
use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::app::change_marks::{COMPUTE_DELAY, ChangeMarksDisplay, MAX_MARKED_BYTES, Withheld};
use zz_core::app::document::{Changes, Document, KnownDisk, LARGE_TEXT_BYTES};
use zz_core::app::status_notice::Severity;
use zz_core::app::tabs::{Pin, Tab, TabId};
use zz_core::config::AppConfig;
use zz_core::encoding::TextEncoding;
use zz_core::git::{Commit, FileStatus, GitInfo, Head};
use zz_core::layout::view::ChangeKind;
use zz_core::next::ModeKind;

use super::super::TextTab;
use super::super::testing::{open_file_alone, open_window, selected_tab, vim_config};
use super::{message, open_path, open_text, text};
use crate::actions::{NextDiffChange, PreviousDiffChange, RevertChange, TogglePreview};
use crate::host::memory::MemoryHost;
use crate::host::{Session, SessionTab};
use crate::test_support::{act, capture_log, keys, render};

/// `text` のファイルを、設定 `config` のテキストのタブで開く
fn open_file<'a>(
    cx: &'a mut TestAppContext,
    text: &str,
    config: AppConfig,
) -> (Entity<TextTab>, &'a mut VisualTestContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", text));
    let (workspace, cx) = open_window(cx, &host, None, config);
    open_path(&workspace, cx, "/w/a.txt");
    let tab = selected_tab(&workspace, cx);
    render(cx);
    (tab, cx)
}

/// 打つのが止まるまで待ってから描く
fn pause(cx: &mut VisualTestContext) {
    cx.executor().advance_clock(COMPUTE_DELAY);
    cx.run_until_parked();
    render(cx);
}

fn marks(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> Vec<(ChangeKind, Range<usize>)> {
    cx.update(|_, cx| tab.read(cx).pane().read(cx).drawn_change_marks())
}

fn ruler(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> Vec<ChangeKind> {
    cx.update(|_, cx| tab.read(cx).pane().read(cx).ruler_changes())
}

fn gutter_width(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> f32 {
    cx.update(|_, cx| tab.read(cx).pane().read(cx).gutter_width())
        .unwrap_or_default()
}

/// 変えた行に印が付く。打つのが止まってから計算するので、すぐには出ない。ルーラーにも同じ印を出す
#[gpui_kit::test]
fn a_changed_line_is_marked_after_a_pause(cx: &mut TestAppContext) {
    let (tab, cx) = open_file(cx, "a\nb\nc\n", vim_config());
    keys(cx, "jx");
    render(cx);
    assert_eq!(marks(&tab, cx), []);
    pause(cx);
    assert_eq!(marks(&tab, cx), [(ChangeKind::Modified, 1..2)]);
    assert_eq!(ruler(&tab, cx), [ChangeKind::Modified]);
}

/// 足した行は行の高さの印、消した所は行の境目の印
#[gpui_kit::test]
fn added_and_removed_lines_are_marked(cx: &mut TestAppContext) {
    let (tab, cx) = open_file(cx, "a\nb\nc\nd\n", vim_config());
    keys(cx, "ddjjonew<esc>");
    pause(cx);
    assert_eq!(
        marks(&tab, cx),
        [(ChangeKind::Removed, 0..0), (ChangeKind::Added, 3..4)]
    );
    assert_eq!(ruler(&tab, cx), [ChangeKind::Removed, ChangeKind::Added]);
}

/// 元に戻して開いた時点と同じテキストになれば、印は消える
#[gpui_kit::test]
fn undoing_the_change_clears_the_marks(cx: &mut TestAppContext) {
    let (tab, cx) = open_file(cx, "a\nb\n", vim_config());
    keys(cx, "x");
    pause(cx);
    assert_eq!(marks(&tab, cx), [(ChangeKind::Modified, 0..1)]);
    keys(cx, "u");
    pause(cx);
    assert_eq!(marks(&tab, cx), []);
    assert_eq!(ruler(&tab, cx), []);
}

/// 設定を切れば、帯の場所を取らず、印も出さない
#[gpui_kit::test]
fn the_setting_turns_the_strip_off(cx: &mut TestAppContext) {
    let mut off = vim_config();
    off.editor.change_marks = false;
    let (tab, cx) = open_file(cx, "a\nb\n", off);
    let narrow = gutter_width(&tab, cx);
    keys(cx, "x");
    pause(cx);
    assert_eq!(marks(&tab, cx), []);
    let (on, cx) = open_file(&mut cx.cx, "a\nb\n", vim_config());
    assert!(gutter_width(&on, cx) > narrow);
}

/// 無題のタブは比べる相手がないので印を出さない（帯の場所は取る）
#[gpui_kit::test]
fn an_untitled_tab_has_no_marks(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "a\nb\n");
    keys(cx, "x");
    pause(cx);
    assert_eq!(marks(&tab, cx), []);
}

/// 無題のタブも、ファイルのタブと同じ幅の帯の場所を取る（保存して印が出たとき、本文が動かない）
#[gpui_kit::test]
fn an_untitled_tab_reserves_the_strip(cx: &mut TestAppContext) {
    let (_, untitled, cx) = open_text(cx, "a\nb\n");
    render(cx);
    let reserved = gutter_width(&untitled, cx);
    let (file, cx) = open_file(&mut cx.cx, "a\nb\n", vim_config());
    assert_eq!(reserved, gutter_width(&file, cx));
}

/// 行番号を消しても、帯は場所を取ったまま（テキストの左に残る）
#[gpui_kit::test]
fn the_strip_stays_without_line_numbers(cx: &mut TestAppContext) {
    let mut off = vim_config();
    off.editor.change_marks = false;
    let (tab, cx) = open_file(cx, "a\nb\n", off);
    keys(cx, ":set nonu<enter>");
    render(cx);
    let without = gutter_width(&tab, cx);
    set_change_marks(&tab, true, cx);
    keys(cx, ":set nonu<enter>");
    render(cx);
    assert!(gutter_width(&tab, cx) > without, "{without}");
}

// ---- 比べる相手を差し替える ----

/// `text` のファイルを開き、外界も返す
fn open_file_with_host<'a>(
    cx: &'a mut TestAppContext,
    text: &str,
) -> (Arc<MemoryHost>, Entity<TextTab>, &'a mut VisualTestContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", text));
    let (workspace, cx) = open_window(cx, &host, None, vim_config());
    open_path(&workspace, cx, "/w/a.txt");
    let tab = selected_tab(&workspace, cx);
    render(cx);
    (host, tab, cx)
}

/// 保存したら、保存した中身と比べ直すので、印は消える
#[gpui_kit::test]
fn saving_clears_the_marks(cx: &mut TestAppContext) {
    let (tab, cx) = open_file(cx, "a\nb\n", vim_config());
    keys(cx, "x");
    pause(cx);
    assert_eq!(marks(&tab, cx), [(ChangeKind::Modified, 0..1)]);
    keys(cx, ":w<enter>");
    cx.run_until_parked();
    pause(cx);
    assert_eq!(marks(&tab, cx), []);
    assert_eq!(ruler(&tab, cx), []);
}

/// 読み直したら（`:e!`）、読んだ中身と比べ直す（開いた時点の中身とは比べない）
#[gpui_kit::test]
fn reading_again_compares_with_the_read_text(cx: &mut TestAppContext) {
    let (host, tab, cx) = open_file_with_host(cx, "a\nb\n");
    host.write_file("/w/a.txt", "z\nb\n");
    keys(cx, ":e!<enter>");
    cx.run_until_parked();
    pause(cx);
    assert_eq!(marks(&tab, cx), []);
}

/// 無題のタブを保存してファイルにしたら、保存した中身と比べ始める
#[gpui_kit::test]
fn saving_an_untitled_tab_starts_comparing(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "a\nb\n");
    crate::test_support::act(cx, crate::actions::Save);
    cx.simulate_new_path_selection(|_| Some(std::path::PathBuf::from("/w/new.txt")));
    cx.run_until_parked();
    keys(cx, "x");
    pause(cx);
    assert_eq!(marks(&tab, cx), [(ChangeKind::Modified, 0..1)]);
}

// ---- 保存していない変更を残して戻したタブ ----

/// 保存していない変更（本文 `text`）を残したファイル `/w/a.txt` のタブ 1 つのセッション。タブの文字コードは
/// `encoding`
fn edited_session(text: &str, encoding: TextEncoding) -> Session {
    let path = PathBuf::from("/w/a.txt");
    let decoded = zz_core::encoding::decode(text.as_bytes()).expect("UTF-8 text");
    let language = crate::languages::detect(&path, text);
    let mut snapshot = Document::from_file(path, &decoded, language, KnownDisk::Unknown).snapshot();
    snapshot.changes = Changes::Unsaved;
    snapshot.encoding = encoding;
    Session {
        tabs: vec![SessionTab {
            tab: Tab {
                id: TabId::new(1),
                pin: Pin::Unpinned,
            },
            snapshot,
            text: Some(text.into()),
            cursor: 0,
            top_line: 0,
        }],
        selected: Some(TabId::new(1)),
        save_temporaries: Vec::new(),
    }
}

/// 外界 `host` で、セッション `session` から戻したタブを開き、比べる相手を読み終えるまで待つ
fn open_restored<'a>(
    cx: &'a mut TestAppContext,
    host: &Arc<MemoryHost>,
    session: Session,
) -> (Entity<TextTab>, &'a mut VisualTestContext) {
    let (workspace, cx) = open_window(cx, host, Some(session), vim_config());
    let tab = selected_tab(&workspace, cx);
    cx.run_until_parked();
    render(cx);
    (tab, cx)
}

/// 保存していない変更を残して戻したタブは、戻した本文でなく、ディスクの保存済みの中身と比べる（終了の前に変えた
/// 所にも、印が出る）
#[gpui_kit::test]
fn a_tab_restored_with_unsaved_changes_is_compared_with_the_file(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", "a\nb\nc\n"));
    let session = edited_session("a\nB\nc\n", TextEncoding::Utf8);
    let (tab, cx) = open_restored(cx, &host, session);
    assert_eq!(marks(&tab, cx), [(ChangeKind::Modified, 1..2)]);
    assert_eq!(display(&tab, cx), ChangeMarksDisplay::Marked);
}

/// 判別すると EUC-JP の「あい」になるバイト列（1 行）。文字コードを Shift_JIS として読むと、半角カナ 4 文字になる
const EUC_OR_SJIS: [u8; 5] = [0xA4, 0xA2, 0xA4, 0xA4, b'\n'];

/// 文字コードを指定して開き直したタブを、保存していない変更を残して戻したら、ディスクの保存済みの中身もタブの
/// 文字コードで読む（判別し直して読み違えない）
#[gpui_kit::test]
fn the_saved_text_is_read_in_the_encoding_of_the_restored_tab(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_bytes("/w/a.txt", &EUC_OR_SJIS));
    let session = edited_session("､｢､､\nx\n", TextEncoding::ShiftJis);
    let (tab, cx) = open_restored(cx, &host, session);
    assert_eq!(
        marks(&tab, cx),
        [(ChangeKind::Added, 1..2)],
        "足した x の行だけ"
    );
}

/// 保存していない変更を残して戻したタブのファイルが消えていて読めなければ、印を出さない（戻した本文とも比べない）
#[gpui_kit::test]
fn a_restored_tab_without_its_file_shows_no_marks(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let session = edited_session("a\nb\n", TextEncoding::Utf8);
    let (tab, cx) = open_restored(cx, &host, session);
    keys(cx, "x");
    pause(cx);
    assert_eq!(marks(&tab, cx), []);
    assert_eq!(
        display(&tab, cx),
        ChangeMarksDisplay::Withheld(Withheld::Unreadable)
    );
}

// ---- HEAD と比べる ----

/// HEAD にあって、最後のコミットから変わっていないファイルの git の情報
fn in_head() -> GitInfo {
    GitInfo {
        root: PathBuf::from("/w"),
        head: Head::Branch("main".to_string()),
        file: FileStatus::Unmodified,
        last_commit: Some(Commit {
            hash: "abc1234".to_string(),
            author: "Alice".to_string(),
            when: "2 days ago".to_string(),
            subject: "Add lines".to_string(),
        }),
    }
}

/// `text` のファイル `/w/a.txt` を、HEAD にあるファイル（HEAD の中身は `head`。`None` なら git が読めない）として
/// テキストのタブで開き、git の情報と HEAD の中身を読み終えるまで待つ
fn open_in_head<'a>(
    cx: &'a mut TestAppContext,
    text: &str,
    head: Option<&str>,
) -> (Entity<TextTab>, &'a mut VisualTestContext) {
    open_head_file(cx, "/w/a.txt", text, head, vim_config())
}

/// [`open_in_head`] と同じ。ファイルの場所 `path` と設定 `config` も決める
fn open_head_file<'a>(
    cx: &'a mut TestAppContext,
    path: &str,
    text: &str,
    head: Option<&str>,
    config: AppConfig,
) -> (Entity<TextTab>, &'a mut VisualTestContext) {
    let host = MemoryHost::default()
        .with_file(path, text)
        .with_git_status(path, in_head());
    let host = Arc::new(match head {
        Some(head) => host.with_git_head(path, head.as_bytes()),
        None => host,
    });
    let (workspace, cx) = open_window(cx, &host, None, config);
    open_path(&workspace, cx, path);
    let tab = selected_tab(&workspace, cx);
    render(cx);
    (tab, cx)
}

fn display(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> ChangeMarksDisplay {
    cx.update(|_, cx| tab.read(cx).pane().read(cx).change_marks_display())
}

/// 設定の `[editor] change_marks` を替えて、開いているタブに当てる（設定を読み直したのと同じ）
fn set_change_marks(tab: &Entity<TextTab>, on: bool, cx: &mut VisualTestContext) {
    let mut config = vim_config();
    config.editor.change_marks = on;
    cx.update(|window, cx| tab.update(cx, |tab, cx| tab.set_config(config, window, cx)));
    cx.run_until_parked();
    render(cx);
}

/// HEAD と比べた HEAD → 今: 先頭に足した行・変えた行・終わりで消した行
const HEAD: &str = "one\ntwo\nthree\nfour\n";
const NOW: &str = "zero\none\nTWO\nthree\n";

/// HEAD にあるファイルは、開いたら（打たなくても）HEAD と比べた印を出す。足した行・変えた行は行の高さ、消した所は
/// 行の境目の印。ルーラーにも同じ印を出す
#[gpui_kit::test]
fn a_file_in_head_shows_marks_against_head_when_opened(cx: &mut TestAppContext) {
    let (tab, cx) = open_in_head(cx, NOW, Some(HEAD));
    assert_eq!(
        marks(&tab, cx),
        [
            (ChangeKind::Added, 0..1),
            (ChangeKind::Modified, 2..3),
            (ChangeKind::Removed, 4..4)
        ]
    );
    assert_eq!(
        ruler(&tab, cx),
        [ChangeKind::Added, ChangeKind::Modified, ChangeKind::Removed]
    );
    assert_eq!(display(&tab, cx), ChangeMarksDisplay::Marked);
}

/// HEAD と比べているなら、保存しても印は残る（HEAD の中身は変わらない）
#[gpui_kit::test]
fn saving_a_file_in_head_keeps_the_marks(cx: &mut TestAppContext) {
    let (tab, cx) = open_in_head(cx, HEAD, Some(HEAD));
    assert_eq!(marks(&tab, cx), []);
    keys(cx, "jccTWO<esc>");
    pause(cx);
    assert_eq!(marks(&tab, cx), [(ChangeKind::Modified, 1..2)]);
    keys(cx, ":w<enter>");
    cx.run_until_parked();
    pause(cx);
    assert_eq!(marks(&tab, cx), [(ChangeKind::Modified, 1..2)]);
}

/// 設定を切ると帯ごと印を捨て、入れ直すと HEAD の中身を読み直して出す
#[gpui_kit::test]
fn turning_the_setting_off_and_on_reads_again(cx: &mut TestAppContext) {
    let (tab, cx) = open_in_head(cx, NOW, Some(HEAD));
    set_change_marks(&tab, false, cx);
    assert_eq!(marks(&tab, cx), []);
    assert_eq!(ruler(&tab, cx), []);
    assert_eq!(
        display(&tab, cx),
        ChangeMarksDisplay::Withheld(Withheld::Disabled)
    );
    set_change_marks(&tab, true, cx);
    assert_eq!(marks(&tab, cx).len(), 3);
    assert_eq!(display(&tab, cx), ChangeMarksDisplay::Marked);
}

/// 大きいテキスト（色付けを切る大きさを超える）でも、印を出す上限の内なら印を出す
#[gpui_kit::test]
fn a_large_text_within_the_limit_shows_marks(cx: &mut TestAppContext) {
    let rest = "x\n".repeat(LARGE_TEXT_BYTES / 2 + 1);
    let now = ["b\n", &rest].concat();
    let head = ["a\n", &rest].concat();
    let (tab, cx) = open_in_head(cx, &now, Some(&head));
    assert_eq!(mark_ranges(&tab, cx), [0..2]);
    assert_eq!(display(&tab, cx), ChangeMarksDisplay::Marked);
}

/// ちょうど `bytes` バイトの、1 KiB の行の並び（端数は最後の行にする）。印を出す上限に近い大きさでも、行の数を
/// 抑えて速く比べる
fn kib_lines(bytes: usize) -> String {
    let line = format!("{}\n", "x".repeat(1023));
    let mut text = line.repeat(bytes / line.len());
    text.push_str(&"x".repeat(bytes % line.len()));
    text
}

/// 比べる相手（HEAD の中身）が印を出す上限を超えたら、印を出さない
#[gpui_kit::test]
fn a_base_over_the_limit_shows_no_marks(cx: &mut TestAppContext) {
    let head = kib_lines(MAX_MARKED_BYTES + 1);
    let (tab, cx) = open_in_head(cx, "x\n", Some(&head));
    assert_eq!(marks(&tab, cx), []);
    assert_eq!(
        display(&tab, cx),
        ChangeMarksDisplay::Withheld(Withheld::TooLarge)
    );
}

/// 開いたテキストが印を出す上限を超えていたら、印を出さない
#[gpui_kit::test]
fn a_text_over_the_limit_shows_no_marks(cx: &mut TestAppContext) {
    let text = kib_lines(MAX_MARKED_BYTES + 1);
    let (tab, cx) = open_in_head(cx, &text, Some("x\n"));
    assert_eq!(marks(&tab, cx), []);
    assert_eq!(
        display(&tab, cx),
        ChangeMarksDisplay::Withheld(Withheld::TooLarge)
    );
}

/// 打って今のテキストが上限を超えたら、帯とルーラーの印を消す（計算し直さずに消すだけ）。上限の内に戻れば、また出す
#[gpui_kit::test]
fn a_text_grown_over_the_limit_clears_the_marks_on_both_sides(cx: &mut TestAppContext) {
    // 上限まであと 2 バイト。1 行目だけが違う
    let rest = kib_lines(MAX_MARKED_BYTES - 4);
    let now = ["b\n", &rest].concat();
    let head = ["a\n", &rest].concat();
    let (tab, cx) = open_in_head(cx, &now, Some(&head));
    assert_eq!(mark_ranges(&tab, cx), [0..2]);
    keys(cx, "A123<esc>");
    render(cx);
    assert_eq!(marks(&tab, cx), []);
    assert_eq!(ruler(&tab, cx), []);
    assert_eq!(
        display(&tab, cx),
        ChangeMarksDisplay::Withheld(Withheld::TooLarge)
    );
    keys(cx, "u");
    pause(cx);
    assert_eq!(mark_ranges(&tab, cx), [0..2]);
    assert_eq!(ruler(&tab, cx), [ChangeKind::Modified]);
}

/// HEAD の中身を読めなかったら、印を出さない（保存済みの中身とも比べない。知らせも出さない）
#[gpui_kit::test]
fn an_unreadable_head_shows_no_marks(cx: &mut TestAppContext) {
    let (tab, cx) = open_in_head(cx, "a\n", None);
    keys(cx, "x");
    pause(cx);
    assert_eq!(marks(&tab, cx), []);
    assert_eq!(
        display(&tab, cx),
        ChangeMarksDisplay::Withheld(Withheld::Unreadable)
    );
    assert_eq!(message(&tab, cx), None);
}

// ---- 出していないわけのログ ----

/// `run` の間に書いた、印を出していないわけのログ（`change_marks.withheld`）の行
fn withheld_lines(run: impl FnOnce()) -> Vec<String> {
    capture_log(run)
        .into_iter()
        .filter(|line| line.text.starts_with("change_marks.withheld"))
        .map(|line| line.text)
        .collect()
}

/// 印を出せるタブを開いただけでは、出していないわけを書かない（途中の「まだ」は書かない）
#[gpui_kit::test]
fn opening_a_tab_logs_no_withheld_reason(cx: &mut TestAppContext) {
    let logged = withheld_lines(|| {
        let (_, cx) = open_in_head(cx, "b\n", Some("a\n"));
        pause(cx);
    });
    assert_eq!(logged, [] as [&str; 0]);
}

/// HEAD の中身を読めず印を出さないと決まったら、わけを 1 行書く
#[gpui_kit::test]
fn an_unreadable_head_logs_the_withheld_reason(cx: &mut TestAppContext) {
    let logged = withheld_lines(|| {
        let (_, cx) = open_in_head(cx, "a\n", None);
        keys(cx, "x");
        pause(cx);
    });
    assert_eq!(logged, ["change_marks.withheld reason=unreadable"]);
}

/// 開いたテキストが印を出す上限を超えていたら、わけを 1 行書く
#[gpui_kit::test]
fn a_text_over_the_limit_logs_the_withheld_reason(cx: &mut TestAppContext) {
    let text = kib_lines(MAX_MARKED_BYTES + 1);
    let logged = withheld_lines(|| {
        let (_, cx) = open_in_head(cx, &text, Some("x\n"));
        pause(cx);
    });
    assert_eq!(logged, ["change_marks.withheld reason=too_large"]);
}

// ---- 次の変更・前の変更 ----

/// 保存済みの中身（[`EDITED`] の比べる相手）
const SAVED: &str = "1\n2\n3\n4\n5\n6\n7\n8\n9\n";
/// [`SAVED`] の 2 行目を変え、5 行目と終わりの 9 行目を消したもの。印の始まりは 2・5・7 行目（終わりで消した所は
/// 最後の行）
const EDITED: &str = "1\nX\n3\n4\n6\n7\n8\n";

/// 出している印の、今のテキストのバイトの範囲
fn mark_ranges(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> Vec<Range<usize>> {
    cx.update(|_, cx| tab.read(cx).pane().read(cx).mark_ranges())
}

/// カーソルのある行（1 始まり）
fn cursor_line(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> usize {
    cx.update(|_, cx| tab.read(cx).cursor_row(cx) + 1)
}

/// 描くカーソルの位置
fn text_cursor(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> usize {
    cx.update(|_, cx| tab.read(cx).text_cursor())
}

/// git の外の [`SAVED`] を開いて Vim で [`EDITED`] にし、印を計算し終えて 1 行目にいるタブ
fn edited_outside_git(cx: &mut TestAppContext) -> (Entity<TextTab>, &mut VisualTestContext) {
    let (tab, cx) = open_file(cx, SAVED, vim_config());
    keys(cx, "jrX3jddGddgg");
    pause(cx);
    assert_eq!(text(&tab, cx), EDITED);
    assert_eq!(mark_ranges(&tab, cx), [2..4, 8..8, 14..14]);
    (tab, cx)
}

/// ふつうのタブの `]c` `[c` は、変更箇所の印の始まりの行へ動く（回数・オペレータも効く）。行き先は、同じ 2 つの
/// テキストを差分モードの Neovim（`nvim --clean -d`）で比べて確かめた値
#[gpui_kit::test]
fn bracket_c_moves_between_the_marks_like_neovim_diff_mode(cx: &mut TestAppContext) {
    let (tab, cx) = edited_outside_git(cx);
    for (keys_from_here, line) in [
        ("]c", 2),
        ("]c", 5),
        ("]c", 7),
        // 尽きたら動かない
        ("]c", 7),
        ("[c", 5),
        ("[c", 2),
        ("[c", 2),
        ("gg2]c", 5),
        ("gg3]c", 7),
        ("G2[c", 2),
        ("3G[c", 2),
    ] {
        keys(cx, keys_from_here);
        assert_eq!(cursor_line(&tab, cx), line, "{keys_from_here}");
    }
    // Neovim の `d]c` は、次の変更の始まりの手前の行までを消す
    keys(cx, "ggd]c");
    assert_eq!(text(&tab, cx), "X\n3\n4\n6\n7\n8\n");
    keys(cx, "u4Gd[c");
    assert_eq!(text(&tab, cx), "1\n4\n6\n7\n8\n");
    assert_eq!(cursor_line(&tab, cx), 2);
}

/// パレット・メニューの「次の変更」「前の変更」も、ふつうのタブで印の間を動く（尽きたら動かない）。動いたら Vim も
/// その行から続ける
#[gpui_kit::test]
fn the_palette_moves_between_the_marks_in_a_file_tab(cx: &mut TestAppContext) {
    let (tab, cx) = open_in_head(cx, EDITED, Some(SAVED));
    assert_eq!(mark_ranges(&tab, cx), [2..4, 8..8, 14..14]);
    act(cx, NextDiffChange);
    assert_eq!(cursor_line(&tab, cx), 2);
    act(cx, NextDiffChange);
    assert_eq!(cursor_line(&tab, cx), 5);
    keys(cx, "j");
    assert_eq!(cursor_line(&tab, cx), 6);
    act(cx, PreviousDiffChange);
    assert_eq!(cursor_line(&tab, cx), 5);
    act(cx, PreviousDiffChange);
    act(cx, PreviousDiffChange);
    assert_eq!(cursor_line(&tab, cx), 2);
}

/// 表の間は、印があっても「次の変更」で動かない（本文が隠れている）
#[gpui_kit::test]
fn the_palette_does_not_move_in_a_table(cx: &mut TestAppContext) {
    let (tab, cx) = open_head_file(
        cx,
        "/w/a.csv",
        "a,b\nc,X\n",
        Some("a,b\nc,d\n"),
        vim_config(),
    );
    assert!(cx.update(|_, cx| tab.read(cx).shows_table()));
    assert_eq!(mark_ranges(&tab, cx), [4..8]);
    let before = text_cursor(&tab, cx);
    act(cx, NextDiffChange);
    assert_eq!(text_cursor(&tab, cx), before);
}

/// プレビューの間も、印があっても「次の変更」で動かない
#[gpui_kit::test]
fn the_palette_does_not_move_in_a_preview(cx: &mut TestAppContext) {
    let (tab, cx) = open_head_file(
        cx,
        "/w/a.md",
        "# A\n\nX\n",
        Some("# A\n\nb\n"),
        vim_config(),
    );
    act(cx, TogglePreview);
    assert!(cx.update(|_, cx| tab.read(cx).shows_preview()));
    assert_eq!(mark_ranges(&tab, cx), [5..7]);
    let before = text_cursor(&tab, cx);
    act(cx, NextDiffChange);
    assert_eq!(text_cursor(&tab, cx), before);
}

/// 設定を切ったタブには印がないので、`]c` でも「次の変更」でも動かない
#[gpui_kit::test]
fn nothing_moves_with_the_setting_off(cx: &mut TestAppContext) {
    let mut off = vim_config();
    off.editor.change_marks = false;
    let (tab, cx) = open_head_file(cx, "/w/a.txt", EDITED, Some(SAVED), off);
    keys(cx, "]c");
    act(cx, NextDiffChange);
    assert_eq!(cursor_line(&tab, cx), 1);
}

/// 無題のタブにも印がない（比べる相手がない）ので、動かない
#[gpui_kit::test]
fn nothing_moves_in_an_untitled_tab(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, SAVED);
    keys(cx, "jrX");
    pause(cx);
    keys(cx, "gg]c");
    act(cx, NextDiffChange);
    assert_eq!(cursor_line(&tab, cx), 1);
}

// ---- 変更を戻す ----

/// 保存済みと比べる印のどれも、カーソルをその行に置いてパレットの「この変更を戻す」を選ぶと、保存済みの行に戻り、
/// カーソルは戻した行の頭へ動く（変えた行・途中で消した所・終わりで消した所）。`u` 1 回で前に戻る。戻した直後は、
/// 計算したときの行のまま印が残り（計算し直すのを待たない。本文の画面の印は編集に追従しない）、計算し直すと消える
#[gpui_kit::test]
fn reverting_a_mark_restores_the_saved_lines_and_u_undoes_it(cx: &mut TestAppContext) {
    let (tab, cx) = edited_outside_git(cx);
    for (to_line, reverted, line, right_after, recomputed) in [
        (
            "2G",
            "1\n2\n3\n4\n6\n7\n8\n",
            2,
            vec![2..4, 8..8, 14..14],
            vec![8..8, 14..14],
        ),
        (
            "5G",
            "1\nX\n3\n4\n5\n6\n7\n8\n",
            5,
            vec![2..4, 8..8, 14..14],
            vec![2..4, 16..16],
        ),
        (
            "G",
            "1\nX\n3\n4\n6\n7\n8\n9\n",
            8,
            vec![2..4, 8..8, 14..14],
            vec![2..4, 8..8],
        ),
    ] {
        keys(cx, to_line);
        act(cx, RevertChange);
        assert_eq!(text(&tab, cx), reverted, "{to_line}");
        assert_eq!(cursor_line(&tab, cx), line, "{to_line}");
        assert_eq!(
            mark_ranges(&tab, cx),
            right_after,
            "{to_line}: 計算し直す前"
        );
        pause(cx);
        assert_eq!(mark_ranges(&tab, cx), recomputed, "{to_line}");
        keys(cx, "u");
        assert_eq!(text(&tab, cx), EDITED, "{to_line}: u 1 回で戻る");
        pause(cx);
        assert_eq!(mark_ranges(&tab, cx), [2..4, 8..8, 14..14], "{to_line}");
    }
}

/// HEAD と比べるファイルは、保存しても印が残り、戻すと HEAD の行になる（足した行は消え、変えた行は HEAD の行に、
/// 終わりで消した行は戻る）。全部戻すと HEAD と同じになり、計算し直すと印はなくなる
#[gpui_kit::test]
fn reverting_marks_against_head_restores_the_lines_of_head(cx: &mut TestAppContext) {
    let (tab, cx) = open_in_head(cx, NOW, Some(HEAD));
    keys(cx, ":w<enter>");
    cx.run_until_parked();
    pause(cx);
    assert_eq!(mark_ranges(&tab, cx), [0..5, 9..13, 19..19]);
    for (to_line, reverted, recomputed) in [
        ("gg", "one\nTWO\nthree\n", vec![4..8, 14..14]),
        ("2G", "one\ntwo\nthree\n", vec![14..14]),
        ("G", HEAD, Vec::new()),
    ] {
        keys(cx, to_line);
        act(cx, RevertChange);
        assert_eq!(text(&tab, cx), reverted, "{to_line}");
        pause(cx);
        assert_eq!(mark_ranges(&tab, cx), recomputed, "{to_line}");
    }
    keys(cx, "u");
    assert_eq!(text(&tab, cx), "one\ntwo\nthree\n", "u 1 回で 1 つ前に戻る");
}

/// カーソルの行に印がなければ、テキストを変えずに知らせる（誤りの色でない）
#[gpui_kit::test]
fn reverting_where_no_mark_is_tells_so(cx: &mut TestAppContext) {
    let (tab, cx) = edited_outside_git(cx);
    act(cx, RevertChange);
    assert_eq!(text(&tab, cx), EDITED);
    assert_eq!(
        cx.update(|_, cx| tab.read(cx).message_text()),
        Some(("No change on the cursor line".to_string(), Severity::Info))
    );
}

/// プレビューの間は、印の行でも戻さず、知らせもしない（本文が隠れている）
#[gpui_kit::test]
fn reverting_does_nothing_in_a_preview(cx: &mut TestAppContext) {
    let (tab, cx) = open_head_file(
        cx,
        "/w/a.md",
        "# A\n\nX\n",
        Some("# A\n\nb\n"),
        vim_config(),
    );
    assert_eq!(mark_ranges(&tab, cx), [5..7]);
    keys(cx, "G");
    act(cx, TogglePreview);
    act(cx, RevertChange);
    assert_eq!(text(&tab, cx), "# A\n\nX\n");
    assert_eq!(message(&tab, cx), None, "止めたとも知らせない");
    act(cx, TogglePreview);
    act(cx, RevertChange);
    assert_eq!(text(&tab, cx), "# A\n\nb\n", "テキストに戻せば戻す");
}

/// 打った直後（計算し直す前）に戻しても、出している印の行を行ごと相手の行に戻す（印の中で打った分ごと戻る）
#[gpui_kit::test]
fn reverting_right_after_typing_restores_whole_lines(cx: &mut TestAppContext) {
    let (tab, cx) = edited_outside_git(cx);
    keys(cx, "2GAyz<esc>");
    act(cx, RevertChange);
    assert_eq!(text(&tab, cx), "1\n2\n3\n4\n6\n7\n8\n");
    keys(cx, "u");
    assert_eq!(text(&tab, cx), "1\nXyz\n3\n4\n6\n7\n8\n");
}

/// Insert モードで打っている途中に戻すと、打った分と別の段になる（`u` 1 回で、戻したことだけを取り消す）。
/// Insert モードのまま
#[gpui_kit::test]
fn reverting_while_typing_is_its_own_undo_step(cx: &mut TestAppContext) {
    let (tab, cx) = edited_outside_git(cx);
    keys(cx, "2GAw");
    act(cx, RevertChange);
    assert_eq!(text(&tab, cx), "1\n2\n3\n4\n6\n7\n8\n");
    assert_eq!(cx.update(|_, cx| tab.read(cx).mode()), ModeKind::Insert);
    keys(cx, "<esc>u");
    assert_eq!(text(&tab, cx), "1\nXw\n3\n4\n6\n7\n8\n");
}

/// 戻したテキストは、比べる相手と 1 バイトも違わない: 改行で終わらないテキストの終わりで消した・足した所、頭で
/// 消した所、CRLF のファイル（本文は LF にそろえて比べる。保存すると元の CRLF で書き、ファイルも元と同じになる）。
/// カーソルは戻した行の頭（終わりで消した所なら、足した改行の後ろの行。足した行を消したなら、その上の行）
#[gpui_kit::test]
fn reverting_gives_the_base_byte_for_byte(cx: &mut TestAppContext) {
    for (name, file, edit, to_line, base, line) in [
        ("end-removed", "a\nb\nc", "Gdd", "G", "a\nb\nc", 3),
        ("end-added", "a\nb", "Goc<esc>", "G", "a\nb", 2),
        ("head-removed", "a\nb\nc\n", "ggdd", "gg", "a\nb\nc\n", 1),
        ("crlf", "a\r\nb\r\nc\r\n", "jrX", "2G", "a\nb\nc\n", 2),
        ("crlf-end-removed", "a\r\nb\r\nc", "Gdd", "G", "a\nb\nc", 3),
    ] {
        let path = format!("/w/{name}.txt");
        let host = Arc::new(MemoryHost::default().with_file(&path, file));
        let (tab, cx) = open_file_alone(cx, &host, &path, vim_config());
        keys(cx, edit);
        pause(cx);
        assert_eq!(mark_ranges(&tab, cx).len(), 1, "{name}");
        keys(cx, to_line);
        act(cx, RevertChange);
        assert_eq!(text(&tab, cx), base, "{name}");
        assert_eq!(cursor_line(&tab, cx), line, "{name}");
        keys(cx, ":w<enter>");
        cx.run_until_parked();
        assert_eq!(
            host.bytes(&path),
            Some(file.as_bytes().to_vec()),
            "{name}: 保存したファイル"
        );
    }
}
