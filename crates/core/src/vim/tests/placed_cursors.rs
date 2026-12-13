//! 置いたカーソル（`Q`・Visual の `Q`・`Ctrl-L`・`gQ`・`]C` `[C`）と、主のカーソルの変更を置いたカーソルのそれぞれで
//! 繰り返すこと。期待値は Neovim 0.13.0（`nvim --clean --headless`。置いたカーソルは extmark で読んだ）で確かめた。
//! 差分テスト（`against_nvim.rs`）では、重点モード `ZZ_VIM_FOCUS=placed-cursors` だけが置いたカーソルのキーを作る。
//!
//! `marked` の `|` は主のカーソル。置いたカーソルは `(行, 列)`（行は 1 から、列は行頭からのバイト数。Neovim の
//! `nvim_win_get_cursor` と同じ数え方）で並べる。

use proptest::prelude::*;

use super::Harness;
use crate::vim::ModeKind;

/// 行は 1 から、列は行頭からのバイト数
type Position = (usize, usize);

/// 置いたカーソルの `(行, 列)`（前から順に）
fn placed(vim: &Harness) -> Vec<Position> {
    let text = vim.text.as_str();
    vim.vim
        .placed_cursors()
        .iter()
        .map(|&at| {
            let before = &text[..at];
            let line_start = before.rfind('\n').map_or(0, |newline| newline + 1);
            (before.matches('\n').count() + 1, at - line_start)
        })
        .collect()
}

