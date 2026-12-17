//! Vim の状態（[`Vim`]）と、状態を読むだけの関数。
//!
//! 状態を書き換えるのは `machine` だけ（コマンドを当てた値を当てる所）。ここの関数は、どれも `&self` で読む。

use std::collections::BTreeMap;
use std::sync::Arc;

use super::command::{Command, CommandKind, InsertAt, RegisterName, VisualKind};
use super::keymap::Keymap;
use super::mark::{JumpList, Mark, Marks};
use super::motion::Mover;
use super::parse::{CommandMode, Pending};
use super::register::{Register, Registers};
use super::text::block::Block;
use super::text::{CursorEnd, DisplayColumn, VimText};
use crate::config::{ClipboardSync, EscapeSequence, TabWidth};
use crate::key::{KeyInput, Millis};
use crate::mode::ModeKind;
use crate::text::{RopeText, Selection, Selections};
use crate::transform::lists::Lists;

/// Vim の設定
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    /// 割り当ての表と `<Leader>`
    pub keymap: Keymap,
    /// `>` `<` でずらす幅
    pub shift_width: TabWidth,
    /// タブの見た目の幅（`j` `k` で保つ列・矩形の列を数える）
    pub tab_width: TabWidth,
    /// 名前のないレジスタと OS のクリップボードのつなぎ方
    pub clipboard: ClipboardSync,
    /// `gc` の印（`//` など）。言語が決まっていなければ `None`
    pub line_comment: Option<String>,
    /// `"%` で貼るファイルの名前
    pub file_name: Option<String>,
    /// 打つモードの Tab で入れるもの
    pub tab_input: TabInput,
    /// 打つモードの Enter・Tab・Shift-Tab と `o` `O` で、Markdown のリストの項目を続けるか（言語で決まる）
    pub lists: Lists,
    /// 打つモードから抜ける 2 文字（`jk`）。空なら使わない（Neovim と同じ）
    pub escape_sequences: Vec<EscapeSequence>,
}

/// 打つモードの Tab で入れるもの
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TabInput {
    /// 次の字下げの幅の倍数の列まで空白（Neovim の 'expandtab' 'smarttab'）
    Spaces,
    /// タブの文字
    Tab,
}

impl Settings {
    /// `ch` が、打つモードから抜ける 2 文字（`jk`）の 1 文字目か
    pub(super) fn starts_escape(&self, ch: char) -> bool {
        self.escape_sequences
            .iter()
            .any(|sequence| sequence.first() == ch)
    }

    /// `first` `second` が、打つモードから抜ける 2 文字か
    pub(super) fn escapes(&self, first: char, second: char) -> bool {
        self.escape_sequences
            .iter()
            .any(|sequence| sequence.first() == first && sequence.second() == second)
    }

    /// 見た目の列 `column` で打った Tab で入れるもの（次の字下げの幅の倍数の列まで空白か、タブの文字）
    pub(super) fn tab_text(&self, column: usize) -> String {
        match self.tab_input {
            TabInput::Spaces => {
                let width = self.shift_width.get();
                " ".repeat(width - column % width)
            }
            TabInput::Tab => "\t".to_string(),
        }
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            keymap: Keymap::default(),
            shift_width: TabWidth::DEFAULT,
            tab_width: TabWidth::DEFAULT,
            clipboard: ClipboardSync::Never,
            line_comment: None,
            file_name: None,
            tab_input: TabInput::Spaces,
            lists: Lists::Off,
            escape_sequences: Vec::new(),
        }
    }
}

/// Visual モードの、動かない側の端と種類（動く側の端は [`Vim::cursor`]）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Visual {
    pub kind: VisualKind,
    pub anchor: usize,
}

/// モード（2c で `CommandLine` を足す）
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Mode {
    Normal,
    Visual(Visual),
    /// Insert と Replace
    Typing(Typing),
}

