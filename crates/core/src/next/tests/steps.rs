//! コマンドを当てた値（`Step`）を、本文の型なしで確かめる（`execute` は Vim もテキストも読むだけ）

use crate::layout::screen::{Viewport, Wrap};
use crate::next::command::{Command, RegisterName};
use crate::next::execute::{escape, execute};
use crate::next::harness::Harness;
use crate::next::machine::{Outcome, Taken};
use crate::next::motion::Screen;
use crate::next::notice::Notice;
use crate::next::parse::tests::inputs;
use crate::next::parse::{Context, Parsed, Pending, Recording, parse};
use crate::next::register::{Register, RegisterKind, RegisterSource, Removal};
use crate::next::state::{Mode, Settings, Vim};
use crate::next::step::{Change, Effect, Place, Remember, Step};
use crate::text::{Edit, RopeText, Selections, TextBuffer, TextSource as _};

/// Normal モードで `cursor` にいる Vim
fn vim_at(cursor: usize) -> Vim {
    let mut vim = Vim::new(Settings::default());
    vim.cursor = cursor;
    vim
}

/// `keys` を打ち終えたコマンド
fn command(vim: &Vim, keys: &str) -> Command {
    let context = Context {
        keymap: &vim.settings.keymap,
        mode: vim.command_mode(),
        recording: Recording::Stopped,
    };
    let mut pending = Pending::default();
    for input in inputs(keys) {
        match parse(&context, pending, input) {
            Parsed::Complete(command) => return command,
            Parsed::Incomplete(next) => pending = next,
            other => unreachable!("{keys:?} を打ち終えられない: {other:?}"),
        }
    }
    unreachable!("{keys:?} が途中で終わった")
}

/// `text` の上で `keys` を当てた値
fn step(vim: &Vim, text: &str, keys: &str) -> Step {
    let text = RopeText::new(text);
    let viewport = Viewport::default();
    let screen = Screen {
        viewport: &viewport,
        wrap: Wrap::Off,
        changes: &[],
    };
    execute(vim, command(vim, keys), &text, screen)
}

#[test]
fn dd_returns_the_edit_and_the_register_to_write() {
    let step = step(&vim_at(0), "a\nb", "dd");
    assert_eq!(step.result, Ok(()));
    assert_eq!(step.change.edits(), [Edit::new(0..2, "")]);
    assert_eq!(
        step.remember,
        vec![Remember::Register {
            name: None,
            register: Register {
                text: "a\n".to_string(),
                kind: RegisterKind::Linewise,
            },
            source: RegisterSource::Delete(Removal::Lines),
        }]
    );
    // 消したあとも列を保つ（Neovim の既定の `nostartofline`）
    assert!(matches!(step.place, Place::Column { line: 0, .. }));
}

#[test]
fn yank_writes_the_register_without_edits() {
    let step = step(&vim_at(2), "foo bar", "yiw");
    assert_eq!(step.change, Change::None);
    assert_eq!(
        step.remember,
        vec![Remember::Register {
            name: None,
            register: Register {
                text: "foo".to_string(),
                kind: RegisterKind::Charwise,
            },
            source: RegisterSource::Yank,
        }]
    );
    assert_eq!(step.place, Place::At(0));
}

/// 読むだけのレジスタへは消さない（テキストもレジスタも変えずに失敗する）
#[test]
fn deleting_into_a_read_only_register_returns_no_edits() {
    let step = step(&vim_at(0), "a\nb", "\"%dd");
    assert!(step.result.is_err());
    assert_eq!(step.change, Change::None);
    assert_eq!(step.remember, Vec::new());
}

/// `"_` へ消しても、何に書くかは当てる側が決める（値には名前ごと載せる）
#[test]
fn black_hole_deletion_carries_the_register_name() {
    let step = step(&vim_at(0), "a\nb", "\"_dd");
    assert_eq!(step.change.edits(), [Edit::new(0..2, "")]);
    assert!(matches!(
        step.remember.as_slice(),
        [Remember::Register {
            name: Some(RegisterName::BlackHole),
            ..
        }]
    ));
}