/// `(前のテキスト, キー, あとのテキスト, 置いたカーソル)` を順に確かめ、違ったものを全部並べる。どれも Normal
/// モードで終わる
fn check(cases: &[(&str, &str, &str, &[Position])]) {
    let mut failures = Vec::new();
    for &(before, keys, after, cursors) in cases {
        let mut vim = Harness::new(before);
        vim.keys(keys);
        let got = (vim.marked(), placed(&vim), vim.mode());
        if got != (after.to_string(), cursors.to_vec(), ModeKind::Normal) {
            failures.push(format!("{keys:?} on {before:?}: {got:?}"));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

const LINES: &str = "a|bc\ndef\nghi\njkl";

#[test]
fn q_places_and_removes_a_cursor() {
    check(&[
        (LINES, "Q", LINES, &[(1, 1)]),
        (LINES, "QQ", LINES, &[]),
        (LINES, "1Q1Q", LINES, &[(1, 1)]),
        (LINES, "Q2Q", LINES, &[]),
        (LINES, "2Q", LINES, &[]),
        (LINES, "QjQ", "abc\nd|ef\nghi\njkl", &[(1, 1), (2, 1)]),
        (LINES, "QjQkQ", "a|bc\ndef\nghi\njkl", &[(2, 1)]),
    ]);
}

/// Visual の `Q`: 選んだ各行（主のカーソルの行も）の、主のカーソルが今いる所の見た目の列に置いて Normal モードへ。
/// 矩形でも主のカーソルの列で、短い行では行の最後の文字。主のカーソルが短い行へ動いて列を詰めたなら、詰めた列
/// （保ちたい列でない）。`$` のあとも、主のカーソルの行の最後の文字の列
#[test]
fn visual_q_places_a_cursor_on_each_selected_line() {
    let text = "|abcdef\nab\nabcdef";
    check(&[
        (
            "foo.bar (|b c)\nok!) x1",
            "VjQ",
            "foo.bar (b c)\nok!) x|1",
            &[(1, 6), (2, 6)],
        ),
        (
            "foo.bar (|b c)\nok!) x1\nabcdefghijkl",
            "VjjQ",
            "foo.bar (b c)\nok!) x1\nabcdefghi|jkl",
            &[(1, 9), (2, 6), (3, 9)],
        ),
        (
            "|abcdefgh\nab\nabcdef",
            "$VjjQ",
            "abcdefgh\nab\nabcde|f",
            &[(1, 5), (2, 1), (3, 5)],
        ),
        // 置いてある組に重ねる。`G` は列を保ち（`nostartofline`）、短い 2 行目で詰めた列（3）で置く
        (
            "foo.bar\n | !?",
            "bQvGQgUiw",
            "foo.BAR\n  |!?",
            &[(1, 3), (1, 4), (2, 2)],
        ),
        (
            LINES,
            "VjjQ",
            "abc\ndef\ng|hi\njkl",
            &[(1, 1), (2, 1), (3, 1)],
        ),
        (
            text,
            "<C-v>lljjQ",
            "abcdef\nab\nab|cdef",
            &[(1, 2), (2, 1), (3, 2)],
        ),
        (
            text,
            "lll<C-v>jjhhQ",
            "abcdef\nab\na|bcdef",
            &[(1, 1), (2, 1), (3, 1)],
        ),
        (
            text,
            "$<C-v>jjQ",
            "abcdef\nab\nabcde|f",
            &[(1, 5), (2, 1), (3, 5)],
        ),
        (
            text,
            "vjjQ",
            "abcdef\nab\n|abcdef",
            &[(1, 0), (2, 0), (3, 0)],
        ),
        (
            text,
            "lllvjjQ",
            "abcdef\nab\nabc|def",
            &[(1, 3), (2, 1), (3, 3)],
        ),
    ]);
}

/// `Ctrl-L` は置いたカーソルを消し、`gQ` は消した組とそのときの主のカーソルを戻す。置いてある間の `gQ` は何もしない
#[test]
fn ctrl_l_removes_the_cursors_and_gq_brings_them_back() {
    check(&[
        (LINES, "QjQ<C-l>", "abc\nd|ef\nghi\njkl", &[]),
        (
            LINES,
            "QjQ<C-l>jgQ",
            "abc\nd|ef\nghi\njkl",
            &[(1, 1), (2, 1)],
        ),
        (LINES, "QjQgQ", "abc\nd|ef\nghi\njkl", &[(1, 1), (2, 1)]),
        (LINES, "Q<C-l><C-l>gQ", LINES, &[(1, 1)]),
        (LINES, "gQ", LINES, &[]),
    ]);
    let mut vim = Harness::new(LINES);
    vim.keys("QjQgQ");
    assert_eq!(
        vim.messages,
        ["Cursors are placed, so gQ does nothing (Ctrl-L removes them)"]
    );
}

/// `Ctrl-L` は検索の強調も消す（Neovim の既定の `Ctrl-L`）
#[test]
fn ctrl_l_hides_the_search_highlight() {
    let mut vim = Harness::new(LINES);
    vim.keys("/e<CR>");
    assert!(vim.vim.search_highlight().is_some());
    vim.keys("<C-l>");
    assert!(vim.vim.search_highlight().is_none());
}

/// `]C` `[C` は回数分先の置いたカーソルへ移り、端では反対の端へ回る
#[test]
fn bracket_c_steps_between_the_cursors() {
    let three: &[Position] = &[(1, 1), (2, 1), (3, 1)];
    check(&[
        (LINES, "QjQ]C", LINES, &[(1, 1), (2, 1)]),
        (LINES, "QjQjQ]C", LINES, three),
        (LINES, "QjQjQ2]C", "abc\nd|ef\nghi\njkl", three),
        (LINES, "QjQjQ[C", "abc\nd|ef\nghi\njkl", three),
        (LINES, "QjQjQ]C]C]C", "abc\ndef\ng|hi\njkl", three),
        (LINES, "]C", LINES, &[]),
    ]);
}

/// マクロの記録中・再生中は置かず、知らせる（Visual の `Q` なら Visual モードのまま）。`Ctrl-L` と `]C` はよい
#[test]
fn cursors_are_not_placed_while_a_macro_runs() {
    let refused = "Cursors are not placed while a macro is recorded or played";
    for keys in ["qaQq", "qa1Qq", "QjQ<C-l>qagQq"] {
        let mut vim = Harness::new(LINES);
        vim.keys(keys);
        assert_eq!(vim.messages, [refused], "{keys:?}");
        assert_eq!(vim.vim.placed_cursors(), [], "{keys:?}");
    }
    let mut vim = Harness::new(LINES);
    vim.keys("qaVjQ");
    assert_eq!(vim.mode(), ModeKind::VisualLine);
    assert_eq!(vim.vim.placed_cursors(), []);
    let mut vim = Harness::new(LINES);
    vim.keys("QjQqa]C<C-l>q");
    assert_eq!(vim.marked(), LINES);
    assert_eq!(vim.vim.placed_cursors(), []);
    // 再生した `Q` も断る（レジスタ a に `Q` を入れて `@a`）
    let mut vim = Harness::new("|Q\nabc");
    vim.keys("\"ay$j@a");
    assert_eq!(vim.vim.placed_cursors(), []);
}

/// 主のカーソルで終えた変更を、置いたカーソルのそれぞれで `.` と同じく繰り返す
#[test]
fn a_change_is_repeated_at_each_cursor() {
    let ones: &[Position] = &[(1, 1), (2, 1), (3, 1)];
    let zeros: &[Position] = &[(1, 0), (2, 0), (3, 0)];
    let twos: &[Position] = &[(1, 2), (2, 2), (3, 2)];
    check(&[
        (LINES, "Qjx", "ac\nd|f\nghi\njkl", &[(1, 1)]),
        (LINES, "QjjQkx", "ac\nd|f\ngi\njkl", &[(1, 1), (3, 1)]),
        (LINES, "QjQjx", "ac\ndf\ng|i\njkl", &[(1, 1), (2, 1)]),
        (LINES, "VjjQx", "ac\ndf\ng|i\njkl", ones),
        (LINES, "VjjQdw", "a\nd\n|g\njkl", zeros),
        (LINES, "VjjQ3x", "a\nd\n|g\njkl", zeros),
        (LINES, "VjjQx.", "a\nd\n|g\njkl", zeros),
        (LINES, "QjQx.", "a\n|d\nghi\njkl", &[(1, 0), (2, 0)]),
        (LINES, "VjjQ~", "aBc\ndEf\ngH|i\njkl", twos),
        (LINES, "VjjQciwnew<Esc>", "new\nnew\nne|w\njkl", twos),
        (LINES, "VjjQRxy<Esc>", "axy\ndxy\ngx|y\njkl", twos),
        (
            LINES,
            "VjjQoX<Esc>",
            "abc\nX\ndef\nX\nghi\n|X\njkl",
            &[(2, 0), (4, 0), (6, 0)],
        ),
        (
            LINES,
            "VjjQJ",
            "abc def ghi| jkl",
            &[(1, 3), (1, 7), (1, 11)],
        ),
        // 同じ行のカーソルは、前の変更でずれた所で繰り返す
        ("|foo bar baz", "QwQwx", "oo ar |az", &[(1, 0), (1, 3)]),
        ("|foo bar baz", "QwQwx.", "o r |z", &[(1, 0), (1, 2)]),
        ("|foo bar baz", "QwQwciwX<Esc>", "X X |X", &[(1, 0), (1, 2)]),
        (
            "|foo bar baz",
            "QwQwi-<Esc>",
            "-foo -bar |-baz",
            &[(1, 0), (1, 5)],
        ),
        (
            "|foo bar baz",
            "QwQwa-<Esc>",
            "f-oo b-ar b|-az",
            &[(1, 1), (1, 6)],
        ),
        ("|foo bar baz", "QwQwrX", "Xoo Xar |Xaz", &[(1, 0), (1, 4)]),
        // 主のカーソルの変更が失敗したら（`f,` がない行の `x` は消す）、続くキーの変更だけを繰り返す
        (
            "|a,b\nc,d\ne",
            "QjQjQf,x",
            ",b\n,d\n|",
            &[(1, 0), (2, 0), (3, 0)],
        ),
    ]);
}

/// 置いたカーソルで繰り返せなかったら（`t` の先がない）、そのカーソルは外す（Neovim は残す）。空の行の `x` は
/// 失敗でなく、何も消さない変更（主のカーソルでしても、ほかで繰り返す。Neovim は主のカーソルで何も変えなかったら
/// 繰り返さない）
#[test]
fn a_cursor_where_the_change_fails_is_removed() {
    check(&[
        ("a|bc\n\ndef", "QjQjx", "ac\n\nd|f", &[(1, 1), (2, 0)]),
        ("a|bc\n\ndef", "Qjx", "ac\n|\ndef", &[(1, 1)]),
        (
            "|a b\ncd\ne f",
            "QjQjQct X<Esc>",
            "X b\ncd\n|X f",
            &[(1, 0), (3, 0)],
        ),
    ]);
}

/// 元に戻すは 1 回で、置いたカーソルのそれぞれの変更も戻す。置いたカーソルは戻した編集に追従する
#[test]
fn one_undo_takes_back_the_change_at_every_cursor() {
    let ones: &[Position] = &[(1, 1), (2, 1), (3, 1)];
    check(&[
        // 主のカーソルは、変更のコマンドを打ち始めた所（Neovim 0.13 と同じ。`Vjj` で下へ動いた 3 行目）。
        // 置いたカーソルは 3 つのまま戻る
        (LINES, "VjjQxu", "abc\ndef\ng|hi\njkl", ones),
        (LINES, "VjjQxu<C-r>", "a|c\ndf\ngi\njkl", ones),
        (LINES, "QjQxu", "abc\nd|ef\nghi\njkl", &[(1, 1), (2, 1)]),
        (
            "|foo bar baz",
            "QwQwi-<Esc>u",
            "foo bar |baz",
            &[(1, 0), (1, 4)],
        ),
    ]);
    let mut vim = Harness::new(LINES);
    vim.keys("VjjQI# <Esc>u");
    assert_eq!(vim.text.as_str(), "abc\ndef\nghi\njkl");
}

/// 隣り合う字に置いたカーソル: 前のカーソルで入れた文字列は、次のカーソルの字の前に入るので、次のカーソルは元の
/// 字の上に残る（入った文字列の頭に残ると、そこで繰り返す変更が 1 文字ずれる）
#[test]
fn cursors_on_adjacent_characters_stay_on_their_characters() {
    check(&[
        ("|abc", "QlQla-<Esc>", "a-b-c|-", &[(1, 1), (1, 3)]),
        ("|abc", "QlQli-<Esc>", "-a-b|-c", &[(1, 0), (1, 2)]),
    ]);
}

/// 繰り返したあとの主のカーソルと置いたカーソルは、Normal モードで置ける位置に寄せる（ほかのカーソルの変更で
/// 行が縮んでも、行末より後ろに残さない）。置いたカーソルは、Neovim では行末の後ろ（`(1, 4)`）に残る
#[test]
fn cursors_stay_within_the_line_after_a_repeat() {
    check(&[
        ("foo| bar", "*Nzq*lQD", "foo| ", &[(1, 3)]),
        (" fo|o", "*Nzqgn$QD", "| ", &[(1, 0)]),
    ]);
}

/// 置いたカーソルで最後の行を消したとき、その行にあったカーソル（主のカーソルも）は、残った最後の行の頭へ寄せる
/// （Neovim 0.13 と同じ。真ん中の行を消したときの、次の行の頭と揃う）。あとの `x` `i` で、主のカーソルと繰り返した
/// カーソルが別の所にあることが分かる
#[test]
fn cursors_on_a_last_line_deleted_at_a_cursor_go_to_the_start_of_the_new_last_line() {
    check(&[
        ("ab\nc|d\nef", "jQkdd", "|ab", &[(1, 1)]),
        ("ab\nc|d\nef", "jQkddx", "|", &[(1, 0)]),
        ("abc\nd|e\nfgh", "jllQkddiZ<Esc>", "|ZabZc", &[(1, 3)]),
        (
            "<i>t</i>\nfoo ba|r\nfoo bar",
            "*Nzqgndd",
            "|<i>t</i>",
            &[(1, 0), (1, 4)],
        ),
        // 真ん中の行を消したときは、次の行の頭へ（前から同じ）
        (
            "abc\nd|e\nfgh\nijk",
            "jjlQkkddiZ<Esc>",
            "abc\nfg|Zh",
            &[(2, 2)],
        ),
    ]);
}

/// 変更を始めたときに主のカーソルの所になかった置いたカーソルは、主のカーソルの変更で消えた所に寄せられて主の
/// カーソルの所へ来ても、そこで変更を繰り返す（Neovim 0.13 と同じ）
#[test]
fn a_cursor_moved_onto_the_main_cursor_by_the_change_repeats_it() {
    check(&[("ab|c\nd", "Q0dd", "|", &[(1, 0)])]);
}

/// 入力を始める所が、主のカーソルか先に繰り返したカーソルの入力に重なった置いたカーソルは、そのカーソルとまとめ、
/// 入力を打たない（同じ行の `A`・`I`。Neovim 0.13 と同じ）
#[test]
fn cursors_starting_to_type_at_the_same_place_are_merged() {
    check(&[
        ("  foo fo|o", "*Nzq*AZ<Esc>", "  foo foo|Z", &[(1, 9)]),
        ("xy|z", "Q0AZ<Esc>", "xyz|Z", &[]),
        ("ab|c de", "Q0wQI-<Esc>", "|-abc de", &[(1, 0)]),
        ("a|b\ncd", "QjAZ<Esc>", "abZ\ncd|Z", &[(1, 2)]),
    ]);
}

/// 主のカーソルの変更で、置いたカーソルの位置ちょうどに入った文字列（`a` `i` で打った文字・`O` で開いた行）は、
/// 置いたカーソルの字の前に入る。置いたカーソルは元の字の上に残り、そこで繰り返す（Neovim 0.13 と同じ）
#[test]
fn text_the_main_cursor_puts_at_a_cursor_goes_before_it() {
    check(&[
        ("|abc", "lQha-<Esc>", "a|-b-c", &[(1, 3)]),
        ("|abc", "lQhi-<Esc>", "|-a-bc", &[(1, 2)]),
        ("a|bc", "0QlOZ<Esc>", "|Z\nZ\nabc", &[(2, 0)]),
    ]);
}

/// 元に戻したあと、置いたカーソルは変更の前と同じ字の上に戻る（戻した文字列が置いたカーソルの位置ちょうどに
/// 入っても）。`lQhxu` は Neovim 0.13 で確かめた。置いたカーソルで消したあとの例（`QlQlxu` など）は、headless の
/// Neovim が `x` を置いたカーソルで繰り返さないので確かめられず、zz の決め（段が覚えた前の組に戻す）
#[test]
fn undo_puts_the_cursors_back_on_their_characters() {
    check(&[
        ("|abc", "lQhxu", "|abc", &[(1, 1)]),
        ("|abc", "Qllxu", "ab|c", &[(1, 0)]),
        ("|abc", "QlQlxu", "ab|c", &[(1, 0), (1, 1)]),
        // やり直すと、変更の後の組（消して重なった 1 つ）に戻る
        ("|abc", "QlQlxu<C-r>", "|", &[(1, 0)]),
    ]);
}

/// 変更のあとで置いたり外したりしたら、元に戻しても段の前の組には戻さない（置いたカーソルは戻した編集に追従する
/// だけ。あとから置いたカーソルを消さない）
#[test]
fn undo_keeps_cursors_placed_after_the_change() {
    check(&[
        ("|abcd", "Qlllxhu", "abc|d", &[(1, 0)]),
        // `x` のあと（`bcd`、置いたカーソルは `b`）に `c` へも置く。戻すと、置いたカーソルは `a` と `c` の上
        ("|abcde", "QllllxhQu", "abcd|e", &[(1, 0), (1, 2)]),
    ]);
}

/// `:s` と、置いたカーソルの外での編集（マクロの再生）は主のカーソルの所だけを変え、置いたカーソルは追従する
#[test]
fn substitute_and_macros_change_only_at_the_main_cursor() {
    check(&[
        (
            LINES,
            "QjQ:s/e/E/<CR>",
            "abc\n|dEf\nghi\njkl",
            &[(1, 1), (2, 1)],
        ),
        (LINES, "qaxqjQk@a", "|a\ndef\nghi\njkl", &[(2, 1)]),
    ]);
}

/// 置いたカーソルは、ほかの編集（エディタが打った文字）に追従する
#[test]
fn placed_cursors_follow_typed_text() {
    let mut vim = Harness::new("|abc\ndef");
    vim.keys("jQki");
    vim.keys("xy<CR>");
    assert_eq!(vim.text.as_str(), "xy\nabc\ndef");
    assert_eq!(placed(&vim), [(3, 0)]);
}

proptest! {
    /// 行ごとに 1 つずつ（行頭に）カーソルを置いて変更すると、置かずに各行で同じキーを打ったのと同じテキストになる。
    /// 置いたカーソルは、そのとき各行でカーソルが止まる所にある
    #[test]
    fn a_change_at_cursors_on_every_line_is_the_change_on_each_line(
        lines in prop::collection::vec("[ab ,]{1,6}", 1..6),
        keys in prop::sample::select(vec![
            "x", "2x", "dw", "D", "~", "rX", "i-<Esc>", "A;<Esc>", "I# <Esc>", "ciwX<Esc>",
            "cwYZ<Esc>", "x.", "Rpq<Esc>", "s<Esc>",
        ]),
    ) {
        let mut vim = Harness::new(&format!("|{}", lines.join("\n")));
        vim.keys("VG0Q");
        prop_assert_eq!(vim.vim.placed_cursors().len(), lines.len());
        vim.keys(keys);
        let mut expected = Vec::new();
        let mut stops = Vec::new();
        for (index, line) in lines.iter().enumerate() {
            let mut alone = Harness::new(&format!("|{line}"));
            alone.keys(keys);
            stops.push((index + 1, alone.selection.start));
            expected.push(alone.text.as_str().to_string());
        }
        prop_assert_eq!(vim.text.as_str(), expected.join("\n"));
        let (last, main) = stops[stops.len() - 1];
        prop_assert_eq!(vim.selection.start, vim.text.as_str().len() - expected[last - 1].len() + main);
        // 失敗した行のカーソルは外すので、残ったものはどれも、その行でカーソルが止まる所
        for cursor in placed(&vim) {
            prop_assert!(stops.contains(&cursor), "{:?} not in {:?}", cursor, stops);
        }
        // 変更ごとに 1 回（`x.` は 2 回）
        vim.keys(if keys == "x." { "uu" } else { "u" });
        prop_assert_eq!(vim.text.as_str(), lines.join("\n"));
    }
}

/// `zq` と検索のキーは、一致すべての頭に置く。主のカーソルは動かさない（主のカーソルの所の一致にも置く）。
/// 置く所は Neovim 0.13.0 の `zq*` `zqn` `zqgn` と同じ（Neovim は `zqn` で主のカーソルを動かすが、zz は動かさない）
#[test]
fn zq_places_a_cursor_at_every_match() {
    let text = "|foo bar foo\nbaz foo foox";
    let words: &[Position] = &[(1, 0), (1, 8), (2, 4)];
    let all: &[Position] = &[(1, 0), (1, 8), (2, 4), (2, 8)];
    // `gg` は列を保つ（Neovim の既定の `nostartofline`）ので、主のカーソルは 1 行目の 2 つ目の foo
    let found = "foo bar |foo\nbaz foo foox";
    check(&[
        (text, "zq*", text, words),
        (text, "zq#", text, words),
        (text, "/foo<CR>ggzqn", found, all),
        (text, "/foo<CR>ggzqN", found, all),
        (text, "/foo<CR>ggzqgn", found, all),
        (text, "/foo<CR>ggzqgN", found, all),
        // カーソルの上か後ろの語（`*` と同じ）
        (
            "foo |bar foo bar",
            "zq*",
            "foo |bar foo bar",
            &[(1, 4), (1, 12)],
        ),
        // もう置いてある所はそのまま、ほかに置き足す
        (
            "|foo bar foo",
            "wQbzq*",
            "|foo bar foo",
            &[(1, 0), (1, 4), (1, 8)],
        ),
        // 行末の改行に当たる一致は、その行の最後の文字に置く
        ("|ab\ncd", "/\\n<CR>zqn", "a|b\ncd", &[(1, 1), (2, 1)]),
    ]);
}

/// `zq*` `zq#` は `*` `#` と同じく、カーソルの語を直前の検索にして強調を出す（そのあと `n` が効く）。`zqn` は
/// `:noh` で消した強調をまた出す（`n` と同じ）
#[test]
fn zq_star_sets_the_last_search_and_its_highlight() {
    let mut vim = Harness::new("|foo bar foo");
    vim.keys("zq*");
    let search = vim.vim.memory.last_search.clone().unwrap();
    assert_eq!(search.pattern, r"(?-u:\b)foo(?-u:\b)");
    assert_eq!(search.direction, crate::pattern::Direction::Forward);
    assert!(vim.vim.search_highlight().is_some());
    vim.keys("n");
    assert_eq!(vim.marked(), "foo bar |foo");

    let mut vim = Harness::new("|foo bar foo");
    vim.keys("zq#");
    let search = vim.vim.memory.last_search.clone().unwrap();
    assert_eq!(search.direction, crate::pattern::Direction::Backward);

    let mut vim = Harness::new("|foo bar foo");
    vim.keys("/bar<CR>:noh<CR>");
    assert!(vim.vim.search_highlight().is_none());
    vim.keys("zqn");
    assert!(vim.vim.search_highlight().is_some());
    assert_eq!(placed(&vim), [(1, 4)]);
}

/// `zq*` のあとの変更は、すべての語で繰り返す
#[test]
fn a_change_after_zq_star_is_made_at_every_match() {
    check(&[
        (
            "|foo bar foo\nbaz foo foox",
            "zq*ciwnew<Esc>",
            "ne|w bar new\nbaz new foox",
            &[(1, 2), (1, 10), (2, 6)],
        ),
        ("|ab ab ab", "zq*x", "|b b b", &[(1, 0), (1, 2), (1, 4)]),
    ]);
}

/// 検索がない・一致がない・カーソルの後ろに語がないときは、知らせて置かない
#[test]
fn zq_without_a_match_places_nothing() {
    for (text, keys, message) in [
        ("|foo bar", "zqn", "E35: No previous regular expression"),
        ("|foo bar", "zqgn", "E35: No previous regular expression"),
        ("|   ", "zq*", "E348: No string under cursor"),
    ] {
        let mut vim = Harness::new(text);
        vim.keys(keys);
        assert_eq!(vim.messages, [message], "{keys:?}");
        assert_eq!(vim.vim.placed_cursors(), [], "{keys:?}");
        assert!(vim.vim.pending.is_idle(), "{keys:?}");
    }
    let mut vim = Harness::new("|foo bar");
    vim.keys("/bar<CR>");
    vim.keys(":s/bar/baz/<CR>");
    vim.messages.clear();
    vim.keys("zqn");
    assert_eq!(vim.messages, ["E486: Pattern not found: bar"]);
    assert_eq!(vim.vim.placed_cursors(), []);
}

/// `zq` のあとの検索でないキー（`zqw` `zqj`）は、知らせて何もしない。次のキーはふつうに効く
#[test]
fn zq_with_another_key_tells_and_does_nothing() {
    let refused = "zq places cursors at search matches: type n, N, gn, * or # after it";
    for keys in ["zqw", "zqj", "zq3", "zqgg", "zqgw"] {
        let mut vim = Harness::new("|foo bar foo");
        vim.keys(keys);
        assert_eq!(vim.messages, [refused], "{keys:?}");
        assert_eq!(vim.marked(), "|foo bar foo", "{keys:?}");
        assert_eq!(vim.vim.placed_cursors(), [], "{keys:?}");
        assert!(vim.vim.pending.is_idle(), "{keys:?}");
    }
    let mut vim = Harness::new("|foo bar foo");
    vim.keys("zqww");
    assert_eq!(vim.marked(), "foo |bar foo");
    // Esc は打ちかけをやめるだけ
    let mut vim = Harness::new("|foo bar foo");
    vim.keys("zq<Esc>*");
    assert_eq!(vim.messages, Vec::<String>::new());
    assert_eq!(vim.marked(), "foo bar |foo");
    assert_eq!(vim.vim.placed_cursors(), []);
}

/// Visual モードの `zq` はない（`z` のあとの `q` は Normal だけ）
#[test]
fn visual_zq_does_nothing() {
    let mut vim = Harness::new("|foo bar foo");
    vim.keys("vzq*");
    assert_eq!(vim.vim.placed_cursors(), []);
}

/// 打ちかけのキーとして `zq` `zqg` を出す
#[test]
fn zq_shows_as_pending_keys() {
    let mut vim = Harness::new("|foo");
    vim.keys("zq");
    assert_eq!(vim.vim.pending_keys(), "zq");
    vim.keys("g");
    assert_eq!(vim.vim.pending_keys(), "zqg");
}

/// 置くと 10,000 個を超えるなら、1 つも置かずに知らせる
#[test]
fn zq_places_nothing_past_the_limit() {
    let text = format!("|{}", "a ".repeat(crate::vim::PlacedCursors::MAX + 1));
    let mut vim = Harness::new(&text);
    vim.keys("zq*");
    assert_eq!(
        vim.messages,
        ["That would be more than 10000 cursors, so none were placed"]
    );
    assert_eq!(vim.vim.placed_cursors(), []);
    // ちょうど上限なら置く
    let text = format!("|{}", "a ".repeat(crate::vim::PlacedCursors::MAX));
    let mut vim = Harness::new(&text);
    vim.keys("zq*");
    assert_eq!(
        vim.vim.placed_cursors().len(),
        crate::vim::PlacedCursors::MAX
    );
}

/// マクロの記録中・再生中は置かず、知らせる（`*` の検索も変えない）
#[test]
fn zq_is_refused_while_a_macro_runs() {
    let mut vim = Harness::new("|foo bar foo");
    vim.keys("qazq*q");
    assert_eq!(
        vim.messages,
        ["Cursors are not placed while a macro is recorded or played"]
    );
    assert_eq!(vim.vim.placed_cursors(), []);
    assert!(vim.vim.memory.last_search.is_none());
}

/// Normal モードの Alt-クリック（Shell が押したバイト位置を渡す）は、その所に置き、もう置いてあれば外す。主のカーソルは
/// 動かさない。行末（改行の上）を押したら、行の最後の文字に置く。打ちかけのキーはやめる
#[test]
fn a_click_toggles_a_cursor_where_it_is_pressed() {
    use crate::vim::{Event, Reaction};
    let mut vim = Harness::new(LINES);
    assert!(matches!(
        vim.handle(Event::CursorToggledAt(5)),
        Reaction::Handled(_)
    ));
    assert_eq!(placed(&vim), [(2, 1)]);
    assert_eq!(vim.marked(), LINES);
    vim.handle(Event::CursorToggledAt(3));
    assert_eq!(placed(&vim), [(1, 2), (2, 1)]);
    vim.handle(Event::CursorToggledAt(5));
    assert_eq!(placed(&vim), [(1, 2)]);
    // 打ちかけの `d` はやめる（次の `w` はただの移動）
    vim.keys("d");
    vim.handle(Event::CursorToggledAt(9));
    vim.keys("l");
    assert_eq!(vim.marked(), "ab|c\ndef\nghi\njkl");
    assert_eq!(placed(&vim), [(1, 2), (3, 1)]);
    assert!(vim.vim.pending.is_idle());
}

/// Normal モードでなければ、Alt-クリックは受けない（Insert モードはエディタコンポーネントに任せる）。マクロの記録中は
/// 断って知らせる
#[test]
fn a_click_outside_normal_mode_is_not_taken() {
    use crate::vim::{Event, Reaction};
    for keys in ["i", "v", "V"] {
        let mut vim = Harness::new(LINES);
        vim.keys(keys);
        assert_eq!(
            vim.handle(Event::CursorToggledAt(5)),
            Reaction::PassThrough,
            "{keys:?}"
        );
        assert_eq!(vim.vim.placed_cursors(), [], "{keys:?}");
    }
    let mut vim = Harness::new(LINES);
    vim.keys("qa");
    vim.handle(Event::CursorToggledAt(5));
    assert_eq!(
        vim.messages,
        ["Cursors are not placed while a macro is recorded or played"]
    );
    assert_eq!(vim.vim.placed_cursors(), []);
}

/// Alt-クリックで置いたカーソルでも、主のカーソルの変更を繰り返す
#[test]
fn a_change_is_repeated_at_a_clicked_cursor() {
    use crate::vim::Event;
    let mut vim = Harness::new(LINES);
    vim.handle(Event::CursorToggledAt(5));
    vim.keys("x");
    assert_eq!(vim.marked(), "a|c\ndf\nghi\njkl");
}
