//! Vim のキー。テキストの Vim と同じキーの割り当ての表（[`crate::next::keymap`]。設定の
//! [`Settings::vim_keys`](super::Settings::vim_keys)）を引き、割り当て先（テキストの言葉: 語・行・文字）を
//! 表の言葉（[`TableMeaning`]: セル・行）に読み替える（[`translated`]）。表に専用の割り当ての表はないので、
//! 割り当てを替えれば表のキーも変わり、`gt` `gT` も同じ `g` の行から、`]b` `[b` も同じ `]` `[` の行から効く。
//!
//! 回数・オペレータ（`d` `y` `c`）・前置き（`g` `]` `[`）は [`Pending`] に貯める。読み替えられない
//! 割り当て先（テキストオブジェクト・`z` `Z`・語の終わりへ戻るなど）は受け付けず、打ちかけを捨てる。テキストで次の 1 文字を
//! 待つキー（`q` `@` `"` `m` `'` `` ` `` `f` `F` `t` `T` `r`）は、受けて次の 1 文字も捨てる（[`Pending::skip`]。捨てた
//! 文字でセルを書き始めない）。
//! 読み替えると今の表の動きと違ってしまう少しのキーは、表を引く前に見る（[`meaning`]）。
//!
//! キーガイド（[`Table::key_guide`]。`guide`）も同じ表から作り、読み替えられる行だけを出す。

mod guide;

use std::cmp::Ordering;
use std::iter;

use super::motion::{Motion, column_of, first_row, last_row};
use super::operator::Operator;
use super::{Caret, FindRequest, Mode, Notice, Selection, Shape, Step, Table, TableEffect};
use crate::command::CommandId;
use crate::key::{Key, KeyInput, MAX_COUNT, Modifier, VimKey};
use crate::next::command::{
    self, CommandKind, CommandLineKind, InsertAt, Operation, PageSize, Put, PutCursor, PutSide,
    Scroll, TabMove, Target, VisualKind, Way,
};
use crate::next::keymap::{Bound, CharCommand, Keymap, Lead, Place};
use crate::pattern::Direction;
use crate::sheet::{CellPos, Rect};
use crate::vim::{self, TabRequest};

/// 入力途中のキー（`2d3` `dg` など）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) struct Pending {
    count: Option<usize>,
    /// オペレータと、その前に入力した回数
    operator: Option<(Operator, Option<usize>)>,
    /// 前置き（表で待つのは `g` `]` `[` `<Leader>`）
    lead: Option<Lead>,
    /// 次の 1 文字を捨てるために待っているキー（`qa` `@a` `ra` の `a` でセルを書き始めない）。表にはマクロの記録と
    /// 再生・選べるレジスタ・印・セルの中の文字を探す動きがない
    skip: Option<CharCommand>,
}

/// `command` のあとの 1 文字を捨てたときの知らせ。マクロ（`q` `@`）だけ知らせる（表にはキーを打ち直す再生がなく、
/// 記録・再生したつもりで続けないように）。ほかは知らせない（受け付けないほかのキーと同じ。効かないことがすぐ見える）
const fn skip_notice(command: CharCommand) -> Option<Notice> {
    match command {
        CharCommand::Record => Some(Notice::NoMacroRecording),
        CharCommand::Play => Some(Notice::NoMacroPlaying),
        CharCommand::Replace
        | CharCommand::Find(_)
        | CharCommand::SetMark
        | CharCommand::JumpMark(_)
        | CharCommand::Register => None,
    }
}

/// 表でのキーの意味（テキストの割り当て先を読み替えたもの）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TableMeaning {
    /// カーソルを動かす（Visual なら選択の端が動く）
    Move(Motion),
    /// 続きのキーを待つ（`g` `]` `[` `<Leader>`）
    Lead(Lead),
    /// オペレータを待つ（Normal の `d` `y` `c`）
    Operator(Operator),
    /// 範囲にオペレータを当てる
    Apply(Operator, Span),
    /// カーソルのセルを書き始める
    Edit(Caret),
    /// 空の行を足して書き始める（`o` `O`）
    OpenRow(PutSide),
    /// レジスタから貼る（`p` `P`）
    Paste(PutSide),
    /// 選んでいる範囲に貼る（Visual の `p` `P`）
    PasteOver,
    /// その形で選び始める（もうその形なら選択をやめる）
    ToggleVisual(Shape),
    /// 選択の起点とカーソルを入れ替える
    SwapEnds,
    Undo,
    Redo,
    /// 検索バーに頼む（選択は外す）
    Find(FindRequest),
    /// Vim のコマンドライン（`:`）を開く（選択は外す）
    CommandLine,
    /// タブを選ぶ（`gt` `gT` `]b` `[b` `]B` `[B`）
    Tab(TabMove),
    /// アプリのコマンドを呼ぶ（`<Leader>` のあとのキー）
    App(CommandId),
    /// 次の 1 文字を待って捨てる（`q` `@` などテキストで次の 1 文字を待つキー）
    Skip(CharCommand),
}

