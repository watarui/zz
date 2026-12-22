//! 検索（`/` `?` `n` `N` `*` `#` `g*` `g#`、Visual の `*` `#`、`gn` `gN`、オペレータのあとの検索、強調と `Ctrl-L`）

use std::ops::Range;

use crate::mode::ModeKind;
use crate::next::harness::Harness;
use crate::next::state::CaseOptions;
use crate::next::step::{Remember, Step};
use crate::pattern::match_marks::MatchMarkKind::{self, Current, Match};

/// オフセットを確かめるテキスト
const FOOS: &str = "|x foo ab foo\nfoo bar\n\nend foo";

/// [`FOOS`] でキーを打つと、あとのテキストになる
macro_rules! foos {
    ($(
        $name:ident: $keys:literal => $after:literal;
    )*) => {
        $(
            #[test]
            fn $name() {
                let mut vim = Harness::new(FOOS);
                vim.keys($keys);
                assert_eq!(vim.marked(), $after, "{:?}", $keys);
            }
        )*
    };
}

cases! {
    slash_moves_to_the_next_match: "|foo bar foo baz foo", "/foo<CR>" => "foo bar |foo baz foo";
    n_repeats_the_search: "|foo bar foo baz foo", "/foo<CR>n" => "foo bar foo baz |foo";
    n_wraps_around_the_end: "|foo bar foo baz foo", "/foo<CR>nn" => "|foo bar foo baz foo";
    upper_n_goes_the_other_way: "|foo bar foo baz foo", "/foo<CR>nnN" => "foo bar foo baz |foo";
    question_mark_searches_backward: "a1 a2 a|3", "?a\\d<CR>" => "a1 a2 |a3";
    n_after_question_mark_goes_backward: "a1 a2 a|3", "?a\\d<CR>n" => "a1 |a2 a3";
    upper_n_after_question_mark_goes_forward: "a1 a2 a|3", "?a\\d<CR>nN" => "a1 a2 |a3";
    search_moves_to_the_next_line: "|ab\ncd", "/c<CR>" => "ab\n|cd";
    a_match_starting_inside_a_grapheme_is_skipped: "|🇯🇵a🇯🇯🇵1🇯", "/🇯<CR>n" => "🇯🇵a🇯🇯🇵1|🇯";
    a_match_ending_inside_a_grapheme_is_taken: "|🇯🇵a🇯🇯🇵1🇯", "/🇯<CR>nn" => "|🇯🇵a🇯🇯🇵1🇯";
    a_flag_half_is_not_found_inside_the_flag: "|🇯🇵a🇯🇯🇵1🇯", "/🇵<CR>n" => "🇯🇵a🇯🇯|🇵1🇯";
    n_then_upper_n_over_flags_returns_to_the_match: "|🇯🇵a🇯🇯🇵1🇯", "}*2n2N" => "|🇯🇵a🇯🇯🇵1🇯";
    a_pattern_not_found_stays: "a|bc", "/zzz<CR>" => "a|bc";
    smartcase_ignores_case_for_a_lowercase_pattern: "|x Foo foo", "/foo<CR>" => "x |Foo foo";
    smartcase_keeps_case_for_an_uppercase_pattern: "|x Foo foo Foo", "/Foo<CR>n" => "x Foo foo |Foo";
    an_empty_pattern_uses_the_last_search: "|a foo b foo", "/foo<CR>/<CR>" => "a foo b |foo";
    an_empty_pattern_of_question_mark_goes_backward: "|a foo b foo", "/foo<CR>?<CR>" => "a foo b |foo";
    a_search_across_lines_restarts_at_the_next_line: "ab|c\nabc\nabc", "/c\\nabc<CR>" => "abc\nab|c\nabc";
    a_backward_search_across_lines: "abc\nabc\nab|c", "?c\\nabc<CR>n" => "ab|c\nabc\nabc";
    a_newline_on_the_last_char_goes_to_the_next_line: "ab|c\nabc\nabc", "/\\n<CR>" => "abc\nab|c\nabc";
    the_last_line_also_ends_with_a_newline: "ab|c\nabc\nabc", "/\\n<CR>n" => "abc\nabc\nab|c";
    a_newline_from_an_empty_line: "x\n|\nab", "/\\n<CR>" => "x\n\na|b";
    a_match_across_lines_from_the_line_before: "|xab\nab", "/b\\na<CR>" => "xa|b\nab";
    overlapping_matches_count_from_the_line_start: "|aaaa\naa", "/aa<CR>" => "aa|aa\naa";
    a_backward_search_finds_the_match_before: "aa|aa\naa", "?aa<CR>" => "|aaaa\naa";
    searching_forgets_the_kept_column: "  's' 's'\n  fo|o", "/o<CR>k" => "  '|s' 's'\n  foo";
    a_search_is_a_jump: "|a\nb\nfoo", "/foo<CR>``" => "|a\nb\nfoo";

    star_finds_the_whole_word: "|foo food foo", "*" => "foo food |foo";
    n_after_star_goes_on: "|foo food foo", "*n" => "|foo food foo";
    hash_finds_the_word_backward: "|foo food foo", "#" => "foo food |foo";
    star_on_a_blank_uses_the_word_after: "| x x", "*" => " x |x";
    star_on_nothing_stays: "x |  ", "*" => "x |  ";
    star_ignores_smartcase: "|Foo foo foo Foo", "*" => "Foo |foo foo Foo";
    n_after_star_also_ignores_smartcase: "|Foo foo foo Foo", "*n" => "Foo foo |foo Foo";
    an_empty_search_after_star_also_ignores_smartcase: "|Foo foo foo Foo", "*/<CR>" => "Foo foo |foo Foo";
    star_finds_an_ascii_word_next_to_japanese: "|zz zzは", "*" => "zz |zzは";
    star_forgets_the_kept_column: "  's' 's'\n  fo|o", "#k" => "  |'s' 's'\n  foo";
    g_star_finds_the_word_inside_longer_words: "foo bar\nfoobar |foo", "g*" => "|foo bar\nfoobar foo";
    g_hash_finds_the_word_inside_longer_words: "foo bar\nfoobar |foo", "g#" => "foo bar\n|foobar foo";
    a_count_on_g_hash: "foo bar\nfoobar |foo", "2g#" => "|foo bar\nfoobar foo";
    n_after_g_star: "foo bar\nfoobar |foo", "g*n" => "foo bar\n|foobar foo";
    upper_n_after_g_hash: "foo bar\nfoobar |foo", "g#N" => "foo bar\nfoobar |foo";
    g_star_is_a_jump: "foo bar\nfoobar |foo", "g*``" => "foo bar\nfoobar |foo";
    g_star_twice: "ab |abc xabcd abc", "g*g*" => "ab abc |xabcd abc";
    delete_to_g_star: "ab foo a|bc xabcd abc", "dg*" => "ab foo a|abcd abc";
    dot_repeats_delete_to_g_star: "ab foo a|bc xabcd abc", "dg*." => "ab foo |abcd abc";
    yank_to_g_star: "ab foo a|bc xabcd abc", "yg*P" => "ab foo abc |xbc xabcd abc";
    delete_to_g_hash: "xabc foo a|bc", "dg#" => "x|bc";
    dot_repeats_delete_to_star: "ab foo a|bc xabcd abc", "d*." => "ab foo |abc";
    delete_to_star: "ab foo a|bc xabcd", "d*" => "ab foo |bc xabcd";
    g_star_in_visual: "ab |abc xabcd abc", "vg*<Esc>" => "ab abc x|abcd abc";
    g_hash_in_visual: "ab |abc xabcd abc", "vlg#d" => "ab |bc";
    g_star_in_visual_then_delete: "ab foo |abc xabcd", "vlg*d" => "ab foo |bcd";
    g_star_on_blanks_finds_nothing: "|  \nfoo", "g*" => "|  \nfoo";

    visual_star_searches_for_the_selection: "ab foo |abc ab ab", "vl*" => "ab foo abc |ab ab";
    visual_hash_skips_the_selection_itself: "ab foo |abc ab ab", "vl#" => "|ab foo abc ab ab";
    visual_hash_from_the_selection_start: "ab foo ab|c ab ab", "vh#" => "ab foo a|bc ab ab";
    visual_star_with_a_count: "ab foo |abc ab ab", "vl2*" => "ab foo abc ab |ab";
    visual_hash_with_a_count: "ab foo |abc ab ab", "vl2#" => "ab foo abc ab |ab";
    n_after_visual_hash: "ab foo |abc ab ab", "vl#n" => "ab foo abc ab |ab";
    upper_n_after_visual_star: "ab foo |abc ab ab", "vl*N" => "ab foo |abc ab ab";
    visual_star_is_a_jump: "ab foo |abc ab ab", "vl*``" => "ab foo a|bc ab ab";
    visual_star_escapes_the_selection: "foo |a.c abc a.c", "vll*" => "foo a.c abc |a.c";
    visual_star_uses_smartcase: "ab |Ab Ab", "viw*" => "ab Ab |Ab";
    visual_star_on_blanks: "|  \nfoo", "vl*" => "|  \nfoo";
    visual_star_to_the_line_end_does_not_search_the_newline: "|abc\nabc\nabc", "v$*" => "abc\n|abc\nabc";
    visual_star_from_the_newline: "abc\nab|c\nabc", "vk$*" => "abc\nab|c\nabc";
    visual_hash_across_lines: "ab|c\nabc\nabc", "vj#" => "abc\nab|c\nabc";
    visual_star_of_lines: "|ab x\nab y\nab z\nab x\nab y", "Vj*" => "ab x\nab y\nab z\n|ab x\nab y";
    visual_hash_of_lines: "|ab x\nab y\nab z\nab x\nab y", "Vj#" => "ab x\nab y\nab z\n|ab x\nab y";
    visual_hash_of_lines_upward: "|ab x\nab y\nab z\nab x\nab y", "jVk#" => "ab x\nab y\nab z\n|ab x\nab y";
    visual_star_that_finds_nothing_forgets_the_kept_column: "a foo!)\nabc fooo!!|)\n", "<C-v>k*j" => "a foo!)\nabc fo|oo!!)\n";
    visual_star_of_a_block: "|ab x\nab y\nab z\nab x\nab y", "<C-v>jl*" => "ab x\na|b y\nab z\nab x\nab y";
    visual_hash_of_a_block: "a|b x\nab y\nab z\nab x\nab y", "<C-v>jh#" => "ab x\n|ab y\nab z\nab x\nab y";
}

