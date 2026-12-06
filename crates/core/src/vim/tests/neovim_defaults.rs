//! Neovim の既定の割り当てで、Vim にないもの（`Q`・Visual の `@` `Q`・`]<Space>` `[<Space>`）。
//! 期待値は Neovim 0.12（`nvim --clean`。`autoindent` `shiftwidth=4` `expandtab`）で打って確かめた。

use super::Harness;
use crate::vim::ModeKind;

/// （前のテキスト, キー, あとのテキスト, あとのモード）。カーソルは `|`
const CASES: &[(&str, &str, &str, ModeKind)] = &[
    // `Q`: 最後に記録したマクロを回数分だけ再生する。`@@` はそれを繰り返す。記録したことがなければ何もしない
    (
        "|a,b\nc,d\ne,f\ng,h",
        "qa0f,r;jqQ",
        "a;b\nc;d\ne|,f\ng,h",
        ModeKind::Normal,
    ),
    (
        "|a,b\nc,d\ne,f\ng,h",
        "qa0f,r;jq2Q",
        "a;b\nc;d\ne;f\ng|,h",
        ModeKind::Normal,
    ),
    (
        "|a,b\nc,d\ne,f\ng,h",
        "qa0f,r;jq9Q",
        "a;b\nc;d\ne;f\ng|;h",
        ModeKind::Normal,
    ),
    ("|a,b\nc,d", "Q", "|a,b\nc,d", ModeKind::Normal),
    (
        "|a,b\nc,d\ne,f\ng,h",
        "qaxqqbjq@aQ",
        ",b\n,d\n|e,f\ng,h",
        ModeKind::Normal,
    ),
    (
        "|a,b\nc,d\ne,f\ng,h",
        "qaxqqbjqQ@@",
        ",b\nc,d\ne,f\n|g,h",
        ModeKind::Normal,
    ),
    // Visual Line の `Q` `@a`: 選んだ行ごとに、行頭から 1 回ずつ（回数は使わない）
    (
        "|foo\nbar\nbaz\nqux",
        "qaA!<Esc>qjVjQ",
        "foo!\nbar!\nbaz|!\nqux",
        ModeKind::Normal,
    ),
    (
        "|foo\nbar\nbaz\nqux",
        "qaA!<Esc>qjVj2Q",
        "foo!\nbar!\nbaz|!\nqux",
        ModeKind::Normal,
    ),
    (
        "|foo\nbar\nbaz\nqux",
        "qaI- <Esc>qjVj@a",
        "- foo\n- bar\n-| baz\nqux",
        ModeKind::Normal,
    ),
    (
        "|foo\nbar\nbaz\nqux",
        "qaA!<Esc>qGVkQ",
        "foo!\nbar\nbaz!\nqux|!",
        ModeKind::Normal,
    ),
    (
        "|foo\nbar\nbaz\nqux",
        "qaxqVjj@@",
        "oo\nbar\n|baz\nqux",
        ModeKind::Normal,
    ),
    // `.` はマクロの中の最後の変更を繰り返す
    (
        "|foo\nbar\nbaz\nqux",
        "qaA!<Esc>qjVjQgg.",
        "foo!|!\nbar!\nbaz!\nqux",
        ModeKind::Normal,
    ),
    // ある行で失敗しても（`f ` が見つからない）、次の行へ進む
    (
        "|ab c\nde f\ngh i",
        "qaf x<Esc>qggVjj@a",
        "abc\ndef\ngh|i",
        ModeKind::Normal,
    ),
    // 行は始めたときの番号で数え、テキストより後ろの番号は最後の行
    ("|a\nbo\nco\nd", "qaddqVjjQ", "|", ModeKind::Normal),
    ("|a\nbo\nco\nd", "qajddqggVjQ", "a\n|d", ModeKind::Normal),
    (
        "|foo\nbar\nbaz\nqux",
        "qayypqjVjQ",
        "foo\nfoo\nbar\nbar\n|bar\nbaz\nqux",
        ModeKind::Normal,
    ),
    (
        "|a\nbo\nco\nd",
        "qakqjjVjQ",
        "a\nbo\n|co\nd",
        ModeKind::Normal,
    ),
    (
        "|a\nbo\nco\nd",
        "qaiX<Esc>qVj@a",
        "XXa\n|Xbo\nco\nd",
        ModeKind::Normal,
    ),
    (
        "|a\nbo\nco\nd",
        "qa:s/o/0/<CR>qjVj@a",
        "a\nb0\n|c0\nd",
        ModeKind::Normal,
    ),
    // マクロがないなら、最後の行の頭へ動くだけ
    (
        "|foo\nbar\nbaz\nqux",
        "Vj@b",
        "foo\n|bar\nbaz\nqux",
        ModeKind::Normal,
    ),
    (
        "|foo\nbar\nbaz\nqux",
        "lVjQ",
        "foo\n|bar\nbaz\nqux",
        ModeKind::Normal,
    ),
    // Visual モードで終わるマクロ: 次の行の前に抜け、最後の行のあとは Visual モードのまま
    (
        "|foo\nbar\nbaz\nqux",
        "qavlqjVj@ad",
        "foo\nbar\n|z\nqux",
        ModeKind::Normal,
    ),
    // 文字・矩形の Visual では、Visual モードのまま回数分だけ再生する
    (
        "|foo\nbar\nbaz\nqux",
        "qajq0vjQd",
        "foo\n|ux",
        ModeKind::Normal,
    ),
    (
        "|foo\nbar\nbaz\nqux",
        "qavlqjVj@a<Esc>",
        "foo\nbar\nb|az\nqux",
        ModeKind::Normal,
    ),
    (
        "|foo\nbar\nbaz\nqux",
        "qaxq0vj@a",
        "|ar\nbaz\nqux",
        ModeKind::Normal,
    ),
    (
        "|ab c\nde f\ngh i",
        "qalq0vj2Qd",
        "|f\ngh i",
        ModeKind::Normal,
    ),
];

