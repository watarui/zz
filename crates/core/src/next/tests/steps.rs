//! コマンドを当てた値（`Step`）を、本文の型なしで確かめる（`execute` は Vim もテキストも読むだけ）

use crate::key::{Key, KeyInput, Millis};
use crate::layout::screen::{Viewport, Wrap};
use crate::next::command::{Command, Count, RegisterName};
use crate::next::execute::{escape, execute};
use crate::next::harness::Harness;
use crate::next::insert::typed;
use crate::next::machine::{Outcome, Taken};
use crate::next::motion::Screen;
use crate::next::notice::Notice;
use crate::next::parse::tests::inputs;
use crate::next::parse::{Context, Parsed, Pending, Recording, parse};
use crate::next::queue::Source;
use crate::next::register::{Register, RegisterKind, RegisterSource, Removal};
use crate::next::state::{LastChange, Mode, Settings, Typing, Vim};
use crate::next::step::{
    Change, Effect, Feed, OnFail, Origin, Place, Queued, Remember, Rounds, Step,
};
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
    let outcome = vim.apply(stale, &mut buffer);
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

/// 打つモードの `vim` の様子（`i` を当てたあと）
fn typing_of(vim: &Vim) -> Typing {
    match &vim.mode {
        Mode::Typing(typing) => typing.clone(),
        other => unreachable!("打つモードでない: {other:?}"),
    }
}

/// `i` は、テキストを変えずに打つモードに入る値を返す（直前の変更は、抜けるときに覚える）
#[test]
fn insert_enters_typing_without_edits() {
    let step = step(&vim_at(1), "ab", "i");
    assert_eq!(step.change, Change::None);
    let Mode::Typing(typing) = &step.mode else {
        unreachable!("`i` は打つモードに入る");
    };
    assert_eq!(typing.start, 1);
    assert!(step.remember.contains(&Remember::ResetKeys));
    assert!(
        !step
            .remember
            .iter()
            .any(|remember| matches!(remember, Remember::Change(_)))
    );
}

/// 打つモードの文字は、カーソルの所に入れる編集と、打ったキーを覚えるものを返す
#[test]
fn a_typed_character_returns_the_insertion() {
    let mut vim = vim_at(1);
    vim.mode = step(&vim, "ab", "i").mode;
    let key = KeyInput::plain(Key::Char('x'), Millis(0));
    let step = typed(
        &vim,
        &typing_of(&vim),
        key,
        Source::Pressed,
        &RopeText::new("ab"),
    );
    let step = step.expect("文字は打つモードのキー");
    assert_eq!(step.change.edits(), [Edit::new(1..1, "x")]);
    assert_eq!(step.place, Place::At(2));
    assert!(step.remember.contains(&Remember::Key(key)));
}

/// Esc は Normal モードに戻り、入ったコマンドと打ったキーを直前の変更として覚える値を返す
#[test]
fn escape_from_typing_remembers_the_change() {
    let mut vim = vim_at(1);
    let insert = command(&vim, "i");
    vim.mode = step(&vim, "ab", "i").mode;
    let key = KeyInput::plain(Key::Char('x'), Millis(0));
    vim.memory.typing_keys = vec![key];
    vim.cursor = 2;
    let escape = KeyInput::plain(Key::Escape, Millis(0));
    let step = typed(
        &vim,
        &typing_of(&vim),
        escape,
        Source::Pressed,
        &RopeText::new("axb"),
    );
    let step = step.expect("Esc は打つモードのキー");
    assert_eq!(step.change, Change::None);
    assert_eq!(step.mode, Mode::Normal);
    assert!(step.remember.contains(&Remember::Change(LastChange {
        command: insert,
        visual: None,
        keys: vec![key],
    })));
    assert!(step.remember.contains(&Remember::Inserted("x".to_string())));
}

/// `.` は、回数を置き換えたコマンドと打ったキーと Esc を、流すものとして返す（当てるのは `machine`）
#[test]
fn dot_feeds_the_command_and_the_typed_keys() {
    let mut vim = vim_at(0);
    let insert = command(&vim, "i");
    let key = KeyInput::plain(Key::Char('x'), Millis(0));
    vim.memory.last_change = Some(LastChange {
        command: insert,
        visual: None,
        keys: vec![key],
    });
    let step = step(&vim, "ab", "3.");
    assert_eq!(step.change, Change::None);
    let items = [
        Queued::Command(Command {
            count: Count::new(3),
            ..insert
        }),
        Queued::Key(key),
        Queued::Key(KeyInput::plain(Key::Escape, Millis(0))),
    ];
    assert_eq!(
        step.feeds,
        [Feed {
            items: items.into(),
            rounds: Rounds::Times(1),
            origin: Origin::Repeat,
            on_fail: OnFail::StopAll,
        }]
    );
}

/// `3@a` は、マクロのキーを回数ごと流すものとして返す（中身は回数分を写さない）
#[test]
fn play_feeds_the_macro_keys_with_the_count() {
    let mut vim = vim_at(0);
    let keys = inputs("xp");
    vim.memory.macros.insert('a', keys.clone());
    let step = step(&vim, "ab", "3@a");
    assert_eq!(step.change, Change::None);
    assert_eq!(step.remember, [Remember::Played('a')]);
    assert_eq!(
        step.feeds,
        [Feed {
            items: keys.into_iter().map(Queued::Key).collect(),
            rounds: Rounds::Times(3),
            origin: Origin::Macro,
            on_fail: OnFail::StopAll,
        }]
    );
}

/// 覚えていないマクロの `@` は、流すものを返さずに失敗する
#[test]
fn play_of_an_empty_register_fails() {
    let step = step(&vim_at(0), "ab", "@b");
    assert!(step.result.is_err());
    assert_eq!(step.feeds, []);
}
