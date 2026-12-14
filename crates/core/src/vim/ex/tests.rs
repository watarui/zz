use crate::pattern::{CaseChange, Replacement, ReplacementPiece};

use super::*;

fn lines(current: usize, last: usize) -> Lines {
    Lines {
        marks: Vec::new(),
        current,
        last,
    }
}

#[test]
fn parses_ranges() {
    let parse = |input| ExCommand::parse(input, &lines(2, 9)).ok();
    assert_eq!(parse("3,5d"), Some(ExCommand::Delete(2..5)));
    assert_eq!(parse("%y"), Some(ExCommand::Yank(0..10)));
    assert_eq!(parse(".,$d"), Some(ExCommand::Delete(2..10)));
    assert_eq!(parse("10"), Some(ExCommand::Goto(9)));
    assert_eq!(parse("$"), Some(ExCommand::Goto(9)));
    assert_eq!(parse("5,3d"), Some(ExCommand::Delete(2..5)), "逆順でもよい");
    assert_eq!(parse("'<,'>d"), None, "Visual の選択のマークがなければ不正");
    assert_eq!(parse(""), Some(ExCommand::Nothing));
    assert_eq!(parse("foo"), None);
}

/// `.` `$` `'a` や数のあとに `+2` `-1` `+` を続けてずらせる。`+2` だけなら今の行から。先頭より前へは読まない
#[test]
fn parses_relative_addresses() {
    let parse = |input| ExCommand::parse(input, &lines(4, 9)).ok();
    assert_eq!(parse(".,+2d"), Some(ExCommand::Delete(4..7)));
    assert_eq!(parse("-,+d"), Some(ExCommand::Delete(3..6)));
    assert_eq!(parse("$-1,$d"), Some(ExCommand::Delete(8..10)));
    assert_eq!(parse("2+3d"), Some(ExCommand::Delete(4..5)));
    assert_eq!(parse(".+1-2d"), Some(ExCommand::Delete(3..4)));
    assert_eq!(parse("+"), Some(ExCommand::Goto(5)));
    assert_eq!(parse("-9d"), None, "先頭より前");
}

/// `,` の前後の省いた行番号は今の行。`;` の後ろは前の行番号の行から数え、省いたら前の行番号の行（Neovim と同じ）
#[test]
fn parses_ranges_with_an_omitted_address() {
    let parse = |input| ExCommand::parse(input, &lines(4, 9)).ok();
    assert_eq!(parse(",+1d"), Some(ExCommand::Delete(4..6)));
    assert_eq!(parse(",d"), Some(ExCommand::Delete(4..5)));
    assert_eq!(parse(",$d"), Some(ExCommand::Delete(4..10)));
    assert_eq!(parse("2,d"), Some(ExCommand::Delete(1..5)));
    assert_eq!(parse(",2d"), Some(ExCommand::Delete(1..5)), "逆順でもよい");
    assert_eq!(parse(";+1d"), Some(ExCommand::Delete(4..6)));
    assert_eq!(parse("2;+1d"), Some(ExCommand::Delete(1..3)));
    assert_eq!(parse("2,+1d"), Some(ExCommand::Delete(1..6)));
    assert_eq!(parse("3;d"), Some(ExCommand::Delete(2..3)));
    assert_eq!(parse("'a;+1d"), None, "ない印なら読まない");
}

/// 最後の行を越える範囲は E16。行番号だけなら最後の行へ動く。読めないものは別の誤り
#[test]
fn ranges_beyond_the_last_line_are_invalid_except_for_goto() {
    let parse = |input| ExCommand::parse(input, &lines(0, 2));
    assert_eq!(parse("4d"), Err(ParseError::InvalidRange));
    assert_eq!(parse("m4"), Err(ParseError::InvalidRange));
    assert_eq!(parse("t4"), Err(ParseError::InvalidRange));
    assert_eq!(parse("2,9s/a/b/"), Err(ParseError::InvalidRange));
    assert_eq!(
        parse("3d"),
        Ok(ExCommand::Delete(2..3)),
        "最後の行までならよい"
    );
    assert_eq!(parse("99"), Ok(ExCommand::Goto(2)));
    assert_eq!(parse("4foo"), Err(ParseError::Unknown));
    assert_eq!(parse("'<,'>d"), Err(ParseError::MarkNotSet));
}

