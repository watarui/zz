//! 文字コードを指定して開き直す: ステータスバーの文字コードのメニューとパレットから、ファイルを指定した文字コードで
//! 裏で読み直す（文書の画面と同じ決まり。保存していない変更があれば先に尋ねる・読めなければ今のまま・読み取り専用の
//! タブでも通す）。開き直したタブの、HEAD と比べる変更箇所の印と比べる操作は、HEAD の中身もタブの文字コードで読む。
//!
//! メニューの項目の ID は、メニューの中での並び（区切りや見出しも 1 つと数える）。

use std::sync::Arc;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::app::change_marks::COMPUTE_DELAY;
use zz_core::app::diff::DiffInput;
use zz_core::app::document::FileWork;
use zz_core::app::status_notice::Severity;
use zz_core::app::tab_title::SideTitle;
use zz_core::encoding::TextEncoding;
use zz_core::git::{Commit, FileStatus, GitInfo, Head};
use zz_core::layout::view::ChangeKind;

use super::super::TextTab;
use super::super::testing::{open_window, selected_tab, summary, text_pane_config};
use super::{open_path, untitled_session};
use crate::actions::{CompareWithHead, ToggleReadOnly};
use crate::host::memory::MemoryHost;
use crate::status_parts::FileOp;
use crate::test_support::{act, keys, render};
use crate::workspace::Workspace;

/// 文字コードのメニュー: 見出し（0）のあとに保存する文字コード、区切りと見出しのあとに開き直す文字コード
fn save_encoding_item(encoding: TextEncoding) -> usize {
    1 + index_of(encoding)
}

fn reopen_encoding_item(encoding: TextEncoding) -> usize {
    TextEncoding::ALL.len() + 3 + index_of(encoding)
}

fn index_of(encoding: TextEncoding) -> usize {
    TextEncoding::ALL
        .iter()
        .position(|candidate| *candidate == encoding)
        .expect("the encoding is in the menu")
}

/// ステータスバーの文字コードのメニューを開き、`item` 番目の項目を押す
fn choose(cx: &mut VisualTestContext, item: usize) {
    cx.update(|window, cx| window.click("encoding", cx));
    cx.run_until_parked();
    cx.update(|window, cx| window.within("popup-menu").click(item, cx));
    cx.run_until_parked();
}

/// バイト列 `bytes` のファイル `/w/a.txt` を、テキストのタブで開く
fn open_bytes<'a>(
    cx: &'a mut TestAppContext,
    bytes: &[u8],
) -> (Arc<MemoryHost>, Entity<TextTab>, &'a mut VisualTestContext) {
    open_in(cx, MemoryHost::default().with_bytes("/w/a.txt", bytes))
}

/// 外界 `host` の `/w/a.txt` を、テキストのタブで開く
fn open_in(
    cx: &mut TestAppContext,
    host: MemoryHost,
) -> (Arc<MemoryHost>, Entity<TextTab>, &mut VisualTestContext) {
    let host = Arc::new(host);
    let (workspace, cx) = open_window(cx, &host, None, text_pane_config());
    open_path(&workspace, cx, "/w/a.txt");
    let tab = selected_tab(&workspace, cx);
    (host, tab, cx)
}

/// テキストのタブで `op` をする（パレットで選んだのと同じ）
fn file_op(tab: &Entity<TextTab>, op: FileOp, cx: &mut VisualTestContext) {
    cx.update(|window, cx| tab.update(cx, |tab, cx| tab.file_op(op, window, cx)));
    cx.run_until_parked();
}

