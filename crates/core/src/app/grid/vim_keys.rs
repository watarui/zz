//! Vim のキー。テキストの Vim と同じキーの割り当ての表（[`crate::vim::keymap`]。設定の
//! [`Settings::bindings`](super::Settings::bindings)）を引き、割り当て先（テキストの言葉: 語・行・文字）を
//! 表の言葉（[`GridKey`]: セル・行）に読み替える（[`translated`]）。表に専用の割り当ての表はないので、
//! 割り当てを替えれば表のキーも変わり、`gt` `gT` も同じ `g` の行から、`]b` `[b` も同じ `]` `[` の行から効く。
//!
//! 回数・オペレータ（`d` `y` `c`）・前置き（`g` `]` `[`）は [`Pending`] に貯める。読み替えられない
//! 割り当て先（テキストオブジェクト・`f` などの 1 文字待ち・`z` `Z`・語の終わりへ戻るなど）は受け付けず、打ちかけを捨てる。
//! 読み替えると今の表の動きと違ってしまう少しのキーは、表を引く前に見る（[`meaning`]）。
//!
//! キーガイド（[`Grid::key_guide`]）も同じ表から作り、読み替えられる行だけを出す。

pub(super) mod ledger;

use std::iter;

use super::motion::{Motion, first_row, last_row};
use super::operator::Operator;
use super::{Caret, Command, FindRequest, Grid, Mode, Place, Selection, Shape, Step};
use crate::command::CommandId;
use crate::key::{Key, KeyInput, MAX_COUNT, Modifier};
use crate::search::Direction;
use crate::vim::keymap::{
    self, Binding, Bound, Chord, InsertAt, KeyCommand, Lead, Leader, PutSide, TabMove, VisualKind,
};
use crate::vim::{KeyGuide, Prompt, Waiting};

/// 入力途中のキー（`2d3` `dg` など）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) struct Pending {
    count: Option<usize>,
    /// オペレータと、その前に入力した回数
    operator: Option<(Operator, Option<usize>)>,
    /// 前置き（表で待つのは `g` `]` `[` `<Leader>`）
    prefix: Option<Lead>,
}

/// 表でのキーの意味（テキストの割り当て先を読み替えたもの）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GridKey {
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
    OpenRow(Place),
    /// レジスタから貼る（`p` `P`）
    Paste(Place),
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
fn translated(bound: Bound, place: keymap::Place) -> Option<GridKey> {
    use keymap::Place::{AfterOperator, Normal, Visual};
    match (bound, place) {
        (Bound::Motion(motion), AfterOperator(operator)) => {
            Some(GridKey::Apply(Operator::of(operator)?, reach(motion)?))
        }
        (Bound::Motion(motion), Normal | Visual) => moved(motion).map(GridKey::Move),
        // 同じオペレータを重ねたら行（`dd` `yy`）。`cc` はセルを書き直す
        (Bound::Operator(operator), AfterOperator(pending)) if operator == pending => {
            let operator = Operator::of(operator)?;
            let span = match operator {
                Operator::Change => Span::Cell,
                Operator::Delete | Operator::Yank => Span::Rows,
            };
            Some(GridKey::Apply(operator, span))
        }
        (Bound::Operator(operator), Normal) => Operator::of(operator).map(GridKey::Operator),
        (Bound::Operator(operator), Visual) => {
            Some(GridKey::Apply(Operator::of(operator)?, Span::Selection))
        }
        (Bound::Lead(Lead::G), _) => Some(GridKey::Lead(Lead::G)),
        // `]` `[` も `g` と同じく次のキーまで読む。そのあとで表が受けるのは、Normal のタブを選ぶキー
        // （`]b` `[b` `]B` `[B`）だけ
        (Bound::Lead(lead @ Lead::Bracket(_)), _) => Some(GridKey::Lead(lead)),
        // `<Leader>` とそのあとのキーは、テキストと同じ（Normal・Visual だけ）
        (Bound::Lead(Lead::Leader), Normal | Visual) => Some(GridKey::Lead(Lead::Leader)),
        (Bound::App(command), Normal | Visual) => Some(GridKey::App(command)),
        (Bound::Command(command), Normal) => normal_command(command),
        (Bound::Command(command), Visual) => visual_command(command),
        // オペレータのあとは、範囲を決めるキー（と `g` `]` `[`）だけ。ほかの前置き・1 文字待ち・テキストオブジェクトは
        // 使わない
        (
            Bound::Operator(_) | Bound::Command(_) | Bound::App(_) | Bound::Lead(Lead::Leader),
            AfterOperator(_),
        )
        | (Bound::Lead(Lead::Z | Lead::Scroll) | Bound::Char(_) | Bound::TextObject(_), _) => None,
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
        M::Down => Span::Down,
        M::Up => Span::Up,
        M::LastLine(_) => Span::ToLastRow,
        M::FirstLine(_) => Span::ToFirstRow,
        _ => return None,
    })
}

