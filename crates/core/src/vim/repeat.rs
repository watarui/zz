//! 直前の変更の繰り返し（`.`）と、マクロの記録と再生（`q` `@`）。
//!
//! どちらも、覚えたものを待ち行列に流す `Step` を返すだけで、当てるのは `machine`（打ったときと同じ道を通す）。
//! `.` は、選択を作り直すコマンド（Visual で当てたコマンドなら）・回数を置き換えたコマンド・打つモードと
//! コマンドラインで打ったキーと Esc を流す。マクロは、記録したキーを流す。選択を作り直すコマンドを覚え直す計算（[`reselect`]）も
//! ここに置く。

use std::iter::once;
use std::ops::Range;
use std::sync::Arc;

use unicode_segmentation::UnicodeSegmentation as _;

use super::command::{
    Command, CommandKind, Count, Motion, Operation, Operator, PendingOperator, RegisterName,
    Replay, VisualKind,
};
use super::ex::Within;
use super::notice::Notice;
use super::state::{Vim, Visual};
use super::step::{Failed, Feed, OnFail, Origin, Queued, Remember, Rounds, Step};
use super::text::{DisplayColumn, VimText};
use crate::config::TabWidth;
use crate::key::{Key, KeyInput, Millis};
use crate::text::RopeText;

/// `@:` で流す直前の Ex コマンドの、マクロとしての名前（`@@` が覚える）
const EX_REGISTER: char = ':';

impl CommandKind {
    /// 成功したら直前の変更として覚えるコマンドか（打つモードに入るものは、抜けるときに覚える）
    pub(super) const fn repeats(self) -> bool {
        match self {
            Self::Operate(Operation { operator, .. }) => {
                !matches!(operator, Operator::Yank | Operator::Change)
            }
            Self::Put(_)
            | Self::ReplaceChar(_)
            | Self::ToggleCaseChar
            | Self::Join(_)
            | Self::Increment(_)
            | Self::BlankLines(_) => true,
            _ => false,
        }
    }

    /// 打つモードに入るコマンドか（`c/foo<CR>` は、確定してから入る）
    pub(super) const fn enters_typing(self) -> bool {
        matches!(
            self,
            Self::Insert(_)
                | Self::OpenLine(_)
                | Self::ReplaceMode
                | Self::BlockInsert(_)
                | Self::Operate(Operation {
                    operator: Operator::Change,
                    ..
                })
                | Self::CommandLine(
                    _,
                    Some(PendingOperator {
                        operator: Operator::Change,
                        ..
                    })
                )
        )
    }
}

impl Vim {
    /// `.`: 直前の変更を流す。回数を付けたら、コマンドの回数を置き換える。`"1p` の `.` は、レジスタの番号を 1 つ
    /// 進める（どちらも、流したコマンドが成功したら以後の `.` に残る。Neovim と同じ）
    pub(super) fn repeat(&self, count: Option<Count>) -> Step {
        let Some(last) = &self.memory.last_change else {
            return Step::failed(self);
        };
        let mut step = Step::stay(self);
        let mut command = last.command;
        let next_register = match command.register {
            Some(RegisterName::Numbered(digit)) => digit
                .to_digit(10)
                .and_then(|number| char::from_digit(number + 1, 10))
                .filter(|&next| next <= '9')
                .map(RegisterName::Numbered),
            _ => None,
        };
        command.count = count.or(command.count);
        command.register = next_register.or(command.register);
        let mut items: Vec<Queued> = last
            .visual
            .iter()
            .flat_map(|items| items.iter().cloned())
            .collect();
        items.push(Queued::Command(command));
        // 打つモードと、コマンドライン（`d/foo<CR>` の `foo` と Enter）で打ったキー
        if command.kind.enters_typing() || matches!(command.kind, CommandKind::CommandLine(..)) {
            items.extend(last.keys.iter().map(|&key| Queued::Key(key)));
        }
        if command.kind.enters_typing() {
            items.push(Queued::Key(KeyInput::plain(Key::Escape, Millis(0))));
        }
        step.feeds.push(Feed {
            items: items.into(),
            rounds: Rounds::Times(1),
            origin: Origin::Repeat,
            on_fail: OnFail::StopAll,
        });
        step
    }

    /// `q{名前}`（大文字は後ろに足す）
    pub(super) fn record(&self, name: RegisterName) -> Step {
        let mut step = Step::stay(self);
        step.remember.push(Remember::Record(name));
        step
    }

    /// 記録中の `q`
    pub(super) fn stop_recording(&self) -> Step {
        let mut step = Step::stay(self);
        step.remember.push(Remember::StopRecording);
        step
    }