/// 打つモードの様子。主のカーソルは [`Vim::cursor`]。組み立てるのは `Step::typing` だけ
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Typing {
    pub kind: TypingKind,
    /// 入ったコマンド（`3i` `cw` `o`。回数もここ）。抜けるときに直前の変更として覚える。入力を区切ったあと（矢印・
    /// 外の変更・`Ctrl-O`）は `None` で、そのあと打ったものを `i`（か `R`）として覚え、何も打たずに抜けたら直前の
    /// 変更を書き換えない（`ix<C-o>l<Esc>` の `.` は `ix` を繰り返す。Neovim と同じ）
    pub command: Option<Command>,
    /// 主のカーソルの入力の始まり。`".` と、`Ctrl-W` `Ctrl-U` が 1 度止まる所
    pub start: usize,
    /// 主のカーソルの前の、まだ何も打っていない空白（自動の字下げと、矩形の `A` で埋めた空白）の頭
    pub blank: Option<usize>,
    /// ほかのカーソル（矩形の `I` `A` `c` と、外から足されたカーソル）
    pub others: Vec<Caret>,
    /// 次のキーの読み方
    pub awaiting: Awaiting,
}

/// 打つモードのカーソル 1 つ
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Caret {
    pub at: usize,
    /// 入力の始まり
    pub start: usize,
    /// まだ何も打っていない空白の頭（[`Typing::blank`]）
    pub blank: Option<usize>,
}

/// 打つモードの種類
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum TypingKind {
    Insert,
    /// 上書きした元の文字（BS で戻す。古いものから）。Replace は主のカーソルだけ
    Replace(Vec<Replaced>),
}

impl TypingKind {
    /// 入力を区切ったあとで、入り直したことにするコマンド（`i` か `R`）
    pub(super) const fn restart(&self) -> Command {
        Command {
            count: None,
            register: None,
            kind: match self {
                Self::Insert => CommandKind::Insert(InsertAt::Cursor),
                Self::Replace(_) => CommandKind::ReplaceMode,
            },
        }
    }

    /// 入力を区切ったあと・入り直したときの種類（Replace は、上書きした元の文字を忘れる）
    pub(super) const fn fresh(&self) -> Self {
        match self {
            Self::Insert => Self::Insert,
            Self::Replace(_) => Self::Replace(Vec::new()),
        }
    }
}

/// Replace で打った 1 つ分
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Replaced {
    /// この文字を上書きした
    Over(String),
    /// 行末と改行で、このバイト数を足した
    Added(usize),
}

/// 打つモードで、次のキーをどう読むか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Awaiting {
    Nothing,
    /// 抜ける 2 文字（`jk`）の 1 文字目を打った（文字と時刻）
    Escape(char, Millis),
    /// `Ctrl-R` のあとのレジスタの名前
    Register(PasteAs),
}

/// `Ctrl-R` で入れるレジスタの中身の入れ方
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PasteAs {
    /// 文字のキーとして打つ（`Ctrl-R a`）
    Keys,
    /// そのまま 1 つの編集で入れる（`Ctrl-R Ctrl-R a`）
    Literal,
}

/// `Ctrl-O` のコマンドを終えたら、打つモードに入り直すか
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Resume {
    No,
    /// `Ctrl-O` で抜けた（打つモードの間に外で選択を作ったときも）
    After {
        /// 入り直す種類（Replace は、上書きした元の文字を忘れて入り直す）
        kind: TypingKind,
        at: Rejoin,
    },
}

/// 入り直す所
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Rejoin {
    /// カーソルの所
    Cursor,
    /// この行の行末で `Ctrl-O` を打った（コマンドのあとも同じ行の最後の文字の上なら、行末に入り直す）
    LineEnd(usize),
}

/// 直前の変更（`.` で繰り返すもの）
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct LastChange {
    /// 回数とレジスタも込み。`.` は parse を通さずにこれを当てる
    pub command: Command,
    /// Visual で当てたコマンドなら、選択を作り直すコマンド（[`Memory::reselect`]）
    pub visual: Option<Arc<[Command]>>,
    /// 打つモードに入るコマンドなら、打つモードで打ったキー（Esc は入れない）
    pub keys: Vec<KeyInput>,
}

/// 最後に抜けた Visual の選択（`gv` と `'<` `'>`）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct LastVisual {
    pub kind: VisualKind,
    pub anchor: Mark,
    pub head: Mark,
    /// 抜けたときの保ちたい列（矩形を `$` で行末まで選んでいたら行末）
    pub column: Option<DisplayColumn>,
}

