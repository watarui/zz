//! Visual モード（`v` `V` `Ctrl-V`・`o` `O`・`gv`・`'<` `'>`・外からの選択・矩形・Visual のオペレータ）

use crate::mode::ModeKind;
use crate::text::TextSource as _;
use crate::vim::harness::Harness;
use crate::vim::machine::Taken;

/// 1 ケースから 1 つの `#[test]` を作る: 前のテキストでキーを押すと、あとのテキストになる（カーソルは `|`）。
/// 期待値は Neovim（`nvim --clean --headless`）で確かめた
macro_rules! like_neovim {
    ($($name:ident: $before:literal, $keys:literal => $after:literal;)*) => {
        $(
            #[test]
            fn $name() {
                let mut vim = Harness::new($before);
                vim.keys($keys);
                assert_eq!(vim.marked(), $after, "{:?} on {:?}", $keys, $before);
            }
        )*
    };
}

/// 矩形の行ごとの、選んだ文字列
fn block_texts(vim: &Harness) -> Vec<String> {
    vim.buffer
        .selections()
        .as_slice()
        .iter()
        .map(|selection| vim.buffer.text().slice(selection.start()..selection.end()))
        .collect()
}

// 入る・種類を替える・抜ける

#[test]
fn toggle_v_and_upper_v_and_esc() {
    let mut vim = Harness::new("a|b\ncd");
    vim.keys("vV");
    assert_eq!(vim.mode(), ModeKind::VisualLine);
    assert_eq!(vim.selected_text(), "ab\n");
    vim.keys("v");
    assert_eq!(vim.mode(), ModeKind::Visual);
    vim.keys("<Esc>");
    assert_eq!(vim.mode(), ModeKind::Normal);
    assert_eq!(vim.marked(), "a|b\ncd");
}

/// 違う種類のキーで種類を替え、同じ種類のキーで抜ける
#[test]
fn switch_between_the_kinds() {
    let mut vim = Harness::new("|ab\ncd");
    vim.keys("v<C-v>");
    assert_eq!(vim.mode(), ModeKind::VisualBlock);
    vim.keys("V");
    assert_eq!(vim.mode(), ModeKind::VisualLine);
    vim.keys("<C-v><C-v>");
    assert_eq!(vim.mode(), ModeKind::Normal);
}

#[test]
fn visual_select_and_delete() {
    let mut vim = Harness::new("a|bcd");
    vim.keys("vl");
    assert_eq!(vim.selected_text(), "bc");
    vim.keys("d");
    assert_eq!(vim.marked(), "a|d");
    assert_eq!(vim.mode(), ModeKind::Normal);
    assert_eq!(vim.register('"').as_deref(), Some("bc"));
}

#[test]
fn visual_select_backward_and_yank() {
    let mut vim = Harness::new("abc|d");
    vim.keys("vhh");
    assert_eq!(vim.selected_text(), "bcd");
    vim.keys("y");
    assert_eq!(vim.marked(), "a|bcd");
    assert_eq!(vim.register('"').as_deref(), Some("bcd"));
}

/// Visual のカーソルは、選択の動く側の端
#[test]
fn the_cursor_is_the_moving_end_of_the_selection() {
    let mut vim = Harness::new("a|bcd\nef");
    vim.keys("vl");
    assert_eq!(vim.marked(), "ab|cd\nef");
    vim.keys("o");
    assert_eq!(vim.marked(), "a|bcd\nef");
    vim.keys("<Esc>Vj");
    assert_eq!(vim.marked(), "abcd\ne|f");
    vim.keys("<Esc>");
    assert_eq!(vim.marked(), "abcd\ne|f");
}

/// Visual の `c` は選択を消す（打つモードに入るのは、あとのステップ）
#[test]
fn visual_c_deletes_the_selection() {
    let mut vim = Harness::new("|abc");
    vim.keys("vlc");
    assert_eq!(vim.marked(), "|c");
    assert_eq!(vim.register('"').as_deref(), Some("ab"));
}

// 端を入れ替える（`o` `O`）

#[test]
fn o_swaps_the_ends() {
    let mut vim = Harness::new("a|bcd");
    vim.keys("vlol");
    assert_eq!(vim.selected_text(), "c");
}

// 文字・行の Visual の `O` は `o` と同じ
like_neovim! {
    upper_o_swaps_the_ends_in_charwise_visual: "a|bcdef", "vllOhd" => "|ef";
    upper_o_twice_swaps_back: "ab|cdef", "vlOOd" => "ab|ef";
    upper_o_swaps_the_ends_in_linewise_visual: "a\n|b\nc\nd", "VjOkd" => "|d";
}