/// 範囲を受けないコマンド（`:` の候補の一覧の `Ranged::Without` の行）に範囲を付けたら E481 で断る。最後の行を
/// 越える範囲でも E481 が先（Neovim 0.13 と同じ）。一覧の行の全部は `catalog_tests.rs` が確かめる
#[test]
fn a_range_on_a_command_that_takes_none_is_refused() {
    let parse = |input| ExCommand::parse(input, &lines(0, 3));
    assert_eq!(parse("1,2noh"), Err(ParseError::NoRangeAllowed));
    assert_eq!(parse("1,2e!"), Err(ParseError::NoRangeAllowed));
    assert_eq!(parse("2set ic"), Err(ParseError::NoRangeAllowed));
    assert_eq!(parse("%reg"), Err(ParseError::NoRangeAllowed));
    assert_eq!(parse("1,2wa"), Err(ParseError::NoRangeAllowed));
    assert_eq!(parse("1,2q!"), Err(ParseError::NoRangeAllowed));
    assert_eq!(parse("2,1noh"), Err(ParseError::NoRangeAllowed));
    assert_eq!(parse("1,9noh"), Err(ParseError::NoRangeAllowed));
    assert_eq!(parse("noh"), Ok(ExCommand::NoHighlight));
    assert_eq!(parse("1,2d"), Ok(ExCommand::Delete(0..2)));
}

/// 範囲を付けた名前のない `:w` `:wq` `:x` は、一部の行なら E140 で断る（`!` を付けても。範囲の行だけを書く処理は
/// ない）。テキスト全体の範囲（`:%w`）なら範囲のないときと同じに書く。最後の行を越える範囲は E16 が先（Neovim 0.13 と同じ）
#[test]
fn a_partial_range_on_a_write_is_refused() {
    let parse = |input| ExCommand::parse(input, &lines(0, 3));
    assert_eq!(parse("1,2w"), Err(ParseError::PartialWrite));
    assert_eq!(parse("1,2w!"), Err(ParseError::PartialWrite));
    assert_eq!(parse("2write"), Err(ParseError::PartialWrite));
    assert_eq!(parse("1,2wq"), Err(ParseError::PartialWrite));
    assert_eq!(parse("1,2x"), Err(ParseError::PartialWrite));
    assert_eq!(parse("1,9w"), Err(ParseError::InvalidRange));
    assert_eq!(parse("%w"), Ok(ExCommand::Write(Overwrite::Unforced)));
    assert_eq!(parse("1,$w!"), Ok(ExCommand::Write(Overwrite::Forced)));
    assert_eq!(parse("%wq"), Ok(ExCommand::WriteQuit(Overwrite::Unforced)));
    assert_eq!(parse("%x"), Ok(ExCommand::Exit(Overwrite::Unforced)));
}

/// 印（`'a`）の行を範囲に使える。ない印なら読まない
#[test]
fn parses_ranges_with_marks() {
    let with_marks = Lines {
        marks: vec![('a', 1), ('b', 3)],
        ..lines(0, 9)
    };
    let parse = |input| ExCommand::parse(input, &with_marks).ok();
    assert_eq!(parse("'ad"), Some(ExCommand::Delete(1..2)));
    assert_eq!(parse("'b,'ad"), Some(ExCommand::Delete(1..4)));
    assert_eq!(parse("'zd"), None);
}

/// 直前の Visual モードの選択のマーク（`'<` `'>`）も、ほかのマークと同じく範囲と行き先に使える（Visual モードから
/// 開いた `:` が入れる `'<,'>` も同じに読む）
#[test]
fn parses_ranges_with_visual_marks() {
    let with_marks = Lines {
        marks: vec![('<', 1), ('>', 3)],
        ..lines(0, 9)
    };
    let parse = |input| ExCommand::parse(input, &with_marks).ok();
    assert_eq!(parse("'<,'>d"), Some(ExCommand::Delete(1..4)));
    assert_eq!(parse("'<d"), Some(ExCommand::Delete(1..2)));
    assert_eq!(parse("'>d"), Some(ExCommand::Delete(3..4)));
    assert_eq!(parse("'>+1d"), Some(ExCommand::Delete(4..5)));
    assert_eq!(parse("m'>"), Some(ExCommand::Move { lines: 0..1, to: 4 }));
}

