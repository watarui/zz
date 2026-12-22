//! Vim のキー。テキストの Vim と同じ関数（[`parse()`]。割り当ての表は設定の
//! [`Settings::vim_keys`](super::Settings::vim_keys)）でキーを読み、打ち終えたコマンド（テキストの言葉: 語・行・
//! 文字）を表の言葉（[`TableMeaning`]: セル・行）に読み替えて（[`translated`]）当てる。表に専用の文法や割り当ての表は
//! ないので、割り当てを替えれば表のキーも変わる。
//!
//! 読み替えられないコマンド（テキストオブジェクト・`z` `Z`・字下げ・語の終わりへ戻るなど）は、テキストの Vim と同じ
//! 区切りでまとめて受けて、何もしない（`diw` の `w` で動いたり、`ra` の `a` でセルを書き始めたりしない）。表のレジスタは
//! 1 つなので、`"a` で選んだレジスタは見ない。
//! 読み替えると表の動きと違ってしまう少しのキーは、打ったキーで見分ける（[`read`]）。
//!
//! キーガイド（[`Table::key_guide`]。`guide`）も同じ [`read`] から作り、読み替えられるキーだけを出す。

mod guide;

use std::cmp::Ordering;
use std::{iter, mem};

use super::motion::{Motion, column_of, first_row, last_row};
use super::operator::Operator;
use super::{Caret, FindRequest, Mode, Notice, Selection, Shape, Step, Table, TableEffect};
use crate::command::CommandId;
use crate::key::{Key, KeyInput, Millis, Modifier};
use crate::pattern::Direction;
use crate::sheet::{CellPos, Rect};
use crate::vim::command::{
    self, Command, CommandKind, CommandLineKind, Count, InsertAt, Operation, PageSize, Put,
    PutCursor, PutSide, Scroll, TabMove, Target, VisualKind, Way,
};
use crate::vim::keymap::{CharCommand, Keymap, Place};
use crate::vim::parse::{CommandMode, Context, Continuation, Parsed, Pending, Recording, parse};
use crate::vim::tab_requests;

/// 1 文字待ちのあとの 1 文字を捨てたときの知らせ。マクロ（`q` `@`）だけ知らせる（表にはキーを打ち直す再生がなく、
/// 記録・再生したつもりで続けないように）。ほかは知らせない（受け付けないほかのキーと同じ。効かないことがすぐ見える）
const fn macro_notice(pending: &Pending) -> Option<Notice> {
    match pending.continuation() {
        Some(Continuation::Char(CharCommand::Record)) => Some(Notice::NoMacroRecording),
        Some(Continuation::Char(CharCommand::Play)) => Some(Notice::NoMacroPlaying),
        _ => None,
    }
}

/// 表でのコマンドの意味（テキストのコマンドを読み替えたもの）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TableMeaning {
    /// カーソルを動かす（Visual なら選択の端が動く）
    Move(Motion),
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

