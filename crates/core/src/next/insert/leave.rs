//! 打つモードを抜ける（Esc・`jk`・`Ctrl-O`）と、入力を区切る（矢印・外の変更・`Ctrl-O`）。
//!
//! 抜ける `Step` は、何も打っていない空白（自動の字下げ・矩形の `A` で埋めた空白）を消す編集と、直前の変更・
//! `".`・`gi` の戻り先を覚えることを、まとめて返す。回数が 2 以上なら、空白を残したまま打つモードにとどまり、
//! 打ったキーを残りの回数分流す（`3o` `3O` は、頭に Enter を打って行を開く。Neovim と同じ）。
//!
//! 入力の区切りは 1 つの決まり（[`cut_change`]）: 区切るまでの入力（入ったコマンドと打ったキー）を直前の変更として
//! 覚え、`i`（か `R`）で入り直したことにして続ける（[`Typing::command`] は `None`）。

use std::iter::once;
use std::sync::Arc;

use super::{Caret, Edited, Keyed, each, untouched_before};
use crate::key::{Key, KeyInput};
use crate::next::command::{Command, CommandKind, Operation, Target};
use crate::next::mark::Mark;
use crate::next::state::{
    Awaiting, LastChange, Mode, Rejoin, Replaced, Resume, Typing, TypingKind, Vim,
};
use crate::next::step::{
    Change, Feed, OnFail, Origin, Place, Queued, Remember, Rounds, Seam, Step,
};
use crate::next::text::{DisplayColumn, VimText};
use crate::text::{Edit, RopeText};

/// 打つモードの抜け方
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::next) enum Leave {
    /// Esc
    Escape,
    /// 抜ける 2 文字（`jk`）の 2 文字目: 1 文字目を消して（Replace なら元に戻して）、Esc と同じに抜ける
    Sequence,
    /// `Ctrl-O`: 入力を区切り、カーソルを左へ動かさず、回数の残りを捨てて Normal へ。コマンドを 1 つ終えたら入り直す
    Pause,
}

/// 何も打っていない空白を、抜けるときに消すか（回数の残りを流すときは残す）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Blank {
    Strip,
    Keep,
}

/// 抜ける編集と、そのあとのカーソル
struct Left {
    edits: Vec<Edit>,
    carets: Vec<Caret>,
    /// 主のカーソルの、打った文字列の終わり（当てる前のテキストの位置）
    typed_end: usize,
    /// 主のカーソルの前の空白を消したなら、消した空白の後ろの列（`O<Esc>j` で下の行の字下げの後ろへ）
    stripped: Option<DisplayColumn>,
    /// `jk` の 1 文字目を消す（Replace なら元に戻す）編集だけ（何も打っていない空白を消す前。Esc なら空）
    sequence: Vec<Edit>,
}

/// 入ったコマンドの、入力を繰り返す回数（`3ix<Esc>`。`3cw` の回数は範囲のもの）
const fn rounds(command: Option<Command>) -> usize {
    match command {
        Some(Command {
            kind:
                CommandKind::Insert(_)
                | CommandKind::OpenLine(_)
                | CommandKind::ReplaceMode
                | CommandKind::BlockInsert(_),
            count: Some(count),
            ..
        }) => count.get(),
        _ => 1,
    }
}

/// 入力を区切るとき（矢印・外の変更・`Ctrl-O`・Esc）に、区切るまでの入力を直前の変更として覚えるもの: 入ったコマンド
/// （回数も残す。区切ったあとなら `i` か `R`）と、打ったキー `keys`。区切ったあとで何も打っていなければ覚えない
/// （`ix<Left><Esc>` の `.` は `ix` を繰り返す。Neovim と同じ）
pub(in crate::next) fn cut_change(
    vim: &Vim,
    typing: &Typing,
    keys: Vec<KeyInput>,
) -> Option<Remember> {
    let command = typing
        .command
        .or_else(|| (!keys.is_empty()).then(|| typing.kind.restart()))?;
    Some(Remember::Change(LastChange {
        command,
        visual: reselected(vim, typing),
        keys,
    }))
}

/// 入力を区切って打ち続ける `Step`（矢印・外の変更）: `edits` を当てて `carets`（主のカーソルが先）に置き、区切る
/// までの入力を覚えて、`i`（か `R`）で入り直したことにする。元に戻す段は、編集のあとで切る
pub(in crate::next) fn cut(
    vim: &Vim,
    typing: &Typing,
    text: &VimText<'_, RopeText>,
    edits: Vec<Edit>,
    carets: &[Caret],
) -> Step {
    let mut step = Step::stay(vim);
    step.change = Change::of(text, edits);
    step.typing(vim, typing.kind.fresh(), None, carets, Awaiting::Nothing);
    step.remember
        .extend(cut_change(vim, typing, vim.memory.typing_keys.clone()));
    step.remember.push(Remember::ResetKeys);
    step.seam = Seam::CutAfter;
    step
}

