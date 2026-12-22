//! 動き（モーション）

use crate::next::command::WordKind;
use crate::next::harness::Harness;
use crate::next::machine::Taken;
use crate::next::text::VimText;
use crate::text::StringText;

#[test]
fn hjkl() {
    let mut vim = Harness::new("a|bc\ndef\ng");
    vim.keys("l");
    assert_eq!(vim.marked(), "ab|c\ndef\ng");
    vim.keys("l");
    assert_eq!(vim.marked(), "ab|c\ndef\ng", "行末を越えない");
    assert_eq!(vim.last, Taken::Failed);
    vim.keys("j");
    assert_eq!(vim.marked(), "abc\nde|f\ng");
    vim.keys("j");
    assert_eq!(vim.marked(), "abc\ndef\n|g");
    vim.keys("k");
    assert_eq!(vim.marked(), "abc\nde|f\ng", "元の列を覚えている");
    vim.keys("hhh");
    assert_eq!(vim.marked(), "abc\n|def\ng", "行頭を越えない");
}

#[test]
fn motion_with_count() {
    let mut vim = Harness::new("|1\n2\n3\n4\n5");
    vim.keys("3j");
    assert_eq!(vim.marked(), "1\n2\n3\n|4\n5");
    vim.keys("10k");
    assert_eq!(vim.marked(), "|1\n2\n3\n4\n5");
}

#[test]
fn line_start_and_end() {
    let mut vim = Harness::new("  ab|cd\nxy");
    vim.keys("0");
    assert_eq!(vim.marked(), "|  abcd\nxy");
    vim.keys("$");
    assert_eq!(vim.marked(), "  abc|d\nxy");
    vim.keys("j");
    assert_eq!(vim.marked(), "  abcd\nx|y", "$ のあとは行末を保つ");
    vim.keys("k^");
    assert_eq!(vim.marked(), "  |abcd\nxy");
}

#[test]
fn gg_and_upper_g() {
    let mut vim = Harness::new("a\n  b\nc|c\nd");
    vim.keys("gg");
    assert_eq!(vim.marked(), "|a\n  b\ncc\nd");
    vim.keys("G");
    assert_eq!(vim.marked(), "a\n  b\ncc\n|d");
    // 列を保つ（Neovim の既定 `nostartofline`）。短い行で丸めても、保ちたい列は覚えている
    vim.keys("2G");
    assert_eq!(vim.marked(), "a\n | b\ncc\nd");
    vim.keys("3gg");
    assert_eq!(vim.marked(), "a\n  b\nc|c\nd");
}

/// 改行で終わるテキストの後ろの空の行は、行に数えない（Neovim と同じ）
#[test]
fn the_empty_line_after_the_final_newline_is_not_a_line() {
    let mut vim = Harness::new("|a\nb\n");
    vim.keys("G");
    assert_eq!(vim.marked(), "a\n|b\n");
    vim.keys("j");
    assert_eq!(vim.marked(), "a\n|b\n");
    assert_eq!(vim.last, Taken::Failed);
}

#[test]
fn word_motion() {
    let mut vim = Harness::new("|foo.bar  baz\n\nqux");
    vim.keys("w");
    assert_eq!(vim.marked(), "foo|.bar  baz\n\nqux");
    vim.keys("w");
    assert_eq!(vim.marked(), "foo.|bar  baz\n\nqux");
    vim.keys("w");
    assert_eq!(vim.marked(), "foo.bar  |baz\n\nqux");
    vim.keys("w");
    assert_eq!(vim.marked(), "foo.bar  baz\n|\nqux", "空の行で止まる");
    vim.keys("w");
    assert_eq!(vim.marked(), "foo.bar  baz\n\n|qux");
    vim.keys("b");
    assert_eq!(vim.marked(), "foo.bar  baz\n|\nqux");
    vim.keys("bb");
    assert_eq!(vim.marked(), "foo.|bar  baz\n\nqux");
    vim.keys("e");
    assert_eq!(vim.marked(), "foo.ba|r  baz\n\nqux");
    vim.keys("e");
    assert_eq!(vim.marked(), "foo.bar  ba|z\n\nqux");
}

