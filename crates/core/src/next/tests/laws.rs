//! 法則のテスト（proptest）: どのキーの列のあとも成り立つこと

use proptest::prelude::*;
use unicode_segmentation::UnicodeSegmentation as _;

use crate::config::{EscapeSequence, TabWidth};
use crate::key::{Key, KeyInput, Modifier};
use crate::layout::screen::{Viewport, Wrap};
use crate::next::command_line::keyed;
use crate::next::execute::execute;
use crate::next::harness::Harness;
use crate::next::insert::typed;
use crate::next::machine::{CommandLineInput, Editing, Taken};
use crate::next::motion::Screen;
use crate::next::parse::tests::inputs;
use crate::next::parse::{Context, Parsed, Recording, parse};
use crate::next::state::{Awaiting, CommandLine, Mode, SearchReading, Settings};
use crate::next::step::{Place, Step};
use crate::next::text::VimText;
use crate::text::RopeText;

/// コマンドを作るキーのかけら: Normal・Visual のコマンドと、打つモードのキーと `.` と、検索とコマンドラインの
/// キーと、Ex コマンド（`u` `U` `Ctrl-R` `:u` は除く。戻す法則で数を合わせるため）
const KEYS: &[&str] = &[
    "h",
    "j",
    "k",
    "l",
    "w",
    "b",
    "e",
    "W",
    "0",
    "$",
    "^",
    "gg",
    "G",
    "}",
    "{",
    "%",
    "fa",
    "t(",
    ";",
    ",",
    "d",
    "c",
    "y",
    "dd",
    "cc",
    "yy",
    ">",
    "<",
    ">>",
    "<<",
    "g~",
    "gu",
    "gU",
    "x",
    "X",
    "D",
    "C",
    "s",
    "p",
    "P",
    "gp",
    "gP",
    "ra",
    "r<CR>",
    "~",
    "J",
    "gJ",
    "<C-a>",
    "<C-x>",
    "]<Space>",
    "[<Space>",
    "iw",
    "aw",
    "i(",
    "a(",
    "i\"",
    "a\"",
    "ip",
    "ap",
    "it",
    "il",
    "al",
    "v",
    "V",
    "<C-v>",
    "o",
    "O",
    "gv",
    "<Esc>",
    "2",
    "3",
    "\"a",
    "\"_",
    "ma",
    "'a",
    "`a",
    "''",
    "<C-o>",
    "i",
    "a",
    "A",
    "I",
    "gI",
    "gi",
    "S",
    "R",
    ".",
    "<CR>",
    "<BS>",
    "<Del>",
    "<Tab>",
    "<Left>",
    "<Right>",
    "<Up>",
    "<Down>",
    "<Home>",
    "<End>",
    "<C-w>",
    "<C-t>",
    "<C-d>",
    "<C-y>",
    "/",
    "?",
    "/a<CR>",
    "?b<CR>",
    "/a/e<CR>",
    "/\\n<CR>",
    "/(<CR>",
    "n",
    "N",
    "*",
    "#",
    "g*",
    "gn",
    "gN",
    "<C-l>",
    ":",
    "<C-u>",
    ":2,3d<CR>",
    ":%s/a/b/g<CR>",
    ":s/b/x<CR>",
    ":&&<CR>",
    "&",
    ":g/a/d<CR>",
    ":v/a/m0<CR>",
    ":g/b/j<CR>",
    ":g/a/t.<CR>",
    ":%norm Ax<CR>",
    ":g/a/norm dd<CR>",
    ":g/b/norm Oy<CR>",
    ":2norm x<CR>",
    "@:",
    ":m0<CR>",
    ":'<,'>s/a/(&)/<CR>",
];

fn keys() -> impl Strategy<Value = Vec<&'static str>> {
    prop::collection::vec(prop::sample::select(KEYS), 0..16)
}

/// テキストを変えない動き
const MOTIONS: &[&str] = &[
    "h", "j", "k", "l", "w", "b", "e", "0", "$", "^", "gg", "G", "}", "fa", "<C-o>",
];

fn motions() -> impl Strategy<Value = Vec<&'static str>> {
    prop::collection::vec(prop::sample::select(MOTIONS), 0..4)
}

/// 打つモードに入るキー
const ENTERS: &[&str] = &[
    "i", "a", "I", "A", "gI", "o", "O", "s", "S", "C", "cc", "cw", "ciw", "3i", "2o", "2a", "R",
    "2R", "<C-v>jI", "<C-v>jA", "<C-v>jlc", "<C-v>j$A",
];

