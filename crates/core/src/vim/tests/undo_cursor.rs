//! 元に戻す（`u`）・やり直す（`Ctrl-R`）のあとのカーソル。段が覚えるのは、変更のコマンドを打ち始めたときのカーソル
//! （Neovim の `uh_cursor`。Visual モード・Insert モード・`:`・マクロ・`.` も、それを始めたキーの前。コマンドの中で
//! 先にテキストを変えていれば、段の最初の変更のときのカーソル）。`u` はそこへ、行も列もそのまま戻す。`Ctrl-R` は、
//! それとやり直した変更の行から、Neovim の `u_undoredo` と同じきまりで置く。期待値はすべて Neovim 0.13.0
//! （`nvim --clean --headless`。`autoindent` `shiftwidth=4` `expandtab`。`gc` は `commentstring=// %s`）で確かめた。
//!
//! `marked` の `|` はカーソル。

use super::Harness;
use crate::text::TextSource as _;
use crate::text::history::CursorAfter;
use crate::vim::Settings;

/// 確かめるテキスト（2 行目の `1` が多くの例の始めのカーソル）
const TEXT: &str = "abc def ghi\n    qux 12 quux\n  end of the line\nxy\nlast one\n";

/// 行と列（0 始まり。列はバイト）
type Position = (usize, usize);

/// [`TEXT`] の `(行, 列)` にカーソルを置いた Harness
fn harness_at((line, column): Position) -> Harness {
    let start = TEXT
        .split_inclusive('\n')
        .take(line)
        .map(str::len)
        .sum::<usize>()
        + column;
    let mut marked = TEXT.to_string();
    marked.insert(start, '|');
    Harness::new(&marked)
}

/// カーソルの `(行, 列)`
fn position(vim: &Harness) -> Position {
    let before = &vim.text().whole()[..vim.selection().start];
    let line_start = before.rfind('\n').map_or(0, |newline| newline + 1);
    (before.matches('\n').count(), before.len() - line_start)
}

