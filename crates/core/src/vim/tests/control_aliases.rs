//! ほかのキーの別名の Ctrl と文字（`keymap::control_alias`）: Normal・Visual・オペレータのあとの `Ctrl-H`（Backspace）・
//! `Ctrl-J` `Ctrl-N`（`j`）・`Ctrl-P`（`k`）・`Ctrl-M`（Enter = `+`）と、Insert・置換モードの `Ctrl-H`（Backspace）・
//! `Ctrl-J` `Ctrl-M`（Enter）・`Ctrl-I`（Tab）と、コマンドライン（`:` `/` `?`）の `Ctrl-J` `Ctrl-M`（Enter）・`Ctrl-H`
//! （Backspace）。
//!
//! 期待値は Neovim（`nvim --clean --headless`）と同じ（`against_nvim.rs` の
//! `control_aliases_are_compared_with_neovim` が同じ例を比べる）。Neovim と違う所は、読み替えた先のキーの決めた違い
//! のまま: 行頭の `Ctrl-H` は Backspace と同じく止まる（Neovim は既定の 'whichwrap' で前の行へ移る）。
//! Neovim の `Ctrl-Q`（`Ctrl-V` の別名）と、Insert の `Ctrl-V`（次の字をそのまま入れる）は入れていない。

use super::Harness;
use crate::key::Key;
use crate::vim::ModeKind;
use crate::vim::keymap::control_alias;

const LINES: &str = "ab|cd\n  efgh\nij\nklmn\nop\nqr";
const LAST: &str = "abcd\nef\n  gh\nij|kl";

/// （前のテキスト, キー, あとのテキスト）。カーソルは `|`。Normal・Visual・オペレータのあと
const NORMAL: &[(&str, &str, &str)] = &[
    // `Ctrl-H` は Backspace（`h`）
    (LINES, "<C-h>", "a|bcd\n  efgh\nij\nklmn\nop\nqr"),
    (LINES, "3<C-h>", "|abcd\n  efgh\nij\nklmn\nop\nqr"),
    (LINES, "j0<C-h>", "abcd\n|  efgh\nij\nklmn\nop\nqr"),
    (LINES, "d<C-h>", "a|cd\n  efgh\nij\nklmn\nop\nqr"),
    (LINES, "d2<C-h>", "|cd\n  efgh\nij\nklmn\nop\nqr"),
    (LINES, "v<C-h>d", "a|d\n  efgh\nij\nklmn\nop\nqr"),
    (LINES, "$d<C-h>.", "a|d\n  efgh\nij\nklmn\nop\nqr"),
    (LINES, "$qqd<C-h>q@q", "a|d\n  efgh\nij\nklmn\nop\nqr"),
    // `Ctrl-J` `Ctrl-N` は `j`（オペレータのあとは行単位）
    (LINES, "<C-j>", "abcd\n  |efgh\nij\nklmn\nop\nqr"),
    (LINES, "<C-n>", "abcd\n  |efgh\nij\nklmn\nop\nqr"),
    (LINES, "3<C-n>", "abcd\n  efgh\nij\nkl|mn\nop\nqr"),
    (LINES, "9<C-n>", "abcd\n  efgh\nij\nklmn\nop\nq|r"),
    (LINES, "d<C-j>", "i|j\nklmn\nop\nqr"),
    (LINES, "d2<C-n>", "kl|mn\nop\nqr"),
    (
        LINES,
        "y<C-n>P",
        "|abcd\n  efgh\nabcd\n  efgh\nij\nklmn\nop\nqr",
    ),
    (LINES, "v<C-n>d", "ab|fgh\nij\nklmn\nop\nqr"),
    (LINES, "V<C-j>d", "i|j\nklmn\nop\nqr"),
    (LINES, "<C-v><C-n>d", "ab|d\n  fgh\nij\nklmn\nop\nqr"),
    (LINES, "d<C-n>.", "o|p\nqr"),
    (LINES, "qq<C-n>xq2@q", "abcd\n  fgh\ni\n|lmn\nop\nqr"),
    // 保ちたい列も `j` と同じ
    (LINES, "$<C-n><C-n>", "abcd\n  efgh\ni|j\nklmn\nop\nqr"),
    // `Ctrl-P` は `k`
    (LAST, "<C-p>", "abcd\nef\n  |gh\nijkl"),
    (LAST, "2<C-p>", "abcd\ne|f\n  gh\nijkl"),
    (LAST, "9<C-p>", "ab|cd\nef\n  gh\nijkl"),
    (LAST, "d<C-p>", "abcd\ne|f"),
    (LAST, "v<C-p>d", "abcd\nef\n  |l"),
    (LAST, "d<C-p>.", "|"),
    (LAST, "qq<C-p>xq@q", "abcd\n|e\n  h\nijkl"),
    // `Ctrl-M` は Enter（`+`: 次の行の最初の空白でない文字）
    (LINES, "<C-m>", "abcd\n  |efgh\nij\nklmn\nop\nqr"),
    (LINES, "2<C-m>", "abcd\n  efgh\n|ij\nklmn\nop\nqr"),
    (LINES, "d<C-m>", "i|j\nklmn\nop\nqr"),
    (LINES, "v<C-m>d", "ab|fgh\nij\nklmn\nop\nqr"),
    (LINES, "d<C-m>.", "o|p\nqr"),
    (LINES, "qq<C-m>xq@q", "abcd\n  fgh\n|j\nklmn\nop\nqr"),
    // `r` のあとの `Ctrl-M` `Ctrl-J` は改行に置き換える（`r` のあとで読み替えるのは、この 2 つだけ）
    (LINES, "r<C-m>", "ab\n|d\n  efgh\nij\nklmn\nop\nqr"),
    (LINES, "r<C-j>", "ab\n|d\n  efgh\nij\nklmn\nop\nqr"),
    // 1 文字を待つキーのあとの `Ctrl-N` は、待ちをやめるだけ
    (LINES, "f<C-n>x", "ab|d\n  efgh\nij\nklmn\nop\nqr"),
];