/// 矩形の `O` は同じ行のまま左右の角へ、`o` は向かいの角へ
#[test]
fn upper_o_in_a_block_moves_to_the_other_corner_on_the_same_line() {
    let mut vim = Harness::new("|abc\ndef");
    vim.keys("<C-v>jll");
    assert_eq!(vim.marked(), "abc\nde|f");
    vim.keys("O");
    assert_eq!(vim.marked(), "abc\n|def");
    assert_eq!(block_texts(&vim), ["abc", "def"]);
    vim.keys("o");
    assert_eq!(vim.marked(), "ab|c\ndef");
    assert_eq!(block_texts(&vim), ["abc", "def"]);
}

/// 矩形の `O` で、動く側の端が短い行にあって左右の列へ動けないなら、矩形を変えない（Neovim と同じ）
#[test]
fn upper_o_in_a_block_keeps_it_when_the_short_line_cannot_move() {
    let mut vim = Harness::new("\n    |ok!)");
    vim.keys("<C-v>3l{Od");
    assert_eq!(vim.marked(), "|\nk!)");
}

// 行の Visual

#[test]
fn visual_line_yank_and_put() {
    let mut vim = Harness::new("a|a\nbb\ncc");
    vim.keys("Vj");
    assert_eq!(vim.selected_text(), "aa\nbb\n");
    vim.keys("y");
    assert_eq!(vim.register('"').as_deref(), Some("aa\nbb\n"));
    vim.keys("Gp");
    assert_eq!(vim.text(), "aa\nbb\ncc\naa\nbb");
}

#[test]
fn visual_line_delete() {
    let mut vim = Harness::new("a\n|b\nc");
    vim.keys("Vd");
    assert_eq!(vim.marked(), "a\n|c");
}

// Vim の外で変わった選択（クリック・ドラッグ・すべてを選択）

#[test]
fn an_outside_selection_enters_visual() {
    let mut vim = Harness::new("|abcd");
    vim.select(1, 3);
    assert_eq!(vim.mode(), ModeKind::Visual);
    assert_eq!(vim.marked(), "ab|cd");
    assert_eq!(vim.selection(), (1, 3));
}

/// 下から上へ引いて選ぶと、動く側の端は選択の始まり。起点は終わりの文字
#[test]
fn a_selection_dragged_upward_moves_its_start() {
    let mut vim = Harness::new("|abc\ncd\nef");
    vim.select(8, 1);
    assert_eq!(vim.mode(), ModeKind::Visual);
    assert_eq!(vim.marked(), "a|bc\ncd\nef");
    assert_eq!(vim.selected_text(), "bc\ncd\ne");
    vim.keys("l");
    assert_eq!(vim.selection(), (8, 2));
}

/// 改行の上のクリックは、行の最後の文字（書記素クラスタは 1 文字）へ寄せる。空の行はそのまま
#[test]
fn a_click_on_the_newline_is_clamped() {
    let mut vim = Harness::new("|ab\n\né\u{301}\n");
    vim.select(2, 2);
    assert_eq!(vim.mode(), ModeKind::Normal);
    assert_eq!(vim.marked(), "a|b\n\né\u{301}\n");
    vim.select(3, 3);
    assert_eq!(vim.marked(), "ab\n|\né\u{301}\n");
    vim.select(8, 8);
    assert_eq!(vim.marked(), "ab\n\n|é\u{301}\n");
}

/// クリックで矩形を抜けても、`gv` で選び直せる
#[test]
fn a_click_leaves_a_block_and_gv_brings_it_back() {
    let mut vim = Harness::new("|\nab\ncd");
    vim.keys("<C-v>jjl");
    vim.select(2, 2);
    assert_eq!(vim.mode(), ModeKind::Normal);
    assert_eq!(vim.marked(), "\na|b\ncd");
    vim.keys("gv");
    assert_eq!(vim.mode(), ModeKind::VisualBlock);
    assert_eq!(vim.marked(), "\nab\nc|d");
}

