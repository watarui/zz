//! 行の移動・写し・マーク・置換の繰り返しなど、Ex コマンド

use super::Harness;
use crate::config::TabWidth;
use crate::text::TextSource as _;
use crate::text::history::SavedLines;
use crate::vim::{
    CommandLineKind, Event, InsertSource, ModeKind, NormalLines, Overwrite, TabRequest, VimEffect,
};

fn run(marked: &str, command: &str) -> Harness {
    let mut vim = Harness::new(marked);
    run_on(&mut vim, command);
    vim
}

fn run_on(vim: &mut Harness, command: &str) {
    vim.keys(":");
    vim.others
        .retain(|effect| !matches!(effect, VimEffect::OpenCommandLine(_)));
    vim.command_line(command);
}

#[test]
fn move_lines() {
    assert_eq!(run("|a\nb\nc\nd", "m$").marked(), "b\nc\nd\n|a");
    assert_eq!(run("a\nb\n|c\nd", "m0").marked(), "|c\na\nb\nd");
    assert_eq!(run("|a\nb\nc\nd", "1,2m3").marked(), "c\na\n|b\nd");
    assert_eq!(run("a\nb\nc\n|d", "m1").marked(), "a\n|d\nb\nc");
    assert_eq!(
        run("|a\nb\n", "m$").text().whole(),
        "b\na\n",
        "末尾の改行は保つ"
    );
    let vim = run("|a\nb\nc", "1,3m2");
    assert_eq!(vim.text().whole(), "a\nb\nc", "移す行の中へは移せない");
    assert_eq!(vim.messages.len(), 1);
}

/// 動かない `:m`（移す先が範囲のすぐ上かすぐ下）はテキストを変えない。カーソルは範囲の最後の行の、保っていた列へ
/// （Neovim と同じ。`nvim --clean` に `feedkeys` で打って確かめた）
#[test]
fn moving_lines_to_where_they_are_changes_nothing() {
    for command in ["m.", "2m1", "1,2m2"] {
        let vim = run("a\nb|x\nc", command);
        assert_eq!(vim.marked(), "a\nb|x\nc", "{command}");
    }
    assert_eq!(run("a\nb|x\nc", "2,3m3").marked(), "a\nbx\n|c");
}

/// 再生（マクロ・`:g`）の中の `:m` は、移した先に足す置き換えと元の行を消す置き換えの 2 つにする。テキストと
/// カーソルは、再生の外の `:m`（1 つの置き換え）と同じ
#[test]
fn moving_lines_in_a_macro_matches_moving_them_directly() {
    for (text, command) in [
        ("a\nb\nc\n|d", "m0"),
        ("a\nb\nc\n|d\n", "m0"),
        ("|a\nb\nc\nd", "m$"),
        ("|a\nb\nc\nd\n", "m$"),
        ("a\nb|x\nc\nd", "2,3m0"),
        ("a\nb|x\nc\nd", "1,2m$"),
        ("a\nb\nc|x\nd", "3m1"),
        ("a\nb|x\nc\nd", "m+1"),
        ("a\n|b\nc\nd", "m-2"),
        ("|a\nb\nc\nd", "4m0"),
        ("a\na\n|a", "m0"),
        ("a\n\n|d", "m1"),
        ("|\na\nb", "m$"),
    ] {
        let direct = run(text, command);
        let mut replayed = Harness::new(text);
        replayed.keys(&format!("qq:{command}<CR>qu@q"));
        assert_eq!(replayed.marked(), direct.marked(), "{text:?} {command}");
    }
}

#[test]
fn copy_lines() {
    assert_eq!(run("|a\nb", "t.").marked(), "a\n|a\nb");
    assert_eq!(run("a\n|b", "co0").marked(), "|b\na\nb");
    assert_eq!(run("|a\nb\nc", "1,2t$").marked(), "a\nb\nc\na\n|b");
}

#[test]
fn set_mark_and_jump_to_it() {
    let mut vim = Harness::new("a\n  b|cd\ne");
    vim.keys("mxgg");
    vim.keys("'x");
    assert_eq!(vim.marked(), "a\n  |bcd\ne");
    vim.keys("gg`x");
    assert_eq!(vim.marked(), "a\n  b|cd\ne");
    vim.keys("'q");
    assert_eq!(vim.messages, ["E20: Mark not set"]);
}

#[test]
fn marks_as_range() {
    let mut vim = Harness::new("|a\nb\nc\nd");
    vim.keys("jmajmbgg");
    run_on(&mut vim, "'a,'bd");
    assert_eq!(vim.text().whole(), "a\nd");
}

/// Normal モードで打った `:'<,'>` は、直前の Visual モードの選択の行を範囲にする（Neovim と同じ）
#[test]
fn visual_marks_as_range_in_normal_mode() {
    let mut vim = Harness::new("ab\n|cd\nef");
    vim.keys("vl<Esc>");
    run_on(&mut vim, "'<,'>d");
    assert_eq!(vim.marked(), "ab\n|ef");
}

/// `:'<` は直前の Visual モードの選択の始まりの行（上へ選んでも上の行）
#[test]
fn visual_start_mark_as_range_in_normal_mode() {
    let mut vim = Harness::new("ab\ncd\n|ef\ngh");
    vim.keys("Vk<Esc>gg");
    run_on(&mut vim, "'<d");
    assert_eq!(vim.marked(), "ab\n|ef\ngh");
}

/// `:'>` は直前の Visual モードの選択の終わりの行
#[test]
fn visual_end_mark_as_range_in_normal_mode() {
    let mut vim = Harness::new("ab\n|cd\nef\ngh");
    vim.keys("Vj<Esc>gg");
    run_on(&mut vim, "'>d");
    assert_eq!(vim.marked(), "ab\ncd\n|gh");
}

/// `:m'>` の行き先も、直前の Visual モードの選択の行
#[test]
fn visual_end_mark_as_a_target_in_normal_mode() {
    let mut vim = Harness::new("ab\ncd\n|ef\ngh");
    vim.keys("V<Esc>gg");
    run_on(&mut vim, "m'>");
    assert_eq!(vim.marked(), "cd\nef\n|ab\ngh");
}

