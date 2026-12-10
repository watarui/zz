//! 元に戻す（`u`）・やり直す（`Ctrl-R`）のあとのカーソル。段が覚えた変える前のカーソル（Neovim の `uh_cursor`）と、
//! 戻した変更の行から、Neovim の `u_undoredo` と同じきまりで置く。期待値はすべて Neovim 0.12.6
//! （`nvim --clean --headless`。`autoindent` `shiftwidth=4` `expandtab`。`gc` は `commentstring=// %s`）で確かめた。
//!
//! `marked` の `|` はカーソル。

use super::Harness;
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
    let before = &vim.text.as_str()[..vim.selection.start];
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
        let after_undo = (vim.text.as_str() == TEXT).then(|| position(&vim));
        vim.keys("<C-r>");
        let after_redo = (vim.text == edited.text).then(|| position(&vim));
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

/// その場の編集は、打つ前のカーソル（やり直すときは、変わった行に丸める）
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

/// オペレータ + モーション・テキストオブジェクトは、打つ前のカーソルと行き先の前の方（行単位でも列は捨てない）
#[test]
fn operators_land_on_the_front_of_the_cursor_and_the_target() {
    check(&[
        ((1, 8), "dw", (1, 8), (1, 8)),
        ((1, 9), "db", (1, 8), (1, 8)),
        ((1, 9), "diw", (1, 8), (1, 8)),
        ((1, 9), "daw", (1, 8), (1, 8)),
        ((1, 8), "d0", (1, 0), (1, 0)),
        ((1, 8), "d$", (1, 8), (1, 7)),
        ((1, 8), "dfu", (1, 8), (1, 8)),
        ((1, 8), "dFq", (1, 4), (1, 4)),
        ((2, 9), "dk", (1, 9), (1, 1)),
        ((4, 5), "dk", (3, 1), (2, 1)),
        ((2, 9), "dgg", (0, 9), (0, 1)),
        ((1, 8), "dG", (1, 8), (0, 8)),
        ((1, 8), "dj", (1, 8), (1, 1)),
        ((1, 8), "cwabc<Esc>", (1, 8), (1, 8)),
        ((1, 8), "c0abc<Esc>", (1, 0), (1, 0)),
    ]);
}

/// `X` `D` `C` `s` `S` は `dh` `d$` `c$` `cl` `cc` と同じ
#[test]
fn shorthand_operators_land_like_their_long_forms() {
    check(&[
        ((1, 8), "X", (1, 7), (1, 7)),
        ((1, 8), "D", (1, 8), (1, 7)),
        ((1, 8), "Cabc<Esc>", (1, 8), (1, 8)),
        ((1, 8), "sab<Esc>", (1, 8), (1, 8)),
        ((1, 8), "Sab<Esc>", (1, 4), (1, 4)),
    ]);
}

/// 重ねたオペレータ: `dd` `>>` `<<` はカーソルの行の保ちたい列、`cc` `g~~` `guu` `gUU` は打つ前のカーソルと
/// 最初の空白でない字の前の方
#[test]
fn doubled_operators_land_on_the_kept_column_or_the_first_non_blank() {
    check(&[
        ((1, 8), "dd", (1, 8), (1, 8)),
        ((1, 8), "3dd", (1, 8), (1, 7)),
        ((2, 12), "jdd", (3, 1), (3, 1)),
        ((3, 1), "dd", (3, 1), (3, 1)),
        ((4, 3), "dd", (4, 3), (3, 1)),
        ((1, 8), ">>", (1, 8), (1, 8)),
        ((1, 8), "<<", (1, 8), (1, 8)),
        ((1, 8), "2>>", (1, 8), (1, 8)),
        ((1, 8), "ccabc<Esc>", (1, 4), (1, 4)),
        ((1, 8), "g~~", (1, 4), (1, 4)),
        ((1, 8), "guu", (1, 4), (1, 4)),
        ((1, 8), "gUU", (1, 4), (1, 4)),
    ]);
}