// `$` と行の最後の文字からの `l` は改行まで（行の Visual でも。選ぶ行は同じで、そのあとの `h` `v` の結果が変わる）
like_neovim! {
    dollar_selects_the_newline: "|abc\ndefgh\nij", "v$d" => "|defgh\nij";
    l_from_the_last_character_reaches_the_newline: "|abc\ndefgh\nij", "llvlld" => "ab|defgh\nij";
    h_goes_back_from_the_newline: "|abc\ndefgh\nij", "v$hd" => "|\ndefgh\nij";
    esc_on_the_newline_lands_on_the_last_char: "|abc\ndefgh\nij", "v$<Esc>" => "ab|c\ndefgh\nij";
    esc_forgets_the_kept_column: "|abc\nabcdef\n", "v$<Esc>j" => "abc\nab|cdef\n";
    esc_forgets_the_column_kept_before_visual: "|abcdefgh\nab\nabcdefgh", "6ljv<Esc>j" => "abcdefgh\nab\na|bcdefgh";
    control_c_forgets_the_kept_column: "|abcdefgh\nab\nabcdefgh", "6ljv<C-c>j" => "abcdefgh\nab\na|bcdefgh";
    leaving_with_v_keeps_the_kept_column: "|abcdefgh\nab\nabcdefgh", "6ljvvj" => "abcdefgh\nab\nabcdef|gh";
    j_after_dollar_stays_on_the_newline: "|abc\ndefgh\nij", "v$jd" => "|ij";
    k_after_dollar_stays_on_the_newline: "|abc\ndefgh\nij", "jjv$kd" => "abc\ndefgh|j";
    dollar_then_block_stays_on_one_line: "|abc\ndefgh\nij", "v$<C-v>d" => "|\ndefgh\nij";
    dollar_in_visual_line_then_h: "ab|c\ndefgh\nij", "V$hd" => "de|fgh\nij";
    dollar_in_visual_line_then_v: "ab|c\ndefgh\nij", "V$vd" => "ab|defgh\nij";
    dollar_in_a_block_moved_up_to_a_short_line: "ab\nabcd|ef", "<C-v>k$d" => "a|b\nab";
    l_in_a_block_reaches_the_newline_column: "ab|c\ndefgh\nij", "<C-v>ljd" => "a|b\ndeh\nij";
    yank_of_a_block_to_the_line_end: "abcde|f\nabc\nxy", "<C-v>$jy" => "abc|def\nabc\nxy";
}

#[test]
fn yank_to_the_newline_takes_the_line_break() {
    let mut vim = Harness::new("|abc\ndefgh\nij");
    vim.keys("v$y");
    assert_eq!(vim.marked(), "|abc\ndefgh\nij");
    assert_eq!(vim.register('"').as_deref(), Some("abc\n"));
}

// 選び直す（`gv`）と、最後の選択の端（`'<` `'>`）

#[test]
fn gv_reselects_the_last_selection() {
    let mut vim = Harness::new("|abc def");
    vim.keys("vl<Esc>w");
    vim.keys("gv");
    assert_eq!(vim.mode(), ModeKind::Visual);
    assert_eq!(vim.marked(), "a|bc def");
    assert_eq!(vim.selected_text(), "ab");
}

/// Visual の中の `gv` は、今の選択と入れ替える（次の `gv` で戻る）
#[test]
fn gv_in_visual_swaps_with_the_current_selection() {
    let mut vim = Harness::new("|abc def");
    vim.keys("vl<Esc>wve");
    vim.keys("gv");
    assert_eq!(vim.selected_text(), "ab");
    vim.keys("gv");
    assert_eq!(vim.selected_text(), "def");
}

#[test]
fn gv_without_a_last_selection_fails() {
    let mut vim = Harness::new("|abc");
    vim.keys("gv");
    assert_eq!(vim.last, Taken::Failed);
    assert_eq!(vim.mode(), ModeKind::Normal);
}

/// `` `< `` `` `> `` は最後の選択の始まりと終わりの文字へ（上へ選んでいても、始まりはテキストの前の方）
#[test]
fn backtick_marks_go_to_the_ends_of_the_last_selection() {
    let mut vim = Harness::new("abc\nde|f\nghi");
    vim.keys("vkh<Esc>G");
    vim.keys("`<");
    assert_eq!(vim.marked(), "a|bc\ndef\nghi");
    vim.keys("`>");
    assert_eq!(vim.marked(), "abc\nde|f\nghi");
}

/// `'<` `'>` は最後の選択の始まりと終わりの行の、最初の空白でない文字へ
#[test]
fn quote_marks_go_to_the_lines_of_the_last_selection() {
    let mut vim = Harness::new("abc\n  de|f\nghi");
    vim.keys("vk<Esc>G");
    vim.keys("'>");
    assert_eq!(vim.marked(), "abc\n  |def\nghi");
    vim.keys("'<");
    assert_eq!(vim.marked(), "|abc\n  def\nghi");
}

// 大文字小文字・ずらす・つなぐ