foos! {
    offset_e_goes_to_the_match_end: "/foo/e<CR>" => "x fo|o ab foo\nfoo bar\n\nend foo";
    offset_e_plus_one: "/foo/e+1<CR>" => "x foo| ab foo\nfoo bar\n\nend foo";
    offset_e_minus_one: "/foo/e-1<CR>" => "x f|oo ab foo\nfoo bar\n\nend foo";
    offset_e_with_a_bare_number: "/foo/e2<CR>" => "x foo |ab foo\nfoo bar\n\nend foo";
    offset_s_plus_two: "/foo/s+2<CR>" => "x fo|o ab foo\nfoo bar\n\nend foo";
    offset_b_is_the_same_as_s: "/foo/b+2<CR>" => "x fo|o ab foo\nfoo bar\n\nend foo";
    offset_s_minus_one: "/foo/s-1<CR>" => "x| foo ab foo\nfoo bar\n\nend foo";
    a_backward_offset_searches_from_ahead: "/foo/s-3<CR>" => "x foo |ab foo\nfoo bar\n\nend foo";
    offset_plus_one_line: "/foo/+1<CR>" => "x foo ab foo\n|foo bar\n\nend foo";
    offset_minus_one_line: "/foo/-1<CR>" => "|x foo ab foo\nfoo bar\n\nend foo";
    offset_of_a_bare_number_is_lines: "/foo/1<CR>" => "x foo ab foo\n|foo bar\n\nend foo";
    offset_of_a_bare_plus_is_one_line: "/foo/+<CR>" => "x foo ab foo\n|foo bar\n\nend foo";
    offset_of_a_bare_minus_is_one_line_up: "/foo/-<CR>" => "|x foo ab foo\nfoo bar\n\nend foo";
    an_unreadable_offset_is_dropped: "/foo/x<CR>" => "x |foo ab foo\nfoo bar\n\nend foo";
    an_offset_starting_with_a_space_is_dropped: "/foo/ e<CR>" => "x |foo ab foo\nfoo bar\n\nend foo";
    the_rest_after_an_offset_is_dropped: "/foo/e <CR>" => "x fo|o ab foo\nfoo bar\n\nend foo";
    an_offset_stops_at_an_empty_line: "/bar/e+2<CR>" => "x foo ab foo\nfoo bar\n\n|end foo";
    an_offset_counts_across_lines: "/bar/e+3<CR>" => "x foo ab foo\nfoo bar\n\ne|nd foo";
    an_offset_stops_at_the_text_end: "/end foo/e+5<CR>" => "x foo ab foo\nfoo bar\n\nend fo|o";
    a_backward_offset_from_the_text_end: "G$?x foo?s-3<CR>" => "|x foo ab foo\nfoo bar\n\nend foo";
    offset_e_of_a_backward_search: "?foo?e<CR>" => "x foo ab foo\nfoo bar\n\nend fo|o";
    offset_s_of_a_backward_search: "?foo?s+1<CR>" => "x foo ab foo\nfoo bar\n\nend f|oo";
    a_line_offset_of_a_backward_search: "?foo?+1<CR>" => "x foo ab foo\nfoo bar\n\n|end foo";

    n_keeps_offset_e: "/foo/e<CR>n" => "x foo ab fo|o\nfoo bar\n\nend foo";
    n_twice_keeps_offset_e: "/foo/e<CR>nn" => "x foo ab foo\nfo|o bar\n\nend foo";
    upper_n_keeps_offset_e: "/foo/e<CR>N" => "x foo ab foo\nfoo bar\n\nend fo|o";
    a_count_on_n_keeps_offset_e: "/foo/e<CR>2n" => "x foo ab foo\nfo|o bar\n\nend foo";
    n_keeps_offset_s: "/foo/s+2<CR>n" => "x foo ab fo|o\nfoo bar\n\nend foo";
    upper_n_keeps_offset_s: "/foo/s+2<CR>N" => "x foo ab foo\nfoo bar\n\nend fo|o";
    n_keeps_offset_e_plus_one: "/foo/e+1<CR>n" => "x foo ab foo\n|foo bar\n\nend foo";
    n_twice_keeps_offset_e_plus_one: "/foo/e+1<CR>nn" => "x foo ab foo\nfoo| bar\n\nend foo";
    n_keeps_a_backward_offset: "/foo/s-1<CR>n" => "x foo ab| foo\nfoo bar\n\nend foo";
    n_keeps_a_line_offset: "/foo/+1<CR>n" => "x foo ab foo\nfoo bar\n\n|end foo";
    n_keeps_offset_e_of_a_backward_search: "?foo?e<CR>n" => "x foo ab foo\nfo|o bar\n\nend foo";
    an_empty_backward_search_keeps_the_offset: "/foo/e<CR>?<CR>" => "x foo ab foo\nfoo bar\n\nend fo|o";
    two_delimiters_drop_the_offset: "/foo/e<CR>??<CR>" => "x |foo ab foo\nfoo bar\n\nend foo";
    two_delimiters_drop_the_offset_forward: "/foo/e<CR>//<CR>" => "x foo ab |foo\nfoo bar\n\nend foo";
    an_empty_search_keeps_the_offset: "/foo/e<CR>/<CR>" => "x foo ab fo|o\nfoo bar\n\nend foo";
    a_new_offset_on_the_last_pattern: "/foo/e<CR>//s+1<CR>" => "x foo ab f|oo\nfoo bar\n\nend foo";
    star_drops_the_offset: "/foo/e<CR>*" => "x foo ab |foo\nfoo bar\n\nend foo";
    n_after_star_has_no_offset: "/foo/e<CR>*n" => "x foo ab foo\n|foo bar\n\nend foo";
    visual_star_drops_the_offset: "/foo/e<CR>wvll*" => "x foo |ab foo\nfoo bar\n\nend foo";

    delete_to_offset_e_is_inclusive: "d/foo/e<CR>" => "| ab foo\nfoo bar\n\nend foo";
    delete_to_offset_e_plus_one: "d/foo/e+1<CR>" => "|ab foo\nfoo bar\n\nend foo";
    delete_to_offset_s_plus_one: "d/foo/s+1<CR>" => "|oo ab foo\nfoo bar\n\nend foo";
    delete_to_offset_s_minus_one: "d/foo/s-1<CR>" => "| foo ab foo\nfoo bar\n\nend foo";
    delete_to_a_line_offset_is_linewise: "d/foo/+1<CR>" => "|\nend foo";
    delete_to_a_line_offset_upward: "d/foo/-1<CR>" => "|foo bar\n\nend foo";
    change_to_offset_e: "c/foo/e<CR>Z<Esc>" => "|Z ab foo\nfoo bar\n\nend foo";
    yank_to_offset_e: "y/foo/e<CR>P" => "x fo|ox foo ab foo\nfoo bar\n\nend foo";
    delete_to_an_empty_search_keeps_the_offset: "/foo/e<CR>d/<CR>" => "x f|o\nfoo bar\n\nend foo";
    delete_to_n_keeps_the_offset: "/foo/e<CR>dn" => "x f|o\nfoo bar\n\nend foo";
    delete_to_upper_n_keeps_the_offset: "/foo/e<CR>dN" => "x f|o";
    delete_to_n_with_a_line_offset: "/foo/+1<CR>dn" => "|x foo ab foo";
    visual_search_to_offset_e: "v/foo/e<CR>d" => "| ab foo\nfoo bar\n\nend foo";
    visual_search_to_a_line_offset: "v/foo/+1<CR>d" => "|oo bar\n\nend foo";
    visual_lines_search_to_offset_e: "V/foo/e<CR>d" => "foo |bar\n\nend foo";

    a_count_finds_the_second_match: "2/foo<CR>" => "x foo ab |foo\nfoo bar\n\nend foo";
    a_count_finds_the_third_match: "3/foo<CR>" => "x foo ab foo\n|foo bar\n\nend foo";
    a_count_wraps_around: "5/foo<CR>" => "x |foo ab foo\nfoo bar\n\nend foo";
    a_large_count_wraps_around_again: "9/foo<CR>" => "x |foo ab foo\nfoo bar\n\nend foo";
    a_count_with_offset_e: "3/foo/e<CR>" => "x foo ab foo\nfo|o bar\n\nend foo";
    a_count_before_the_operator: "2d/foo<CR>" => "|foo\nfoo bar\n\nend foo";
    a_count_after_the_operator: "d2/foo<CR>" => "|foo\nfoo bar\n\nend foo";
    counts_before_and_after_the_operator_multiply: "2d2/foo<CR>" => "|foo";
    a_count_wrapping_before_the_cursor_deletes_backward: "d9/foo<CR>" => "|foo ab foo\nfoo bar\n\nend foo";
    a_count_in_visual: "v2/foo<CR>d" => "|oo\nfoo bar\n\nend foo";
    dot_repeats_delete_to_a_search: "d/ab<CR>." => "|ab foo\nfoo bar\n\nend foo";
    dot_repeats_delete_to_offset_e: "d/foo/e<CR>." => "|\nfoo bar\n\nend foo";
    dot_searches_the_typed_pattern_again: "d/foo<CR>/bar<CR>gg0." => "|foo\nfoo bar\n\nend foo";
    dot_sets_the_last_search_back: "d/foo<CR>/bar<CR>gg0.n" => "foo\n|foo bar\n\nend foo";
    n_after_delete_to_a_search: "d/foo<CR>/bar<CR>gg0n" => "foo ab foo\nfoo |bar\n\nend foo";
    dot_searches_the_typed_offset_again: "d/foo/e<CR>/bar<CR>gg0." => "|\nfoo bar\n\nend foo";
    a_count_on_dot_of_a_search: "d/foo<CR>2." => "|foo bar\n\nend foo";
    a_larger_count_on_dot_of_a_search: "d/foo<CR>3." => "|foo";
    a_count_on_dot_of_a_search_after_a_word: "wd/foo<CR>2." => "x |foo";
    dot_repeats_change_to_a_search: "c/foo/e<CR>Z<Esc>." => "|Z\nfoo bar\n\nend foo";
    undo_after_delete_to_a_search: "d/bar<CR>u" => "|x foo ab foo\nfoo bar\n\nend foo";
    undo_after_change_to_a_search_undoes_the_typing_too: "c/bar<CR>Z<Esc>u" => "|x foo ab foo\nfoo bar\n\nend foo";

    dgn_deletes_the_match_after_the_cursor: "/foo<CR>ggdgn" => "x | ab foo\nfoo bar\n\nend foo";
    gn_selects_the_match: "/foo<CR>gggn<Esc>" => "x fo|o ab foo\nfoo bar\n\nend foo";
    cgn_changes_the_match: "/foo<CR>ggcgnZ<Esc>" => "x |Z ab foo\nfoo bar\n\nend foo";
    dot_of_cgn_changes_the_next_match: "/foo<CR>ggcgnZ<Esc>." => "x Z ab |Z\nfoo bar\n\nend foo";
    dot_of_cgn_twice: "/foo<CR>ggcgnZ<Esc>.." => "x Z ab Z\n|Z bar\n\nend foo";
    dot_of_cgn_to_the_last_match: "/foo<CR>ggcgnZ<Esc>..." => "x Z ab Z\nZ bar\n\nend |Z";
    dot_of_cgn_without_a_match: "/foo<CR>ggcgnZ<Esc>...." => "x Z ab Z\nZ bar\n\nend |Z";
    a_count_before_dgn: "/foo<CR>gg2dgn" => "x foo ab| \nfoo bar\n\nend foo";
    a_count_after_dgn: "/foo<CR>ggd2gn" => "x foo ab| \nfoo bar\n\nend foo";
    a_count_on_gn: "/foo<CR>gg3gnd" => "x foo ab foo\n| bar\n\nend foo";
    upper_gn_selects_the_match_before: "/foo<CR>gggNd" => "x | ab foo\nfoo bar\n\nend foo";
    dgn_upper_from_the_text_start_wraps: "/foo<CR>ggdgN" => "x | ab foo\nfoo bar\n\nend foo";
    dgn_upper_from_the_last_line: "/foo<CR>GdgN" => "x foo ab foo\n| bar\n\nend foo";
    dgn_from_the_last_char: "/foo<CR>G$dgn" => "x foo ab foo\nfoo bar\n\nend| ";
    gn_from_the_last_char: "/foo<CR>G$gnd" => "x foo ab foo\nfoo bar\n\nend| ";
    dgn_drops_the_offset: "/foo/e<CR>ggdgn" => "x | ab foo\nfoo bar\n\nend foo";
    dgn_across_lines: "/o\\nf<CR>ggdgn" => "x foo ab fo|oo bar\n\nend foo";
    dgn_without_a_match_does_nothing: "/zzz<CR>ggdgn" => "|x foo ab foo\nfoo bar\n\nend foo";
    dgn_without_a_search_does_nothing: "ggdgn" => "|x foo ab foo\nfoo bar\n\nend foo";
    gn_in_visual_extends_to_the_match: "/foo<CR>ggvgnd" => "x | ab foo\nfoo bar\n\nend foo";
    gn_twice_extends_to_the_next_match: "/foo<CR>gggngnd" => "x| \nfoo bar\n\nend foo";
    gn_in_visual_after_a_word: "/foo<CR>ggwvgnd" => "x foo| \nfoo bar\n\nend foo";
    upper_gn_in_visual: "/foo<CR>ggwwwvgNd" => "x foo ab |oo bar\n\nend foo";
    upper_gn_in_visual_from_the_line_end: "/foo<CR>gg$vgNd" => "x foo ab| \nfoo bar\n\nend foo";
    gn_in_visual_from_the_line_end: "/foo<CR>gg$vgnd" => "x foo ab fo| bar\n\nend foo";
}