/// 範囲に付いていないマークを使うと E20（Neovim と同じく、コマンドを読む前に範囲で断る）。行き先のマークは
/// 読めないコマンド
#[test]
fn a_range_with_a_mark_that_is_not_set_is_refused_as_such() {
    let parse = |input| ExCommand::parse(input, &lines(2, 9));
    assert_eq!(parse("'<,'>d"), Err(ParseError::MarkNotSet));
    assert_eq!(parse("'<d"), Err(ParseError::MarkNotSet));
    assert_eq!(parse("'>"), Err(ParseError::MarkNotSet));
    assert_eq!(parse("'zd"), Err(ParseError::MarkNotSet));
    assert_eq!(parse(".,'zd"), Err(ParseError::MarkNotSet));
    assert_eq!(parse("'z;+1d"), Err(ParseError::MarkNotSet));
    assert_eq!(parse("'z+1d"), Err(ParseError::MarkNotSet));
    assert_eq!(parse("'zfoo"), Err(ParseError::MarkNotSet));
    assert_eq!(parse("-9d"), Err(ParseError::Unknown), "先頭より前");
    assert_eq!(parse("m'z"), Err(ParseError::Unknown));
}

/// 元に戻す・やり直す・検索の強調を消す（短い名前でも長い名前でも）。元に戻すに回数は付けられない
#[test]
fn parses_undo_redo_and_nohlsearch() {
    let parse = |input| ExCommand::parse(input, &lines(0, 0)).ok();
    for name in ["u", "undo"] {
        assert_eq!(parse(name), Some(ExCommand::Undo), "{name}");
    }
    for name in ["red", "redo"] {
        assert_eq!(parse(name), Some(ExCommand::Redo), "{name}");
    }
    // `:noh` から `:nohlsearch` までのどの長さでも
    for end in "noh".len()..="nohlsearch".len() {
        let name = &"nohlsearch"[..end];
        assert_eq!(parse(name), Some(ExCommand::NoHighlight), "{name}");
    }
    for name in ["no", "nohx", "nohlsearchx", "noh 1"] {
        assert_eq!(parse(name), None, "{name}");
    }
    assert_eq!(parse("u 2"), None);
}

/// 動かせないものは読まない（`:g` は行を消すことしかできない。`:e` はファイル名が要る）
#[test]
fn refuses_commands_it_cannot_run() {
    let parse = |input| ExCommand::parse(input, &lines(0, 3)).ok();
    // `:g` の中の `:g`（E147）と、読めないコマンドを続けた `:g` も読まない
    for input in [
        "g/a/p",
        "g/a/g/b/d",
        "g/a/v/b/s/x/y/",
        "g/a/",
        "g/a/zzz",
        "e",
        "edit",
    ] {
        assert_eq!(parse(input), None, ":{input}");
    }
}

/// `:g` のあとのコマンド。`d` は行をまとめて消し、`norm` は Shell に、ほかは行ごとに読み直す
#[test]
fn global_takes_any_command_but_another_global() {
    let parse = |input| ExCommand::parse(input, &lines(0, 3)).ok();
    let global = |matching, command| {
        Some(ExCommand::Global {
            lines: 0..4,
            pattern: "a".into(),
            matching,
            command,
        })
    };
    assert_eq!(
        parse("g/a/s/x/y/"),
        global(Matching::Matching, GlobalCommand::Ex("s/x/y/".into()))
    );
    assert_eq!(
        parse("v/a/ m0"),
        global(Matching::NonMatching, GlobalCommand::Ex("m0".into()))
    );
    assert_eq!(
        parse("g!/a/norm A;"),
        global(Matching::NonMatching, GlobalCommand::Normal("A;".into()))
    );
    assert!(matches!(
        parse("g/a/delete"),
        Some(ExCommand::DeleteMatching { .. })
    ));
}

