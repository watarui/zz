//! 追加の操作

use super::Harness;
use crate::config::ClipboardSync;
use crate::vim::state::{Register, RegisterKind};
use crate::vim::{Event, ModeKind, Overwrite, Settings, TabRequest, Toggle, VimEffect, VimOption};

/// カーソルのある行と列（1 始まり。列はバイト単位）
fn position(vim: &Harness) -> (usize, usize) {
    let before = &vim.text.as_str()[..vim.selection.start];
    let line = before.matches('\n').count() + 1;
    let column = before
        .rfind('\n')
        .map_or(before.len(), |i| before.len() - i - 1)
        + 1;
    (line, column)
}

fn line(vim: &Harness) -> usize {
    position(vim).0
}

fn line_count(vim: &Harness) -> usize {
    vim.text.as_str().matches('\n').count() + 1
}

fn register(vim: &Harness) -> Option<&Register> {
    vim.vim.memory.registers.unnamed.as_ref()
}

mod motion {
    use super::*;

    #[test]
    fn ge_moves_to_previous_word_end() {
        let mut vim = Harness::new("foo bar ba|z");
        vim.keys("ge");
        assert_eq!(vim.marked(), "foo ba|r baz");
        vim.keys("ge");
        assert_eq!(vim.marked(), "fo|o bar baz");
        vim.keys("ge");
        assert_eq!(vim.marked(), "|foo bar baz", "前の単語がなければ先頭へ");
        let mut vim2 = Harness::new("a.b c|d");
        vim2.keys("ge");
        assert_eq!(vim2.marked(), "a.|b cd");
        let mut vim3 = Harness::new("a.b c|d");
        vim3.keys("gE");
        assert_eq!(vim3.marked(), "a.|b cd");
        let mut vim4 = Harness::new("foo ba|r");
        vim4.keys("dge");
        assert_eq!(vim4.text.as_str(), "fo", "ge は終点を含む");
    }

    /// `ge` は空行でも止まる（改行は飛ばす）。最初の単語からは、先頭が空白でも先頭へ
    #[test]
    fn ge_stops_at_empty_lines_and_at_the_start() {
        let mut vim = Harness::new("a\n\n|b");
        vim.keys("ge");
        assert_eq!(vim.marked(), "a\n|\nb");
        vim.keys("ge");
        assert_eq!(vim.marked(), "|a\n\nb");
        let mut vim = Harness::new("a\n|b");
        vim.keys("ge");
        assert_eq!(vim.marked(), "|a\nb", "空行でない行の改行には止まらない");
        let mut vim = Harness::new("foo\n  |bar");
        vim.keys("ge");
        assert_eq!(vim.marked(), "fo|o\n  bar", "次の行の字下げにも止まらない");
        let mut vim = Harness::new("foo\n|bar");
        vim.keys("dge");
        assert_eq!(
            vim.marked(),
            "fo|ar",
            "オペレータには、前の行の末尾から改行をまたいで渡す"
        );
        let mut vim = Harness::new("  |a");
        vim.keys("ge");
        assert_eq!(vim.marked(), "|  a");
    }

    /// 回数の途中で先頭に着いた `ge` は失敗し、オペレータは何もしない（Vim と同じ。`d3ge` で行を消さない）。
    /// カーソルは先頭まで動く（Neovim と同じ。オペレータがあっても）
    #[test]
    fn counted_ge_past_the_start_fails_for_operators() {
        let mut vim = Harness::new("a b c|d");
        vim.keys("d3ge");
        assert_eq!(vim.marked(), "|a b cd");
        vim.keys("$d2gE");
        assert_eq!(vim.marked(), "|", "先頭に着いた所で回数が尽きればよい");
        let mut vim = Harness::new("a b c|d");
        vim.keys("3ge");
        assert_eq!(vim.marked(), "|a b cd");
    }