cases! {
    dgn_on_the_match: "x f|oo ab foo", "/foo<CR>``dgn" => "x | ab foo";
    upper_gn_on_the_match: "x f|oo ab foo", "/foo<CR>``gNd" => "x | ab foo";
    dgn_right_after_the_match: "x foo| ab foo", "/foo<CR>``dgn" => "x foo ab| ";
    dgn_upper_before_a_match: "x foo |ab foo", "/foo<CR>``dgN" => "x | ab foo";
    dgn_in_overlapping_matches: "a|aaa", "/aa<CR>``dgn" => "|aa";
    dgn_from_the_middle_of_overlapping_matches: "aa|aa", "/aa<CR>``dgn" => "a|a";
    dgn_upper_from_the_middle_of_overlapping_matches: "aa|aa", "/aa<CR>``dgN" => "a|a";
    dgn_upper_in_overlapping_matches: "a|aaa", "/aa<CR>``dgN" => "|aa";
    gn_on_the_last_line: "x foo ab foo\nf|oo bar", "/foo<CR>``gn<Esc>" => "x foo ab foo\nfo|o bar";
    upper_gn_on_the_last_line: "x foo ab foo\nf|oo bar", "/foo<CR>``gN<Esc>" => "x foo ab foo\n|foo bar";
    gn_then_delete_on_the_last_line: "x foo ab foo\nf|oo bar", "/foo<CR>``gnd" => "x foo ab foo\n| bar";
    gn_backward_in_visual_extends_to_the_next_match_start: "x foo ab fo|o\nfoo bar", "/foo<CR>``vhhhgnd" => "x foo ab fo|oo bar";
    gn_backward_in_visual_selects_up_to_the_next_match: "x foo ab fo|o\nfoo bar", "/foo<CR>``vhhhgn<Esc>" => "x foo ab foo\n|foo bar";
    gn_in_visual_on_the_match: "x foo ab f|oo\nfoo bar", "/foo<CR>``vhgnd" => "x foo ab f|oo bar";
    gn_in_visual_before_a_match: "x foo a|b foo\nfoo bar", "/foo<CR>``vhgnd" => "x foo a|oo\nfoo bar";
    upper_gn_in_visual_after_a_match: "x foo a|b foo\nfoo bar", "/foo<CR>``vlgNd" => "x | foo\nfoo bar";
    gn_in_visual_inside_a_match: "x f|oo ab foo\nfoo bar", "/foo<CR>``vgnd" => "x f| ab foo\nfoo bar";
    upper_gn_in_visual_inside_a_match: "x f|oo ab foo\nfoo bar", "/foo<CR>``vgNd" => "x |o ab foo\nfoo bar";
    upper_gn_in_a_wider_visual: "x f|oo ab foo\nfoo bar", "/foo<CR>``vlgNd" => "x |o ab foo\nfoo bar";
    gn_in_visual_across_lines: "x foo ab foo\nf|oo bar", "/foo<CR>``vhgnd" => "x |o bar";
    gn_in_visual_wraps_to_the_text_start: "x foo ab foo\nf|oo bar", "/foo<CR>``vhgn<Esc>" => "x |foo ab foo\nfoo bar";
    upper_gn_in_visual_on_the_last_line: "x foo ab foo\nf|oo bar", "/foo<CR>``vgN<Esc>" => "x foo ab foo\n|foo bar";
    gn_in_visual_on_the_last_line: "x foo ab foo\nf|oo bar", "/foo<CR>``vgn<Esc>" => "x foo ab foo\nfo|o bar";
    gn_twice_in_visual_wraps: "x foo ab foo\nf|oo bar", "/foo<CR>``vgngn<Esc>" => "x |foo ab foo\nfoo bar";

    esc_after_gn_uses_the_cursor_column: "|x foo\nabcdefgh\nfoo", "/foo<CR>0gn<Esc>j" => "x foo\nabcd|efgh\nfoo";
    esc_after_gn_in_visual_uses_the_cursor_column: "|x foo\nabcdefgh\nfoo", "/foo<CR>0vgn<Esc>j" => "x foo\nabcd|efgh\nfoo";
    j_after_gn_uses_the_kept_column: "|x foo\nabcdefgh\nfoo", "/foo<CR>0gnjd" => "x |bcdefgh\nfoo";
    dgn_keeps_the_kept_column: "|x foo\nabcdefgh\nfoo", "/foo<CR>0dgnj" => "x \na|bcdefgh\nfoo";
}

