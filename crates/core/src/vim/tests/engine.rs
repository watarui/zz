//! 基本の操作

#![expect(
    non_snake_case,
    reason = "キー名の大文字をテスト名に残す（`ggとG` など）"
)]

use super::Harness;
use crate::vim::state::{Register, RegisterKind};

/// Charwise のレジスタ
fn charwise(text: &str) -> Register {
    Register {
        text: text.to_string(),
        kind: RegisterKind::Charwise,
    }
}

/// Linewise のレジスタ
fn linewise(text: &str) -> Register {
    Register {
        text: text.to_string(),
        kind: RegisterKind::Linewise,
    }
}

fn register_text(vim: &Harness) -> Option<&str> {
    vim.vim
        .memory
        .registers
        .unnamed
        .as_ref()
        .map(|register| register.text.as_str())
}

mod motion {
    use super::Harness;
    use crate::key::{Key, Modifier};
    use crate::text::TextSource as _;

    #[test]
    fn hjkl() {
        let mut vim = Harness::new("a|bc\ndef\ng");
        vim.keys("l");
        assert_eq!(vim.marked(), "ab|c\ndef\ng");
        vim.keys("l");
        assert_eq!(vim.marked(), "ab|c\ndef\ng", "行末を越えない");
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
        assert_eq!(vim.marked(), "foo.bar  baz\n|\nqux", "空行で止まる");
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

    /// テキストの端での `w` `e` `b`: 最後の単語の `w` `e` は最後の文字へ、最初の単語の `b` は先頭へ（Vim と同じ）
    #[test]
    fn word_motions_stop_at_the_ends_of_the_text() {
        let mut vim = Harness::new("foo |bar");
        vim.keys("w");
        assert_eq!(vim.marked(), "foo ba|r");
        vim.keys("e");
        assert_eq!(vim.marked(), "foo ba|r");
        let mut vim = Harness::new("foo |bar");
        vim.keys("b");
        assert_eq!(vim.marked(), "|foo bar");
        let mut vim = Harness::new("  |foo");
        vim.keys("b");
        assert_eq!(vim.marked(), "|  foo", "先頭の空白の上で止まる");
    }

    /// 行末からの `w` は、次の行の字下げを飛ばして最初の単語へ（空行でだけ止まる）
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
        // オペレータに渡しても、最後の空白は範囲に入らない
        let mut vim = Harness::new("a\n|   \nb");
        vim.keys("d^");
        assert_eq!(vim.marked(), "a\n| \nb");
    }

    /// `I` は、空白だけの行では最後の空白の後ろに入る（`^` と違い、行末まで進む）
    #[test]
    fn insert_at_line_start_on_a_blank_line_goes_after_the_blanks() {
        let mut vim = Harness::new("a\n|   \nb");
        vim.keys("Ix<Esc>");
        assert_eq!(vim.marked(), "a\n   |x\nb");
    }

    /// 2 行目より後ろでも、`h` は前の文字（複数バイト）の先頭へ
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

