//! 文（`(` `)` と `is` `as`）。期待値は Neovim（`nvim --clean --headless`）で確かめた。
//!
//! 文の終わりは `.` `!` `?`（後ろに `)` `]` `"` `'` が続いてよい）のあとに空白か行末が来た所。空の行と、
//! 段落・セクションの始まりの行（nroff のマクロ `.PP` `.SH` など・改ページ）も文の境目（`:help sentence`）

use crate::text::TextSource as _;
use proptest::prelude::*;

use super::Harness;
use crate::vim::state::VisualKind;

/// `(テキスト, キー, 結果)`。カーソルは `|`
fn check(cases: &[(&str, &str, &str)]) {
    for &(text, keys, expected) in cases {
        let mut vim = Harness::new(text);
        vim.keys(keys);
        assert_eq!(vim.marked(), expected, "{text:?} {keys:?}");
    }
}

/// `(テキスト, キー, 結果, 動かない側の端)`。結果は文字単位の Visual モードで、カーソル（`|`）は選択の動く側の端
fn check_visual(cases: &[(&str, &str, &str, usize)]) {
    for &(text, keys, expected, anchor) in cases {
        let mut vim = Harness::new(text);
        vim.keys(keys);
        let visual = vim.vim.mode.visual().expect("Visual モードのまま");
        assert_eq!(visual.kind, VisualKind::Char, "{text:?} {keys:?}");
        let mut marked = vim.text().whole().to_string();
        marked.insert(visual.head, '|');
        assert_eq!(
            (marked.as_str(), visual.anchor),
            (expected, anchor),
            "{text:?} {keys:?}"
        );
    }
}

const TEXT: &str = "One two.  Th|ree four!  Five six?";

#[test]
fn parentheses_move_by_sentences() {
    check(&[
        (
            "|One two.  Three four!  Five six?\nSeven.",
            ")",
            "One two.  |Three four!  Five six?\nSeven.",
        ),
        (
            "|One two.  Three four!  Five six?\nSeven.",
            "2)",
            "One two.  Three four!  |Five six?\nSeven.",
        ),
        (
            "|One two.  Three four!  Five six?\nSeven.",
            "3)",
            "One two.  Three four!  Five six?\n|Seven.",
        ),
        // 最後の文の後ろは最後の文字
        (
            "|One two.  Three four!  Five six?\nSeven.",
            "4)",
            "One two.  Three four!  Five six?\nSeven|.",
        ),
        ("a. |b", ")", "a. |b"),
        ("|a.  b", "$)", "a.  |b"),
        (
            "One two.  Three four!  Five six?\nSev|en.",
            "(",
            "One two.  Three four!  Five six?\n|Seven.",
        ),
        (
            "One two.  Three four!  Five six?\nSev|en.",
            "3(",
            "One two.  |Three four!  Five six?\nSeven.",
        ),
        ("One two.  Th|ree four!", "(", "One two.  |Three four!"),
        // テキストの先頭の終わりの記号からの `(` は、次の文の始まりへ進む（Neovim の癖）
        ("|. a", "(", ". |a"),
        ("|.\t", "(", ".|\t"),
    ]);
}

/// 回数の分の文がなければ動かない
#[test]
fn parentheses_with_too_large_a_count_do_not_move() {
    check(&[
        (
            "|One two.  Three four!  Five six?\nSeven.",
            "9)",
            "|One two.  Three four!  Five six?\nSeven.",
        ),
        (
            "One two.  Three four!  Five six?\nSev|en.",
            "9(",
            "One two.  Three four!  Five six?\nSev|en.",
        ),
    ]);
}

/// 終わりの記号の後ろの `)` `]` `"` `'` は文に含める。後ろに空白も行末もない `.` は文の終わりではない
#[test]
fn closing_characters_and_dots_inside_words() {
    check(&[
        (
            "|He said \"Hi.\"  Then (he) left.)  Ok.",
            ")",
            "He said \"Hi.\"  |Then (he) left.)  Ok.",
        ),
        (
            "|He said \"Hi.\"  Then (he) left.)  Ok.",
            "2)",
            "He said \"Hi.\"  Then (he) left.)  |Ok.",
        ),
        ("|e.g.x and so. On", ")", "e.g.x and so. |On"),
    ]);
}

/// 空の行・段落とセクションの始まりの行（nroff のマクロ・改ページ）も文の境目。知らないマクロは境目ではない
#[test]
fn empty_lines_and_paragraph_starts_are_boundaries() {
    check(&[
        ("|a b\n\nc d", ")", "a b\n|\nc d"),
        ("|a b\n\nc d", "2)", "a b\n\n|c d"),
        ("a b\n\nc |d", "(", "a b\n\n|c d"),
        ("a b\n\nc |d", "2(", "a b\n|\nc d"),
        ("|a b\n.PP\nc d", ")", "a b\n|.PP\nc d"),
        ("|a b\n.PP\nc d", "2)", "a b\n.PP\n|c d"),
        ("|a b\n.SH x\nc d", ")", "a b\n|.SH x\nc d"),
        ("|a b\n.PX\nc d", ")", "a b\n.PX\nc |d"),
        ("|a b\n\u{c}c d", ")", "a b\n|\u{c}c d"),
    ]);
}

