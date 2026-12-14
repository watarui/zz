//! 置換モード（`R`）。期待値は Neovim（`nvim --clean --headless`。zz の設定の `autoindent` `shiftwidth=4`
//! `expandtab` `smarttab`）で確かめた。`jk` で抜けるのは zz の設定（Neovim にはない）

use super::Harness;
use crate::vim::ModeKind;

/// `(テキスト, キー, 結果)`。カーソルは `|`
fn check(cases: &[(&str, &str, &str)]) {
    for &(text, keys, expected) in cases {
        let mut vim = Harness::new(text);
        vim.keys(keys);
        assert_eq!(vim.marked(), expected, "{text:?} {keys}");
        assert_eq!(vim.mode(), ModeKind::Normal, "{text:?} {keys}");
    }
}

#[test]
fn typed_characters_overwrite_and_append_at_the_line_end() {
    check(&[
        ("|abcdef", "Rxy<Esc>", "x|ycdef"),
        ("ab|c", "Rxyz<Esc>", "abxy|z"),
        ("|abc\ndef", "Rxyzw<Esc>", "xyz|w\ndef"),
        ("|", "Rxy<Esc>", "x|y"),
        ("ab|c", "R<Esc>", "a|bc"),
        ("|abc", "R<Esc>", "|abc"),
        // 全角も 1 文字ずつ。タブも 1 文字として上書きする
        ("|abc", "Rあい<Esc>", "あ|いc"),
        ("|あいう", "Rxy<Esc>", "x|yう"),
        ("é|ab", "Rx<Esc>", "é|xb"),
        ("|éab", "Rx<Esc>", "|xab"),
        ("|a\tb", "Rxy<Esc>", "x|yb"),
    ]);
}

/// Backspace: 上書きした文字は元に戻し、足した文字は消す。入力を始めた位置より前では動くだけ
#[test]
fn backspace_restores_what_was_overwritten() {
    check(&[
        ("|abcdef", "Rxy<BS><Esc>", "|xbcdef"),
        ("|あいう", "Rxy<BS><Esc>", "|xいう"),
        ("|abc\ndef", "Rxyzw<BS><BS><Esc>", "x|yc\ndef"),
        ("ab|c\nd", "Rxy<BS><BS><BS><Esc>", "|abc\nd"),
        ("ab|cdef", "Rx<BS><BS><BS>y<Esc>", "|ybcdef"),
        ("a|b", "R<BS><BS><Esc>", "|ab"),
        // 入力を始めた行の行頭では、前の行の行末へ動くだけ（つながない）
        ("abc\n|def", "R<BS><Esc>", "ab|c\ndef"),
        ("abc\n|def", "R<BS>x<Esc>", "abc|x\ndef"),
    ]);
}

/// Enter は上書きせずに改行し、カーソルより前の字下げを入れる。後ろへ移る文字の頭の空白は消す
#[test]
fn enter_breaks_the_line_without_overwriting() {
    check(&[
        ("|abcdef", "Rx<CR>y<Esc>", "x\n|ycdef"),
        ("|abcdef", "Rx<CR><CR>y<Esc>", "x\n\n|ycdef"),
        ("|abc", "Rxyz<CR><Esc>", "xyz\n|"),
        ("|", "R<CR><Esc>", "\n|"),
        ("ab|c", "Rx<CR>y<Esc>", "abx\n|y"),
        ("ab  |cd", "R<CR><Esc>", "ab  \n|cd"),
        ("ab  |cd", "R<CR>x<Esc>", "ab  \n|xd"),
        ("    |abcdef", "Rx<CR>y<Esc>", "    x\n    |ycdef"),
        ("    ab|cd", "R<CR><Esc>", "    ab\n   | cd"),
        ("    ab|cd", "R<CR>x<Esc>", "    ab\n    |xd"),
        ("    a|b", "R<CR><Esc>", "    a\n   | b"),
        ("    ab|  cd", "R<CR>y<Esc>", "    ab\n    |yd"),
        ("    a|b  cd", "Rx<CR><Esc>", "    ax\n   | cd"),
        // 字下げの中で改行したら、カーソルより前の字下げだけ
        (" |   ab", "R<CR><Esc>", " \n| ab"),
        (" | ", "R<CR><Esc>", " \n|"),
    ]);
}