    /// 回数付きの `b` `B` `ge` `gE` が途中で先頭に着いて失敗すると、カーソルは先頭に残り、オペレータは何もせず、
    /// マクロは止まる（Neovim の `bck_word` `bckend_word`。期待値は `nvim --clean` で確かめた）
    #[test]
    fn counted_backward_words_failing_at_the_start_leave_the_cursor_there() {
        for (before, keys, after) in [
            ("\n    !|?", "3<B", "|\n    !?"),
            ("\n|B-A-R-", "2cBZ<Esc>", "|\nB-A-R-"),
            ("\n  //ok!)| [e]", "3dgE", "|\n  //ok!) [e]"),
            ("\n    !|?", "3db", "|\n    !?"),
            ("\n    !|?", "3dge", "|\n    !?"),
            ("\n    !|?", "v3bd", "|"),
            ("a b |c", "v3gey", "|a b c"),
            // 単語や空白をたどる途中で先頭に着いたら成功（1 行目が空でない `b`）
            ("a b |c", "3db", "|c"),
        ] {
            let mut vim = Harness::new(before);
            vim.keys(keys);
            assert_eq!(vim.marked(), after, "{keys} on {before:?}");
        }
        for (before, failed) in [
            ("\n    !|?", true),
            ("a b |c", false),
            ("\n    !|?\n", true),
        ] {
            let mut vim = Harness::new(before);
            vim.keys("3b");
            assert_eq!(vim.vim.failed(), failed, "3b on {before:?}");
            assert_eq!(vim.selection.start, 0, "3b on {before:?}");
        }
        let mut vim = Harness::new("a b |c");
        vim.keys("3ge");
        assert!(vim.vim.failed());
    }

    /// `cw` は、カーソルが単語の最後の文字なら、その 1 文字だけを変える（次の単語まで広げない）
    #[test]
    fn cw_on_the_last_character_of_a_word_changes_only_that_character() {
        let mut vim = Harness::new("|a b");
        vim.keys("cwX<Esc>");
        assert_eq!(vim.text.as_str(), "X b");
        let mut vim = Harness::new("fo|o bar");
        vim.keys("cwX<Esc>");
        assert_eq!(vim.text.as_str(), "foX bar");
    }

    #[test]
    fn hml_move_to_visible_lines() {
        let text = (1..=50)
            .map(|i| format!("  line{i}"))
            .collect::<Vec<_>>()
            .join("\n");
        let mut vim = Harness::new(&format!("|{text}"));
        vim.viewport.visible_lines = Some(crate::vim::VisibleLines::uniform(10..=29));
        vim.keys("L");
        assert_eq!(
            position(&vim),
            (30, 1),
            "列を保つ（Neovim の既定 `nostartofline`）"
        );
        vim.keys("H");
        assert_eq!(line(&vim), 11);
        vim.keys("M");
        assert_eq!(line(&vim), 20);
        vim.keys("3H");
        assert_eq!(line(&vim), 13);
        vim.keys("2L");
        assert_eq!(line(&vim), 29);
        vim.keys("dH");
        assert_eq!(line_count(&vim), 31, "H は行単位");
    }

    #[test]
    fn gv_reselects() {
        let mut vim = Harness::new("foo |bar baz");
        vim.keys("viw<Esc>");
        assert_eq!(vim.mode(), ModeKind::Normal);
        vim.keys("0gv");
        assert_eq!(vim.mode(), ModeKind::Visual);
        assert_eq!(vim.selected_text(), "bar");
        vim.keys("d");
        assert_eq!(vim.text.as_str(), "foo  baz");
        let mut vim2 = Harness::new("|a\nb\nc");
        vim2.keys("Vjy");
        vim2.keys("Ggv");
        assert_eq!(vim2.mode(), ModeKind::VisualLine);
        assert_eq!(vim2.selected_text(), "a\nb\n");
    }

    #[test]
    fn tag_text_objects() {
        let mut vim = Harness::new("<div><p>he|llo</p><br></div>");
        vim.keys("dit");
        assert_eq!(vim.text.as_str(), "<div><p></p><br></div>");
        let mut vim2 = Harness::new("<div><p>he|llo</p></div>");
        vim2.keys("dat");
        assert_eq!(vim2.text.as_str(), "<div></div>");
        let mut vim3 = Harness::new("<ul>\n  <li class=\"a\">x</li>\n  |<li>y</li>\n</ul>");
        vim3.keys("yat");
        assert_eq!(register(&vim3).map(|r| r.text.as_str()), Some("<li>y</li>"));
        let mut vim4 = Harness::new("<a><b/>t|ext</a>");
        vim4.keys("cit!<Esc>");
        assert_eq!(vim4.text.as_str(), "<a>!</a>", "自己終了タグは組にしない");
        let mut vim5 = Harness::new("no t|ags");
        vim5.keys("dit");
        assert_eq!(vim5.text.as_str(), "no tags");
    }

