//! キーで打った `:` から当てる Ex コマンド（`:s` `:&` `&` `:g` `:v` `:norm` `@:`）と、編集に合わせて動く印。
//! 期待値は Neovim（`nvim --clean --headless`、`shiftwidth=4 tabstop=4 expandtab`）で確かめたもの。パターンは
//! zz の書き方（`regex` crate）

use proptest::prelude::*;

use crate::mode::ModeKind;
use crate::user_text::UserText;
use crate::vim::ex::{AppRequest, Overwrite, TabRequest};
use crate::vim::harness::Harness;
use crate::vim::machine::{Editing, Taken};
use crate::vim::mark::Mark;
use crate::vim::state::Highlight;
use crate::vim::step::Effect;

/// 覚えている直前の Ex（`":`）
fn last_ex(vim: &Harness) -> Option<&str> {
    vim.vim.memory.last_ex.as_ref().map(UserText::as_str)
}

/// Shell への頼みのうち、コマンドラインを開く・閉じる頼みを除いたもの
fn app_effects(vim: &Harness) -> Vec<&Effect> {
    vim.effects
        .iter()
        .filter(|effect| {
            !matches!(
                effect,
                Effect::OpenCommandLine { .. } | Effect::CloseCommandLine
            )
        })
        .collect()
}

/// `marked` のテキストで `keys` を打った Harness
fn after(marked: &str, keys: &str) -> Harness {
    let mut vim = Harness::new(marked);
    vim.keys(keys);
    vim
}

// 行を追う: `:g` の中の編集が、まだ流していない行の番号を直す

cases! {
    global_move_to_the_top_reverses_the_lines: "|a\nb\nc\nd", ":g/^/m0<CR>" => "|d\nc\nb\na";
    global_move_of_the_matching_lines_to_the_top: "|1\nx2\n3\nx4", ":g/x/m0<CR>" => "|x4\nx2\n1\n3";
    global_join_skips_the_joined_lines: "|x1\nx2\nx3\nx4", ":g/x/j<CR>" => "x1 x2\n|x3 x4";
    global_copy_below_skips_the_copies: "|x1\na\nx2\nb", ":g/x/t.<CR>" => "x1\nx1\na\nx2\n|x2\nb";
    global_normal_follows_the_lines_it_opens: "|x1\na\nx2\nb", ":g/x/norm Onew<CR>" => "new\nx1\na\nne|w\nx2\nb";
}

// 例

#[test]
fn a_ranged_delete_is_undone_at_once() {
    let mut vim = after("|a\nb\nc\nd", ":2,3d<CR>");
    assert_eq!(vim.marked(), "a\n|d");
    vim.keys("u");
    assert_eq!(vim.text(), "a\nb\nc\nd");
}

#[test]
fn substitute_on_every_line_says_how_many() {
    let vim = after("|a a\na", ":%s/a/b/g<CR>");
    assert_eq!(vim.marked(), "b b\n|b");
    assert_eq!(vim.messages, ["3 substitutions on 2 lines"]);
}

#[test]
fn a_global_move_is_undone_at_once() {
    let mut vim = after("|1\nx2\n3\nx4", ":g/x/m0<CR>");
    assert_eq!(vim.text(), "x4\nx2\n1\n3");
    vim.keys("u");
    assert_eq!(vim.text(), "1\nx2\n3\nx4");
}

cases! {
    normal_on_every_line: "|a\nb", ":%norm Ax<CR>" => "ax\nb|x";
}

#[test]
fn write_asks_the_app_and_keeps_the_text() {
    let vim = after("|a", ":w<CR>");
    assert_eq!(
        app_effects(&vim),
        [&Effect::App(AppRequest::Write(Overwrite::Unforced))]
    );
    assert_eq!(vim.marked(), "|a");
}

/// マクロの中の `:w` のあとでテキストが変わったら、頼んだときのテキストを添える
#[test]
fn a_write_in_a_macro_carries_the_text_of_that_moment() {
    let mut vim = after("|a\nb\nc", "qq:w<CR>ddq");
    vim.keys("@q");
    let effects = app_effects(&vim);
    let asked = effects.iter().rev().find_map(|effect| match effect {
        Effect::AppAsOf { request, asked } => Some((request, asked.text().rope().to_string())),
        _ => None,
    });
    assert_eq!(
        asked,
        Some((&AppRequest::Write(Overwrite::Unforced), "b\nc".to_string()))
    );
    assert_eq!(vim.text(), "c");
}

/// マクロの最後の `:w` は、いつもの `:w` と同じ頼みになる
#[test]
fn a_write_at_the_end_of_a_macro_asks_like_a_typed_one() {
    let mut vim = after("|a\nb\nc", "qqdd:w<CR>q");
    vim.keys("@q");
    assert_eq!(
        app_effects(&vim).last(),
        Some(&&Effect::App(AppRequest::Write(Overwrite::Unforced)))
    );
}

#[test]
fn read_only_refuses_a_delete_and_goes_back_to_normal() {
    let mut vim = Harness::new("|a\nb");
    vim.editing = Editing::Blocked;
    vim.keys(":d<CR>");
    assert_eq!(vim.marked(), "|a\nb");
    assert_eq!(vim.mode(), ModeKind::Normal);
    assert_eq!(vim.last, Taken::Blocked);
}

// 置換

