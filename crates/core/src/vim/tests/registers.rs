//! レジスタ（`"a`〜`"z`・`"A`〜`"Z`・`"0`・`"1`〜`"9`・`"-`・`"_`・`"+`・読むだけの `".` `":` `"/` `"%`）。期待値は Neovim（`nvim --clean --headless`）で
//! 確かめた。

use crate::text::TextSource as _;
use proptest::prelude::*;

use super::Harness;
use crate::config::ClipboardSync;
use crate::pattern::Direction;
use crate::vim::effect::VimEffect;
use crate::vim::state::{
    Highlight, LastSearch, Register, RegisterKind, RegisterName, Registers, Removal, SearchSource,
    Taken, VimSearchReading,
};

/// （前のテキスト, キー, あとのテキスト）。カーソルは `|`
const CASES: &[(&str, &str, &str)] = &[
    // 名前のレジスタに書いたものは、名前のないレジスタにも入る（`p` で貼れる）
    ("|foo\nbar\nbaz", "\"ayyjp", "foo\nbar\n|foo\nbaz"),
    // ほかで消しても、名前のレジスタは変わらない
    ("|foo\nbar\nbaz", "\"ayyjdd\"ap", "foo\nbaz\n|foo"),
    // `"0` は名前を付けずにヤンクしたもの（消しても変わらない）
    ("|foo\nbar\nbaz", "yyjdd\"0p", "foo\nbaz\n|foo"),
    (
        "|foo bar\nbaz qux\nend",
        "yyj\"add\"0p",
        "foo bar\nend\n|foo bar",
    ),
    // 名前を付けたヤンクは `"0` を変えない
    (
        "|foo bar\nbaz qux\nend",
        "\"addyy\"ap",
        "baz qux\n|foo bar\nend",
    ),
    // 大文字は後ろに足す。どちらかが行単位なら行単位
    (
        "|foo\nbar\nbaz",
        "\"ayyj\"Ayy\"ap",
        "foo\nbar\n|foo\nbar\nbaz",
    ),
    (
        "|foo\nbar\nbaz",
        "\"ayiwj\"Ayy\"ap",
        "foo\nbar\n|foo\nbar\nbaz",
    ),
    (
        "|foo\nbar\nbaz",
        "\"ayyj\"Ayiw\"ap",
        "foo\nbar\n|foo\nbar\nbaz",
    ),
    ("|foo bar\nbaz", "\"ayiww\"Ayiw\"aP", "foo fooba|rbar\nbaz"),
    // `"_` は何も覚えない（名前のないレジスタもそのまま）
    ("|foo bar\nbaz", "\"ayy\"_ddp", "baz\n|foo bar"),
    ("|foo bar\nbaz", "yiwj\"_ddP", "fo|ofoo bar"),
    ("|foo bar\nbaz qux\nend", "\"_yyp", "|foo bar\nbaz qux\nend"),
    ("|foo bar\nbaz", "\"_p", "|foo bar\nbaz"),
    // 回数は `"a` の前でも後ろでもよい
    ("|foo\nbar\nbaz", "2\"ayyG\"Ap", "foo\nbar\nbaz\n|foo\nbar"),
    ("|foo\nbar\nbaz", "\"a2yyG\"\"p", "foo\nbar\nbaz\n|foo\nbar"),
    // オペレータ・`x` `D` `c` も選んだレジスタへ
    (
        "|foo bar\nbaz qux\nend",
        "\"a3xj\"ap",
        " bar\nbfo|oaz qux\nend",
    ),
    (
        "|foo bar\nbaz qux\nend",
        "l\"aDj\"ap",
        "f\nboo ba|raz qux\nend",
    ),
    (
        "|foo bar\nbaz qux\nend",
        "\"acwX<Esc>j\"aP",
        "X bar\nfo|obaz qux\nend",
    ),
    ("|foo bar\nbaz qux\nend", "\"adwP", "foo| bar\nbaz qux\nend"),
    // `.` は同じレジスタに（大文字なら足し続ける）
    ("|foo bar\nbaz qux\nend", "\"addj.\"ap", "baz qux\n|end"),
    (
        "|foo bar\nbaz qux\nend",
        "\"Add.\"ap",
        "end\n|foo bar\nbaz qux",
    ),
    // Visual でも選べる。Visual の `p` で置き換えた文字列は名前のないレジスタへ
    (
        "|foo bar\nbaz qux\nend",
        "v\"ayj\"aP",
        "foo bar\n|fbaz qux\nend",
    ),
    ("|foo bar\nbaz qux\nend", "V\"adp", "baz qux\n|foo bar\nend"),
    ("|foo bar\nbaz", "\"ayiwwyiwviw\"ap", "foo fo|o\nbaz"),
    // Esc で選んだレジスタを捨てる
    (
        "|foo bar\nbaz qux\nend",
        "\"a<Esc>yyjp",
        "foo bar\nbaz qux\n|foo bar\nend",
    ),
];