/// 知らせ: 見つからない（E486）・前の検索がない（E35）・読めないパターン（E383）・単語がない（E348）
fn messages(marked: &str, keys: &str) -> Vec<String> {
    let mut vim = Harness::new(marked);
    vim.keys(keys);
    vim.messages
}

#[test]
fn a_pattern_not_found_is_reported() {
    assert_eq!(
        messages("a|bc", "/zzz<CR>"),
        ["E486: Pattern not found: zzz"]
    );
}

#[test]
fn n_without_a_search_is_reported() {
    assert_eq!(messages("|a", "n"), ["E35: No previous regular expression"]);
}

#[test]
fn an_empty_pattern_without_a_search_is_reported() {
    assert_eq!(
        messages("|a", "/<CR>"),
        ["E35: No previous regular expression"]
    );
}

#[test]
fn an_invalid_pattern_is_reported_on_submit() {
    assert_eq!(
        messages("a|bc", "/("),
        Vec::<String>::new(),
        "打っている途中は知らせない"
    );
    assert_eq!(
        messages("a|bc", "/(<CR>"),
        ["E383: Invalid search string: ("]
    );
}

#[test]
fn star_without_a_word_is_reported() {
    assert_eq!(messages("x |  ", "*"), ["E348: No string under cursor"]);
}