fn text(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> String {
    tab.read_with(cx, |tab, _| tab.text())
}

fn encoding(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> TextEncoding {
    tab.read_with(cx, |tab, _| tab.document.encoding())
}

fn unsaved(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> bool {
    tab.read_with(cx, |tab, _| tab.has_unsaved_changes())
}

fn message(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> Option<(String, Severity)> {
    tab.read_with(cx, |tab, _| tab.message_text())
}

/// 知らせがエラーで、`head` で始まるか
fn error_starting_with(tab: &Entity<TextTab>, cx: &mut VisualTestContext, head: &str) -> bool {
    matches!(message(tab, cx), Some((shown, Severity::Error)) if shown.starts_with(head))
}

// MARK: ステータスバーのメニュー

#[gpui_kit::test]
fn reopening_with_an_encoding_from_the_menu_reads_the_file_again(cx: &mut TestAppContext) {
    // 「あい」の EUC-JP。Shift_JIS としても読める（半角カナの記号になる）
    let (_, tab, cx) = open_bytes(cx, &[0xA4, 0xA2, 0xA4, 0xA4]);
    choose(cx, reopen_encoding_item(TextEncoding::ShiftJis));
    assert_eq!(text(&tab, cx), "\u{FF64}\u{FF62}\u{FF64}\u{FF64}");
    assert_eq!(encoding(&tab, cx), TextEncoding::ShiftJis);
    choose(cx, reopen_encoding_item(TextEncoding::EucJp));
    assert_eq!(text(&tab, cx), "あい");
    assert_eq!(encoding(&tab, cx), TextEncoding::EucJp);
    assert_eq!(
        message(&tab, cx),
        Some(("Reopened with EUC-JP".to_string(), Severity::Info))
    );
    assert!(!unsaved(&tab, cx));
}

/// UTF-8 の BOM のあり・なしはファイルに従う: BOM のないファイルを「UTF-8 with BOM」で開き直すと UTF-8 で、知らせも
/// 読んだ結果の文字コードで出す
#[gpui_kit::test]
fn reopening_tells_the_encoding_it_read_with(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_bytes(cx, b"abc\n");
    choose(cx, reopen_encoding_item(TextEncoding::Utf8Bom));
    assert_eq!(encoding(&tab, cx), TextEncoding::Utf8);
    assert_eq!(
        message(&tab, cx),
        Some(("Reopened with UTF-8".to_string(), Severity::Info))
    );
}

/// その文字コードとして読めないファイルは開き直さず、今のテキストと文字コードのまま
#[gpui_kit::test]
fn reopening_with_an_encoding_that_cannot_read_the_file_keeps_the_text(cx: &mut TestAppContext) {
    // 「あい」の Shift_JIS。EUC-JP としては読めない
    let (_, tab, cx) = open_bytes(cx, &[0x82, 0xA0, 0x82, 0xA2]);
    choose(cx, reopen_encoding_item(TextEncoding::EucJp));
    assert!(
        error_starting_with(&tab, cx, "Cannot reopen"),
        "{}",
        summary(&tab, cx)
    );
    assert_eq!(text(&tab, cx), "あい");
    assert_eq!(encoding(&tab, cx), TextEncoding::ShiftJis);
}

/// 保存していない変更があれば、開き直す前に確かめる。やめれば変更は残る
#[gpui_kit::test]
fn reopening_with_unsaved_changes_asks_first(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_bytes(cx, b"abc\n");
    keys(cx, "x");
    choose(cx, reopen_encoding_item(TextEncoding::ShiftJis));
    assert!(cx.has_pending_prompt());
    cx.simulate_prompt_answer("Cancel");
    cx.run_until_parked();
    assert_eq!(text(&tab, cx), "bc\n");
    assert_eq!(encoding(&tab, cx), TextEncoding::Utf8);
    choose(cx, reopen_encoding_item(TextEncoding::ShiftJis));
    cx.simulate_prompt_answer("Reopen");
    cx.run_until_parked();
    assert_eq!(text(&tab, cx), "abc\n");
    assert_eq!(encoding(&tab, cx), TextEncoding::ShiftJis);
    assert!(!unsaved(&tab, cx));
}

#[gpui_kit::test]
fn reopening_a_removed_file_keeps_the_text_and_reports_why(cx: &mut TestAppContext) {
    let (host, tab, cx) = open_bytes(cx, b"abc\n");
    host.remove_file("/w/a.txt");
    choose(cx, reopen_encoding_item(TextEncoding::ShiftJis));
    assert!(
        error_starting_with(&tab, cx, "Cannot reopen"),
        "{}",
        summary(&tab, cx)
    );
    assert_eq!(text(&tab, cx), "abc\n");
    assert_eq!(encoding(&tab, cx), TextEncoding::Utf8);
}

/// 無題のタブは開き直すファイルがないので、文字コードのメニューは保存するものだけ
#[gpui_kit::test]
fn the_encoding_menu_of_an_untitled_tab_has_no_reopen_items(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (_workspace, cx) = open_window(
        cx,
        &host,
        Some(untitled_session("memo\n")),
        text_pane_config(),
    );
    cx.update(|window, cx| window.click("encoding", cx));
    cx.run_until_parked();
    cx.update(|window, _| {
        let menu = window.within("popup-menu");
        assert!(
            menu.try_find(save_encoding_item(TextEncoding::EucJp))
                .is_some()
        );
        assert!(
            menu.try_find(reopen_encoding_item(TextEncoding::Utf8))
                .is_none()
        );
    });
}

// MARK: パレットのファイルの操作

/// コマンドパレットからファイルの操作を選んでも、無題のタブには当てるファイルがない
#[gpui_kit::test]
fn file_ops_on_an_untitled_tab_say_it_has_not_been_saved(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open_window(
        cx,
        &host,
        Some(untitled_session("memo\n")),
        text_pane_config(),
    );
    let tab = selected_tab(&workspace, cx);
    for op in [FileOp::Reopen(TextEncoding::ShiftJis), FileOp::Reload] {
        file_op(&tab, op, cx);
        assert_eq!(
            message(&tab, cx),
            Some(("The file has not been saved".to_string(), Severity::Error))
        );
    }
}

/// 保存していない変更がなければ、確かめずに開き直す。読めない文字コードなら、知らせて元のまま
#[gpui_kit::test]
fn reopening_with_an_encoding_reads_the_file_again(cx: &mut TestAppContext) {
    // 「あいa」の Shift_JIS（5 バイト）
    let (_, tab, cx) = open_bytes(cx, &[0x82, 0xA0, 0x82, 0xA2, b'a']);
    file_op(&tab, FileOp::Reopen(TextEncoding::ShiftJis), cx);
    assert!(!cx.has_pending_prompt());
    assert_eq!(text(&tab, cx), "あいa");
    assert_eq!(encoding(&tab, cx), TextEncoding::ShiftJis);
    // UTF-16 としては読めない（奇数のバイト数）ので、知らせて元のまま
    file_op(&tab, FileOp::Reopen(TextEncoding::Utf16Le), cx);
    assert!(!cx.has_pending_prompt());
    assert_eq!(text(&tab, cx), "あいa");
    assert!(
        error_starting_with(&tab, cx, "Cannot reopen"),
        "{}",
        summary(&tab, cx)
    );
}

/// 開き直しても、中身はファイルと同じなので「保存していない」にはしない。そのあとの編集は「保存していない」にする
#[gpui_kit::test]
fn reopening_with_an_encoding_leaves_the_tab_saved(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_bytes(cx, &[0x82, 0xA0, 0x82, 0xA2]);
    file_op(&tab, FileOp::Reopen(TextEncoding::ShiftJis), cx);
    assert_eq!(text(&tab, cx), "あい");
    assert!(!unsaved(&tab, cx));
    keys(cx, "x");
    assert!(unsaved(&tab, cx), "{}", summary(&tab, cx));
}

/// 開き直すのも裏で読み、読んでいる間は読み込み中
#[gpui_kit::test]
fn reopening_with_an_encoding_reads_in_the_background(cx: &mut TestAppContext) {
    let (host, tab, cx) = open_bytes(cx, b"\x82\xa0\n");
    host.hold_lane("/w/a.txt");
    file_op(&tab, FileOp::Reopen(TextEncoding::ShiftJis), cx);
    let file_work =
        |cx: &mut VisualTestContext| tab.read_with(cx, |tab, _| tab.document.file_work());
    assert_eq!(file_work(cx), Some(FileWork::Reading));
    host.release_lane("/w/a.txt");
    cx.run_until_parked();
    assert_eq!(text(&tab, cx), "あ\n");
    assert_eq!(file_work(cx), None);
}

/// 読み取り専用のタブでも開き直す（読み直しは利用者の編集ではない。`:e!` と同じ）
#[gpui_kit::test]
fn a_read_only_tab_is_still_reopened_with_an_encoding(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_bytes(cx, &[0x82, 0xA0, 0x82, 0xA2]);
    act(cx, ToggleReadOnly);
    file_op(&tab, FileOp::Reopen(TextEncoding::ShiftJis), cx);
    assert_eq!(text(&tab, cx), "あい", "{}", summary(&tab, cx));
    assert_eq!(encoding(&tab, cx), TextEncoding::ShiftJis);
}

// MARK: 開き直したタブと HEAD

/// 判別すると EUC-JP の「あい」になるバイト列（1 行）。文字コードを Shift_JIS にすると、半角カナ 4 文字になる
const EUC_OR_SJIS: [u8; 5] = [0xA4, 0xA2, 0xA4, 0xA4, b'\n'];

/// HEAD にあって、最後のコミットから変わっていないファイルの git の情報
fn in_head() -> GitInfo {
    GitInfo {
        root: "/w".into(),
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

/// [`EUC_OR_SJIS`] の `/w/a.txt` を HEAD にあるファイル（HEAD の中身も同じ）として開き、文字コードを Shift_JIS に
/// 指定して開き直す
fn reopened_in_head(
    cx: &mut TestAppContext,
) -> (Entity<Workspace>, Entity<TextTab>, &mut VisualTestContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_bytes("/w/a.txt", &EUC_OR_SJIS)
            .with_git_status("/w/a.txt", in_head())
            .with_git_head("/w/a.txt", &EUC_OR_SJIS),
    );
    let (workspace, cx) = open_window(cx, &host, None, text_pane_config());
    open_path(&workspace, cx, "/w/a.txt");
    let tab = selected_tab(&workspace, cx);
    assert_eq!(text(&tab, cx), "あい\n", "判別では EUC-JP");
    file_op(&tab, FileOp::Reopen(TextEncoding::ShiftJis), cx);
    assert_eq!(text(&tab, cx), "､｢､､\n");
    (workspace, tab, cx)
}

/// 文字コードを指定して開き直したタブは、変更箇所の印の HEAD の中身もタブの文字コードで読む（判別し直すと別の
/// 文字コードに読み違えて、変えていない行に印が出る）。設定を切って入れ直し、HEAD の中身を読み直させる
#[gpui_kit::test]
fn head_is_read_in_the_encoding_the_tab_was_reopened_with(cx: &mut TestAppContext) {
    let (_, tab, cx) = reopened_in_head(cx);
    for on in [false, true] {
        let mut config = text_pane_config();
        config.editor.change_marks = on;
        cx.update(|window, cx| tab.update(cx, |tab, cx| tab.set_config(config, window, cx)));
        cx.run_until_parked();
    }
    cx.executor().advance_clock(COMPUTE_DELAY);
    cx.run_until_parked();
    render(cx);
    let marks: Vec<ChangeKind> = tab.read_with(cx, |tab, cx| {
        tab.pane()
            .read(cx)
            .drawn_change_marks()
            .into_iter()
            .map(|(kind, _)| kind)
            .collect()
    });
    assert_eq!(marks, []);
}

/// 文字コードを指定して開き直したタブを HEAD と比べるときは、HEAD の中身もタブの文字コードで読む（判別し直すと
/// 別の文字コードに読み違える）
#[gpui_kit::test]
fn head_contents_are_compared_in_the_encoding_the_tab_was_reopened_with(cx: &mut TestAppContext) {
    let (workspace, _, cx) = reopened_in_head(cx);
    act(cx, CompareWithHead);
    let compared = workspace.read_with(cx, |workspace, cx| {
        let view = workspace.selected_diff()?.read(cx);
        Some((view.diff().old().clone(), view.diff().new_side().clone()))
    });
    let (old, new) = compared.expect("the diff tab is selected");
    assert_eq!(
        new,
        DiffInput {
            title: "a.txt".into(),
            text: "､｢､､\n".into(),
        }
    );
    assert_eq!(
        old,
        DiffInput {
            title: SideTitle::versioned("a.txt", " (HEAD)"),
            text: "､｢､､\n".into(),
        }
    );
}