/// オペレータを当てる範囲
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Span {
    /// 選んでいる範囲（Visual）
    Selection,
    /// カーソルのセル 1 つ（`s` `S` `C` `cc`。回数は見ない）
    Cell,
    /// カーソルから右へ回数個のセル（`x` `dl` `dw` `de`）
    Cells,
    /// カーソルから行の終わりまで（`D` `d$`）
    RowEnd,
    /// カーソルの行の、カーソルと回数の列（`d5|` は E 列）の間のセル。テキストの `|` と同じく、右へなら回数の列を、
    /// 左へならカーソルのセルを含まない。同じ列なら空
    ToColumn,
    /// カーソルの行から下へ回数分の行（`dd` `Y`）
    Rows,
    /// 選んでいる範囲にかかる行（Visual の `Y`。セルを選んでいても行ごと）
    SelectedRows,
    /// カーソルの行から回数分下の行まで（`dj`）
    Down,
    /// 回数分上の行からカーソルの行まで（`dk`）
    Up,
    /// カーソルの行から最後の行（回数があればその行）まで（`dG`）
    ToLastRow,
    /// 最初の行（回数があればその行）からカーソルの行まで（`dgg`）
    ToFirstRow,
}

/// テキストの割り当て先を、表の言葉に読み替える。`None` は表では受け付けないキー（キーガイドにも出さない）
fn translated(bound: Bound, place: Place) -> Option<TableMeaning> {
    use Place::{AfterOperator, Normal, Visual};
    match (bound, place) {
        (Bound::Motion(motion), AfterOperator(operator)) => {
            Some(TableMeaning::Apply(Operator::of(operator)?, reach(motion)?))
        }
        // 直前の検索を繰り返すキーは、検索バーに頼む
        (Bound::Motion(command::Motion::SearchAgain(way)), Normal | Visual(_)) => {
            Some(TableMeaning::Find(match way {
                Way::Same => FindRequest::Next,
                Way::Reversed => FindRequest::Previous,
            }))
        }
        (Bound::Motion(motion), Normal | Visual(_)) => moved(motion).map(TableMeaning::Move),
        // 同じオペレータを重ねたら行（`dd` `yy`）。`cc` はセルを書き直す
        (Bound::Operator(operator), AfterOperator(pending)) if operator == pending => {
            let operator = Operator::of(operator)?;
            let span = match operator {
                Operator::Change => Span::Cell,
                Operator::Delete | Operator::Yank => Span::Rows,
            };
            Some(TableMeaning::Apply(operator, span))
        }
        (Bound::Operator(operator), Normal) => Operator::of(operator).map(TableMeaning::Operator),
        (Bound::Operator(operator), Visual(_)) => Some(TableMeaning::Apply(
            Operator::of(operator)?,
            Span::Selection,
        )),
        // `]` `[` も `g` と同じく次のキーまで読む。そのあとで表が受けるのは、Normal のタブを選ぶキー
        // （`]b` `[b` `]B` `[B`）だけ
        (Bound::Lead(lead @ (Lead::G | Lead::Bracket(_))), _) => Some(TableMeaning::Lead(lead)),
        (Bound::Command(command), Normal) => normal_command(command),
        (Bound::Command(command), Visual(_)) => visual_command(command),
        // 1 文字待ちは、どこでも次の 1 文字を待って捨てる（オペレータのあとの `f` `'` は、オペレータも捨てる）
        (Bound::Wait(command), _) => Some(TableMeaning::Skip(command)),
        // オペレータのあとは、範囲を決めるキー（と `g` `]` `[`）だけ。ほかの前置き・テキストオブジェクト・範囲の形を
        // 決めるキーは使わない。`<Leader>` は割り当ての表にない（[`meaning`]）
        (Bound::Operator(_) | Bound::Command(_), AfterOperator(_))
        | (
            Bound::Lead(Lead::Z | Lead::Scroll | Lead::Leader) | Bound::Object(_) | Bound::Force(_),
            _,
        ) => None,
    }
}