    /// カーソルを囲む組だけを使う（後ろの組・カーソルの手前で閉じた組は使わない）。
    /// 自己終了タグは、同じ名前のタグの中にあっても組にしない
    #[test]
    fn tag_objects_use_only_pairs_around_the_cursor() {
        let mut vim = Harness::new("<a>x|y</a> <b>z</b>");
        vim.keys("dit");
        assert_eq!(vim.text.as_str(), "<a></a> <b>z</b>");
        let mut vim = Harness::new("<p><a>x</a>|y</p>");
        vim.keys("dit");
        assert_eq!(vim.text.as_str(), "<p></p>");
        let mut vim = Harness::new("<a><a/>t|ext</a>");
        vim.keys("dit");
        assert_eq!(vim.text.as_str(), "<a></a>");
    }

    /// カーソルが字下げの中なら、最初の空白でない文字から探す（字下げの後ろのタグを選ぶ）。空白だけの行なら
    /// 行末から（Neovim の `current_tagblock`）
    #[test]
    fn tag_objects_skip_the_indent_under_the_cursor() {
        let mut vim = Harness::new("   | <i>t</i> foo");
        vim.keys("dit");
        assert_eq!(vim.marked(), "    <i>|</i> foo");
        let mut vim = Harness::new("   | <i>t</i> foo");
        vim.keys("g?at");
        assert_eq!(vim.marked(), "    |<v>g</v> foo");
        let mut vim = Harness::new("  |  \n<i>t</i>");
        vim.keys("dat");
        assert_eq!(vim.marked(), "  |  \n<i>t</i>");
        let mut vim = Harness::new("<b>\n  |  \n<i>t</i></b>");
        vim.keys("dat");
        assert_eq!(vim.marked(), "|");
        // 字下げの後ろの文字の上は、今までどおり
        let mut vim = Harness::new("    x|y <i>t</i>");
        vim.keys("dit");
        assert_eq!(vim.marked(), "    x|y <i>t</i>");
    }
}

mod case_operator {
    use super::*;

    #[test]
    fn gu_upper_lower_and_g_tilde() {
        let mut vim = Harness::new("foo b|ar baz");
        vim.keys("gUiw");
        assert_eq!(vim.marked(), "foo |BAR baz");
        vim.keys("guiw");
        assert_eq!(vim.text.as_str(), "foo bar baz");
        vim.keys("g~w");
        assert_eq!(vim.text.as_str(), "foo BAR baz");
        vim.keys("0gU$");
        assert_eq!(vim.text.as_str(), "FOO BAR BAZ");
    }

    #[test]
    fn linewise_case_change() {
        let mut vim = Harness::new("|abc\ndef\nghi");
        vim.keys("gUU");
        assert_eq!(vim.text.as_str(), "ABC\ndef\nghi");
        vim.keys("j2g~~");
        assert_eq!(vim.text.as_str(), "ABC\nDEF\nGHI");
        vim.keys("gugu");
        assert_eq!(vim.text.as_str(), "ABC\ndef\nGHI");
        vim.keys("ggguj");
        assert_eq!(vim.text.as_str(), "abc\ndef\nGHI");
    }

    #[test]
    fn visual_and_dot() {
        let mut vim = Harness::new("|ab cd");
        vim.keys("vlgU");
        assert_eq!(vim.text.as_str(), "AB cd");
        vim.keys("w");
        vim.keys("gUiw");
        vim.keys("0.");
        assert_eq!(vim.text.as_str(), "AB CD");
        let mut vim2 = Harness::new("|aa bb");
        vim2.keys("gUiww.");
        assert_eq!(vim2.text.as_str(), "AA BB");
    }
}

mod dot_count {
    use super::*;

    #[test]
    fn dot_with_count() {
        let mut vim = Harness::new("|abcdef");
        vim.keys("x3.");
        assert_eq!(vim.text.as_str(), "ef");
        let mut vim2 = Harness::new("|a b c d e");
        vim2.keys("dw2.");
        assert_eq!(vim2.text.as_str(), "d e");
        let mut vim3 = Harness::new("|x");
        vim3.keys("ia<Esc>3.");
        assert_eq!(vim3.text.as_str(), "aaaax");
        let mut vim4 = Harness::new("|abcdef");
        vim4.keys("2x2.");
        assert_eq!(vim4.text.as_str(), "ef", "元の回数ではなく指定した回数");
    }
}

