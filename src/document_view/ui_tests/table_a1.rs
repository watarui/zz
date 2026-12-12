//! 表のセルの名前（A1 の書き方）: 列の名前は A, B, C …（ステータスバーの位置 `B3` は `status_position`）、`:B3` と `:goto b3` で
//! そのセルへ。表の外のセルは知らせて動かない。`:3`（行番号）と小文字の `:c3`（Vim のコマンドとして読む）は
//! 今までどおり。テキスト表示の `:B3` は読めないコマンドのまま。
//!
//! 名前の読み書きは `zz_core::sheet::a1`、表のコマンドの読み方と動き方は `zz_core::app::table` のテストで確かめている。
//! ここでは画面とのつなぎ込み（コマンドラインの Enter から表へ、見出しとステータスバーに出す文字）を確かめる。

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::vim::ModeKind;

use super::super::DocumentView;
use super::{PEOPLE, TABLE, big, cursor, keys, message, mode, open, table, text_cursor, text_view};
use crate::actions::{OpenSort, ToggleTable};
use crate::test_support::{LogLine, act, capture_log};

fn heads(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> Vec<String> {
    view.read_with(cx, DocumentView::table_column_labels)
}

fn position(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> String {
    view.read_with(cx, DocumentView::position)
}

/// コマンドラインを閉じて、Normal モードに戻っている
fn command_line_closed(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> bool {
    let open = view.read_with(cx, |view, _| view.vim.machine.command_line().is_some());
    !open && mode(view, cx) == ModeKind::Normal
}

#[gpui_kit::test]
fn column_labels_are_letters(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "wide.csv", &big(3, 30), table);
    let expected: Vec<String> = ('A'..='Z')
        .map(String::from)
        .chain(["AA", "AB", "AC", "AD"].map(String::from))
        .collect();
    assert_eq!(heads(&view, cx), expected);
}

/// 並べ替えバーでは列を英字で指し、打っている鍵の印は列の英字のあとに付く
#[gpui_kit::test]
fn sort_marks_follow_the_letters(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "p.csv", PEOPLE, table);
    act(cx, OpenSort);
    keys(cx, "-B A");
    assert_eq!(heads(&view, cx), ["A ②↑", "B ①↓"]);
}

#[gpui_kit::test]
fn colon_and_a_cell_name_go_to_the_cell(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    keys(cx, ":C3<enter>");
    assert_eq!(cursor(&view, cx), (2, 2));
    assert!(command_line_closed(&view, cx));
    assert_eq!(message(&view, cx), (String::new(), false));
    assert_eq!(
        text_cursor(&view, cx),
        "a,b,c\nd,e,f\n".len() + "g,h,".len(),
        "エディタのカーソルも、そのセルの先頭に置く（テキスト表示に戻すとそこから）"
    );
    assert_eq!(position(&view, cx), "C3");
}

#[gpui_kit::test]
fn colon_goto_takes_a_cell_name_in_either_case(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    keys(cx, ":goto b4<enter>");
    assert_eq!(cursor(&view, cx), (3, 1));
    assert!(command_line_closed(&view, cx));
}

/// 表のコマンドは、走った一覧の行の名前をテキストの Ex と同じ `ex.ran` の行に `in=table` を付けて debug に 1 行
/// 書く（Vim には渡さないので `ex.handled` は書かない）。表で Vim に渡す `:3` は、テキストの Ex と同じ 2 行
#[gpui_kit::test]
fn a_table_command_is_logged_with_its_name(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    let ex_lines = |lines: &[LogLine]| -> Vec<String> {
        lines
            .iter()
            .filter(|line| line.level == log::Level::Debug && line.text.starts_with("ex."))
            .map(|line| line.text.clone())
            .collect()
    };
    let goto = capture_log(|| keys(cx, ":goto b4<enter>"));
    assert_eq!(cursor(&view, cx), (3, 1));
    assert_eq!(ex_lines(&goto), ["ex.ran name=\"goto B11\" in=table"]);
    let cell = capture_log(|| keys(cx, ":C3<enter>"));
    assert_eq!(ex_lines(&cell), ["ex.ran name=B11 in=table"]);
    let line = capture_log(|| keys(cx, ":1<enter>"));
    assert_eq!(cursor(&view, cx), (0, 2));
    let line = ex_lines(&line);
    assert_eq!(line.len(), 2, "{line:#?}");
    assert!(line[0].starts_with("ex.handled CommandLineSubmitted(\"1\") -> ["));
    assert_eq!(line[1], "ex.ran name=10");
}

/// 行の多い表で、見えていない所のセルへも動き、見える所までスクロールする
#[gpui_kit::test]
fn a_far_cell_is_scrolled_into_view(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "big.csv", &big(200, 30), table);
    keys(cx, ":AB150<enter>");
    assert_eq!(cursor(&view, cx), (149, 27));
    assert!(super::shows(cx, 149, 27));
}

#[gpui_kit::test]
fn a_cell_outside_the_table_is_reported(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    keys(cx, "jl:D9<enter>");
    assert_eq!(cursor(&view, cx), (1, 1));
    assert!(command_line_closed(&view, cx));
    assert_eq!(
        message(&view, cx),
        ("No such cell: D9 (the last cell is C4)".to_string(), true)
    );
}