/// コマンドをまたいで覚えること（2c で最後の検索を足す）
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(super) struct Memory {
    pub registers: Registers,
    pub marks: Marks,
    pub jumps: JumpList,
    /// `;` `,` で繰り返す、最後の `f` `F` `t` `T` と文字
    pub last_find: Option<(super::command::CharFind, char)>,
    pub last_visual: Option<LastVisual>,
    pub last_change: Option<LastChange>,
    /// マクロ（レジスタとは別に持つ）
    pub macros: BTreeMap<char, Vec<KeyInput>>,
    /// `@@` で流す、最後に流したマクロ
    pub last_macro: Option<char>,
    /// 記録しているマクロの名前と、ここまでのキー
    pub recording: Option<(char, Vec<KeyInput>)>,
    /// 今の打つモードで打ったキー（入るときと、入力を区切ったときに空にする）
    pub typing_keys: Vec<KeyInput>,
    /// `".`: 最後に入れた文字列
    pub last_inserted: String,
    /// `gi` で入る所（最後に打つモードを抜けた所）
    pub last_insert: Option<Mark>,
    /// 今の Visual の選択を作り直すコマンド（Visual に入ってから当てたコマンド。Vim の外で作った選択と `gv` で
    /// 戻した選択は、大きさで作り直すコマンド）。Visual で当てたコマンドの `.` が、これで選び直す
    pub reselect: Vec<Command>,
}

/// Vim の状態
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Vim {
    pub(super) settings: Settings,
    pub(super) mode: Mode,
    /// 打ちかけのキー（コマンドを打ち終えるまで）
    pub(super) pending: Pending,
    /// Normal のカーソル。Visual なら動く側の端
    pub(super) cursor: usize,
    /// 上下に動くときに保つ列（Neovim の `curswant`）。`None` ならカーソルの列
    pub(super) column: Option<DisplayColumn>,
    pub(super) memory: Memory,
    /// `Ctrl-O` のコマンドを終えたら、打つモードに入り直すか
    pub(super) resume: Resume,
}

impl Vim {
    /// Normal モードで、テキストの頭にカーソルを置いて始める
    #[must_use]
    pub fn new(settings: Settings) -> Self {
        Self {
            settings,
            mode: Mode::Normal,
            pending: Pending::default(),
            cursor: 0,
            column: None,
            memory: Memory::default(),
            resume: Resume::No,
        }
    }

    /// 外から見たモード
    #[must_use]
    pub const fn mode(&self) -> ModeKind {
        match &self.mode {
            Mode::Normal => ModeKind::Normal,
            Mode::Visual(visual) => match visual.kind {
                VisualKind::Char => ModeKind::Visual,
                VisualKind::Line => ModeKind::VisualLine,
                VisualKind::Block => ModeKind::VisualBlock,
            },
            Mode::Typing(Typing {
                kind: TypingKind::Insert,
                ..
            }) => ModeKind::Insert,
            Mode::Typing(Typing {
                kind: TypingKind::Replace(_),
                ..
            }) => ModeKind::Replace,
        }
    }

    /// 打ちかけのキー
    #[must_use]
    pub const fn pending(&self) -> Pending {
        self.pending
    }

    /// `Ctrl-O` のあとで、コマンドを終えたら打つモードに入り直すか
    pub(super) const fn paused(&self) -> bool {
        !matches!(self.resume, Resume::No)
    }

    /// レジスタの中身（`name` は `"` のあとの 1 文字）
    #[must_use]
    pub fn register(&self, name: char) -> Option<&Register> {
        self.memory.registers.get(Some(RegisterName::parse(name)?))
    }

    /// コマンドを打つモード（打つモードのキーは parse を通らないので、Normal と同じ）
    pub(super) const fn command_mode(&self) -> CommandMode {
        match &self.mode {
            Mode::Normal | Mode::Typing(_) => CommandMode::Normal,
            Mode::Visual(visual) => CommandMode::Visual(visual.kind),
        }
    }

    /// Visual モードなら、その両端の片方と種類
    pub(super) const fn visual(&self) -> Option<Visual> {
        match &self.mode {
            Mode::Visual(visual) => Some(*visual),
            Mode::Normal | Mode::Typing(_) => None,
        }
    }