/// Normal・Visual のモーション → カーソルの動き。セルには単語も WORD もないので、`w` `W` と語の終わりへの `e` `E` は
/// 次のセル、`b` `B` は前のセル
const fn moved(motion: command::Motion) -> Option<Motion> {
    use command::Motion as M;
    Some(match motion {
        M::Left => Motion::Left,
        M::Right => Motion::Right,
        M::Up => Motion::Up,
        M::Down => Motion::Down,
        M::WordForward(_) | M::WordEnd(_) => Motion::NextCell,
        M::WordBackward(_) => Motion::PreviousCell,
        M::LineStart | M::FirstNonBlank => Motion::RowStart,
        M::LineEnd => Motion::RowEnd,
        M::Column => Motion::Column,
        M::FirstLine => Motion::FirstRow,
        M::LastLine => Motion::LastRow,
        _ => return None,
    })
}

/// オペレータのあとのモーション → オペレータを当てる範囲（`w` `W` `e` `E` は右のセル。`b` `B` は受け付けない）
const fn reach(motion: command::Motion) -> Option<Span> {
    use command::Motion as M;
    Some(match motion {
        M::Right | M::WordForward(_) | M::WordEnd(_) => Span::Cells,
        M::LineEnd => Span::RowEnd,
        M::Column => Span::ToColumn,
        M::Down => Span::Down,
        M::Up => Span::Up,
        M::LastLine => Span::ToLastRow,
        M::FirstLine => Span::ToFirstRow,
        _ => return None,
    })
}

/// Normal のコマンド
fn normal_command(command: CommandKind) -> Option<TableMeaning> {
    Some(match command {
        CommandKind::Insert(InsertAt::Cursor | InsertAt::FirstNonBlank) => {
            TableMeaning::Edit(Caret::Start)
        }
        CommandKind::Insert(InsertAt::After | InsertAt::LineEnd) => TableMeaning::Edit(Caret::End),
        CommandKind::OpenLine(direction) => TableMeaning::OpenRow(side(direction)),
        CommandKind::Operate(Operation {
            operator, target, ..
        }) => {
            let operator = Operator::of(operator)?;
            let span = match (operator, target) {
                (Operator::Change, _) => Span::Cell,
                // オペレータのあとのモーションと同じく読む（`x` は `dl` で右のセル、`D` は `d$`。`X` は `dh` で
                // 受け付けない）
                (Operator::Delete, Target::Motion(motion)) => reach(motion)?,
                // 表では行をヤンクする（テキストの `Y` は `y$`）
                (Operator::Yank, Target::Motion(command::Motion::LineEnd)) => Span::Rows,
                _ => return None,
            };
            TableMeaning::Apply(operator, span)
        }
        CommandKind::Put(Put {
            side,
            cursor: PutCursor::OnText,
        }) => TableMeaning::Paste(side),
        CommandKind::Undo => TableMeaning::Undo,
        other => return either_command(other),
    })
}

/// Visual のコマンド（オペレータを当てるものは、選んでいる範囲に当てる。選んだ行全体にヤンクする `Y` だけは、
/// 表の Normal の `Y` と同じく行をコピーする）
fn visual_command(command: CommandKind) -> Option<TableMeaning> {
    Some(match command {
        CommandKind::SwapEnds(_) => TableMeaning::SwapEnds,
        CommandKind::Operate(Operation {
            operator, target, ..
        }) => {
            let operator = Operator::of(operator)?;
            let span = match (operator, target) {
                (Operator::Yank, Target::SelectedLines(_)) => Span::SelectedRows,
                _ => Span::Selection,
            };
            TableMeaning::Apply(operator, span)
        }
        CommandKind::Put(Put {
            cursor: PutCursor::OnText,
            ..
        }) => TableMeaning::PasteOver,
        other => return either_command(other),
    })
}

