//! Vim と本文の型を、テストの書き方で包む道具（テストで使う）。
//!
//! カーソル位置はテキスト中の `|` で表す（`|` 自体はテキストに含めない）。キーは Vim の書き方（`<Esc>` `<CR>`
//! `<C-r>` など。[`super::parse::tests::inputs`]）で書く。

use unicode_segmentation::UnicodeSegmentation;

use super::machine::{Outcome, Taken};
use super::motion::Screen;
use super::parse::tests::inputs;
use super::state::{Settings, Vim};
use super::step::Effect;
use crate::config::TabWidth;
use crate::key::{KeyInput, Millis};
use crate::layout::cells::grapheme_cells;
use crate::layout::screen::{ScreenRows, Viewport, Wrap};
use crate::layout::soft_wrap::ScreenRow;
use crate::mode::ModeKind;
use crate::text::{RopeText, Selection, Selections, TextBuffer, TextSource as _};

/// 決まった列数で、書記素ごとに切る段（テストの折り返し）
struct GraphemeWrap {
    columns: usize,
    tab_width: TabWidth,
}

impl ScreenRows for GraphemeWrap {
    fn rows(&self, _line: usize, text: &str) -> Option<Vec<ScreenRow>> {
        let mut rows = vec![ScreenRow {
            start: 0,
            indent: 0,
        }];
        let (mut column, mut row_column) = (0, 0);
        for (at, grapheme) in text.grapheme_indices(true) {
            let width = grapheme_cells(grapheme, column, self.tab_width);
            if row_column > 0 && row_column + width > self.columns {
                rows.push(ScreenRow {
                    start: at,
                    indent: 0,
                });
                row_column = 0;
            }
            column += width;
            row_column += width;
        }
        Some(rows)
    }
}

/// Vim と本文の型を、テストの書き方で包んだもの
pub struct Harness {
    pub vim: Vim,
    pub buffer: TextBuffer,
    pub viewport: Viewport,
    wrap: Option<GraphemeWrap>,
    /// `]c` `[c` の行き先
    pub changes: Vec<usize>,
    now: u64,
    /// 知らせ（文面）
    pub messages: Vec<String>,
    /// 知らせ以外の、呼ぶ側に頼んだもの
    pub effects: Vec<Effect>,
    /// 直前のキーの結果
    pub last: Taken,
}

impl Harness {
    /// Normal モードで始める
    #[must_use]
    pub fn new(marked: &str) -> Self {
        Self::with_settings(marked, Settings::default())
    }

    #[must_use]
    pub fn with_settings(marked: &str, settings: Settings) -> Self {
        let cursor = marked.find('|').unwrap_or(0);
        let text = RopeText::new(&marked.replacen('|', "", 1));
        let mut vim = Vim::new(settings);
        let buffer = TextBuffer::new(text, &Selections::cursor(cursor));
        vim.follow(&buffer);
        Self {
            vim,
            buffer,
            viewport: Viewport::default(),
            wrap: None,
            changes: Vec::new(),
            now: 1_000,
            messages: Vec::new(),
            effects: Vec::new(),
            last: Taken::Done,
        }
    }

    /// 長い行を `columns` 列で折り返す
    pub fn wrap_at(&mut self, columns: usize) {
        self.wrap = Some(GraphemeWrap {
            columns,
            tab_width: self.vim.settings.tab_width,
        });
    }

    /// カーソル位置に `|` を入れたテキスト（Visual なら動く側の端）
    #[must_use]
    pub fn marked(&self) -> String {
        let mut text = self.text();
        text.insert(self.vim.cursor.min(text.len()), '|');
        text
    }

    #[must_use]
    pub fn text(&self) -> String {
        self.buffer.text().whole().into_owned()
    }

    #[must_use]
    pub const fn mode(&self) -> ModeKind {
        self.vim.mode()
    }

    /// レジスタの中身（`name` は `"` のあとの 1 文字）
    #[must_use]
    pub fn register(&self, name: char) -> Option<String> {
        self.vim
            .register(name)
            .map(|register| register.text.clone())
    }

    /// 主の選択のテキスト
    #[must_use]
    pub fn selected_text(&self) -> String {
        let selection = self.buffer.selections().primary();
        self.buffer.text().slice(selection.start()..selection.end())
    }

    /// 選択（主の選択の範囲。`anchor` から `head` へ）
    #[must_use]
    pub fn selection(&self) -> (usize, usize) {
        let selection = self.buffer.selections().primary();
        (selection.anchor(), selection.head())
    }

    /// Vim の外で選択を変える（クリック・ドラッグ・すべてを選択）
    pub fn select(&mut self, anchor: usize, head: usize) {
        self.buffer
            .select(&Selections::single(Selection::new(anchor, head)));
        self.vim.follow(&self.buffer);
    }

    /// キーを順に押す
    pub fn keys(&mut self, keys: &str) {
        for input in inputs(keys) {
            self.press(input);
        }
    }

    /// 時計を進めてキーを押し、結果をためる
    pub fn press(&mut self, input: KeyInput) {
        self.now += 10;
        let input = KeyInput {
            at: Millis(self.now),
            ..input
        };
        let wrap = match &self.wrap {
            Some(rows) => Wrap::On(rows),
            None => Wrap::Off,
        };
        let screen = Screen {
            viewport: &self.viewport,
            wrap,
            changes: &self.changes,
        };
        let Outcome { taken, effects } = self.vim.press(&mut self.buffer, screen, input);
        self.last = taken;
        for effect in effects {
            match effect {
                Effect::Notify(notice) => self.messages.push(notice.to_string()),
                other => self.effects.push(other),
            }
        }
    }
}