/// テキストの端での `w` `e` `b`: 最後の単語の `w` `e` は最後の文字へ動いて成功し、最後の文字からは失敗する。
/// 最初の単語の `b` は頭へ（Neovim と同じ）
#[test]
fn word_motions_stop_at_the_ends_of_the_text() {
    let mut vim = Harness::new("foo |bar");
    vim.keys("w");
    assert_eq!(vim.marked(), "foo ba|r");
    assert_eq!(vim.last, Taken::Done, "最後の単語の `w` は成功");
    vim.keys("w");
    assert_eq!(vim.last, Taken::Failed, "最後の文字の `w` は失敗");
    vim.keys("e");
    assert_eq!(vim.marked(), "foo ba|r");
    assert_eq!(vim.last, Taken::Failed, "最後の文字の `e` は失敗");
    let mut vim = Harness::new("foo |bar");
    vim.keys("b");
    assert_eq!(vim.marked(), "|foo bar");
    let mut vim = Harness::new("  |foo");
    vim.keys("b");
    assert_eq!(vim.marked(), "|  foo", "頭の空白の上で止まる");
}

/// 終わりの空の行の 1 つ上の空の行からの `w` は、終わりの空の行へ動く（最後の行から進むときだけ失敗する。Neovim と同じ）
#[test]
fn word_forward_from_an_empty_line_reaches_the_empty_last_line() {
    let mut vim = Harness::new("|\n\n");
    vim.keys("w");
    assert_eq!(vim.marked(), "\n|\n");
    assert_eq!(vim.last, Taken::Done);
}

/// 行末からの `w` は、次の行の字下げを飛ばして最初の単語へ（空の行でだけ止まる）
#[test]
fn word_forward_skips_the_indent_of_the_next_line() {
    let mut vim = Harness::new("|foo\n  bar");
    vim.keys("w");
    assert_eq!(vim.marked(), "foo\n  |bar");
}

/// `^` は、空白だけの行では最後の空白へ
#[test]
fn first_non_blank_on_a_blank_line_is_its_last_character() {
    let mut vim = Harness::new("|a\n   \nb");
    vim.keys("j^");
    assert_eq!(vim.marked(), "a\n  | \nb");
}

/// 2 行目より後ろでも、`h` は前の文字（複数バイト）の頭へ
#[test]
fn moving_left_over_multibyte_characters_on_a_later_line() {
    let mut vim = Harness::new("a\nあい|う");
    vim.keys("h");
    assert_eq!(vim.marked(), "a\nあ|いう");
    vim.keys("h");
    assert_eq!(vim.marked(), "a\n|あいう");
}

#[test]
fn japanese_word_motion() {
    let mut vim = Harness::new("|これはテスト用の文章");
    vim.keys("w");
    assert_eq!(vim.marked(), "これは|テスト用の文章");
    vim.keys("w");
    assert_eq!(vim.marked(), "これはテスト|用の文章");
    vim.keys("e");
    assert_eq!(
        vim.marked(),
        "これはテスト用|の文章",
        "1 文字の単語からは次の単語の末尾へ"
    );
}

/// 頭から `w` で止まる所の文字を、テキストの終わりまで順に集める
fn word_starts(text: &str) -> Vec<String> {
    let source = StringText::new(text);
    let text = VimText::new(&source);
    let mut starts = Vec::new();
    let mut offset = 0;
    while offset < text.len() {
        starts.push(text.substring(offset..text.next(offset)));
        offset = text.word_forward(offset, WordKind::Word);
    }
    starts
}

/// 文字の種類（英数字・ひらがな・カタカナ・漢字・記号）が変わる所で単語が切れる
#[test]
fn words_break_where_the_kind_of_character_changes() {
    assert_eq!(
        word_starts("aかbカcｶd漢e、f"),
        ["a", "か", "b", "カ", "c", "ｶ", "d", "漢", "e", "、", "f"]
    );
}

/// 全角の英数字は英数字と、全角の記号は記号と、全角の空白・ノーブレークスペースは空白と同じ種類（Vim と同じ）
#[test]
fn wide_characters_belong_to_the_same_kinds_as_narrow_ones() {
    assert_eq!(word_starts("ａｂｃabc、!x"), ["ａ", "、", "x"]);
    assert_eq!(word_starts("あ　い\u{a0}う"), ["あ", "い", "う"]);
}

/// `々` `〆` `〇` は漢字と同じ種類（「人々」を 1 つの単語にする）
#[test]
fn iteration_mark_belongs_to_kanji() {
    assert_eq!(word_starts("人々は〇〇"), ["人", "は", "〇"]);
}

#[test]
fn moves_over_emoji_one_char_at_a_time() {
    let mut vim = Harness::new("|a😀b");
    vim.keys("l");
    assert_eq!(vim.marked(), "a|😀b");
    vim.keys("l");
    assert_eq!(vim.marked(), "a😀|b");
    vim.keys("h");
    assert_eq!(vim.marked(), "a|😀b");
}