#[test]
fn operators_with_parentheses() {
    check(&[
        (
            "|One two.  Three four!  Five six?",
            "d)",
            "|Three four!  Five six?",
        ),
        ("|One two.  Three four!  Five six?", "d2)", "|Five six?"),
        (
            "One two.  Three fo|ur!  Five six?",
            "d(",
            "One two.  |ur!  Five six?",
        ),
        (
            "One two.  Three fo|ur!  Five six?",
            "c)X<Esc>",
            "One two.  Three fo|XFive six?",
        ),
        (
            "One two.  Three fo|ur!  Five six?",
            "y)P",
            "One two.  Three four! | ur!  Five six?",
        ),
        // 最後の文なら最後の文字まで
        (
            "One two.  Three four!  Five |six?",
            "d)",
            "One two.  Three four!  Five| ",
        ),
        // 行頭からの `d(` で終わりが行頭になると、行の終わりまでにする（字下げの中からなら行単位）
        ("a b\n\n  |c. d", "d(", "a b\n|c. d"),
    ]);
}

/// 終わりが行頭になる `d` で、始まりが字下げの中なら行単位になり、保っていた列ではなく最初の空白でない文字へ
/// 置く（Neovim の `end_adjusted`。文に限らず、終わりが行頭の排他的なモーションはどれも同じ）
#[test]
fn delete_that_became_linewise_lands_on_the_first_non_blank() {
    check(&[
        ("\n|  t'.", "d(", "  |t'."),
        ("    |ab\n  cd xy", "d/  cd<CR>", "  |cd xy"),
    ]);
}

/// `is` は文か文の間の空白、`as` は文と後ろの空白（後ろになければ前の空白）。回数は `is` なら空白も 1 つと数える
#[test]
fn sentence_objects() {
    check(&[
        (TEXT, "das", "One two.  |Five six?"),
        (TEXT, "dis", "One two.  |  Five six?"),
        (TEXT, "d2as", "One two|."),
        (TEXT, "d2is", "One two.  |Five six?"),
        (TEXT, "d3is", "One two. | "),
        (TEXT, "cisX<Esc>", "One two.  |X  Five six?"),
        (TEXT, "casX<Esc>", "One two.  |XFive six?"),
        (
            TEXT,
            "yis$p",
            "One two.  Three four!  Five six?Three four|!",
        ),
        (
            TEXT,
            "yas$p",
            "One two.  Three four!  Five six?Three four! | ",
        ),
        (TEXT, "gUis", "One two.  |THREE FOUR!  Five six?"),
        (
            "One two.  Three four!  Five s|ix?",
            "das",
            "One two.  Three four|!",
        ),
        // 文の間の空白の上なら、`as` は空白と次の文、`is` は空白だけ
        ("One two. | Three four!", "das", "One two|."),
        ("One two. | Three four!", "dis", "One two.|Three four!"),
        // 行末で終わる文は改行まで
        ("|One two.\nThree four.", "das", "|Three four."),
        ("One two.\n|\nThree four.", "das", "One two.\n|Three four."),
        ("|!", "das", "|"),
    ]);
}

#[test]
fn repeat_and_macros() {
    check(&[
        (TEXT, "das.", "One two|."),
        (
            "One two.  Th|ree four!  Five six?  Seven.",
            "dis.",
            "One two.|Five six?  Seven.",
        ),
        (
            "|One two.  Three four!  Five six?  Seven.",
            "qadasq@a",
            "|Five six?  Seven.",
        ),
        (
            "|One two.  Three four!  Five six?  Seven.",
            "d).",
            "|Five six?  Seven.",
        ),
    ]);
}

/// Visual モードの `is` `as` は、選択の始めと終わりが同じなら文を選び、違えば動く側の端から広げる。
/// 行単位の Visual も文字単位になる
#[test]
fn visual_selects_and_extends_sentences() {
    check_visual(&[
        (TEXT, "vis", "One two.  Three four|!  Five six?", 10),
        (TEXT, "vas", "One two.  Three four! | Five six?", 10),
        (TEXT, "vasas", "One two.  Three four!  Five six|?", 10),
        (TEXT, "visis", "One two.  Three four! | Five six?", 10),
        (TEXT, "v2is", "One two.  Three four! | Five six?", 10),
        (TEXT, "visoas", "|One two.  Three four!  Five six?", 20),
        (
            "One two.  Three four!  Five s|ix?",
            "vasoas",
            "One two.|  Three four!  Five six?",
            31,
        ),
        (TEXT, "vlis", "One two.  Three four|!  Five six?", 12),
        (TEXT, "Vis", "One two.  Three four|!  Five six?", 10),
        (TEXT, "v)", "One two.  Three four!  |Five six?", 12),
        // Visual モードなら最後の行の行末に置く
        (
            "One two.  Three four!  Five s|ix?",
            "v)",
            "One two.  Three four!  Five six?|",
            29,
        ),
    ]);
    check(&[
        (
            "One two.  Three four!  Five s|ix?",
            "v)d",
            "One two.  Three four!  Five |s",
        ),
        (TEXT, "vasd", "One two.  |Five six?"),
        (TEXT, "v2)d", "One two.  T|h"),
    ]);
}