#[test]
fn visual_tilde_u_and_upper_u_change_the_case() {
    let mut vim = Harness::new("|Hello World");
    vim.keys("ve~");
    assert_eq!(vim.marked(), "|hELLO World");
    assert_eq!(vim.mode(), ModeKind::Normal);
    let mut vim = Harness::new("He|llo World");
    vim.keys("vwU");
    assert_eq!(vim.marked(), "He|LLO World");
    vim.keys("vwu");
    assert_eq!(vim.marked(), "He|llo world");
    let mut vim = Harness::new("Hel|lo World\nFoo");
    vim.keys("Vju");
    assert_eq!(vim.marked(), "|hello world\nfoo");
}

/// Visual の `>` `<` の回数は、ずらす段数
#[test]
fn a_count_on_a_visual_shift_is_the_number_of_shifts() {
    let mut vim = Harness::new("|a\nb\nc");
    vim.keys("V3>");
    assert_eq!(vim.text(), "            a\nb\nc");
    vim.keys("V2<");
    assert_eq!(vim.text(), "    a\nb\nc");
}

#[test]
fn visual_join_puts_the_cursor_at_the_last_join() {
    let mut vim = Harness::new("|a\nb\nc\nd");
    vim.keys("VjjJ");
    assert_eq!(vim.marked(), "a b| c\nd");
    assert_eq!(vim.mode(), ModeKind::Normal);
    let mut vim = Harness::new("|a\n  b\nc\nd");
    vim.keys("vjgJ");
    assert_eq!(vim.marked(), "a|  b\nc\nd");
}

/// 最後の行だけを選んだ `J` は、つなぐ行がなくて失敗する
#[test]
fn visual_join_on_the_last_line_fails() {
    let mut vim = Harness::new("a\n|b");
    vim.keys("VJ");
    assert_eq!(vim.last, Taken::Failed);
    assert_eq!(vim.text(), "a\nb");
}

// 矩形

/// 短い行でも、動く前の列で幅を保つ。`$` なら行末まで
#[test]
fn a_block_keeps_its_columns_across_short_lines() {
    let mut vim = Harness::new("a|bcd\nefgh\nij");
    vim.keys("<C-v>");
    assert_eq!(vim.mode(), ModeKind::VisualBlock);
    vim.keys("ljj");
    assert_eq!(block_texts(&vim), ["bc", "fg", "j"]);
    vim.keys("$");
    assert_eq!(block_texts(&vim), ["bcd", "fgh", "j"]);
    vim.keys("<Esc>");
    assert_eq!(vim.mode(), ModeKind::Normal);
}

#[test]
fn block_delete_puts_the_pieces_in_the_register() {
    let mut vim = Harness::new("a|bcd\nefgh\nij");
    vim.keys("<C-v>ljjd");
    assert_eq!(vim.marked(), "a|d\neh\ni");
    assert_eq!(vim.register('"').as_deref(), Some("bc\nfg\nj"));
    let mut vim = Harness::new("|a,b\nc,d");
    vim.keys("<C-v>jx");
    assert_eq!(vim.marked(), "|,b\n,d");
}

/// 空の行 1 行だけの矩形は、消すものがないのでレジスタを変えない（空の行の `x` と同じ。Neovim と同じ）。何行か
/// あれば、空の行の矩形もレジスタに入れる
#[test]
fn deleting_a_block_on_one_empty_line_keeps_the_register() {
    let mut vim = Harness::new("|ab\n\n");
    vim.keys("ylj<C-v>dp");
    assert_eq!(vim.marked(), "ab\n|a\n");
    let mut vim = Harness::new("|ab\n\n\n");
    vim.keys("ylj<C-v>jd");
    assert_eq!(vim.register('"').as_deref(), Some("\n"));
}

/// 空の行 1 行だけの矩形に貼っても、消すものがないのでレジスタを変えない（Neovim と同じ）
#[test]
fn putting_over_a_block_on_one_empty_line_keeps_the_register() {
    let mut vim = Harness::new("|ab\n\n");
    vim.keys("ylj<C-v>pp");
    assert_eq!(vim.marked(), "ab\na|a\n");
}

/// 矩形を貼るとき、足りない行は増やす
#[test]
fn block_put_adds_missing_lines() {
    let mut vim = Harness::new("|xy\nzw");
    vim.keys("<C-v>jly");
    assert_eq!(vim.register('"').as_deref(), Some("xy\nzw"));
    vim.keys("jP");
    assert_eq!(vim.text(), "xy\nxyzw\nzw");
}

/// 最後の行の行末に矩形を貼ると、1 行目はその行末に、残りは足した行に入る（Neovim で確かめた）
#[test]
fn block_put_at_the_end_of_the_last_line_keeps_the_rows_in_order() {
    let mut vim = Harness::new("|ab\ncd\n");
    vim.keys("<C-v>jlyG$p");
    assert_eq!(vim.marked(), "ab\ncd|ab\n  cd\n");
}