/// Insert・置換モード
const TYPING: &[(&str, &str, &str)] = &[
    (LINES, "iXY<C-h>Z<Esc>", "abX|Zcd\n  efgh\nij\nklmn\nop\nqr"),
    (LINES, "a<C-h><C-h>Z<Esc>", "a|Zd\n  efgh\nij\nklmn\nop\nqr"),
    // 行頭では前の行とつなぐ
    (LINES, "j0i<C-h>Z<Esc>", "abcd|Z  efgh\nij\nklmn\nop\nqr"),
    (
        LINES,
        "jA<C-h><C-h>Z<Esc>",
        "abcd\n  ef|Z\nij\nklmn\nop\nqr",
    ),
    (LINES, "i<C-j>Z<Esc>", "ab\n|Zcd\n  efgh\nij\nklmn\nop\nqr"),
    (LINES, "i<C-m>Z<Esc>", "ab\n|Zcd\n  efgh\nij\nklmn\nop\nqr"),
    // 字下げを引き継ぐ
    (
        LINES,
        "jA<C-j>Z<Esc>",
        "abcd\n  efgh\n  |Z\nij\nklmn\nop\nqr",
    ),
    // `Ctrl-I` は Tab（次の字下げの位置まで）、字下げの中の `Ctrl-H` は字下げの幅だけ戻す
    (LINES, "i<C-i>Z<Esc>", "ab  |Zcd\n  efgh\nij\nklmn\nop\nqr"),
    (
        LINES,
        "jI<C-i><C-h>Z<Esc>",
        "abcd\n|Zefgh\nij\nklmn\nop\nqr",
    ),
    // `.` とマクロ
    (
        LINES,
        "iXY<C-h>Z<Esc>j.",
        "abXZcd\n  eX|Zfgh\nij\nklmn\nop\nqr",
    ),
    (
        LINES,
        "qqiXY<C-h>Z<Esc>jq@q",
        "abXZcd\n  eXZfgh\ni|j\nklmn\nop\nqr",
    ),
    (
        LINES,
        "qqi<C-j>Z<Esc>jjq@q",
        "ab\nZcd\n  efgh\n\nZij\nklmn\n|op\nqr",
    ),
    // 置換モード: `Ctrl-H` は置き換える前の文字に戻す
    (LINES, "RXY<C-h>Z<Esc>", "abX|Z\n  efgh\nij\nklmn\nop\nqr"),
    (
        LINES,
        "RXY<C-h><C-h><C-h>Z<Esc>",
        "a|Zcd\n  efgh\nij\nklmn\nop\nqr",
    ),
    (LINES, "RX<C-j>Y<Esc>", "abX\n|Y\n  efgh\nij\nklmn\nop\nqr"),
    (LINES, "RX<C-m>Y<Esc>", "abX\n|Y\n  efgh\nij\nklmn\nop\nqr"),
    (LINES, "R<C-i>Z<Esc>", "ab  |Z\n  efgh\nij\nklmn\nop\nqr"),
];