/// Visual モードを一度も使っていなければ、`:'<,'>d` は何もせず E20 を知らせる（Neovim と同じ）
#[test]
fn visual_marks_without_a_visual_selection_are_not_set() {
    let mut vim = Harness::new("ab\n|cd\nef");
    run_on(&mut vim, "'<,'>d");
    assert_eq!(vim.marked(), "ab\n|cd\nef");
    assert_eq!(vim.messages, ["E20: Mark not set"]);
}

/// 付けていないマーク（`'z`）を範囲に書いても、何もせず E20 を知らせる（Neovim と同じ）
#[test]
fn a_mark_that_is_not_set_as_range_is_told() {
    let mut vim = Harness::new("ab\n|cd\nef");
    run_on(&mut vim, "'zd");
    assert_eq!(vim.marked(), "ab\n|cd\nef");
    assert_eq!(vim.messages, ["E20: Mark not set"]);
}

#[test]
fn list_marks() {
    let mut vim = Harness::new("|one\ntwo");
    run_on(&mut vim, "marks");
    assert_eq!(vim.messages, ["E283: No marks set"]);
    vim.keys("majlmb");
    run_on(&mut vim, "marks");
    assert_eq!(vim.messages[1], "a 1:0 one   b 2:1 two");
}

#[test]
fn show_register_contents() {
    let mut vim = Harness::new("|ab\ncd");
    run_on(&mut vim, "reg");
    vim.keys("yy");
    run_on(&mut vim, "di");
    // 名前を付けないヤンクは `"0` と（クリップボードとつなぐ既定の設定では）`"+` にも入る。行を消せば、名前を
    // 付けても `"1` にも入る。`"-` は `"a`〜`"z` のあと（Neovim と同じ順）
    vim.keys("j\"bddx");
    run_on(&mut vim, "registers");
    // 名前を書けば、そのレジスタだけ
    run_on(&mut vim, "reg b0-");
    // 読むだけのレジスタは `"+` のあと（`".` `":` `"%` `"/` の順。`":` はその前に実行したコマンド）
    vim.keys("ix<Esc>*");
    run_on(&mut vim, "reg");
    run_on(&mut vim, "reg /.");
    assert_eq!(
        vim.messages,
        [
            "Registers: (empty)",
            "\"\"  ab^J   \"0  ab^J   \"+  ab^J   \":  reg",
            "\"\"  a   \"0  ab^J   \"1  cd^J   \"b  cd^J   \"-  a   \"+  a   \":  di",
            "\"0  ab^J   \"b  cd^J   \"-  a",
            "\"\"  a   \"0  ab^J   \"1  cd^J   \"b  cd^J   \"-  a   \"+  a   \".  x   \":  reg b0-   \"/  \\<xb\\>",
            "\".  x   \"/  \\<xb\\>",
        ]
    );
}

#[test]
fn repeat_substitute() {
    let mut vim = Harness::new("|a a\na a\na a");
    run_on(&mut vim, "s/a/b/g");
    assert_eq!(vim.text().whole(), "b b\na a\na a");
    vim.keys("j");
    run_on(&mut vim, "&");
    assert_eq!(
        vim.text().whole(),
        "b b\nb a\na a",
        ":& はフラグを引き継がない"
    );
    vim.keys("j");
    run_on(&mut vim, "&&");
    assert_eq!(vim.text().whole(), "b b\nb a\nb b");
    let vim = run("|a", "&");
    assert_eq!(vim.messages, ["E35: No previous substitute"]);
    let mut vim = Harness::new("|x\nx");
    run_on(&mut vim, "s/x/y/");
    run_on(&mut vim, "2s");
    assert_eq!(vim.text().whole(), "y\ny", ":s だけでも繰り返す");
}

#[test]
fn case_sensitivity_settings() {
    assert_eq!(
        run("|A a", "s/a/b/").text().whole(),
        "b a",
        "既定は区別しない"
    );
    assert_eq!(
        run("|a A", "s/A/b/").text().whole(),
        "a b",
        "大文字なら区別する"
    );
    let mut vim = Harness::new("|A a");
    run_on(&mut vim, "set noic");
    run_on(&mut vim, "s/a/b/");
    assert_eq!(vim.text().whole(), "A b");
    let mut vim = Harness::new("|a A");
    run_on(&mut vim, "set nosmartcase");
    run_on(&mut vim, "s/A/b/");
    assert_eq!(vim.text().whole(), "b A");
    // `ic!` と `invic` は切り替える
    let mut vim = Harness::new("|A a\nA a");
    run_on(&mut vim, "set ic!");
    run_on(&mut vim, "s/a/b/");
    assert_eq!(vim.text().whole(), "A b\nA a");
    run_on(&mut vim, "set invic");
    run_on(&mut vim, "2s/a/b/");
    assert_eq!(vim.text().whole(), "A b\nb a");
}

#[test]
fn retab_leaves_the_cursor_in_the_range() {
    assert_eq!(run("\ta\nb\n|c", "1retab").marked(), "    |a\nb\nc");
    assert_eq!(run("|a\n\tb\nc", "2,3retab").marked(), "a\n    |b\nc");
}

#[test]
fn yank_lines_takes_just_the_range() {
    let mut vim = run("a\n|b\nc\nd", "2y");
    vim.keys("Gp");
    assert_eq!(vim.text().whole(), "a\nb\nc\nd\nb");
    assert_eq!(
        vim.messages.last().map(String::as_str),
        Some("1 line yanked")
    );
}

#[test]
fn ex_commands_on_an_empty_text() {
    assert_eq!(run("|", "1").marked(), "|");
    assert_eq!(run("|", "d").marked(), "|");
}

#[test]
fn going_to_a_line_moves_the_cursor_once() {
    let mut vim = Harness::new("a\nb\n|c");
    vim.keys(":");
    vim.handle(Event::CommandLineChanged("1".into()));
    assert_eq!(vim.vim.command_line(), Some((CommandLineKind::Ex, "1")));
    let reaction = vim.handle(Event::CommandLineSubmitted("1".into()));
    let moves: Vec<&VimEffect> = reaction
        .effects()
        .iter()
        .filter(|effect| matches!(effect, VimEffect::MoveCursor(_)))
        .collect();
    assert_eq!(moves, [&VimEffect::MoveCursor(0)]);
}