/// 長さのそろわない矩形を貼ると、後ろに文字のある行は右を空白で埋めて、後ろの列をそろえる（幅は見た目の列で
/// 数える）
#[test]
fn block_put_pads_short_pieces_to_keep_the_columns() {
    let mut vim = Harness::new("|ab\nc\nXY\nXY");
    vim.keys("<C-v>j$yjjP");
    assert_eq!(vim.text(), "ab\nc\nabXY\nc XY");
    // 後ろに文字がなければ、空白を足さない
    let mut vim = Harness::new("|ab\nc\nXY\nXY");
    vim.keys("<C-v>j$yjj$p");
    assert_eq!(vim.text(), "ab\nc\nXYab\nXYc");
    let mut vim = Harness::new("|日本\n語\nXY\nXY");
    vim.keys("<C-v>j$yjjP");
    assert_eq!(vim.marked(), "日本\n語\n|日本XY\n語  XY");
}

/// 後ろに文字のない行に矩形を回数分貼るとき、埋めないのは最後の 1 つの後ろだけで、レジスタの文字列の後ろの空白は
/// 残す（Neovim で確かめた）
#[test]
fn counted_block_put_keeps_the_trailing_blanks_of_the_register() {
    let mut vim = Harness::new("| \n");
    vim.keys("<C-v>x2gp");
    assert_eq!(vim.marked(), " | \n");
    let mut vim = Harness::new("|a \nbcd\n");
    vim.keys("<C-v>j$dk2p");
    assert_eq!(vim.marked(), "|a  a \nbcdbcd\n");
}

/// 矩形の `p` に 1 行の文字列: 各行の矩形を同じ文字列で置き換え、消した矩形はレジスタへ
#[test]
fn putting_characters_over_a_block_replaces_each_line() {
    let mut vim = Harness::new("|TEXT\naaavvaaa\nbbbvvbbb\ncccvvccc");
    vim.keys("yej3l<C-v>ljjp");
    assert_eq!(vim.text(), "TEXT\naaaTEXTaaa\nbbbTEXTbbb\ncccTEXTccc");
    assert_eq!(vim.mode(), ModeKind::Normal);
    assert_eq!(vim.register('"').as_deref(), Some("vv\nvv\nvv"));
}

/// 長い行から短い行へ上がった矩形は、短い行の行末（改行の位置）から始まる
#[test]
fn putting_over_a_block_moved_up_to_a_short_line_starts_at_its_end() {
    let mut vim = Harness::new("|X\na\nabc");
    vim.keys("ylGll<C-v>kp");
    assert_eq!(vim.marked(), "X\na|X\naX");
}

/// 選択に貼ったあとの上下の移動は、選択を広げたときの列でなく、貼ったあとのカーソルの列を保つ（Neovim で
/// 確かめた）
#[test]
fn putting_over_a_selection_keeps_the_column_of_the_cursor_after_it() {
    let mut vim = Harness::new("|R\nabc\nde\nwxyz");
    vim.keys("yljjl<C-v>kgPjj");
    assert_eq!(vim.marked(), "R\naRc\ndR\nwx|yz");
    let mut vim = Harness::new("|R\nabcd\nefgh\nijkl");
    vim.keys("ylGllvkgPk");
    assert_eq!(vim.marked(), "R\nabc|d\nefRl");
}

/// 文字単位の選択に矩形を貼ると、選択を消したところに矩形として貼る（2 行目からは、消してつながった行の下の行の
/// 同じ列）。消したものは文字単位でレジスタに入る（Neovim で確かめた）
#[test]
fn putting_a_block_over_characters_puts_it_as_a_block() {
    let mut vim = Harness::new("|xy-z");
    vim.keys("<C-v>lyllvp");
    assert_eq!(vim.marked(), "xy|xyz");
    let mut vim = Harness::new("|ab\nxy-z");
    vim.keys("<C-v>jlyjllvp");
    assert_eq!(vim.marked(), "ab\nxy|abz\n  xy");
    vim.keys("$p");
    assert_eq!(vim.marked(), "ab\nxyabz|-\n  xy");
    let mut vim = Harness::new("|ab\nxy-z\nqrs");
    vim.keys("<C-v>jlyjllv$p");
    assert_eq!(vim.marked(), "ab\nxy|abqrs\n  xy");
}

/// 矩形に矩形を貼ると入れ替わる。選択のほうが高ければ、余った行は消すだけ
#[test]
fn putting_a_block_over_a_block_swaps_them() {
    let mut vim = Harness::new("|ab12\ncd34");
    vim.keys("<C-v>jly2l<C-v>jlp");
    assert_eq!(vim.marked(), "ab|ab\ncdcd");
    assert_eq!(vim.register('"').as_deref(), Some("12\n34"));
    let mut vim = Harness::new("|x\nab\ncd\nef");
    vim.keys("<C-v>yj<C-v>jjp");
    assert_eq!(vim.marked(), "x\n|xb\nd\nf");
}