#[test]
fn find_and_repeat() {
    let mut vim = Harness::new("|a-b-c-d");
    vim.keys("f-");
    assert_eq!(vim.marked(), "a|-b-c-d");
    vim.keys(";");
    assert_eq!(vim.marked(), "a-b|-c-d");
    vim.keys(",");
    assert_eq!(vim.marked(), "a|-b-c-d");
    let mut vim = Harness::new("a|-b-c-d-e");
    vim.keys("2t-");
    assert_eq!(vim.marked(), "a-b-|c-d-e");
    // `;` で `t` を繰り返すと、すぐ隣の文字は飛ばす（Neovim の既定の 'cpoptions'）
    vim.keys(";");
    assert_eq!(vim.marked(), "a-b-c-|d-e");
}

/// 空の行で `,` `;` が繰り返す `t` は、隣の文字を飛ばすときに次の行へ出ない（失敗する）
#[test]
fn repeating_till_on_an_empty_line_stays_on_the_line() {
    let mut vim = Harness::new("|\nab(\n");
    vim.keys("T(,");
    assert_eq!(vim.marked(), "|\nab(\n");
    assert_eq!(vim.last, Taken::Failed);
}

#[test]
fn matching_bracket_and_percent() {
    let mut vim = Harness::new("|f(a[b]c)\nx\ny\nz");
    vim.keys("%");
    assert_eq!(vim.marked(), "f(a[b]c|)\nx\ny\nz");
    vim.keys("%");
    assert_eq!(vim.marked(), "f|(a[b]c)\nx\ny\nz");
    vim.keys("50%");
    assert_eq!(vim.marked(), "f(a[b]c)\n|x\ny\nz");
}

#[test]
fn paragraphs() {
    let mut vim = Harness::new("|a\nb\n\nc\n\nd");
    vim.keys("}");
    assert_eq!(vim.marked(), "a\nb\n|\nc\n\nd");
    vim.keys("2}");
    assert_eq!(vim.marked(), "a\nb\n\nc\n\n|d");
    vim.keys("{");
    assert_eq!(vim.marked(), "a\nb\n\nc\n|\nd");
}

#[test]
fn marks_and_the_context_mark() {
    let mut vim = Harness::new("|abc\ndef\nghi");
    vim.keys("lmajG");
    assert_eq!(vim.marked(), "abc\ndef\ng|hi");
    vim.keys("`a");
    assert_eq!(vim.marked(), "a|bc\ndef\nghi");
    vim.keys("''");
    assert_eq!(vim.marked(), "abc\ndef\n|ghi");
    vim.keys("'b");
    assert_eq!(vim.messages, ["E20: Mark not set"]);
}

/// 印の列が、行の中の編集で幅の広い文字の途中に当たったら、その文字の頭へ寄せる（行の中の編集は印の列を
/// 動かさない。Neovim と同じ）
#[test]
fn a_mark_in_the_middle_of_a_wide_char_goes_to_its_start() {
    let mut vim = Harness::new("ab|cd");
    vim.keys("ma0sテ<Esc>`a");
    assert_eq!(vim.marked(), "|テbcd");
}

/// 印の行を消したら、印も消える（Neovim と同じ。前は消えた所の行へ寄せていた）
#[test]
fn a_mark_on_a_deleted_line_is_deleted() {
    let mut vim = Harness::new("a\nb|b\nc");
    vim.keys("madd`a");
    assert_eq!(vim.marked(), "a\n|c");
    assert_eq!(vim.messages, ["E20: Mark not set"]);
}

/// オペレータに渡した飛ぶ移動は、カーソルが動く前の位置に戻るなら（`y}`）、`''` を変えない（Neovim の
/// `checkpcmark`。Neovim で確かめた）
#[test]
fn an_operator_that_ends_where_it_started_keeps_the_context_mark() {
    let mut vim = Harness::new("|a\nb\n\nc");
    vim.keys("Gggjy}''");
    assert_eq!(vim.marked(), "a\nb\n\n|c");
}

/// 動かなかった飛ぶ移動も、ジャンプリストには前の位置を足す（`''` は変えない。Neovim で確かめた）。ここでは
/// 2 つめの `2gg` が足した 2 行目が、最初の `}` が足した 2 行目を捨てさせ、`2<C-o>` はたどれない
#[test]
fn a_jump_that_stays_still_adds_to_the_jump_list() {
    let mut vim = Harness::new("\n    - fo|o\n\n");
    vim.keys("}2gg2gg2<C-o>");
    assert_eq!(vim.marked(), "\n|    - foo\n\n");
    assert_eq!(vim.last, Taken::Failed);
}