/// 自動で入れた字下げに何も打たずに抜ける・改行したら、その行の空白を消す
#[test]
fn an_untouched_auto_indent_is_removed() {
    check(&[
        ("    a|b", "Rx<CR><Esc>", "    ax\n|"),
        ("    a|b\nxy", "Rx<CR><Esc>", "    ax\n|\nxy"),
        ("    a|b", "Rx<CR><CR>y<Esc>", "    ax\n\n    |y"),
        ("  a|b", "Rx<CR><CR><Esc>", "  ax\n\n|"),
        ("  ab|cd", "R<CR><CR><Esc>", "  ab\n\n | cd"),
        ("  ab|cd", "R<CR><CR>y<Esc>", "  ab\n\n  |yd"),
        ("  a|b", "R<CR><BS><CR><Esc>", "  a\n\n|b"),
        // 打った空白は残す
        ("    a|b", "R<CR> <Esc>", "    a\n    | "),
    ]);
}

/// Enter のあとの Backspace: 字下げは字下げの幅ずつ消し、行頭なら改行を消して、消した空白を戻す
#[test]
fn backspace_after_enter_joins_the_lines_again() {
    check(&[
        ("|abcdef", "Rx<CR><BS><Esc>", "|xbcdef"),
        ("    |abcdef", "Rx<CR><BS><Esc>", "    x\n|bcdef"),
        ("    |abcdef", "Rx<CR><BS><BS><Esc>", "    |xbcdef"),
        ("    ab|cd", "R<CR><BS><Esc>", "    ab\n|cd"),
        ("        ab|cd", "R<CR><BS><Esc>", "        ab\n   | cd"),
        ("        ab|cd", "R<CR><BS><BS><Esc>", "        ab\n|cd"),
        ("      ab|cd", "R<CR><BS><Esc>", "      ab\n   | cd"),
        ("    ab|  cd", "R<CR><BS><Esc>", "    ab\n|cd"),
        ("    ab|  cd", "R<CR><BS><BS><Esc>", "    a|b  cd"),
        ("    ab|  cd", "R<CR><BS><BS><BS><Esc>", "    |ab  cd"),
        ("ab|  cd", "R<CR><BS><Esc>", "a|b  cd"),
        ("ab|  cd", "R<CR><BS><BS><Esc>", "|ab  cd"),
        ("ab|  cd", "R<CR>x<BS><BS><Esc>", "a|b  cd"),
        ("  ab|cd", "Rx<CR><CR>y<BS><BS><BS><Esc>", "  abx\n|d"),
        // 何も打たない字下げの行で改行して消した字下げは、もう戻さない。その前の改行で消した空白は戻す
        ("    ab|  cd", "R<CR><CR><BS><BS><BS><Esc>", "    a|b  cd"),
    ]);
}

/// Tab は 1 文字を、次の字下げの幅の倍数の列までの空白に置き換える。Backspace は 1 文字ずつ（字下げの中なら
/// 字下げの幅ずつ）戻す
#[test]
fn tab_replaces_one_character_with_spaces() {
    check(&[
        ("|abcdefgh", "R<Tab>x<Esc>", "    |xcdefgh"),
        ("|abcdefgh", "Rx<Tab>y<Esc>", "x   |ydefgh"),
        ("|abcdefgh", "R<Tab><BS><Esc>", "|abcdefgh"),
        ("    |abcdefgh", "R<Tab><BS><Esc>", "   | abcdefgh"),
        ("ab|cdefgh", "Rx<Tab><BS><Esc>", "ab|xdefgh"),
        ("ab|cd", "R<Tab><Tab><BS><Esc>", "ab    | "),
        ("|ab", "R<Tab>x<BS><BS><Esc>", "|ab"),
    ]);
}

/// `Ctrl-W` `Ctrl-U` は Insert と同じ所まで戻り、打った文字は元に戻す。入力を始めた位置で 1 度止まる
#[test]
fn ctrl_w_and_ctrl_u_restore_the_typed_text() {
    check(&[
        ("abc |def ghi", "Rxyz<C-w><Esc>", "abc| def ghi"),
        ("abc |def ghi", "Rxyz<C-w><C-w><Esc>", "|abc def ghi"),
        ("abc d|ef", "R<C-w><Esc>", "abc| def"),
        ("abc d|ef", "R<C-w>x<Esc>", "abc |xef"),
        ("abc |def ghi", "Rxy z<C-w><Esc>", "abc xy|  ghi"),
        ("ab |cd", "R<C-w><C-w>x<Esc>", "|xb cd"),
        ("    abc |def", "Rxy<C-u><C-u><Esc>", "   | abc def"),
        ("|abcdef", "Rx<C-u>y<Esc>", "|ybcdef"),
        ("|abcdef", "Rx<C-w>y<Esc>", "|ybcdef"),
    ]);
}