/// 矩形に長さのそろわない矩形を貼ると、後ろに文字のある行は、選択の中でも下に足した行でも、いちばん広い行の幅
/// まで空白で埋める（Neovim で確かめた）
#[test]
fn putting_a_ragged_block_over_a_block_pads_its_rows() {
    let mut vim = Harness::new("|a\nbcd\nXY\nXY");
    vim.keys("<C-v>jlly2j<C-v>jp");
    assert_eq!(vim.marked(), "a\nbcd\n|a  Y\nbcdY");
    let mut vim = Harness::new("X\n| \n\n ");
    vim.keys("kylj<C-v>jpk<C-v>p");
    assert_eq!(vim.marked(), "| \n X\nX\n ");
}

/// 矩形の `P` はレジスタを変えない（同じものを続けて貼れる）
#[test]
fn putting_over_a_block_with_upper_p_keeps_the_register() {
    let mut vim = Harness::new("|X\nab\ncd");
    vim.keys("ylj<C-v>jP");
    assert_eq!(vim.marked(), "X\n|Xb\nXd");
    vim.keys("l<C-v>jP");
    assert_eq!(vim.marked(), "X\nX|X\nXX");
}

/// 矩形に行を貼ると、矩形を消して下に行として貼る
#[test]
fn putting_lines_over_a_block_puts_them_below() {
    let mut vim = Harness::new("|  line\nab\ncd");
    vim.keys("yyj<C-v>jp");
    assert_eq!(vim.marked(), "  line\nb\nd\n  |line");
    assert_eq!(vim.register('"').as_deref(), Some("a\nc"));
}

/// 矩形が最初の行の行末まで届き、その前に文字が残るなら、`P` でも行は最初の行の下に貼る（消したあとのカーソルが
/// 消した所より前に寄るので、Neovim は後ろへ貼る。Neovim で確かめた）
#[test]
fn putting_lines_before_a_block_at_the_line_end_puts_them_below_its_first_line() {
    let mut vim = Harness::new("|L\nab\ncd\nxy");
    vim.keys("yyjl<C-v>jP");
    assert_eq!(vim.marked(), "L\na\n|L\nc\nxy");
    let mut vim = Harness::new("|L\nab");
    vim.keys("yyjl<C-v>P");
    assert_eq!(vim.marked(), "L\na\n|L");
    // 矩形が行頭からなら上に貼る
    let mut vim = Harness::new("|L\na\ncd\nxy");
    vim.keys("yyj<C-v>jlP");
    assert_eq!(vim.marked(), "L\n|L\n\n\nxy");
}

/// 矩形に複数行の文字列を貼ると、矩形を消して左上から貼る
#[test]
fn putting_multiline_characters_over_a_block_puts_them_at_the_corner() {
    let mut vim = Harness::new("|a\nb\nxy\nzw");
    vim.keys("vjyjj<C-v>jp");
    assert_eq!(vim.marked(), "a\nb\n|a\nby\nw");
}