/// 保つ列が短い行の終わりを越えていても、寄せたあとの位置が動く前と同じなら、`''` を変えない
#[test]
fn a_jump_that_stays_after_clamping_keeps_the_context_mark() {
    let mut vim = Harness::new("x\n  ab|c");
    vim.keys("gggg``");
    assert_eq!(vim.marked(), "x\n  ab|c");
}

#[test]
fn the_jump_list_goes_back_and_forth() {
    let mut vim = Harness::new("|a\nb\nc\nd");
    vim.keys("G");
    vim.keys("gg");
    vim.keys("<C-o>");
    assert_eq!(vim.marked(), "a\nb\nc\n|d");
    // 戻るときに今の位置を足し、同じ行の古い場所を消すので、`G` の前の 1 行目はもうない（Neovim と同じ）
    vim.keys("<C-o>");
    assert_eq!(vim.marked(), "a\nb\nc\n|d");
    assert_eq!(vim.last, Taken::Failed);
    vim.keys("<C-i>");
    assert_eq!(vim.marked(), "|a\nb\nc\nd");
}

/// `Ctrl-O` `Ctrl-I` は `''` を変えない。ジャンプリストの先端から戻るときだけ、戻る前の位置を `''` にも覚える
/// （Neovim で確かめた）
#[test]
fn going_through_the_jump_list_keeps_the_context_mark() {
    let mut vim = Harness::new("    |a\n\n");
    vim.keys("}<C-o>``");
    assert_eq!(vim.marked(), "    a\n|\n");
    let mut vim = Harness::new("    |a\n\n");
    vim.keys("}<C-o><C-i>``");
    assert_eq!(vim.marked(), "    a\n|\n");
    // 先端から戻っても、着いた所が戻る前の位置なら `''` は変えない
    let mut vim = Harness::new(",\n|\n");
    vim.keys("{}2<C-o>''");
    assert_eq!(vim.marked(), "|,\n\n");
}

/// ジャンプリストの行が消えてテキストの最後の行より後ろになったら、そこへは動かずに E19 で失敗する（たどった
/// 所は進める。Neovim で確かめた）
#[test]
fn a_jump_past_the_last_line_fails() {
    let mut vim = Harness::new("ab|cd\nx\n");
    vim.keys("2ggdG<C-o>");
    assert_eq!(vim.marked(), "ab|cd\n");
    assert_eq!(vim.last, Taken::Failed);
    assert_eq!(
        vim.messages.last().map(String::as_str),
        Some("E19: Mark has invalid line number")
    );
    vim.keys("<C-o>");
    assert_eq!(vim.marked(), "ab|cd\n");
    assert_eq!(vim.last, Taken::Failed);
}

#[test]
fn the_jump_list_keeps_one_place_per_line() {
    let mut vim = Harness::new("|a\nb\nc\nd");
    vim.keys("G2Ggg<C-o><C-o>");
    assert_eq!(vim.marked(), "a\nb\nc\n|d");
}

/// 動けない `gk`（最初の段）・`gj`（最後の段）も、保つ列へ動いてから失敗する（Neovim と同じ。保つ列と
/// カーソルの列が違うのは、`:g` で行頭へ動いたあとなど）
fn assert_screen_row_move_goes_to_the_kept_column(keys: &str) {
    let mut vim = Harness::new("abcd|efgh\n");
    vim.wrap_at(80);
    vim.keys(keys);
    assert_eq!(vim.marked(), "abcd|efgh\n", "{keys}");
    assert_eq!(vim.last, Taken::Failed, "{keys}");
}

#[test]
fn gk_on_the_first_row_goes_to_the_kept_column() {
    assert_screen_row_move_goes_to_the_kept_column(":g/a/s/q/r/<CR>gk");
}

#[test]
fn gj_on_the_last_row_goes_to_the_kept_column() {
    assert_screen_row_move_goes_to_the_kept_column(":g/a/s/q/r/<CR>gj");
}

#[test]
fn screen_rows_when_long_lines_wrap() {
    let mut vim = Harness::new("|abcdefgh\nxy");
    vim.wrap_at(3);
    vim.keys("gj");
    assert_eq!(vim.marked(), "abc|defgh\nxy");
    vim.keys("g$");
    assert_eq!(vim.marked(), "abcde|fgh\nxy");
    vim.keys("g0");
    assert_eq!(vim.marked(), "abc|defgh\nxy");
    vim.keys("2gj");
    assert_eq!(vim.marked(), "abcdefgh\n|xy");
}