/// 打つモードで打つキー（入力を区切るキーと `Ctrl-O` は除く）
const TYPED: &[&str] = &[
    "x",
    "y",
    " ",
    "(",
    "\"",
    "あ",
    "e\u{301}",
    "<CR>",
    "<BS>",
    "<Del>",
    "<Tab>",
    "<C-t>",
    "<C-d>",
    "<C-y>",
    "<C-r>a",
    "<C-r><C-r>a",
];

fn typed_keys() -> impl Strategy<Value = Vec<&'static str>> {
    prop::collection::vec(prop::sample::select(TYPED), 0..6)
}

/// テキストを変える Normal のコマンド（Visual と番号付きのレジスタは除く。`.` が大きさや番号で当て直すため）
const CHANGES: &[&str] = &[
    "x", "dw", "dd", "D", "cwz<Esc>", "ccz<Esc>", "p", "P", "ra", "~", "J", ">>", "<<", "g~w",
    "<C-a>", "3x", "2dd", "d/a<CR>", "d?b<CR>",
];

/// マクロに記録するキー（打つモードのキーは、入って打って抜けるかけら）
fn recorded() -> impl Strategy<Value = Vec<String>> {
    let piece = prop_oneof![
        prop::sample::select(KEYS).prop_map(str::to_string),
        (prop::sample::select(ENTERS), typed_keys())
            .prop_map(|(enter, typed)| format!("{enter}{}<Esc>", typed.concat())),
    ];
    prop::collection::vec(piece, 0..8)
}

/// 矩形の Visual から打つモードに入るキー（選択を作るキーと、入るキー）
const BLOCK_ENTERS: &[(&str, &str)] = &[
    ("<C-v>j", "I"),
    ("<C-v>j", "A"),
    ("<C-v>jl", "c"),
    ("<C-v>j$", "A"),
    ("<C-v>jjl", "I"),
];

/// `text` の頭から `motions` で動いた Vim（`Ctrl-R a` のために、頭の 1 文字を `"a` に入れておく）
fn harness(text: &str, motions: &[&str]) -> Harness {
    harness_with(text, motions, Settings::default())
}

/// [`harness`] の、設定 `settings` で動かすもの
fn harness_with(text: &str, motions: &[&str], settings: Settings) -> Harness {
    let mut vim = Harness::with_settings(&format!("|{text}"), settings);
    vim.keys("\"ayl");
    for motion in motions {
        vim.keys(motion);
    }
    vim
}

/// テキストのかけら: 全角の字・結合文字（行頭に来るものも）・絵文字（肌の色・国旗。コードポイントが 2 つ）・
/// 対になっていない国旗の文字
const PIECES: &[&str] = &[
    "a", "b", " ", "(", ")", "\"", "1", "\t", "\n", "あ", "e\u{301}", "\u{301}", "👍🏽", "🇯🇵", "🇯",
];

fn text() -> impl Strategy<Value = String> {
    prop_oneof![
        "[ab (\"1\t\n]{0,16}",
        prop::collection::vec(prop::sample::select(PIECES), 0..16)
            .prop_map(|pieces| pieces.concat()),
        Just("<a>x</a>\nfoo(bar, \"baz\")\n\n  qux 41\n".to_string()),
    ]
}

/// キーの列から、押した時刻を除いたもの
fn bare(keys: &[KeyInput]) -> Vec<(Key, Modifier)> {
    keys.iter()
        .map(|input| (input.key, input.modifier))
        .collect()
}

/// 前を消すキー（BS・`Ctrl-W`・`Ctrl-U`）
fn erases(input: KeyInput) -> bool {
    input.key == Key::Backspace
        || (input.modifier == Modifier::Control && matches!(input.key, Key::Char('w' | 'u')))
}

/// 書記素の頭か（テキストの終わりも）
fn on_grapheme_start(text: &str, at: usize) -> bool {
    at == text.len() || text.grapheme_indices(true).any(|(start, _)| start == at)
}