#[test]
fn behaves_like_neovim() {
    for (before, keys, after) in CASES {
        let mut vim = Harness::new(before);
        vim.keys(keys);
        assert_eq!(vim.marked(), *after, "{keys:?} on {before:?}");
    }
}

/// テキストが空（`""`）なら、`d` はレジスタを変えない（Neovim は行のないバッファでは何もしない）。改行だけの
/// テキストは空の行が 1 つあるので、行単位の `d` は空の行をレジスタに入れる
#[test]
fn deleting_lines_in_an_empty_text_leaves_the_registers() {
    for (before, keys, after) in [
        ("|a", "ddddp", "\n|a"),
        ("|a", "dd:d<CR>p", "\n|a"),
        ("|a", "ddVdp", "\n|a"),
        ("|a\nb", "dddddd\"2p", "\n|a"),
        ("|a", "dd\"bdd\"bp", "|"),
        ("|a", "ddxp", "\n|a"),
        ("|a", "dddwp", "\n|a"),
        ("|a", "ddDp", "\n|a"),
        ("|a", "ddd$p", "\n|a"),
        ("|a", "ddvdp", "\n|a"),
        ("|a", "dddjp", "\n|a"),
        ("|a", "dd2ddp", "\n|a"),
    ] {
        let mut vim = Harness::new(before);
        vim.keys(keys);
        assert_eq!(vim.marked(), after, "{keys:?} on {before:?}");
    }
    // ほかのキーで 1 行だけの行を空にしたあとも同じ（Neovim は空の 1 行をレジスタに入れて `p` で空の行を貼る。
    // キーの一覧の、空のテキストの項目）
    let mut vim = Harness::new("|a");
    vim.keys("xddp");
    assert_eq!(vim.marked(), "|a");
}

fn named(vim: &Harness, letter: char) -> Option<&str> {
    vim.vim
        .memory
        .registers
        .named
        .get(&letter)
        .map(|register| register.text.as_str())
}

/// 空のレジスタを貼ると E353（マクロも止まる）。`"_` は何も言わない
#[test]
fn putting_an_empty_register_fails() {
    let mut vim = Harness::new("|foo");
    vim.keys("\"bp");
    assert_eq!(vim.marked(), "|foo");
    assert_eq!(vim.messages, ["E353: Nothing in register b"]);
    assert!(vim.vim.failed);
    let mut vim = Harness::new("|foo");
    vim.keys("\"Bp");
    assert_eq!(vim.messages, ["E353: Nothing in register b"]);
    let mut vim = Harness::new("|foo");
    vim.keys("p");
    assert_eq!(vim.messages, ["E353: Nothing in register \""]);
    let mut vim = Harness::new("|foo");
    vim.keys("\"_p");
    assert_eq!(vim.messages, Vec::<String>::new());
}

/// Visual モードで空のレジスタを貼ると、E353 を知らせて選んだ文字列を残す（Neovim は選択を消してから E353）
#[test]
fn putting_an_empty_register_over_a_selection_keeps_the_text() {
    for keys in ["vl\"bp", "Vl\"bP", "<C-v>jl\"bp"] {
        let mut vim = Harness::new("a|bcd\nef");
        vim.keys(keys);
        assert_eq!(vim.text().whole(), "abcd\nef", "{keys}");
        assert_eq!(vim.messages, ["E353: Nothing in register b"], "{keys}");
        assert!(vim.vim.failed, "{keys}");
        assert!(vim.mode().is_visual(), "{keys}");
    }
}

