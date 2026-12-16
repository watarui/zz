//! 法則のテスト（proptest）: どのキーの列のあとも成り立つこと

use proptest::prelude::*;
use unicode_segmentation::UnicodeSegmentation as _;

use crate::config::TabWidth;
use crate::key::KeyInput;
use crate::layout::screen::{Viewport, Wrap};
use crate::next::execute::execute;
use crate::next::harness::Harness;
use crate::next::motion::Screen;
use crate::next::parse::tests::inputs;
use crate::next::parse::{Context, Parsed, Recording, parse};
use crate::next::state::Mode;
use crate::next::step::{Place, Step};
use crate::next::text::VimText;
use crate::text::RopeText;

/// 2a のコマンドを作るキーのかけら（`u` `U` `Ctrl-R` は除く。戻す法則で数を合わせるため）
const KEYS: &[&str] = &[
    "h", "j", "k", "l", "w", "b", "e", "W", "0", "$", "^", "gg", "G", "}", "{", "%", "fa", "t(",
    ";", ",", "d", "c", "y", "dd", "cc", "yy", ">", "<", ">>", "<<", "g~", "gu", "gU", "x", "X",
    "D", "C", "s", "p", "P", "gp", "gP", "ra", "r<CR>", "~", "J", "gJ", "<C-a>", "<C-x>",
    "]<Space>", "[<Space>", "iw", "aw", "i(", "a(", "i\"", "a\"", "ip", "ap", "it", "il", "al",
    "v", "V", "<C-v>", "o", "O", "gv", "<Esc>", "2", "3", "\"a", "\"_", "ma", "'a", "`a", "''",
    "<C-o>",
];

fn keys() -> impl Strategy<Value = Vec<&'static str>> {
    prop::collection::vec(prop::sample::select(KEYS), 0..16)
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

/// 次に `input` を押すと打ち終えるコマンドを当てた値（打ち終えなければ `None`）
fn next_step(vim: &Harness, input: KeyInput) -> Option<Step> {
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

    /// 変えたコマンドの数だけ `u` を押すと、前のテキストに戻る
    #[test]
    fn undo_restores_the_text(text in text(), keys in keys()) {
        let mut vim = Harness::new(&format!("|{text}"));
        let mut changes = 0;
        for key in keys {
            let before = vim.text();
            vim.keys(key);
            if vim.text() != before {
                changes += 1;
            }
        }
        vim.keys("<Esc><Esc>");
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
}