    /// `@{名前}` `@@` `@:`: マクロ（`@:` は直前の Ex コマンド）を回数分流す。行単位の Visual なら、選んだ行ごとに、
    /// 行頭から流す（1 行で失敗したら、その行の残りを捨てて次の行へ）。`@:` のあとの `@@` も直前の Ex コマンド
    pub(super) fn play(
        &self,
        replay: Replay,
        count: Option<Count>,
        text: &VimText<'_, RopeText>,
    ) -> Step {
        let name = match replay {
            Replay::Macro(name) => Some(name),
            Replay::Last => self.memory.last_macro,
            Replay::Ex => Some(EX_REGISTER),
        };
        let Some(name) = name else {
            return Step::failed(self);
        };
        let mut step = Step::stay(self);
        let items: Arc<[Queued]> = if name == EX_REGISTER {
            let Some(last) = &self.memory.last_ex else {
                step.notify(Notice::NoPreviousCommandLine);
                step.result = Err(Failed);
                return step;
            };
            Arc::new([Queued::Ex(Arc::from(last.as_str()), Within::Typed)])
        } else {
            let Some(keys) = self.memory.macros.get(&name) else {
                return Step::failed(self);
            };
            keys.iter().map(|&key| Queued::Key(key)).collect()
        };
        step.remember.push(Remember::Played(name));
        match self.visual() {
            Some(visual) if visual.kind == VisualKind::Line => {
                let (first, last) = self.selected_lines(text, visual);
                step.leave_visual(self, text);
                // Neovim は `:'<,'>normal @` で流すので、保つ列は選んだ最初の行の行頭から取り直す
                step.column = None;
                step.feeds.push(Feed {
                    items,
                    rounds: Rounds::Lines((first..=last).collect()),
                    origin: Origin::Macro,
                    on_fail: OnFail::SkipRound,
                });
            }
            _ => step.feeds.push(Feed {
                items,
                rounds: Rounds::Times(count.map_or(1, Count::get)),
                origin: Origin::Macro,
                on_fail: OnFail::StopAll,
            }),
        }
        step
    }
}

/// コマンド `command` を当てたあと（`vim` は当てたあと）の、選択を作り直すもの（[`super::state::Memory::reselect`]）。
/// 変えないなら `None`。Visual に入ったコマンドから始め、Visual の中で成功したコマンドを足す（Neovim も、失敗した
/// 動きは繰り返さない。確定した `/` `?` は `command_line` が足す）。`gv` で戻した選択は、打ち直せないので
/// 大きさで作り直す（Neovim と同じ）
pub(super) fn reselect(
    vim: &Vim,
    text: &VimText<'_, RopeText>,
    command: Command,
    was_visual: bool,
    done: bool,
) -> Option<Vec<Queued>> {
    let visual = vim.visual()?;
    match (was_visual, done) {
        (_, true) if command.kind == CommandKind::Reselect => Some(sized(
            text,
            visual,
            vim.cursor,
            vim.column,
            vim.settings.tab_width,
        )),
        (false, _) => Some(vec![Queued::Command(command)]),
        (true, true) => Some(
            vim.memory
                .reselect
                .iter()
                .cloned()
                .chain(once(Queued::Command(command)))
                .collect(),
        ),
        (true, false) => None,
    }
}

/// Vim の外で作った選択と `gv` で戻した選択を、`.` で同じ大きさに作り直すコマンド（行数と、1 行なら文字数・
/// 何行かなら終わりの列。矩形は幅の文字数。`$` で行末まで伸ばした選択は、文字単位も矩形も行末まで。Neovim と同じ）
pub(super) fn sized(
    text: &VimText<'_, RopeText>,
    visual: Visual,
    head: usize,
    column: Option<DisplayColumn>,
    tab_width: TabWidth,
) -> Vec<Queued> {
    let Visual { kind, anchor } = visual;
    let command = |kind: CommandKind, count: usize| {
        Queued::Command(Command {
            count: Count::new(count),
            register: None,
            kind,
        })
    };
    let (start, end) = (anchor.min(head), anchor.max(head));
    let lines = text.line(end) - text.line(start);
    let mut commands = vec![command(CommandKind::Visual(kind), 0)];
    if lines > 0 {
        commands.push(command(CommandKind::Move(Motion::Down), lines));
    }
    let chars = |range: Range<usize>| text.substring(range).graphemes(true).count();
    let right = match kind {
        VisualKind::Line => 0,
        VisualKind::Char | VisualKind::Block if column == Some(DisplayColumn::End) => {
            commands.push(command(CommandKind::Move(Motion::LineEnd), 0));
            0
        }
        VisualKind::Char if lines == 0 => chars(start..end),
        VisualKind::Char => {
            let column = text.cursor_display_column(end, tab_width);
            commands.push(command(CommandKind::Move(Motion::Column), column + 1));
            0
        }
        VisualKind::Block => {
            let (left, right) = (
                text.display_column(anchor, tab_width),
                text.display_column(head, tab_width),
            );
            let line = text.line(head);
            let at = |column| text.display_offset(line, DisplayColumn::At(column), tab_width);
            chars(at(left.min(right))..at(left.max(right)))
        }
    };
    if right > 0 {
        commands.push(command(CommandKind::Move(Motion::Right), right));
    }
    commands
}