#[test]
fn retab_converts_tabs_to_spaces() {
    assert_eq!(run("|\ta\n  \tb", "retab").text().whole(), "    a\n    b");
    let vim = run("|\ta", "retab 2");
    assert_eq!(vim.text().whole(), "  a");
    assert_eq!(
        vim.others,
        [VimEffect::SetTabWidth(TabWidth::new(2).unwrap())]
    );
    let mut vim = run("|x", "set ts=8");
    assert_eq!(
        vim.others,
        [VimEffect::SetTabWidth(TabWidth::new(8).unwrap())]
    );
    vim.keys(">>");
    assert_eq!(vim.text().whole(), "        x", "ずらす幅も変わる");
    assert_eq!(run("|x", "set ts=0").messages.len(), 1);
}

#[test]
fn file_and_tab_requests() {
    let write_all = |overwrite| VimEffect::Tabs(TabRequest::WriteAll(overwrite));
    let save_as = |name: &str, overwrite| VimEffect::SaveAs {
        name: name.into(),
        overwrite,
    };
    let close_all = || VimEffect::Tabs(TabRequest::CloseAll);
    let cases: [(&str, &[VimEffect]); 10] = [
        ("wa", &[write_all(Overwrite::Unforced)]),
        ("wa!", &[write_all(Overwrite::Forced)]),
        // `:qa!` は尋ねずに捨てて閉じる（`:qa` は、失うものがあれば Shell が尋ねる）
        ("qa!", &[VimEffect::Tabs(TabRequest::DiscardAll)]),
        ("wqa", &[write_all(Overwrite::Unforced), close_all()]),
        ("xa!", &[write_all(Overwrite::Forced), close_all()]),
        ("sav ~/a.txt", &[save_as("~/a.txt", Overwrite::Unforced)]),
        ("sav! ~/a.txt", &[save_as("~/a.txt", Overwrite::Forced)]),
        ("sav!", &[]),
        ("e!", &[VimEffect::Revert]),
        ("!ls -l", &[VimEffect::RunExternal("ls -l".into())]),
    ];
    for (input, expected) in cases {
        assert_eq!(run("|a", input).others, expected, ":{input}");
    }
}

/// `:w 名前` は、このタブの名前を変えずにテキストをそのファイルに書く頼み（もうあれば Shell が `!` なしでは書かない）
#[test]
fn write_with_a_name_writes_a_copy() {
    let vim = run("|a", "w b.txt");
    assert_eq!(
        vim.others,
        [VimEffect::WriteCopy {
            name: "b.txt".into(),
            overwrite: Overwrite::Unforced,
        }]
    );
    assert_eq!(vim.messages, Vec::<String>::new());
    assert_eq!(
        run("|a", "write  ~/b c.txt ").others,
        [VimEffect::WriteCopy {
            name: "~/b c.txt".into(),
            overwrite: Overwrite::Unforced,
        }]
    );
}

/// `:w! 名前` は、もうあるファイルにも書く頼み
#[test]
fn write_with_a_bang_and_a_name_overwrites() {
    let expected = [VimEffect::WriteCopy {
        name: "b.txt".into(),
        overwrite: Overwrite::Forced,
    }];
    assert_eq!(run("|a", "w! b.txt").others, expected);
    assert_eq!(run("|a", "w!b.txt").others, expected);
}

/// コマンドに渡す `:w !コマンド`・足す `:w >> 名前`・範囲の行だけを書く `:1w 名前` は受けない（E492）
#[test]
fn write_to_a_command_or_appending_or_a_range_is_not_taken() {
    for command in [
        "w !sort",
        "w >> b.txt",
        "w >>b.txt",
        "1w b.txt",
        "1,2w! b.txt",
    ] {
        let vim = run("|a\nb", command);
        assert_eq!(vim.others, [], ":{command}");
        assert_eq!(
            vim.messages,
            [format!("E492: Not an editor command: {command}")],
            ":{command}"
        );
    }
    // Visual モードから開いた `:` は `'<,'>` が入っているので、`Vj:w 名前` も受けない（Neovim は選んだ行だけを書く）。
    // `'<,'>` を消してから打てば、テキスト全体を書く
    let mut vim = Harness::new("|a\nb");
    vim.keys("Vj:w b.txt<CR>");
    assert_eq!(
        vim.others,
        [VimEffect::OpenCommandLine(CommandLineKind::Ex)]
    );
    assert_eq!(vim.messages, ["E492: Not an editor command: '<,'>w b.txt"]);
    let mut vim = Harness::new("|a\nb");
    vim.keys("Vj:");
    vim.command_line("'<,'>w b.txt");
    assert!(
        !vim.others
            .iter()
            .any(|effect| matches!(effect, VimEffect::WriteCopy { .. })),
        "{:?}",
        vim.others
    );
    assert_eq!(vim.messages.len(), 1);
    vim.keys("Vj:");
    vim.command_line("w b.txt");
    assert!(
        vim.others
            .iter()
            .any(|effect| matches!(effect, VimEffect::WriteCopy { .. })),
        "{:?}",
        vim.others
    );
}

#[test]
fn filter_range_through_command() {
    assert_eq!(
        run("|b\na\nc", "1,2!sort").others,
        [VimEffect::FilterThroughExternal {
            range: 0..4,
            command: "sort".into(),
        }]
    );
}

#[test]
fn read_file_or_command_output() {
    let insert = |marked: &str, input: &str| run(marked, input).others;
    assert_eq!(
        insert("|a\nb", "r memo.txt"),
        [VimEffect::InsertLines {
            source: InsertSource::File("memo.txt".into()),
            at: 2,
            newline_before: false,
        }]
    );
    assert_eq!(
        insert("a\n|b", "r !date"),
        [VimEffect::InsertLines {
            source: InsertSource::External("date".into()),
            at: 3,
            newline_before: true,
        }],
        "最後の行に改行がなければ前に足す"
    );
    assert_eq!(
        insert("a\n|b", "0r x"),
        [VimEffect::InsertLines {
            source: InsertSource::File("x".into()),
            at: 0,
            newline_before: false,
        }]
    );
    // 行の番号を書けば、その行の下（`:0r` だけが先頭）
    assert_eq!(
        insert("|a\nb", "1r x"),
        [VimEffect::InsertLines {
            source: InsertSource::File("x".into()),
            at: 2,
            newline_before: false,
        }]
    );
    // ファイル名もコマンドもなければ読めない（空のコマンドを動かさない）
    for input in ["r", "r !", "r !  "] {
        assert_eq!(insert("|a", input), [], ":{input}");
    }
}