/// Visual は選択の頭: 文字は両端の前の方、行は起点の行が上なら起点の行の頭（カーソルが上ならカーソル）、矩形は
/// 左上の角（`$A` は入力を始めた所）
#[test]
fn visual_operators_land_on_the_front_of_the_selection() {
    check(&[
        ((1, 8), "vld", (1, 8), (1, 8)),
        ((1, 8), "vhd", (1, 7), (1, 7)),
        ((2, 9), "vkd", (1, 9), (1, 9)),
        ((1, 8), "vjd", (1, 8), (1, 8)),
        ((1, 8), "vlc12<Esc>", (1, 8), (1, 8)),
        ((1, 8), "vU", (1, 8), (1, 8)),
        ((1, 8), "Vd", (1, 0), (1, 0)),
        ((1, 8), "Vjd", (1, 0), (1, 0)),
        ((1, 8), "VjJ", (1, 0), (1, 0)),
        ((1, 8), "Vj>", (1, 0), (1, 0)),
        ((2, 9), "Vkd", (1, 9), (1, 1)),
        ((2, 9), "<C-v>kld", (1, 9), (1, 9)),
        ((1, 8), "<C-v>jld", (1, 8), (1, 8)),
        ((1, 8), "<C-v>j$AZZ<Esc>", (1, 14), (1, 15)),
        ((1, 8), "<C-v>jIZ<Esc>", (1, 8), (1, 8)),
    ]);
}

/// 2 行以上を行単位で変える `c`（`2cc` `cj` `Vjc` `VjC` `2S`）は、2 行目の、範囲の頭の列（Visual は行頭）。
/// Neovim は 2 行目から下の行を先に消すとき、カーソルを 1 行下へ動かしてから段を始める
#[test]
fn changing_several_lines_lands_on_the_second_line() {
    check(&[
        ((1, 8), "2ccZ<Esc>", (2, 8), (2, 1)),
        ((1, 8), "3ccZ<Esc>", (2, 8), (2, 7)),
        ((1, 8), "cjZ<Esc>", (2, 8), (2, 1)),
        ((1, 8), "ckZ<Esc>", (1, 8), (1, 8)),
        ((1, 8), "2SZ<Esc>", (2, 8), (2, 1)),
        ((1, 8), "VjcZ<Esc>", (2, 0), (2, 0)),
        ((1, 8), "Vjc<Esc>", (2, 0), (2, 0)),
        ((1, 8), "VjCZ<Esc>", (2, 0), (2, 0)),
        ((1, 8), "vjCZ<Esc>", (2, 0), (2, 0)),
        ((1, 8), "VjSZ<Esc>", (2, 0), (2, 0)),
    ]);
}

/// 2 行目の同じ列は、1 行目の行頭からのバイトで数える（Neovim の列はバイト。文字の途中なら、その文字の頭）
#[test]
fn changing_several_lines_keeps_the_byte_column() {
    check_marked(&[
        (
            "日本語|x\nabcdefghijk",
            "2ccZ<Esc>u",
            "日本語x\nabcdefghi|jk",
        ),
        (
            "日本語|x\nabcdefghijk",
            "cjZ<Esc>u",
            "日本語x\nabcdefghi|jk",
        ),
        ("日本語|x\nabc", "2ccZ<Esc>u", "日本語x\nab|c"),
        ("ab|c\n日本語x", "2ccZ<Esc>u", "abc\n|日本語x"),
        ("abcd|e\n日本語x", "2ccZ<Esc>u", "abcde\n日|本語x"),
    ]);
}