/// 空の行だけを選んだら、探すものがない（E348）。選択は抜ける
#[test]
fn visual_star_on_an_empty_line_reports_no_string() {
    let mut vim = Harness::new("x\n|\nabc\n\nd");
    vim.keys("v*");
    assert_eq!(vim.marked(), "x\n|\nabc\n\nd");
    assert_eq!(vim.mode(), ModeKind::Normal);
    assert_eq!(vim.messages, ["E348: No string under cursor"]);
}

/// 探したものは `"/` に入る（zz が読む `regex` の書き方のまま）
#[test]
fn the_search_register_holds_the_last_pattern() {
    let mut vim = Harness::new("|foo x\n");
    vim.keys("/o<CR>\"/P");
    assert_eq!(vim.marked(), "f|ooo x\n");
    let mut vim = Harness::new("|foo x\n");
    vim.keys("*\"/p");
    assert_eq!(vim.text(), "f(?-u:\\b)foo(?-u:\\b)oo x\n");
}

/// 大文字小文字の設定を変えたら、直前の検索も新しい設定で探す
#[test]
fn changing_the_case_options_rebuilds_the_last_search() {
    let mut vim = Harness::new("|x Foo foo\n");
    vim.keys("/foo<CR>");
    assert_eq!(vim.marked(), "x |Foo foo\n");
    let mut step = Step::stay(&vim.vim);
    step.remember.push(Remember::Case(CaseOptions {
        ignore_case: false,
        smart_case: true,
    }));
    vim.vim.apply(step, &mut vim.buffer);
    vim.keys("0n");
    assert_eq!(vim.marked(), "x Foo |foo\n");
}