/// まだ何も入力していない `".` を Visual モードで貼っても、E29 を知らせて選んだ文字列を残す（行単位でも。ほかの
/// 空のレジスタと同じ。Neovim は行単位なら行を消してから E29）
#[test]
fn putting_an_empty_dot_register_over_a_selection_keeps_the_text() {
    for keys in ["v\".p", "V\".p", "Vj\".P", "V\".gp"] {
        let mut vim = Harness::new("a|bcd\nef");
        vim.keys(keys);
        assert_eq!(vim.text().whole(), "abcd\nef", "{keys}");
        assert_eq!(vim.messages, ["E29: No inserted text yet"], "{keys}");
        assert!(vim.vim.failed, "{keys}");
        assert!(vim.mode().is_visual(), "{keys}");
    }
}

/// zz が持たないレジスタ（`"#` `"=`）は、貼らずに E354 を知らせる（別のものを貼らない）。
/// 書くときは知らせて、名前を付けなかったときと同じに書く（消したものを失わない）。Vim にもない名前は Vim と同じく
/// `"` ごと捨てる。読むだけのレジスタ（`".` `":` `"/` `"%`）は、空なら E29・E30・E35・E32 を知らせる
#[test]
fn unsupported_registers_fail_loudly() {
    for (key, message) in [
        ('.', "E29: No inserted text yet"),
        (':', "E30: No previous command line"),
        ('/', "E35: No previous regular expression"),
        ('%', "E32: No file name"),
    ] {
        let mut vim = Harness::new("|foo\nbar");
        vim.keys("yy");
        vim.keys(&format!("\"{key}p"));
        assert_eq!(vim.marked(), "|foo\nbar", "{key}");
        assert_eq!(vim.messages, [message]);
        assert!(vim.vim.failed);
    }
    for key in ['#', '='] {
        let mut vim = Harness::new("|foo\nbar");
        vim.keys("yy");
        vim.keys(&format!("\"{key}p"));
        assert_eq!(vim.marked(), "|foo\nbar", "{key}");
        assert_eq!(
            vim.messages,
            [format!("E354: Invalid register name: '{key}'")]
        );
        assert!(vim.vim.failed);
        // Insert モードの `Ctrl-R` も同じ（Neovim の `Ctrl-R =` は式を聞く）
        let mut vim = Harness::new("|foo\nbar");
        vim.keys(&format!("yyi<C-r>{key}x<Esc>"));
        assert_eq!(vim.marked(), "|xfoo\nbar", "{key}");
        assert_eq!(
            vim.messages,
            [format!("E354: Invalid register name: '{key}'")]
        );
    }
    let mut vim = Harness::new("|foo\nbar");
    vim.keys("\"#ddp\"1p");
    assert_eq!(vim.marked(), "bar\nfoo\n|foo");
    assert_eq!(vim.messages, ["E354: Invalid register name: '#'"]);
    // Vim にもない名前（`"?`）は捨て、続く `p` はふつうの `p`（Neovim と同じ）
    let mut vim = Harness::new("|foo\nbar");
    vim.keys("yy\"?p");
    assert_eq!(vim.marked(), "foo\n|foo\nbar");
    // オペレータのあとの `"` は打ちかけごと捨てる（`d"ad` の `ad` は `a` で入って `d` を打つ。Neovim と同じ）
    let mut vim = Harness::new("|foo\nbar");
    vim.keys("d\"ad<Esc>");
    assert_eq!(vim.marked(), "f|doo\nbar");
}

/// `"+` `"*` は OS のクリップボード。設定でつないでいなくても、書けば必ずクリップボードに書き、読めば
/// 最後に知らされた中身を貼る
#[test]
#[expect(
    clippy::single_range_in_vec_init,
    reason = "コピーした範囲が 1 つだけの期待値を書く"
)]
fn plus_register_is_the_clipboard_even_when_not_synced() {
    let settings = crate::vim::Settings {
        clipboard: crate::config::ClipboardSync::Never,
        ..crate::vim::Settings::default()
    };
    let mut vim = Harness::with_settings("|foo\nbar", settings);
    vim.keys("yy");
    assert_eq!(vim.others, Vec::new(), "つないでいなければ書かない");
    vim.keys("\"+yy");
    assert_eq!(
        vim.others,
        [VimEffect::CopyToClipboard {
            text: "foo\n".into(),
            from: vec![0..4],
        }]
    );
    vim.keys("j\"*yy");
    assert_eq!(vim.others.len(), 2);
    // ほかのアプリでコピーしたものは `"+` で貼れる（つないでいないので `p` は自分のヤンクのまま）
    vim.handle(crate::vim::Event::ClipboardRead("elsewhere".into()));
    vim.keys("\"+P");
    assert_eq!(vim.marked(), "foo\nelsewher|ebar");
    // `"*yy` で名前のないレジスタも `bar` になっている
    vim.keys("p");
    assert_eq!(vim.marked(), "foo\nelsewherebar\n|bar");
}

