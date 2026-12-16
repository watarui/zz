//! Vim の状態（[`Vim`]）と、状態を読むだけの関数。
//!
//! 状態を書き換えるのは `machine` だけ（コマンドを当てた値を当てる所）。ここの関数は、どれも `&self` で読む。

use super::command::{RegisterName, VisualKind};
use super::keymap::Keymap;
use super::mark::{JumpList, Mark, Marks};
use super::motion::Mover;
use super::parse::{CommandMode, Pending};
use super::register::{Register, Registers};
use super::text::block::Block;
use super::text::{CursorEnd, DisplayColumn, VimText};
use crate::config::{ClipboardSync, TabWidth};
use crate::mode::ModeKind;
use crate::text::{RopeText, Selection, Selections};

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
        }
    }
}

/// Visual モードの、動かない側の端と種類（動く側の端は [`Vim::cursor`]）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Visual {
    pub kind: VisualKind,
    pub anchor: usize,
}

/// モード（2b で `Insert`・`Replace`、2c で `CommandLine` を足す）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Mode {
    Normal,
    Visual(Visual),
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

/// コマンドをまたいで覚えること（2b で直前の変更・マクロ、2c で最後の検索を足す）
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(super) struct Memory {
    pub registers: Registers,
    pub marks: Marks,
    pub jumps: JumpList,
    /// `;` `,` で繰り返す、最後の `f` `F` `t` `T` と文字
    pub last_find: Option<(super::command::CharFind, char)>,
    pub last_visual: Option<LastVisual>,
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
        }
    }

    /// 外から見たモード
    #[must_use]
    pub const fn mode(&self) -> ModeKind {
        match self.mode {
            Mode::Normal => ModeKind::Normal,
            Mode::Visual(visual) => match visual.kind {
                VisualKind::Char => ModeKind::Visual,
                VisualKind::Line => ModeKind::VisualLine,
                VisualKind::Block => ModeKind::VisualBlock,
            },
        }
    }

    /// 打ちかけのキー
    #[must_use]
    pub const fn pending(&self) -> Pending {
        self.pending
    }

    /// レジスタの中身（`name` は `"` のあとの 1 文字）
    #[must_use]
    pub fn register(&self, name: char) -> Option<&Register> {
        self.memory.registers.get(Some(RegisterName::parse(name)?))
    }

    pub(super) const fn command_mode(&self) -> CommandMode {
        match self.mode {
            Mode::Normal => CommandMode::Normal,
            Mode::Visual(visual) => CommandMode::Visual(visual.kind),
        }
    }

    /// モーションで動かすカーソル（Normal のカーソルか Visual の動く側の端）
    pub(super) const fn mover(&self) -> Mover {
        match self.mode {
            Mode::Normal => Mover::Normal,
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
        let Mode::Visual(visual) = self.mode else {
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
        let Mode::Visual(visual) = self.mode else {
            return Selections::cursor(self.cursor);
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

impl Default for Vim {
    fn default() -> Self {
        Self::new(Settings::default())
    }
}