/// 矢印で動いたら、そこから入力を始め直す（前に打った文字は Backspace で戻さない）
#[test]
fn arrows_start_a_new_input() {
    check(&[
        ("|abcdef", "Rx<Right>y<BS><BS><BS><Esc>", "|xbcdef"),
        ("|abcdef", "Rxy<Left>z<Esc>", "x|zcdef"),
        ("|abcdef", "Rxy<Left><BS><Esc>", "|xycdef"),
    ]);
}

/// 矢印で動いて元の位置へ戻っても、そこから入力を始め直す（Neovim と同じ）
#[test]
fn arrows_back_to_the_same_place_start_a_new_input() {
    check(&[("|abcdef", "Rx<Left><Right>y<BS><BS><Esc>", "|xbcdef")]);
}

/// 回数: 抜けるときに、打ったキーを残りの回数だけ打ち直す（上書きを続け、行末では足す。Tab は列で決め直す）
#[test]
fn a_count_types_the_keys_again() {
    check(&[
        ("|123456789", "3Rab<Esc>", "ababa|b789"),
        ("|12345", "3Rab<Esc>", "ababa|b"),
        ("|abc", "2Rx<CR>y<Esc>", "x\nyx\n|y"),
        ("|abcdefgh", "2R<Tab>x<Esc>", "    x   |xefgh"),
        ("|123456", "2Rax<BS>b<Esc>", "aba|b56"),
        ("|abcdef", "2Rx<Esc>", "x|xcdef"),
        ("|ab", "3Rxy<Esc>", "xyxyx|y"),
        ("ab|c", "3Rx<Esc>", "abxx|x"),
        ("abc|de", "2Rx<CR><Esc>", "abcx\nx\n|"),
    ]);
}

#[test]
fn dot_repeats_the_replace_with_its_count() {
    check(&[
        (
            "|123456789\n123456789",
            "Rab<Esc>j0.",
            "ab3456789\na|b3456789",
        ),
        (
            "|123456789\n123456789",
            "Rab<Esc>j03.",
            "ab3456789\nababa|b789",
        ),
        (
            "|123456789\n123456789",
            "2Rab<Esc>j0.",
            "abab56789\naba|b56789",
        ),
        ("|ab\nab", "Rx<BS><BS><Esc>j.", "ab\n|ab"),
    ]);
}

#[test]
fn macros_replay_the_replace() {
    check(&[
        ("|abc\nabc", "qaRxy<Esc>j0q@a", "xyc\nx|yc"),
        ("|abc\nabc", "qaRx<CR>y<Esc>j0q@a", "x\nyc\nx\n|yc"),
        // 回数付きの置換で打ち直したあとも、マクロを記録できる
        ("|abcdef", "3Rx<Esc>qa~q@a", "xxXD|ef"),
    ]);
}

/// `jk` で抜ける: `j` で上書きした文字は元に戻す（足したなら消す）。待ち時間を過ぎたら、両方打ったことになる
#[test]
fn jk_leaves_and_restores_what_j_overwrote() {
    check(&[
        ("|abc", "Rxjk", "|xbc"),
        ("ab|c", "Rxjk", "ab|x"),
        ("|abcdef", "2Rxjk", "x|xcdef"),
        ("    a|b", "Rx<CR>jk", "    ax\n|"),
        // `j` のあとのほかの文字は、そのまま打つ
        ("|abc", "Rjx<Esc>", "j|xc"),
    ]);
    let mut vim = Harness::new("|abc");
    vim.keys_with_interval("Rjk", 300);
    assert_eq!(vim.mode(), ModeKind::Replace);
    vim.keys("<Esc>");
    assert_eq!(vim.marked(), "j|kc");
}

/// エディタのカーソルが外で動いた（マウス・日本語入力の確定）ら、そこから上書きを始め直す
#[test]
fn a_cursor_moved_outside_starts_a_new_input() {
    let mut vim = Harness::new("|abcdef");
    vim.keys("Rx");
    vim.set_selection(4..4);
    vim.keys("y<BS><BS><Esc>");
    assert_eq!(vim.marked(), "xb|cdef", "動く前に打った x は戻さない");
    let mut vim = Harness::new("|abcdef");
    vim.keys("Rx");
    vim.set_selection(4..4);
    vim.keys("y<Esc>");
    assert_eq!(vim.marked(), "xbcd|yf");
    // `.` で繰り返すのは、動いたあとに打ったものだけ
    vim.keys("0.");
    assert_eq!(vim.marked(), "|ybcdyf");
}