/// Normal のコマンド
fn normal_command(command: KeyCommand) -> Option<GridKey> {
    Some(match command {
        KeyCommand::Insert(InsertAt::Cursor | InsertAt::FirstNonBlank) => {
            GridKey::Edit(Caret::Start)
        }
        KeyCommand::Insert(InsertAt::After | InsertAt::LineEnd) => GridKey::Edit(Caret::End),
        KeyCommand::OpenLine(direction) => GridKey::OpenRow(side(direction)),
        KeyCommand::Operate(keymap::Operator::Change, _)
        | KeyCommand::OperateLines(keymap::Operator::Change) => {
            GridKey::Apply(Operator::Change, Span::Cell)
        }
        // オペレータのあとのモーションと同じく読む（`x` は `dl` で右のセル、`D` は `d$`。`X` は `dh` で受け付けない）
        KeyCommand::Operate(keymap::Operator::Delete, motion) => {
            GridKey::Apply(Operator::Delete, reach(motion)?)
        }
        // 表では行をヤンクする（テキストの `Y` は `y$`）
        KeyCommand::Operate(keymap::Operator::Yank, keymap::Motion::LineEnd) => {
            GridKey::Apply(Operator::Yank, Span::Rows)
        }
        KeyCommand::Put(side) => GridKey::Paste(match side {
            PutSide::After => Place::After,
            PutSide::Before => Place::Before,
        }),
        KeyCommand::Undo => GridKey::Undo,
        other => return either_command(other),
    })
}

/// Visual のコマンド（オペレータを当てるものは、選んでいる範囲に当てる。選んだ行全体にヤンクする `Y` だけは、
/// 表の Normal の `Y` と同じく行をコピーする）
fn visual_command(command: KeyCommand) -> Option<GridKey> {
    Some(match command {
        KeyCommand::SwapVisualEnds => GridKey::SwapEnds,
        KeyCommand::VisualLines {
            operator: keymap::Operator::Yank,
            ..
        } => GridKey::Apply(Operator::Yank, Span::SelectedRows),
        KeyCommand::Operate(operator, _)
        | KeyCommand::OperateLines(operator)
        | KeyCommand::VisualLines { operator, .. } => {
            GridKey::Apply(Operator::of(operator)?, Span::Selection)
        }
        KeyCommand::Put(_) => GridKey::PasteOver,
        other => return either_command(other),
    })
}

/// Normal でも Visual でも同じ意味のコマンド
const fn either_command(command: KeyCommand) -> Option<GridKey> {
    Some(match command {
        // `Ctrl-v`（矩形）も、表ではセルの範囲
        KeyCommand::Visual(VisualKind::Char | VisualKind::Block) => {
            GridKey::ToggleVisual(Shape::Cells)
        }
        KeyCommand::Visual(VisualKind::Line) => GridKey::ToggleVisual(Shape::Rows),
        KeyCommand::Redo => GridKey::Redo,
        KeyCommand::SearchAgain { reversed: false } => GridKey::Find(FindRequest::Next),
        KeyCommand::SearchAgain { reversed: true } => GridKey::Find(FindRequest::Previous),
        // `/` `?` は検索バーを開く（向きは検索バーで選ぶ）
        KeyCommand::CommandLine(Prompt::SearchForward | Prompt::SearchBackward) => {
            GridKey::Find(FindRequest::Open)
        }
        KeyCommand::CommandLine(Prompt::Ex) => GridKey::CommandLine,
        KeyCommand::ScrollPage { half, direction } => GridKey::Move(match (half, direction) {
            (true, Direction::Forward) => Motion::HalfPageDown,
            (true, Direction::Backward) => Motion::HalfPageUp,
            (false, Direction::Forward) => Motion::PageDown,
            (false, Direction::Backward) => Motion::PageUp,
        }),
        KeyCommand::Tab(tab) => GridKey::Tab(tab),
        _ => return None,
    })
}