/// コマンドライン（`:` `/`）。打つモードと同じ別名: `Ctrl-J` `Ctrl-M` は Enter（確定）、`Ctrl-H` は Backspace
const COMMAND_LINE: &[(&str, &str, &str)] = &[
    (LINES, ":s/c/X/<C-m>", "|abXd\n  efgh\nij\nklmn\nop\nqr"),
    (LINES, ":s/c/X/<C-j>", "|abXd\n  efgh\nij\nklmn\nop\nqr"),
    (
        LINES,
        ":s/c/XY<C-h>Z/<C-j>",
        "|abXZd\n  efgh\nij\nklmn\nop\nqr",
    ),
    (LINES, "/k<C-m>x", "abcd\n  efgh\nij\n|lmn\nop\nqr"),
    (LINES, "/k<C-j>x", "abcd\n  efgh\nij\n|lmn\nop\nqr"),
    (LINES, "?b<C-h>a<C-m>x", "|bcd\n  efgh\nij\nklmn\nop\nqr"),
    // オペレータのあとの検索と、その `.`
    (LINES, "d/i<C-m>", "a|b\nij\nklmn\nop\nqr"),
    (LINES, "d/[jn]<C-j>.", "ab|n\nop\nqr"),
];

fn run(text: &str, keys: &str) -> String {
    let mut vim = Harness::new(text);
    vim.keys(keys);
    assert_eq!(vim.mode(), ModeKind::Normal, "{keys}");
    vim.marked()
}

#[test]
fn control_aliases_work_like_neovim() {
    for &(before, keys, after) in NORMAL.iter().chain(TYPING).chain(COMMAND_LINE) {
        assert_eq!(run(before, keys), after, "{keys:?} on {before:?}");
    }
}

/// 別名のキーは、読み替えた先のキーを打ったのとまったく同じ結果になる（回数・オペレータ・Visual・`.`・マクロでも）
#[test]
fn control_aliases_match_the_keys_they_stand_for() {
    let plain = |keys: &str, table: &[(&str, &str)]| {
        table.iter().fold(keys.to_string(), |keys, (alias, key)| {
            keys.replace(alias, key)
        })
    };
    for &(before, keys, _) in NORMAL {
        // `r` のあとの `Ctrl-J` は Enter
        let down = if keys.starts_with('r') { "<CR>" } else { "j" };
        let same = plain(
            keys,
            &[
                ("<C-h>", "<BS>"),
                ("<C-j>", down),
                ("<C-n>", "<Down>"),
                ("<C-p>", "k"),
                ("<C-m>", "<CR>"),
            ],
        );
        assert_ne!(same, keys);
        assert_eq!(run(before, keys), run(before, &same), "{keys:?} {same:?}");
    }
    for &(before, keys, _) in TYPING.iter().chain(COMMAND_LINE) {
        let same = plain(
            keys,
            &[
                ("<C-h>", "<BS>"),
                ("<C-j>", "<CR>"),
                ("<C-m>", "<CR>"),
                ("<C-i>", "<Tab>"),
            ],
        );
        assert_ne!(same, keys);
        assert_eq!(run(before, keys), run(before, &same), "{keys:?} {same:?}");
    }
}

/// 読み替えの表: 打つモードと Normal・Visual で違うのは `Ctrl-J`（Enter と下）・`Ctrl-I`（Tab と、表の行のジャンプ
/// リスト）・`Ctrl-N` `Ctrl-P`（打つモードでは読み替えない）。ほかの文字は読み替えない
#[test]
fn the_alias_table_is_what_neovim_does() {
    let aliases = |typing| -> Vec<(char, Key)> {
        (' '..='~')
            .filter_map(|ch| Some((ch, control_alias(ch, typing)?)))
            .collect()
    };
    assert_eq!(
        aliases(false),
        [
            ('h', Key::Backspace),
            ('j', Key::Down),
            ('m', Key::Enter),
            ('n', Key::Down),
            ('p', Key::Up),
        ]
    );
    assert_eq!(
        aliases(true),
        [
            ('h', Key::Backspace),
            ('i', Key::Tab),
            ('j', Key::Enter),
            ('m', Key::Enter),
        ]
    );
}

