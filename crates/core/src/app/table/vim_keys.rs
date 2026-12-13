//! Vim のキー。テキストの Vim と同じキーの割り当ての表（[`crate::vim::keymap`]。設定の
//! [`Settings::bindings`](super::Settings::bindings)）を引き、割り当て先（テキストの言葉: 語・行・文字）を
//! 表の言葉（[`TableMeaning`]: セル・行）に読み替える（[`translated`]）。表に専用の割り当ての表はないので、
//! 割り当てを替えれば表のキーも変わり、`gt` `gT` も同じ `g` の行から、`]b` `[b` も同じ `]` `[` の行から効く。
//!
//! 回数・オペレータ（`d` `y` `c`）・前置き（`g` `]` `[`）は [`Pending`] に貯める。読み替えられない
//! 割り当て先（テキストオブジェクト・`z` `Z`・語の終わりへ戻るなど）は受け付けず、打ちかけを捨てる。テキストで次の 1 文字を
//! 待つキー（`q` `@` `"` `m` `'` `` ` `` `f` `F` `t` `T` `r`）は、受けて次の 1 文字も捨てる（[`Skip`]。捨てた文字で
//! セルを書き始めない）。
//! 読み替えると今の表の動きと違ってしまう少しのキーは、表を引く前に見る（[`meaning`]）。
//!
//! キーガイド（[`Table::key_guide`]。`guide`）も同じ表から作り、読み替えられる行だけを出す。
//!
//! 表が受け付けた行は、使った割り当て（[`Table::used`]）として覚える（テキストの Vim と同じ鍵で使用回数に数える）。

mod guide;
pub(super) mod ledger;

use std::cmp::Ordering;
use std::iter;

use super::motion::{Motion, column_of, first_row, last_row};
use super::operator::Operator;
use super::{
    Caret, FindRequest, Mode, Notice, Selection, Shape, Step, Table, TableEffect, TableUse,
};
use crate::command::CommandId;
use crate::key::{Key, KeyInput, MAX_COUNT, Modifier};
use crate::pattern::Direction;
use crate::sheet::{CellPos, Rect};
use crate::vim::keymap::{
    self, Binding, Bound, CharCommand, CharFind, CharFindStop, InsertAt, KeyCommand, Lead, Leader,
    MarkJump, PutSide, TabMove, VimKey, VisualKind,
};
use crate::vim::{CommandLineKind, UsePlace};

/// 入力途中のキー（`2d3` `dg` など）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) struct Pending {
    count: Option<usize>,
    /// オペレータと、その前に入力した回数
    operator: Option<(Operator, Option<usize>)>,
    /// 前置き（表で待つのは `g` `]` `[` `<Leader>`）
    lead: Option<Lead>,
    /// 捨てるために待っている次の 1 文字
    skip: Option<Skip>,
}

/// 受け付けずに捨てるために待つ、次の 1 文字（テキストの Vim で次の 1 文字を待つキーのあと。`qa` `@a` `ra` の `a` で
/// セルを書き始めない）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Skip {
    /// `q` のあとのマクロのレジスタ（表ではマクロを記録できない）
    MacroRegister,
    /// 1 文字を待つキー（`@` `"` `m` `'` `` ` `` `f` `F` `t` `T` `r`）のあとの 1 文字。表にはマクロの再生・選べる
    /// レジスタ・印・セルの中の文字を探す動きがない
    CharOf(CharCommand),
}

impl Skip {
    /// 待っている間にステータスバーに出すキー（既定の割り当ての字）
    const fn key(self) -> char {
        match self {
            Self::MacroRegister => 'q',
            Self::CharOf(command) => match command {
                CharCommand::Replace => 'r',
                CharCommand::Find(CharFind {
                    direction: Direction::Forward,
                    stop: CharFindStop::On,
                }) => 'f',
                CharCommand::Find(CharFind {
                    direction: Direction::Backward,
                    stop: CharFindStop::On,
                }) => 'F',
                CharCommand::Find(CharFind {
                    direction: Direction::Forward,
                    stop: CharFindStop::Before,
                }) => 't',
                CharCommand::Find(CharFind {
                    direction: Direction::Backward,
                    stop: CharFindStop::Before,
                }) => 'T',
                CharCommand::SetMark => 'm',
                CharCommand::JumpMark(MarkJump::Line) => '\'',
                CharCommand::JumpMark(MarkJump::Exact) => '`',
                CharCommand::Record => 'q',
                CharCommand::Play => '@',
                CharCommand::Register => '"',
            },
        }
    }