cases! {
    substitute_the_first_match_on_the_cursor_line: "|a a\na", ":s/a/b/<CR>" => "|b a\na";
    substitute_lands_on_the_first_non_blank_of_the_last_changed_line: "|a\n  a\nb", ":%s/a/b/<CR>" => "b\n  |b\nb";
    substitute_with_a_group: "|ab", ":s/(a)(b)/\\2\\1/<CR>" => "|ba";
    substitute_with_the_whole_match: "|ab", ":s/a/<&>/<CR>" => "|<a>b";
    substitute_with_an_escaped_ampersand: "|ab", ":s/a/\\&/<CR>" => "|&b";
    substitute_with_a_line_break_goes_to_the_new_line: "|ab", ":s/a/\\r/<CR>" => "\n|b";
    substitute_with_an_upper_case_word: "|bla bla", ":s/\\w+/\\u\\0/g<CR>" => "|Bla Bla";
    substitute_with_a_tilde_puts_a_tilde: "|ab", ":s/b/x/<CR>:s/a/~/<CR>" => "|~x";
    substitute_with_an_empty_pattern_uses_the_last_search: "|ab ab", "/b<CR>:s//x/<CR>" => "|ax ab";
    substitute_without_a_replacement_deletes: "|ab", ":s/a<CR>" => "|b";
    substitute_ignores_case_by_default: "|A a", ":s/a/b/<CR>" => "|b a";
    substitute_with_an_upper_case_letter_respects_case: "|a A", ":s/A/b/<CR>" => "|a b";
    substitute_respects_case_without_ignorecase: "|A a", ":set noic<CR>:s/a/b/<CR>" => "|A b";
    substitute_ignores_case_without_smartcase: "|a A", ":set nosmartcase<CR>:s/A/b/<CR>" => "|b A";
    substitute_with_the_i_flag_ignores_case: "|a A", ":set noic<CR>:s/A/b/i<CR>" => "|b A";
    substitute_in_the_last_selection: "|a\na\na", "Vj<Esc>:'<,'>s/a/b/<CR>" => "b\n|b\na";
    substitute_from_visual: "|a\na\na", "Vj:s/a/b/<CR>" => "b\n|b\na";
}

/// `before` で `:input` を打つと、テキストが `after` になる（カーソルは見ない）
macro_rules! substitutes {
    ($($name:ident: $before:literal, $input:literal => $after:literal;)*) => {
        $(
            #[test]
            fn $name() {
                assert_eq!(after($before, &format!(":{}<CR>", $input)).text(), $after, ":{}", $input);
            }
        )*
    };
}

substitutes! {
    substitute_without_g_replaces_the_first_on_each_line: "|a-a\na-a", "%s/a/X/" => "X-a\nX-a";
    substitute_on_a_range: "a\n|a\na\na", "3,4s/a/Y/" => "a\na\nY\nY";
    substitute_with_groups_and_another_delimiter: "|key=value", r"s#(\w+)=(\w+)#\2: \1 (&)#" => "value: key (key=value)";
    substitute_with_an_escaped_delimiter: "|a/b", r"s/\//-/" => "a-b";
    substitute_with_special_characters_in_the_replacement: "|ab$", r"s/(a)(b)/\2-&-\&-$/" => "b-ab-&-$$";
    // 空にも一致するパターン（Neovim 0.13 と同じ規則。空でない一致のすぐ後ろの空の一致は飛ばし、一致のあとで
    // 行末に着いたら行末の空の一致は置き換えない）
    substitute_empty_matches_around_a_run: "|baaac", "s/a*/X/g" => "XbXc";
    substitute_empty_matches_at_the_end: "|baaacaa", "s/a*/X/g" => "XbXcX";
    substitute_an_empty_match_of_the_whole_line: "|aaa", "s/a*/X/g" => "X";
    substitute_empty_matches_between_chars: "|abc", "s/x*/-/g" => "-a-b-c";
    substitute_empty_matches_between_wide_chars: "|あい", "s/x*/-/g" => "-あ-い";
    substitute_empty_matches_after_a_match: "|a,b", "s/,*/-/g" => "-a-b";
    substitute_empty_matches_around_two_runs: "|abba", "s/b*/X/g" => "XaXa";
    substitute_optional_matches: "|aXbX", "s/X?/-/g" => "-a-b-";
    substitute_the_end_of_the_line: "|abc", "s/$/X/g" => "abcX";
    substitute_the_start_of_the_line: "|abc", "s/^/X/g" => "Xabc";
    substitute_on_an_empty_text: "|", "s/a*/X/g" => "X";
    substitute_the_first_empty_match_without_g: "|baaac", "s/a*/X/" => "Xbaaac";
    // 置換文字列の大文字・小文字の指定（`\u` `\l` `\U` `\L` `\e` `\E`）
    substitute_with_an_upper_case_first_letter: "|bla bla", r"s/\w+/\u\0/g" => "Bla Bla";
    substitute_with_lower_then_upper_first: "|BLA bla", r"s/\w+/\L\u\0/g" => "Bla Bla";
    substitute_with_a_lower_case_first_letter: "|FOO", r"s/FOO/\l&/" => "fOO";
    substitute_with_upper_case: "|foo bar", r"s/foo/\U&x/" => "FOOX bar";
    substitute_with_lower_case: "|FOO BAR", r"s/FOO BAR/\L&/" => "foo bar";
    substitute_one_char_change_wins_over_upper_then_lower: "|BLA bla", r"s/\w+/\u\L\0/g" => "Bla Bla";
    substitute_one_char_change_wins_over_upper: "|abc Abc", r"s/\w+/\U\l&/g" => "aBC aBC";
    substitute_case_changes_with_groups: "|ab", r"s/(a)(b)/\U\u\2\L\1X\eY/" => "BaxY";
    substitute_lower_first_then_upper: "|ab", r"s/(a)(b)/\l\U\2\1/" => "bA";
    substitute_upper_then_lower_first: "|ab", r"s/(a)(b)/\u\l\1\2/" => "ab";
    substitute_lower_then_upper_all: "|ab", r"s/(a)(b)/\L\U\1\2/" => "AB";
    substitute_capital_e_ends_the_change: "|foo bar", r"s/(foo) (bar)/\U\1\E-\2/" => "FOO-bar";
    substitute_small_e_ends_the_change: "|foo bar", r"s/(foo) (bar)/\U\1\e-\2/" => "FOO-bar";
    substitute_e_ends_a_one_char_change: "|abc", r"s/abc/\u\Ex&/" => "xabc";
    substitute_a_change_skips_an_empty_group: "|ab cd", r"s/(x*)a/\u\1b/" => "Bb cd";
    substitute_a_change_does_not_apply_to_a_tab: "|ab", r"s/a/\u\tz/" => "\tzb";
    substitute_a_change_does_not_apply_to_a_line_break: "|ab cd", r"s/a/\u\rz/" => "\nzb cd";
    substitute_a_change_starts_again_for_each_match: "|a b a", r"s/a/&\U/g" => "a b a";
    substitute_upper_case_one_char_to_one_char: "|ßtraße ǆ İx", r"s/\S+/\U&/g" => "ẞTRAẞE Ǆ İX";
    substitute_lower_case_one_char_to_one_char: "|ßtraße ǆ İX", r"s/\S+/\L&/g" => "ßtraße ǆ ix";
    substitute_upper_case_keeps_chars_without_one_char_upper: "|ŉ ﬀ ᾳ ᾀ", r"s/\S+/\U&/g" => "ŉ ﬀ ᾼ ᾈ";
    substitute_upper_case_full_width: "|ｆｏｏ", r"s/ｆｏｏ/\u&/" => "Ｆｏｏ";
}