/// だれが受けたか: Normal・Visual の別名のキーは Vim が受ける。打つモードでは、読み替えた先のキーと同じ
/// （字下げの外の Backspace と Enter はエディタの打鍵、Tab は Vim）。`Ctrl-Q` と、Insert の `Ctrl-V` `Ctrl-N` `Ctrl-P`
/// は受けない（アプリに任せる。テキストもモードも変わらない）
#[test]
fn who_takes_the_alias_keys() {
    for ch in ['h', 'j', 'm', 'n', 'p'] {
        for start in ["", "v", "d", "2"] {
            let mut vim = Harness::new(LINES);
            vim.keys(start);
            vim.control(ch);
            assert!(vim.last_handled, "{start} Ctrl-{ch}");
        }
    }
    for (ch, taken_by_vim, after) in [
        ('h', false, "a|cd"),
        ('j', false, "ab\n|cd"),
        ('m', false, "ab\n|cd"),
        ('i', true, "ab  |cd"),
    ] {
        let mut vim = Harness::insert("ab|cd");
        vim.control(ch);
        assert_eq!(vim.last_handled, taken_by_vim, "Ctrl-{ch}");
        assert_eq!(vim.marked(), after, "Ctrl-{ch}");
        assert_eq!(vim.mode(), ModeKind::Insert);
    }
    for (start, ch) in [
        ("", 'q'),
        ("v", 'q'),
        ("i", 'q'),
        ("i", 'v'),
        ("i", 'n'),
        ("i", 'p'),
        ("R", 'v'),
    ] {
        let mut vim = Harness::new("ab|cd\nef");
        vim.keys(start);
        let mode = vim.mode();
        vim.control(ch);
        assert!(!vim.last_handled, "{start} Ctrl-{ch}");
        assert_eq!(vim.marked(), "ab|cd\nef", "{start} Ctrl-{ch}");
        assert_eq!(vim.mode(), mode);
    }
}

/// コマンドラインのキーは読み替えない（入力欄を持つホストが受ける。画面のないエディタは `Ctrl-H` を Backspace にする）
#[test]
fn the_command_line_keeps_its_own_control_keys() {
    let mut vim = Harness::new(LINES);
    vim.keys(":2x");
    vim.control('h');
    assert_eq!(vim.mode(), ModeKind::CommandLine);
    vim.keys("<CR>");
    assert_eq!(vim.marked(), "abcd\n  |efgh\nij\nklmn\nop\nqr");
}

/// 前置き（`g` など）のあとの別名のキーは読み替えない: `g Ctrl-N` `g Ctrl-J` は `gj` に、`g Ctrl-P` は `gk` に
/// ならない（オペレータのあとでも）。Neovim は何もしない。zz は、Vim が使わない Ctrl のキーとして受け取らない
/// （アプリに任せる）ので、テキストもカーソルも変わらない
#[test]
fn aliases_are_not_read_after_a_lead_key() {
    for (text, keys) in [
        (LINES, "g<C-n>"),
        (LINES, "g<C-j>"),
        (LINES, "dg<C-n>"),
        (LINES, "dg<C-j>"),
        (LINES, "vg<C-n>"),
        (LAST, "g<C-p>"),
        (LAST, "dg<C-p>"),
    ] {
        let mut vim = Harness::new(text);
        vim.keys(keys);
        assert!(!vim.last_handled, "{keys}");
        assert_eq!(vim.marked(), text, "{keys}");
    }
}

/// `<Leader>` のあとの別名のキーも読み替えない: `<Leader> Ctrl-N` は `<Leader>j` のコマンドを呼ばず、Vim は
/// 受け取らない（アプリに任せる。`<Leader>` の待ちは残る）
#[test]
fn aliases_are_not_read_after_the_leader() {
    use crate::command::CommandId;
    use crate::vim::keymap::{Leader, LeaderCommand, VimKey};
    use crate::vim::{Settings, VimEffect};

    let settings = Settings {
        leader: Leader {
            key: Some(VimKey::Char(' ')),
            commands: vec![LeaderCommand {
                key: 'j',
                command: CommandId::GoToFile,
                label: "Go to File",
            }],
        },
        ..Settings::default()
    };
    let mut vim = Harness::with_settings(LINES, settings);
    vim.keys(" <C-n>");
    assert!(!vim.last_handled);
    assert!(
        !vim.others
            .iter()
            .any(|effect| matches!(effect, VimEffect::RunApp(_)))
    );
    assert_eq!(vim.marked(), LINES);
    assert_eq!(vim.vim.pending_keys(), "<Leader>");
    vim.keys("j");
    assert!(
        vim.others
            .iter()
            .any(|effect| matches!(effect, VimEffect::RunApp(CommandId::GoToFile)))
    );
}