/// 回数を付けて `:` を打つと、範囲を入れてコマンドラインを開く（Neovim の `N:`。`3:` は `.,.+2`、`1:` は `.`）。
/// Visual モードからは回数を使わず、選んだ行の `'<,'>` を入れる（Neovim も回数によらず `'<,'>`）。Insert モードの
/// `Ctrl-O` のあとも同じ。回数は使い切る（Esc で閉じても、次のキーに残らない）。期待値は Neovim で確かめた
#[test]
fn a_count_before_colon_puts_a_range_in_the_command_line() {
    let opened = |keys: &str| {
        let mut vim = Harness::new("a|bc\ndef\nghi\njkl\n");
        vim.keys(keys);
        vim.vim
            .command_line()
            .map(|(prompt, text)| (prompt, text.to_string()))
    };
    let ex = |text: &str| Some((CommandLineKind::Ex, text.to_string()));
    assert_eq!(opened("3:"), ex(".,.+2"));
    assert_eq!(opened("1:"), ex("."));
    assert_eq!(opened("10:"), ex(".,.+9"));
    assert_eq!(opened(":"), ex(""));
    assert_eq!(opened("vj3:"), ex("'<,'>"));
    assert_eq!(opened("V3:"), ex("'<,'>"));
    assert_eq!(opened("i<C-o>3:"), ex(".,.+2"));
    // 検索は回数を数として持つ（`3/` は 3 つ目の一致）
    assert_eq!(
        opened("3/"),
        Some((CommandLineKind::SearchForward, String::new()))
    );
    // 続けて打ったコマンドは、入れておいた範囲に当たる
    let mut vim = Harness::new("a|bc\ndef\nghi\njkl\n");
    vim.keys("3:s/^./Z/<CR>");
    assert_eq!(vim.marked(), "Zbc\nZef\n|Zhi\njkl\n");
    let mut vim = Harness::new("a|bc\ndef\nghi\njkl\n");
    vim.keys("3:<Esc>x");
    assert_eq!(vim.marked(), "a|c\ndef\nghi\njkl\n");
}

/// Visual モードから `:` を開くと、コマンドラインに選んだ行の `'<,'>` を入れて開く（どの Visual モードでも、上へ
/// 選んでも）。Esc で閉じれば、テキストも `":` も変えない（Neovim 0.13 と同じ）
#[test]
fn colon_from_visual_mode_puts_the_selection_range_in_the_command_line() {
    let opened = |keys: &str| {
        let mut vim = Harness::new("a|bc\ndef\nghi\njkl\n");
        vim.keys(keys);
        vim.vim
            .command_line()
            .map(|(prompt, text)| (prompt, text.to_string()))
    };
    let ex = |text: &str| Some((CommandLineKind::Ex, text.to_string()));
    for keys in ["Vj:", "vj:", "<C-v>j:", "jVk:", "v:"] {
        assert_eq!(opened(keys), ex("'<,'>"), "{keys}");
    }
    let mut vim = Harness::new("|aaa\naaa\naaa");
    vim.keys("Vj:<Esc>");
    assert_eq!(vim.text().whole(), "aaa\naaa\naaa");
    assert_eq!(vim.vim.memory.last_ex, None);
}

/// Visual モードから開いた `:` を Esc（空の入力欄での Backspace も）で閉じたら、Normal モードに戻り、カーソルは
/// 選択の始まり（`:` を確定したときと同じ所。行単位なら起点の行の行頭とカーソルの前の方、矩形なら左上の角）。
/// `gv` で同じ選択に戻れる（Neovim 0.13 と同じ。Neovim は Visual モードの `:` をオペレータとして扱う）
#[test]
fn closing_colon_from_visual_mode_leaves_it_at_the_selection_start() {
    let closed = |keys: &str| {
        let mut vim = Harness::new("a|bc\ndef\nghi\njkl");
        vim.keys(keys);
        (vim.mode(), vim.marked())
    };
    let normal = |marked: &str| (ModeKind::Normal, marked.to_string());
    assert_eq!(closed("Vj:<Esc>"), normal("|abc\ndef\nghi\njkl"));
    assert_eq!(closed("jVk:<Esc>"), normal("a|bc\ndef\nghi\njkl"));
    assert_eq!(closed("jjVk:<Esc>"), normal("abc\nd|ef\nghi\njkl"));
    assert_eq!(closed("lvj:<Esc>"), normal("ab|c\ndef\nghi\njkl"));
    assert_eq!(closed("jlvkh:<Esc>"), normal("a|bc\ndef\nghi\njkl"));
    assert_eq!(closed("jl<C-v>kh:<Esc>"), normal("a|bc\ndef\nghi\njkl"));
    assert_eq!(closed("l<C-v>jh:<Esc>"), normal("a|bc\ndef\nghi\njkl"));
    assert_eq!(
        closed("Vj:<BS><BS><BS><BS><BS><BS>"),
        normal("|abc\ndef\nghi\njkl")
    );
    assert_eq!(
        closed("Vj:s<BS><BS><BS><BS><BS><BS><BS>"),
        normal("|abc\ndef\nghi\njkl")
    );
    let mut vim = Harness::new("a|bc\ndef\nghi\njkl");
    vim.keys("Vj:<Esc>gvd");
    assert_eq!(vim.marked(), "g|hi\njkl");
}

/// Visual モードから開いた `/` `?` を閉じたときは、Visual モードに戻る（Neovim と同じ）
#[test]
fn closing_a_search_from_visual_mode_returns_to_it() {
    let mut vim = Harness::new("a|bc\ndef\nghi\njkl");
    vim.keys("Vj/<Esc>");
    assert_eq!(vim.mode(), ModeKind::VisualLine);
    vim.keys("d");
    assert_eq!(vim.marked(), "g|hi\njkl");
}