#[test]
fn undo_returns_how_many_changes_to_undo() {
    let step = step(&vim_at(0), "a", "3u");
    assert_eq!(step.change, Change::Undo(3));
    assert_eq!(step.place, Place::Change);
}

#[test]
fn find_char_remembers_the_find_for_repeat() {
    let step = step(&vim_at(0), "abcb", "fb");
    assert_eq!(step.place, Place::At(1));
    assert!(matches!(step.remember.as_slice(), [Remember::Find(_, 'b')]));
}

/// 動けないモーションは失敗し、動かない
#[test]
fn failed_motion_stays() {
    let vim = vim_at(0);
    let step = step(&vim, "abc", "fz");
    assert!(step.result.is_err());
    assert_eq!(step.change, Change::None);
    assert_eq!(step.place, Place::At(0));
}

/// Visual で消すと、抜ける前の選択を覚えて Normal モードに戻る
#[test]
fn deleting_in_visual_remembers_the_selection() {
    let mut vim = vim_at(0);
    vim.mode = step(&vim, "abc", "v").mode;
    assert!(matches!(vim.mode, Mode::Visual(_)));
    vim.cursor = 1;
    let step = step(&vim, "abc", "d");
    assert_eq!(step.change.edits(), [Edit::new(0..2, "")]);
    assert_eq!(step.mode, Mode::Normal);
    assert!(
        step.remember
            .iter()
            .any(|remember| matches!(remember, Remember::Visual(_)))
    );
}

/// テキストを変えない編集は、変え方に載せない（編集の列は空にならない）
#[test]
fn an_edit_that_changes_nothing_is_no_change() {
    let step = step(&vim_at(0), "1", "~");
    assert_eq!(step.change, Change::None);
    assert_eq!(step.place, Place::At(1));
}

/// `Esc` も値で返す: Visual を抜けて選択を覚える
#[test]
fn escape_leaves_visual_and_remembers_the_selection() {
    let mut vim = vim_at(0);
    vim.mode = step(&vim, "abc", "v").mode;
    let step = escape(&vim, &RopeText::new("abc"));
    assert_eq!(step.mode, Mode::Normal);
    assert!(matches!(step.remember.as_slice(), [Remember::Visual(_)]));
}

/// 編集の範囲が今のテキストに合わない値（長いテキストの上で作った値）は、テキストも Vim も変えずに失敗する
/// （レジスタ・モード・位置を書かず、知らせも頼まない）
#[test]
fn a_step_whose_edits_do_not_fit_the_text_changes_nothing() {
    let text = "a\nb\nc\nd";
    let mut vim = vim_at(0);
    vim.mode = step(&vim, text, "V").mode;
    vim.cursor = 4;
    let stale = step(&vim, text, "d");
    assert_eq!(stale.change.edits(), [Edit::new(0..6, "")]);
    assert_eq!(stale.effects, [Effect::Notify(Notice::FewerLines(3))]);
    let mut buffer = TextBuffer::new(RopeText::new("a"), &Selections::cursor(0));
    let before = vim.clone();
    let outcome = vim.take(stale, &mut buffer);
    assert_eq!(
        outcome,
        Outcome {
            taken: Taken::Failed,
            effects: Vec::new(),
        }
    );
    assert_eq!(vim, before);
    assert_eq!(buffer.text().whole(), "a");
}

/// 元に戻すのが回数の途中で尽きたら、戻した分は残して失敗する
#[test]
fn undo_running_out_keeps_what_it_undid_and_fails() {
    let mut vim = Harness::new("|abc");
    vim.keys("xx3u");
    assert_eq!(vim.marked(), "|abc");
    assert_eq!(vim.last, Taken::Failed);
}