    /// モーションで動かすカーソル（Normal のカーソルか Visual の動く側の端）
    pub(super) const fn mover(&self) -> Mover {
        match &self.mode {
            Mode::Normal | Mode::Typing(_) => Mover::Normal,
            Mode::Visual(_) => Mover::Visual,
        }
    }

    /// 行末でカーソルをどこまで置けるか
    pub(super) const fn cursor_end(&self) -> CursorEnd {
        self.mover().end()
    }

    /// 上下に動くときに保つ列（覚えていなければカーソルの列）
    pub(super) fn kept_column(&self, text: &VimText<'_, RopeText>) -> DisplayColumn {
        self.column.unwrap_or_else(|| {
            DisplayColumn::At(text.cursor_display_column(self.cursor, self.settings.tab_width))
        })
    }

    /// Visual モードを抜けるときに覚える選択（Visual でなければ `None`）
    pub(super) fn left_visual(&self, text: &VimText<'_, RopeText>) -> Option<LastVisual> {
        let Mode::Visual(visual) = &self.mode else {
            return None;
        };
        Some(LastVisual {
            kind: visual.kind,
            anchor: Mark::at(text, visual.anchor),
            head: Mark::at(text, self.cursor),
            column: self.column,
        })
    }

    /// Vim の位置から作った選択: Normal はカーソル、文字の Visual は両端の文字を含む範囲、行の Visual は両端の
    /// 行の全部（最後の行の改行まで）、矩形は行ごとの範囲（主の選択は動く側の端の行）
    pub(super) fn selections(&self, text: &RopeText) -> Selections {
        let text = VimText::new(text);
        let visual = match &self.mode {
            Mode::Normal => return Selections::cursor(self.cursor),
            Mode::Typing(typing) => {
                let carets = typing.carets(self.cursor);
                let cursors = carets.iter().map(|caret| Selection::cursor(caret.at));
                return Selections::new(cursors.collect(), 0)
                    .unwrap_or_else(|| Selections::cursor(self.cursor));
            }
            Mode::Visual(visual) => *visual,
        };
        let (anchor, head) = (visual.anchor, self.cursor);
        match visual.kind {
            VisualKind::Char => {
                let selection = if head >= anchor {
                    Selection::new(anchor, text.next(head))
                } else {
                    Selection::new(text.next(anchor), head)
                };
                Selections::single(selection)
            }
            VisualKind::Line => {
                let (first, last) = (text.line(anchor), text.line(head));
                let selection = if last >= first {
                    Selection::new(
                        text.line_range(first).start,
                        text.line_range_with_newline(last).end,
                    )
                } else {
                    Selection::new(
                        text.line_range_with_newline(first).end,
                        text.line_range(last).start,
                    )
                };
                Selections::single(selection)
            }
            VisualKind::Block => {
                let block = self.block(&text, anchor, head);
                let primary = text.line(head).saturating_sub(block.first());
                let selections = block
                    .ranges(&text, self.settings.tab_width)
                    .into_iter()
                    .map(|range| Selection::new(range.start, range.end))
                    .collect();
                Selections::new(selections, primary)
                    .unwrap_or_else(|| Selections::cursor(self.cursor))
            }
        }
    }

    /// 矩形の Visual の形（両端の行と見た目の列。`$` で選んだら行末まで）
    pub(super) fn block(&self, text: &VimText<'_, RopeText>, anchor: usize, head: usize) -> Block {
        let block = Block::of(text, anchor, head, self.settings.tab_width);
        if self.column == Some(DisplayColumn::End) {
            block.to_line_end()
        } else {
            block
        }
    }
}

impl Typing {
    /// 全部のカーソル（主のカーソル `cursor` が先）
    pub(super) fn carets(&self, cursor: usize) -> Vec<Caret> {
        let primary = Caret {
            at: cursor,
            start: self.start,
            blank: self.blank,
        };
        std::iter::once(primary)
            .chain(self.others.iter().copied())
            .collect()
    }
}

impl Default for Vim {
    fn default() -> Self {
        Self::new(Settings::default())
    }
}