/// Visual モードから `:` で打った `!コマンド` は、選んだ行をコマンドに通して置き換える（`:'<,'>!sort -r`。
/// Neovim 0.13 と同じ）。`'<,'>` を消して打てば、範囲のない `:!` としてコマンドを動かすだけ
#[test]
fn bang_from_visual_mode_filters_the_selected_lines() {
    let mut vim = Harness::new("|b\na\nc");
    vim.keys("Vj:!sort -r<CR>");
    assert_eq!(
        vim.others,
        [
            VimEffect::OpenCommandLine(CommandLineKind::Ex),
            VimEffect::FilterThroughExternal {
                range: 0..4,
                command: "sort -r".into(),
            }
        ]
    );
    let mut vim = Harness::new("|b\na\nc");
    vim.keys("Vj:<C-u>!date<CR>");
    assert_eq!(
        vim.others,
        [
            VimEffect::OpenCommandLine(CommandLineKind::Ex),
            VimEffect::RunExternal("date".into())
        ]
    );
}

/// Visual モードから開いた `:` に入った `'<,'>` のまま、範囲を受けないコマンドを打つと E481 で断り、何も頼まない
/// （`Vj:e!` は保存していない変更を捨てない）。Normal モードに戻り、カーソルは選択の始まり（Neovim 0.13 と同じ）
#[test]
fn a_range_from_visual_mode_on_a_command_that_takes_none_is_refused() {
    for command in ["e!", "noh", "set ic", "reg", "wa", "q!", "ls"] {
        let mut vim = Harness::new("a\n|b\nc");
        vim.keys(&format!("xVj:{command}<CR>"));
        assert_eq!(
            vim.others.last(),
            Some(&VimEffect::OpenCommandLine(CommandLineKind::Ex)),
            ":{command}"
        );
        assert_eq!(vim.messages, ["E481: No range allowed"], ":{command}");
        assert_eq!(vim.marked(), "a\n|\nc", ":{command}");
        assert_eq!(vim.mode(), ModeKind::Normal, ":{command}");
    }
}

/// Visual モードから開いた `:` に入った `'<,'>` のまま `:w` `:w!` を打つと E140 で断り、書かない。テキスト全体の
/// 範囲（`:%w`）なら範囲のないときと同じに書く（Neovim 0.13 と同じ）
#[test]
fn a_partial_range_on_a_write_is_refused_with_e140() {
    for command in ["w", "w!", "wq", "x"] {
        let mut vim = Harness::new("|a\nb\nc");
        vim.keys(&format!("Vj:{command}<CR>"));
        assert_eq!(
            vim.others,
            [VimEffect::OpenCommandLine(CommandLineKind::Ex)],
            ":{command}"
        );
        assert_eq!(
            vim.messages,
            ["E140: Use ! to write partial buffer"],
            ":{command}"
        );
    }
    assert_eq!(
        run("|a\nb\nc", "%w").others,
        [VimEffect::Write(Overwrite::Unforced)]
    );
}

/// 打ってあるコマンドラインを `command` にして確定し、Vim が頼んだ `:norm`（画面のないエディタは、頼まれたキーを
/// その場で押す）
fn normal_requested(vim: &mut Harness, command: &str) -> Option<VimEffect> {
    vim.handle(Event::CommandLineChanged(command.into()));
    let reaction = vim.handle(Event::CommandLineSubmitted(command.into()));
    reaction
        .effects()
        .iter()
        .find(|effect| matches!(effect, VimEffect::RunNormal { .. }))
        .cloned()
}

/// 範囲があれば各行の行頭から、なければ今のカーソルのまま押す（Neovim と同じ）。Visual モードから開いた `:` は
/// `'<,'>` が入っているので、選んだ行に押す
#[test]
fn normal_runs_keys_on_each_line() {
    let cases = [
        (
            "|a\nb\nc",
            "",
            "%norm A;",
            NormalLines::Starts(vec![0, 1, 2]),
            "A;",
            "a;\nb;\nc|;",
        ),
        ("a\n|b", "", "norm! x", NormalLines::Cursor, "x", "a\n|"),
        (
            "a\n|b",
            "",
            ".norm x",
            NormalLines::Starts(vec![1]),
            "x",
            "a\n|",
        ),
        (
            "|a\nb\nc",
            "Vj",
            "'<,'>norm x",
            NormalLines::Starts(vec![0, 1]),
            "x",
            "\n|\nc",
        ),
    ];
    for (marked, before, command, lines, keys, after) in cases {
        let mut vim = Harness::new(marked);
        vim.keys(&format!("{before}:"));
        assert_eq!(
            normal_requested(&mut vim, command),
            Some(VimEffect::RunNormal {
                lines,
                keys: keys.into(),
                global_jumps: None,
            }),
            ":{command}"
        );
        assert_eq!(vim.marked(), after, ":{command}");
        assert_eq!(vim.mode(), ModeKind::Normal, ":{command}");
    }
}

/// Visual モードから実行した `:norm` を `@:` で繰り返すと、カーソルの行でなく、直前の Visual モードの選択の行に
/// もう一度キーを押す（`":` は `'<,'>norm Ax`。Neovim 0.13 と同じ）
#[test]
fn repeating_normal_from_visual_mode_runs_on_the_selected_lines() {
    let mut vim = Harness::new("|a\nb\nc\nd");
    vim.keys("Vj:norm Ax<CR>G@:");
    assert_eq!(vim.text().whole(), "axx\nbxx\nc\nd");
    let mut vim = Harness::new("|aaa\naaa\naaa\naaa\n");
    vim.keys("Vj:norm Ax<CR>G@:");
    assert_eq!(vim.text().whole(), "aaaxx\naaaxx\naaa\naaa\n");
}