/// `(始めのカーソル, キー, u のあと, Ctrl-R のあと)` を順に確かめる。キーは 1 段の変更で、`u` で [`TEXT`] に、
/// `Ctrl-R` でキーのあとのテキストに戻ることも確かめる（違ったものを全部並べる）
fn check(cases: &[(Position, &str, Position, Position)]) {
    let mut failures = Vec::new();
    for &(start, keys, undone, redone) in cases {
        let mut edited = harness_at(start);
        edited.keys(keys);
        let mut vim = harness_at(start);
        vim.keys(keys);
        vim.keys("u");
        let after_undo = (vim.text().whole() == TEXT).then(|| position(&vim));
        vim.keys("<C-r>");
        let after_redo = (vim.text().whole() == edited.text().whole()).then(|| position(&vim));
        if (after_undo, after_redo) != (Some(undone), Some(redone)) {
            failures.push(format!(
                "{keys:?}（{start:?} から）: 期待 {undone:?} {redone:?}、実際 {after_undo:?} {after_redo:?}"
            ));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// `(テキスト, キー, 結果)` を順に確かめる（違ったものを全部並べる）
fn check_marked(cases: &[(&str, &str, &str)]) {
    check_marked_with(cases, &Settings::default());
}

/// [`check_marked`] を、行のコメントの記号を `//` にして（`gc`）
fn check_commented(cases: &[(&str, &str, &str)]) {
    let settings = Settings {
        line_comment: Some("//".to_string()),
        ..Settings::default()
    };
    check_marked_with(cases, &settings);
}

/// [`check_marked`] を設定 `settings` で
fn check_marked_with(cases: &[(&str, &str, &str)], settings: &Settings) {
    let mut failures = Vec::new();
    for &(text, keys, expected) in cases {
        let mut vim = Harness::with_settings(text, settings.clone());
        vim.keys(keys);
        if vim.marked() != expected {
            failures.push(format!(
                "{keys:?}\n  期待 {expected:?}\n  実際 {:?}",
                vim.marked()
            ));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// その場の編集は、打つ前のカーソル（やり直すときは、変わった行に丸める）。`$x` `w~` は、動いたあとに打った `x` `~`
/// の所（動くキーは別のコマンド）
#[test]
fn in_place_edits_land_on_the_cursor_before_them() {
    check(&[
        ((1, 8), "x", (1, 8), (1, 8)),
        ((1, 8), "3x", (1, 8), (1, 8)),
        ((1, 8), "$x", (1, 14), (1, 13)),
        ((1, 8), "r9", (1, 8), (1, 8)),
        ((1, 8), "w~", (1, 11), (1, 11)),
        ((1, 8), "J", (1, 8), (1, 8)),
        ((1, 8), "gJ", (1, 8), (1, 8)),
        ((1, 8), "<C-a>", (1, 8), (1, 8)),
        ((1, 8), "<C-x>", (1, 8), (1, 8)),
        ((1, 8), "yiwp", (1, 8), (1, 8)),
        ((1, 8), "yiwP", (1, 8), (1, 8)),
        ((1, 8), "yiwgp", (1, 8), (1, 8)),
        ((1, 8), "yyp", (1, 8), (1, 8)),
        ((1, 8), "yyP", (1, 8), (1, 8)),
        ((1, 8), "Oabc<Esc>", (1, 8), (1, 6)),
        ((1, 8), "oabc<Esc>", (1, 8), (1, 8)),
    ]);
}

/// オペレータ + モーション・テキストオブジェクトは、元に戻すとオペレータを打つ前のカーソル（範囲の頭ではない）。
/// やり直すと、変わった行がそのカーソルの行（の上下 1 行）ならその列、外れていれば変わった最初の行
#[test]
fn operators_land_on_the_cursor_where_they_were_typed() {
    check(&[
        ((1, 8), "dw", (1, 8), (1, 8)),
        ((1, 9), "db", (1, 9), (1, 9)),
        ((1, 9), "diw", (1, 9), (1, 9)),
        ((1, 9), "daw", (1, 9), (1, 9)),
        ((1, 8), "d0", (1, 8), (1, 6)),
        ((1, 8), "d$", (1, 8), (1, 7)),
        ((1, 8), "dfu", (1, 8), (1, 8)),
        ((1, 8), "dFq", (1, 8), (1, 8)),
        ((2, 9), "dk", (2, 9), (1, 1)),
        ((4, 5), "dk", (4, 5), (2, 5)),
        ((2, 9), "dgg", (2, 9), (0, 1)),
        ((1, 8), "dG", (1, 8), (0, 8)),
        ((1, 8), "dj", (1, 8), (1, 1)),
        ((1, 8), "cwabc<Esc>", (1, 8), (1, 8)),
        ((1, 8), "c0abc<Esc>", (1, 8), (1, 8)),
    ]);
}

/// `X` `D` `C` `s` `S` は `dh` `d$` `c$` `cl` `cc` と同じ（元に戻すと打つ前のカーソル）
#[test]
fn shorthand_operators_land_like_their_long_forms() {
    check(&[
        ((1, 8), "X", (1, 8), (1, 8)),
        ((1, 8), "D", (1, 8), (1, 7)),
        ((1, 8), "Cabc<Esc>", (1, 8), (1, 8)),
        ((1, 8), "sab<Esc>", (1, 8), (1, 8)),
        ((1, 8), "Sab<Esc>", (1, 8), (1, 5)),
    ]);
}

/// 重ねたオペレータ（`dd` `>>` `<<` `cc` `g~~` `g??` `gUU`）も、元に戻すと打つ前のカーソル（`jdd` は `dd` を打った所）
#[test]
fn doubled_operators_land_on_the_cursor_where_they_were_typed() {
    check(&[
        ((1, 8), "dd", (1, 8), (1, 8)),
        ((1, 8), "3dd", (1, 8), (1, 7)),
        ((2, 12), "jdd", (3, 1), (3, 1)),
        ((3, 1), "dd", (3, 1), (3, 1)),
        ((4, 3), "dd", (4, 3), (3, 1)),
        ((1, 8), ">>", (1, 8), (1, 8)),
        ((1, 8), "<<", (1, 8), (1, 8)),
        ((1, 8), "2>>", (1, 8), (1, 8)),
        ((1, 8), "ccabc<Esc>", (1, 8), (1, 6)),
        ((1, 8), "g~~", (1, 8), (1, 8)),
        ((1, 8), "g??", (1, 8), (1, 8)),
        ((1, 8), "gUU", (1, 8), (1, 8)),
    ]);
}

/// Visual モードの変更は、元に戻すと Visual モードに入るキー（`v` `V` `Ctrl-V`）を打つ前のカーソル（選択の頭では
/// ない。矩形の `$A` の入力も）
#[test]
fn visual_operators_land_where_the_visual_mode_started() {
    check(&[
        ((1, 8), "vld", (1, 8), (1, 8)),
        ((1, 8), "vhd", (1, 8), (1, 8)),
        ((2, 9), "vkd", (2, 9), (2, 1)),
        ((1, 8), "vjd", (1, 8), (1, 8)),
        ((1, 8), "vlc12<Esc>", (1, 8), (1, 8)),
        ((1, 8), "vU", (1, 8), (1, 8)),
        ((1, 8), "Vd", (1, 8), (1, 8)),
        ((1, 8), "Vjd", (1, 8), (1, 1)),
        ((1, 8), "VjJ", (1, 8), (1, 8)),
        ((1, 8), "Vj>", (1, 8), (1, 8)),
        ((2, 9), "Vkd", (2, 9), (1, 1)),
        ((2, 9), "<C-v>kld", (2, 9), (2, 9)),
        ((1, 8), "<C-v>jld", (1, 8), (1, 8)),
        ((1, 8), "<C-v>j$AZZ<Esc>", (1, 8), (1, 8)),
        ((1, 8), "<C-v>jIZ<Esc>", (1, 8), (1, 8)),
    ]);
}

/// Neovim が範囲の全部を保存するコマンド（`>` `<` `g~` `gu` `gU` `g?`、Visual の `r` `p` `Ctrl-A`、矩形の `>` `<`、
/// `:>` `:<` `:sort`、`gq` `gw`）は、やり直すと、頭の行が変わらなくても、範囲の中にあった変える前のカーソルへ戻す
/// （元に戻すのと同じ所）。変わった行ごとに保存する `:s` `:retab` は、変わった最初の行
#[test]
fn commands_saving_the_whole_range_redo_back_to_the_cursor_in_it() {
    let blank = "|\n\n\nab\ncd";
    let indented = "|a\nb\nc\n    d\ne";
    check_marked(&[
        (blank, "4>>u<C-r>", "|\n\n\n    ab\ncd"),
        (indented, "4<<u<C-r>", "|a\nb\nc\nd\ne"),
        (blank, ">3ju<C-r>", "|\n\n\n    ab\ncd"),
        (blank, "V3j>u<C-r>", "|\n\n\n    ab\ncd"),
        (indented, "V3j<u<C-r>", "|a\nb\nc\nd\ne"),
        (blank, ":1,4><CR>u<C-r>", "|\n\n\n    ab\ncd"),
        (indented, ":1,4<<CR>u<C-r>", "|a\nb\nc\nd\ne"),
        (blank, "<C-v>3j>u<C-r>", "|\n\n\n    ab\ncd"),
        (indented, "<C-v>3j<u<C-r>", "|a\nb\nc\nd\ne"),
        (blank, "g~3ju<C-r>", "|\n\n\nAB\ncd"),
        ("|\n\n\nAB\ncd", "gu3ju<C-r>", "|\n\n\nab\ncd"),
        (blank, "gU3ju<C-r>", "|\n\n\nAB\ncd"),
        (blank, "g?3ju<C-r>", "|\n\n\nno\ncd"),
        (blank, "4g~~u<C-r>", "|\n\n\nAB\ncd"),
        (blank, "V3j~u<C-r>", "|\n\n\nAB\ncd"),
        (blank, "V3jUu<C-r>", "|\n\n\nAB\ncd"),
        (blank, "V3jrxu<C-r>", "|\n\n\nxx\ncd"),
        (blank, "v3jrxu<C-r>", "|\n\n\nxb\ncd"),
        ("|a\nb\nc\n1\ne", "V3j<C-a>u<C-r>", "|a\nb\nc\n2\ne"),
        ("|a\nb\nc\n1\ne", "V3jg<C-a>u<C-r>", "|a\nb\nc\n2\ne"),
        ("|a\nb\nc\nd\ne", "yGV3jpu<C-r>", "|a\nb\nc\nd\ne\ne"),
        ("|a\nb\nc\nz\ny", ":1,5sort<CR>u<C-r>", "|a\nb\nc\ny\nz"),
        (
            "\n|\n\nab\ncd\nef",
            "4>>u<C-r>",
            "\n|\n\n    ab\n    cd\nef",
        ),
        ("a|bc\nb\nc\n    d\ne", "4<<u<C-r>", "a|bc\nb\nc\nd\ne"),
        // `gq` `gw` も整形する行の全部を保存する（Visual でも、覚えるカーソルは `V` を打つ前）
        ("|a\n\nb\nc", "gq3ju<C-r>", "|a\n\nb c"),
        ("|a\n\nb\nc", "gw3ju<C-r>", "|a\n\nb c"),
        ("|a\n\nb\nc", "V3jgqu<C-r>", "|a\n\nb c"),
        ("|a\nb\n    c\nd", "ggVGgqu<C-r>", "|a b c d"),
        ("|a\nb\n    c\nd", "ggVGgwu<C-r>", "|a b c d"),
        ("a\n\nb\n|c", "V3kgqu<C-r>", "a\n\n|b c"),
        ("a\n\nb\n|c", "gq<C-v>3ku<C-r>", "a\n\n|b c"),
        // 変わった行ごとに保存するもの
        ("|a\nb\nc\nd\ne", ":1,4s/d/x/<CR>u<C-r>", "a\nb\nc\n|x\ne"),
        (
            "|a\nb\nc\n\td\ne",
            ":1,4retab!<CR>u<C-r>",
            "a\nb\nc\n|    d\ne",
        ),
    ]);
}

/// Insert・置換モードは、入るキー（`i` `a` `A` `I` `R` `o`）を打つ前のカーソル（打ち始めた所ではない。打った
/// `Ctrl-W` が最初の変更でも）
#[test]
fn typing_lands_where_the_insert_command_was_typed() {
    check(&[
        ((1, 8), "iabc<Esc>", (1, 8), (1, 8)),
        ((1, 8), "aabc<Esc>", (1, 8), (1, 8)),
        ((1, 8), "Aabc<Esc>", (1, 8), (1, 8)),
        ((1, 8), "Iabc<Esc>", (1, 8), (1, 8)),
        ((1, 8), "i<BS><Esc>", (1, 8), (1, 8)),
        ((1, 8), "a<C-w><Esc>", (1, 8), (1, 8)),
        ((1, 8), "Rabc<Esc>", (1, 8), (1, 8)),
        ((1, 8), "3ia<Esc>", (1, 8), (1, 8)),
        ((1, 8), "2oab<Esc>", (1, 8), (1, 8)),
        ((1, 8), "ia<CR>b<Esc>", (1, 8), (1, 8)),
    ]);
}

/// Ex は、元に戻すと `:` を打つ前のカーソル（範囲の最初の行・最初に置き換えた行ではない）。やり直すと、変わった
/// 行から外れていれば変わった最初の行
#[test]
fn ex_commands_land_where_the_colon_was_typed() {
    check(&[
        ((1, 8), ":d<CR>", (1, 8), (1, 8)),
        ((0, 3), ":3d<CR>", (0, 3), (2, 1)),
        ((3, 1), ":1,2d<CR>", (3, 1), (0, 1)),
        ((1, 8), ":><CR>", (1, 8), (1, 8)),
        ((1, 8), ":s/u/U/<CR>", (1, 8), (1, 8)),
        ((1, 8), ":%s/e/E/<CR>", (1, 8), (1, 8)),
        ((0, 3), ":%s/u/U/g<CR>", (0, 3), (0, 3)),
        ((0, 3), ":2t3<CR>", (0, 3), (3, 3)),
        ((0, 3), ":2m3<CR>", (0, 3), (0, 3)),
        ((1, 8), ":g/e/d<CR>", (1, 8), (1, 1)),
    ]);
}

/// `.` とマクロは 1 段で、`.` `@` を打つ前のカーソル（中の最初の変更の所ではない）。`".p` は貼る前のカーソル
#[test]
fn repeats_and_macros_land_where_they_were_typed() {
    check_marked(&[
        (
            "abc def ghi\n    qux |12 quux\n  end of the line\nxy\nlast one\n",
            "Ax<Esc>0.u",
            "abc def ghi\n|    qux 12 quuxx\n  end of the line\nxy\nlast one\n",
        ),
        (
            "abc def ghi\n    qux |12 quux\n  end of the line\nxy\nlast one\n",
            "Ax<Esc>0.u<C-r>",
            "abc def ghi\n|    qux 12 quuxxx\n  end of the line\nxy\nlast one\n",
        ),
        (
            "abc def ghi\n    qux |12 quux\n  end of the line\nxy\nlast one\n",
            "qqA!<Esc>q0@qu",
            "abc def ghi\n|    qux 12 quux!\n  end of the line\nxy\nlast one\n",
        ),
        (
            "abc def ghi\n    qux |12 quux\n  end of the line\nxy\nlast one\n",
            "qqA!<Esc>q0@qu<C-r>",
            "abc def ghi\n|    qux 12 quux!!\n  end of the line\nxy\nlast one\n",
        ),
        (
            "abc def ghi\n    qux |12 quux\n  end of the line\nxy\nlast one\n",
            "ixy<Esc>j\".pu",
            "abc def ghi\n    qux xy12 quux\n  end of |the line\nxy\nlast one\n",
        ),
        (
            "abc def ghi\n    qux |12 quux\n  end of the line\nxy\nlast one\n",
            "ixy<Esc>j\".pu<C-r>",
            "abc def ghi\n    qux xy12 quux\n  end of |txyhe line\nxy\nlast one\n",
        ),
        (
            "abc def ghi\n    qux |12 quux\n  end of the line\nxy\nlast one\n",
            "x2j.u",
            "abc def ghi\n    qux 2 quux\n  end of the line\nx|y\nlast one\n",
        ),
        (
            "abc def ghi\n    qux |12 quux\n  end of the line\nxy\nlast one\n",
            "x2j.u<C-r>",
            "abc def ghi\n    qux 2 quux\n  end of the line\n|x\nlast one\n",
        ),
        (
            "abc def ghi\n    qux |12 quux\n  end of the line\nxy\nlast one\n",
            "qadwq@au",
            "abc def ghi\n    qux |quux\n  end of the line\nxy\nlast one\n",
        ),
        (
            "abc def ghi\n    qux |12 quux\n  end of the line\nxy\nlast one\n",
            "qadwq@au<C-r>",
            "abc def ghi\n    qux| \n  end of the line\nxy\nlast one\n",
        ),
        (
            "abc def ghi\n    qux 12 quux\n  end of the line\nxy\nlas|t one\n",
            "qaxkxq@au",
            "abc def ghi\n    qux 12 quux\n  end of the line\n|x\nlas one\n",
        ),
        (
            "abc def ghi\n    qux 12 quux\n  end of the line\nxy\nlas|t one\n",
            "qaxkxq@au<C-r>",
            "abc def ghi\n    qux 12 quux\n end of the line\n|\nlas one\n",
        ),
        (
            "abc def ghi\n    qux 12 quux\n  end of the line\nxy\nlas|t one\n",
            "qaxkkxq@au",
            "abc def ghi\n    qux 12 quux\n  e|d of the line\nxy\nlas one\n",
        ),
        (
            "abc def ghi\n    qux 12 quux\n  end of the line\nxy\nlas|t one\n",
            "qaxkkxq@au<C-r>",
            "abcdef ghi\n    qux 12 quux\n  e| of the line\nxy\nlas one\n",
        ),
    ]);
}

/// 回数付きの `u` は 1 段ずつ戻す（最後に戻した段のきまりで置く）
#[test]
fn counted_undo_rewinds_one_step_at_a_time() {
    check_marked(&[
        (
            "abc def ghi\n    qux |12 quux\n  end of the line\nxy\nlast one\n",
            "xjxkx2u",
            "abc def ghi\n    qux 2 quux\n  end of| the line\nxy\nlast one\n",
        ),
        (
            "abc def ghi\n    qux |12 quux\n  end of the line\nxy\nlast one\n",
            "xjxkx3u",
            "abc def ghi\n    qux |12 quux\n  end of the line\nxy\nlast one\n",
        ),
        (
            "abc def ghi\n    qux |12 quux\n  end of the line\nxy\nlast one\n",
            "ddjjx2u",
            "abc def ghi\n    qux |12 quux\n  end of the line\nxy\nlast one\n",
        ),
        (
            "abc def ghi\n    qux |12 quux\n  end of the line\nxy\nlast one\n",
            "ddjjx2u<C-r>",
            "abc def ghi\n  end of| the line\nxy\nlast one\n",
        ),
    ]);
}

/// 変わった行に置いたら、その行の `u` を打ったときの保ちたい列。置いたあとの保ちたい列は置いた列
#[test]
fn the_landing_column_is_kept_for_vertical_moves() {
    check_marked(&[
        (
            "abc def ghi\n    qux |12 quux\n  end of the line\nxy\nlast one\n",
            "x$uj",
            "abc def ghi\n    qux 12 quux\n  end of| the line\nxy\nlast one\n",
        ),
        (
            "abc def ghi\n    qux |12 quux\n  end of the line\nxy\nlast one\n",
            "xG$u",
            "abc def ghi\n    qux |12 quux\n  end of the line\nxy\nlast one\n",
        ),
        (
            "abc def ghi\n    qux |12 quux\n  end of the line\nxy\nlast one\n",
            "xG$uj",
            "abc def ghi\n    qux 12 quux\n  end of| the line\nxy\nlast one\n",
        ),
        (
            "abc def ghi\n    qux 12 quu|x\n  end of the line\nxy\nlast one\n",
            "xu<C-r>",
            "abc def ghi\n    qux 12 qu|u\n  end of the line\nxy\nlast one\n",
        ),
        (
            "abc def ghi\n    qux 12 quu|x\n  end of the line\nxy\nlast one\n",
            "xu<C-r>k",
            "abc def gh|i\n    qux 12 quu\n  end of the line\nxy\nlast one\n",
        ),
        (
            "abc def ghi\n    qux |12 quux\n  end of the line\nxy\nlast one\n",
            "3ddu<C-r>",
            "abc def ghi\nlast on|e\n",
        ),
        (
            "abc def ghi\n    qux |12 quux\n  end of the line\nxy\nlast one\n",
            "3ddu<C-r>k",
            "abc def| ghi\nlast one\n",
        ),
        (
            "abc def ghi\n    qux 12 quux\n  end of the line\nx|y\nlast one\n",
            "3ddu<C-r>",
            "abc def ghi\n    qux 12 quux\n | end of the line\n",
        ),
        (
            "abc def ghi\n    qux 12 quux\n  end| of the line\nxy\nlast one\n",
            "gqipu",
            "abc def ghi\n    qux 12 quux\n  end| of the line\nxy\nlast one\n",
        ),
        (
            "abc def ghi\n    qux 12 quux\n  end| of the line\nxy\nlast one\n",
            "gqipu<C-r>",
            "abc d|ef ghi qux 12 quux end of the line xy last one\n",
        ),
        (
            "abc def ghi\n    qux 12 quux\n  end| of the line\nxy\nlast one\n",
            "gqipuj",
            "abc def ghi\n    qux 12 quux\n  end of the line\nx|y\nlast one\n",
        ),
    ]);
}

/// Insert モードの中で `Ctrl-O` で切れた段（`Ctrl-O` のコマンドの変更も 1 段）は、それぞれの最初の変更の所
#[test]
fn steps_cut_in_insert_mode_land_on_their_own_first_change() {
    check_marked(&[
        (
            "abc def ghi\n    qux |12 quux\n  end of the line\nxy\nlast one\n",
            "ia<C-o>lb<Esc>u",
            "abc def ghi\n    qux a1|2 quux\n  end of the line\nxy\nlast one\n",
        ),
        (
            "abc def ghi\n    qux |12 quux\n  end of the line\nxy\nlast one\n",
            "ia<C-o>lb<Esc>u<C-r>",
            "abc def ghi\n    qux a1|b2 quux\n  end of the line\nxy\nlast one\n",
        ),
        (
            "abc def ghi\n    qux |12 quux\n  end of the line\nxy\nlast one\n",
            "ia<C-o>0b<Esc>u",
            "abc def ghi\n|    qux a12 quux\n  end of the line\nxy\nlast one\n",
        ),
        (
            "abc def ghi\n    qux |12 quux\n  end of the line\nxy\nlast one\n",
            "ia<C-o>0b<Esc>u<C-r>",
            "abc def ghi\n|b    qux a12 quux\n  end of the line\nxy\nlast one\n",
        ),
        (
            "abc def ghi\n    qux |12 quux\n  end of the line\nxy\nlast one\n",
            "ia<C-o>xb<Esc>u",
            "abc def ghi\n    qux a|2 quux\n  end of the line\nxy\nlast one\n",
        ),
        (
            "abc def ghi\n    qux |12 quux\n  end of the line\nxy\nlast one\n",
            "ia<C-o>xb<Esc>uu",
            "abc def ghi\n    qux a|12 quux\n  end of the line\nxy\nlast one\n",
        ),
        (
            "abc def ghi\n    qux |12 quux\n  end of the line\nxy\nlast one\n",
            "ia<C-o>xb<Esc>uu<C-r>",
            "abc def ghi\n    qux a|2 quux\n  end of the line\nxy\nlast one\n",
        ),
    ]);
}

/// Insert モードで打ったあとの `Ctrl-O` のコマンドは、打ち始めのカーソルを使えない（もう変えた）ので、段の最初の
/// 変更のときのカーソル: Neovim がそのコマンドで当てる前に動かす所（オペレータは範囲の頭、行単位の `c` で 2 行以上
/// なら 2 行目の同じバイトの列、Visual は選択の頭、矩形は左上の角）
#[test]
fn ctrl_o_commands_after_typing_land_where_the_command_starts_changing() {
    check_marked(&[
        (
            "abc def ghi\n    qux |12 quux\n  end of the line\nxy\nlast one\n",
            "aZ<C-o>db<Esc>u",
            "abc def ghi\n    qux |1Z2 quux\n  end of the line\nxy\nlast one\n",
        ),
        (
            "abc def ghi\n    qux |12 quux\n  end of the line\nxy\nlast one\n",
            "aZ<C-o>d0<Esc>u",
            "abc def ghi\n|    qux 1Z2 quux\n  end of the line\nxy\nlast one\n",
        ),
        (
            "abc def ghi\n    qux |12 quux\n  end of the line\nxy\nlast one\n",
            "aZ<C-o>dFq<Esc>u",
            "abc def ghi\n    |qux 1Z2 quux\n  end of the line\nxy\nlast one\n",
        ),
        (
            "abc def ghi\n    qux |12 quux\n  end of the line\nxy\nlast one\n",
            "aZ<C-o>dk<Esc>u",
            "abc def gh|i\n    qux 1Z2 quux\n  end of the line\nxy\nlast one\n",
        ),
        (
            "abc def ghi\n    qux |12 quux\n  end of the line\nxy\nlast one\n",
            "aZ<C-o>gUU<Esc>u",
            "abc def ghi\n    |qux 1Z2 quux\n  end of the line\nxy\nlast one\n",
        ),
        (
            "abc def ghi\n    qux |12 quux\n  end of the line\nxy\nlast one\n",
            "aZ<C-o>2ccY<Esc>u",
            "abc def ghi\n    qux 1Z2 quux\n  end of t|he line\nxy\nlast one\n",
        ),
        (
            "abc def ghi\n    qux |12 quux\n  end of the line\nxy\nlast one\n",
            "aZ<C-o>2ccY<Esc>u<C-r>",
            "abc def ghi\n    Y\nx|y\nlast one\n",
        ),
        (
            "abc def ghi\n    qux |12 quux\n  end of the line\nxy\nlast one\n",
            "aZ<C-o>cjY<Esc>u",
            "abc def ghi\n    qux 1Z2 quux\n  end of t|he line\nxy\nlast one\n",
        ),
        (
            "abc def ghi\n    qux |12 quux\n  end of the line\nxy\nlast one\n",
            "aZ<C-o>VjcY<Esc>u",
            "abc def ghi\n    qux 1Z2 quux\n|  end of the line\nxy\nlast one\n",
        ),
        (
            "abc def ghi\n    qux |12 quux\n  end of the line\nxy\nlast one\n",
            "aZ<C-o>vhd<Esc>u",
            "abc def ghi\n    qux 1|Z2 quux\n  end of the line\nxy\nlast one\n",
        ),
        (
            "abc def ghi\n    qux |12 quux\n  end of the line\nxy\nlast one\n",
            "aZ<C-o>vkd<Esc>u",
            "abc def gh|i\n    qux 1Z2 quux\n  end of the line\nxy\nlast one\n",
        ),
        (
            "abc def ghi\n    qux |12 quux\n  end of the line\nxy\nlast one\n",
            "aZ<C-o>Vjd<Esc>u",
            "abc def ghi\n|    qux 1Z2 quux\n  end of the line\nxy\nlast one\n",
        ),
        (
            "abc def ghi\n    qux |12 quux\n  end of the line\nxy\nlast one\n",
            "aZ<C-o>g~<C-v>k<Esc>u",
            "abc def gh|i\n    qux 1Z2 quux\n  end of the line\nxy\nlast one\n",
        ),
        (
            "abc def ghi\n    qux |12 quux\n  end of the line\nxy\nlast one\n",
            "aZ<C-o>d<C-v>k<Esc>u",
            "abc def gh|i\n    qux 1Z2 quux\n  end of the line\nxy\nlast one\n",
        ),
        (
            "日本語|x\nabcdefghijk",
            "aZ<C-o>2ccY<Esc>u",
            "日本語xZ\nabcdefghij|k",
        ),
        (
            "日本語|x\nabcdefghijk",
            "aZ<C-o>cjY<Esc>u",
            "日本語xZ\nabcdefghij|k",
        ),
    ]);
}

/// Insert モードで打ったあとの `Ctrl-O` の Ex コマンドも同じ（`:s` は最初に置き換えた行の行頭、`:d` `:g/x/d` は
/// 最初に消した行）
#[test]
fn ctrl_o_ex_commands_after_typing_land_on_the_first_line_they_change() {
    check_marked(&[
        (
            "abc def ghi\n    qux |12 quux\n  end of the line\nxy\nlast one\n",
            "aZ<C-o>:s/u/U/<CR><Esc>u",
            "abc def ghi\n|    qux 1Z2 quux\n  end of the line\nxy\nlast one\n",
        ),
        (
            "abc def ghi\n    qux |12 quux\n  end of the line\nxy\nlast one\n",
            "aZ<C-o>:2,3d<CR><Esc>u",
            "abc def ghi\n    qux 1Z|2 quux\n  end of the line\nxy\nlast one\n",
        ),
        (
            "abc def ghi\n    qux |12 quux\n  end of the line\nxy\nlast one\n",
            "aZ<C-o>:3d<CR><Esc>u",
            "abc def ghi\n    qux 1Z2 quux\n  end of t|he line\nxy\nlast one\n",
        ),
        (
            "abc def ghi\n    qux |12 quux\n  end of the line\nxy\nlast one\n",
            "aZ<C-o>:g/e/d<CR><Esc>u",
            "abc def gh|i\n    qux 1Z2 quux\n  end of the line\nxy\nlast one\n",
        ),
    ]);
}

/// Insert・置換モードで打った `Ctrl-W` `Ctrl-U` は、消す分から新しい段（Neovim の既定の割り当ての `<C-G>u<C-W>`）
#[test]
fn erasing_words_while_typing_starts_a_new_step() {
    check_marked(&[
        (
            "abc def ghi\n    qux |12 quux\n  end of the line\nxy\nlast one\n",
            "iab<C-w>cd<Esc>u",
            "abc def ghi\n    qux ab|12 quux\n  end of the line\nxy\nlast one\n",
        ),
        (
            "abc def ghi\n    qux |12 quux\n  end of the line\nxy\nlast one\n",
            "iab<C-w>cd<Esc>uu",
            "abc def ghi\n    qux |12 quux\n  end of the line\nxy\nlast one\n",
        ),
        (
            "abc def ghi\n    qux |12 quux\n  end of the line\nxy\nlast one\n",
            "ixy<C-w><C-w>z<Esc>u",
            "abc def ghi\n    qux |12 quux\n  end of the line\nxy\nlast one\n",
        ),
        (
            "abc def ghi\n    qux |12 quux\n  end of the line\nxy\nlast one\n",
            "ixy<C-w><C-w>z<Esc>uu",
            "abc def ghi\n    qux xy|12 quux\n  end of the line\nxy\nlast one\n",
        ),
        (
            "abc def ghi\n    qux |12 quux\n  end of the line\nxy\nlast one\n",
            "ixy<C-u>z<Esc>u",
            "abc def ghi\n    qux xy|12 quux\n  end of the line\nxy\nlast one\n",
        ),
        (
            "abc def ghi\n    qux |12 quux\n  end of the line\nxy\nlast one\n",
            "ixy<C-u>z<Esc>u<C-r>",
            "abc def ghi\n    qux z1|2 quux\n  end of the line\nxy\nlast one\n",
        ),
        (
            "abc def ghi\n    qux |12 quux\n  end of the line\nxy\nlast one\n",
            "RZZ<C-w>Y<Esc>u",
            "abc def ghi\n    qux ZZ| quux\n  end of the line\nxy\nlast one\n",
        ),
        (
            "abc def ghi\n    qux |12 quux\n  end of the line\nxy\nlast one\n",
            "RZZ<C-w>Y<Esc>uu",
            "abc def ghi\n    qux |12 quux\n  end of the line\nxy\nlast one\n",
        ),
        (
            "abc def ghi\n    qux |12 quux\n  end of the line\nxy\nlast one\n",
            "RZZ<C-u>Y<Esc>u",
            "abc def ghi\n    qux ZZ| quux\n  end of the line\nxy\nlast one\n",
        ),
    ]);
}

/// `:u` `:red` も `u` `Ctrl-R` と同じ
#[test]
fn ex_undo_and_redo_land_like_the_keys() {
    check_marked(&[
        (
            "abc def ghi\n    qux |12 quux\n  end of the line\nxy\nlast one\n",
            "x:u<CR>",
            "abc def ghi\n    qux |12 quux\n  end of the line\nxy\nlast one\n",
        ),
        (
            "abc def ghi\n    qux |12 quux\n  end of the line\nxy\nlast one\n",
            "dd:u<CR>:red<CR>",
            "abc def ghi\n  end of| the line\nxy\nlast one\n",
        ),
    ]);
}

/// オペレータのあとの `gc`（コメントの行のかたまり）も、オペレータを打つ前のカーソル（やり直すと、範囲の全部を
/// 保存した `g?` は範囲の中のそのカーソル）
#[test]
fn comment_blocks_after_operators_land_where_the_operator_was_typed() {
    check_commented(&[
        (
            "x\n// abc def\n// gh ij|kl\n// m\ny\n",
            "g?gcu",
            "x\n// abc def\n// gh ij|kl\n// m\ny\n",
        ),
        (
            "x\n// abc def\n// gh ij|kl\n// m\ny\n",
            "g?gcu<C-r>",
            "x\n// nop qrs\n// tu vw|xy\n// z\ny\n",
        ),
        (
            "x\n// abc def\n// gh ij|kl\n// m\ny\n",
            "dgcu",
            "x\n// abc def\n// gh ij|kl\n// m\ny\n",
        ),
        (
            "x\n// abc def\n// gh ij|kl\n// m\ny\n",
            "dgcu<C-r>",
            "x\n|y\n",
        ),
        (
            "x\n// abc def\n// gh ij|kl\n// m\ny\n",
            ">gcu",
            "x\n// abc def\n// gh ij|kl\n// m\ny\n",
        ),
        (
            "x\n// abc def\n// gh ij|kl\n// m\ny\n",
            "gUgcu",
            "x\n// abc def\n// gh ij|kl\n// m\ny\n",
        ),
    ]);
}

/// エディタが Vim のキーを通さずに戻した（Cmd-Z）とき、変わった行に置くなら、打つモードでは保ちたい列が行末より
/// 右なら行末へ（Normal モードなら最後の文字の上）
#[test]
fn rewinding_while_typing_can_land_after_the_line_end() {
    let mut vim = Harness::new("ab|c\nxy");
    vim.keys("A");
    let (text, cursor) = (vim.text().clone(), vim.selection().start);
    vim.vim.prepare_rewind(&text, cursor);
    assert_eq!(
        vim.vim
            .cursor_after_rewind(vim.text(), CursorAfter::OnLine(1)),
        6
    );
    vim.keys("<Esc>$");
    let (text, cursor) = (vim.text().clone(), vim.selection().start);
    vim.vim.prepare_rewind(&text, cursor);
    assert_eq!(
        vim.vim
            .cursor_after_rewind(vim.text(), CursorAfter::OnLine(1)),
        5
    );
}

/// 何も変えない変更（字下げのない行の `<<`、同じ文字への `r`、数のない行の `Ctrl-A`、空の範囲の `d` `c`、置換モードで
/// 同じ文字を打つ、空の括弧の `di(` など）の
/// あとは、やり直せない（Neovim は何も変えなくても段を作り、やり直せる段を捨てる）。段を作らない入力・`:s`・`yy`・
/// 包含的なモーションで空の行を消す `D`・空の行の `diw` のあとは、やり直せる
#[test]
fn a_change_that_changes_nothing_drops_the_steps_to_redo() {
    check_marked(&[
        ("|ab", "xu<<<C-r>", "|ab"),
        ("|\nab", "jxuk>><C-r>", "|\nab"),
        ("|ab", "xura<C-r>", "|ab"),
        ("|1b", "xu~<C-r>", "1|b"),
        ("|ab", "xuguu<C-r>", "|ab"),
        ("|ab", "xud0<C-r>", "|ab"),
        ("|\nab", "jxukx<C-r>", "|\nab"),
        ("|ab", "xuc0<Esc><C-r>", "|ab"),
        ("|\nab", "jxukcc<Esc><C-r>", "|\nab"),
        ("|ab", "xu<C-a><C-r>", "|ab"),
        ("|ab", "xuV<C-a><C-r>", "|ab"),
        ("|ab", "xu:<<CR><C-r>", "|ab"),
        ("|a\nb", "xu:sort<CR><C-r>", "|a\nb"),
        ("|ab", "xugqq<C-r>", "|ab"),
        ("|aa", "xuVra<C-r>", "|aa"),
        ("|ab", "xu<<.<C-r>", "|ab"),
        ("|ab", "ra:s/b/x/<CR>u.<C-r>", "|ab"),
        ("|ab", "qqraqxu@q<C-r>", "|ab"),
        ("|abc", "qqxura<C-r>$q0@q", "|abc"),
        ("|ab", "xui<C-o><<<Esc><C-r>", "|ab"),
        ("|ab", "xui<C-d><Esc><C-r>", "|ab"),
        ("|ab", "xuA<C-d><Esc><C-r>", "a|b"),
        ("ab\n|ab", "xu:m0<CR><C-r>", "|ab\nab"),
        ("|\n\nab", "jjxugg<C-v>j><C-r>", "|\n\nab"),
        ("|1\n2\nab", "jjxugg<C-v>j~<C-r>", "|1\n2\nab"),
        ("|a\na\nab", "jjxugg<C-v>jra<C-r>", "|a\na\nab"),
        // 置換モードで同じ文字を打って上書きした（消してから抜けても）
        ("|abc", "xuRa<Esc><C-r>", "|abc"),
        ("|abc", "xuRab<Esc><C-r>", "a|bc"),
        ("|abc", "xuRa<BS><Esc><C-r>", "|abc"),
        // 空の括弧・引用符・タグの `di(` `di"` `dit`
        ("|ab()", "xuf(di(<C-r>", "ab(|)"),
        ("|ab\"\"", "xuf\"di\"<C-r>", "ab\"|\""),
        ("|ab<a></a>", "xuf>dit<C-r>", "ab<a>|</a>"),
        // やり直せる
        ("|ab", "xui<Esc><C-r>", "|b"),
        ("|\nab", "jxukD<C-r>", "\n|b"),
        ("|\nab", "jxukdiw<C-r>", "\n|b"),
        ("|ab", "xu:s/z/y/<CR><C-r>", "|b"),
        ("|ab", "xuyy<C-r>", "|b"),
        ("ab\n|ab", "xuk:m0<CR><C-r>", "ab\n|b"),
        ("ab\n|ab", "xu:m1<CR><C-r>", "ab\n|b"),
        ("|abc", "xuR<BS><Esc><C-r>", "|bc"),
        ("|ab()", "xuf(yi(<C-r>", "|b()"),
        // 何も変えない段は作らない（`u` は前の変更を戻す）
        ("|ab", "x<<u", "|ab"),
    ]);
}

/// 字下げだけの行の `cc` `S` は何も変えないが、段はそこから始まる（抜けて字下げを消しても、打っても、`cc` の
/// 打ち始めのカーソルへ戻る。`VS` は `V` を打つ前）
#[test]
fn changing_a_line_of_only_indent_starts_the_step_there() {
    check_marked(&[
        ("ab\n  |  \ncd", "S<Esc>u", "ab\n  |  \ncd"),
        ("ab\n  |  \ncd", "S<Esc>u<C-r>", "ab\n|\ncd"),
        ("ab\n  |  \ncd", "SZ<Esc>u", "ab\n  |  \ncd"),
        ("ab\n  |  \ncd", "SZ<Esc>u<C-r>", "ab\n  |  Z\ncd"),
        ("ab\n  |  \ncd", "ccZ<Esc>u", "ab\n  |  \ncd"),
        ("ab\n  |  \ncd", "VS<Esc>u", "ab\n  |  \ncd"),
        ("|  ", "S<Esc>u", "|  "),
    ]);
}

/// 改行で終わるテキストの最後の行が空のとき、その行を消して戻すと、その行へ戻る（中身の行の数が変わるので、終わりの
/// 改行だけを変えたものとは見ない。Neovim と同じ）。行を足した `Go<Esc>` を戻すのも前と同じく最後の行へ
#[test]
fn deleting_an_empty_last_line_and_undoing_lands_on_it() {
    check_marked(&[
        ("|abc\n\n", "Gddu", "abc\n|\n"),
        ("|abc\nx\n\n", "Gddu", "abc\nx\n|\n"),
        ("|abc\n\n\n", "Gddu", "abc\n\n|\n"),
        ("a|bc\n\n", "Gddggu", "abc\n|\n"),
        ("|abc\n\n", "Gddu<C-r>", "|abc\n"),
        ("|abc\nx\n", "Go<Esc>ggu", "abc\n|x\n"),
    ]);
}

/// Visual Line の `@` で、変える前の行でマクロが失敗したら、段は Visual モードを始めた所でなく、最初に変えた
/// コマンドの所を覚える（Neovim は `:normal` の中で鳴らすと打ち始めの所を捨てる）。先に変えていれば、失敗しても
/// Visual モードを始めた所
#[test]
fn a_macro_failing_on_a_line_before_any_change_forgets_where_visual_began() {
    check_marked(&[
        ("|\n- a", "qqlr-qVj@qu", "\n-| a"),
        ("|\n- a", "qq0f r-qVj@qu", "\n-| a"),
        ("|\n- a", "qq0f r-qVj@qu<C-r>", "\n-|-a"),
        ("|\ncd\nef", "qqlxquggVj@qu", "\nc|d\nef"),
        ("|abc\n\nefg", "qqlxqulVjj@qu", "ab|c\n\nefg"),
    ]);
}

/// `:m` をやり直したあとのカーソルの行（1 から数える）。Neovim は `:m` を、移した先に足す段と元の行を消す段の 2 つで
/// 保存し、やり直すときはその順に `u_undoredo` のきまりを当てる。zz は 1 つの置き換えのまま、その 2 つの段として
/// 置く所を決める。`(コマンド, 7 行のテキストの 1〜7 行目から打ったときの行)`。期待値は Neovim 0.13.0 で確かめた
const MOVE_REDO_LINES: &[(&str, [usize; 7])] = &[
    ("2m6", [1, 2, 7, 7, 7, 6, 7]),
    ("6m1", [1, 2, 3, 2, 2, 6, 7]),
    ("2,3m6", [1, 2, 7, 7, 7, 6, 7]),
    ("5,6m1", [1, 2, 3, 4, 2, 6, 7]),
    ("m0", [1, 2, 3, 4, 5, 6, 7]),
    ("m$", [1, 2, 3, 4, 5, 6, 7]),
    ("1m$", [1, 7, 7, 7, 7, 6, 7]),
    ("7m0", [1, 2, 1, 1, 1, 1, 7]),
    ("3m4", [5, 2, 3, 4, 5, 6, 5]),
    ("4m2", [3, 2, 3, 4, 5, 3, 3]),
];

#[test]
fn redoing_a_move_lands_where_neovim_does() {
    const LINES: &str = "a\nb\nc\nd\ne\nf\ng";
    let mut failures = Vec::new();
    for &(command, expected) in MOVE_REDO_LINES {
        for (from, want) in (1..=7).zip(expected) {
            let mut marked = LINES.to_string();
            marked.insert(2 * (from - 1), '|');
            let mut vim = Harness::new(&marked);
            vim.keys(&format!(":{command}<CR>"));
            let moved = vim.text().whole().into_owned();
            vim.keys("u<C-r>");
            let line = vim.text().whole()[..vim.selection().start]
                .matches('\n')
                .count()
                + 1;
            if vim.text().whole() != moved || line != want {
                failures.push(format!(
                    ":{command}（{from} 行目から）: 期待 {want}、実際 {line}"
                ));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