/// Vim の位置（カーソルと Visual の動かない側の端）は書記素の頭にある。Normal のカーソルは行の中にある
/// （改行の上に乗らない。空の行は行頭。テキストの終わりの空の行には置かない）
fn assert_placed(vim: &Harness) -> Result<(), TestCaseError> {
    let text = vim.text();
    let cursor = vim.vim.cursor;
    prop_assert!(on_grapheme_start(&text, cursor), "{:?}", vim.marked());
    if let Mode::CommandLine(
        CommandLine::Search {
            visual: Some(visual),
            ..
        }
        | CommandLine::Ex {
            visual: Some(visual),
            ..
        },
    ) = &vim.vim.mode
    {
        prop_assert!(
            on_grapheme_start(&text, visual.anchor),
            "{:?}",
            vim.marked()
        );
        return Ok(());
    }
    if let Mode::Typing(typing) = &vim.vim.mode {
        for caret in typing.carets(cursor) {
            prop_assert!(on_grapheme_start(&text, caret.at), "{:?}", vim.marked());
            prop_assert!(caret.start <= text.len(), "{:?}", vim.marked());
        }
        return Ok(());
    }
    if let Mode::Visual(visual) = vim.vim.mode {
        prop_assert!(
            on_grapheme_start(&text, visual.anchor),
            "{:?} {}",
            vim.marked(),
            visual.anchor
        );
        return Ok(());
    }
    if text.is_empty() {
        prop_assert_eq!(cursor, 0);
        return Ok(());
    }
    prop_assert!(cursor < text.len(), "{:?}", vim.marked());
    let on_newline = text[cursor..].starts_with('\n');
    let line_start = cursor == 0 || text[..cursor].ends_with('\n');
    prop_assert!(!on_newline || line_start, "{:?}", vim.marked());
    Ok(())
}

/// 次に `input` を押すと打ち終えるコマンドを当てた値（打ち終えなければ `None`）。打つモードでは、打つキーを
/// 当てた値。コマンドラインでは、コマンドラインのキーを当てた値
fn next_step(vim: &Harness, input: KeyInput) -> Option<Step> {
    if let Mode::Typing(typing) = &vim.vim.mode {
        return typed(&vim.vim, typing, input, vim.buffer.text());
    }
    if let Mode::CommandLine(line) = &vim.vim.mode {
        return keyed(&vim.vim, line, input, vim.buffer.text());
    }
    let context = Context {
        keymap: &vim.vim.settings.keymap,
        mode: vim.vim.command_mode(),
        recording: Recording::Stopped,
    };
    let Parsed::Complete(command) = parse(&context, vim.vim.pending(), input) else {
        return None;
    };
    let viewport = Viewport::default();
    let screen = Screen {
        viewport: &viewport,
        wrap: Wrap::Off,
        changes: &[],
    };
    Some(execute(&vim.vim, command, vim.buffer.text(), screen))
}

/// コマンドを当てた値の決まり: 編集は今のテキスト `text` の文字の境目にあり、後ろから当てる順に並び、重ならない。
/// 失敗した値は編集を持たない。当てたあとの位置は、当てたあとのテキストの中の書記素の頭にある
fn assert_well_formed(step: &Step, text: &str, tab_width: TabWidth) -> Result<(), TestCaseError> {
    let edits = step.change.edits();
    for edit in edits {
        let range = &edit.range;
        prop_assert!(
            range.start <= range.end && range.end <= text.len(),
            "{:?}",
            edits
        );
        prop_assert!(
            text.is_char_boundary(range.start) && text.is_char_boundary(range.end),
            "{:?}",
            edits
        );
    }
    for pair in edits.windows(2) {
        prop_assert!(pair[1].range.end <= pair[0].range.start, "{:?}", edits);
    }
    if step.result.is_err() {
        prop_assert!(edits.is_empty(), "{:?}", edits);
    }
    let mut after = text.to_string();
    for edit in edits {
        after.replace_range(edit.range.clone(), &edit.text);
    }
    if let Place::At(at) | Place::Before(at) = step.place {
        prop_assert!(at <= after.len(), "{:?} {:?}", step.place, after);
    }
    let rope = RopeText::new(&after);
    let at = step.place.offset(&VimText::new(&rope), 0, tab_width);
    prop_assert!(
        on_grapheme_start(&after, at),
        "{:?} {} {:?}",
        step.place,
        at,
        after
    );
    Ok(())
}