#[test]
fn substitute_empty_matches_on_every_line_says_how_many() {
    let vim = after("|ab\n\ncd", ":%s/x*/-/g<CR>");
    assert_eq!(vim.text(), "-a-b\n-\n-c-d");
    assert_eq!(vim.messages, ["5 substitutions on 3 lines"]);
}

#[test]
fn substitute_of_one_match_says_nothing() {
    let vim = after("|a-a", ":s/a/X/<CR>");
    assert_eq!(vim.messages, Vec::<String>::new());
}

#[test]
fn substitute_of_two_matches_on_a_line_says_how_many() {
    let vim = after("|a-a", ":s/a/X/g<CR>");
    assert_eq!(vim.messages, ["2 substitutions on 1 line"]);
}

#[test]
fn double_ampersand_keeps_the_case_changes() {
    let vim = after("|a a\na a", ":s/a/\\U&y/g<CR>j:&&<CR>");
    assert_eq!(vim.marked(), "AY AY\n|AY AY");
}

// `:g` `:v` のパターンは、直前の置換のパターンにもなる（置換文字列とフラグは前の置換のまま。一致する行がなくても。
// Neovim と同じ）

cases! {
    ampersand_after_a_global_takes_its_pattern: "|ab\nb", ":s/a/X/<CR>:g/b/norm l<CR>&" => "Xb\n|X";
    // 直前の置換をくり返すときは、`$` で行末に保っていた列なら、置き換えた行の行末へ動く（Neovim と同じ）
    ampersand_after_a_dollar_goes_to_the_line_end: "|ab\n", ":s/^/x/<CR>$&" => "xxa|b\n";
    repeated_substitute_after_a_dollar_goes_to_the_line_end: "|ab\n", ":s/^/x/<CR>$:s<CR>" => "xxa|b\n";
    repeated_substitute_after_a_dollar_keeps_the_column: "|ab\nabcd\n", ":s/^/x/<CR>$&j" => "xxab\nabc|d\n";
    // 新しいパターンの `:s` は、`$` のあとも最初の空白でない文字へ動く
    substitute_after_a_dollar_goes_to_the_first_non_blank: "|ab\n", ":s/^/x/<CR>$:s/^/y/<CR>" => "|yxab\n";
    ampersand_after_a_global_without_a_match_takes_its_pattern: "|ab\nb", ":s/a/X/<CR>:g/q/norm l<CR>&" => "|Xb\nb";
    ampersand_after_a_vglobal_takes_its_pattern: "|ab\nc", ":s/a/X/<CR>:v/c/norm j<CR>&" => "Xb\n|X";
    double_ampersand_after_a_global_keeps_the_flags: "|aX\nx", ":s/a/Z/i<CR>:g/X/norm l<CR>j:&&<CR>" => "ZX\n|Z";
}

#[test]
fn ampersand_after_a_global_without_a_match_fails() {
    let vim = after("|ab\nb", ":s/a/X/<CR>:g/q/norm l<CR>&");
    assert_eq!(
        vim.messages.last().map(String::as_str),
        Some("E486: Pattern not found: q")
    );
    assert_eq!(vim.last, Taken::Failed);
}

#[test]
fn substitute_without_a_match_fails_with_e486() {
    let vim = after("|ab", ":s/x/y/<CR>");
    assert_eq!(vim.marked(), "|ab");
    assert_eq!(vim.messages, ["E486: Pattern not found: x"]);
    assert_eq!(vim.last, Taken::Failed);
}

#[test]
fn substitute_without_a_match_stops_a_macro() {
    let vim = after("|ab\nab", "qq:s/b/x/<CR>jq@q");
    assert_eq!(vim.text(), "ax\nax");
    let vim = after("|ab\nab\nab", "qq:s/b/x/<CR>jqgg@q@q");
    assert_eq!(
        vim.text(),
        "ax\nab\nab",
        "1 行目で見つからず、`j` を押さない"
    );
}

#[test]
fn an_empty_pattern_without_a_previous_search_fails_with_e35() {
    let vim = after("|a", ":s//x/<CR>");
    assert_eq!(vim.marked(), "|a");
    assert_eq!(vim.messages, ["E35: No previous regular expression"]);
}