/// `place` で打ち終えたテキストのコマンドを、表の言葉に読み替える。`None` は表では何もしないコマンド
/// （キーガイドにも出さない）
fn translated(kind: CommandKind, place: Place) -> Option<TableMeaning> {
    Some(match kind {
        // 直前の検索を繰り返すキーは、検索バーに頼む
        CommandKind::Move(command::Motion::SearchAgain(way)) => TableMeaning::Find(match way {
            Way::Same => FindRequest::Next,
            Way::Reversed => FindRequest::Previous,
        }),
        CommandKind::Move(motion) => TableMeaning::Move(moved(motion)?),
        // 範囲の形を決めたもの（`dvj`）は、表にはない
        CommandKind::Operate(Operation {
            operator,
            target,
            forced: None,
        }) => {
            let operator = Operator::of(operator)?;
            TableMeaning::Apply(operator, target_span(operator, target, place)?)
        }
        CommandKind::Insert(InsertAt::Cursor | InsertAt::FirstNonBlank) => {
            TableMeaning::Edit(Caret::Start)
        }
        CommandKind::Insert(InsertAt::After | InsertAt::LineEnd) => TableMeaning::Edit(Caret::End),
        CommandKind::OpenLine(direction) => TableMeaning::OpenRow(side(direction)),
        CommandKind::Put(Put {
            side,
            cursor: PutCursor::OnText,
        }) => match place {
            Place::Visual(_) => TableMeaning::PasteOver,
            Place::Normal | Place::AfterOperator(_) => TableMeaning::Paste(side),
        },
        // `Ctrl-V`（矩形）も、表ではセルの範囲
        CommandKind::Visual(VisualKind::Char | VisualKind::Block) => {
            TableMeaning::ToggleVisual(Shape::Cells)
        }
        CommandKind::Visual(VisualKind::Line) => TableMeaning::ToggleVisual(Shape::Rows),
        CommandKind::SwapEnds(_) => TableMeaning::SwapEnds,
        CommandKind::Undo => TableMeaning::Undo,
        CommandKind::Redo => TableMeaning::Redo,
        // `/` `?` は検索バーを開く（向きは検索バーで選ぶ）。オペレータのあと（`d/`）は表にはない
        CommandKind::CommandLine(
            CommandLineKind::SearchForward | CommandLineKind::SearchBackward,
            None,
        ) => TableMeaning::Find(FindRequest::Open),
        CommandKind::CommandLine(CommandLineKind::Ex, None) => TableMeaning::CommandLine,
        CommandKind::Scroll(Scroll::Page { size, direction }) => {
            TableMeaning::Move(match (size, direction) {
                (PageSize::Half, Direction::Forward) => Motion::HalfPageDown,
                (PageSize::Half, Direction::Backward) => Motion::HalfPageUp,
                (PageSize::Full, Direction::Forward) => Motion::PageDown,
                (PageSize::Full, Direction::Backward) => Motion::PageUp,
            })
        }
        CommandKind::Tab(tab) => TableMeaning::Tab(tab),
        CommandKind::App(command) => TableMeaning::App(command),
        _ => return None,
    })
}

/// `place` で打った、テキストの範囲 `target` へのオペレータを、表で当てる範囲
const fn target_span(operator: Operator, target: Target, place: Place) -> Option<Span> {
    Some(match (target, operator, place) {
        // Normal の 1 つのキー（`s` `S` `C`）はセルを書き直し、`Y` は行をヤンクする。同じ範囲を 2 つのキーで打つ `cl`
        // `c$` `y$` は、オペレータのあとのモーションとして下で読む
        (_, Operator::Change, Place::Normal) | (Target::Lines, Operator::Change, _) => Span::Cell,
        (Target::Motion(command::Motion::LineEnd), Operator::Yank, Place::Normal)
        | (Target::Lines, Operator::Delete | Operator::Yank, _) => Span::Rows,
        (Target::Motion(motion), _, _) => return reach(motion),
        // 選んだ行全体に当てるキーも、表では選んでいる範囲に当てる。`Y` だけは、Normal の `Y` と同じく行をコピーする
        (Target::SelectedLines(_), Operator::Yank, _) => Span::SelectedRows,
        (Target::Selection | Target::SelectedLines(_), _, _) => Span::Selection,
        (Target::Object(_) | Target::Comments | Target::Match(_), _, _) => return None,
    })
}

/// モーション → カーソルの動き。セルには単語も WORD もないので、`w` `W` と語の終わりへの `e` `E` は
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

/// 行を入れる側（下に開く `o`（Forward）は後ろ）
const fn side(direction: Direction) -> PutSide {
    match direction {
        Direction::Forward => PutSide::After,
        Direction::Backward => PutSide::Before,
    }
}

/// キーを 1 つ読んだ結果
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Read {
    /// 続きのキーを待つ
    Wait(Pending),
    /// 表のコマンドを、回数を付けて打ち終えた
    Run(TableMeaning, Option<usize>),
    /// テキストのコマンドを打ち終えたが、表にはない
    Untranslated,
    /// テキストの Vim でも受け付けない
    Refused,
}