mod ex_command {
    use super::*;

    fn run(marked: &str, command: &str) -> Harness {
        let mut vim = Harness::new(marked);
        vim.keys(":");
        vim.command_line(command);
        vim
    }

    fn linewise(text: &str) -> Register {
        Register {
            text: text.to_string(),
            kind: RegisterKind::Linewise,
        }
    }

    #[test]
    fn goto_line() {
        // 列を保つ（Neovim の既定 `nostartofline`）
        assert_eq!(run("|a\nb\n  c", "$").marked(), "a\nb\n|  c");
        assert_eq!(run("|a\nb\nc", "2").marked(), "a\n|b\nc");
        assert_eq!(run("a\n|b\nc", ".").marked(), "a\n|b\nc");
    }

    #[test]
    fn delete_lines() {
        let mut vim = run("|a\nb\nc\nd", "2,3d");
        assert_eq!(vim.text.as_str(), "a\nd");
        assert_eq!(register(&vim), Some(&linewise("b\nc\n")));
        vim = run("a\nb\n|c", "d");
        assert_eq!(vim.text.as_str(), "a\nb");
        vim = run("|a\nb", "%d");
        assert_eq!(vim.text.as_str(), "");
        vim = run("|a\nb\nc", ".,$d");
        assert_eq!(vim.text.as_str(), "");
        vim = run("|a\nb\nc", "2,$y");
        assert_eq!(vim.text.as_str(), "a\nb\nc");
        assert_eq!(register(&vim), Some(&linewise("b\nc\n")));
    }

    #[test]
    fn sort_lines() {
        assert_eq!(run("|b\nc\na", "sort").text.as_str(), "a\nb\nc");
        assert_eq!(run("|b\nc\na", "sort!").text.as_str(), "c\nb\na");
        assert_eq!(
            run("|x10\nx9\nx100", "sort n").text.as_str(),
            "x9\nx10\nx100"
        );
        assert_eq!(run("|b\na\nb\na", "sort u").text.as_str(), "a\nb");
        assert_eq!(run("|B\na\nC", "sort").text.as_str(), "B\nC\na");
        assert_eq!(run("|B\na\nC", "sort i").text.as_str(), "a\nB\nC");
        assert_eq!(run("|z\nb\na\ny", "2,3sort").text.as_str(), "z\na\nb\ny");
        assert_eq!(
            run("|b\na\n", "sort").text.as_str(),
            "a\nb\n",
            "末尾の改行のあとは行として数えない"
        );
        assert_eq!(run("|a\nb\n", "$").marked(), "a\n|b\n");
        assert_eq!(run("|a\nb\n", "%d").text.as_str(), "");
    }

    #[test]
    fn global_delete_matching_lines() {
        let vim = run("|keep 1\ndrop\nkeep 2\ndrop too", "g/drop/d");
        assert_eq!(vim.text.as_str(), "keep 1\nkeep 2");
        assert_eq!(
            vim.messages.last().map(String::as_str),
            Some("2 fewer lines")
        );
        let vim = run("|drop\ndrop\nkeep\ndrop", "g/drop/d");
        assert_eq!(vim.text.as_str(), "keep");
        assert_eq!(
            vim.messages.last().map(String::as_str),
            Some("3 fewer lines")
        );
        // 最後の行まで消したら、前の行の改行も消す。すべて消したら空になる
        assert_eq!(run("|a\ndrop", "g/drop/d").marked(), "|a");
        assert_eq!(run("|drop\ndrop", "g/drop/d").marked(), "|");
        assert_eq!(run("|drop\ndrop\n", "g/drop/d").marked(), "|");
        assert_eq!(
            run("|keep 1\ndrop\nkeep 2", "v/keep/d").text.as_str(),
            "keep 1\nkeep 2"
        );
        assert_eq!(
            run("|keep 1\ndrop\nkeep 2", "g!/keep/d").text.as_str(),
            "keep 1\nkeep 2"
        );
        assert_eq!(
            run("|a\nb", "g/^\\d+$/d")
                .messages
                .last()
                .map(String::as_str),
            Some("E486: Pattern not found: ^\\d+$")
        );
        assert_eq!(run("|a,1\nb,\nc,3", "g/,$/d").text.as_str(), "a,1\nc,3");
        // 区切りの前の空白は飛ばす（Vim と同じ）
        for input in ["g /drop/d", "g! /keep/d", "v /keep/d"] {
            assert_eq!(
                run("|keep 1\ndrop\nkeep 2", input).text.as_str(),
                "keep 1\nkeep 2",
                ":{input}"
            );
        }
    }