/// マクロを記録している間に `:norm` が押すキーは、記録に入れない（入力の始まりも覚えない）。記録に残るのは
/// 打った `:` と確定した `norm Ax` だけで、再生すると `:norm` をもう一度走らせる（Neovim のレジスタは `:norm Ax^M`）。
/// `:norm` の中の `q` で始めた記録には、そのあとに打ったキーから残す（Neovim のレジスタは `jAz^[`）
#[test]
fn keys_pressed_by_normal_stay_out_of_the_macro_being_recorded() {
    use crate::vim::state::ReplayStep;

    let mut vim = Harness::new("|a\nb\nc");
    vim.keys("qq:norm Ax<CR>");
    assert_eq!(vim.marked(), "a|x\nb\nc");
    assert!(!vim.vim.pressing_normal());
    let recording = vim.vim.memory.macro_recording.clone().unwrap();
    assert_eq!(recording.insert_start, None);
    assert!(
        matches!(
            recording.steps.as_slice(),
            [ReplayStep::Key(_), ReplayStep::Submitted(command)] if command == "norm Ax"
        ),
        "{:?}",
        recording.steps
    );
    vim.keys("qj@q");
    assert_eq!(vim.marked(), "ax\nb|x\nc");

    let mut vim = Harness::new("|a\nb\nc");
    vim.keys(":norm qwAy<CR>");
    vim.keys("jAz<Esc>qgg@w");
    assert_eq!(vim.marked(), "ay\nbz|z\nc");
}

/// 最後の行を消しても、カーソルは改行で終わるテキストの後ろの空の行に乗らない（その行は行として数えない）
#[test]
fn deleting_the_last_line_keeps_the_cursor_off_the_trailing_empty_line() {
    assert_eq!(run("a\n|b\nc\n", "g/c/d").marked(), "a\n|b\n");
    assert_eq!(run("x foo\n|y\n", "v/o/d").marked(), "|x foo\n");
    assert_eq!(run("a\n|b\n", "d").marked(), "|a\n");
    let mut vim = Harness::new("a\n|b\n");
    vim.keys("dd");
    assert_eq!(vim.marked(), "|a\n");
}

/// 改行で終わらないテキストでは、最後の空の行も中身の行（増えた行・残った行へ動く）
#[test]
fn without_a_final_newline_the_last_empty_line_is_a_line() {
    assert_eq!(run("|", "t.").marked(), "\n|");
    assert_eq!(run("a\n|b\nc", "g/c/d").marked(), "a\n|b");
    let mut vim = Harness::new("bar\n\n  x|1");
    vim.keys("dd");
    assert_eq!(vim.marked(), "bar\n|");
    let mut vim = Harness::new("|");
    vim.keys("yyp");
    assert_eq!(vim.marked(), "\n|");
}

/// 範囲の行をすべて消したとき、範囲が最後の行までで改行で終わらなければ、前の行の改行も消す
/// （途中の範囲なら前の行はそのまま。どちらも Neovim と同じ）
#[test]
fn deleting_every_line_of_a_range_takes_the_newline_before_it_only_at_the_end() {
    assert_eq!(run("x\n|a\nb", "2,3g/./d").marked(), "|x");
    assert_eq!(run("a\n|b\nc", "2g/./d").marked(), "a\n|c");
}

/// 直前の検索がないときの空のパターンは E35（テキストは変えない）
#[test]
fn an_empty_pattern_without_a_previous_search_is_an_error() {
    for command in ["s//x/", "g//d"] {
        let vim = run("|a", command);
        assert_eq!(vim.text().whole(), "a", ":{command}");
        assert_eq!(
            vim.messages,
            vec!["E35: No previous regular expression"],
            ":{command}"
        );
    }
}

/// 改行で終わるテキストの後ろの空の行は行として数えない（Vim のバッファと同じ。値は本物の Vim で確かめた）
#[test]
fn the_empty_line_after_the_final_newline_is_not_a_line() {
    for (keys, expected) in [
        ("Go", "a\nb\n|\n"),
        ("GoX<Esc>", "a\nb\n|X\n"),
        ("Gdd", "|a\n"),
        ("G", "a\n|b\n"),
        ("}", "a\n|b\n"),
        ("yyGp", "a\nb\n|a\n"),
        ("jJ", "a\n|b\n"),
        ("jw", "a\n|b\n"),
        ("ggy}P", "|a\nba\nb\n"),
    ] {
        let mut vim = Harness::new("|a\nb\n");
        vim.keys(keys);
        assert_eq!(vim.marked(), expected, "{keys}");
    }
}

/// 改行で終わるテキストの後ろの空の行（Neovim のバッファにない行）は、マウスなどでそこへ動いても `k` と同じく
/// 最後の行へ置き直す（[`crate::vim::Vim::off_trailing_line`]。Shell が置き直してから Vim に知らせる）。
/// 置き直せば、開いた直後と押したあとで `j` `G` などの動きが変わらない（カーソルが乗って行として覚えた後ろの
/// 空の行は置き直さない。`tests/trailing_line.rs`）
#[test]
fn a_click_on_the_empty_line_after_the_final_newline_lands_on_the_last_line() {
    use crate::text::StringText;
    use crate::vim::Vim;

    let click = |vim: &mut Harness, offset: usize| {
        let placed = vim.vim.off_trailing_line(vim.text(), offset);
        vim.set_selection(placed..placed);
        vim.handle(Event::SelectionChanged);
    };
    let mut clicked = Harness::new("|a\nb\n");
    click(&mut clicked, 4);
    assert_eq!(clicked.marked(), "a\n|b\n");
    for keys in ["j", "G", "kj", "jdd", "Go", "kJ"] {
        let mut opened = Harness::new("a\n|b\n");
        opened.keys(keys);
        let mut clicked = Harness::new("|a\nb\n");
        click(&mut clicked, 4);
        clicked.keys(keys);
        assert_eq!(clicked.marked(), opened.marked(), "{keys}");
    }
    for (text, offset, placed) in [
        // 中身の行はそのまま
        ("a\nb\n", 3, 3),
        ("a\nb\n", 2, 2),
        // 最後の行が空の行なら、そこは中身の行。その後ろを押せば、その空の行へ
        ("a\n\n", 2, 2),
        ("a\n\n", 3, 2),
        // 改行で終わらないテキスト・空のテキスト・改行だけのテキスト
        ("a\nb", 3, 3),
        ("", 0, 0),
        ("\n", 1, 0),
    ] {
        assert_eq!(
            Vim::default().off_trailing_line(&StringText::new(text), offset),
            placed,
            "{text:?} {offset}"
        );
    }
}

/// `m'` は飛ぶ前の位置のマークを付け直す（`''` でそこへ戻る）
#[test]
fn m_quote_sets_the_context_mark() {
    let mut vim = Harness::new("|a\nb\nc");
    vim.keys("jm'k''");
    assert_eq!(vim.marked(), "a\n|b\nc");
}

