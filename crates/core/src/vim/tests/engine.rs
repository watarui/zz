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
        .register
        .as_ref()
        .map(|register| register.text.as_str())
}

mod motion {
    use super::Harness;
    use crate::vim::{Key, Modifier};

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
    fn 回数付き移動() {
        let mut vim = Harness::new("|1\n2\n3\n4\n5");
        vim.keys("3j");
        assert_eq!(vim.marked(), "1\n2\n3\n|4\n5");
        vim.keys("10k");
        assert_eq!(vim.marked(), "|1\n2\n3\n4\n5");
    }

    #[test]
    fn 行頭と行末() {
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
    fn ggとG() {
        let mut vim = Harness::new("a\n  b\nc|c\nd");
        vim.keys("gg");
        assert_eq!(vim.marked(), "|a\n  b\ncc\nd");
        vim.keys("G");
        assert_eq!(vim.marked(), "a\n  b\ncc\n|d");
        vim.keys("2G");
        assert_eq!(vim.marked(), "a\n  |b\ncc\nd");
        vim.keys("3gg");
        assert_eq!(vim.marked(), "a\n  b\n|cc\nd");
    }

    #[test]
    fn 単語移動() {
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

    #[test]
    fn 日本語の単語移動() {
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

    #[test]
    fn 絵文字の上を1文字ずつ動く() {
        let mut vim = Harness::new("|a😀b");
        vim.keys("l");
        assert_eq!(vim.marked(), "a|😀b");
        vim.keys("l");
        assert_eq!(vim.marked(), "a😀|b");
        vim.keys("h");
        assert_eq!(vim.marked(), "a|😀b");
    }

    #[test]
    fn Commandキー付きは素通し() {
        let mut vim = Harness::new("|abc");
        vim.press((Key::Char('s'), Modifier::Platform), 10);
        assert!(!vim.last_handled);
        assert_eq!(vim.text.as_str(), "abc");
    }

    #[test]
    fn Normalモードの未定義キーは飲み込む() {
        let mut vim = Harness::new("|abc");
        vim.keys("Q");
        assert!(vim.last_handled);
        assert_eq!(vim.text.as_str(), "abc");
    }
}

mod edit {
    use super::{Harness, charwise, linewise};
    use crate::vim::ModeKind;

    #[test]
    fn xで1文字消してpで貼る() {
        let mut vim = Harness::new("|abc");
        vim.keys("x");
        assert_eq!(vim.marked(), "|bc");
        vim.keys("p");
        assert_eq!(vim.marked(), "b|ac");
        vim.keys("2x");
        assert_eq!(vim.marked(), "|b");
        assert_eq!(vim.vim.memory.register, Some(charwise("ac")));
    }

    #[test]
    fn 行末のxはカーソルを前に寄せる() {
        let mut vim = Harness::new("ab|c\nd");
        vim.keys("x");
        assert_eq!(vim.marked(), "a|b\nd");
    }

    #[test]
    fn ddとp() {
        let mut vim = Harness::new("one\nt|wo\nthree");
        vim.keys("dd");
        assert_eq!(vim.marked(), "one\n|three");
        assert_eq!(vim.vim.memory.register, Some(linewise("two\n")));
        vim.keys("p");
        assert_eq!(vim.marked(), "one\nthree\n|two");
        vim.keys("ggP");
        assert_eq!(vim.marked(), "|two\none\nthree\ntwo");
    }

    #[test]
    fn 最終行のddは前の改行を消す() {
        let mut vim = Harness::new("a\n  |b");
        vim.keys("dd");
        assert_eq!(vim.marked(), "|a");
        assert_eq!(vim.vim.memory.register, Some(linewise("  b\n")));
    }

    #[test]
    fn 回数付きdd() {
        let mut vim = Harness::new("1\n|2\n3\n4");
        vim.keys("2dd");
        assert_eq!(vim.marked(), "1\n|4");
        vim.keys("u");
        assert_eq!(vim.text.as_str(), "1\n2\n3\n4");
    }

    #[test]
    fn yyとP() {
        let mut vim = Harness::new("a|b\ncd");
        vim.keys("yyjP");
        assert_eq!(vim.marked(), "ab\n|ab\ncd");
    }

    #[test]
    fn dwは改行を消さない() {
        let mut vim = Harness::new("foo |bar\nbaz");
        vim.keys("dw");
        assert_eq!(vim.marked(), "foo| \nbaz");
        let mut vim2 = Harness::new("|foo bar");
        vim2.keys("dw");
        assert_eq!(vim2.marked(), "|bar");
    }

    #[test]
    fn cwは単語の末尾まで() {
        let mut vim = Harness::new("|foo bar");
        vim.keys("cwx<Esc>");
        assert_eq!(vim.marked(), "|x bar");
        assert_eq!(vim.mode(), ModeKind::Normal);
    }

    #[test]
    fn ccはインデントを残す() {
        let mut vim = Harness::new("a\n  b|c\nd");
        vim.keys("ccx");
        assert_eq!(vim.marked(), "a\n  x|\nd");
        assert_eq!(vim.mode(), ModeKind::Insert);
    }

    #[test]
    fn DとC() {
        let mut vim = Harness::new("ab|cd\ne");
        vim.keys("D");
        assert_eq!(vim.marked(), "a|b\ne");
        vim.keys("0C");
        assert_eq!(vim.marked(), "|\ne");
        assert_eq!(vim.mode(), ModeKind::Insert);
    }

    /// `d$` と `de` と `d0`（`$` は関数名に使えない）
    #[test]
    fn d_とdeとd0() {
        let mut vim = Harness::new("ab|cd ef");
        vim.keys("de");
        assert_eq!(vim.marked(), "ab| ef");
        vim.keys("d0");
        assert_eq!(vim.marked(), "| ef");
        vim.keys("d$");
        assert_eq!(vim.marked(), "|");
    }

    #[test]
    fn dGとdgg() {
        let mut vim = Harness::new("1\n|2\n3");
        vim.keys("dG");
        assert_eq!(vim.marked(), "|1");
        let mut vim2 = Harness::new("1\n2\n|3");
        vim2.keys("dgg");
        assert_eq!(vim2.marked(), "|");
    }

    #[test]
    fn undoとredo() {
        let mut vim = Harness::new("|abc");
        vim.keys("xx");
        assert_eq!(vim.text.as_str(), "c");
        vim.keys("u");
        assert_eq!(vim.text.as_str(), "bc");
        vim.control('r');
        assert_eq!(vim.text.as_str(), "c");
    }

    #[test]
    fn 回数付きペースト() {
        let mut vim = Harness::new("|a\nb");
        vim.keys("yy2p");
        assert_eq!(vim.text.as_str(), "a\na\na\nb");
    }

    #[test]
    fn 最終行の下に行を貼る() {
        let mut vim = Harness::new("|a\nb");
        vim.keys("yyGp");
        assert_eq!(vim.marked(), "a\nb\n|a");
    }
}

mod mode {
    use super::{Harness, charwise, linewise, register_text};
    use crate::vim::{Command, Event, ModeKind, Reaction};

    #[test]
    fn Shiftと矢印でVisualにして選ぶ() {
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
    fn InsertのShiftと矢印は部品に任せる() {
        let mut vim = Harness::insert("a|bc");
        vim.keys("<S-Right>");
        assert!(!vim.last_handled);
        assert_eq!(vim.mode(), ModeKind::Insert);
    }

    #[test]
    fn iとEsc() {
        let mut vim = Harness::new("ab|c");
        vim.keys("ixy<Esc>");
        assert_eq!(vim.marked(), "abx|yc");
        assert_eq!(vim.mode(), ModeKind::Normal);
    }

    #[test]
    fn aとA() {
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
    fn oとOはインデントを引き継ぐ() {
        let mut vim = Harness::new("  a|b\nc");
        vim.keys("o");
        assert_eq!(vim.marked(), "  ab\n  |\nc");
        vim.keys("x<Esc>");
        vim.keys("O");
        assert_eq!(vim.marked(), "  ab\n  |\n  x\nc");
    }

    #[test]
    fn 行頭でEscしてもカーソルはそのまま() {
        let mut vim = Harness::new("a\n|b");
        vim.keys("i<Esc>");
        assert_eq!(vim.marked(), "a\n|b");
    }

    #[test]
    fn CtrlブラケットでもNormalに戻る() {
        let mut vim = Harness::insert("|a");
        vim.control('[');
        assert_eq!(vim.mode(), ModeKind::Normal);
    }

    #[test]
    fn Visualで選択して削除() {
        let mut vim = Harness::new("a|bcd");
        vim.keys("vl");
        assert_eq!(vim.selected_text(), "bc");
        vim.keys("d");
        assert_eq!(vim.marked(), "a|d");
        assert_eq!(vim.mode(), ModeKind::Normal);
        assert_eq!(vim.vim.memory.register, Some(charwise("bc")));
    }

    #[test]
    fn Visualで逆向きに選択してヤンク() {
        let mut vim = Harness::new("abc|d");
        vim.keys("vhh");
        assert_eq!(vim.selected_text(), "bcd");
        vim.keys("y");
        assert_eq!(vim.marked(), "a|bcd");
        assert_eq!(register_text(&vim), Some("bcd"));
    }

    #[test]
    fn Visualでoを押すと端が入れ替わる() {
        let mut vim = Harness::new("a|bcd");
        vim.keys("vlol");
        assert_eq!(vim.selected_text(), "c");
    }

    #[test]
    fn VisualLineで行をヤンクして貼る() {
        let mut vim = Harness::new("a|a\nbb\ncc");
        vim.keys("Vj");
        assert_eq!(vim.selected_text(), "aa\nbb\n");
        vim.keys("y");
        assert_eq!(vim.vim.memory.register, Some(linewise("aa\nbb\n")));
        vim.keys("Gp");
        assert_eq!(vim.text.as_str(), "aa\nbb\ncc\naa\nbb");
    }

    #[test]
    fn VisualLineで削除() {
        let mut vim = Harness::new("a\n|b\nc");
        vim.keys("Vd");
        assert_eq!(vim.marked(), "a\n|c");
    }

    #[test]
    fn Visualでcすると選択を消してInsert() {
        let mut vim = Harness::new("|abc");
        vim.keys("vlcX");
        assert_eq!(vim.marked(), "X|c");
        assert_eq!(vim.mode(), ModeKind::Insert);
    }

    #[test]
    fn vとVの切り替えとEsc() {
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
    fn マウスで選択するとVisualになる() {
        let mut vim = Harness::new("|abcd");
        vim.selection = 1..3;
        vim.handle(Event::SelectionChanged);
        assert_eq!(vim.mode(), ModeKind::Visual);
        let visual = vim.vim.mode.visual().unwrap();
        assert_eq!(visual.anchor, 1);
        assert_eq!(visual.head, 2);
    }

    #[test]
    fn クリックで行末の改行に置いたら丸める() {
        let mut vim = Harness::new("ab|\ncd");
        let reaction = vim.handle(Event::SelectionChanged);
        assert_eq!(reaction, Reaction::Handled(vec![Command::MoveCursor(1)]));
    }
}

mod escape_sequence {
    use super::Harness;
    use crate::vim::{ModeKind, Settings};

    #[test]
    fn jkでNormalに戻る() {
        let mut vim = Harness::insert("ab|c");
        vim.keys_with_interval("xjk", 50);
        assert_eq!(vim.marked(), "ab|xc");
        assert_eq!(vim.mode(), ModeKind::Normal);
        assert!(vim.last_handled);
    }

    #[test]
    fn kjでも戻る() {
        let mut vim = Harness::insert("|");
        vim.keys_with_interval("akj", 50);
        assert_eq!(vim.marked(), "|a");
        assert_eq!(vim.mode(), ModeKind::Normal);
    }

    #[test]
    fn タイムアウトを過ぎたら普通の入力() {
        let mut vim = Harness::insert("|");
        vim.keys_with_interval("j", 0);
        vim.keys_with_interval("k", 201);
        assert_eq!(vim.text.as_str(), "jk");
        assert_eq!(vim.mode(), ModeKind::Insert);
    }

    #[test]
    fn タイムアウトちょうどなら戻る() {
        let mut vim = Harness::insert("|");
        vim.keys("j");
        vim.keys_with_interval("k", 200);
        assert_eq!(vim.text.as_str(), "");
        assert_eq!(vim.mode(), ModeKind::Normal);
    }

    #[test]
    fn シーケンスにない組み合わせ() {
        let mut vim = Harness::insert("|");
        vim.keys("jjk");
        assert_eq!(vim.text.as_str(), "j");
        assert_eq!(vim.mode(), ModeKind::Normal);
        let mut vim2 = Harness::insert("|");
        vim2.keys("jxk");
        assert_eq!(vim2.text.as_str(), "jxk");
        assert_eq!(vim2.mode(), ModeKind::Insert);
    }

    #[test]
    fn 空のシーケンスで無効化() {
        let settings = Settings {
            escape_sequences: Vec::new(),
            ..Settings::default()
        };
        let mut vim = Harness::insert_with_settings("|", settings);
        vim.keys("jk");
        assert_eq!(vim.text.as_str(), "jk");
        assert_eq!(vim.mode(), ModeKind::Insert);
    }

    #[test]
    fn 行頭でjkしてもカーソルは行頭() {
        let mut vim = Harness::insert("a\n|b");
        vim.keys("jk");
        assert_eq!(vim.marked(), "a\n|b");
    }

    #[test]
    fn 他の修飾キーが挟まると取り消す() {
        let mut vim = Harness::insert("|");
        vim.keys("j");
        vim.control('a');
        vim.keys("k");
        assert_eq!(vim.mode(), ModeKind::Insert);
    }
}

mod search {
    use super::Harness;
    use crate::vim::{Command, Event, ModeKind, Prompt, Reaction};

    #[test]
    fn スラッシュ検索とnとN() {
        let mut vim = Harness::new("|foo bar foo baz foo");
        vim.keys("/");
        assert_eq!(vim.mode(), ModeKind::Command);
        assert_eq!(
            vim.others,
            vec![Command::OpenCommandLine(Prompt::SearchForward)]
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
    fn はてな検索は後ろ向き() {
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
    fn インクリメンタル検索で一致を選択する() {
        let mut vim = Harness::new("|abc abd");
        vim.keys("/");
        let reaction = vim.handle(Event::CommandLineChanged("abd"));
        assert_eq!(reaction, Reaction::Handled(vec![Command::Select(4..7)]));
    }

    #[test]
    fn 見つからなければメッセージを出して元の位置() {
        let mut vim = Harness::new("a|bc");
        vim.keys("/");
        vim.command_line("zzz");
        assert_eq!(vim.marked(), "a|bc");
        assert_eq!(vim.messages, vec!["E486: Pattern not found: zzz"]);
    }

    #[test]
    fn キャンセルすると元の位置に戻る() {
        let mut vim = Harness::new("a|bc");
        vim.keys("/");
        vim.handle(Event::CommandLineChanged("c"));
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
    fn 前回の検索がなければエラー() {
        let mut vim = Harness::new("|a");
        vim.keys("n");
        assert_eq!(vim.messages, vec!["E35: No previous regular expression"]);
    }
}

mod ex_command {
    use super::Harness;
    use crate::vim::ex::template_from_vim;
    use crate::vim::{Command, ModeKind, Prompt};

    #[test]
    fn 全体置換() {
        let mut vim = Harness::new("|a-a\nb\na");
        vim.keys(":");
        vim.command_line("%s/a/X/g");
        assert_eq!(vim.text.as_str(), "X-X\nb\nX");
        assert_eq!(vim.messages, vec!["3 substitutions on 2 lines"]);
        assert_eq!(vim.mode(), ModeKind::Normal);
    }

    #[test]
    fn gなしは各行の最初だけ() {
        let mut vim = Harness::new("|a-a\na-a");
        vim.keys(":");
        vim.command_line("%s/a/X/");
        assert_eq!(vim.text.as_str(), "X-a\nX-a");
    }

    #[test]
    fn 現在行と範囲指定() {
        let mut vim = Harness::new("a\n|a\na\na");
        vim.keys(":");
        vim.command_line("s/a/X");
        assert_eq!(vim.text.as_str(), "a\nX\na\na");
        vim.keys(":");
        vim.command_line("3,4s/a/Y/");
        assert_eq!(vim.text.as_str(), "a\nX\nY\nY");
    }

    #[test]
    fn 後方参照と区切り文字() {
        let mut vim = Harness::new("|key=value");
        vim.keys(":");
        vim.command_line(r"s#(\w+)=(\w+)#\2: \1 (&)#");
        assert_eq!(vim.text.as_str(), "value: key (key=value)");
    }

    #[test]
    fn 区切り文字のエスケープ() {
        let mut vim = Harness::new("|a/b");
        vim.keys(":");
        vim.command_line(r"s/\//-/");
        assert_eq!(vim.text.as_str(), "a-b");
    }

    #[test]
    fn 見つからない置換() {
        let mut vim = Harness::new("|abc");
        vim.keys(":");
        vim.command_line("%s/z/y/g");
        assert_eq!(vim.text.as_str(), "abc");
        assert_eq!(vim.messages, vec!["E486: Pattern not found: z"]);
    }

    #[test]
    fn 行番号へ移動() {
        let mut vim = Harness::new("|a\n  b\nc");
        vim.keys(":");
        vim.command_line("2");
        assert_eq!(vim.marked(), "a\n  |b\nc");
    }

    #[test]
    fn 保存と閉じる() {
        let mut vim = Harness::new("|a");
        vim.keys(":");
        vim.command_line("wq");
        assert_eq!(
            vim.others,
            vec![
                Command::OpenCommandLine(Prompt::Ex),
                Command::Write,
                Command::Close
            ]
        );
    }

    #[test]
    fn 未知のコマンド() {
        let mut vim = Harness::new("|a");
        vim.keys(":");
        vim.command_line("foo");
        assert_eq!(vim.messages, vec!["E492: Not an editor command: foo"]);
    }

    #[test]
    fn 置換文字列の変換() {
        assert_eq!(template_from_vim(r"\1-&-\&-$"), r"$1-$0-&-\$");
    }
}

mod external_selection {
    use super::Harness;
    use crate::vim::{Event, ModeKind};

    #[test]
    fn 外から選択したらVisualモード() {
        let mut vim = Harness::new("ab|cdef");
        vim.selection = 2..4;
        vim.handle(Event::SelectionChanged);
        assert_eq!(vim.mode(), ModeKind::Visual);
        let visual = vim.vim.mode.visual().unwrap();
        assert_eq!(visual.anchor, 2);
        assert_eq!(visual.head, 3);
        // Shift + ← で左に広げた
        vim.selection = 1..4;
        vim.handle(Event::SelectionChanged);
        let left = vim.vim.mode.visual().unwrap();
        assert_eq!(left.head, 1, "動いた左端がカーソル側");
        assert_eq!(left.anchor, 3);
    }
}

mod text_object {
    use super::{Harness, charwise, register_text};
    use crate::vim::ModeKind;
    use crate::vim::state::{Operator, Prefix};

    #[test]
    fn diwとdaw() {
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

    #[test]
    fn ciwとyiw() {
        let mut vim = Harness::new("say he|llo!");
        vim.keys("ciwbye<Esc>");
        assert_eq!(vim.text.as_str(), "say bye!");
        let mut vim2 = Harness::new("a.b|cd.e");
        vim2.keys("yiw");
        assert_eq!(vim2.vim.memory.register, Some(charwise("bcd")));
        assert_eq!(vim2.marked(), "a.|bcd.e");
    }

    #[test]
    fn iWは記号を含む() {
        let mut vim = Harness::new("x a.b|-c y");
        vim.keys("diW");
        assert_eq!(vim.marked(), "x | y");
    }

    #[test]
    fn 引用符() {
        let mut vim = Harness::new(r#"f("a|bc", 'd')"#);
        vim.keys(r#"ci"X"#);
        assert_eq!(vim.marked(), r#"f("X|", 'd')"#);
        let mut vim2 = Harness::new(r#"x = "a\"b|c" + y"#);
        vim2.keys(r#"di""#);
        assert_eq!(
            vim2.text.as_str(),
            r#"x = "" + y"#,
            "エスケープされた引用符は飛ばす"
        );
        let mut vim3 = Harness::new(r#"|say "hi" now"#);
        vim3.keys(r#"da""#);
        assert_eq!(
            vim3.text.as_str(),
            "say now",
            "カーソルより後ろの組。a は後ろの空白も含む"
        );
    }

    #[test]
    fn 括弧() {
        let mut vim = Harness::new("f(a, (b|), c)");
        vim.keys("di(");
        assert_eq!(vim.text.as_str(), "f(a, (), c)");
        let mut vim2 = Harness::new("f(a, |(b), c)");
        vim2.keys("da)");
        assert_eq!(vim2.text.as_str(), "f(a, , c)", "開き括弧の上でも使える");
        let mut vim3 = Harness::new("x[1, 2|]");
        vim3.keys("yi]");
        assert_eq!(register_text(&vim3), Some("1, 2"));
    }

    #[test]
    fn 複数行の波括弧は括弧の行を残す() {
        let mut vim = Harness::new("if x {\n    a|\n    b\n}");
        vim.keys("ci{<Esc>");
        assert_eq!(vim.text.as_str(), "if x {\n\n}");
        let mut vim2 = Harness::new("if x {\n    a|\n}");
        vim2.keys("da{");
        assert_eq!(vim2.text.as_str(), "if x ");
    }

    #[test]
    fn 囲む括弧がなければ何もしない() {
        let mut vim = Harness::new("a|bc");
        vim.keys("di(");
        assert_eq!(vim.text.as_str(), "abc");
        let pending = vim.vim.pending;
        assert_eq!(
            pending.operator.map(|(operator, _)| operator),
            None::<Operator>
        );
        assert!(
            !matches!(pending.prefix, Some(Prefix::TextObject(_))),
            "テキストオブジェクトを待っていない"
        );
    }

    #[test]
    fn Visualでテキストオブジェクトを選ぶ() {
        let mut vim = Harness::new("foo b|ar baz");
        vim.keys("viw");
        assert_eq!(vim.selected_text(), "bar");
        let mut vim2 = Harness::new("call(x|y)");
        vim2.keys("vi(d");
        assert_eq!(vim2.text.as_str(), "call()");
        let mut vim3 = Harness::new("a (b|) c");
        vim3.keys("Va(");
        assert_eq!(vim3.mode(), ModeKind::Visual);
        assert_eq!(vim3.selected_text(), "(b)");
    }

    #[test]
    fn WORD移動() {
        let mut vim = Harness::new("|a.b c-d  e");
        vim.keys("W");
        assert_eq!(vim.marked(), "a.b |c-d  e");
        vim.keys("E");
        assert_eq!(vim.marked(), "a.b c-|d  e");
        vim.keys("B");
        assert_eq!(vim.marked(), "a.b |c-d  e");
        vim.keys("dW");
        assert_eq!(vim.text.as_str(), "a.b e");
        let mut vim2 = Harness::new("|a.b c");
        vim2.keys("cWx<Esc>");
        assert_eq!(vim2.text.as_str(), "x c");
    }

    #[test]
    fn アスタリスクとシャープ() {
        let mut vim = Harness::new("|foo food foo");
        vim.keys("*");
        assert_eq!(vim.marked(), "foo food |foo", "単語全体で一致するものだけ");
        vim.keys("n");
        assert_eq!(vim.marked(), "|foo food foo");
        vim.keys("#");
        assert_eq!(vim.marked(), "foo food |foo");
        let mut vim2 = Harness::new("| x");
        vim2.keys("*");
        assert_eq!(vim2.messages, vec!["E348: No string under cursor"]);
    }

    #[test]
    fn 入力途中の表示() {
        let mut vim = Harness::new("|a");
        vim.keys("di");
        assert_eq!(vim.vim.pending_keys(), "di");
    }
}