like_neovim! {
    // 1 行の文字列を矩形に貼ると、カーソルは最初の行の貼った最後の文字（`gp` はその後ろ）
    putting_characters_over_a_block_ends_on_the_last_put_character:
        "|TEXT\naaavvaaa\nbbbvvbbb", "yej3l<C-v>ljp" => "TEXT\naaaTEX|Taaa\nbbbTEXTbbb";
    gp_of_characters_over_a_block_goes_past_the_first_line:
        "|XY\nabc\nabc", "y$j<C-v>jgp" => "XY\nXY|bc\nXYbc";
    // 矩形の左の列に届かない行には貼らない（ちょうど届く行には貼る）
    putting_over_a_block_skips_lines_short_of_its_left_column:
        "|X\nabcd\na\nabcd", "ylj2l<C-v>jjp" => "X\nab|Xd\na\nabXd";
    putting_over_a_block_fills_lines_ending_at_its_left_column:
        "|X\nabc\nab\nabc", "ylj2l<C-v>jjp" => "X\nab|X\nabX\nabX";
    // 矩形のレジスタは、左の列に届かない行にも、空白で埋めて入れる
    a_block_put_over_a_taller_block_pads_a_short_line:
        "PQ\nRS\nTU\n  abc\nx\n  c|de", "gg0<C-v>jly4G^<C-v>jjp" => "PQ\nRS\nTU\n  |PQbc\nx RS\n  de";
    a_block_put_over_an_empty_line_pads_it:
        "PQ\nRS\nTU\n  abc\n\n  c|de", "gg0<C-v>jjly4G^<C-v>jjp" => "PQ\nRS\nTU\n  |PQbc\n  RS\n  TUde";
    gp_of_a_block_past_a_short_line:
        "PQ\nRS\nTU\n  abc\n\n  c|de", "gg0<C-v>jly4G^<C-v>jjgp" => "PQ\nRS\nTU\n  PQbc\n  R|S\n  de";
    // 選択より行の多い矩形は、残りを下の行の同じ列に入れる
    a_taller_block_put_over_a_block_continues_below:
        "|a1\nb2\nc3", "<C-v>jjyl<C-v>p" => "a|a\nbb2\ncc3";
    a_taller_block_put_with_upper_p_continues_below:
        "|a12\nb34\nc56", "<C-v>jjyl<C-v>jP" => "a|a2\nbb4\ncc56";
    // 行を `P` で貼ると、矩形を消して上に貼る
    putting_lines_over_a_block_with_upper_p_puts_them_above:
        "|  line\nab\ncd", "yyj<C-v>jP" => "  line\n  |line\nb\nd";
    gp_upper_of_lines_over_a_block_goes_below_the_put_lines:
        "|L\nab\ncd", "yyj<C-v>jgP" => "L\nL\n|b\nd";
}

/// 行単位の選択の `` `< `` は最初の行の頭、`` `> `` は最後の行の終わり（`gv` は抜けたときの位置に戻す）
#[test]
fn backtick_marks_of_a_linewise_selection_are_the_line_ends() {
    let mut vim = Harness::new("abc\nde|fgh\nij");
    vim.keys("Vk<Esc>G`<");
    assert_eq!(vim.marked(), "|abc\ndefgh\nij");
    vim.keys("`>");
    assert_eq!(vim.marked(), "abc\ndefg|h\nij");
    vim.keys("gv<Esc>");
    assert_eq!(vim.marked(), "ab|c\ndefgh\nij");
}

/// 矩形の `c` は行ごとに消し、それぞれの行の左の列にカーソルを置いて打つモードに入る
#[test]
fn block_c_deletes_each_piece() {
    let mut vim = Harness::new("|foo = 1\nbar = 2");
    vim.keys("<C-v>jllc");
    assert_eq!(vim.marked(), "| = 1\n| = 2");
    assert_eq!(vim.register('"').as_deref(), Some("foo\nbar"));
}

#[test]
fn block_replace_and_case() {
    let mut vim = Harness::new("|abc\ndef");
    vim.keys("<C-v>jlrX");
    assert_eq!(vim.marked(), "|XXc\nXXf");
    let mut vim = Harness::new("|abc\ndef");
    vim.keys("<C-v>jlU");
    assert_eq!(vim.text(), "ABc\nDEf");
    vim.keys("<C-v>j$~");
    assert_eq!(vim.text(), "abC\ndeF");
    vim.keys("<C-v>j$u");
    assert_eq!(vim.text(), "abc\ndef");
}

/// 矩形の `r` で、短い行へ上がった矩形はその行の行末から。短い行には置き換える文字がない
#[test]
fn block_replace_moved_up_to_a_short_line() {
    let mut vim = Harness::new("a\nab|c");
    vim.keys("<C-v>krX");
    assert_eq!(vim.marked(), "|a\naXX");
}

#[test]
fn block_shift_shifts_the_lines() {
    let mut vim = Harness::new("|a\nb\nc");
    vim.keys("<C-v>j>");
    assert_eq!(vim.text(), "    a\n    b\nc");
}

/// 矩形の `>` は、ちょうど矩形の左端で終わる行にも空白を足す（左端に届かない行と空の行は変えない）。カーソルは
/// 矩形の左上の角（Neovim で確かめた）
#[test]
fn block_shift_also_shifts_a_line_that_ends_at_the_left_edge() {
    let mut vim = Harness::new("ab\nab|c\nx");
    vim.keys("<C-v>k>");
    assert_eq!(vim.marked(), "ab|    \nab    c\nx");
    let mut vim = Harness::new("|\nab");
    vim.keys("<C-v>j>");
    assert_eq!(vim.marked(), "|\n    ab");
}

// 選択を行単位にする操作（`Y` `X`）と、つなげない `J`