/// 行を入れる側（下に開く `o`（Forward）は後ろ）
const fn side(direction: Direction) -> Place {
    match direction {
        Direction::Forward => Place::After,
        Direction::Backward => Place::Before,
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
) -> Option<GridKey> {
    let bound = keymap::lookup_with(bindings, leader, lead, Chord::Char(ch), place)?;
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

impl Grid {
    /// ステータスバーに出す入力途中のキー（例: `2d`）
    #[must_use]
    pub fn pending_keys(&self) -> String {
        let mut keys = String::new();
        if let Some((operator, count)) = self.pending.operator {
            keys.extend(count.map(|count| count.to_string()));
            keys.push_str(operator.vim().key());
        }
        keys.extend(self.pending.count.map(|count| count.to_string()));
        keys.extend(self.pending.prefix.map(Lead::key));
        keys
    }

    /// 続きのキーを待っているなら、その待ち（キーガイドを出すもの。表では `g` `<Leader>` のあとと、Normal の `]` `[` の
    /// あとだけ。Visual・オペレータのあとの `]` `[` のあとに表が受けるキーはない）
    #[must_use]
    pub fn waiting(&self) -> Option<Waiting> {
        let place = self.place()?;
        match self.pending.prefix? {
            Lead::G => Some(Waiting::G(place)),
            Lead::Bracket(direction) if place == keymap::Place::Normal => {
                Some(Waiting::Bracket(direction, place))
            }
            Lead::Leader => Some(Waiting::Leader(place)),
            Lead::Bracket(_) | Lead::Z | Lead::Scroll => None,
        }
    }

    /// 今の待ちで出すキーガイド。割り当ての表のうち、表で受け付ける（読み替えられる）行だけから作る
    #[must_use]
    pub fn key_guide(&self) -> Option<KeyGuide> {
        let waiting = self.waiting()?;
        let place = self.place()?;
        let accepted: Vec<Binding> = self
            .settings
            .bindings
            .iter()
            .filter(|binding| translated(binding.bound, place).is_some())
            .copied()
            .collect();
        Some(waiting.guide(&accepted, &self.settings.leader))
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
                let count = self.grid.pending.count;
                self.grid.pending = Pending::default();
                self.special_key(key, modifier, count)
            }
        }
    }

    /// Ctrl と文字。打ちかけは回数だけを残して捨て、前置きのない Normal の行を引く（表では Ctrl のキーが
    /// モードとオペレータによらず同じに効く。テキストでは Visual の `Ctrl-r`・`d` のあとの `Ctrl-d` は効かない）。
    /// 受け付けないものはアプリのショートカットに任せる
    fn control(&mut self, ch: char) -> bool {
        let count = self.grid.pending.count;
        self.grid.pending = Pending::default();
        let Some(place) = self.grid.place() else {
            return false;
        };
        let bound = keymap::lookup(
            self.grid.settings.bindings,
            None,
            Chord::Control(ch),
            keymap::Place::Normal,
        );
        let Some(key) = bound.and_then(|bound| translated(bound, place)) else {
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
        let pending = self.grid.pending;
        match (ch.to_digit(10), pending.prefix) {
            // 前置き（`g`）のあとの数字は受け付けず、打ちかけを捨てる（Vim と同じく `g3` は効かない。回数は `3gt` の
            // ように前置きの前に打つ）
            (Some(_), Some(lead)) if lead != Lead::Leader => {
                self.grid.pending = Pending::default();
                return;
            }
            (Some(digit), None) if digit != 0 || pending.count.is_some() => {
                self.grid.pending.count = Some(push_digit(pending.count, digit));
                return;
            }
            _ => {}
        }
        let settings = &self.grid.settings;
        let key = self.grid.place().and_then(|place| {
            meaning(
                settings.bindings,
                &settings.leader,
                pending.prefix,
                ch,
                place,
            )
        });
        match key {
            Some(key) => self.run(key, pending),
            None => self.grid.pending = Pending::default(),
        }
    }

    /// 読み替えたキーを当てる。前置きなら打ちかけに足して続きを待ち、そうでなければ打ちかけを捨ててから当てる
    fn run(&mut self, key: GridKey, pending: Pending) {
        let count = total(
            pending.operator.and_then(|(_, before)| before),
            pending.count,
        );
        self.grid.pending = Pending::default();
        match key {
            GridKey::Lead(lead) => {
                self.grid.pending = Pending {
                    prefix: Some(lead),
                    ..pending
                };
            }
            GridKey::Operator(operator) => self.grid.pending.operator = Some((operator, count)),
            GridKey::Move(motion) => self.move_by(motion, count),
            GridKey::Apply(operator, span) => {
                let span = self.span(span, count);
                self.operate(operator, span);
            }
            GridKey::Edit(caret) => self.start_editing(None, caret),
            GridKey::OpenRow(place) => self.open_row(place, count),
            GridKey::Paste(place) => self.paste(place, count),
            GridKey::PasteOver => {
                let span = self.target();
                self.paste_over(span);
            }
            GridKey::ToggleVisual(shape) => self.toggle_visual(shape),
            GridKey::SwapEnds => {
                if let Mode::Visual { anchor, shape } = self.grid.mode {
                    self.grid.mode = Mode::Visual {
                        anchor: self.grid.cursor,
                        shape,
                    };
                    self.grid.cursor = anchor;
                }
            }
            GridKey::Undo => self.repeat(Command::Undo, count),
            GridKey::Redo => self.repeat(Command::Redo, count),
            GridKey::Find(request) => {
                self.collapse();
                self.out.push(Command::Find(request));
            }
            GridKey::CommandLine => {
                self.collapse();
                self.out.push(Command::OpenCommandLine);
            }
            GridKey::Tab(tab) => {
                let requests = keymap::tab_requests(tab, count);
                self.out.extend(requests.into_iter().map(Command::Tabs));
            }
            // テキストと同じく、Visual の選択はそのまま
            GridKey::App(command) => self.out.push(Command::RunApp(command)),
        }
    }

    /// 頼みを回数分（なければ 1 回）
    fn repeat(&mut self, command: Command, count: Option<usize>) {
        self.out.extend(iter::repeat_n(command, count.unwrap_or(1)));
    }

    /// オペレータを当てる範囲
    fn span(&self, span: Span, count: Option<usize>) -> Selection {
        let row = self.grid.cursor.row;
        let times = count.unwrap_or(1);
        match span {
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
        }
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