    /// 先頭から `w` で止まる所の文字を、テキストの末尾まで順に集める
    fn word_starts(text: &str) -> Vec<String> {
        let buffer = crate::text::StringText::new(text);
        let text = crate::vim::text::VimText::new(&buffer);
        let mut starts = Vec::new();
        let mut offset = 0;
        while offset < text.len() {
            starts.push(text.substring(offset..text.next(offset)));
            offset = text.word_forward(offset, false);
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
    fn command_modifier_passes_through() {
        let mut vim = Harness::new("|abc");
        vim.press((Key::Char('s'), Modifier::Primary), 10);
        assert!(!vim.last_handled);
        assert_eq!(vim.text().whole(), "abc");
    }

    /// 表のためのキー（Delete・Home・End・F2）と、修飾キーの付いた PageUp・PageDown は、どのモードでも受け取らず、
    /// 打ちかけのキーも残す（修飾キーのない PageUp・PageDown は Ctrl-B / Ctrl-F。`more_commands.rs`）
    #[test]
    fn keys_used_only_by_the_table_pass_through() {
        let table_keys = [
            Key::Delete,
            Key::Home,
            Key::End,
            Key::PageUp,
            Key::PageDown,
            Key::F2,
        ];
        let mut vim = Harness::new("a|b\ncd");
        vim.keys("d");
        for key in table_keys {
            let modifier = match key {
                Key::PageUp | Key::PageDown => Modifier::Control,
                _ => Modifier::None,
            };
            vim.press((key, modifier), 10);
            assert!(!vim.last_handled, "{key:?}");
        }
        vim.keys("d");
        let mut without = Harness::new("a|b\ncd");
        without.keys("dd");
        assert_eq!(vim.marked(), without.marked());
        assert_eq!(vim.text().whole(), "cd");
        vim.keys("i");
        for key in table_keys {
            vim.press((key, Modifier::Control), 10);
            assert!(!vim.last_handled, "{key:?}");
        }
        assert_eq!(vim.mode(), crate::vim::ModeKind::Insert);
    }

    #[test]
    fn normal_mode_swallows_unbound_keys() {
        let mut vim = Harness::new("|abc");
        vim.keys("K");
        assert!(vim.last_handled);
        assert_eq!(vim.text().whole(), "abc");
    }
}

mod edit {
    use super::{Harness, charwise, linewise};
    use crate::text::TextSource as _;
    use crate::vim::ModeKind;

    #[test]
    fn x_deletes_char_and_p_pastes() {
        let mut vim = Harness::new("|abc");
        vim.keys("x");
        assert_eq!(vim.marked(), "|bc");
        vim.keys("p");
        assert_eq!(vim.marked(), "b|ac");
        vim.keys("2x");
        assert_eq!(vim.marked(), "|b");
        assert_eq!(vim.vim.memory.registers.unnamed, Some(charwise("ac")));
    }

    #[test]
    fn x_at_line_end_moves_cursor_back() {
        let mut vim = Harness::new("ab|c\nd");
        vim.keys("x");
        assert_eq!(vim.marked(), "a|b\nd");
    }

    #[test]
    fn dd_and_p() {
        let mut vim = Harness::new("one\nt|wo\nthree");
        vim.keys("dd");
        // 列を保つ（Neovim の既定 `nostartofline`）
        assert_eq!(vim.marked(), "one\nt|hree");
        assert_eq!(vim.vim.memory.registers.unnamed, Some(linewise("two\n")));
        vim.keys("p");
        assert_eq!(vim.marked(), "one\nthree\n|two");
        vim.keys("ggP");
        assert_eq!(vim.marked(), "|two\none\nthree\ntwo");
    }

    #[test]
    fn dd_on_last_line_removes_preceding_newline() {
        let mut vim = Harness::new("a\n  |b");
        vim.keys("dd");
        assert_eq!(vim.marked(), "|a");
        assert_eq!(vim.vim.memory.registers.unnamed, Some(linewise("  b\n")));
    }

    #[test]
    fn dd_with_count() {
        let mut vim = Harness::new("1\n|2\n3\n4");
        vim.keys("2dd");
        assert_eq!(vim.marked(), "1\n|4");
        vim.keys("u");
        assert_eq!(vim.text().whole(), "1\n2\n3\n4");
    }

    #[test]
    fn yy_and_upper_p() {
        let mut vim = Harness::new("a|b\ncd");
        vim.keys("yyjP");
        assert_eq!(vim.marked(), "ab\n|ab\ncd");
    }

    #[test]
    fn dw_keeps_newline() {
        let mut vim = Harness::new("foo |bar\nbaz");
        vim.keys("dw");
        assert_eq!(vim.marked(), "foo| \nbaz");
        let mut vim2 = Harness::new("|foo bar");
        vim2.keys("dw");
        assert_eq!(vim2.marked(), "|bar");
    }

    #[test]
    fn cw_changes_to_word_end() {
        let mut vim = Harness::new("|foo bar");
        vim.keys("cwx<Esc>");
        assert_eq!(vim.marked(), "|x bar");
        assert_eq!(vim.mode(), ModeKind::Normal);
    }

    #[test]
    fn cc_keeps_indent() {
        let mut vim = Harness::new("a\n  b|c\nd");
        vim.keys("ccx");
        assert_eq!(vim.marked(), "a\n  x|\nd");
        assert_eq!(vim.mode(), ModeKind::Insert);
    }

    #[test]
    fn upper_d_and_upper_c() {
        let mut vim = Harness::new("ab|cd\ne");
        vim.keys("D");
        assert_eq!(vim.marked(), "a|b\ne");
        vim.keys("0C");
        assert_eq!(vim.marked(), "|\ne");
        assert_eq!(vim.mode(), ModeKind::Insert);
    }

    /// `d$` と `de` と `d0`（`$` は関数名に使えない）
    #[test]
    fn d_underscore_de_and_d0() {
        let mut vim = Harness::new("ab|cd ef");
        vim.keys("de");
        assert_eq!(vim.marked(), "ab| ef");
        vim.keys("d0");
        assert_eq!(vim.marked(), "| ef");
        vim.keys("d$");
        assert_eq!(vim.marked(), "|");
    }

    #[test]
    fn d_upper_g_and_dgg() {
        let mut vim = Harness::new("1\n|2\n3");
        vim.keys("dG");
        assert_eq!(vim.marked(), "|1");
        let mut vim2 = Harness::new("1\n2\n|3");
        vim2.keys("dgg");
        assert_eq!(vim2.marked(), "|");
    }

    #[test]
    fn undo_and_redo() {
        let mut vim = Harness::new("|abc");
        vim.keys("xx");
        assert_eq!(vim.text().whole(), "c");
        vim.keys("u");
        assert_eq!(vim.text().whole(), "bc");
        vim.control('r');
        assert_eq!(vim.text().whole(), "c");
    }

    #[test]
    fn paste_with_count() {
        let mut vim = Harness::new("|a\nb");
        vim.keys("yy2p");
        assert_eq!(vim.text().whole(), "a\na\na\nb");
    }

    #[test]
    fn paste_line_below_last_line() {
        let mut vim = Harness::new("|a\nb");
        vim.keys("yyGp");
        assert_eq!(vim.marked(), "a\nb\n|a");
    }
}

mod mode {
    use super::{Harness, charwise, linewise, register_text};
    use crate::text::StringText;
    use crate::text::TextSource as _;
    use crate::vim::{Event, ModeKind, Reaction, SelectionHead, VimEffect, clamp_normal};

    #[test]
    fn shift_arrow_selects_in_visual() {
        let mut vim = Harness::new("a|bcd");
        vim.keys("<S-Right>");
        assert_eq!(vim.mode(), ModeKind::Visual);
        assert_eq!(vim.selected_text(), "bc");
        vim.keys("<S-Right>");
        assert_eq!(vim.selected_text(), "bcd");
        vim.keys("<S-Left><S-Left>");
        assert_eq!(vim.selected_text(), "b");
        vim.keys("<Esc>");
        assert_eq!(vim.mode(), ModeKind::Normal);
    }

    #[test]
    fn shift_arrow_in_insert_left_to_editor() {
        let mut vim = Harness::insert("a|bc");
        vim.keys("<S-Right>");
        assert!(!vim.last_handled);
        assert_eq!(vim.mode(), ModeKind::Insert);
    }

    #[test]
    fn i_and_esc() {
        let mut vim = Harness::new("ab|c");
        vim.keys("ixy<Esc>");
        assert_eq!(vim.marked(), "abx|yc");
        assert_eq!(vim.mode(), ModeKind::Normal);
    }

    #[test]
    fn a_and_upper_a() {
        let mut vim = Harness::new("a|bc\nd");
        vim.keys("aX<Esc>");
        assert_eq!(vim.marked(), "ab|Xc\nd");
        vim.keys("AY<Esc>");
        assert_eq!(vim.marked(), "abXc|Y\nd");
    }

    #[test]
    fn I() {
        let mut vim = Harness::new("  ab|c");
        vim.keys("I-<Esc>");
        assert_eq!(vim.marked(), "  |-abc");
    }

    #[test]
    fn o_and_upper_o_keep_indent() {
        let mut vim = Harness::new("  a|b\nc");
        vim.keys("o");
        assert_eq!(vim.marked(), "  ab\n  |\nc");
        vim.keys("x<Esc>");
        vim.keys("O");
        assert_eq!(vim.marked(), "  ab\n  |\n  x\nc");
    }

    #[test]
    fn esc_at_line_start_keeps_cursor() {
        let mut vim = Harness::new("a\n|b");
        vim.keys("i<Esc>");
        assert_eq!(vim.marked(), "a\n|b");
    }

    #[test]
    fn ctrl_bracket_returns_to_normal() {
        let mut vim = Harness::insert("|a");
        vim.control('[');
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
        assert_eq!(vim.vim.memory.registers.unnamed, Some(charwise("bc")));
    }

    #[test]
    fn visual_select_backward_and_yank() {
        let mut vim = Harness::new("abc|d");
        vim.keys("vhh");
        assert_eq!(vim.selected_text(), "bcd");
        vim.keys("y");
        assert_eq!(vim.marked(), "a|bcd");
        assert_eq!(register_text(&vim), Some("bcd"));
    }

    #[test]
    fn visual_head_is_the_moving_end_of_the_selection() {
        let mut vim = Harness::new("a|bcd\nef");
        assert_eq!(vim.vim.visual_head(), None);
        vim.keys("vl");
        assert_eq!(vim.vim.visual_head(), Some(2));
        vim.keys("o");
        assert_eq!(vim.vim.visual_head(), Some(1));
        vim.keys("<Esc>Vj");
        assert_eq!(vim.vim.visual_head(), Some(6));
        vim.keys("<Esc>");
        assert_eq!(vim.vim.visual_head(), None);
    }

    #[test]
    fn visual_o_swaps_ends() {
        let mut vim = Harness::new("a|bcd");
        vim.keys("vlol");
        assert_eq!(vim.selected_text(), "c");
    }

    /// 文字・行の Visual の `O` は `o` と同じ（矩形だけは左右の角を入れ替える）。期待値は Neovim で確かめた
    #[test]
    fn visual_capital_o_is_o_outside_blocks() {
        for (text, keys, expected) in [
            ("a|bcdef", "vllOhd", "|ef"),
            ("a|bcdef", "vllO<Esc>", "a|bcdef"),
            ("ab|cdef", "vlOOd", "ab|ef"),
            ("a\n|b\nc\nd", "VjOkd", "|d"),
            ("a\n|b\nc\nd", "VjO<Esc>", "a\n|b\nc\nd"),
        ] {
            let mut vim = Harness::new(text);
            vim.keys(keys);
            assert_eq!(vim.marked(), expected, "{text:?} {keys:?}");
        }
    }

    #[test]
    fn visual_line_yank_and_paste() {
        let mut vim = Harness::new("a|a\nbb\ncc");
        vim.keys("Vj");
        assert_eq!(vim.selected_text(), "aa\nbb\n");
        vim.keys("y");
        assert_eq!(vim.vim.memory.registers.unnamed, Some(linewise("aa\nbb\n")));
        vim.keys("Gp");
        assert_eq!(vim.text().whole(), "aa\nbb\ncc\naa\nbb");
    }

    #[test]
    fn visual_line_delete() {
        let mut vim = Harness::new("a\n|b\nc");
        vim.keys("Vd");
        assert_eq!(vim.marked(), "a\n|c");
    }

    #[test]
    fn visual_c_deletes_selection_and_inserts() {
        let mut vim = Harness::new("|abc");
        vim.keys("vlcX");
        assert_eq!(vim.marked(), "X|c");
        assert_eq!(vim.mode(), ModeKind::Insert);
    }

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

    #[test]
    fn mouse_selection_enters_visual() {
        let mut vim = Harness::new("|abcd");
        vim.set_selection(1..3);
        vim.handle(Event::SelectionChanged);
        assert_eq!(vim.mode(), ModeKind::Visual);
        let visual = vim.vim.mode.visual().unwrap();
        assert_eq!(visual.anchor, 1);
        assert_eq!(visual.head, 2);
    }

    /// マウスで下から上へ引っ張って選ぶと（エディタはカーソルを選択の始まりの側に置く）、Visual のカーソル（head）は
    /// 選択の始まりで、起点は終わりの文字。Visual のまま動かすのは始まりの側
    #[test]
    fn mouse_selection_dragged_upward_puts_the_head_at_the_start() {
        let mut vim = Harness::new("|abc\ncd\nef");
        vim.set_selection_with_head(1..8, SelectionHead::Start);
        vim.handle(Event::SelectionChanged);
        assert_eq!(vim.mode(), ModeKind::Visual);
        let visual = vim.vim.mode.visual().unwrap();
        assert_eq!((visual.anchor, visual.head), (7, 1));
        vim.keys("l");
        assert_eq!(vim.selection(), 2..8);
    }

    #[test]
    fn click_on_line_end_newline_is_clamped() {
        let mut vim = Harness::new("ab|\ncd");
        let reaction = vim.handle(Event::SelectionChanged);
        assert_eq!(reaction, Reaction::Handled(vec![VimEffect::MoveCursor(1)]));
    }

    /// Shell が Vim に知らせずに丸める所は、知らせたときに Vim が丸める所と同じ（行末の改行の上なら行の最後の
    /// 文字。書記素クラスタは 1 文字。空の行はそのまま）
    #[test]
    fn clamp_normal_is_where_selection_changed_clamps() {
        let text = StringText::new("ab\n\né\u{301}\n".to_string());
        assert_eq!(clamp_normal(&text, 2), 1);
        assert_eq!(clamp_normal(&text, 1), 1, "文字の上はそのまま");
        assert_eq!(clamp_normal(&text, 3), 3, "空の行");
        // `é` と結合文字（2 + 2 バイト）を 1 文字として、その頭へ
        assert_eq!(clamp_normal(&text, 8), 4);
        let mut vim = Harness::new("ab\n\né\u{301}|\n");
        let reaction = vim.handle(Event::SelectionChanged);
        assert_eq!(reaction, Reaction::Handled(vec![VimEffect::MoveCursor(4)]));
    }
}

mod escape_sequence {
    use super::Harness;
    use crate::key::{Key, KeyInput, Millis, Modifier};
    use crate::text::StringText;
    use crate::text::TextSource as _;
    use crate::vim::{Event, ModeKind, Settings, VimEffect, cursor_leaving_insert};

    #[test]
    fn jk_returns_to_normal() {
        let mut vim = Harness::insert("ab|c");
        vim.keys_with_interval("xjk", 50);
        assert_eq!(vim.marked(), "ab|xc");
        assert_eq!(vim.mode(), ModeKind::Normal);
        assert!(vim.last_handled);
    }

    /// 打った `j` は範囲でなく [`VimEffect::EraseTypedEscape`] で消してもらう（複数のカーソルで打っていれば、
    /// どのカーソルの前にも `j` があり、その位置はエディタしか知らない）
    #[test]
    fn jk_asks_the_editor_to_erase_the_j_wherever_it_was_typed() {
        let mut vim = Harness::insert("ab|c");
        vim.keys("xj");
        let k = KeyInput {
            key: Key::Char('k'),
            modifier: Modifier::None,
            at: Millis(vim.now + 10),
        };
        let reaction = vim.handle(Event::Key(k));
        assert_eq!(reaction.effects(), [VimEffect::EraseTypedEscape]);
        assert_eq!(vim.marked(), "ab|xc");
    }

    /// Insert モードを抜けたカーソルは 1 文字左。行頭ならそのまま、書記素クラスタ 1 つ分戻る
    #[test]
    fn cursor_leaving_insert_steps_back_within_the_line() {
        let text = StringText::new("ab\ncd\né\u{301}x".to_string());
        assert_eq!(cursor_leaving_insert(&text, 2), 1);
        assert_eq!(cursor_leaving_insert(&text, 3), 3, "行頭");
        assert_eq!(cursor_leaving_insert(&text, 0), 0);
        // `é` と結合文字（2 + 2 バイト）を 1 文字として戻る
        assert_eq!(cursor_leaving_insert(&text, 10), 6);
    }

    #[test]
    fn kj_also_returns() {
        let mut vim = Harness::insert("|");
        vim.keys_with_interval("akj", 50);
        assert_eq!(vim.marked(), "|a");
        assert_eq!(vim.mode(), ModeKind::Normal);
    }

    #[test]
    fn after_timeout_inserts_normally() {
        let mut vim = Harness::insert("|");
        vim.keys_with_interval("j", 0);
        vim.keys_with_interval("k", 201);
        assert_eq!(vim.text().whole(), "jk");
        assert_eq!(vim.mode(), ModeKind::Insert);
    }

    #[test]
    fn exactly_at_timeout_still_returns() {
        let mut vim = Harness::insert("|");
        vim.keys("j");
        vim.keys_with_interval("k", 200);
        assert_eq!(vim.text().whole(), "");
        assert_eq!(vim.mode(), ModeKind::Normal);
    }

    #[test]
    fn keys_not_in_sequence() {
        let mut vim = Harness::insert("|");
        vim.keys("jjk");
        assert_eq!(vim.text().whole(), "j");
        assert_eq!(vim.mode(), ModeKind::Normal);
        let mut vim2 = Harness::insert("|");
        vim2.keys("jxk");
        assert_eq!(vim2.text().whole(), "jxk");
        assert_eq!(vim2.mode(), ModeKind::Insert);
    }

    #[test]
    fn empty_sequence_disables() {
        let settings = Settings {
            escape_sequences: Vec::new(),
            ..Settings::default()
        };
        let mut vim = Harness::insert_with_settings("|", settings);
        vim.keys("jk");
        assert_eq!(vim.text().whole(), "jk");
        assert_eq!(vim.mode(), ModeKind::Insert);
    }

    #[test]
    fn jk_at_line_start_keeps_cursor_at_start() {
        let mut vim = Harness::insert("a\n|b");
        vim.keys("jk");
        assert_eq!(vim.marked(), "a\n|b");
    }

    #[test]
    fn other_modifier_in_between_cancels() {
        let mut vim = Harness::insert("|");
        vim.keys("j");
        vim.control('a');
        vim.keys("k");
        assert_eq!(vim.mode(), ModeKind::Insert);
    }
}

mod search {
    use super::Harness;
    use crate::vim::{CommandLineKind, Event, ModeKind, Reaction, VimEffect};

    #[test]
    fn slash_search_with_n_and_upper_n() {
        let mut vim = Harness::new("|foo bar foo baz foo");
        vim.keys("/");
        assert_eq!(vim.mode(), ModeKind::CommandLine);
        assert_eq!(
            vim.others,
            vec![VimEffect::OpenCommandLine(CommandLineKind::SearchForward)]
        );
        vim.command_line("foo");
        assert_eq!(vim.marked(), "foo bar |foo baz foo");
        assert_eq!(vim.mode(), ModeKind::Normal);
        vim.keys("n");
        assert_eq!(vim.marked(), "foo bar foo baz |foo");
        vim.keys("n");
        assert_eq!(
            vim.marked(),
            "|foo bar foo baz foo",
            "末尾から先頭へ折り返す"
        );
        vim.keys("N");
        assert_eq!(vim.marked(), "foo bar foo baz |foo");
    }

    #[test]
    fn question_search_goes_backward() {
        let mut vim = Harness::new("a1 a2 a|3");
        vim.keys("?");
        vim.command_line(r"a\d");
        assert_eq!(vim.marked(), "a1 a2 |a3");
        vim.keys("n");
        assert_eq!(vim.marked(), "a1 |a2 a3");
        vim.keys("N");
        assert_eq!(vim.marked(), "a1 a2 |a3");
    }

    #[test]
    fn incremental_search_selects_match() {
        let mut vim = Harness::new("|abc abd");
        vim.keys("/");
        let reaction = vim.handle(Event::CommandLineChanged("abd".into()));
        assert_eq!(reaction, Reaction::Handled(vec![VimEffect::Select(4..7)]));
    }

    #[test]
    fn not_found_shows_notice_and_stays() {
        let mut vim = Harness::new("a|bc");
        vim.keys("/");
        vim.command_line("zzz");
        assert_eq!(vim.marked(), "a|bc");
        assert_eq!(vim.messages, vec!["E486: Pattern not found: zzz"]);
    }

    #[test]
    fn incremental_search_does_not_report_errors_while_typing() {
        let mut vim = Harness::new("a|bc");
        vim.keys("/");
        vim.handle(Event::CommandLineChanged("zzz".into()));
        vim.handle(Event::CommandLineChanged("(".into()));
        assert_eq!(vim.messages, Vec::<String>::new());
        vim.handle(Event::CommandLineSubmitted("(".into()));
        assert_eq!(vim.messages, vec!["E383: Invalid search string: ("]);
    }

    #[test]
    fn cancel_returns_to_original_position() {
        let mut vim = Harness::new("a|bc");
        vim.keys("/");
        vim.handle(Event::CommandLineChanged("c".into()));
        vim.handle(Event::CommandLineCancelled);
        assert_eq!(vim.marked(), "a|bc");
        assert_eq!(vim.mode(), ModeKind::Normal);
        assert_eq!(vim.vim.command_line(), None);
    }

    #[test]
    fn smartcase() {
        let mut vim = Harness::new("|x Foo foo");
        vim.keys("/");
        vim.command_line("foo");
        assert_eq!(vim.marked(), "x |Foo foo");
        vim.keys("0/");
        vim.command_line("Foo");
        assert_eq!(vim.marked(), "x |Foo foo");
        vim.keys("n");
        assert_eq!(vim.marked(), "x |Foo foo");
    }

    #[test]
    fn no_previous_search_is_error() {
        let mut vim = Harness::new("|a");
        vim.keys("n");
        assert_eq!(vim.messages, vec!["E35: No previous regular expression"]);
    }
}

mod ex_command {
    use super::Harness;
    use crate::text::TextSource as _;
    use crate::vim::{CommandLineKind, ModeKind, VimEffect};

    #[test]
    fn substitute_whole_file() {
        let mut vim = Harness::new("|a-a\nb\na");
        vim.keys(":");
        vim.command_line("%s/a/X/g");
        assert_eq!(vim.text().whole(), "X-X\nb\nX");
        assert_eq!(vim.messages, vec!["3 substitutions on 2 lines"]);
        assert_eq!(vim.mode(), ModeKind::Normal);
    }

    #[test]
    fn substitute_reports_counts_only_when_more_than_one() {
        let report = |marked: &str, command: &str| {
            let mut vim = Harness::new(marked);
            vim.keys(":");
            vim.command_line(command);
            vim.messages
        };
        assert_eq!(report("|a-a", "s/a/X/"), Vec::<String>::new());
        assert_eq!(report("|a-a", "s/a/X/g"), vec!["2 substitutions on 1 line"]);
        assert_eq!(
            report("|a\na", "%s/a/X/"),
            vec!["2 substitutions on 2 lines"]
        );
    }

    #[test]
    fn without_g_replaces_first_per_line() {
        let mut vim = Harness::new("|a-a\na-a");
        vim.keys(":");
        vim.command_line("%s/a/X/");
        assert_eq!(vim.text().whole(), "X-a\nX-a");
    }

    #[test]
    fn current_line_and_range() {
        let mut vim = Harness::new("a\n|a\na\na");
        vim.keys(":");
        vim.command_line("s/a/X");
        assert_eq!(vim.text().whole(), "a\nX\na\na");
        vim.keys(":");
        vim.command_line("3,4s/a/Y/");
        assert_eq!(vim.text().whole(), "a\nX\nY\nY");
    }

    #[test]
    fn backreferences_and_delimiters() {
        let mut vim = Harness::new("|key=value");
        vim.keys(":");
        vim.command_line(r"s#(\w+)=(\w+)#\2: \1 (&)#");
        assert_eq!(vim.text().whole(), "value: key (key=value)");
    }

    #[test]
    fn escaped_delimiter() {
        let mut vim = Harness::new("|a/b");
        vim.keys(":");
        vim.command_line(r"s/\//-/");
        assert_eq!(vim.text().whole(), "a-b");
    }

    /// 空にも一致するパターンの `:s` は、空の一致を Neovim 0.13 と同じ規則で置き換える（期待値は
    /// `nvim --clean --headless` で確かめた）。空でない一致のすぐ後ろの空の一致は飛ばす。一致のあとで行末に着いたら、
    /// 行末の空の一致は置き換えない（空の行と、行末にしか一致しない `$` は置き換える）
    #[test]
    fn substitute_replaces_empty_matches_as_neovim_does() {
        let substitute = |marked: &str, command: &str| {
            let mut vim = Harness::new(marked);
            vim.keys(":");
            vim.command_line(command);
            vim.text().whole().to_string()
        };
        assert_eq!(substitute("|baaac", "s/a*/X/g"), "XbXc");
        assert_eq!(substitute("|baaacaa", "s/a*/X/g"), "XbXcX");
        assert_eq!(substitute("|aaa", "s/a*/X/g"), "X");
        assert_eq!(substitute("|abc", "s/x*/-/g"), "-a-b-c");
        assert_eq!(substitute("|あい", "s/x*/-/g"), "-あ-い");
        assert_eq!(substitute("|a,b", "s/,*/-/g"), "-a-b");
        assert_eq!(substitute("|abba", "s/b*/X/g"), "XaXa");
        assert_eq!(substitute("|aXbX", "s/X?/-/g"), "-a-b-");
        assert_eq!(substitute("|abc", "s/$/X/g"), "abcX");
        assert_eq!(substitute("|abc", "s/^/X/g"), "Xabc");
        assert_eq!(substitute("|", "s/a*/X/g"), "X");
        // `g` がなければ、行の最初の一致だけ（空でも）
        assert_eq!(substitute("|baaac", "s/a*/X/"), "Xbaaac");
        let mut vim = Harness::new("|ab\n\ncd");
        vim.keys(":");
        vim.command_line("%s/x*/-/g");
        assert_eq!(vim.text().whole(), "-a-b\n-\n-c-d");
        assert_eq!(vim.messages, vec!["5 substitutions on 3 lines"]);
    }

    #[test]
    fn substitute_without_match() {
        let mut vim = Harness::new("|abc");
        vim.keys(":");
        vim.command_line("%s/z/y/g");
        assert_eq!(vim.text().whole(), "abc");
        assert_eq!(vim.messages, vec!["E486: Pattern not found: z"]);
    }

    #[test]
    fn goto_line_number() {
        let mut vim = Harness::new("|a\n  b\nc");
        vim.keys(":");
        vim.command_line("2");
        // 列を保つ（Neovim の既定 `nostartofline`）
        assert_eq!(vim.marked(), "a\n|  b\nc");
    }

    #[test]
    fn write_and_quit() {
        let mut vim = Harness::new("|a");
        vim.keys(":");
        vim.command_line("wq");
        assert_eq!(
            vim.others,
            vec![
                VimEffect::OpenCommandLine(CommandLineKind::Ex),
                VimEffect::Write(crate::vim::Overwrite::Unforced),
                VimEffect::Close
            ]
        );
    }

    #[test]
    fn unknown_command() {
        let mut vim = Harness::new("|a");
        vim.keys(":");
        vim.command_line("foo");
        assert_eq!(vim.messages, vec!["E492: Not an editor command: foo"]);
    }

    #[test]
    fn replacement_string_conversion() {
        let mut vim = Harness::new("|ab$");
        vim.keys(":s/(a)(b)/\\2-&-\\&-$/<CR>");
        assert_eq!(vim.text().whole(), "b-ab-&-$$");
    }
}

/// Shell が選択を置いて Visual モードを捨てる（検索バーが一致を選んだ）: Normal モードに戻り、カーソルは
/// エディタの選択の頭。打ちかけの回数は捨てる。`gv` は捨てた選択を選び直す
mod leaving_visual {
    use super::Harness;
    use crate::vim::ModeKind;

    #[test]
    fn leaving_visual_returns_to_normal_and_keeps_the_selection_for_gv() {
        let mut vim = Harness::new("|abc\ndef\nghi");
        vim.keys("vj2");
        vim.drop_visual();
        // 検索バーが選んだ一致（`gh`）
        vim.set_selection(8..10);
        assert_eq!(vim.mode(), ModeKind::Normal);
        vim.keys("x");
        assert_eq!(vim.marked(), "abc\ndef\n|hi");
        vim.keys("gv");
        assert_eq!(vim.mode(), ModeKind::Visual);
        assert_eq!(vim.selected_text(), "abc\nd");
    }

    #[test]
    fn leaving_visual_does_nothing_in_normal_mode() {
        let mut vim = Harness::new("a|bc");
        vim.keys("2");
        vim.drop_visual();
        // 打ちかけの回数も残る（`2x`）
        vim.keys("x");
        assert_eq!(vim.marked(), "|a");
    }
}

mod external_selection {
    use super::Harness;
    use crate::vim::{Event, ModeKind};

    #[test]
    fn external_selection_enters_visual() {
        let mut vim = Harness::new("ab|cdef");
        vim.set_selection(2..4);
        vim.handle(Event::SelectionChanged);
        assert_eq!(vim.mode(), ModeKind::Visual);
        let visual = vim.vim.mode.visual().unwrap();
        assert_eq!(visual.anchor, 2);
        assert_eq!(visual.head, 3);
        // Shift + ← で左に広げた
        vim.set_selection(1..4);
        vim.handle(Event::SelectionChanged);
        let left = vim.vim.mode.visual().unwrap();
        assert_eq!(left.head, 1, "動いた左端がカーソル側");
        assert_eq!(left.anchor, 3);
    }

    /// マウスのクリックで Visual モードを抜けても、`gv` は抜ける前の選択を選び直す（Neovim と同じ。検索バーで
    /// 抜けたときと同じ道）。カーソルはクリックした所で、打ちかけの回数は捨てる
    #[test]
    fn clicking_out_of_visual_keeps_the_selection_for_gv() {
        let mut vim = Harness::new("|abc\ndef\nghi");
        vim.keys("Vj2");
        // `gh` の `h` をクリックした
        vim.set_selection(9..9);
        vim.handle(Event::SelectionChanged);
        assert_eq!(vim.mode(), ModeKind::Normal);
        vim.keys("x");
        assert_eq!(vim.marked(), "abc\ndef\ng|i");
        vim.keys("gv");
        assert_eq!(vim.mode(), ModeKind::VisualLine);
        assert_eq!(vim.selected_text(), "abc\ndef\n");
    }
}

mod text_object {
    use super::{Harness, charwise, register_text};
    use crate::text::TextSource as _;
    use crate::vim::ModeKind;
    use crate::vim::state::{Continuation, Operator};

    #[test]
    fn diw_and_daw() {
        let mut vim = Harness::new("foo b|ar baz");
        vim.keys("diw");
        assert_eq!(vim.marked(), "foo | baz");
        let mut vim2 = Harness::new("foo b|ar baz");
        vim2.keys("daw");
        assert_eq!(vim2.marked(), "foo |baz");
        let mut vim3 = Harness::new("foo b|ar");
        vim3.keys("daw");
        assert_eq!(vim3.marked(), "fo|o", "後ろに空白がなければ前の空白を消す");
    }

    /// 空白の上の `aw` は、その空白と後ろの単語
    #[test]
    fn around_word_on_blanks_takes_the_next_word_too() {
        let mut vim = Harness::new("foo |  bar baz");
        vim.keys("daw");
        assert_eq!(vim.marked(), "foo| baz");
    }

    #[test]
    fn ciw_and_yiw() {
        let mut vim = Harness::new("say he|llo!");
        vim.keys("ciwbye<Esc>");
        assert_eq!(vim.text().whole(), "say bye!");
        let mut vim2 = Harness::new("a.b|cd.e");
        vim2.keys("yiw");
        assert_eq!(vim2.vim.memory.registers.unnamed, Some(charwise("bcd")));
        assert_eq!(vim2.marked(), "a.|bcd.e");
    }

    #[test]
    fn i_upper_w_includes_symbols() {
        let mut vim = Harness::new("x a.b|-c y");
        vim.keys("diW");
        assert_eq!(vim.marked(), "x | y");
    }

    #[test]
    fn quote_objects() {
        let mut vim = Harness::new(r#"f("a|bc", 'd')"#);
        vim.keys(r#"ci"X"#);
        assert_eq!(vim.marked(), r#"f("X|", 'd')"#);
        let mut vim2 = Harness::new(r#"x = "a\"b|c" + y"#);
        vim2.keys(r#"di""#);
        assert_eq!(
            vim2.text().whole(),
            r#"x = "" + y"#,
            "エスケープされた引用符は飛ばす"
        );
        let mut vim3 = Harness::new(r#"|say "hi" now"#);
        vim3.keys(r#"da""#);
        assert_eq!(
            vim3.text().whole(),
            "say now",
            "カーソルより後ろの組。a は後ろの空白も含む"
        );
    }

    #[test]
    fn bracket_objects() {
        let mut vim = Harness::new("f(a, (b|), c)");
        vim.keys("di(");
        assert_eq!(vim.text().whole(), "f(a, (), c)");
        let mut vim2 = Harness::new("f(a, |(b), c)");
        vim2.keys("da)");
        assert_eq!(vim2.text().whole(), "f(a, , c)", "開き括弧の上でも使える");
        let mut vim3 = Harness::new("x[1, 2|]");
        vim3.keys("yi]");
        assert_eq!(register_text(&vim3), Some("1, 2"));
    }

    /// 括弧の組は入れ子を数えて探す（カーソルの前にも後ろにも、別の組があってよい）
    #[test]
    fn bracket_objects_skip_nested_pairs() {
        let mut vim = Harness::new("f(a, (b), |c)");
        vim.keys("di(");
        assert_eq!(vim.text().whole(), "f()");
        let mut vim = Harness::new("f(|a, (b), c)");
        vim.keys("di(");
        assert_eq!(vim.text().whole(), "f()");
    }

    /// 囲む組がなければ同じ行の後ろの組を選ぶが、手前の閉じ括弧と組になる開き括弧は飛ばす。手前の開き括弧が
    /// 閉じていないなら、後ろは探さない（期待値は Neovim 0.13 で確かめた）
    #[test]
    fn bracket_objects_after_the_cursor_count_stray_closing_brackets() {
        for (before, after) in [
            ("|a)b(c)", "a)b(c)"),
            ("|x)y((z))", "x)y()"),
            ("|a)b)c((d))", "a)b)c((d))"),
            ("a|)b(c)", "a)b"),
            ("|)(a)", ")"),
            ("|a(b)c)d(e)", "ac)d(e)"),
            ("(x |a (b)", "(x a (b)"),
            ("|-i>t</i>", "-i>t</i>"),
        ] {
            let mut vim = Harness::new(before);
            vim.keys(if before.contains('<') { "da<" } else { "da(" });
            assert_eq!(vim.text().whole(), after, "{before:?}");
        }
    }

    /// 閉じ括弧の前に文字があれば、その行の中身も含める（閉じ括弧の行を残すのは、閉じ括弧が行頭にあるときだけ）
    #[test]
    fn inner_braces_take_the_text_before_a_closing_brace_after_other_text() {
        let mut vim = Harness::new("if x {\n    a|\n    b }");
        vim.keys("di{");
        assert_eq!(vim.text().whole(), "if x {\n}");
    }

    /// 中身が閉じ括弧の前の字下げだけ（間に行がない）なら、中身は空で何も消さない（Vim と同じ）
    #[test]
    fn inner_braces_of_an_empty_block_are_empty() {
        let mut vim = Harness::new("if x {|\n    }");
        vim.keys("di{");
        assert_eq!(vim.text().whole(), "if x {\n    }");
        let mut vim = Harness::new("if x {|\n}");
        vim.keys("di{");
        assert_eq!(vim.text().whole(), "if x {\n}");
    }

    #[test]
    fn multiline_braces_keep_brace_lines() {
        let mut vim = Harness::new("if x {\n    a|\n    b\n}");
        vim.keys("ci{<Esc>");
        assert_eq!(vim.text().whole(), "if x {\n\n}");
        let mut vim2 = Harness::new("if x {\n    a|\n}");
        vim2.keys("da{");
        assert_eq!(vim2.text().whole(), "if x ");
    }

    #[test]
    fn no_enclosing_bracket_does_nothing() {
        let mut vim = Harness::new("a|bc");
        vim.keys("di(");
        assert_eq!(vim.text().whole(), "abc");
        let pending = vim.vim.pending;
        assert_eq!(
            pending.operator.map(|(operator, _)| operator),
            None::<Operator>
        );
        assert!(
            !matches!(pending.continuation, Some(Continuation::TextObject(_))),
            "テキストオブジェクトを待っていない"
        );
    }

    #[test]
    fn visual_selects_text_object() {
        let mut vim = Harness::new("foo b|ar baz");
        vim.keys("viw");
        assert_eq!(vim.selected_text(), "bar");
        let mut vim2 = Harness::new("call(x|y)");
        vim2.keys("vi(d");
        assert_eq!(vim2.text().whole(), "call()");
        let mut vim3 = Harness::new("a (b|) c");
        vim3.keys("Va(");
        assert_eq!(vim3.mode(), ModeKind::Visual);
        assert_eq!(vim3.selected_text(), "(b)");
    }

    #[test]
    fn upper_word_motion() {
        let mut vim = Harness::new("|a.b c-d  e");
        vim.keys("W");
        assert_eq!(vim.marked(), "a.b |c-d  e");
        vim.keys("E");
        assert_eq!(vim.marked(), "a.b c-|d  e");
        vim.keys("B");
        assert_eq!(vim.marked(), "a.b |c-d  e");
        vim.keys("dW");
        assert_eq!(vim.text().whole(), "a.b e");
        let mut vim2 = Harness::new("|a.b c");
        vim2.keys("cWx<Esc>");
        assert_eq!(vim2.text().whole(), "x c");
    }

    #[test]
    fn star_and_hash() {
        let mut vim = Harness::new("|foo food foo");
        vim.keys("*");
        assert_eq!(vim.marked(), "foo food |foo", "単語全体で一致するものだけ");
        vim.keys("n");
        assert_eq!(vim.marked(), "|foo food foo");
        vim.keys("#");
        assert_eq!(vim.marked(), "foo food |foo");
        // 空白の上なら後ろの単語を探す。行のカーソルから後ろに何もなければ知らせる
        let mut vim2 = Harness::new("| x x");
        vim2.keys("*");
        assert_eq!(vim2.marked(), " x |x");
        let mut vim3 = Harness::new("x |  ");
        vim3.keys("*");
        assert_eq!(vim3.messages, vec!["E348: No string under cursor"]);
    }

    /// 探して動いたら、上下に動くときの列は決め直す（`:2` で保った列を使わない。Neovim で確かめた）
    #[test]
    fn searching_forgets_the_kept_column() {
        for (keys, expected) in [
            (":2<CR>*k", "  |'s' 's'\n  foo"),
            (":2<CR>#k", "  |'s' 's'\n  foo"),
            (":2<CR>/o<CR>k", "  '|s' 's'\n  foo"),
        ] {
            let mut vim = Harness::new("  's' 's'\n  fo|o");
            vim.keys(keys);
            assert_eq!(vim.marked(), expected, "{keys}");
        }
    }

    /// 英字の語は、隣が漢字やかなでも語の境目（Neovim と同じ。`zzは` の `zz` も見つける）
    #[test]
    fn star_finds_an_ascii_word_next_to_japanese() {
        let mut vim = Harness::new("zzは z|z zzの");
        vim.keys("*");
        assert_eq!(vim.marked(), "zzは zz |zzの");
        let mut vim = Harness::new("zzは z|z zzの");
        vim.keys("#");
        assert_eq!(vim.marked(), "|zzは zz zzの");
        let mut vim = Harness::new("z_|z 日z_z");
        vim.keys("*");
        assert_eq!(vim.marked(), "z_z 日|z_z");
    }

    #[test]
    fn pending_keys_display() {
        let mut vim = Harness::new("|a");
        vim.keys("di");
        assert_eq!(vim.vim.pending_keys(), "di");
    }
}