#[test]
fn a_global_with_an_empty_pattern_without_a_previous_search_fails_with_e35() {
    let vim = after("|a", ":g//d<CR>");
    assert_eq!(vim.marked(), "|a");
    assert_eq!(vim.messages, ["E35: No previous regular expression"]);
}

#[test]
fn a_pattern_that_cannot_be_read_fails() {
    let vim = after("|a(", ":s/(/x/<CR>");
    assert_eq!(vim.marked(), "|a(");
    assert_eq!(vim.last, Taken::Failed);
    assert_eq!(vim.messages.len(), 1);
}

// `:s` のフラグの `i` `I` は、直前の検索に残らない（`n` は `ignorecase` と `smartcase` で探す。Neovim と同じ）

cases! {
    next_after_a_substitute_with_the_match_case_flag_ignores_case: "|ab\nAB", ":s/a/x/I<CR>n" => "xb\n|AB";
    next_after_a_substitute_with_the_ignore_case_flag_uses_smartcase: "|aB\nAB", ":s/B/x/i<CR>n" => "ax\nA|B";
}

/// `:s` のパターンは、直前の検索になる（`n` で探せる）
#[test]
fn next_finds_the_substitute_pattern() {
    let vim = after("|ab\nab\nab", ":s/b/x/<CR>n");
    assert_eq!(vim.marked(), "ax\na|b\nab");
}

#[test]
fn substitute_away_from_the_cursor_remembers_where_it_was() {
    let mut vim = after("a\nb|b\nc", ":3s/c/x/<CR>");
    assert_eq!(vim.marked(), "a\nbb\n|x");
    vim.keys("``");
    assert_eq!(vim.marked(), "a\nb|b\nx");
}

#[test]
fn substitute_that_ends_where_it_started_keeps_the_context_mark() {
    let vim = after("|a\nb\nc", "Ggg:s/a/x/<CR>");
    assert_eq!(
        vim.vim.memory.marks.context(),
        Some(Mark { line: 2, column: 0 })
    );
}

#[test]
fn repeat_substitute_drops_or_keeps_the_flags() {
    let mut vim = after("|a a\na a\na a", ":s/a/b/g<CR>");
    assert_eq!(vim.text(), "b b\na a\na a");
    vim.keys("j:&<CR>");
    assert_eq!(vim.text(), "b b\nb a\na a", ":& はフラグを引き継がない");
    vim.keys("j:&&<CR>");
    assert_eq!(vim.text(), "b b\nb a\nb b", ":&& はフラグを引き継ぐ");
}

#[test]
fn bare_substitute_repeats_the_last_one() {
    let vim = after("|x\nx", ":s/x/y/<CR>:2s<CR>");
    assert_eq!(vim.text(), "y\ny");
}

#[test]
fn ampersand_keeps_the_flags() {
    let vim = after("|a a\na a", ":s/a/b/g<CR>j&");
    assert_eq!(vim.marked(), "b b\n|b b");
}

#[test]
fn ampersand_with_a_count_repeats_on_the_lines_below() {
    let vim = after("|a\na\na\na", ":s/a/b/<CR>j3&");
    assert_eq!(vim.marked(), "b\nb\nb\n|b");
    assert_eq!(vim.messages, ["3 substitutions on 3 lines"]);
}

#[test]
fn ampersand_beyond_the_last_line_is_an_invalid_range() {
    let vim = after("|a\na", ":s/a/b/<CR>j3&");
    assert_eq!(vim.text(), "b\na");
    assert_eq!(vim.messages, ["E16: Invalid range"]);
}

#[test]
fn ampersand_without_a_previous_substitute_fails_with_e33() {
    let vim = after("|a", "&");
    assert_eq!(
        vim.messages,
        ["E33: No previous substitute regular expression"]
    );
    assert_eq!(vim.last, Taken::Failed);
}

#[test]
fn colon_ampersand_without_a_previous_substitute_fails_with_e33() {
    let vim = after("|a", ":&<CR>");
    assert_eq!(
        vim.messages,
        ["E33: No previous substitute regular expression"]
    );
}

#[test]
fn ampersand_keeps_the_case_changes() {
    let vim = after("|a\nb\na", ":s/a/\\u&x/<CR>jj&");
    assert_eq!(vim.marked(), "Ax\nb\n|Ax");
}

/// `:&` はフラグを捨てるので、`i` で読んだパターンも、設定で読み直す
#[test]
fn colon_ampersand_reads_the_pattern_with_the_options_again() {
    let vim = after("|A\nA", ":set noic<CR>:s/a/b/i<CR>j:&<CR>");
    assert_eq!(vim.text(), "b\nA");
    assert_eq!(vim.messages, ["E486: Pattern not found: a"]);
}

/// 置換は全部の行を 1 つの編集にまとめ、`u` 1 回で戻る
#[test]
fn a_substitute_on_many_lines_is_undone_at_once() {
    let mut vim = after("|a\na\na", ":%s/a/b/<CR>");
    vim.keys("u");
    assert_eq!(vim.text(), "a\na\na");
}

// `:g` と `:v`