/// `(` `)` は動く前の位置を `''` に覚える。オペレータとテキストオブジェクトでも、文を探して動くたびに覚え、
/// コマンドのあとのカーソルが最後に覚えた位置なら 1 つ前に戻す（`d)` は変えず、`yis` は途中の位置を覚える）。
/// `c` なら Insert モードを抜けてから比べる
#[test]
fn sentence_moves_remember_the_position_for_jumping_back() {
    check(&[
        (
            "|One two.  Three four!  Five six?",
            "2)``",
            "|One two.  Three four!  Five six?",
        ),
        (
            "|One two.  Three four!  Five six?",
            "2)````",
            "One two.  Three four!  |Five six?",
        ),
        (
            "One two.  Three four!  Five s|ix?",
            "(``",
            "One two.  Three four!  Five s|ix?",
        ),
        (
            "One two.  Three four!  Five s|ix?",
            "ggm`$d)``",
            "One two.  Three four!  Five si|x",
        ),
        (
            "One two.  Three four!  Five s|ix?",
            "ggm`$d(``",
            "One two.  Three four!  |?",
        ),
        (
            "One two.  Three four!  Five s|ix?",
            "ggm`$y(``",
            "One two.  Three four!  Five six|?",
        ),
        (TEXT, "ggm`fryis``", "One two.  Three four!  |Five six?"),
        (TEXT, "ggm`frdas``", "One two.  Five six|?"),
        (
            TEXT,
            "ggm`frvis<Esc>``",
            "One two.  |Three four!  Five six?",
        ),
        (TEXT, "ggm`frcasX<Esc>``", "One two.  XFive six|?"),
        (TEXT, "ggm`frcasXYZW<Esc>``", "One two.  XYZWFive s|ix?"),
        (TEXT, "ggm`frcisX<Esc>``", "One two.  X  Five six|?"),
        (TEXT, "ggm`frc)XY<Esc>``", "One two.  Three fou|XYFive six?"),
    ]);
}

/// 文の終わりになりやすい文字を多めにしたテキスト。カーソル（`|`）は Normal モードで置ける位置
/// （文字の上か空の行）
fn sentence_text() -> impl Strategy<Value = String> {
    (r"[ab .!?)'\n\t日]{0,24}", any::<prop::sample::Index>()).prop_map(|(text, index)| {
        let on_char_or_empty_line = |at: usize| match text[at..].chars().next() {
            Some('\n') => at == 0 || text[..at].ends_with('\n'),
            Some(_) => true,
            None => text.is_empty(),
        };
        let positions: Vec<usize> = (0..=text.len())
            .filter(|&at| text.is_char_boundary(at) && on_char_or_empty_line(at))
            .collect();
        let at = positions
            .get(index.index(positions.len().max(1)))
            .copied()
            .unwrap_or(0);
        format!("{}|{}", &text[..at], &text[at..])
    })
}

const KEYS: [&str; 20] = [
    "(",
    ")",
    "3(",
    "2)",
    "das",
    "dis",
    "d2as",
    "yis",
    "cisx<Esc>",
    "c)y<Esc>",
    "vis",
    "vas",
    "o",
    "d",
    "V",
    "<C-v>",
    "<Esc>",
    ".",
    "``",
    "gUas",
];

proptest! {
    /// どんな位置からどんなキーを打っても落ちず、カーソルと選択の端は文字の頭
    #[test]
    fn sentence_keys_keep_positions_on_character_boundaries(
        text in sentence_text(),
        keys in prop::collection::vec(prop::sample::select(&KEYS[..]), 0..8),
    ) {
        let mut vim = Harness::new(&text);
        vim.keys(&keys.concat());
        let content = vim.text().whole();
        prop_assert!(vim.selection().end <= content.len());
        prop_assert!(content.is_char_boundary(vim.selection().start));
        prop_assert!(content.is_char_boundary(vim.selection().end));
        if let Some(visual) = vim.vim.mode.visual() {
            prop_assert!(content.is_char_boundary(visual.anchor.min(content.len())));
            prop_assert!(content.is_char_boundary(visual.head.min(content.len())));
        }
    }

}