/// 塗る一致（範囲と種類）
fn marks(vim: &Harness) -> Vec<(Range<usize>, MatchMarkKind)> {
    vim.vim
        .search_highlight()
        .into_iter()
        .flat_map(|search| search.marks(vim.buffer.text(), 0..10))
        .map(|mark| (mark.range, mark.kind))
        .collect()
}

/// キーを打ったあとに塗る一致
fn shown(keys: &str) -> Vec<(Range<usize>, MatchMarkKind)> {
    let mut vim = Harness::new("|a b a\nb a b\nfoo");
    vim.keys(keys);
    marks(&vim)
}

#[test]
fn nothing_is_highlighted_before_searching() {
    assert_eq!(shown(""), []);
}

#[test]
fn a_search_highlights_its_matches_and_the_one_at_the_cursor() {
    assert_eq!(
        shown("/b<CR>"),
        [(2..3, Current), (6..7, Match), (10..11, Match)]
    );
}

#[test]
fn a_search_not_found_is_highlighted_too() {
    assert_eq!(shown("/zzz<CR>"), []);
    let mut vim = Harness::new("|a b a\nb a b\nfoo");
    vim.keys("/zzz<CR>");
    assert!(vim.vim.memory.last_search.is_some());
}

#[test]
fn ctrl_l_hides_the_highlight() {
    assert_eq!(shown("/b<CR><C-l>"), []);
}