/// `:g` の中のコマンドは、印の行ごとにその行から読み直すので、`:g` を打った行（最後の行・先頭の行）から範囲や
/// 行き先が外れても断らない
#[test]
fn global_does_not_read_its_command_from_the_cursor_line() {
    let global = |command| {
        Some(ExCommand::Global {
            lines: 0..4,
            pattern: "x".into(),
            matching: Matching::Matching,
            command,
        })
    };
    let on_last = |input| ExCommand::parse(input, &lines(3, 3)).ok();
    let on_first = |input| ExCommand::parse(input, &lines(0, 3)).ok();
    assert_eq!(on_last("g/x/m+1"), global(GlobalCommand::Ex("m+1".into())));
    assert_eq!(
        on_last("g/x/.,+1d"),
        global(GlobalCommand::Ex(".,+1d".into()))
    );
    assert_eq!(on_first("g/x/m-2"), global(GlobalCommand::Ex("m-2".into())));
    assert_eq!(on_first("g/x/-2d"), global(GlobalCommand::Ex("-2d".into())));
    assert_eq!(
        on_last("g/x/.+1norm A;"),
        global(GlobalCommand::Normal("A;".into()))
    );
    assert_eq!(on_last("g/x/.+1g/y/s/a/b/"), None, "`:g` の中の `:g`");
    assert_eq!(on_last("g/x/+1zzz"), None);
}

/// `:` の候補のうち、引数を続けて打たないものは、そのまま実行できる（候補と読み取りが食い違わない）
#[test]
fn every_catalog_entry_without_an_argument_parses() {
    let entries = crate::vim::ex_catalog::EX_COMMANDS
        .iter()
        .filter(|entry| entry.argument.is_none());
    for entry in entries {
        assert!(
            ExCommand::parse(entry.name, &lines(0, 20)).is_ok(),
            "{}",
            entry.name
        );
    }
}

#[test]
fn parses_tab_commands() {
    let parse = |input| ExCommand::parse(input, &lines(0, 0)).ok();
    let tabs = |request| Some(ExCommand::Tabs(request));
    assert_eq!(parse("ls"), tabs(TabRequest::List));
    assert_eq!(parse("buffers"), tabs(TabRequest::List));
    assert_eq!(parse("bn"), tabs(TabRequest::Next));
    assert_eq!(parse("tabn"), tabs(TabRequest::Next));
    assert_eq!(parse("bp"), tabs(TabRequest::Previous));
    assert_eq!(
        parse("b 3"),
        tabs(TabRequest::Go(2)),
        "0 始まりの位置にする"
    );
    assert_eq!(parse("tabn 1"), tabs(TabRequest::Go(0)));
    assert_eq!(parse("b 0"), None);
    assert_eq!(parse("b#"), tabs(TabRequest::Alternate));
    assert_eq!(parse("b #"), tabs(TabRequest::Alternate));
    assert_eq!(parse("e#"), tabs(TabRequest::Alternate));
    assert_eq!(parse("edit #"), tabs(TabRequest::Alternate));
    assert_eq!(parse("enew"), tabs(TabRequest::New));
    assert_eq!(parse("tabnew"), tabs(TabRequest::New));
    assert_eq!(
        parse("e ~/memo.txt"),
        tabs(TabRequest::Edit("~/memo.txt".into()))
    );
    assert_eq!(
        parse("tabe a b.md"),
        tabs(TabRequest::Edit("a b.md".into()))
    );
    assert_eq!(parse("bd"), Some(ExCommand::Quit));
}

/// `:tabstyle` は引数なしなら次のスタイルへ、名前があればそのスタイル。知らない名前は読めない
#[test]
fn parses_tabstyle() {
    let parse = |input| ExCommand::parse(input, &lines(0, 0)).ok();
    let style = |style| Some(ExCommand::Tabs(TabRequest::Style(style)));
    assert_eq!(parse("tabstyle"), style(None));
    assert_eq!(parse("tabstyle full"), style(Some(TabStyle::Full)));
    assert_eq!(parse("tabstyle flexible"), style(Some(TabStyle::Flexible)));
    assert_eq!(parse("tabstyle  minimal "), style(Some(TabStyle::Minimal)));
    assert_eq!(parse("tabstyle wide"), None);
}

/// `:help` `:h` はキーの一覧を開く（`:help dd` の項目は見ない）
#[test]
fn parses_help() {
    let parse = |input| ExCommand::parse(input, &lines(0, 0)).ok();
    let help = Some(ExCommand::Tabs(TabRequest::Keys));
    assert_eq!(parse("help"), help);
    assert_eq!(parse("h"), help);
    assert_eq!(parse("help dd"), help);
}