/// 打ちかけ `pending` に続けて、文字のキー `input` を読む。Ctrl のキーは、表では Visual でも Normal と同じに効く
/// （テキストでは Visual の `Ctrl-R` `Ctrl-^` は効かない）
fn read(keymap: &Keymap, mode: CommandMode, pending: Pending, input: KeyInput) -> Read {
    let mode = match input.modifier {
        Modifier::Control => CommandMode::Normal,
        Modifier::None | Modifier::Shift | Modifier::Primary => mode,
    };
    let place = pending.place(mode);
    let context = Context {
        keymap,
        mode,
        recording: Recording::Stopped,
    };
    let command = match parse(&context, pending, input) {
        Parsed::Incomplete(pending) => return Read::Wait(pending),
        Parsed::Complete(command) => command,
        Parsed::Escaped | Parsed::Cancelled | Parsed::Refused | Parsed::Passed => {
            return Read::Refused;
        }
    };
    // 空白はテキストでは右へ動き、Visual の `R` はテキストでは選んだ行全体を書き換える。表ではどちらも何もしない。
    // 打ち終えたコマンドは `l` や Visual の `S` と同じなので、キーで見分ける
    let unused = pending.continuation().is_none()
        && matches!(
            (input.key, place),
            (Key::Char(' '), _) | (Key::Char('R'), Place::Visual(_))
        );
    if unused {
        return Read::Untranslated;
    }
    let Command { count, kind, .. } = command;
    translated(kind, place).map_or(Read::Untranslated, |meaning| {
        Read::Run(meaning, count.map(Count::get))
    })
}

/// 打ちかけの回数（`3<Down>` の 3）。打ちかけは回数だけを見せないので、続けて既定の割り当てで下矢印を読み、打ち終えた
/// コマンドの回数を見る
fn typed_count(pending: Pending) -> Option<usize> {
    let context = Context {
        keymap: &Keymap::default(),
        mode: CommandMode::Normal,
        recording: Recording::Stopped,
    };
    match parse(&context, pending, KeyInput::plain(Key::Down, Millis(0))) {
        Parsed::Complete(command) => command.count.map(Count::get),
        _ => None,
    }
}

impl Table {
    /// ステータスバーに出す入力途中のキー（例: `2d`）
    #[must_use]
    pub fn pending_keys(&self) -> String {
        self.pending.typed()
    }

    /// Vim のコマンドを打つモード（Visual は、行を選んでいても文字の Visual として読む）。セルを書いている途中は
    /// `None`
    const fn command_mode(&self) -> Option<CommandMode> {
        match self.mode {
            Mode::Normal => Some(CommandMode::Normal),
            Mode::Visual { .. } => Some(CommandMode::Visual(VisualKind::Char)),
            Mode::Editing { .. } => None,
        }
    }
}

impl Step<'_, '_> {
    pub(super) fn vim_key(&mut self, input: KeyInput) -> bool {
        match (input.key, input.modifier) {
            // 何を待っていても、Esc は選択も外す
            (Key::Escape, _) | (Key::Char('['), Modifier::Control) => {
                self.escape();
                true
            }
            (Key::Char(ch), Modifier::Control) => self.control(ch, input),
            (Key::Char(_), _) => {
                self.vim_char(input);
                true
            }
            (key, modifier) => {
                // 文字でないキーは、打ちかけのオペレータを取り消してから扱う（`parse` に渡すと `dj` などになる）
                let count = typed_count(mem::take(&mut self.table.pending));
                self.special_key(key, modifier, count)
            }
        }
    }

    /// Ctrl と文字。表が受け付けないものはアプリのショートカットに任せる。割り当ての表に行のないもの（テキストでは
    /// 別のキーの別名の `Ctrl-N` など）は、打ちかけを捨てて任せる
    fn control(&mut self, ch: char, input: KeyInput) -> bool {
        let pending = mem::take(&mut self.table.pending);
        self.table.settings.vim_keys.binds_ctrl(ch)
            && self.read_key(pending, input) != Read::Untranslated
    }

    fn vim_char(&mut self, input: KeyInput) {
        let pending = mem::take(&mut self.table.pending);
        self.read_key(pending, input);
        // Shell は打つたびに知らせを消すので、知らせるのは待っていた 1 文字を受けたとき
        if let Some(notice) = macro_notice(&pending) {
            self.notify(notice);
        }
    }

    /// 打ちかけ `pending` に続けてキーを読み、続きを待つか、打ち終えたコマンドを当てる
    fn read_key(&mut self, pending: Pending, input: KeyInput) -> Read {
        let Some(mode) = self.table.command_mode() else {
            return Read::Refused;
        };
        let read = read(&self.table.settings.vim_keys, mode, pending, input);
        match read {
            Read::Wait(pending) => self.table.pending = pending,
            Read::Run(meaning, count) => self.run(meaning, count),
            Read::Untranslated | Read::Refused => {}
        }
        read
    }

    fn run(&mut self, meaning: TableMeaning, count: Option<usize>) {
        match meaning {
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