/// Normal でも Visual でも同じ意味のコマンド
const fn either_command(command: CommandKind) -> Option<TableMeaning> {
    Some(match command {
        // `Ctrl-V`（矩形）も、表ではセルの範囲
        CommandKind::Visual(VisualKind::Char | VisualKind::Block) => {
            TableMeaning::ToggleVisual(Shape::Cells)
        }
        CommandKind::Visual(VisualKind::Line) => TableMeaning::ToggleVisual(Shape::Rows),
        CommandKind::Redo => TableMeaning::Redo,
        // `/` `?` は検索バーを開く（向きは検索バーで選ぶ）
        CommandKind::CommandLine(
            CommandLineKind::SearchForward | CommandLineKind::SearchBackward,
            _,
        ) => TableMeaning::Find(FindRequest::Open),
        CommandKind::CommandLine(CommandLineKind::Ex, _) => TableMeaning::CommandLine,
        CommandKind::Scroll(Scroll::Page { size, direction }) => {
            TableMeaning::Move(match (size, direction) {
                (PageSize::Half, Direction::Forward) => Motion::HalfPageDown,
                (PageSize::Half, Direction::Backward) => Motion::HalfPageUp,
                (PageSize::Full, Direction::Forward) => Motion::PageDown,
                (PageSize::Full, Direction::Backward) => Motion::PageUp,
            })
        }
        CommandKind::Tab(tab) => TableMeaning::Tab(tab),
        _ => return None,
    })
}

/// タブを選ぶキーの頼み。頼みの型は、Shell がテキストのタブの Vim から受けるものと同じ
fn tab_requests(tab: TabMove, count: Option<usize>) -> Vec<TabRequest> {
    use vim::keymap::TabMove as T;
    let tab = match tab {
        TabMove::Neighbor(direction) => T::Neighbor(direction),
        TabMove::Cycle(direction) => T::Cycle(direction),
        TabMove::End(direction) => T::End(direction),
        TabMove::Alternate => T::Alternate,
    };
    vim::keymap::tab_requests(tab, count)
}

/// 行を入れる側（下に開く `o`（Forward）は後ろ）
const fn side(direction: Direction) -> PutSide {
    match direction {
        Direction::Forward => PutSide::After,
        Direction::Backward => PutSide::Before,
    }
}

/// 前置き `lead` のあとで打った `ch` の、表での意味（`None` は受け付けない）。`<Leader>` とそのあとのキーは
/// テキストと同じで（Normal・Visual だけ）、ほかは割り当ての表を引いて読み替える。読み替えると今の表の動きと違って
/// しまうキーだけは、ここで決める
fn meaning(keymap: &Keymap, lead: Option<Lead>, ch: char, place: Place) -> Option<TableMeaning> {
    let key = VimKey::Char(ch);
    if lead == Some(Lead::Leader) {
        return keymap.leader.command(ch).map(TableMeaning::App);
    }
    let after_operator = matches!(place, Place::AfterOperator(_));
    if lead.is_none() && !after_operator && keymap.leader.key == Some(key) {
        return Some(TableMeaning::Lead(Lead::Leader));
    }
    let bound = keymap.lookup(lead, key, place)?;
    match (lead, ch, place, bound) {
        // 空白はテキストでは右へ動き、Visual の `R` はテキストでは選んだ行全体を書き換える。表ではどちらも何もしない
        // （Visual の `X` `D` `C` `S` は選択に当てる）
        (None, ' ', _, Bound::Motion(_)) | (None, 'R', Place::Visual(_), Bound::Command(_)) => None,
        _ => translated(bound, place),
    }
}

/// Ctrl と `ch` の、表での意味: 場所によらず、前置きのない Normal の行を引いて、その場所で読み替える
fn control_meaning(keymap: &Keymap, ch: char, place: Place) -> Option<TableMeaning> {
    keymap
        .lookup(None, VimKey::Control(ch), Place::Normal)
        .and_then(|bound| translated(bound, place))
}

/// 回数どうしを掛ける（`2d3d` は 6 行）
fn total(before: Option<usize>, count: Option<usize>) -> Option<usize> {
    match (before, count) {
        (None, None) => None,
        (before, count) => Some(
            before
                .unwrap_or(1)
                .saturating_mul(count.unwrap_or(1))
                .min(MAX_COUNT),
        ),
    }
}

/// 回数を打ちかけのところに 1 桁足す
fn push_digit(count: Option<usize>, digit: u32) -> usize {
    let digit = usize::try_from(digit).unwrap_or(0);
    count
        .unwrap_or(0)
        .saturating_mul(10)
        .saturating_add(digit)
        .min(MAX_COUNT)
}

impl Table {
    /// ステータスバーに出す入力途中のキー（例: `2d`）
    #[must_use]
    pub fn pending_keys(&self) -> String {
        let mut keys = String::new();
        if let Some((operator, count)) = self.pending.operator {
            keys.extend(count.map(|count| count.to_string()));
            keys.push_str(operator.vim().key());
        }
        keys.extend(self.pending.count.map(|count| count.to_string()));
        keys.extend(self.pending.lead.map(Lead::key));
        keys.extend(self.pending.skip.map(CharCommand::key));
        keys
    }