cases! {
    ge_goes_to_the_end_of_the_word_before: "ab cd |ef", "ge" => "ab c|d ef";
    counted_ge_stops_at_the_start_of_the_text: "\nab |cd", "3ge" => "|\nab cd";
    ge_after_an_operator_takes_both_ends: " ab |cd", "d3ge" => "|d";
    plus_after_an_operator_fails_on_the_last_line: "a\n|b", "d+" => "a\n|b";
    minus_after_an_operator_fails_on_the_first_line: "|a\nb", "d-" => "|a\nb";
    minus_after_an_operator_takes_the_line_above: "a\nb\n|c", "d-" => "|a";
    counted_underscore_takes_the_lines_below: "|a\nb\nc", "d2_" => "|c";
    counted_underscore_fails_on_the_last_line: "a\n|b", "d2_" => "a\n|b";
    g_underscore_stays_on_a_blank_line: "a\n  |  ", "g_" => "a\n|    ";
    percent_of_the_lines_rounds_up: "|a\nb\nc", "50%" => "a\n|b\nc";
    percent_over_a_hundred_fails: "|a\nb\nc", "101%" => "|a\nb\nc";
    a_paragraph_motion_with_too_large_a_count_fails: "|a\n\nb\n\nc", "d9}" => "|a\n\nb\n\nc";
    a_failed_motion_in_visual_keeps_the_newline_selected: "x\n|abc\n", "v$wd" => "x\n|\n";
    a_macro_key_after_an_operator_only_cancels_it: "|ab\ncd", "d@jx" => "ab\n|d";
    ctrl_a_after_an_operator_only_cancels_it: "|5 a", "d<C-a>x" => "| a";
    gi_after_an_operator_only_cancels_it: "a|bcd", "dgix" => "a|cd";
}

/// 1 段 4 文字で折り返す画面でキーを押したあとのテキスト
fn on_rows_of_four(before: &str, keys: &str) -> String {
    let mut vim = Harness::new(before);
    vim.wrap_at(4);
    vim.keys(keys);
    vim.marked()
}

/// 短い段で手前に止まっても、保つ列は段を越えて残る
#[test]
fn screen_row_moves_keep_the_column_over_a_short_row() {
    assert_eq!(
        on_rows_of_four("abc|defghij\nklmnopqr", "gjgjgj"),
        "abcdefghij\nklm|nopqr"
    );
}

#[test]
fn gj_after_an_operator_deletes_up_to_the_same_column_of_the_next_row() {
    assert_eq!(on_rows_of_four("a|bcdefgh\nxy", "dgj"), "a|fgh\nxy");
}

#[test]
fn a_failed_gj_after_an_operator_changes_nothing() {
    assert_eq!(on_rows_of_four("abcde|f", "dgj"), "abcde|f");
}

#[test]
fn a_counted_gj_past_the_last_row_stops_on_the_last_row() {
    assert_eq!(on_rows_of_four("|abcdef", "9gj"), "abcd|ef");
}

// 最後に打つモードを抜けた所の印（`` `^ `` `'^`）。抜けたときのカーソルの前ではなく、打ち終わった所を指す
cases! {
    last_insert_mark_goes_after_the_typed_text: "a|bc def\n  ghi jkl\nmno", "wiXY<Esc>gg`^" => "abc XY|def\n  ghi jkl\nmno";
    last_insert_mark_with_a_quote_goes_to_the_line: "a|bc def\n  ghi jkl\nmno", "wiXY<Esc>G'^" => "|abc XYdef\n  ghi jkl\nmno";
    last_insert_mark_at_the_line_end_stops_on_the_last_character: "a|bc def\n  ghi jkl\nmno", "jAXY<Esc>gg`^" => "abc def\n  ghi jklX|Y\nmno";
    last_insert_mark_after_a_change: "a|bc def\n  ghi jkl\nmno", "wcwZ<Esc>G`^" => "abc |Z\n  ghi jkl\nmno";
    last_insert_mark_after_an_operator: "a|bc def\n  ghi jkl\nmno", "jAXY<Esc>ggd`^" => "abc de|Y\nmno";
    last_insert_mark_line_after_an_operator: "a|bc def\n  ghi jkl\nmno", "jAXY<Esc>ggd'^" => "mn|o";
    last_insert_mark_in_visual: "a|bc def\n  ghi jkl\nmno", "jAXY<Esc>ggv`^d" => "abc de|mno";
    last_insert_mark_cannot_be_set: "a|bc\ndef", "ix<Esc>jm^gg`^" => "ax|bc\ndef";
}