/// 名前を付けて書くと、OS のクリップボードには書かない（Vim の `clipboard=unnamedplus` と同じ）
#[test]
fn named_registers_do_not_touch_the_clipboard() {
    let mut vim = Harness::new("|foo\nbar");
    vim.keys("\"ayy\"bdd\"0yy");
    assert_eq!(vim.others, Vec::new());
    assert_eq!(named(&vim, 'a'), Some("foo\n"));
    assert_eq!(named(&vim, 'b'), Some("foo\n"));
    vim.keys("yy");
    assert_eq!(vim.others.len(), 1);
}

/// 打ちかけのレジスタはステータスバーに出る（`"a2d`）
#[test]
fn pending_register_is_shown() {
    let mut vim = Harness::new("|foo\nbar");
    vim.keys("\"");
    assert_eq!(vim.vim.pending.keys_typed(), "\"");
    vim.keys("A2d");
    assert_eq!(vim.vim.pending.keys_typed(), "\"A2d");
}

#[test]
fn register_names_round_trip_through_their_keys() {
    for key in ['"', 'a', 'z', 'A', 'Z', '0', '1', '9', '-', '_', '+'] {
        let name = RegisterName::parse(key).unwrap();
        assert_eq!(name.key(), key);
    }
    assert_eq!(RegisterName::parse('*'), Some(RegisterName::Clipboard));
    assert_eq!(RegisterName::parse('5'), Some(RegisterName::Numbered('5')));
    for key in ['.', ':', '/', '%'] {
        let name = RegisterName::parse(key).unwrap();
        assert_eq!(name, RegisterName::ReadOnly(key));
        assert_eq!(name.key(), key);
    }
    for key in ['#', '='] {
        assert_eq!(
            RegisterName::parse(key),
            Some(RegisterName::Unsupported(key))
        );
    }
    for key in ['?', '!', ' ', 'あ'] {
        assert_eq!(RegisterName::parse(key), None, "{key}");
    }
}

fn register(text: &str, kind: RegisterKind) -> Register {
    Register {
        text: text.to_string(),
        kind,
    }
}

#[test]
fn appending_joins_lines_when_either_side_is_linewise() {
    let chars = |text| register(text, RegisterKind::Charwise);
    let lines = |text| register(text, RegisterKind::Linewise);
    assert_eq!(chars("foo").appended(chars("bar")), chars("foobar"));
    assert_eq!(chars("foo").appended(lines("bar\n")), lines("foo\nbar\n"));
    assert_eq!(lines("foo\n").appended(chars("bar")), lines("foo\nbar\n"));
    assert_eq!(lines("foo\n").appended(lines("bar\n")), lines("foo\nbar\n"));
    let block = register("a\nb", RegisterKind::Blockwise);
    assert_eq!(
        block.appended(chars("c")),
        register("a\nb\nc", RegisterKind::Blockwise)
    );
}

fn any_kind() -> impl Strategy<Value = RegisterKind> {
    prop_oneof![
        Just(RegisterKind::Charwise),
        Just(RegisterKind::Linewise),
        Just(RegisterKind::Blockwise),
    ]
}

fn any_register() -> impl Strategy<Value = Register> {
    ("[a-z \\n]{1,8}", any_kind()).prop_map(|(text, kind)| Register { text, kind })
}

fn any_name() -> impl Strategy<Value = Option<RegisterName>> {
    prop_oneof![
        Just(None),
        "[\"a-zA-Z0-9_+*.:/%#=-]".prop_map(|key| RegisterName::parse(key.chars().next().unwrap())),
    ]
}

/// 行の並び（空でない行を 1〜6 行）
fn any_lines() -> impl Strategy<Value = Vec<String>> {
    prop::collection::vec("[a-z]{1,4}( [a-z]{1,4})?", 1..6)
}