    #[test]
    fn indent_and_join() {
        assert_eq!(run("|a\nb\nc", "1,2>").text.as_str(), "    a\n    b\nc");
        assert_eq!(run("|a", ">>").text.as_str(), "        a");
        assert_eq!(run("|    a", "<").text.as_str(), "a");
        assert_eq!(run("|a\nb\nc", "j").text.as_str(), "a b\nc");
        assert_eq!(run("|a\nb\nc", "%j").text.as_str(), "a b c");
        // 最後から 2 行目なら最後の行とつなぎ、最後の行なら何もしない
        assert_eq!(run("a\n|b\nc", "j").text.as_str(), "a\nb c");
        assert_eq!(run("a\nb\n|c", "j").text.as_str(), "a\nb\nc");
    }

    #[test]
    fn display_options() {
        assert!(
            run("|a", "set nowrap")
                .others
                .contains(&VimEffect::SetOption(VimOption::Wrap, Toggle::Off))
        );
        assert!(
            run("|a", "set nu")
                .others
                .contains(&VimEffect::SetOption(VimOption::LineNumbers, Toggle::On))
        );
        assert!(
            run("|a", "set list!")
                .others
                .contains(&VimEffect::SetOption(VimOption::Invisibles, Toggle::Flip))
        );
        assert!(
            run("|a", "set invwrap")
                .others
                .contains(&VimEffect::SetOption(VimOption::Wrap, Toggle::Flip))
        );
        assert!(
            run("|a", "set table")
                .others
                .contains(&VimEffect::SetOption(VimOption::Table, Toggle::On))
        );
        assert!(
            run("|a", "set notable")
                .others
                .contains(&VimEffect::SetOption(VimOption::Table, Toggle::Off))
        );
        assert_eq!(
            run("|a", "set foo").messages.last().map(String::as_str),
            Some("E492: Not an editor command: set foo")
        );
    }

    /// `:set syntax` は zz の色付けの入り切り（Neovim の `syntax` は色付けの名前を持つ文字列の設定）
    #[test]
    fn set_syntax_turns_the_highlighting_on_and_off() {
        let cases = [
            ("set syntax", Toggle::On),
            ("set syn", Toggle::On),
            ("set nosyntax", Toggle::Off),
            ("set nosyn", Toggle::Off),
            ("set syntax!", Toggle::Flip),
            ("set invsyntax", Toggle::Flip),
        ];
        for (command, toggle) in cases {
            assert!(
                run("|a", command)
                    .others
                    .contains(&VimEffect::SetOption(VimOption::Highlight, toggle)),
                "{command}"
            );
        }
    }

    /// `:set mask` は固定長のレコードの伏せる項目の入り切り（Vim にない。短い名前はない）
    #[test]
    fn set_mask_turns_the_field_masking_on_and_off() {
        let cases = [
            ("set mask", Toggle::On),
            ("set nomask", Toggle::Off),
            ("set mask!", Toggle::Flip),
            ("set invmask", Toggle::Flip),
        ];
        for (command, toggle) in cases {
            assert!(
                run("|a", command)
                    .others
                    .contains(&VimEffect::SetOption(VimOption::Mask, toggle)),
                "{command}"
            );
        }
    }

    #[test]
    fn visual_range() {
        let mut vim = Harness::new("|c\nb\na\nz");
        vim.keys("Vjj:");
        assert_eq!(vim.mode(), ModeKind::CommandLine);
        vim.keys("sort<CR>");
        assert_eq!(vim.text.as_str(), "a\nb\nc\nz");
        assert_eq!(vim.mode(), ModeKind::Normal);
        let mut vim2 = Harness::new("|foo\nfoo\nfoo");
        vim2.keys("Vj:");
        vim2.command_line("'<,'>s/foo/bar/");
        assert_eq!(vim2.text.as_str(), "bar\nbar\nfoo");
        let mut vim3 = Harness::new("|foo\nfoo\nfoo");
        vim3.keys("jVj:");
        vim3.command_line("s/foo/bar/");
        assert_eq!(
            vim3.text.as_str(),
            "foo\nbar\nfoo",
            "`'<,'>` を消して打てば、選択の始まりの行（Neovim と同じ）"
        );
        // Visual モードを一度も使っていなければ、`'<` `'>` のマークがない（Neovim と同じく E20）
        let mut vim4 = Harness::new("|a");
        vim4.keys(":");
        vim4.command_line("'<,'>d");
        assert_eq!(vim4.text.as_str(), "a");
        assert_eq!(vim4.messages, ["E20: Mark not set"]);
    }