#[test]
fn n_shows_the_highlight_again() {
    assert_eq!(
        shown("/b<CR><C-l>n"),
        [(2..3, Match), (6..7, Current), (10..11, Match)]
    );
}

#[test]
fn star_shows_the_highlight_again() {
    assert_eq!(
        shown("/b<CR><C-l>*"),
        [(2..3, Match), (6..7, Current), (10..11, Match)]
    );
}

#[test]
fn delete_to_n_shows_the_highlight_again() {
    assert_eq!(shown("/b<CR><C-l>dn").len(), 2);
}

// ほかのコマンドは、隠した強調を出さない

#[test]
fn undo_keeps_the_highlight_hidden() {
    assert_eq!(shown("/b<CR><C-l>u"), []);
}

#[test]
fn typing_keeps_the_highlight_hidden() {
    assert_eq!(shown("/b<CR><C-l>ix<Esc>"), []);
}

#[test]
fn visual_keeps_the_highlight_hidden() {
    assert_eq!(shown("/b<CR><C-l>v<Esc>"), []);
}

#[test]
fn an_empty_cancelled_search_keeps_the_highlight_hidden() {
    assert_eq!(shown("/b<CR><C-l>/<Esc>"), []);
}

#[test]
fn a_cancelled_search_keeps_the_highlight_hidden() {
    assert_eq!(shown("/b<CR><C-l>/a<Esc>"), []);
}