proptest! {
    /// 本文の選択は、Vim の位置から作った選択と同じ。Vim の位置は書記素の頭にあり、Normal のカーソルは行の中に
    /// ある
    #[test]
    fn selection_follows_the_position(text in text(), keys in keys()) {
        let mut vim = Harness::new(&format!("|{text}"));
        for key in keys {
            vim.keys(key);
            prop_assert_eq!(
                vim.buffer.selections(),
                &vim.vim.selections(vim.buffer.text()),
                "{}", key
            );
            assert_placed(&vim)?;
        }
    }

    /// 変えたコマンドの数だけ `u` を押すと、前のテキストに戻る（テキストか元に戻す段を変えたキーのかけらを数える。
    /// 打つモードを抜けるときに、何も打っていない字下げを消すこともあるので、抜ける Esc も数える）
    #[test]
    fn undo_restores_the_text(text in text(), keys in keys()) {
        let mut vim = Harness::new(&format!("|{text}"));
        let mut changes = 0;
        let changed = |vim: &mut Harness, keys: &str| {
            let (before, steps) = (vim.text(), vim.buffer.history().undo_steps());
            vim.keys(keys);
            vim.text() != before || vim.buffer.history().undo_steps() != steps
        };
        for key in keys {
            changes += usize::from(changed(&mut vim, key));
        }
        changes += usize::from(changed(&mut vim, "<Esc><Esc><Esc>"));
        for _ in 0..changes {
            vim.keys("u");
        }
        prop_assert_eq!(vim.text(), text);
    }

    /// 打ちかけで受けたキーは、テキストを変えない
    #[test]
    fn pending_keys_do_not_change_the_text(text in text(), keys in keys()) {
        let mut vim = Harness::new(&format!("|{text}"));
        for key in keys {
            for input in inputs(key) {
                let before = vim.text();
                vim.press(input);
                if !vim.vim.pending().is_idle() {
                    prop_assert_eq!(vim.text(), before, "{}", key);
                }
            }
        }
    }

    /// どのコマンドを当てた値も、決まりを守る
    #[test]
    fn steps_are_well_formed(text in text(), keys in keys()) {
        let mut vim = Harness::new(&format!("|{text}"));
        for key in keys {
            for input in inputs(key) {
                if let Some(step) = next_step(&vim, input) {
                    assert_well_formed(&step, &vim.text(), vim.vim.settings.tab_width)?;
                }
                vim.press(input);
            }
        }
    }

    /// `execute` は Vim もテキストも書き換えず、同じものからは同じ値を返す
    #[test]
    fn execute_is_pure(text in text(), keys in keys(), command in prop::sample::select(KEYS)) {
        let mut vim = Harness::new(&format!("|{text}"));
        for key in keys {
            vim.keys(key);
        }
        if let Mode::Typing(typing) = &vim.vim.mode {
            let (before, text) = (vim.vim.clone(), vim.text());
            for input in inputs(command) {
                let first = typed(&vim.vim, typing, input, vim.buffer.text());
                let second = typed(&vim.vim, typing, input, vim.buffer.text());
                prop_assert_eq!(first, second);
            }
            prop_assert_eq!(&vim.vim, &before);
            prop_assert_eq!(vim.text(), text);
            return Ok(());
        }
        if let Mode::CommandLine(line) = &vim.vim.mode {
            let (before, text) = (vim.vim.clone(), vim.text());
            for input in inputs(command) {
                let first = keyed(&vim.vim, line, input, vim.buffer.text());
                let second = keyed(&vim.vim, line, input, vim.buffer.text());
                prop_assert_eq!(first, second);
            }
            prop_assert_eq!(&vim.vim, &before);
            prop_assert_eq!(vim.text(), text);
            return Ok(());
        }
        let context = Context {
            keymap: &vim.vim.settings.keymap,
            mode: vim.vim.command_mode(),
            recording: Recording::Stopped,
        };
        let mut pending = vim.vim.pending();
        for input in inputs(command) {
            let command = match parse(&context, pending, input) {
                Parsed::Incomplete(next) => {
                    pending = next;
                    continue;
                }
                Parsed::Complete(command) => command,
                _ => return Ok(()),
            };
            let (before, text) = (vim.vim.clone(), vim.text());
            let viewport = Viewport::default();
            let screen = || Screen { viewport: &viewport, wrap: Wrap::Off, changes: &[] };
            let first = execute(&vim.vim, command, vim.buffer.text(), screen());
            let second = execute(&vim.vim, command, vim.buffer.text(), screen());
            prop_assert_eq!(first, second);
            prop_assert_eq!(&vim.vim, &before);
            prop_assert_eq!(vim.text(), text);
        }
    }

    /// 打つモードに入って何かを打ち、Esc で抜けたあとの `u` 1 回で、入る前のテキストに戻る
    #[test]
    fn undo_restores_the_text_before_typing(
        text in text(),
        motions in motions(),
        enter in prop::sample::select(ENTERS),
        typed in typed_keys(),
    ) {
        let mut vim = harness(&text, &motions);
        vim.keys(enter);
        for key in &typed {
            vim.keys(key);
        }
        vim.keys("<Esc>");
        prop_assert_eq!(vim.mode(), crate::mode::ModeKind::Normal);
        vim.keys("u");
        prop_assert_eq!(vim.text(), text);
    }

    /// 変更のコマンドのあとの `.` は、同じ位置で同じキーを打ち直したのと同じテキストになる（テキストを変えた
    /// コマンドのあと。打つモードの入力は、記録したキーを打ち直す。何も消せなかった BS などは記録に入らない）
    #[test]
    fn dot_equals_typing_again(
        text in text(),
        before in motions(),
        change in prop_oneof![
            prop::sample::select(CHANGES).prop_map(|change| (change.to_string(), None)),
            (prop::sample::select(ENTERS), typed_keys()).prop_map(|(enter, typed)| {
                (format!("{enter}{}<Esc>", typed.concat()), Some(enter))
            }),
        ],
        after in motions(),
    ) {
        let (change, enter) = change;
        if change.starts_with("<C-v>") {
            return Ok(());
        }
        let mut dot = harness(&text, &before);
        let start = dot.text();
        dot.keys(&change);
        if dot.text() == start {
            return Ok(());
        }
        let typed = dot
            .vim
            .memory
            .last_change
            .as_ref()
            .map_or_default(|last| last.keys.clone());
        let mut again = harness(&text, &before);
        again.keys(&change);
        for motion in &after {
            dot.keys(motion);
            again.keys(motion);
        }
        dot.keys(".");
        match enter {
            Some(enter) => {
                again.keys(enter);
                for input in typed {
                    again.press(input);
                }
                again.keys("<Esc>");
            }
            None => again.keys(&change),
        }
        prop_assert_eq!(dot.text(), again.text(), "{:?}", change);
    }

    /// `qa` キーの列 `q` のあとの `@a` は、同じ所から記録したキーの列を打ち直したのと同じテキストになる（失敗した
    /// キーで止まる）
    #[test]
    fn a_macro_equals_typing_again(
        text in text(),
        before in motions(),
        keys in recorded(),
        after in motions(),
    ) {
        let keys = format!("{}<Esc><Esc><Esc>", keys.concat());
        let mut played = harness(&text, &before);
        played.keys("qa");
        played.keys(&keys);
        played.keys("q");
        let mut again = harness(&text, &before);
        again.keys(&keys);
        for motion in &after {
            played.keys(motion);
            again.keys(motion);
        }
        played.keys("@a");
        // 記録したキー（Vim が受けなかったキーは入らない）を打ち直す。流すマクロは、失敗したキーと、Vim が受け
        // なかったキーで止まる
        let recorded = played.vim.memory.macros.get(&'a').cloned().unwrap_or_default();
        for input in recorded {
            again.press(input);
            if again.last != Taken::Done {
                break;
            }
        }
        prop_assert_eq!(played.text(), again.text(), "{:?}", keys);
    }

    /// マクロの記録は、記録している間に打ったキーから、Vim が受けなかったキー（`Passed`）を除いたもの（始めの
    /// `qa` と終わりの `q` は入らない）
    #[test]
    fn a_macro_records_the_keys_vim_took(
        text in text(),
        before in motions(),
        keys in recorded(),
    ) {
        let mut vim = harness(&text, &before);
        vim.keys("qa");
        let mut taken = Vec::new();
        for input in inputs(&format!("{}<Esc><Esc><Esc>", keys.concat())) {
            vim.press(input);
            if vim.last != Taken::Passed {
                taken.push(input);
            }
        }
        vim.keys("q");
        let recorded = vim.vim.memory.macros.get(&'a').cloned().unwrap_or_default();
        prop_assert_eq!(bare(&recorded), bare(&taken), "{:?}", keys);
    }

    /// 打つモードの記録（Esc で抜けたあとの直前の変更のキー）は、入ってから打ったキーのうち Vim が受けたものから、
    /// 何もしなかった（消せず、動きもしなかった）消すキーを除き、`Ctrl-R a`（`Ctrl-R Ctrl-R a` も）を `Ctrl-R a` に
    /// 置き換えたもの（空のレジスタは何も足さない）
    #[test]
    fn typing_records_the_keys_vim_took(
        text in text(),
        motions in motions(),
        enter in prop::sample::select(ENTERS),
        typed in typed_keys(),
    ) {
        let mut vim = harness(&text, &motions);
        vim.keys(enter);
        if !matches!(vim.vim.mode, Mode::Typing(_)) {
            return Ok(());
        }
        let mut expected = Vec::new();
        for input in typed.iter().flat_map(|key| inputs(key)) {
            let before = (vim.text(), vim.vim.cursor);
            let awaiting = match &vim.vim.mode {
                Mode::Typing(typing) => typing.awaiting,
                _ => Awaiting::Nothing,
            };
            let content = match input.key {
                Key::Char(name) => vim.register(name).unwrap_or_default(),
                _ => String::new(),
            };
            vim.press(input);
            let awaits_register = matches!(
                &vim.vim.mode,
                Mode::Typing(typing)
                    if matches!(typing.awaiting, Awaiting::Register | Awaiting::RegisterName)
            );
            match awaiting {
                Awaiting::Register | Awaiting::RegisterName
                    if !awaits_register && !content.is_empty() =>
                {
                    let control_r = (Key::Char('r'), Modifier::Control);
                    expected.extend([control_r, (input.key, input.modifier)]);
                }
                Awaiting::Register | Awaiting::RegisterName => {}
                // `Ctrl-R`（レジスタの名前を待つ）
                _ if awaits_register => {}
                _ => {
                    let erased_nothing = erases(input) && (vim.text(), vim.vim.cursor) == before;
                    if vim.last != Taken::Passed && !erased_nothing {
                        expected.push((input.key, input.modifier));
                    }
                }
            }
        }
        vim.keys("<Esc>");
        let recorded = vim
            .vim
            .memory
            .last_change
            .as_ref()
            .map_or_default(|last| last.keys.clone());
        prop_assert_eq!(bare(&recorded), expected, "{} {:?}", enter, typed);
    }

    /// `jk` を抜ける 2 文字に設定したとき、打ったあと `jk` で抜けるのは、Esc で抜けるのと同じ（テキスト・カーソル・
    /// モード・直前の変更。そのあとの `.` も）
    #[test]
    fn leaving_with_jk_equals_escape(
        text in text(),
        motions in motions(),
        enter in prop::sample::select(ENTERS),
        typed in typed_keys(),
        after in motions(),
    ) {
        let settings = Settings {
            escape_sequences: vec![EscapeSequence::new('j', 'k')],
            ..Settings::default()
        };
        let mut esc = harness_with(&text, &motions, settings.clone());
        let mut jk = harness_with(&text, &motions, settings);
        for vim in [&mut esc, &mut jk] {
            vim.keys(enter);
            for key in &typed {
                vim.keys(key);
            }
        }
        esc.keys("<Esc>");
        jk.keys("jk");
        prop_assert_eq!(jk.marked(), esc.marked(), "{} {:?}", enter, typed);
        prop_assert_eq!(jk.mode(), esc.mode());
        prop_assert_eq!(&jk.vim.memory.last_change, &esc.vim.memory.last_change);
        for motion in &after {
            esc.keys(motion);
            jk.keys(motion);
        }
        esc.keys(".");
        jk.keys(".");
        prop_assert_eq!(jk.marked(), esc.marked(), "{} {:?}", enter, typed);
    }

    /// 矩形の Visual から入った入力の `.` は、同じ位置で、選択を作るキーと入るキーと記録したキーを打ち直したのと同じ
    /// テキストになる（選択を作る動きがどちらかで失敗したら比べない）
    #[test]
    fn dot_of_a_block_insert_equals_typing_again(
        text in text(),
        before in motions(),
        block in prop::sample::select(BLOCK_ENTERS),
        typed in typed_keys(),
        after in motions(),
    ) {
        let (select, enter) = block;
        let mut dot = harness(&text, &before);
        let start = dot.text();
        for input in inputs(select) {
            dot.press(input);
            if dot.last != Taken::Done {
                return Ok(());
            }
        }
        dot.keys(&format!("{enter}{}<Esc>", typed.concat()));
        if dot.text() == start {
            return Ok(());
        }
        let keys = dot
            .vim
            .memory
            .last_change
            .as_ref()
            .map_or_default(|last| last.keys.clone());
        let mut again = dot.fork();
        for motion in &after {
            dot.keys(motion);
            again.keys(motion);
        }
        dot.keys(".");
        for input in inputs(select) {
            again.press(input);
            if again.last != Taken::Done {
                return Ok(());
            }
        }
        again.keys(enter);
        for input in keys {
            again.press(input);
        }
        again.keys("<Esc>");
        prop_assert_eq!(dot.text(), again.text(), "{}{} {:?}", select, enter, typed);
    }

    /// マクロを流したあとの `u` 1 回で、流す前のテキストに戻る（流してテキストが変わったとき）
    #[test]
    fn undo_after_a_macro_restores_the_text(
        text in text(),
        before in motions(),
        keys in recorded(),
        after in motions(),
    ) {
        let mut vim = harness(&text, &before);
        vim.keys("qa");
        vim.keys(&format!("{}<Esc><Esc><Esc>", keys.concat()));
        vim.keys("q");
        for motion in &after {
            vim.keys(motion);
        }
        let before = vim.text();
        vim.keys("@a<Esc><Esc><Esc>");
        if vim.text() != before {
            vim.keys("u");
            prop_assert_eq!(vim.text(), before, "{:?}", keys);
        }
    }

    /// 探して一致に着いたあとの `n` のあとの `N`（`N` のあとの `n` も）は、同じ一致に戻る（回数も同じなら）
    #[test]
    fn n_then_upper_n_returns_to_the_match(
        text in text(),
        motions in motions(),
        search in prop::sample::select(SEARCHES),
        count in prop::sample::select(&["", "2", "3"][..]),
        there in prop::sample::select(&["n", "N"][..]),
    ) {
        let mut vim = harness(&text, &motions);
        vim.keys(search);
        if !vim.messages.is_empty() {
            return Ok(());
        }
        let found = vim.marked();
        let back = if there == "n" { "N" } else { "n" };
        vim.keys(&format!("{count}{there}{count}{back}"));
        prop_assert_eq!(vim.marked(), found, "{} {}{}", search, count, there);
    }

    /// コマンドラインでキーを打つのと、入力欄で打って（途中の文字列を 1 字ずつ知らせて）確定・取り消すのは、
    /// 同じ結果（テキスト・カーソル・モード・直前の検索・直前の変更）になる（消すキーは使わない）。確定したなら、
    /// マクロにも同じキーを記録する。取り消したなら、入力欄の経路は打った文字を記録しない（Esc だけ）
    #[test]
    fn the_input_field_equals_typing_keys(
        text in text(),
        motions in motions(),
        open in prop::sample::select(OPENS),
        typed in prop::collection::vec(prop::sample::select(PATTERN_PIECES), 0..5),
        submit in prop::bool::ANY,
    ) {
        let mut keyed = harness(&text, &motions);
        let mut field = harness(&text, &motions);
        for vim in [&mut keyed, &mut field] {
            vim.keys("qa");
            vim.keys(open);
        }
        if !matches!(keyed.vim.mode, Mode::CommandLine(_)) {
            return Ok(());
        }
        let typed = typed.concat();
        keyed.keys(&typed);
        keyed.keys(if submit { "<CR>" } else { "<Esc>" });
        // 入力欄には、開いたときに入れておいた文字列（`'<,'>` など）が先に入っている
        let mut so_far = field.vim.command_line_text().map_or_default(|(_, text)| text.to_string());
        for ch in typed.chars() {
            so_far.push(ch);
            field.command_line(CommandLineInput::Changed {
                text: so_far.clone(),
                reading: SearchReading::VIM,
            });
        }
        field.command_line(if submit {
            CommandLineInput::Submitted { text: so_far, reading: SearchReading::VIM }
        } else {
            CommandLineInput::Cancelled
        });
        for vim in [&mut keyed, &mut field] {
            vim.keys("<Esc>q");
        }
        let case = format!("{open} {typed:?} {submit}");
        prop_assert_eq!(field.marked(), keyed.marked(), "{}", case);
        prop_assert_eq!(field.mode(), keyed.mode(), "{}", case);
        prop_assert_eq!(&field.vim.memory.last_search, &keyed.vim.memory.last_search, "{}", case);
        prop_assert_eq!(&field.vim.memory.last_change, &keyed.vim.memory.last_change, "{}", case);
        let recorded = |vim: &Harness| bare(&vim.vim.memory.macros.get(&'a').cloned().unwrap_or_default());
        let mut expected = recorded(&keyed);
        if !submit {
            let opened = inputs(open).len();
            expected.drain(opened..opened + inputs(&typed).len());
        }
        prop_assert_eq!(recorded(&field), expected, "{}", case);
    }

    /// 範囲の行を変える Ex のあとの `u` 1 回で、前のテキストに戻る（行ごとに流す `:g` `:norm` も）
    #[test]
    fn undo_after_a_ranged_ex_restores_the_text(
        text in text(),
        motions in motions(),
        command in prop::sample::select(RANGED_EX),
    ) {
        let mut vim = harness(&text, &motions);
        let before = vim.text();
        vim.keys(&format!(":{command}<CR>"));
        if vim.text() != before {
            vim.keys("u");
            prop_assert_eq!(vim.text(), before, ":{}", command);
        }
    }

    /// `:g/pat/d`（一致した行をまとめて消す）は、行ごとに流す `:g/pat/norm dd` と同じテキストになる（`:v` も）。
    /// カーソルは、Neovim でも違う（`:d` は最初の空白でない文字へ、`dd` は保っていた列へ）
    #[test]
    fn global_delete_equals_deleting_each_line(
        text in text(),
        motions in motions(),
        pattern in prop::sample::select(GLOBAL_PATTERNS),
        name in prop::sample::select(&["g", "v"][..]),
    ) {
        let mut at_once = harness(&text, &motions);
        let mut each = harness(&text, &motions);
        at_once.keys(&format!(":{name}/{pattern}/d<CR>"));
        each.keys(&format!(":{name}/{pattern}/norm dd<CR>"));
        prop_assert_eq!(at_once.text(), each.text(), ":{}/{}/", name, pattern);
    }

    /// 読み取り専用では、どのキーの列でもテキストが変わらず、モードが `Typing` にならない。ヤンクのほかは、
    /// レジスタも変わらない
    #[test]
    fn read_only_changes_nothing(
        text in text(),
        keys in prop::collection::vec(
            prop::sample::select(READ_ONLY_KEYS),
            0..16,
        ),
    ) {
        let mut vim = Harness::new(&format!("|{text}"));
        vim.keys("ix<Esc>");
        vim.editing = Editing::Blocked;
        let text = vim.text();
        let registers = vim.vim.memory.registers.clone();
        for key in keys {
            vim.keys(key);
            prop_assert_eq!(vim.text(), text.clone(), "{}", key);
            prop_assert_eq!(&vim.vim.memory.registers, &registers, "{}", key);
            prop_assert!(!matches!(vim.vim.mode, Mode::Typing(_)), "{}", key);
        }
    }
}