cases! {
    global_delete: "|a\nx\nb\nx", ":g/x/d<CR>" => "a\n|b";
    vglobal_delete: "|a\nx\nb\nx", ":v/x/d<CR>" => "x\n|x";
    inverted_global_delete: "|a\nx\nb\nx", ":g!/x/d<CR>" => "x\n|x";
    global_delete_in_a_range: "x\n|a\nb", ":2,3g/./d<CR>" => "|x";
    global_delete_in_the_middle_keeps_the_line_before: "a\n|b\nc", ":2g/./d<CR>" => "a\n|c";
    global_substitute_goes_on_after_lines_without_a_match: "|xa\nxb\nc", ":g/x/s/a/y/<CR>" => "xy\n|xb\nc";
    global_normal_skips_the_rest_of_a_failed_line: "|xa\nxb\nxc", ":g/x/norm fbD<CR>" => "xa\nx\n|xc";
    global_with_another_delimiter: "|a\nx\nb", ":g#x#d<CR>" => "a\n|b";
    global_pattern_with_an_escaped_delimiter: "|a/b\nc", r":g/a\/b/d<CR>" => "|c";
    global_pattern_with_another_escaped_delimiter: "|a#b\nc", r":g#a\#b#d<CR>" => "|c";
    global_command_keeps_its_escaped_delimiters: "|a/b\nc", r":g/a\/b/s/a\/b/x/<CR>" => "|x\nc";
}

#[test]
fn global_delete_of_more_than_two_lines_says_how_many() {
    let vim = after("|a\nx\nb\nx\nx", ":g/x/d<CR>");
    assert_eq!(vim.messages, ["3 fewer lines"]);
}

#[test]
fn global_delete_of_every_line_says_there_are_no_lines() {
    let vim = after("|a\nb\nc\nd", ":g/^/d<CR>");
    assert_eq!(vim.messages, ["--No lines in buffer--"]);
}

#[test]
fn global_delete_stores_the_lines_in_the_unnamed_register() {
    let vim = after("|a\nx1\nb\nx2", ":g/x/d<CR>");
    assert_eq!(vim.register('"').as_deref(), Some("x2\n"));
}

#[test]
fn global_without_a_match_says_so_without_failing() {
    let vim = after("|a\nb", ":g/q/d<CR>");
    assert_eq!(vim.marked(), "|a\nb");
    assert_eq!(vim.messages, ["Pattern not found: q"]);
    assert_eq!(vim.last, Taken::Done);
}

#[test]
fn vglobal_where_every_line_matches_says_so() {
    let vim = after("|x\nx", ":v/x/d<CR>");
    assert_eq!(vim.marked(), "|x\nx");
    assert_eq!(vim.messages, ["Pattern found in every line: x"]);
}

/// `:g` の中の Ex のエラーは、残りの行を流さずに止める（Neovim と同じ）
#[test]
fn an_error_inside_global_stops_it() {
    let vim = after("|x1\nx2\nx3", ":g/x/.,.+1j<CR>");
    assert_eq!(vim.marked(), "x1 x2\n|x3");
    assert_eq!(vim.messages, ["E16: Invalid range"]);
}

/// `:g` の中では、行ごとの知らせ（置換の数など）を出さない
#[test]
fn global_says_nothing_for_each_line() {
    let vim = after("|xa a\nxa a", ":g/x/s/a/b/g<CR>");
    assert_eq!(vim.text(), "xb b\nxb b");
    assert_eq!(vim.messages, Vec::<String>::new());
}

#[test]
fn global_refuses_another_global() {
    let vim = after("|x", ":g/x/g/x/d<CR>");
    assert_eq!(vim.marked(), "|x");
    assert_eq!(vim.messages, ["Not allowed in :g: g/x/g/x/d"]);
}

#[test]
fn global_refuses_a_request_to_the_app() {
    let vim = after("|x", ":g/x/w<CR>");
    assert_eq!(app_effects(&vim), [] as [&Effect; 0]);
    assert_eq!(vim.messages, ["Not allowed in :g: g/x/w"]);
}

#[test]
fn a_global_normal_is_undone_at_once() {
    let mut vim = after("|x1\na\nx2\nb", ":g/x/norm Onew<CR>");
    vim.keys("u");
    assert_eq!(vim.text(), "x1\na\nx2\nb");
}

#[test]
fn global_remembers_where_it_started() {
    let mut vim = after("|a\nb\nc", ":g/c/s/c/y/<CR>");
    assert_eq!(vim.marked(), "a\nb\n|y");
    vim.keys("``");
    assert_eq!(vim.marked(), "|a\nb\ny");
}

// `:m` で移した行の印

cases! {
    a_mark_on_a_line_moved_up_follows_it: "|a\nabc\nc\n", "jllma:m0<CR>G`a" => "ab|c\na\nc\n";
    a_mark_on_a_line_moved_down_follows_it: "|a\nabc\nc\n", "jllma:m$<CR>gg`a" => "a\nc\nab|c\n";
    a_mark_inside_a_moved_range_keeps_its_line: "|a\nb\nc\nd\n", "jjma:2,3m0<CR>G'a" => "b\n|c\na\nd\n";
    a_mark_above_a_line_moved_up_is_pushed_down: "|a\nb\nc\n", "ma:3m0<CR>'a" => "c\n|a\nb\n";
    a_mark_below_a_line_moved_down_is_pulled_up: "|a\nb\nc\n", "jma:1m$<CR>'a" => "|b\nc\na\n";
    a_mark_outside_a_move_stays: "|a\nb\nc\n", "Gma:1m2<CR>'a" => "b\na\n|c\n";
    a_mark_on_a_last_line_without_a_newline_follows_the_move: "a\nb\n|c", "ma:m0<CR>G'a" => "|c\na\nb";
    marks_follow_a_global_move: "|a\nxb\nc\nxd\n", "jma:g/x/m0<CR>G'a" => "xd\n|xb\na\nc\n";
    the_last_selection_follows_a_move: "|a\nb\nc\nd\n", "jVj<Esc>:2,3m$<CR>gg`<" => "a\nd\n|b\nc\n";
    the_context_mark_below_a_line_moved_down_is_pulled_up: "a\nb\n|c\nd\n", "G:1m$<CR>''" => "b\n|c\nd\na\n";
    the_context_mark_on_the_moved_line_follows_it: "a\n|b\nc\nd\n", "G:2m0<CR>''" => "|b\na\nc\nd\n";
    a_jump_on_a_moved_line_follows_it: "a\nb\n|c\nd\n", "G:3m0<CR>G<C-o><C-o>" => "|c\na\nb\nd\n";
    last_insert_follows_a_move: "|a\nb\nc\n", "ix<Esc>:1m$<CR>gggiy<Esc>" => "b\nc\nx|ya\n";
}