#[test]
fn replace_mode_is_shown_and_counted_as_typing() {
    let mut vim = Harness::new("|abc");
    vim.keys("R");
    assert_eq!(vim.mode(), ModeKind::Replace);
    assert_eq!(vim.mode().to_string(), "REPLACE");
    assert!(vim.mode().types_text());
}

/// 入力を始めた位置より前へ戻ってから打った文字も、Backspace で戻す（戻すかは、積んだものがあるかで決まる）。
/// `Ctrl-W` `Ctrl-U` で前へ戻ったら、`Ctrl-W` が止まる所もそこへ動く
#[test]
fn typing_before_the_start_is_restored_too() {
    check(&[
        ("ab|c", "R<BS>x<BS><BS><Esc>", "|abc"),
        ("abc|d", "R<BS><BS>xy<BS><BS><BS><Esc>", "|abcd"),
        ("ab|c", "Rx<C-u>y<Esc>", "ab|y"),
        ("|abc", "Rxy<C-u><C-u><Esc>", "|abc"),
        ("  009 |0x1f", "R<C-u>語<BS><Esc>", " | 009 0x1f"),
        ("x1 テ|スト。", "R<BS>Z<BS><Esc>", "x1| テスト。"),
        ("\"q r\" 日|本語", "R<C-u>Z<C-w><Esc>", "|\"q r\" 日本語"),
        ("-|7", "R<C-u><Tab><C-w><Esc>", "|-7"),
        (
            "{d} ｆｏｏ foo.b|ar",
            "3R<BS><C-w>Z<Esc>",
            "{d} |Zｏｏ foo.bar",
        ),
        ("!? 日|本語", "3R<BS><C-w><CR><Esc>", "\n|!? 日本語"),
        ("  's' |!?", "R<C-u><CR><C-u><Esc>", "  \n|'s' !?"),
        ("{|d}", "2R<C-w><C-u><Tab><Esc>", "   | d}"),
    ]);
}

/// 行頭の `Ctrl-W` `Ctrl-U` は、Backspace と違って前の行とつながず、前の行の行末へ動くだけ。改行の分の戻すものは
/// 残るので、続けて消すと前の行の文字を消す（Neovim と同じ）
#[test]
fn ctrl_w_and_ctrl_u_at_a_line_start_only_move_up() {
    check(&[
        ("|abc", "Rx<CR><C-u><Esc>", "|x\nbc"),
        ("|abc", "Rx<CR><C-w><Esc>", "|x\nbc"),
        ("|abc", "R<CR><C-u><Esc>", "|\nabc"),
        ("|", "R<CR><C-u><Esc>", "|\n"),
        ("a|bc", "R<CR><C-u><Esc>", "|a\nbc"),
        ("a|bc", "R<CR><C-u>x<Esc>", "a|x\nbc"),
        ("a|bc", "R<CR><CR><C-u><Esc>", "a\n|\nbc"),
        ("a|bc", "R<CR><C-u><C-u><Esc>", "|\nbc"),
        ("-7 |foo", "R<CR><C-u><Esc>", "-7| \nfoo"),
        ("-7 |foo", "R<CR><C-u><BS><Esc>", "-|7\nfoo"),
        ("abc\n|def", "R<C-w><Esc>", "ab|c\ndef"),
        ("abc\n|def", "R<C-u>x<Esc>", "abc|x\ndef"),
        ("abc\nd|ef", "R<C-u><C-u><Esc>", "ab|c\ndef"),
    ]);
}