/// マクロと `:g` の再生は、テキストの編集を 1 つにまとめて頼む（Vim と同じく `u` 1 回で戻り、
/// 何千行に当てても、エディタへの編集は 1 回で済む）
#[test]
fn replays_ask_for_a_single_edit() {
    use crate::key::{Key, KeyInput, Millis};
    use crate::layout::screen::Wrap;
    use crate::vim::{Event, SelectionHead, View};
    let press = |vim: &mut Harness, keys: &str| -> Vec<VimEffect> {
        let mut last = Vec::new();
        for ch in keys.chars() {
            let editor = &mut **vim;
            let text = editor.text().clone();
            let view = View {
                text: &text,
                selection: editor.selection(),
                head: SelectionHead::End,
                viewport: editor.viewport.clone(),
                changes: &[],
                wrap: Wrap::Off,
                history: None,
            };
            let input = KeyInput::plain(Key::Char(ch), Millis(0));
            last = editor
                .vim
                .handle(Event::Key(input), &view)
                .effects()
                .to_vec();
        }
        last
    };
    let edits = |effects: &[VimEffect]| {
        effects
            .iter()
            .filter(|effect| matches!(effect, VimEffect::Replace { .. }))
            .count()
    };
    let mut vim = Harness::new("|a1\na2\na3\na4\n");
    vim.keys("qaxjq");
    let effects = press(&mut vim, "3@a");
    assert_eq!(edits(&effects), 1, "{effects:?}");
    assert_eq!(
        effects.last(),
        Some(&VimEffect::MoveCursor(6)),
        "the cursor ends at the head of the last line"
    );
    let mut vim = Harness::new("|xa\nb\nxc\nxd\n");
    vim.keys(":");
    let editor = &mut *vim;
    let text = editor.text().clone();
    let view = View {
        text: &text,
        selection: editor.selection(),
        head: SelectionHead::End,
        viewport: editor.viewport.clone(),
        changes: &[],
        wrap: Wrap::Off,
        history: None,
    };
    let reaction = editor
        .vim
        .handle(Event::CommandLineSubmitted("g/x/s/x/Y/".into()), &view);
    let effects = reaction.effects();
    assert_eq!(edits(effects), 1, "{effects:?}");
    let mut text = "xa\nb\nxc\nxd\n".to_string();
    for effect in effects {
        if let VimEffect::Replace {
            range, text: new, ..
        } = effect
        {
            text.replace_range(range.clone(), new);
        }
    }
    assert_eq!(text, "Ya\nb\nYc\nYd\n");
}

/// マクロの中の `u` は、エディタが渡した元に戻す履歴（[`crate::vim::View::history`]）の写しで戻し、続きのキーを
/// 戻した後のテキストと、戻した所に置いたカーソルで動かす（Neovim と同じ。エディタは依頼を並んだ順に当てるので、
/// 続きの編集の位置は戻した後のテキストのもの）。写しのパッチがテキストと合わなければ、`u` のあとは当てない
#[test]
fn undo_inside_a_macro_rewinds_a_copy_of_the_history() {
    use crate::key::{Key, KeyInput, Millis};
    use crate::layout::screen::Wrap;
    use crate::text::StringText;
    use crate::text::history::{CursorBefore, EditHistory, TextPatch};
    use crate::vim::{Event, SelectionHead, View};
    // マクロ `a` は `ux`（記録する間の `u` と `x` は Harness が当てる。ここでは記録だけを使う）
    let mut vim = Harness::new("|abc ef\n");
    vim.keys("qauxq");
    vim.set_text("abc ef\n");
    vim.set_selection(0..0);
    // 最後の段は、`abc def` の `d` を消した編集
    let history_of = |new: &str| {
        let mut history = EditHistory::new();
        let before = StringText::new("abc def\n".to_string());
        history.record(
            TextPatch::new(&before, 4..5, new).unwrap(),
            CursorBefore::at(&before, 4),
        );
        history.seal();
        history
    };
    let play = |vim: &mut Harness, keys: &str, history: &EditHistory| -> Vec<VimEffect> {
        let mut last = Vec::new();
        for ch in keys.chars() {
            let editor = &mut **vim;
            let text = editor.text().clone();
            let view = View {
                text: &text,
                selection: editor.selection(),
                head: SelectionHead::End,
                viewport: editor.viewport.clone(),
                changes: &[],
                wrap: Wrap::Off,
                history: Some(history),
            };
            let input = KeyInput::plain(Key::Char(ch), Millis(0));
            last = editor
                .vim
                .handle(Event::Key(input), &view)
                .effects()
                .to_vec();
        }
        last
    };
    let edits_after_undo = |effects: &[VimEffect]| -> Vec<VimEffect> {
        effects
            .iter()
            .skip_while(|effect| **effect != VimEffect::Undo)
            .filter(|effect| matches!(effect, VimEffect::Replace { .. }))
            .cloned()
            .collect()
    };
    let effects = play(&mut vim, "@a", &history_of(""));
    assert_eq!(
        edits_after_undo(&effects),
        [VimEffect::Replace {
            range: 4..5,
            text: String::new().into(),
            saved: SavedLines::Changed
        }],
        "戻した `d` を消す（再生の前のカーソルの `a` ではない）: {effects:?}"
    );
    // 履歴の最後の段（`d` を `Z` にした）が今のテキストと合わない: `u` は頼むが、続きは当てない
    let effects = play(&mut vim, "@a", &history_of("Z"));
    assert!(effects.contains(&VimEffect::Undo), "{effects:?}");
    assert_eq!(edits_after_undo(&effects), [], "{effects:?}");
    // 入れ子（`c` が `@bx`、`b` が `u`）: 中の再生には履歴を渡さないので、中の `u` は頼むが、外の再生もそこでやめる
    // （Neovim と違えている。外の `x` を当てない）
    vim.keys("qbuqqc@bxq");
    vim.set_text("abc ef\n");
    vim.set_selection(0..0);
    let effects = play(&mut vim, "@c", &history_of(""));
    assert!(effects.contains(&VimEffect::Undo), "{effects:?}");
    assert_eq!(edits_after_undo(&effects), [], "{effects:?}");
}

