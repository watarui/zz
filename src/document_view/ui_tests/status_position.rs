//! ステータスバーの位置の表記（テキスト・選んでいる間の `行:列` と、表表示のセルの名前 `B3`）と、カーソルの文字を調べる
//! `ga` `g8`。

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};

use super::super::DocumentView;
use super::{TABLE, keys, message, open, table, without_vim};

/// ステータスバーに出す位置
fn position(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> String {
    view.read_with(cx, DocumentView::position)
}

/// テキストは `行:列`。列は文字で数える（全角も 1 文字）
#[gpui_kit::test]
fn text_shows_line_and_column(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "hello\n日本語の文\n", |_| {});
    assert_eq!(position(&view, cx), "1:1");
    keys(cx, "j$");
    assert_eq!(position(&view, cx), "2:5");
    keys(cx, "k0");
    assert_eq!(position(&view, cx), "1:1");
}

/// 列は VS Code と同じく、タブ文字で次のタブの位置まで進める（タブの幅はそのタブのもの。`:set ts` で変えたら
/// それに合わせる）
#[gpui_kit::test]
fn a_tab_moves_the_column_to_the_next_tab_stop(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "ab\tc\n", |config| {
        config.editor.tab_width = zz_core::config::TabWidth::new(4).unwrap();
    });
    keys(cx, "$");
    assert_eq!(position(&view, cx), "1:5");
    keys(cx, ":set ts=8<enter>");
    assert_eq!(position(&view, cx), "1:9");
}

/// テキストを持つ塊をまたぐ長い行（全角と絵文字まじり）でも、列は行頭から数えた文字の数（全角も絵文字も 1 文字）
#[gpui_kit::test]
fn a_long_line_with_wide_characters_and_emoji_counts_characters(cx: &mut TestAppContext) {
    let line = "aあ😀".repeat(20_000);
    let (view, cx) = open(cx, "a.txt", &format!("first\n{line}\nlast\n"), |config| {
        config.editor.soft_wrap = false;
    });
    for (typed, expected) in [
        ("j$", "2:60000"),
        ("0", "2:1"),
        ("29999l", "2:30000"),
        ("l", "2:30001"),
        ("j", "3:4"),
        ("k$", "2:60000"),
    ] {
        keys(cx, typed);
        assert_eq!(position(&view, cx), expected, "{typed}");
    }
}

/// 選んでいる間も、ブロックカーソルを描いている文字の位置を出す（選んだ広さは左の要約が出す）。
/// エディタコンポーネントの選択の端（カーソルの文字の後ろ）ではない。Neovim のルーラーと同じ数
#[gpui_kit::test]
fn selecting_shows_the_cursor_position(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "hello world\nsecond\n", |_| {});
    keys(cx, "wve");
    assert_eq!(position(&view, cx), "1:11");
    // 短い行へ移ると、Visual モードでは行の最後の文字の後ろ（改行の上）に止まる
    keys(cx, "j");
    assert_eq!(position(&view, cx), "2:7");
    keys(cx, "<esc>");
    assert_eq!(position(&view, cx), "2:6");
}

/// Vim を使わないときは、選択の動く側の端（文字の間のカーソル）の位置
#[gpui_kit::test]
fn selecting_without_vim_shows_the_caret_position(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "hello world\n", without_vim);
    cx.update(|window, cx| {
        window.press("shift-right", cx);
        window.press("shift-right", cx);
    });
    assert_eq!(position(&view, cx), "1:3");
}

/// 表表示はセルの名前（列は見出しの英字、行は左の行番号）
#[gpui_kit::test]
fn table_shows_the_cell_name(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    assert_eq!(position(&view, cx), "A1");
    keys(cx, "jjl");
    assert_eq!(position(&view, cx), "B3");
}

/// Vim の `ga` `g8` は、カーソルの文字の番号・UTF-8 のバイトをステータスバーの知らせに出す（エラーの色にしない）
#[gpui_kit::test]
fn ga_and_g8_show_the_character_under_the_cursor(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "a€\n", |_| {});
    keys(cx, "lga");
    assert_eq!(
        message(&view, cx),
        ("<€> 8364, Hex 20ac, Octal 20254".to_string(), false)
    );
    keys(cx, "g8");
    assert_eq!(message(&view, cx), ("e2 82 ac".to_string(), false));
}