like_neovim! {
    upper_y_in_charwise_visual_goes_to_the_line_start: "a|bc", "vY" => "|abc";
    upper_y_from_a_charwise_selection_going_down: "a|bc\nde\nfg", "vjY" => "|abc\nde\nfg";
    upper_y_from_a_charwise_selection_going_up: "a|bc\nde\nfg", "jvkY" => "a|bc\nde\nfg";
    upper_x_from_a_charwise_selection_takes_the_line_of_each_end: "|\n\n", "vjX" => "|";
    join_that_cannot_join_goes_to_the_start_of_the_lines: "x.] ba|r", "VJ" => "|x.] bar";
    join_that_cannot_join_goes_to_the_selection_start: "ab|c", "vhJ" => "a|bc";
    join_that_cannot_join_goes_to_the_top_left_corner: "    ok!) b|ar", "<C-v>^OJ" => "    |ok!) bar";
}

// 回数付きの `v` `V` `Ctrl-V`: 最後に選択へ当てたオペレータの選択の大きさに回数を掛けて選ぶ。まだなければ、回数の
// 文字か行を選ぶ

like_neovim! {
    counted_v_selects_the_characters: "|abcd efgh", "3vd" => "|d efgh";
    counted_v_stops_at_the_line_end: "a|bc\nd", "9vd" => "a|d";
    counted_upper_v_selects_the_lines: "|ab\ncd\nef\ngh", "3Vd" => "|gh";
    counted_block_selects_the_columns: "|abcd\nefgh", "2<C-v>jd" => "|cd\ngh";
    counted_v_multiplies_the_last_width: "|ab cd ef gh ij kl mn", "vlyw3vd" => "ab |gh ij kl mn";
    counted_v_takes_the_last_kind: "|abc\ndef\nghi\njkl\nmno\npqr", "Vjyj2vd" => "abc\n|pqr";
    counted_v_multiplies_the_last_lines: "|abc\ndef\nghi\njkl\nmno\npqr", "Vjyj2Vd" => "abc\n|pqr";
    counted_v_ends_at_the_last_column: "a|bcd\nefgh\nijkl\nmnop\nqrst", "vjyjj1vd" => "abcd\nefgh\ni|op\nqrst";
    counted_v_multiplies_the_last_block: "|abcd\nefgh\nijkl\nmnop\nqrst", "<C-v>jlyjj2vd" => "abcd\nefgh\n|\n\n";
    counted_v_goes_to_the_line_end_again: "|abcd\nefgh\nijkl\nmnop\nqrst", "vj$yj1vd" => "abcd\n|mnop\nqrst";
    one_v_selects_the_same_size: "|ab cd ef gh", "vlyw1vd" => "ab | ef gh";
    one_v_without_a_last_selection: "|abc", "1vd" => "|bc";
    counted_v_forgets_nothing_after_esc: "|abcdefgh", "vlyvlll<Esc>01vd" => "|cdefgh";
    counted_v_after_a_linewise_operator: "|ab\ncd\nef", "vYj1vd" => "ab\n|ef";
    dot_after_a_counted_v_multiplies_again: "|abcdefghijklmnopqrstuvwxyz0123456789", "vly3vd." => "|yz0123456789";
    dot_after_a_counted_v_and_a_motion: "|abcdefghijklmnopqrstuvwxyz0123456789", "3vld." => "|rstuvwxyz0123456789";
    counted_v_after_the_dot_of_a_counted_v: "|abcdefghijklmnopqrstuvwxyz0123456789", "3vd.1vd" => "|vwxyz0123456789";
    counted_v_after_a_command_line: "|abcdefghij", "vl:s/a/b/<CR>2vd" => "|efghij";
    counted_v_after_a_dot: "|abcdefghijklmnop", "vld.1vd" => "|ghijklmnop";
}

// 動けないモーションのあと・短い行へ動いたあとの、保ちたい列

like_neovim! {
    counted_v_forgets_the_kept_column: "|abcd\nef\n", "jk2v>" => " |   abcd\nef\n";
    counted_upper_v_keeps_the_column_over_a_shorter_line:
        "abcdefgh ijklmn opq\n    end. abcdefg h|ij\n-7\n", "2Vd" => "abcdefgh ijklmn op|q\n";
    a_tab_at_the_moving_front_end_keeps_its_first_column:
        "\ta b\n    c d x|e\n  \n", "Vk^hX" => "|  \n";
    moving_down_from_a_tab_at_the_front_end_goes_to_its_first_column:
        "a\n\tb b\n    c d x|e\n  \n", "vk0jd" => "a\n\tb b\n|\n  \n";
}

// 最後の行の空の矩形に、行の多い矩形を貼る

like_neovim! {
    a_taller_block_put_over_an_empty_last_line_keeps_the_order:
        "|a\n", "] <C-v>jlyj<C-v>p" => "a\n|a\n\n";
}