// `:g` が終わったときに当てるもの

cases! {
    global_substitute_ends_on_the_first_non_blank_of_the_last_matched_line: "a\n|  b\n", ":g/^/s/a/x/<CR>" => "x\n  |b\n";
    global_substitute_ends_on_the_last_blank_of_a_blank_line: "xb\n|    \n", ":g/^/s/x/y/<CR>" => "yb\n   | \n";
    global_substitute_without_a_change_stays_at_the_line_start: "a\n|  b\n", ":g/^/s/q/x/<CR>" => "a\n|  b\n";
    global_normal_takes_the_kept_column_from_the_end_of_each_round: "abc\nabc\n|abc\n", ":g/a/norm l<CR>k" => "abc\na|bc\nabc\n";
    global_normal_keeps_the_column_after_deleting_lines: "b|ar\n  (b\nxyz(b\n", ":1,2g/b/norm dd<CR>j" => "x|yz(b\n";
    global_substitute_that_stops_at_an_invalid_range_ends_on_the_first_non_blank: "|xa\n  xb\n", ":g/x/.,+1s/a/y/<CR>" => "xy\n  |xb\n";
    global_that_ends_where_it_started_keeps_the_context_mark: "|  a\n", "m'$:g/^/s/$/Z/<CR>``" => "|  aZ\n";
    global_delete_that_ends_where_it_started_keeps_the_context_mark: "b\n  |a\nc\n", "Gkl:g/b/d<CR>``" => "  |a\nc\n";
    global_normal_checks_the_context_mark_after_its_first_command: "b\n|abc\nc\n", "3G2G:g/a/norm lh<CR>``" => "b\n|abc\nc\n";
    global_normal_that_deletes_the_starting_line_goes_back_to_the_older_context: "b\n|a\nc\n", "ggG:2<CR>:g/a/norm dd<CR>``" => "|b\nc\n";
}

// `:norm` と `@:`

cases! {
    normal_without_a_range_runs_at_the_cursor: "a\n|bc", ":norm x<CR>" => "a\n|c";
    normal_on_a_range: "|a\nb\nc\nd", ":2,3norm Ax<CR>" => "a\nbx\nc|x\nd";
    normal_skips_the_rest_of_a_failed_line: "|ab\nb", ":%norm fbD<CR>" => "a\n|b";
    normal_on_the_selected_lines: "|a\nb\nc", "Vj:norm x<CR>" => "\n|\nc";
    normal_with_a_bang: "|ab\nc", ":norm! x<CR>" => "|b\nc";
    normal_keeps_the_trailing_spaces: "|ab", ":norm Ax <CR>" => "abx| ";
    normal_skips_every_leading_space: "|ab", ":norm  ix<CR>" => "|xab";
    normal_with_a_bang_skips_every_leading_space: "|ab", ":norm!  ix<CR>" => "|xab";
    normal_on_a_range_keeps_the_trailing_spaces: "|ab\ncd", ":%norm Ax <CR>" => "abx \ncdx| ";
    global_normal_keeps_the_trailing_spaces: "|ab\ncd", ":g/a/norm Ax <CR>" => "abx| \ncd";
    repeat_the_last_ex: "|a\nb\nc\nd", ":norm Ax<CR>j@:j@@" => "ax\nbx\nc|x\nd";
    repeat_a_normal_from_visual_on_the_selected_lines: "|a\nb\nc\nd", "Vj:norm Ax<CR>G@:" => "axx\nbx|x\nc\nd";
    normal_on_a_range_keeps_the_kept_column: "abc|d\nx\nyyyy", ":1,2norm j<CR>" => "abcd\nx\nyyy|y";
    global_normal_keeps_the_kept_column: "abcd|ef\nx\nyyyyyy\nz\n", ":g/^[ax]/norm j<CR>" => "abcdef\nx\nyyyy|yy\nz\n";
    global_without_a_change_keeps_the_kept_column: "end. bar| 日本語\nbar\n", ":g/e./s/Foo/x/gI<CR>j" => "end. bar 日本語\nba|r\n";
    a_column_dropped_in_a_round_is_taken_from_the_next_line_start: "abcd|ef\nabcdef\nabcdef\nabcdef\n", ":1,2norm xj<CR>" => "bcdef\nbcdef\n|abcdef\nabcdef\n";
    a_macro_on_selected_lines_starts_from_the_line_start: "abcd|ef\nx\nyyyyyy\nz\n", "qqjqkVj@q" => "abcdef\nx\n|yyyyyy\nz\n";
}

/// `:norm` のキーは、打つモードの `jk` で抜けない（抜ける 2 文字は、押したキーだけで読む）。打ち終えたら Normal に戻る
#[test]
fn normal_does_not_leave_typing_on_jk() {
    let vim = after("|a", ":norm ijk<CR>");
    assert_eq!(vim.marked(), "j|ka");
    assert_eq!(vim.mode(), ModeKind::Normal);
}

#[test]
fn repeat_without_a_previous_ex_fails_with_e30() {
    let vim = after("|a\nb", "@:");
    assert_eq!(vim.messages, ["E30: No previous command line"]);
    assert_eq!(vim.last, Taken::Failed);
}