/// `]<Space>` `[<Space>`（キーでは空白）:（前のテキスト, キー, あとのテキスト）。どれも Normal モードで終わる
const BLANK_LINES: &[(&str, &str, &str)] = &[
    // 下・上に空の行を回数分足す。カーソルは同じ文字に残り、`.` で繰り返す（回数も）
    ("ab\nc|de\nfg", "] ", "ab\nc|de\n\nfg"),
    ("ab\nc|de\nfg", "[ ", "ab\n\nc|de\nfg"),
    ("ab\nc|de\nfg", "3] ", "ab\nc|de\n\n\n\nfg"),
    ("ab\nc|de\nfg", "2[ ", "ab\n\n\nc|de\nfg"),
    ("ab\nc|de\nfg", "] .", "ab\nc|de\n\n\nfg"),
    ("ab\nc|de\nfg", "] 3.", "ab\nc|de\n\n\n\n\nfg"),
    ("ab\nc|de\nfg", "2] .", "ab\nc|de\n\n\n\n\nfg"),
    ("ab\nc|de\nfg", "x] .", "ab\nc|e\n\n\nfg"),
    ("ab\nc|de\nfg", "] j.", "ab\ncde\n|\n\nfg"),
    ("ab\n|\ncd", "] ", "ab\n|\n\ncd"),
    ("ab\n|\ncd", "2[ ", "ab\n\n\n|\ncd"),
    ("a|b", "3] ", "a|b\n\n\n"),
    // 上下に動くときの列は、今の列から決め直す
    ("abcde|fg\nab", "j] k", "a|bcdefg\nab\n"),
    ("abcde|fg\nab", "j[ kk", "a|bcdefg\n\nab"),
    // Normal だけ（Visual・オペレータのあとでは、打ちかけのキーごと捨てる）
    ("a|b\ncd", "v] d", "|a\ncd"),
    ("a|b\ncd", "d] ", "a|b\ncd"),
];

#[test]
fn behaves_like_neovim() {
    for (before, keys, after, mode) in CASES {
        let mut vim = Harness::new(before);
        vim.keys(keys);
        assert_eq!(vim.marked(), *after, "{keys:?} on {before:?}");
        assert_eq!(vim.mode(), *mode, "{keys:?} on {before:?}");
    }
    for (before, keys, after) in BLANK_LINES {
        let mut vim = Harness::new(before);
        vim.keys(keys);
        assert_eq!(vim.marked(), *after, "{keys:?} on {before:?}");
        assert_eq!(vim.mode(), ModeKind::Normal, "{keys:?} on {before:?}");
    }
}

/// 足した空の行は、元に戻す 1 回で全部消える
#[test]
fn one_undo_takes_back_the_blank_lines() {
    let mut vim = Harness::new("ab\nc|de\nfg");
    vim.keys("3[ u");
    assert_eq!(vim.marked().replace('|', ""), "ab\ncde\nfg");
}

/// Visual Line で再生した変更は、元に戻す 1 回で全部戻る
#[test]
fn one_undo_takes_back_the_whole_visual_line_playback() {
    let mut vim = Harness::new("|foo\nbar\nbaz\nqux");
    vim.keys("qaA!<Esc>qjVjQ");
    assert_eq!(vim.marked(), "foo!\nbar!\nbaz|!\nqux");
    vim.keys("u");
    assert_eq!(vim.marked().replace('|', ""), "foo!\nbar\nbaz\nqux");
}
