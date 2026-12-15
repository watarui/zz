//! `:e!`: 保存していない変更を捨てて、今の文字コードでファイルを読み直す。カーソルの行と列を保ち、カーソルの行を
//! 画面の真ん中に置く。文字コードを指定して開き直すことと、読めないときの知らせは `reopen.rs`。

use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::encoding::TextEncoding;

use super::super::super::TextTab;
use super::super::super::testing::summary;
use super::super::text;
use super::{cursor, error, notice, open};
use crate::status_parts::FileOp;
use crate::test_support::keys;

/// `line1 abcdefghij` から `{prefix}{count} abcdefghij` までの行（最後に改行）
fn numbered(count: usize, prefix: &str) -> String {
    let lines: Vec<String> = (1..=count)
        .map(|line| format!("{prefix}{line} abcdefghij\n"))
        .collect();
    lines.concat()
}

/// カーソルの行と列（1 から。ステータスバーと同じ）
fn place(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> String {
    tab.read_with(cx, TextTab::position)
}

/// 無題のタブには読み直すファイルがない
#[gpui_kit::test]
fn revert_on_an_untitled_tab_says_there_is_no_file_to_read(cx: &mut TestAppContext) {
    let (_, tab, cx) = super::super::open_text(cx, "memo\n");
    keys(cx, "x:e!<enter>");
    assert_eq!(notice(&tab, cx), Some(error("The file has not been saved")));
    assert_eq!(text(&tab, cx), "emo\n");
}

/// `:e!` で読み直したら、カーソルが乗って行として覚えた終わりの空の行を忘れる（開いただけのファイルと同じく、
/// `j` `G` はそこへ行かない）
#[gpui_kit::test]
fn revert_forgets_the_empty_last_line_the_cursor_has_been_on(cx: &mut TestAppContext) {
    let (host, tab, cx) = open(cx, "abc");
    keys(cx, "o<esc>:w<enter>kj");
    assert_eq!(host.bytes("/w/a.txt"), Some(b"abc\n".to_vec()));
    assert_eq!(
        cursor(&tab, cx),
        4,
        "覚えた終わりの空の行\n{}",
        summary(&tab, cx)
    );
    keys(cx, ":e!<enter>");
    assert_eq!(text(&tab, cx), "abc\n");
    assert_eq!(cursor(&tab, cx), 0, "{}", summary(&tab, cx));
    keys(cx, "jG");
    assert_eq!(cursor(&tab, cx), 0, "{}", summary(&tab, cx));
}

/// `:e!`（と文字コードを指定して開き直す）は、読み直す前のカーソルの行と列に置く（Neovim と同じ）。列はバイトで
/// 保つ。行が減ったら最後の行に、列は行の終わりの文字に丸め、文字の途中なら文字の頭へ
#[gpui_kit::test]
fn revert_keeps_the_cursor_line_and_column(cx: &mut TestAppContext) {
    let (host, tab, cx) = open(cx, &numbered(40, "line"));
    keys(cx, "20G5l");
    assert_eq!(place(&tab, cx), "20:6");
    host.write_file("/w/a.txt", &numbered(40, "other"));
    keys(cx, ":e!<enter>");
    assert_eq!(text(&tab, cx), numbered(40, "other"));
    assert_eq!(place(&tab, cx), "20:6");

    host.write_file("/w/a.txt", &numbered(10, "line"));
    keys(cx, ":e!<enter>");
    assert_eq!(place(&tab, cx), "10:6");

    let short = numbered(40, "line").replace("line10 abcdefghij\n", "ab\n");
    host.write_file("/w/a.txt", &short);
    keys(cx, ":e!<enter>");
    assert_eq!(place(&tab, cx), "10:2");

    host.write_file("/w/a.txt", &numbered(40, "line"));
    let reopen = FileOp::Reopen(TextEncoding::Utf8);
    cx.update(|window, cx| tab.update(cx, |tab, cx| tab.file_op(reopen, window, cx)));
    cx.run_until_parked();
    assert_eq!(place(&tab, cx), "10:2");

    // 7 バイト目（`g`）は、読み直したテキストでは 2 文字目の頭からの 1 バイト目（`語` の頭）
    host.write_file("/w/a.txt", "abcdefghijkl\n");
    keys(cx, ":e!<enter>0fg");
    host.write_file("/w/a.txt", "日本語日本語\n");
    keys(cx, ":e!<enter>");
    assert_eq!(cursor(&tab, cx), "日本".len(), "{}", summary(&tab, cx));
}

/// `:e!` のあとは、カーソルの行を画面の真ん中に置く（Neovim と同じ。`zz` と同じ所）
#[gpui_kit::test]
fn revert_puts_the_cursor_line_at_the_center(cx: &mut TestAppContext) {
    let (_, tab, cx) = open(cx, &numbered(100, "line"));
    let top = |tab: &Entity<TextTab>, cx: &mut VisualTestContext| {
        crate::test_support::render(cx);
        tab.read_with(cx, |tab, cx| tab.pane().read(cx).top())
    };
    keys(cx, "50Gzt");
    let at_top = top(&tab, cx);
    keys(cx, ":e!<enter>");
    assert_eq!(place(&tab, cx), "50:1");
    let reverted = top(&tab, cx);
    keys(cx, "zz");
    let centered = top(&tab, cx);
    assert_ne!(at_top, centered);
    assert_eq!(reverted, centered);
}