#[test]
fn a_normal_on_a_range_is_undone_at_once() {
    let mut vim = after("|a\nb\nc", ":%norm Ax<CR>");
    vim.keys("u");
    assert_eq!(vim.text(), "a\nb\nc");
}

/// `:norm` が押すキーは、記録しているマクロに入れない（記録に残るのは打った `:norm Ax<CR>`）
#[test]
fn keys_pressed_by_normal_stay_out_of_the_macro_being_recorded() {
    let vim = after("|a\nb\nc", "qq:norm Ax<CR>qj@q");
    assert_eq!(vim.marked(), "ax\nb|x\nc");
}

// 覚えるもの

#[test]
fn colon_register_holds_the_last_ex() {
    let vim = after("|a", ":s/a/b/<CR>");
    assert_eq!(last_ex(&vim), Some("s/a/b/"));
}

#[test]
fn colon_register_holds_an_ex_that_failed() {
    let vim = after("|a", ":zzz<CR>");
    assert_eq!(last_ex(&vim), Some("zzz"));
}

#[test]
fn colon_register_is_pasted() {
    let vim = after("|a", ":s/a/b/<CR>\":p");
    assert_eq!(vim.marked(), "bs/a/b|/");
}

#[test]
fn an_empty_colon_is_not_remembered() {
    let vim = after("|a", ":s/a/b/<CR>:<CR>");
    assert_eq!(last_ex(&vim), Some("s/a/b/"));
}

#[test]
fn registers_list_the_last_ex_and_the_last_search() {
    let vim = after("|ab", "/b<CR>:noh<CR>:reg :/<CR>");
    assert_eq!(
        vim.messages.last().map(String::as_str),
        Some("\":  noh   \"/  b")
    );
}

#[test]
fn nohlsearch_hides_the_highlight() {
    let vim = after("|ab", "/b<CR>:noh<CR>");
    let highlight = vim
        .vim
        .memory
        .last_search
        .as_ref()
        .map(|last| last.highlight);
    assert_eq!(highlight, Some(Highlight::Hidden));
}

#[test]
fn set_ignorecase_changes_the_search() {
    let vim = after("|a A", ":set noic<CR>/a<CR>");
    assert_eq!(vim.marked(), "|a A", "見つかるのは自分だけ（折り返す）");
    let vim = after("|a A", ":set noic<CR>:set ic<CR>/a<CR>");
    assert_eq!(vim.marked(), "a |A");
}

// 読み取り専用

#[test]
fn read_only_refuses_a_substitute_but_remembers_it() {
    let mut vim = Harness::new("|a");
    vim.editing = Editing::Blocked;
    vim.keys(":s/a/b/<CR>");
    assert_eq!(vim.marked(), "|a");
    assert_eq!(vim.last, Taken::Blocked);
    assert_eq!(last_ex(&vim), Some("s/a/b/"));
}

#[test]
fn read_only_refuses_a_global_delete() {
    let mut vim = Harness::new("|x\na");
    vim.editing = Editing::Blocked;
    vim.keys(":g/x/d<CR>");
    assert_eq!(vim.marked(), "|x\na");
    assert_eq!(vim.last, Taken::Blocked);
}

#[test]
fn read_only_refuses_a_filter() {
    let mut vim = Harness::new("|b\na");
    vim.editing = Editing::Blocked;
    vim.keys(":%!sort<CR>");
    assert_eq!(app_effects(&vim), [] as [&Effect; 0]);
    assert_eq!(vim.last, Taken::Blocked);
}

#[test]
fn read_only_allows_a_write() {
    let mut vim = Harness::new("|a");
    vim.editing = Editing::Blocked;
    vim.keys(":w<CR>");
    assert_eq!(
        app_effects(&vim),
        [&Effect::App(AppRequest::Write(Overwrite::Unforced))]
    );
}

// Shell に頼むキー

#[test]
fn zz_asks_to_write_and_close() {
    let vim = after("|a", "ZZ");
    assert_eq!(
        vim.effects,
        [Effect::App(AppRequest::Exit(Overwrite::Unforced))]
    );
}

#[test]
fn zq_asks_to_close_without_writing() {
    let vim = after("|a", "ZQ");
    assert_eq!(vim.effects, [Effect::App(AppRequest::Discard)]);
}

#[test]
fn gt_asks_for_the_next_tab() {
    let vim = after("|a", "gt");
    assert_eq!(
        vim.effects,
        [Effect::App(AppRequest::Tabs(TabRequest::Next))]
    );
}

#[test]
fn counted_gt_asks_for_that_tab() {
    let vim = after("|a", "3gt");
    assert_eq!(
        vim.effects,
        [Effect::App(AppRequest::Tabs(TabRequest::Go(2)))]
    );
}

#[test]
fn counted_gt_backward_asks_for_previous_tabs() {
    let vim = after("|a", "2gT");
    assert_eq!(
        vim.effects,
        [
            Effect::App(AppRequest::Tabs(TabRequest::Previous)),
            Effect::App(AppRequest::Tabs(TabRequest::Previous)),
        ]
    );
}

/// タブを替える頼みのあとのマクロのキーは捨てる（替えた先のテキストに当てない）
#[test]
fn a_macro_stops_after_asking_for_another_tab() {
    let vim = after("|ab", "qqgtxq@q");
    assert_eq!(vim.text(), "b");
}

#[test]
fn a_macro_goes_on_after_asking_to_write() {
    let vim = after("|abc", "qq:w<CR>xq@q");
    assert_eq!(vim.text(), "c");
}

/// 先頭の行より前の行へは動かない（Neovim と同じ E16）
#[test]
fn going_before_the_first_line_is_an_invalid_range() {
    let vim = after("a\n|b\nc", ":-5<CR>");
    assert_eq!(vim.marked(), "a\n|b\nc");
    assert_eq!(vim.messages, ["E16: Invalid range"]);
}