    /// 捨てたときの知らせ。マクロ（`q` `@`）だけ知らせる（表にはキーを打ち直す再生がなく、記録・再生したつもりで
    /// 続けないように）。ほかは知らせない（受け付けないほかのキーと同じ。効かないことがすぐ見える）
    fn notice(self) -> Option<Notice> {
        match self {
            Self::MacroRegister | Self::CharOf(CharCommand::Record) => {
                Some(Notice::NoMacroRecording)
            }
            Self::CharOf(CharCommand::Play) => Some(Notice::NoMacroPlaying),
            Self::CharOf(_) => None,
        }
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
    /// 次の 1 文字を待って捨てる（`q` `@` などテキストで次の 1 文字を待つキー。[`Skip`]）
    Skip(Skip),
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
fn translated(bound: Bound, place: keymap::Place) -> Option<TableMeaning> {
    use keymap::Place::{AfterOperator, Normal, Visual};
    match (bound, place) {
        (Bound::Motion(motion), AfterOperator(operator)) => {
            Some(TableMeaning::Apply(Operator::of(operator)?, reach(motion)?))
        }
        (Bound::Motion(motion), Normal | Visual) => moved(motion).map(TableMeaning::Move),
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
        (Bound::Operator(operator), Visual) => Some(TableMeaning::Apply(
            Operator::of(operator)?,
            Span::Selection,
        )),
        (Bound::Lead(Lead::G), _) => Some(TableMeaning::Lead(Lead::G)),
        // `]` `[` も `g` と同じく次のキーまで読む。そのあとで表が受けるのは、Normal のタブを選ぶキー
        // （`]b` `[b` `]B` `[B`）だけ
        (Bound::Lead(lead @ Lead::Bracket(_)), _) => Some(TableMeaning::Lead(lead)),
        // `<Leader>` とそのあとのキーは、テキストと同じ（Normal・Visual だけ）
        (Bound::Lead(Lead::Leader), Normal | Visual) => Some(TableMeaning::Lead(Lead::Leader)),
        (Bound::App(command), Normal | Visual) => Some(TableMeaning::App(command)),
        (Bound::Command(command), Normal) => normal_command(command),
        (Bound::Command(command), Visual) => visual_command(command),
        // 1 文字待ちは、どこでも次の 1 文字を待って捨てる（オペレータのあとの `f` `'` は、オペレータも捨てる）
        (Bound::Char(command), _) => Some(TableMeaning::Skip(Skip::CharOf(command))),
        // オペレータのあとは、範囲を決めるキー（と `g` `]` `[`）だけ。ほかの前置き・テキストオブジェクトは使わない
        (
            Bound::Operator(_) | Bound::Command(_) | Bound::App(_) | Bound::Lead(Lead::Leader),
            AfterOperator(_),
        )
        | (Bound::Lead(Lead::Z | Lead::Scroll) | Bound::TextObject(_), _) => None,
    }
}

/// Normal・Visual のモーション → カーソルの動き。セルには単語も WORD もないので、`w` `W` と語の終わりへの `e` `E` は
/// 次のセル、`b` `B` は前のセル
const fn moved(motion: keymap::Motion) -> Option<Motion> {
    use keymap::Motion as M;
    Some(match motion {
        M::Left => Motion::Left,
        M::Right => Motion::Right,
        M::Up => Motion::Up,
        M::Down => Motion::Down,
        M::WordForward { .. } | M::WordEnd { .. } => Motion::NextCell,
        M::WordBackward { .. } => Motion::PreviousCell,
        M::LineStart | M::FirstNonBlank => Motion::RowStart,
        M::LineEnd => Motion::RowEnd,
        M::Column => Motion::Column,
        M::FirstLine(_) => Motion::FirstRow,
        M::LastLine(_) => Motion::LastRow,
        _ => return None,
    })
}

/// オペレータのあとのモーション → オペレータを当てる範囲（`w` `W` `e` `E` は右のセル。`b` `B` は受け付けない）
const fn reach(motion: keymap::Motion) -> Option<Span> {
    use keymap::Motion as M;
    Some(match motion {
        M::Right | M::WordForward { .. } | M::WordEnd { .. } => Span::Cells,
        M::LineEnd => Span::RowEnd,
        M::Column => Span::ToColumn,
        M::Down => Span::Down,
        M::Up => Span::Up,
        M::LastLine(_) => Span::ToLastRow,
        M::FirstLine(_) => Span::ToFirstRow,
        _ => return None,
    })
}

/// Normal のコマンド
fn normal_command(command: KeyCommand) -> Option<TableMeaning> {
    Some(match command {
        KeyCommand::Insert(InsertAt::Cursor | InsertAt::FirstNonBlank) => {
            TableMeaning::Edit(Caret::Start)
        }
        KeyCommand::Insert(InsertAt::After | InsertAt::LineEnd) => TableMeaning::Edit(Caret::End),
        KeyCommand::OpenLine(direction) => TableMeaning::OpenRow(side(direction)),
        KeyCommand::Operate(keymap::Operator::Change, _)
        | KeyCommand::OperateLines(keymap::Operator::Change) => {
            TableMeaning::Apply(Operator::Change, Span::Cell)
        }
        // オペレータのあとのモーションと同じく読む（`x` は `dl` で右のセル、`D` は `d$`。`X` は `dh` で受け付けない）
        KeyCommand::Operate(keymap::Operator::Delete, motion) => {
            TableMeaning::Apply(Operator::Delete, reach(motion)?)
        }
        // 表では行をヤンクする（テキストの `Y` は `y$`）
        KeyCommand::Operate(keymap::Operator::Yank, keymap::Motion::LineEnd) => {
            TableMeaning::Apply(Operator::Yank, Span::Rows)
        }
        KeyCommand::Put(side) => TableMeaning::Paste(side),
        KeyCommand::Undo => TableMeaning::Undo,
        other => return either_command(other),
    })
}

/// Visual のコマンド（オペレータを当てるものは、選んでいる範囲に当てる。選んだ行全体にヤンクする `Y` だけは、
/// 表の Normal の `Y` と同じく行をコピーする）
fn visual_command(command: KeyCommand) -> Option<TableMeaning> {
    Some(match command {
        KeyCommand::SwapVisualEnds => TableMeaning::SwapEnds,
        KeyCommand::VisualLines {
            operator: keymap::Operator::Yank,
            ..
        } => TableMeaning::Apply(Operator::Yank, Span::SelectedRows),
        KeyCommand::Operate(operator, _)
        | KeyCommand::OperateLines(operator)
        | KeyCommand::VisualLines { operator, .. } => {
            TableMeaning::Apply(Operator::of(operator)?, Span::Selection)
        }
        KeyCommand::Put(_) => TableMeaning::PasteOver,
        other => return either_command(other),
    })
}

/// Normal でも Visual でも同じ意味のコマンド
const fn either_command(command: KeyCommand) -> Option<TableMeaning> {
    Some(match command {
        // `Ctrl-V`（矩形）も、表ではセルの範囲
        KeyCommand::Visual(VisualKind::Char | VisualKind::Block) => {
            TableMeaning::ToggleVisual(Shape::Cells)
        }
        KeyCommand::Visual(VisualKind::Line) => TableMeaning::ToggleVisual(Shape::Rows),
        KeyCommand::Redo => TableMeaning::Redo,
        KeyCommand::SearchAgain { reversed: false } => TableMeaning::Find(FindRequest::Next),
        KeyCommand::SearchAgain { reversed: true } => TableMeaning::Find(FindRequest::Previous),
        // `/` `?` は検索バーを開く（向きは検索バーで選ぶ）
        KeyCommand::CommandLine(
            CommandLineKind::SearchForward | CommandLineKind::SearchBackward,
        ) => TableMeaning::Find(FindRequest::Open),
        KeyCommand::CommandLine(CommandLineKind::Ex) => TableMeaning::CommandLine,
        KeyCommand::ScrollPage { half, direction } => TableMeaning::Move(match (half, direction) {
            (true, Direction::Forward) => Motion::HalfPageDown,
            (true, Direction::Backward) => Motion::HalfPageUp,
            (false, Direction::Forward) => Motion::PageDown,
            (false, Direction::Backward) => Motion::PageUp,
        }),
        KeyCommand::Tab(tab) => TableMeaning::Tab(tab),
        // 表にはキーを打ち直す再生（`.`・マクロ）がない
        KeyCommand::ToggleRecording => TableMeaning::Skip(Skip::MacroRegister),
        _ => return None,
    })
}

/// 行を入れる側（下に開く `o`（Forward）は後ろ）
const fn side(direction: Direction) -> PutSide {
    match direction {
        Direction::Forward => PutSide::After,
        Direction::Backward => PutSide::Before,
    }
}

/// 前置き `lead` のあとで打った `ch` の、表での意味（`None` は受け付けない）。割り当ての表と `<Leader>` を
/// テキストと同じく引いて（[`keymap::lookup_with`]）読み替える。読み替えると今の表の動きと違ってしまうキーだけは、
/// ここで決める
fn meaning(
    bindings: &[Binding],
    leader: &Leader,
    lead: Option<Lead>,
    ch: char,
    place: keymap::Place,
) -> Option<TableMeaning> {
    let bound = keymap::lookup_with(bindings, leader, lead, VimKey::Char(ch), place)?;
    match (lead, ch, place, bound) {
        // 空白はテキストでは右へ動き、Visual の `R` はテキストでは選んだ行全体を書き換える。表ではどちらも何もしない
        // （Visual の `X` `D` `C` `S` は選択に当てる。`<Leader>` にしたキーなら `<Leader>`）
        (None, ' ', _, Bound::Motion(_))
        | (None, 'R', keymap::Place::Visual, Bound::Command(_)) => None,
        _ => translated(bound, place),
    }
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
        keys.extend(self.pending.skip.map(Skip::key));
        keys
    }

    /// キーを打つ場所（割り当ての表を引くときの場所）。セルを書いている途中は `None`
    fn place(&self) -> Option<keymap::Place> {
        let operator = self.pending.operator.map(|(operator, _)| operator.vim());
        match (self.mode, operator) {
            (Mode::Normal | Mode::Visual { .. }, Some(operator)) => {
                Some(keymap::Place::AfterOperator(operator))
            }
            (Mode::Normal, None) => Some(keymap::Place::Normal),
            (Mode::Visual { .. }, None) => Some(keymap::Place::Visual),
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
        let bound = keymap::lookup(
            self.table.settings.bindings,
            None,
            VimKey::Control(ch),
            keymap::Place::Normal,
        );
        let Some(key) = bound.and_then(|bound| translated(bound, place)) else {
            return false;
        };
        // 表を引いた Normal の場所の行として数える（打った場所によらず、Normal の行が効く）
        self.note_key(key, None, VimKey::Control(ch), keymap::Place::Normal);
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
            if let Some(notice) = skip.notice() {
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
        let settings = &self.table.settings;
        let found = self.table.place().and_then(|place| {
            meaning(settings.bindings, &settings.leader, pending.lead, ch, place)
                .map(|key| (key, place))
        });
        match found {
            Some((key, place)) => {
                self.note_key(key, pending.lead, VimKey::Char(ch), place);
                self.run(key, pending);
            }
            None => self.table.pending = Pending::default(),
        }
    }

    /// 表で引いて受け付けた行（前置き `lead`・キー `chord`・引いた場所 `place`）を使った（[`Table::used`]）。
    /// `<Leader>` とそのあとのキーは表の行でないので数えない（呼んだアプリのコマンドで数える）。次の 1 文字を捨てる
    /// だけのキー（[`Skip`]）も、効かないので数えない
    fn note_key(
        &mut self,
        key: TableMeaning,
        lead: Option<Lead>,
        chord: VimKey,
        place: keymap::Place,
    ) {
        if matches!(
            key,
            TableMeaning::Lead(Lead::Leader) | TableMeaning::App(_) | TableMeaning::Skip(_)
        ) {
            return;
        }
        self.note_use(TableUse::Key {
            lead,
            chord,
            place: UsePlace::of(place),
        });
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
                let requests = keymap::tab_requests(tab, count);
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
