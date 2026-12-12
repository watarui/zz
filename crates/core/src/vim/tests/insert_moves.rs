//! Insert モードの中で矢印キー・マウスでカーソルを動かしたとき（Neovim の `start_arrow` `stop_arrow`）。
//! `.` と `".` は動く前の入力で区切られ、動いたあとに打ち始めたものは `i` の入力として記録し直す。回数付きの
//! 入力の残りは足さない。期待値は Vim と Neovim 0.12 までの動き（`nvim --clean --headless` で確かめた）。
//! Neovim 0.13 の `.` は、矢印での動きも含めて入力の全部を打ち直すが、zz は違えたまま（台帳の違い。`".` と元に
//! 戻す段は 0.13 でも動いた所で切る）。
//!
//! [`Harness`]（画面のないエディタを、テストの書き方で包んだもの）は矢印で動き、動いたら Shell と同じく
//! [`crate::vim::Event::InsertCursorMoved`] を渡す。元に戻す段を切るのは Shell（`src/document_view/ui_tests/edit_history.rs`）

use super::Harness;
use crate::vim::ModeKind;

/// （前のテキスト, キー, あとのテキスト）。カーソルは `|`
const CASES: &[(&str, &str, &str)] = &[
    // 動いたあとに打った `z` だけを `i` で繰り返す
    ("|abc", "ixy<Left>z<Esc>$.", "xzyab|zc"),
    ("abc\n|d", "Axy<Left>z<Esc>k.", "ab|zc\ndxzy"),
    ("|abc\nd", "oxy<Left>z<Esc>j.", "abc\nxzy\n|zd"),
    ("abc |def", "cwxy<Left>z<Esc>0.", "|zabc xzy"),
    ("|abc", "ixy<Left><Right>z<Esc>$.", "xyzab|zc"),
    // 動いたあと何も打たずに抜けたら、動く前の入力を繰り返す（`Ctrl-R` で入れたものも）
    ("|abc", "ixy<Left><Esc>$.", "xyabx|yc"),
    (
        "REG\n|abc",
        "kyiwjia<C-r>\"b<Left><Esc>$.",
        "REG\naREGbabaREG|bc",
    ),
    // `".` も同じ
    ("|abc", "ixy<Left>z<Esc>$\".p", "xzyabc|z"),
    ("|abc", "ixy<Left><Esc>$\".p", "xyabcx|y"),
    (
        "REG\n|abc",
        "kyiwjia<C-r>\"b<Left><Esc>$\".p",
        "REG\naREGbabcaREG|b",
    ),
    // 回数付きの入力は、動いたら繰り返さない（何も打たずに抜けても）
    ("|abc", "3ixy<Left>z<Esc>", "x|zyabc"),
    ("|abc", "3ixy<Left><Esc>", "|xyabc"),
    // 動けなかった矢印（テキストの先頭の `<Left>`）は動いたことにしない
    ("|abc", "3i<Left>z<Esc>", "zz|zabc"),
];

#[test]
fn moving_in_insert_mode_cuts_the_repeat_like_neovim() {
    for (before, keys, after) in CASES {
        let mut vim = Harness::new(before);
        vim.keys(keys);
        assert_eq!(vim.marked(), *after, "{keys:?} on {before:?}");
        assert_eq!(vim.mode(), ModeKind::Normal, "{keys:?} on {before:?}");
    }
}

/// 知らせは Insert モードのときだけ受ける（ほかのモードでは何もしない）
#[test]
fn the_notice_outside_insert_mode_changes_nothing() {
    let mut vim = Harness::new("|abc");
    vim.keys("ix<Esc>");
    vim.handle(crate::vim::Event::InsertCursorMoved { from: 2 });
    vim.keys("$.");
    assert_eq!(vim.marked(), "xab|xc");
}

/// Insert モードの中で動いてから打ったものを `u` で戻すと、カーソルは **`i` を打った所**へ戻る
/// （変更のコマンドを打ち始めた所。動いた先ではない）。
/// 期待値は Neovim 0.13 で確かめた（`feedkeys(…, "tx")`。`:normal!` で丸ごと流すと段が 1 つになって違う答えが出る）
#[test]
fn undo_after_moving_in_insert_mode_goes_back_to_where_the_insert_started() {
    // （前のテキスト, キー, あとのテキスト）。`<Esc>` までの行は、打ったものがどこに入ったかを押さえるため
    let cases: &[(&str, &str, &str)] = &[
        ("a|bc\ndef\nghi", "i<Down>b<Esc>", "abc\nd|bef\nghi"),
        ("a|bc\ndef\nghi", "i<Down>b<Esc>u", "a|bc\ndef\nghi"),
        ("a|bc\ndef\nghi", "i<C-o>lb<Esc>", "ab|bc\ndef\nghi"),
        ("a|bc\ndef\nghi", "i<C-o>lb<Esc>u", "a|bc\ndef\nghi"),
        ("a|bc\ndef\nghi", "i<Left>b<Esc>u", "a|bc\ndef\nghi"),
    ];
    for (before, keys, after) in cases {
        let mut vim = Harness::new(before);
        vim.keys(keys);
        assert_eq!(vim.marked(), *after, "{keys:?} on {before:?}");
    }
}

/// Insert モードで上下の矢印を続けて押すと、保ちたい列を覚える（短い行で列が縮んでも、長い行に戻れば元の列）。
/// ほかのキーを押したら忘れる。期待値は Neovim 0.13 で確かめた（GUI のエディタコンポーネントも覚える）
#[test]
fn up_and_down_in_insert_mode_keep_the_wanted_column() {
    for (before, keys, after) in [
        (
            "abcdef\nx\nabcde|f",
            "a<Up><Up>Z<Esc>",
            "abcdef|Z\nx\nabcdef",
        ),
        (
            "abcdef\nx\nab|cdef",
            "i<Up><Up>Z<Esc>",
            "ab|Zcdef\nx\nabcdef",
        ),
        (
            "ab|cdef\nx\nabcdef",
            "i<Down><Down>Z<Esc>",
            "abcdef\nx\nab|Zcdef",
        ),
        // 左右で動いたら、そこの列から数え直す
        (
            "abcdef\nx\nab|cdef",
            "i<Up><Left><Up>Z<Esc>",
            "|Zabcdef\nx\nabcdef",
        ),
    ] {
        let mut vim = Harness::new(before);
        vim.keys(keys);
        assert_eq!(vim.marked(), after, "{keys:?} on {before:?}");
    }
}

/// 最後の行で動けなかった下の矢印も、保ちたい列を忘れない（Neovim の `curswant` も残る）
#[test]
fn down_that_cannot_move_keeps_the_wanted_column() {
    let mut vim = Harness::new("abcd|ef\nab\n");
    vim.keys("i<Down><Down><Up>Z<Esc>");
    assert_eq!(vim.marked(), "abcd|Zef\nab\n");
}