    #[test]
    fn misc_commands() {
        assert!(
            run("|a", "w")
                .others
                .ends_with(&[VimEffect::Write(Overwrite::Unforced)])
        );
        assert!(
            run("|a", "w!")
                .others
                .ends_with(&[VimEffect::Write(Overwrite::Forced)])
        );
        assert!(
            run("|a", "x!")
                .others
                .ends_with(&[VimEffect::Exit(Overwrite::Forced)])
        );
        assert!(
            run("|a", "wq!")
                .others
                .ends_with(&[VimEffect::Write(Overwrite::Forced), VimEffect::Close])
        );
        // `:q!` `:qa!` は尋ねずに捨てて閉じる（`:q` `:qa` は、失うものがあれば Shell が尋ねる）
        assert!(run("|a", "q").others.ends_with(&[VimEffect::Close]));
        assert!(run("|a", "q!").others.ends_with(&[VimEffect::Discard]));
        assert!(run("|a", "quit!").others.ends_with(&[VimEffect::Discard]));
        assert!(
            run("|a", "qall!")
                .others
                .ends_with(&[VimEffect::Tabs(TabRequest::DiscardAll)])
        );
        // 名前と `!` の間に空白（Neovim は E488）と、`:close!` `:bd!` `:tabc!` は捨てない
        // （`:q` と同じく、失うものがあれば Shell が尋ねる）
        for command in ["q !", "close!", "bd!", "tabc!"] {
            assert_eq!(
                run("|a\nb\nc", command).others.last(),
                Some(&VimEffect::Close),
                ":{command}"
            );
        }
        assert_eq!(
            run("|a", "qa !").others.last(),
            Some(&VimEffect::Tabs(TabRequest::CloseAll))
        );
        // 範囲つき（Visual から開いた `:'<,'>q!` も）は、閉じも捨てもせず E481 で断る（Neovim は E16）
        for command in ["1,2q!", "2q!", "2q"] {
            let vim = run("|a\nb\nc", command);
            assert!(
                !vim.others
                    .iter()
                    .any(|effect| matches!(effect, VimEffect::Close | VimEffect::Discard)),
                ":{command}"
            );
            assert_eq!(vim.messages, ["E481: No range allowed"], ":{command}");
        }
        let mut vim = Harness::new("|a\nb");
        vim.keys("V:q!<CR>");
        assert_eq!(vim.messages, ["E481: No range allowed"]);
        assert!(
            run("|a", "qa!")
                .others
                .ends_with(&[VimEffect::Tabs(TabRequest::DiscardAll)])
        );
        assert!(
            run("|a", "qa")
                .others
                .ends_with(&[VimEffect::Tabs(TabRequest::CloseAll)])
        );
        assert_eq!(
            run("|a", "foo").messages,
            vec!["E492: Not an editor command: foo".to_string()]
        );
    }
}

/// クリップボードに書いてもらった文字列
fn copied(vim: &Harness) -> Vec<String> {
    vim.others
        .iter()
        .filter_map(|effect| match effect {
            VimEffect::CopyToClipboard { text, .. } => Some(text.to_string()),
            _ => None,
        })
        .collect()
}

#[test]
fn yank_and_delete_write_to_clipboard() {
    let mut vim = Harness::new("|ab\ncd\n");
    vim.keys("yy");
    assert_eq!(copied(&vim), ["ab\n"]);
    vim.keys("jx");
    assert_eq!(copied(&vim), ["ab\n", "c"]);
    vim.keys("vy");
    assert_eq!(copied(&vim), ["ab\n", "c", "d"]);
    // 動くだけのキーでは書かない
    vim.keys("kl");
    assert_eq!(copied(&vim).len(), 3);
}

fn with_clipboard(marked: &str, clipboard: ClipboardSync) -> Harness {
    Harness::with_settings(
        marked,
        Settings {
            clipboard,
            ..Settings::default()
        },
    )
}