/// Visual で当てて入ったコマンドなら、選択を作り直すもの
fn reselected(vim: &Vim, typing: &Typing) -> Option<Arc<[Queued]>> {
    let visual = matches!(
        typing.command.map(|command| command.kind),
        Some(
            CommandKind::BlockInsert(_)
                | CommandKind::Operate(Operation {
                    target: Target::Selection | Target::SelectedLines(_),
                    ..
                })
        )
    );
    visual.then(|| vim.memory.reselect.as_slice().into())
}

impl Keyed<'_> {
    pub(in crate::next) fn leave(&self, how: Leave) -> Step {
        let (vim, typing, text) = (self.vim, self.typing, self.text);
        let again = how != Leave::Pause && rounds(typing.command) > 1;
        let left = self.left(how, if again { Blank::Keep } else { Blank::Strip });
        let primary = left
            .carets
            .first()
            .copied()
            .unwrap_or(Caret::at(vim.cursor));
        let typed_end = left.typed_end;
        let line = text.line_of(typed_end);
        let range = text.line_range(line);
        let mut step = Step::stay(vim);
        step.change = Change::of(text, left.edits);
        let mut keys = vim.memory.typing_keys.clone();
        if how == Leave::Sequence {
            keys.pop();
        }
        step.remember.extend(cut_change(vim, typing, keys.clone()));
        // 区切ったあとに何も打っていなければ、`".` は区切る前のもののまま（Neovim と同じ）
        if typing.command.is_some() || typing.start < typed_end {
            step.remember.push(Remember::Inserted(
                text.substring(typing.start.min(typed_end)..typed_end),
            ));
        }
        step.remember.push(Remember::InsertMark(Mark {
            line,
            column: typed_end - range.start,
        }));
        if again {
            // `jk` の 1 文字目で上書きした文字は戻したので、BS で戻す文字から外す
            let kind = match (&typing.kind, how) {
                (TypingKind::Replace(replaced), Leave::Sequence) => {
                    TypingKind::Replace(replaced[..replaced.len().saturating_sub(1)].to_vec())
                }
                (kind, _) => kind.clone(),
            };
            self.next_round(&mut step, kind, &left.carets, &keys);
            return step;
        }
        step.mode = Mode::Normal;
        step.place = match how {
            Leave::Pause => {
                // 保ちたい列を持ち越す（上下・Home・End で決めた列か、打っていたカーソルの列。`<End><C-o>j` は
                // 次の行の行末へ。Neovim と同じ）
                step.column = left.stripped.or(vim.column).or_else(|| {
                    Some(DisplayColumn::At(
                        text.display_column(vim.cursor, vim.settings.tab_width),
                    ))
                });
                step.seam = Seam::CutAfter;
                let at = if vim.cursor == range.end {
                    Rejoin::LineEnd(line)
                } else {
                    Rejoin::Cursor
                };
                step.remember.push(Remember::Resume(Resume::After {
                    kind: typing.kind.fresh(),
                    at,
                }));
                Place::At(primary.at)
            }
            // 何も入れなかった矩形の `I` `A` と、最初の行から出た（改行した）ものは、ふつうの Esc と同じ
            Leave::Escape | Leave::Sequence => {
                step.column = left.stripped;
                match self.block_corner(&left.sequence) {
                    Some(corner @ Place::Column { line: top, .. })
                        if typing.start < typed_end && top == line =>
                    {
                        corner
                    }
                    _ if typed_end == range.start => Place::At(primary.at),
                    _ => Place::Before(primary.at),
                }
            }
        };
        step
    }

    /// 抜ける編集: `jk` の 1 文字目を消し（Replace なら元に戻し）、何も打っていない空白を消す。`jk` で抜けた
    /// カーソルは、1 文字目の前（Esc で抜けたときと同じ所）
    fn left(&self, how: Leave, blank: Blank) -> Left {
        let (vim, text) = (self.vim, self.text);
        let replaced = match &self.typing.kind {
            TypingKind::Replace(replaced) => replaced.as_slice(),
            TypingKind::Insert => &[],
        };
        let escape = match self.typing.awaiting {
            Awaiting::Escape(first, _) => Some(first),
            Awaiting::Nothing | Awaiting::Register | Awaiting::RegisterName => None,
        };
        let (mut typed_end, mut stripped) = (vim.cursor, None);
        let mut sequence = Vec::new();
        let mut first = true;
        let (edits, carets) = each(&self.typing.carets(vim.cursor), |caret| {
            let primary = std::mem::replace(&mut first, false);
            let (mut from, mut to) = (caret.at, caret.at);
            let mut put = String::new();
            if how == Leave::Sequence {
                // 1 文字目は、ふつうはカーソルの前にある。後ろの結合文字とまとまったときは、カーソルがまとまりの
                // 頭へ寄せられているので、カーソルの所にある
                match escape.map(|first| (first, first.len_utf8())) {
                    Some((first, len))
                        if caret.at >= len && text.char_at(caret.at - len) == Some(first) =>
                    {
                        from = caret.at - len;
                    }
                    Some((first, len)) if text.char_at(caret.at) == Some(first) => {
                        to = caret.at + len;
                    }
                    _ => from = text.previous(caret.at),
                }
                if let (Some(Replaced::Over(original)), true) = (replaced.last(), primary) {
                    put.clone_from(original);
                }
                sequence.push(Edit::new(from..to, put.clone()));
            }
            let line_end = text.line_range(text.line_of(caret.at)).end;
            if blank == Blank::Strip
                && put.is_empty()
                && caret.at == line_end
                && let Some(blanks) = untouched_before(text, Caret { at: from, ..caret })
            {
                if primary {
                    let column = text.display_column(from, vim.settings.tab_width);
                    stripped = Some(DisplayColumn::At(column));
                }
                from = blanks.start;
            }
            if primary {
                typed_end = from;
            }
            Edited {
                caret: Caret {
                    at: from,
                    start: caret.start.min(from),
                    blank: caret.blank.filter(|_| blank == Blank::Keep),
                },
                edit: Some(Edit::new(from..to, put)),
            }
        });
        Left {
            edits,
            carets,
            typed_end,
            stripped,
            sequence,
        }
    }

    /// 回数の残りを流す: `kind` の打つモードのまま、打ったキーを残りの回数分と Esc を 1 つ流す（`o` `O` は、回数
    /// ごとに頭に Enter を打つ）。Neovim も、回数の間の Esc では何もせずに打ち直す
    fn next_round(&self, step: &mut Step, kind: TypingKind, carets: &[Caret], keys: &[KeyInput]) {
        let typing = self.typing;
        let key = |key| Queued::Key(KeyInput::plain(key, self.key.at));
        let enter = matches!(
            typing.command,
            Some(Command {
                kind: CommandKind::OpenLine(_),
                ..
            })
        )
        .then(|| key(Key::Enter));
        let round: Vec<Queued> = enter
            .into_iter()
            .chain(keys.iter().map(|&key| Queued::Key(key)))
            .collect();
        let items: Arc<[Queued]> = (1..rounds(typing.command))
            .flat_map(|_| round.iter().cloned())
            .chain(once(key(Key::Escape)))
            .collect();
        let command = typing.command.map(|command| Command {
            count: None,
            ..command
        });
        step.typing(self.vim, kind, command, carets, Awaiting::Nothing);
        step.remember.push(Remember::ResetKeys);
        step.feeds.push(Feed {
            items,
            rounds: Rounds::Times(1),
            origin: Origin::Repeat,
            on_fail: OnFail::StopAll,
        });
    }

    /// 矩形の `I` `A` なら、抜けたあとのカーソル（矩形の左上の角）。角の列は、覚えた選択の両端の印の列のうち
    /// 左のもの。`jk` で抜けるなら、1 文字目を消す編集 `sequence` を当てた行で数える（Esc で抜けたときと同じ行。
    /// 何も打っていない空白を消す前）
    fn block_corner(&self, sequence: &[Edit]) -> Option<Place> {
        let Some(Command {
            kind: CommandKind::BlockInsert(_),
            ..
        }) = self.typing.command
        else {
            return None;
        };
        let last = self.vim.memory.last_visual?;
        let text = self.text;
        let tab_width = self.vim.settings.tab_width;
        let column = |mark: Mark| {
            let range = text.line_range(mark.line.min(text.last_line()));
            let mut line = text.substring(range.clone());
            // 行をつないだあとは 1 行にカーソルがいくつもあるので、後ろの編集から当てる
            let mut edits: Vec<&Edit> = sequence
                .iter()
                .filter(|edit| range.start <= edit.range.start && edit.range.end <= range.end)
                .collect();
            edits.sort_by_key(|edit| std::cmp::Reverse(edit.range.start));
            for edit in edits {
                let local = edit.range.start - range.start..edit.range.end - range.start;
                line.replace_range(local, &edit.text);
            }
            let line = RopeText::new(&line);
            let line = VimText::new(&line);
            line.display_column(line.char_start(mark.column.min(line.len())), tab_width)
        };
        Some(Place::Column {
            line: last.anchor.line.min(last.head.line),
            column: DisplayColumn::At(column(last.anchor).min(column(last.head))),
        })
    }
}