/// 一致に着く検索
const SEARCHES: &[&str] = &[
    "/a<CR>", "/b<CR>", "/ab<CR>", "/aa<CR>", "/a b<CR>", "?a<CR>", "?b<CR>", "/a/e<CR>", "*", "#",
    "g*",
];

/// コマンドラインを開くキー
const OPENS: &[&str] = &["/", "?", "2/", "d/", "c/", "y?", "v/", "V?", ":", "vj:"];

/// コマンドラインで打つ文字列のかけら（区切りの `/` とオフセット、読めないパターン、結合文字、`<` も）
const PATTERN_PIECES: &[&str] = &[
    "a", "b", " ", "/", "e", "+1", "(", ".", "\\n", "e\u{301}", "<",
];

/// 読み取り専用の法則のキー: [`KEYS`] からヤンクを除き、元に戻す・やり直す・マクロを足したもの
const READ_ONLY_KEYS: &[&str] = &[
    "h",
    "j",
    "w",
    "$",
    "G",
    "d",
    "c",
    "dd",
    "cc",
    ">>",
    "g~",
    "x",
    "D",
    "C",
    "s",
    "p",
    "P",
    "ra",
    "~",
    "J",
    "<C-a>",
    "iw",
    "ip",
    "v",
    "V",
    "<C-v>",
    "o",
    "O",
    "gv",
    "<Esc>",
    "2",
    "\"a",
    "<C-o>",
    "i",
    "a",
    "A",
    "I",
    "gi",
    "S",
    "R",
    ".",
    "<CR>",
    "<BS>",
    "<Del>",
    "<C-w>",
    "<C-t>",
    "<C-d>",
    "u",
    "U",
    "<C-r>",
    "qa",
    "q",
    "@a",
    "@@",
    "/a<CR>",
    "?b<CR>",
    "d/a<CR>",
    "c/b<CR>",
    "/",
    "n",
    "N",
    "dn",
    "cgn",
    "*",
    "gn",
    "<C-l>",
    ":",
    ":2,3d<CR>",
    ":%s/a/b/g<CR>",
    "&",
    ":g/a/d<CR>",
    ":v/a/m0<CR>",
    ":%norm Ax<CR>",
    ":g/a/norm dd<CR>",
    ":%!sort<CR>",
    ":r !date<CR>",
    ":%j<CR>",
    "@:",
];

/// 範囲の行を変える Ex コマンド（`:g` と `:norm` も）
const RANGED_EX: &[&str] = &[
    "2,3d",
    "%s/a/b/g",
    "%s/a/\\r/",
    "g/a/d",
    "g/a/m0",
    "v/a/m0",
    "g/^/m0",
    "g/a/t.",
    "g/b/j",
    "%j",
    "%>",
    "%sort",
    "%norm Ax",
    "%norm dd",
    "%norm Oy",
    "%norm fbD",
    "g/a/norm dd",
    "g/b/norm Oy",
    "g/a/s/a/xy/",
    "v/b/norm J",
    "2,3norm ix",
];

/// `:g` と `:v` で探すパターン
const GLOBAL_PATTERNS: &[&str] = &["a", "b", "^$", ".", "^a", "a$", " ", "(", "\\n"];