/// マクロの中の `u` のカーソルは、エディタと同じく段が覚えた変える前のカーソル: 写しの履歴に、再生の置き換えを
/// 1 つずつ変える前のカーソルと一緒に記録して戻す。マクロの最初の変更の段は、`@` を打つ前のカーソル（打ち始めの
/// カーソル。語の頭ではない。Neovim と同じく、`cat` の a の上で `ciwcow<Esc>ux` は a を消す）。`u` のないマクロの
/// まとめた置き換えは、置き換え始めた所から
#[test]
fn undo_inside_a_macro_lands_on_the_cursor_before_the_change() {
    use crate::key::{Key, KeyInput, Millis};
    use crate::layout::screen::Wrap;
    use crate::text::history::EditHistory;
    use crate::vim::{Event, SelectionHead, View};
    let play = |vim: &mut Harness, keys: &str| -> Vec<VimEffect> {
        let history = EditHistory::new();
        let mut last = Vec::new();
        for ch in keys.chars() {
            let editor = &mut **vim;
            let text = editor.text().clone();
            let view = View {
                text: &text,
                selection: editor.selection(),
                head: SelectionHead::End,
                viewport: editor.viewport.clone(),
                changes: &[],
                wrap: Wrap::Off,
                history: Some(&history),
            };
            let input = KeyInput::plain(Key::Char(ch), Millis(0));
            last = editor
                .vim
                .handle(Event::Key(input), &view)
                .effects()
                .to_vec();
        }
        last
    };
    let replaces = |effects: &[VimEffect]| -> Vec<VimEffect> {
        effects
            .iter()
            .filter(|effect| matches!(effect, VimEffect::Replace { .. }))
            .cloned()
            .collect()
    };
    // 記録する間のキーは Harness が当てる（記録だけを使う）
    let mut vim = Harness::new("|x\n");
    vim.keys("qaciwcow<Esc>uxq");
    vim.keys("qbcwcow<Esc>q");
    vim.set_text("cat cat cat\n");
    vim.set_selection(5..5);
    let effects = play(&mut vim, "@a");
    let after_undo: Vec<_> = effects
        .iter()
        .skip_while(|effect| **effect != VimEffect::Undo)
        .filter(|effect| matches!(effect, VimEffect::Replace { .. }))
        .cloned()
        .collect();
    assert_eq!(
        after_undo,
        [VimEffect::Replace {
            range: 5..6,
            text: String::new().into(),
            saved: SavedLines::Changed
        }],
        "{effects:?}"
    );
    vim.set_text("cat cat cat\n");
    vim.set_selection(4..4);
    let effects = play(&mut vim, "@b");
    assert_eq!(
        replaces(&effects),
        [VimEffect::Replace {
            range: 4..7,
            text: "cow".into(),
            saved: SavedLines::Changed
        }],
        "{effects:?}"
    );
}

/// 戻す（やり直す）段がない `u` `Ctrl-R` `:u` は失敗で、マクロはそこでやめる（Neovim と同じ。`abc` で `@a` が `ux`
/// なら `abc` のまま）。再生の外の `u` も、エディタの履歴に戻す段が回数より少なければ失敗にする（`:norm` が
/// その行の残りのキーをやめる。`2u` で 1 段しかなければ、戻せるだけ戻して失敗）
#[test]
fn undo_with_nothing_to_undo_fails_and_stops_a_macro() {
    use crate::key::{Key, KeyInput, Millis, Modifier};
    use crate::layout::screen::Wrap;
    use crate::text::StringText;
    use crate::text::history::{CursorBefore, EditHistory, TextPatch};
    use crate::vim::{Event, SelectionHead, View};
    let empty = EditHistory::new();
    let mut one = EditHistory::new();
    let before = StringText::new("xabc\n".to_string());
    one.record(
        TextPatch::new(&before, 0..1, "").unwrap(),
        CursorBefore::at(&before, 0),
    );
    one.seal();
    let press = |vim: &mut Harness, input: KeyInput, history: &EditHistory| -> Vec<VimEffect> {
        let editor = &mut **vim;
        let text = editor.text().clone();
        let view = View {
            text: &text,
            selection: editor.selection(),
            head: SelectionHead::End,
            viewport: editor.viewport.clone(),
            changes: &[],
            wrap: Wrap::Off,
            history: Some(history),
        };
        editor
            .vim
            .handle(Event::Key(input), &view)
            .effects()
            .to_vec()
    };
    let play = |vim: &mut Harness, keys: &str, history: &EditHistory| -> Vec<VimEffect> {
        let mut last = Vec::new();
        for ch in keys.chars() {
            last = press(vim, KeyInput::plain(Key::Char(ch), Millis(0)), history);
        }
        last
    };
    let edits = |effects: &[VimEffect]| {
        effects
            .iter()
            .filter(|effect| matches!(effect, VimEffect::Replace { .. }))
            .count()
    };
    // 記録する間のキーは Harness が当てる（記録だけを使う）
    let mut vim = Harness::new("|abc\n");
    vim.keys("qauxq");
    vim.keys("qb");
    vim.control('r');
    vim.keys("xq");
    vim.keys("qc:");
    vim.command_line("u");
    vim.keys("xq");
    for name in ['a', 'b', 'c'] {
        vim.set_text("abc\n");
        vim.set_selection(0..0);
        let effects = play(&mut vim, &format!("@{name}"), &empty);
        assert_eq!(edits(&effects), 0, "@{name}: {effects:?}");
    }
    // 戻す段があれば続ける
    vim.set_text("abc\n");
    let effects = play(&mut vim, "@a", &one);
    assert_eq!(edits(&effects), 1, "{effects:?}");
    // 再生の外
    let ctrl_r = KeyInput {
        key: Key::Char('r'),
        modifier: Modifier::Control,
        at: Millis(0),
    };
    for (keys, history, failed) in [("u", &empty, true), ("u", &one, false), ("2u", &one, true)] {
        let effects = play(&mut vim, keys, history);
        assert!(effects.contains(&VimEffect::Undo), "{keys}: {effects:?}");
        assert_eq!(vim.vim.failed(), failed, "{keys}");
    }
    press(&mut vim, ctrl_r, &empty);
    assert!(vim.vim.failed());
}