    /// キーを打つ場所（割り当ての表を引くときの場所。Visual は、行を選んでいても文字の Visual として引く）。セルを
    /// 書いている途中は `None`
    fn place(&self) -> Option<Place> {
        let operator = self.pending.operator.map(|(operator, _)| operator.vim());
        match (self.mode, operator) {
            (Mode::Normal | Mode::Visual { .. }, Some(operator)) => {
                Some(Place::AfterOperator(operator))
            }
            (Mode::Normal, None) => Some(Place::Normal),
            (Mode::Visual { .. }, None) => Some(Place::Visual(VisualKind::Char)),
            (Mode::Editing { .. }, _) => None,
        }
    }
}

impl Step<'_, '_> {
    pub(super) fn vim_key(&mut self, input: KeyInput) -> bool {
        match (input.key, input.modifier) {
            (Key::Escape, _) | (Key::Char('['), Modifier::Control) => {
                self.escape();
                true
            }
            (Key::Char(ch), Modifier::Control) => self.control(ch),
            (Key::Char(ch), _) => {
                self.vim_char(ch);
                true
            }
            (key, modifier) => {
                // 文字でないキーは、打ちかけのオペレータを取り消してから扱う
                let count = self.table.pending.count;
                self.table.pending = Pending::default();
                self.special_key(key, modifier, count)
            }
        }
    }

    /// Ctrl と文字。打ちかけは回数だけを残して捨て、前置きのない Normal の行を引く（表では Ctrl のキーが
    /// モードとオペレータによらず同じに効く。テキストでは Visual の `Ctrl-R`・`d` のあとの `Ctrl-D` は効かない）。
    /// 受け付けないものはアプリのショートカットに任せる
    fn control(&mut self, ch: char) -> bool {
        let count = self.table.pending.count;
        self.table.pending = Pending::default();
        let Some(place) = self.table.place() else {
            return false;
        };
        let Some(key) = control_meaning(&self.table.settings.vim_keys, ch, place) else {
            return false;
        };
        self.run(
            key,
            Pending {
                count,
                ..Pending::default()
            },
        );
        true
    }

    fn vim_char(&mut self, ch: char) {
        let pending = self.table.pending;
        // 1 文字待ちのあとの 1 文字: 捨てて、キーによっては知らせる（Shell は打つたびに知らせを消すので、知らせるのは
        // 待っていた 1 文字を受けたとき）
        if let Some(skip) = pending.skip {
            self.table.pending = Pending::default();
            if let Some(notice) = skip_notice(skip) {
                self.notify(notice);
            }
            return;
        }
        match (ch.to_digit(10), pending.lead) {
            // 前置き（`g`）のあとの数字は受け付けず、打ちかけを捨てる（Vim と同じく `g3` は効かない。回数は `3gt` の
            // ように前置きの前に打つ）
            (Some(_), Some(lead)) if lead != Lead::Leader => {
                self.table.pending = Pending::default();
                return;
            }
            (Some(digit), None) if digit != 0 || pending.count.is_some() => {
                self.table.pending.count = Some(push_digit(pending.count, digit));
                return;
            }
            _ => {}
        }
        let keymap = &self.table.settings.vim_keys;
        let found = self
            .table
            .place()
            .and_then(|place| meaning(keymap, pending.lead, ch, place));
        match found {
            Some(key) => self.run(key, pending),
            None => self.table.pending = Pending::default(),
        }
    }