/// 行番号（`:3`）は今までどおり、その行へ（表ではその行のセルへ付いていく）
#[gpui_kit::test]
fn a_line_number_keeps_its_meaning(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    keys(cx, ":3<enter>");
    assert_eq!(cursor(&view, cx), (2, 0));
}

/// 小文字のセルの名前は、表のコマンドにしない（Vim のコマンドとして読む。`:c3` は読めないコマンド）
#[gpui_kit::test]
fn a_lowercase_cell_name_is_left_to_vim(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    keys(cx, ":c3<enter>");
    assert_eq!(cursor(&view, cx), (0, 0));
    assert_eq!(
        message(&view, cx),
        ("E492: Not an editor command: c3".to_string(), true)
    );
}

/// テキスト表示では、`:B3` も `:goto B3` も今までどおり読めないコマンド
#[gpui_kit::test]
fn text_view_does_not_read_cell_names(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, text_view);
    keys(cx, ":B3<enter>");
    assert_eq!(
        message(&view, cx),
        ("E492: Not an editor command: B3".to_string(), true)
    );
    keys(cx, ":goto B3<enter>");
    assert_eq!(
        message(&view, cx),
        ("E492: Not an editor command: goto B3".to_string(), true)
    );
    assert_eq!(text_cursor(&view, cx), 0);
}

/// 検索バー（表の `/`）で打った `B3` は検索のまま（表のコマンドにしない）
#[gpui_kit::test]
fn a_search_for_a_cell_name_stays_a_search(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "s.csv", "a,b\nx,B3\n", table);
    keys(cx, "/B3<enter>");
    assert_eq!(cursor(&view, cx), (1, 1));
    assert_eq!(message(&view, cx).0, "");
}

/// 文字をそのまま打つ（`keys` は `<` から `>` までを 1 つのキーとして読むので、`'<,'>` はこれで打つ）
fn type_literally(cx: &mut VisualTestContext, text: &str) {
    for ch in text.chars() {
        cx.update(|window, cx| window.input(&ch.to_string(), cx));
        cx.run_until_parked();
    }
}

/// 表の Visual で `:` を開くと、選択をやめて空のコマンドラインになる（Vim のように `'<,'>` は入れない）。
/// 範囲を付けた `:'<,'>C3` は表のコマンドにせず、Vim のコマンドとして読む（読めないコマンド）。カーソルは動かない
#[gpui_kit::test]
fn a_cell_name_with_a_visual_range_is_left_to_vim(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    keys(cx, "vj");
    assert_eq!(super::selection(&view, cx), Some((0, 0, 1, 0)));
    keys(cx, ":");
    let line = view.read_with(cx, |view, _| {
        view.vim
            .machine
            .command_line()
            .map(|(_, text)| text.to_string())
    });
    assert_eq!(line.as_deref(), Some(""));
    assert_eq!(super::selection(&view, cx), None);
    type_literally(cx, "'<,'>C3");
    keys(cx, "<enter>");
    assert_eq!(cursor(&view, cx), (1, 0));
    assert!(command_line_closed(&view, cx));
    assert_eq!(
        message(&view, cx),
        ("E492: Not an editor command: '<,'>C3".to_string(), true)
    );
}

/// 表のコマンドでセルへ動いても、テキストの Vim のジャンプリストと `''` は変わらない（表の `G` `gg` と同じく、
/// 表の中の移動はテキストの Vim の飛ぶ移動として覚えない。Neovim の `:3` も飛ぶ移動ではない）
#[gpui_kit::test]
fn a_cell_command_does_not_touch_the_jump_list(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, text_view);
    let jumps =
        |cx: &mut VisualTestContext| view.read_with(cx, |view, _| view.vim.machine.kept_jumps());
    let empty = jumps(cx);
    // テキスト表示の `G` で、ジャンプリストに 1 つ積んでから表にする
    keys(cx, "G");
    act(cx, ToggleTable);
    let before = jumps(cx);
    assert_ne!(before, empty);
    keys(cx, ":C3<enter>");
    assert_eq!(cursor(&view, cx), (2, 2));
    keys(cx, ":goto a1<enter>");
    assert_eq!(cursor(&view, cx), (0, 0));
    assert_eq!(jumps(cx), before);
}

/// 下と右へスクロールした表で `:A1` を打つと、左上のセルへ戻り、そのセルが見える所までスクロールし直す
#[gpui_kit::test]
fn going_to_a1_after_scrolling_shows_the_first_cell(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "big.csv", &big(200, 30), table);
    keys(cx, ":AB150<enter>");
    assert!(super::shows(cx, 149, 27));
    assert!(!super::shows(cx, 0, 0));
    keys(cx, ":A1<enter>");
    assert_eq!(cursor(&view, cx), (0, 0));
    assert!(super::shows(cx, 0, 0));
    assert!(!super::shows(cx, 149, 27));
    assert_eq!(position(&view, cx), "A1");
}
