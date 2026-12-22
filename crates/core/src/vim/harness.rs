//! Vim と本文の型を、テストの書き方で包む道具（テストで使う）。
//!
//! カーソル位置はテキスト中の `|` で表す（`|` 自体はテキストに含めない）。キーは Vim の書き方（`<Esc>` `<CR>`
//! `<C-r>` など。[`super::parse::tests::inputs`]）で書く。

use unicode_segmentation::UnicodeSegmentation;

use super::machine::{CommandLineInput, Editing, Outcome, Taken};
use super::motion::Screen;
use super::parse::tests::inputs;
use super::state::{Mode, Settings, Vim};
use super::step::Effect;
use crate::config::TabWidth;
use crate::key::{KeyInput, Millis};
use crate::layout::cells::grapheme_cells;
use crate::layout::screen::{ScreenRows, Viewport, Wrap};
use crate::layout::soft_wrap::ScreenRow;
use crate::mode::ModeKind;
use crate::text::{RopeText, Selection, Selections, TextBuffer, TextSource as _};

/// 決まった列数で、書記素ごとに切る段（テストの折り返し）
#[derive(Clone, Copy)]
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
    /// テキストを変えるコマンドを通すか（読み取り専用のタブなら `Blocked`）
    pub editing: Editing,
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
        let mut buffer = TextBuffer::new(text, &Selections::cursor(cursor));
        vim.follow(&mut buffer);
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
            editing: Editing::Allowed,
        }
    }

    /// 同じテキスト・選択・Vim の写し（元に戻す履歴は写さない）
    #[must_use]
    pub fn fork(&self) -> Self {
        let text = RopeText::new(&self.text());
        Self {
            vim: self.vim.clone(),
            buffer: TextBuffer::new(text, self.buffer.selections()),
            viewport: self.viewport.clone(),
            wrap: self.wrap,
            changes: self.changes.clone(),
            now: self.now,
            messages: Vec::new(),
            effects: Vec::new(),
            last: self.last,
            editing: self.editing,
        }
    }

    /// 長い行を `columns` 列で折り返す
    pub fn wrap_at(&mut self, columns: usize) {
        self.wrap = Some(GraphemeWrap {
            columns,
            tab_width: self.vim.settings.tab_width,
        });
    }

    /// カーソル位置に `|` を入れたテキスト（Visual なら動く側の端。打つモードなら全部のカーソル）
    #[must_use]
    pub fn marked(&self) -> String {
        let mut text = self.text();
        let carets: Vec<usize> = match &self.vim.mode {
            Mode::Typing(typing) => typing
                .carets(self.vim.cursor)
                .iter()
                .map(|caret| caret.at)
                .collect(),
            Mode::Normal | Mode::Visual(_) | Mode::CommandLine(_) => vec![self.vim.cursor],
        };
        let mut carets: Vec<usize> = carets.into_iter().map(|at| at.min(text.len())).collect();
        carets.sort_unstable();
        for &at in carets.iter().rev() {
            text.insert(at, '|');
        }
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
        self.vim.follow(&mut self.buffer);
    }

    /// Vim の外でカーソルを並べる（主は最初のもの。Alt-クリックで足したカーソル）
    pub fn carets(&mut self, at: &[usize]) {
        let selections = at.iter().map(|&at| Selection::cursor(at)).collect();
        if let Some(selections) = Selections::new(selections, 0) {
            self.buffer.select(&selections);
        }
        self.vim.follow(&mut self.buffer);
    }

    /// キーを順に押す
    pub fn keys(&mut self, keys: &str) {
        for input in inputs(keys) {
            self.press(input);
        }
    }

    /// 時計を進める（`jk` の待ち時間を過ぎる）
    pub const fn wait(&mut self, millis: u64) {
        self.now += millis;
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
        let outcome = self
            .vim
            .press(&mut self.buffer, screen, input, self.editing);
        self.take(outcome);
    }

    /// 時計を進めて、入力欄で打ったコマンドラインを渡し、結果をためる
    pub fn command_line(&mut self, input: CommandLineInput) {
        self.now += 10;
        let wrap = match &self.wrap {
            Some(rows) => Wrap::On(rows),
            None => Wrap::Off,
        };
        let screen = Screen {
            viewport: &self.viewport,
            wrap,
            changes: &self.changes,
        };
        let at = Millis(self.now);
        let outcome = self
            .vim
            .command_line(&mut self.buffer, screen, input, at, self.editing);
        self.take(outcome);
    }

    fn take(&mut self, Outcome { taken, effects }: Outcome) {
        self.last = taken;
        for effect in effects {
            match effect {
                Effect::Notify(notice) => self.messages.push(notice.to_string()),
                other => self.effects.push(other),
            }
        }
    }
}