#[test]
fn yank_setting_writes_only_yanks_to_clipboard() {
    let mut vim = with_clipboard("|ab\ncd\n", ClipboardSync::Yank);
    vim.keys("yyjx");
    assert_eq!(copied(&vim), ["ab\n"]);
    // 消したものはレジスタにあるので p で貼れる
    vim.keys("p");
    assert_eq!(vim.text.as_str(), "ab\ndc\n");
}

#[test]
fn never_setting_does_not_touch_clipboard() {
    let mut vim = with_clipboard("|ab\n", ClipboardSync::Never);
    vim.keys("yy");
    assert_eq!(copied(&vim), Vec::<String>::new());
    vim.handle(Event::ClipboardRead("x".into()));
    vim.keys("p");
    assert_eq!(vim.text.as_str(), "ab\nab\n");
}

#[test]
fn p_pastes_text_copied_elsewhere() {
    let mut vim = Harness::new("|ab\n");
    vim.handle(Event::ClipboardRead("xy".into()));
    vim.keys("p");
    assert_eq!(vim.marked(), "ax|yb\n");
    // 末尾が改行なら行として貼る
    vim.handle(Event::ClipboardRead("line\n".into()));
    vim.keys("p");
    assert_eq!(vim.marked(), "axyb\n|line\n");
}

#[test]
fn rereading_own_clipboard_keeps_register() {
    // yank の設定で、yy（クリップボードにも書く）のあと x で消したものは、
    // クリップボードを読み直してもレジスタに残る
    let mut vim = with_clipboard("|ab\n", ClipboardSync::Yank);
    vim.keys("yyx");
    vim.handle(Event::ClipboardRead("ab\n".into()));
    vim.keys("p");
    assert_eq!(vim.text.as_str(), "ba\n");
    // 矩形でヤンクしたものは、読み直しても矩形のまま
    let mut vim = Harness::new("|ab\ncd\n");
    vim.control('v');
    vim.keys("jy");
    vim.handle(Event::ClipboardRead("a\nc".into()));
    vim.keys("$p");
    assert_eq!(vim.text.as_str(), "aba\ncdc\n");
}

/// Vim の外（アプリのコピー・カット）で写した Visual モードの選択は、次に読んだクリップボードが同じ文字列なら、
/// Vim のキーで写したときの種類で入る（矩形は矩形、改行まで選んだ文字単位は文字単位）
#[test]
fn a_selection_copied_outside_vim_keeps_its_kind_when_read_back() {
    let mut vim = Harness::new("|ab\ncd\n");
    vim.control('v');
    vim.keys("j");
    vim.handle(Event::SelectionCopied);
    vim.keys("<Esc>");
    vim.handle(Event::ClipboardRead("a\nc".into()));
    vim.keys("gg$p");
    assert_eq!(vim.text.as_str(), "aba\ncdc\n");
    let mut vim = Harness::new("|ab\ncd\n");
    vim.keys("v$");
    vim.handle(Event::SelectionCopied);
    vim.keys("<Esc>");
    vim.handle(Event::ClipboardRead("ab\n".into()));
    vim.keys("j0p");
    assert_eq!(vim.text.as_str(), "ab\ncab\nd\n");
}

/// 読んだクリップボードが写した選択と違えば（ほかでコピーした・書けなかった）、ほかでコピーしたものとして入り、
/// 覚えた選択は捨てる
#[test]
fn a_selection_copied_outside_vim_is_dropped_when_the_clipboard_differs() {
    let mut vim = Harness::new("|ab\ncd\n");
    vim.control('v');
    vim.keys("j");
    vim.handle(Event::SelectionCopied);
    vim.keys("<Esc>");
    vim.handle(Event::ClipboardRead("x\ny".into()));
    vim.handle(Event::ClipboardRead("a\nc".into()));
    vim.keys("gg$p");
    assert_eq!(vim.text.as_str(), "aba\nc\ncd\n");
}

/// 差分の一覧の代わり: 1〜10 行目で、3・4 行目、7 行目、10 行目が変わった
fn with_changes(cursor_line: usize, column: usize) -> Harness {
    let lines = ["1", "2", "3", "4", "5", "6", "7", "8", "9", "1234567890"];
    let mut text = String::new();
    for (index, line) in lines.iter().enumerate() {
        if index + 1 == cursor_line {
            text.push_str(&line[..column]);
            text.push('|');
            text.push_str(&line[column..]);
        } else {
            text.push_str(line);
        }
        text.push('\n');
    }
    let mut vim = Harness::new(&text);
    vim.changes = vec![2, 6, 9];
    vim
}