proptest! {
    /// 書いた名前から読めば、書いたもの（大文字なら前の中身に足したもの）が返る。名前のないレジスタも同じ中身。
    /// `"_` はどれも変えない
    #[test]
    fn written_registers_read_back(
        before in prop::collection::vec((any_name(), any_register()), 0..5),
        name in any_name(),
        register in any_register(),
        taken in prop_oneof![
            Just(Taken::Yank),
            Just(Taken::Delete(Removal::LINES)),
            Just(Taken::Delete(Removal::in_line(false))),
            Just(Taken::Delete(Removal::in_line(true))),
        ],
        sync in prop_oneof![
            Just(ClipboardSync::Always),
            Just(ClipboardSync::Yank),
            Just(ClipboardSync::Never),
        ],
    ) {
        let mut registers = Registers::default();
        for (name, register) in before {
            registers.write(name, register, Taken::Yank, ClipboardSync::Always);
        }
        let old = registers.clone();
        let copied = registers.write(name, register.clone(), taken, sync);
        let yank = taken == Taken::Yank;
        // つなぐ設定でも、`yank` なら削除したものは書かない
        let sync = match sync {
            ClipboardSync::Always => true,
            ClipboardSync::Yank => yank,
            ClipboardSync::Never => false,
        };
        if matches!(name, Some(RegisterName::BlackHole | RegisterName::ReadOnly(_))) {
            prop_assert_eq!(&registers, &old);
            prop_assert_eq!(copied, None);
            return Ok(());
        }
        let expected = match name {
            Some(RegisterName::Append(letter)) => match old.named.get(&letter) {
                Some(previous) => previous.clone().appended(register.clone()),
                None => register.clone(),
            },
            _ => register.clone(),
        };
        // zz が持たないレジスタからは読めない（書いたものは名前のないレジスタへ）。番号のレジスタに入れて
        // ずらしたら、1 つ後ろへ動いている（下で確かめる）
        let moved = matches!(name, Some(RegisterName::Numbered(_)))
            && matches!(taken, Taken::Delete(removal) if removal.numbered);
        if !matches!(name, Some(RegisterName::Unsupported(_))) && !moved {
            prop_assert_eq!(registers.get(name), Some(&expected));
        }
        prop_assert_eq!(registers.unnamed.as_ref(), Some(&expected));
        // クリップボードに書くのは `"+` と、つないでいるときの名前なし
        let unnamed = matches!(
            name,
            None | Some(RegisterName::Unnamed | RegisterName::Unsupported(_))
        );
        let to_clipboard = matches!(name, Some(RegisterName::Clipboard)) || sync && unnamed;
        prop_assert_eq!(copied.as_ref(), to_clipboard.then_some(&expected));
        if !to_clipboard {
            prop_assert_eq!(&registers.clipboard, &old.clipboard);
        }
        // `"0` を変えるのは、名前なしのヤンクと `"0` `""` だけ
        let to_yanked = matches!(name, Some(RegisterName::Yanked | RegisterName::Unnamed))
            || yank && unnamed;
        if !to_yanked {
            prop_assert_eq!(&registers.yanked, &old.yanked);
        }
        // 消したものは `"1` にずらして入れるか、名前を付けずに 1 行の中から消したなら `"-` へ
        let removal = match taken {
            Taken::Yank => None,
            Taken::Delete(removal) => Some(removal),
        };
        if removal.is_some_and(|removal| removal.numbered) {
            prop_assert_eq!(registers.numbered[0].as_ref(), Some(&register));
            let shifted = if let Some(RegisterName::Numbered(digit)) = name {
                // `"3dd` は `"3` に入れてからずらすので、`"4` にも同じものが入る
                let slot = digit.to_digit(10).unwrap() as usize;
                let mut before = old.numbered.clone();
                before[slot - 1] = Some(register.clone());
                before
            } else {
                old.numbered.clone()
            };
            prop_assert_eq!(&registers.numbered[1..], &shifted[..8]);
        } else if !matches!(name, Some(RegisterName::Numbered(_))) {
            prop_assert_eq!(&registers.numbered, &old.numbered);
        }
        let small = removal.is_some_and(|removal| !removal.lines)
            && matches!(name, None | Some(RegisterName::Unsupported(_)));
        if small {
            prop_assert_eq!(registers.small_delete.as_ref(), Some(&register));
        } else if name != Some(RegisterName::SmallDelete) {
            prop_assert_eq!(&registers.small_delete, &old.small_delete);
        }
    }

    /// 名前のレジスタに行をヤンクし、ほかのヤンクや `"_` の削除をはさんでも、`"xP` で同じ行がそのまま戻る
    #[test]
    fn named_register_puts_back_what_was_yanked(
        lines in any_lines(),
        row in 0usize..6,
        letter in "[a-z]",
    ) {
        let row = row % lines.len();
        let text = lines.join("\n");
        let mut vim = Harness::new(&format!("|{text}"));
        let go = |vim: &mut Harness, row: usize| {
            vim.keys("gg");
            if row > 0 {
                vim.keys(&format!("{row}j"));
            }
        };
        go(&mut vim, row);
        vim.keys(&format!("\"{letter}yy"));
        // ほかの行をヤンクして、名前のないレジスタを変える
        go(&mut vim, (row + 1) % lines.len());
        vim.keys("yy");
        go(&mut vim, row);
        vim.keys(&format!("\"{letter}P"));
        let mut expected = lines.clone();
        expected.insert(row, lines[row].clone());
        prop_assert_eq!(vim.text().whole(), expected.join("\n"));
    }

    /// `"_` の削除・変更・ヤンクは、名前のないレジスタも `"0` も変えない
    #[test]
    fn black_hole_keeps_every_register(
        lines in any_lines(),
        commands in prop::collection::vec(
            prop::sample::select(vec![
                "\"_dd", "\"_x", "\"_dw", "\"_D", "\"_yy", "\"_cwq<Esc>", "\"_yiw", "v\"_d", "V\"_y", "\"_p",
            ]),
            1..6,
        ),
    ) {
        let text = lines.join("\n");
        let mut vim = Harness::new(&format!("|{text}"));
        vim.keys("\"ayyyiw");
        let before = vim.vim.memory.registers.clone();
        for command in commands {
            vim.keys(command);
        }
        prop_assert_eq!(&vim.vim.memory.registers, &before);
    }
}