/// Neovim が範囲の全部を保存するコマンド（`>` `<` `g~` `gu` `gU` `g?`、Visual の `r` `p` `Ctrl-A`、矩形の `>` `<`、
/// `:>` `:<` `:sort`）は、頭の行が変わらなくても、範囲の中にあった変える前のカーソルへ戻す（やり直しも）。
/// `gq` `gw` も（覚えるカーソルはオペレータを打った所）。変わった行ごとに保存する `:s` `:retab` `:m` は、
/// 変わった最初の行のまま
#[test]
fn commands_saving_the_whole_range_go_back_to_the_cursor_in_it() {
    let blank = "|\n\n\nab\ncd";
    let indented = "|a\nb\nc\n    d\ne";
    check_marked(&[
        (blank, "4>>u", blank),
        (indented, "4<<u", indented),
        (blank, ">3ju", blank),
        (blank, "V3j>u", blank),
        (indented, "V3j<u", indented),
        (blank, ":1,4><CR>u", blank),
        (indented, ":1,4<<CR>u", indented),
        (blank, "<C-v>3j>u", blank),
        (indented, "<C-v>3j<u", indented),
        (blank, "g~3ju", blank),
        ("|\n\n\nAB\ncd", "gu3ju", "|\n\n\nAB\ncd"),
        (blank, "gU3ju", blank),
        (blank, "g?3ju", blank),
        (blank, "4g~~u", blank),
        (blank, "V3j~u", blank),
        (blank, "V3jUu", blank),
        (blank, "V3jrxu", blank),
        (blank, "v3jrxu", blank),
        ("|a\nb\nc\n1\ne", "V3j<C-a>u", "|a\nb\nc\n1\ne"),
        ("|a\nb\nc\n1\ne", "V3jg<C-a>u", "|a\nb\nc\n1\ne"),
        ("|a\nb\nc\nd\ne", "yGV3jpu", "|a\nb\nc\nd\ne"),
        ("|a\nb\nc\nz\ny", ":1,5sort<CR>u", "|a\nb\nc\nz\ny"),
        ("\n|\n\nab\ncd\nef", "4>>u", "\n|\n\nab\ncd\nef"),
        ("a|bc\nb\nc\n    d\ne", "4<<u", "a|bc\nb\nc\n    d\ne"),
        // やり直しも
        (blank, "4>>u<C-r>", "|\n\n\n    ab\ncd"),
        (indented, "4<<u<C-r>", "|a\nb\nc\nd\ne"),
        ("|a\nb\nc\nz\ny", ":1,5sort<CR>u<C-r>", "|a\nb\nc\ny\nz"),
        // `gq` `gw` も整形する行の全部を保存し、覚えるカーソルはオペレータを打った所（Visual なら動く側の端）
        ("|a\n\nb\nc", "gq3ju", "|a\n\nb\nc"),
        ("|a\n\nb\nc", "gw3ju", "|a\n\nb\nc"),
        ("|a\n\nb\nc", "V3jgqu", "a\n\nb\n|c"),
        ("|a\nb\n    c\nd", "ggVGgqu", "a\nb\n    c\n|d"),
        ("|a\nb\n    c\nd", "ggVGgwu", "a\nb\n    c\n|d"),
        ("a\n\nb\n|c", "V3kgqu", "|a\n\nb\nc"),
        ("a\n\nb\n|c", "gq<C-v>3ku", "a\n\nb\n|c"),
        // 変わった行ごとに保存するもの
        ("|a\nb\nc\nd\ne", ":1,4s/d/x/<CR>u", "a\nb\nc\n|d\ne"),
        ("|a\nb\nc\n\td\ne", ":1,4retab!<CR>u", "a\nb\nc\n|\td\ne"),
        ("|a\nb\nc\nd\ne", ":4m5<CR>u", "a\nb\nc\n|d\ne"),
    ]);
}

/// オペレータのあとの `Ctrl-V`（矩形にする）も、Visual の矩形と同じく左上の角（Neovim は当てる前にカーソルを
/// そこへ動かす）
#[test]
fn operators_made_blockwise_land_on_the_top_left_corner() {
    check(&[
        ((1, 8), "g~<C-v>b", (1, 4), (1, 4)),
        ((2, 9), "g~<C-v>b", (2, 6), (2, 6)),
        ((2, 9), "d<C-v>-", (1, 4), (1, 4)),
        ((2, 9), "g~<C-v>-", (1, 4), (1, 4)),
        ((2, 9), "c<C-v>-Z<Esc>", (1, 4), (1, 4)),
        ((2, 9), "><C-v>-", (1, 4), (1, 4)),
    ]);
}

/// Insert・置換モードは、最初に文字を変えたときのカーソル
#[test]
fn typing_lands_where_it_first_changed_the_text() {
    check(&[
        ((1, 8), "iabc<Esc>", (1, 8), (1, 8)),
        ((1, 8), "aabc<Esc>", (1, 9), (1, 9)),
        ((1, 8), "Aabc<Esc>", (1, 14), (1, 15)),
        ((1, 8), "Iabc<Esc>", (1, 4), (1, 4)),
        ((1, 8), "i<BS><Esc>", (1, 8), (1, 8)),
        ((1, 8), "a<C-w><Esc>", (1, 9), (1, 9)),
        ((1, 8), "Rabc<Esc>", (1, 8), (1, 8)),
        ((1, 8), "3ia<Esc>", (1, 8), (1, 8)),
        ((1, 8), "2oab<Esc>", (1, 8), (1, 8)),
        ((1, 8), "ia<CR>b<Esc>", (1, 8), (1, 8)),
    ]);
}

/// Ex: `:d` `:>` は範囲の最初の行の保ちたい列、`:s` は最初に置き換えた行の頭、`:g/x/d` は最初に消した行の
/// 保ちたい列、`:t` `:m` は打つ前のカーソル
#[test]
fn ex_commands_land_on_the_first_line_they_change() {
    check(&[
        ((1, 8), ":d<CR>", (1, 8), (1, 8)),
        ((0, 3), ":3d<CR>", (2, 3), (2, 1)),
        ((3, 1), ":1,2d<CR>", (0, 1), (0, 1)),
        ((1, 8), ":><CR>", (1, 8), (1, 8)),
        ((1, 8), ":s/u/U/<CR>", (1, 0), (1, 0)),
        ((1, 8), ":%s/e/E/<CR>", (0, 0), (0, 0)),
        ((0, 3), ":%s/u/U/g<CR>", (1, 0), (1, 0)),
        ((0, 3), ":2t3<CR>", (3, 1), (3, 1)),
        ((0, 3), ":2m3<CR>", (0, 3), (0, 3)),
        ((1, 8), ":g/e/d<CR>", (0, 8), (0, 8)),
    ]);
}