    /// 読み替えたキーを当てる。前置きなら打ちかけに足して続きを待ち、そうでなければ打ちかけを捨ててから当てる
    fn run(&mut self, key: TableMeaning, pending: Pending) {
        let count = total(
            pending.operator.and_then(|(_, before)| before),
            pending.count,
        );
        self.table.pending = Pending::default();
        match key {
            TableMeaning::Lead(lead) => {
                self.table.pending = Pending {
                    lead: Some(lead),
                    ..pending
                };
            }
            TableMeaning::Operator(operator) => {
                self.table.pending.operator = Some((operator, count));
            }
            TableMeaning::Move(motion) => self.move_by(motion, count),
            TableMeaning::Apply(operator, span) => match self.span(span, count) {
                Some(span) => self.operate(operator, span),
                // 範囲が空（カーソルの列での `d|`）: テキストの Vim と同じく、`c` はそのセルを先頭から書き始め、
                // `d` `y` は何もしない
                None if operator == Operator::Change => self.start_editing(None, Caret::Start),
                None => {}
            },
            TableMeaning::Edit(caret) => self.start_editing(None, caret),
            TableMeaning::OpenRow(side) => self.open_row(side, count),
            TableMeaning::Paste(side) => self.paste(side, count),
            TableMeaning::PasteOver => {
                let span = self.target();
                self.paste_over(span);
            }
            TableMeaning::ToggleVisual(shape) => self.toggle_visual(shape),
            TableMeaning::SwapEnds => {
                if let Mode::Visual { anchor, shape } = self.table.mode {
                    self.table.mode = Mode::Visual {
                        anchor: self.table.cursor,
                        shape,
                    };
                    self.table.cursor = anchor;
                }
            }
            TableMeaning::Undo => self.repeat(TableEffect::Undo, count),
            TableMeaning::Redo => self.repeat(TableEffect::Redo, count),
            TableMeaning::Find(request) => {
                self.collapse();
                self.out.push(TableEffect::Find(request));
            }
            TableMeaning::CommandLine => {
                self.collapse();
                self.out.push(TableEffect::OpenCommandLine);
            }
            // テキストと同じく、Visual なら選択をやめてから移る
            TableMeaning::Tab(tab) => {
                self.collapse();
                let requests = tab_requests(tab, count);
                self.out.extend(requests.into_iter().map(TableEffect::Tabs));
            }
            // テキストと同じく、Visual の選択はそのまま
            TableMeaning::App(command) => self.out.push(TableEffect::RunApp(command)),
            TableMeaning::Skip(skip) => self.table.pending.skip = Some(skip),
        }
    }

    /// 頼みを回数分（なければ 1 回）
    fn repeat(&mut self, effect: TableEffect, count: Option<usize>) {
        self.out.extend(iter::repeat_n(effect, count.unwrap_or(1)));
    }

    /// オペレータを当てる範囲（空なら `None`）
    fn span(&self, span: Span, count: Option<usize>) -> Option<Selection> {
        let row = self.table.cursor.row;
        let times = count.unwrap_or(1);
        Some(match span {
            Span::Selection => self.target(),
            Span::Cell => self.cells(1),
            Span::Cells => self.cells(times),
            Span::RowEnd => self.cells(self.sheet().last().column + 1),
            Span::Rows => self.lines(times),
            Span::SelectedRows => {
                let rect = self.target().rect;
                self.rows(rect.top(), rect.bottom())
            }
            Span::Down => self.rows(row, self.shown().below(row, times)),
            Span::Up => self.rows(self.shown().above(row, times), row),
            Span::ToLastRow => self.rows(row, last_row(self.view, count)),
            Span::ToFirstRow => self.rows(first_row(self.view, count), row),
            Span::ToColumn => return self.to_column(count),
        })
    }

    /// カーソルの行の、カーソルと回数の列の間のセル（[`Span::ToColumn`]。同じ列なら `None`）
    fn to_column(&self, count: Option<usize>) -> Option<Selection> {
        let cursor = self.table.cursor;
        let target = column_of(self.view, count);
        let (left, right) = match target.cmp(&cursor.column) {
            Ordering::Greater => (cursor.column, target - 1),
            Ordering::Less => (target, cursor.column - 1),
            Ordering::Equal => return None,
        };
        Some(Selection {
            rect: Rect::new(
                CellPos::new(cursor.row, left),
                CellPos::new(cursor.row, right),
            ),
            shape: Shape::Cells,
        })
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn total_is_none_only_without_any_count() {
        assert_eq!(total(None, None), None);
        assert_eq!(total(Some(2), None), Some(2));
        assert_eq!(total(None, Some(3)), Some(3));
        assert_eq!(total(Some(2), Some(3)), Some(6));
    }

    #[test]
    fn digits_build_a_count_up_to_the_limit() {
        let count = "123".chars().fold(None, |count, ch| {
            Some(push_digit(count, ch.to_digit(10).unwrap_or(0)))
        });
        assert_eq!(count, Some(123));
        assert_eq!(push_digit(Some(MAX_COUNT), 9), MAX_COUNT);
    }

    proptest! {
        #[test]
        fn total_is_commutative_and_bounded(
            before in proptest::option::of(1..=MAX_COUNT),
            count in proptest::option::of(1..=MAX_COUNT),
        ) {
            prop_assert_eq!(total(before, count), total(count, before));
            prop_assert!(total(before, count).is_none_or(|total| (1..=MAX_COUNT).contains(&total)));
        }
    }
}
