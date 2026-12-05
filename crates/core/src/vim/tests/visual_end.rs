//! Visual で、カーソルを改行の位置（行の最後の文字の後ろ）へ進める `$` と `l`（行単位の Visual でも。選ぶ行は
//! 同じで、そのあとの `h` `v` の結果が変わる）と、次の単語がないままテキストの終わりへ進む `w` `W` `e` `E`。
//! 期待値は Neovim（`nvim --clean --headless`）で確かめた。

use super::Harness;

/// （前のテキスト, キー, あとのテキスト）。カーソルは `|`
const CASES: &[(&str, &str, &str)] = &[
    // `$` は改行まで選ぶ。消すと次の行とつながる。ヤンクには改行が入る
    ("|abc\ndefgh\nij", "v$d", "|defgh\nij"),
    ("|abc\ndefgh\nij", "v$x", "|defgh\nij"),
    ("|abc\ndefgh\nij", "v$y", "|abc\ndefgh\nij"),
    ("|abc\ndefgh\nij", "v$yP", "|abc\nabc\ndefgh\nij"),
    // 行の最後の文字からの `l` も改行へ（その先へは進まない）
    ("|abc\ndefgh\nij", "llvld", "ab|defgh\nij"),
    ("|abc\ndefgh\nij", "llvlld", "ab|defgh\nij"),
    // 改行から `h` で戻る。抜けたら最後の文字の上
    ("|abc\ndefgh\nij", "v$hd", "|\ndefgh\nij"),
    ("|abc\ndefgh\nij", "v$<Esc>", "ab|c\ndefgh\nij"),
    ("|abc\ndefgh\nij", "llvl<Esc>", "ab|c\ndefgh\nij"),
    ("|abc\ndefgh\nij", "v$l<Esc>", "ab|c\ndefgh\nij"),
    // `$` のあとの上下も改行へ
    ("|abc\ndefgh\nij", "v$jd", "|ij"),
    ("|abc\ndefgh\nij", "vj$d", "|ij"),
    ("|abc\ndefgh\nij", "v$kd", "|defgh\nij"),
    ("|abc\ndefgh\nij", "jjv$kd", "abc\ndefgh|j"),
    ("|abc\ndefgh\nij", "v$j<Esc>", "abc\ndefg|h\nij"),
    ("|abc\ndefgh\nij", "jv$k<Esc>", "ab|c\ndefgh\nij"),
    ("abcde|f\nabc\nxy", "v$jjd", "abcd|e"),
    // 改行からの `w`、`o` で端を入れ替える
    ("|abc\ndefgh\nij", "vj$wd", "|j"),
    ("|abc\ndefgh\nij", "lv$o<Esc>", "a|bc\ndefgh\nij"),
    // 行単位・矩形へ切り替える
    ("|abc\ndefgh\nij", "V$d", "defg|h\nij"),
    ("|abc\ndefgh\nij", "v$Vd", "defg|h\nij"),
    ("|abc\ndefgh\nij", "v$<C-v>d", "|\ndefgh\nij"),
    // 矩形: `$` は行末まで、`l` は改行の列まで。矩形の左端は改行の位置の列でも決まる
    ("|abc\ndefgh\nij", "<C-v>j$d", "|\n\nij"),
    ("ab|c\ndefgh\nij", "<C-v>$d", "a|b\ndefgh\nij"),
    ("ab|c\ndefgh\nij", "<C-v>ljd", "a|b\ndeh\nij"),
    ("ab|c\ndefgh\nij", "<C-v>jld", "a|b\ndeh\nij"),
    ("ab\nabcd|ef", "<C-v>k$d", "a|b\nab"),
    ("ab\nabcd|ef", "<C-v>kd", "a|b\nabf"),
    ("abcde|f\nabc\nxy", "<C-v>$jd", "ab|c\nabc\nxy"),
    ("abcde|f\nabc\nxy", "<C-v>$jy", "abc|def\nabc\nxy"),
    // 行単位の Visual でも、`$` と行の最後の文字からの `l` は改行の位置へ（`h` で最後の文字へ戻る。文字単位に
    // 切り替えると改行まで選んでいる）
    ("ab|c\ndefgh\nij", "Vlhd", "de|fgh\nij"),
    ("ab|c\ndefgh\nij", "V$hd", "de|fgh\nij"),
    ("ab|c\ndefgh\nij", "Vllllhd", "de|fgh\nij"),
    ("ab|c\ndefgh\nij", "Vlvd", "ab|defgh\nij"),
    ("ab|c\ndefgh\nij", "V$vd", "ab|defgh\nij"),
    ("ab|c\ndefgh\nij", "Vld", "def|gh\nij"),
    ("ab|c\ndefgh\nij", "Vl<Esc>", "ab|c\ndefgh\nij"),
    ("ab|c\ndefgh\nij", "V$<Esc>", "ab|c\ndefgh\nij"),
    ("ab|c\ndefgh\nij", "V$jk<Esc>", "ab|c\ndefgh\nij"),
    // 次の単語がないまま進んだ `w` `W` `e` `E` は、テキストの終わり（最後の文字の後ろ）に着く
    ("abc\ndefgh\ni|j", "$vWhd", "abc\ndefgh\n|i"),
    ("abc\ndefgh\ni|j", "$vwhd", "abc\ndefgh\n|i"),
    ("abc\ndefgh\ni|j", "$vwwhd", "abc\ndefgh\n|i"),
    ("abc\ndefgh\ni|j", "$vEhd", "abc\ndefgh\n|i"),
    ("abc\ndefgh\ni|j", "$vehd", "abc\ndefgh\n|i"),
    ("abc\ndefgh\ni|j", "hvehd", "abc\ndefgh\n|j"),
    ("abc\ndefgh\ni|j", "hvwhd", "abc\ndefgh\n|"),
    ("abc\ndefgh\ni|j", "kv5whd", "abc\n|d"),
    ("abc\ndefgh\ni|j", "$vwkd", "abc\nd|e"),
    ("abc\ndefgh\ni|j", "$vw<Esc>", "abc\ndefgh\ni|j"),
    ("abc\ndefgh\ni|j", "$vwd", "abc\ndefgh\n|i"),
    ("abc\ndefgh\ni|j", "$<C-v>whd", "abc\ndefgh\n|i"),
    ("abc\ndefgh\ni|j", "$VWd", "abc\nde|fgh"),
    ("abc\ndefgh\ni|j", "hVwhd", "abc\nd|efgh"),
];

#[test]
fn behaves_like_neovim() {
    for (before, keys, after) in CASES {
        let mut vim = Harness::new(before);
        vim.keys(keys);
        assert_eq!(vim.marked(), *after, "{keys:?} on {before:?}");
    }
}

/// `$` のあとの `.` も改行まで消す（選び直すキーは同じ文字数の `l`）
#[test]
fn repeating_a_change_to_the_end_of_the_line_joins_again() {
    let mut vim = Harness::new("|ab\ncd\nef\ngh");
    vim.keys("v$d");
    assert_eq!(vim.marked(), "|cd\nef\ngh");
    vim.keys(".");
    assert_eq!(vim.marked(), "|ef\ngh");
}