/// 入力の始まりは、打った `Ctrl-W` `Ctrl-U` で（打つ前のカーソルへ。Neovim の既定の割り当ての `Ctrl-G u`）
/// 動き、Backspace では動かない
#[test]
fn only_ctrl_w_and_ctrl_u_move_the_start() {
    check(&[
        ("abc d|ef", "R<BS><BS>xy<C-w><Esc>", "|abc def"),
        ("abc\n|def", "R<BS>xy<C-w><Esc>", "ab|c\ndef"),
        ("abc\n|def", "R<BS>xy<C-w>z<Esc>", "abc|z\ndef"),
        ("ab c\n|def", "R<BS>xy<C-w><C-w><Esc>", "ab| c\ndef"),
        // 下の行で打っても動く。そこからの Backspace は前の行とつながない
        ("ab|cdefgh", "R<CR>xyz<C-w><BS><Esc>", "a|b\ncdefgh"),
        ("ab|cdefgh", "R<CR>xyz<BS><BS><BS><BS><Esc>", "a|bcdefgh"),
        ("abcdefg|h", "R<CR>xyz<C-w><BS><Esc>", "abcdef|g\nh"),
        ("a|bcdefgh", "R<CR>xy z<C-w><BS><Esc>", "a\nx|ydefgh"),
        ("  's' a| 009", "R<CR><C-w><BS><Esc>", "  's' |a\n009"),
        ("  ab|  cd", "R<CR><C-u><BS><Esc>", "  a|b\ncd"),
        ("  ab|  cd", "R<CR><BS><BS><Esc>", "  a|b  cd"),
        // 入力を始めた列より右までしか消さなくても動く
        (
            "ab|c",
            "R<CR>abcde fg<C-w><BS><BS><BS><BS><BS><BS><BS><Esc>",
            "a|b\nc",
        ),
        ("|abc", "Rx<CR>yz<C-u><BS><Esc>", "|x\nbc"),
        ("|abc", "Rx<CR>yz<C-w><BS><Esc>", "|x\nbc"),
        ("|abc", "Rx<CR>yz<C-u>q<BS><BS><Esc>", "|x\nbc"),
        ("|abc", "R<CR>yz<C-u><BS><Esc>", "|\nabc"),
        // 字下げの中の Backspace も、動いた入力の始まりより左は戻さない
        ("    |abc", "R<CR>yz<C-u><BS><Esc>", "    \n|    abc"),
    ]);
}

/// `Ctrl-W` `Ctrl-U` が 1 度止まる所は、最初に打った `Ctrl-W` `Ctrl-U` のときの入力の始まり（Neovim の
/// `Insstart_orig`）。そのあとは前の行へ戻っても動かず、その行でより左へ戻ったときだけ動く。打ち直す（回数・`.`）
/// `Ctrl-W` `Ctrl-U` は、Neovim の既定の割り当て（`<C-G>u<C-W>`）を通らないので、止まる所も入力の始まりも変えない
#[test]
fn ctrl_w_and_ctrl_u_stop_where_the_first_one_found_the_start() {
    check(&[
        // 最初の `Ctrl-W` までは、前の行へ戻った入力の始まりで止まる
        ("x ab\na|/", "R<BS><BS>Z<C-w><Esc>", "x a|b\na/"),
        ("x ab\na|/", "R<BS>Z<C-w><BS>Z<C-w><Esc>", "x| ab\na/"),
        ("x ab\n|a/", "R<C-w>Z<C-w><Esc>", "x| ab\na/"),
        ("x ab\nab|/", "R<BS><BS><C-w>Z<C-w><Esc>", "x| ab\nab/"),
        ("abcd|ef", "RX<C-w><BS><BS>PQR<C-w><Esc>", "a|bcdef"),
        // 回数で打ち直す
        ("x ab\na|/", "2R<BS>Z<C-w><Esc>", "x| ab\na/"),
        (
            "//\"q r\" ｆｏｏ\nx.] |-",
            "Sa<C-y><Esc>3R<BS>Z<C-w><Esc>",
            "//\"q r|\" ｆｏｏ\na/",
        ),
        // `.` で打ち直すと、打ったときと違う所で止まる
        (
            "abcd|ef\nabcdef",
            "RX<C-w><BS><BS>PQR<C-w><Esc>j$.",
            "abcdef\nabcP|Qf",
        ),
    ]);
}

/// 字下げの中の Backspace（`smarttab`）は、入力を始めた行の、始めた列より左を戻さずに動くだけ（Neovim と同じ）
#[test]
fn backspace_in_the_indent_does_not_restore_left_of_the_start() {
    check(&[
        ("    |abc", "R<BS><Tab><BS><Esc>", "|       abc"),
        ("    |abc", "R<BS><Tab>x<BS><BS><Esc>", "|       abc"),
        ("  |abc", "R<BS><BS><Tab><BS><Esc>", "|   abc"),
        ("x\n    |abc", "R<BS><BS><Tab><BS><Esc>", "x | \n    abc"),
    ]);
}