// 編集に合わせて動く印

#[test]
fn a_mark_below_a_deleted_line_moves_up() {
    let mut vim = after("a\nb\n|c", "ma:1d<CR>");
    vim.keys("gg'a");
    assert_eq!(vim.marked(), "b\n|c");
}

#[test]
fn the_context_mark_below_a_deleted_line_moves_up() {
    let vim = after("|a\nb\nc\nd", "Gggdd''");
    assert_eq!(vim.marked(), "b\nc\n|d");
}

#[test]
fn insert_again_follows_the_lines_above() {
    let vim = after("|a\nb\nc\nd", "jjixy<Esc>gg:1d<CR>gix<Esc>");
    assert_eq!(vim.marked(), "b\nxy|xc\nd");
}

#[test]
fn the_last_selection_follows_the_lines_above() {
    let vim = after("|a\nb\nc\nd", "jVj<Esc>gg:1d<CR>gvd");
    assert_eq!(vim.marked(), "|d");
}

#[test]
fn the_jump_list_follows_the_lines_above() {
    let vim = after("|a\nb\nc\nd\ne", "Gggjj:1d<CR><C-o>");
    assert_eq!(vim.marked(), "b\n|c\nd\ne");
}

#[test]
fn a_mark_on_a_joined_line_moves_onto_the_joined_line() {
    let mut vim = after("|ab\n  cd", "jllmakJ");
    vim.keys("0`a");
    assert_eq!(vim.marked(), "ab |cd");
}

/// 改行で終わらない最後の行を消したら、その行の印も消える（Neovim と同じ）
#[test]
fn a_mark_on_a_deleted_last_line_without_a_newline_is_deleted() {
    let mut vim = after("a\nb\n|c", "madd");
    vim.keys("gg'a");
    assert_eq!(vim.marked(), "|a\nb");
    assert_eq!(vim.messages, ["E20: Mark not set"]);
}

/// 改行で終わらない最後の行を消したら、その行の `''` も消える（Neovim と同じ）
#[test]
fn the_context_mark_on_a_deleted_last_line_is_removed() {
    let mut vim = after("abc\nd|e", "m`:2d<CR>");
    vim.keys("``");
    assert_eq!(vim.marked(), "|abc");
}

#[test]
fn a_mark_on_a_last_line_deleted_by_ex_is_deleted() {
    let mut vim = after("a\nb\n|c", "ma:d<CR>");
    vim.keys("gg'a");
    assert_eq!(vim.marked(), "|a\nb");
    assert_eq!(vim.messages, ["E20: Mark not set"]);
}

/// 改行で終わらない最後の行を消しても、その上の空の行の印は残る（Neovim と同じ）。zz では、残った空の行は
/// テキストの終わりの改行になって行に数えないので、印へ飛ぶと最後の行へ行く（Neovim は空の行へ行く）
#[test]
fn a_mark_on_an_empty_line_above_a_deleted_last_line_stays() {
    let mut vim = after("a\n|\nc", "majdd");
    vim.keys("gg'a");
    assert_eq!(vim.marked(), "|a\n");
    assert_eq!(vim.messages, [] as [&str; 0]);
}

// 空の行とつないでも、つないだ行の印は残る（Neovim で確かめた）

cases! {
    a_mark_on_a_line_joined_with_an_empty_line_stays: "|a\n\nb", "ma:j<CR>G'a" => "|a\nb";
    a_mark_on_a_line_joined_with_an_empty_line_by_j_stays: "|a\n\nb", "maJG'a" => "|a\nb";
    a_global_join_skips_a_line_joined_into_the_one_above: "|ab\n\n\nc", ":g/^/j<CR>" => "ab\n|c";
    a_mark_on_an_empty_line_joined_with_an_empty_line_stays: "|\n\nb", "maJG'a" => "|\nb";
    a_global_join_of_empty_lines_skips_the_joined_line: "|\n\n\nc", ":g/^$/j<CR>" => "\n|c";
}

#[test]
fn a_mark_below_a_global_delete_moves_up() {
    let mut vim = after("|x\na\nx\nb", "Gmagg:g/x/d<CR>");
    vim.keys("gg`a");
    assert_eq!(vim.marked(), "a\n|b");
}

/// 空の 1 行だけのテキストの `:d` は、テキストを変えない（`dd` と同じ。Neovim と同じ）
#[test]
fn delete_on_the_only_empty_line_leaves_it() {
    let vim = after("|\n", ":d<CR>");
    assert_eq!(vim.marked(), "|\n");
    assert_eq!(vim.register('"').as_deref(), Some("\n"));
}

cases! {
    global_delete_of_every_line_keeps_an_empty_last_line: "|a\n\n", ":g/^/d<CR>" => "|\n";
    global_delete_of_every_line_ending_in_a_line_with_text: "|\na\n", ":g/^/d<CR>" => "|";
    global_delete_on_the_only_empty_line_leaves_it: "|\n", ":g/^/d<CR>" => "|\n";
}

proptest! {
    /// Vim の置換文字列は、どんな文字列でも読め、置換しても落ちず、カーソルはテキストの中の文字の頭
    #[test]
    fn any_vim_replacement_string_works(replacement in r"[\\&a-zA-Zß0-9uUlLeE$ ~]{0,12}") {
        let vim = after("|ab ab\nab", &format!(":%s/(a)(b)/{replacement}/g<CR>"));
        let text = vim.text();
        let (_, head) = vim.selection();
        prop_assert!(head <= text.len());
        prop_assert!(text.is_char_boundary(head));
    }
}