#[test]
fn bracket_c_jumps_between_changes_like_neovim_diff_mode() {
    // 期待値は `nvim --clean -d` で、変わった行が同じになる 2 つのファイルで確かめた
    let cases = [
        ((1, 0), "]c", (3, 1)),
        ((1, 0), "2]c", (7, 1)),
        // 回数が多すぎても、最後の変更で止まる
        ((1, 0), "5]c", (10, 1)),
        ((7, 0), "]c", (10, 1)),
        ((8, 0), "[c", (7, 1)),
        // 変更の中からの `[c` は、その変更の始まりへ
        ((4, 0), "[c", (3, 1)),
        ((10, 0), "3[c", (3, 1)),
        // 列があっても行の先頭へ
        ((10, 3), "[c", (7, 1)),
    ];
    for ((cursor_line, column), keys, expected) in cases {
        let mut vim = with_changes(cursor_line, column);
        vim.keys(keys);
        assert_eq!(position(&vim), expected, "{keys} from line {cursor_line}");
    }
}

#[test]
fn bracket_c_fails_without_a_change_to_go_to() {
    // 最初の変更の始まりから `[c`、最後の変更から `]c` は動かない
    let mut vim = with_changes(3, 0);
    vim.keys("[c");
    assert_eq!(position(&vim), (3, 1));
    let mut vim = with_changes(10, 0);
    vim.keys("]c");
    assert_eq!(position(&vim), (10, 1));
    // ふつうの文書（変更がない）でも何もしない
    let mut vim = Harness::new("|a\nb\n");
    vim.keys("]c");
    assert_eq!(vim.marked(), "|a\nb\n");
    // ほかのキーは `]` ごと捨てる（`]x` のあとの `x` も消さない）
    vim.keys("]xj");
    assert_eq!(vim.marked(), "a\n|b\n");
}

#[test]
fn bracket_c_is_a_jump_and_a_motion() {
    // `''` で戻れる
    let mut vim = with_changes(1, 0);
    vim.keys("]c''");
    assert_eq!(position(&vim), (1, 1));
    // Visual で広げる
    let mut vim = with_changes(1, 0);
    vim.keys("V]cy");
    assert_eq!(copied(&vim), ["1\n2\n3\n"]);
    // オペレータの範囲（Neovim の `d]c` は 1・2 行目を消す）
    let mut vim = with_changes(1, 0);
    vim.keys("d]c");
    assert!(
        vim.text.as_str().starts_with("3\n4\n5\n"),
        "{}",
        vim.text.as_str()
    );
}

#[test]
fn yanks_tell_where_the_copied_text_came_from() {
    // 範囲は (始め, 終わり) にして比べる
    let from = |vim: &Harness| -> Vec<Vec<(usize, usize)>> {
        vim.others
            .iter()
            .filter_map(|effect| match effect {
                VimEffect::CopyToClipboard { from, .. } => {
                    Some(from.iter().map(|range| (range.start, range.end)).collect())
                }
                _ => None,
            })
            .collect()
    };
    // 文字単位・行単位（最後の行は改行まで）・矩形（行ごと）・`:y`
    let mut vim = Harness::new("ab|c\ndef\n");
    vim.keys("yl");
    assert_eq!(from(&vim), [vec![(2, 3)]]);
    let mut vim = Harness::new("abc\n|def");
    vim.keys("yk");
    assert_eq!(from(&vim), [vec![(0, 7)]]);
    assert_eq!(copied(&vim), ["abc\ndef\n"]);
    let mut vim = Harness::new("|abc\ndef\n");
    vim.control('v');
    vim.keys("jly");
    assert_eq!(from(&vim), [vec![(0, 2), (4, 6)]]);
    let mut vim = Harness::new("|abc\ndef\n");
    vim.keys(":");
    vim.command_line("2y");
    assert_eq!(from(&vim), [vec![(4, 8)]]);
    // 最後の行でなければ、範囲はその行の改行まで（次の行は入れない）
    let mut vim = Harness::new("|abc\ndef\n");
    vim.keys(":");
    vim.command_line("1y");
    assert_eq!(from(&vim), [vec![(0, 4)]]);
}