/// `"/` は Neovim の書き方（`nvim --clean --headless` で確かめた）: `*` `#` のパターンは `\<word\>` に戻し
/// （漢字などの語も。記号の並びは囲まない）、`g*` `g#` は単語のまま。どれも `/ . * ~ [ ^ $ \` の前に `\` を付ける
/// （`?` には付けない）。Visual の `*` `#` は `\V` と選んだ文字列（`\` は `\\`、改行は `\n`。区切りの `/` `?` は
/// そのまま）。`/` で打ったパターンはそのまま返す（どれも、そのあと `/` Enter で探し直したものも同じ）
#[test]
fn searches_are_given_back_in_vim_syntax() {
    let search = |pattern: &str, direction, source| LastSearch {
        pattern: pattern.to_string(),
        direction,
        reading: VimSearchReading::default(),
        highlight: Highlight::Shown,
        source,
    };
    let forward = Direction::Forward;
    let backward = Direction::Backward;
    let cases = [
        (
            r"(?-u:\b)foo_1(?-u:\b)",
            forward,
            SearchSource::Word,
            r"\<foo_1\>",
        ),
        ("日本語", forward, SearchSource::Word, r"\<日本語\>"),
        ("foo_1", forward, SearchSource::WordPart, "foo_1"),
        ("日本語", forward, SearchSource::WordPart, "日本語"),
        // 記号の並び（`*` で記号の上、後ろに語がない）
        (r"/", backward, SearchSource::Word, r"\/"),
        (
            r"\.\*\~\[\^\$/\?=\\",
            forward,
            SearchSource::Word,
            r"\.\*\~\[\^\$\/?=\\",
        ),
        (r"\.\*", forward, SearchSource::WordPart, r"\.\*"),
        (
            r"a\.b/c\\d",
            forward,
            SearchSource::Selection,
            r"\Va.b/c\\d",
        ),
        ("a?b\nc/", backward, SearchSource::Selection, r"\Va?b\nc/"),
        (r"(?-u:\b)x", forward, SearchSource::Typed, r"(?-u:\b)x"),
        (r"a\.b", forward, SearchSource::Typed, r"a\.b"),
    ];
    for (pattern, direction, source, expected) in cases {
        assert_eq!(
            search(pattern, direction, source).vim_pattern(),
            expected,
            "{pattern}"
        );
    }
}