/// `.` とマクロは 1 段で、中の最初の変更が覚えた所。`".p` は貼る前のカーソル
#[test]
fn repeats_and_macros_land_on_their_first_change() {
    check_marked(&[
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

/// オペレータのあとの `gc`（コメントの行のかたまり）は、Visual Line で選んで当てたときと同じ（最初の行の行頭）
#[test]
fn comment_blocks_after_operators_land_like_visual_lines() {
    check_commented(&[
        (
            "x\n// abc def\n// gh ij|kl\n// m\ny\n",
            "g?gcu",
            "x\n|// abc def\n// gh ijkl\n// m\ny\n",
        ),
        (
            "x\n// abc def\n// gh ij|kl\n// m\ny\n",
            "g?gcu<C-r>",
            "x\n|// nop qrs\n// tu vwxy\n// z\ny\n",
        ),
        (
            "x\n// abc def\n// gh ij|kl\n// m\ny\n",
            "dgcu",
            "x\n|// abc def\n// gh ijkl\n// m\ny\n",
        ),
        (
            "x\n// abc def\n// gh ij|kl\n// m\ny\n",
            "dgcu<C-r>",
            "x\n|y\n",
        ),
        (
            "x\n// abc def\n// gh ij|kl\n// m\ny\n",
            ">gcu",
            "x\n|// abc def\n// gh ijkl\n// m\ny\n",
        ),
        (
            "x\n// abc def\n// gh ij|kl\n// m\ny\n",
            "gUgcu",
            "x\n|// abc def\n// gh ijkl\n// m\ny\n",
        ),
    ]);
}

/// エディタが Vim のキーを通さずに戻した（Cmd-Z）とき、変わった行に置くなら、打つモードでは保ちたい列が行末より
/// 右なら行末へ（Normal モードなら最後の文字の上）
#[test]
fn rewinding_while_typing_can_land_after_the_line_end() {
    let mut vim = Harness::new("ab|c\nxy");
    vim.keys("A");
    let editor = &mut *vim;
    editor
        .vim
        .prepare_rewind(&editor.text, editor.selection.start);
    assert_eq!(
        vim.vim
            .cursor_after_rewind(&vim.text, CursorAfter::OnLine(1)),
        6
    );
    vim.keys("<Esc>$");
    let editor = &mut *vim;
    editor
        .vim
        .prepare_rewind(&editor.text, editor.selection.start);
    assert_eq!(
        vim.vim
            .cursor_after_rewind(&vim.text, CursorAfter::OnLine(1)),
        5
    );
}

/// 何も変えない変更（字下げのない行の `<<`、同じ文字への `r`、数のない行の `Ctrl-A`、空の範囲の `d` `c` など）の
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
        // やり直せる
        ("|ab", "xui<Esc><C-r>", "|b"),
        ("|\nab", "jxukD<C-r>", "\n|b"),
        ("|\nab", "jxukdiw<C-r>", "\n|b"),
        ("|ab", "xu:s/z/y/<CR><C-r>", "|b"),
        ("|ab", "xuyy<C-r>", "|b"),
        ("ab\n|ab", "xuk:m0<CR><C-r>", "ab\n|b"),
        ("ab\n|ab", "xu:m1<CR><C-r>", "ab\n|b"),
        // 何も変えない段は作らない（`u` は前の変更を戻す）
        ("|ab", "x<<u", "|ab"),
    ]);
}

/// 字下げだけの行の `cc` `S` は何も変えないが、段はそこから始まる（抜けて字下げを消しても、打っても、`cc` の
/// カーソルへ戻る。Neovim は変える前に段を始める）
#[test]
fn changing_a_line_of_only_indent_starts_the_step_there() {
    check_marked(&[
        ("ab\n  |  \ncd", "S<Esc>u", "ab\n  |  \ncd"),
        ("ab\n  |  \ncd", "S<Esc>u<C-r>", "ab\n|\ncd"),
        ("ab\n  |  \ncd", "SZ<Esc>u", "ab\n  |  \ncd"),
        ("ab\n  |  \ncd", "SZ<Esc>u<C-r>", "ab\n  |  Z\ncd"),
        ("ab\n  |  \ncd", "ccZ<Esc>u", "ab\n  |  \ncd"),
        ("ab\n  |  \ncd", "VS<Esc>u", "ab\n|    \ncd"),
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