#[test]
fn dot_of_a_search_shows_the_highlight_again() {
    assert_eq!(shown("/b<CR>dn<C-l>.").len(), 2);
}

#[test]
fn a_macro_of_a_search_shows_the_highlight_again() {
    assert_eq!(shown("qan<Esc>q/b<CR><C-l>@a").len(), 3);
}

/// 打っている途中は、打ったパターンの一致を塗り、打っている途中の検索で見つけた範囲を濃くする。何も打って
/// いなければ直前の検索のまま。閉じたら直前の検索に戻る
#[test]
fn the_typed_pattern_is_highlighted_while_typing() {
    assert_eq!(shown("/b<CR>/").len(), 3);
    assert_eq!(shown("/b<CR>/fo"), [(12..14, Current)]);
    assert_eq!(shown("/b<CR>?fo"), [(12..14, Current)]);
    assert_eq!(shown("/b<CR>/fo<Esc>").len(), 3);
    assert_eq!(shown("/b<CR><C-l>/"), []);
    assert_eq!(shown("/b<CR><C-l>/a").len(), 3);
    assert_eq!(shown("/b<CR>/zz"), []);
}

/// 打っている途中の検索で見つけた範囲は、ほかの一致と同じでなくても濃くする（回数分先の一致）
#[test]
fn the_found_match_is_current_while_typing_a_counted_search() {
    assert_eq!(
        shown("2/a"),
        [(0..1, Match), (4..5, Match), (8..9, Current)]
    );
}

/// smartcase は強調にも効く。`*` から探したものは使わない
#[test]
fn the_highlight_follows_the_case_options() {
    let mut vim = Harness::new("|Foo foo FOO");
    vim.keys("/foo<CR>");
    assert_eq!(marks(&vim).len(), 3);
    vim.keys("/Foo<CR>");
    assert_eq!(marks(&vim), [(0..3, Current)]);
    vim.keys("0*");
    assert_eq!(marks(&vim).len(), 3);
}

/// 強調は、見えている行と前後 1 画面分の中だけを探す
#[test]
fn the_highlight_reads_only_around_the_visible_lines() {
    let text: String = (0..30).map(|_| "a\n").collect();
    let mut vim = Harness::new(&format!("|{text}"));
    vim.keys("/a<CR>");
    let search = vim.vim.search_highlight().expect("強調");
    let marks = search.marks(vim.buffer.text(), 10..20);
    assert_eq!(marks.len(), 30);
    let marks = search.marks(vim.buffer.text(), 12..14);
    assert_eq!(marks.len(), 6);
    assert_eq!(marks.first().map(|mark| mark.range.clone()), Some(20..21));
}