#[test]
fn reads_the_replacement_string() {
    use ReplacementPiece::{Case, Group, Text};
    let read = |text| replacement_from_vim(text);
    let pieces = |pieces| Replacement::from_pieces(pieces);
    assert_eq!(
        read(r"\1-&"),
        pieces(vec![Group(1), Text("-".into()), Group(0)])
    );
    assert_eq!(read(r"\&$"), pieces(vec![Text("&$".into())]));
    assert_eq!(read(r"a\nb\t\r"), pieces(vec![Text("a\nb\t\n".into())]));
    assert_eq!(read(r"\\"), pieces(vec![Text(r"\".into())]));
    assert_eq!(read("x\\"), pieces(vec![Text(r"x\".into())]), "末尾の \\");
    assert_eq!(
        read(r"\12"),
        pieces(vec![Group(1), Text("2".into())]),
        "数字は 1 桁"
    );
    assert_eq!(
        read(r"\u\l\U\L\e\Ex"),
        pieces(vec![
            Case(CaseChange::UpperNext),
            Case(CaseChange::LowerNext),
            Case(CaseChange::Upper),
            Case(CaseChange::Lower),
            Case(CaseChange::End),
            Case(CaseChange::End),
            Text("x".into()),
        ])
    );
    assert_eq!(read(""), pieces(Vec::new()));
}

#[test]
fn parses_substitute() {
    let substitute = Substitute::parse("/a\\/b/c/gI", 0..1);
    assert_eq!(
        substitute,
        Some(Substitute {
            lines: 0..1,
            pattern: "a/b".into(),
            replacement: "c".into(),
            occurrences: Occurrences::All,
            case: Some(crate::pattern::CaseSensitivity::Sensitive),
        })
    );
    assert_eq!(
        Substitute::parse("//c/", 0..1).map(|substitute| substitute.pattern),
        Some("".into()),
        "空のパターンは直前の検索のパターン（実行するときに決める）"
    );
    assert_eq!(
        Substitute::parse("/a/b\\/c/", 0..1).map(|substitute| substitute.replacement),
        Some("b\\/c".into()),
        "区切りの前の `\\` は置換文字列に残す"
    );
    assert_eq!(Substitute::parse("/a/b/x", 0..1), None, "知らないフラグ");
    assert_eq!(
        Substitute::parse("/a/b/g/", 0..1),
        None,
        "フラグのあとの区切りは不正（Vim と同じ）"
    );
    assert_eq!(
        Substitute::parse(" /a/b/", 0..1).map(|substitute| substitute.pattern),
        Some("a".into()),
        "区切りの前の空白は飛ばす"
    );
    assert_eq!(Substitute::parse("  ", 0..1), None);
    // 英数字と `\` は区切りにできない（Vim でも `:s1a1b1` は回数の指定、`:s\` は前のパターンを使う別の書き方）
    assert_eq!(Substitute::parse("1a1b1", 0..1), None);
    assert_eq!(Substitute::parse(r"\a\b\", 0..1), None);
}

/// 利用者が打つものなので、どんな文字列でも落ちない（読めなければ `ParseError`）。
/// 範囲・コマンド名・区切りになる文字に寄せて作る
mod never_panics {
    use super::*;
    use proptest::prelude::*;

    fn ex_input() -> impl Strategy<Value = String> {
        let piece = prop_oneof![
            Just("%".to_string()),
            Just(".".to_string()),
            Just("$".to_string()),
            Just(",".to_string()),
            Just(";".to_string()),
            Just("'a".to_string()),
            Just("'<".to_string()),
            Just("+".to_string()),
            Just("-".to_string()),
            Just("!".to_string()),
            Just("/".to_string()),
            Just("\\".to_string()),
            Just(" ".to_string()),
            Just("&&".to_string()),
            Just("18446744073709551616".to_string()),
            prop::sample::select(vec![
                "s", "g", "v", "d", "y", "j", "m", "t", "sort", "retab", "norm", "r", "w", "q",
                "e", "b", "set", "noh", ">", "<", "ts=", "tw=", "wrap",
            ])
            .prop_map(str::to_string),
            "[0-9]{1,3}",
            "[a-zé表]{1,3}",
            any::<char>().prop_map(String::from),
        ];
        proptest::collection::vec(piece, 0..12).prop_map(|pieces| pieces.concat())
    }

    proptest! {
        #[test]
        fn ex_command_parse_never_panics(
            input in ex_input(),
            current in 0usize..20,
            last in 0usize..20,
        ) {
            let lines = Lines {
                marks: vec![('a', current / 2)],
                current: current.min(last),
                last,
            };
            let _ = ExCommand::parse(&input, &lines);
        }
    }
}
