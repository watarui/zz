//! エディタの代わりに Vim の依頼を当てる道具（テストで使う）。
//!
//! [`Harness`] は Vim が返した依頼（[`VimEffect`]）をテキストとカーソルに当てる。zz-core のテストと、Shell の
//! 差分テスト（本物のエディタコンポーネントと結果を比べる）が使う。Shell からは `test-support` の機能で使う。
//! カーソル位置はテキスト中の `|` で表す（`|` 自体はテキストに含めない）。

use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation as _;

use super::state::{Insert, Mode};
use super::text::{VimText, grapheme_width};
use super::{
    Event, ModeKind, Reaction, ScreenRow, ScreenRows, Settings, View, Viewport, Vim, VimEffect,
    Wrap,
};
use crate::key::{Key, KeyInput, Millis, Modifier};
use crate::text::{StringText, TextSource};

/// 決まった見た目の列数で、書記素ごとに段を切る折り返し（Neovim の既定の `wrap` と同じ形。字下げはしない。
/// タブは 4 の倍数の列まで）。入らない全角の字は次の段へ送る
pub struct FixedWidth(pub usize);

impl ScreenRows for FixedWidth {
    fn rows(&self, _line: usize, text: &str) -> Option<Vec<ScreenRow>> {
        let mut rows = vec![ScreenRow {
            start: 0,
            indent: 0,
        }];
        let (mut column, mut row_column) = (0, 0);
        for (at, grapheme) in text.grapheme_indices(true) {
            let width = grapheme_width(grapheme, column, 4);
            if row_column > 0 && row_column + width > self.0 {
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

/// エディタの代わり
pub struct Harness {
    pub vim: Vim,
    pub text: StringText,
    pub selection: Range<usize>,
    pub viewport: Viewport,
    /// 変更の始まりの行（`]c` `[c` の行き先。差分の一覧の代わり）
    pub changes: Vec<usize>,
    /// 長い行の段（`gj` `gk`）。`None` なら折り返さない（`nowrap`）
    pub wrap: Option<Box<dyn ScreenRows>>,
    pub(in crate::vim) now: u64,
    /// 元に戻す履歴（1 回の反応で当てた編集を 1 つにまとめる）
    history: Vec<(String, Range<usize>)>,
    redo: Vec<(String, Range<usize>)>,
    /// 知らせ（文面）
    pub messages: Vec<String>,
    /// テキスト・カーソル・履歴・知らせ以外の依頼
    pub others: Vec<VimEffect>,
    /// 矩形選択で選んだ範囲
    pub block_selections: Vec<Range<usize>>,
    /// 直前のキーを Vim が受け取ったか
    pub last_handled: bool,
    /// コマンドライン（`:` `/` `?`）に打っている文字列。画面の側の入力欄の代わり
    typed_command: String,
}

impl Harness {
    /// Normal モードで始める
    #[must_use]
    pub fn new(marked: &str) -> Self {
        Self::with_settings(marked, Settings::default())
    }

    /// Insert モードで始める
    #[must_use]
    pub fn insert(marked: &str) -> Self {
        Self::insert_with_settings(marked, Settings::default())
    }

    #[must_use]
    pub fn with_settings(marked: &str, settings: Settings) -> Self {
        let cursor = marked.find('|').unwrap_or(0);
        Self {
            vim: Vim::new(settings),
            text: StringText::new(marked.replacen('|', "", 1)),
            selection: cursor..cursor,
            viewport: Viewport::default(),
            changes: Vec::new(),
            wrap: None,
            now: 1_000,
            history: Vec::new(),
            redo: Vec::new(),
            messages: Vec::new(),
            others: Vec::new(),
            block_selections: Vec::new(),
            last_handled: true,
            typed_command: String::new(),
        }
    }

    #[must_use]
    pub fn insert_with_settings(marked: &str, settings: Settings) -> Self {
        let mut harness = Self::with_settings(marked, settings);
        harness.vim.mode = Mode::Insert(Insert::default());
        harness
    }

    #[must_use]
    pub fn mode(&self) -> ModeKind {
        self.vim.mode()
    }

    /// カーソル位置に `|` を入れたテキスト
    #[must_use]
    pub fn marked(&self) -> String {
        let mut text = self.text.as_str().to_string();
        text.insert(self.selection.start.min(text.len()), '|');
        text
    }

    #[must_use]
    pub fn selected_text(&self) -> String {
        self.text.slice(self.selection.clone())
    }

    /// 1 文字ずつキーとして送る。`<Esc>` `<CR>` `<BS>` `<Tab>` `<Left>` `<Right>` `<Up>` `<Down>` と、
    /// Ctrl 付きの `<C-r>` も書ける。
    pub fn keys(&mut self, keys: &str) {
        self.keys_with_interval(keys, 10);
    }

    pub fn keys_with_interval(&mut self, keys: &str, interval: u64) {
        let mut rest = keys;
        while let Some(first) = rest.chars().next() {
            if first == '<'
                && let Some(close) = rest.find('>')
                && let Some(input) = special_key(&rest[1..close])
            {
                rest = &rest[close + 1..];
                self.press(input, interval);
                continue;
            }
            rest = &rest[first.len_utf8()..];
            self.press((Key::Char(first), Modifier::None), interval);
        }
    }

    /// Ctrl 付きのキー
    pub fn control(&mut self, ch: char) {
        self.press((Key::Char(ch), Modifier::Control), 10);
    }

    pub fn press(&mut self, (key, modifier): (Key, Modifier), interval: u64) {
        self.now += interval;
        if self.mode() == ModeKind::CommandLine {
            self.type_in_command_line(key);
            return;
        }
        let input = KeyInput {
            key,
            modifier,
            at: Millis(self.now),
        };
        let reaction = self.handle(Event::Key(input));
        self.last_handled = matches!(reaction, Reaction::Handled(_));
        match (reaction, modifier, key) {
            // エディタが文字を入力したことにする
            (Reaction::PassThrough, Modifier::None, Key::Char(ch)) => {
                self.record_history();
                let at = self.selection.clone();
                self.replace(at, &ch.to_string());
            }
            // エディタの左右の矢印（Insert モード）: 1 文字ずつ動く（行もまたぐ）。動いたら、Shell と同じく
            // Insert モードの Vim に知らせる
            (Reaction::PassThrough, Modifier::None, Key::Left | Key::Right) => {
                let text = VimText::new(&self.text);
                let at = self.selection.start;
                let to = if key == Key::Left {
                    text.previous(at)
                } else {
                    text.next(at).min(self.text.len())
                };
                self.selection = to..to;
                if to != at && self.mode() == ModeKind::Insert {
                    self.handle(Event::InsertCursorMoved { from: at });
                }
            }
            (Reaction::PassThrough, Modifier::None, Key::Enter) => {
                self.record_history();
                self.enter();
            }
            // エディタの Backspace: 選択があれば消し、なければカーソルの前の 1 文字を消す
            (Reaction::PassThrough, Modifier::None, Key::Backspace) => {
                let at = self.selection.clone();
                let start = if at.is_empty() {
                    VimText::new(&self.text).previous(at.start)
                } else {
                    at.start
                };
                if start < at.end {
                    self.record_history();
                    self.replace(start..at.end, "");
                }
            }
            _ => {}
        }
    }

    /// エディタの Enter の代わり: 改行して、カーソルの行の字下げを次の行にも入れる
    fn enter(&mut self) {
        let text = VimText::new(&self.text);
        let indent = text.indentation(text.line(self.selection.start));
        let at = self.selection.clone();
        self.replace(at, &format!("\n{indent}"));
    }

    /// コマンドラインのモードで押したキー: 画面の側の入力欄と同じく、文字はためて打つたびに知らせ、
    /// Enter で送り、Esc（と空での Backspace）で閉じる
    fn type_in_command_line(&mut self, key: Key) {
        match key {
            Key::Char(ch) => {
                self.typed_command.push(ch);
                let typed = self.typed_command.clone();
                self.handle(Event::CommandLineChanged(&typed));
            }
            Key::Backspace if !self.typed_command.is_empty() => {
                self.typed_command.pop();
                let typed = self.typed_command.clone();
                self.handle(Event::CommandLineChanged(&typed));
            }
            Key::Enter => {
                let typed = std::mem::take(&mut self.typed_command);
                self.handle(Event::CommandLineSubmitted(&typed));
            }
            Key::Escape | Key::Backspace => {
                self.typed_command.clear();
                self.handle(Event::CommandLineCancelled);
            }
            _ => {}
        }
    }

    /// コマンドラインに入力して Enter を押す
    pub fn command_line(&mut self, input: &str) {
        self.handle(Event::CommandLineChanged(input));
        self.handle(Event::CommandLineSubmitted(input));
    }

    pub fn handle(&mut self, event: Event<'_>) -> Reaction {
        let view = View {
            text: &self.text,
            selection: self.selection.clone(),
            viewport: self.viewport.clone(),
            changes: &self.changes,
            wrap: self.wrap.as_deref().map_or(Wrap::Off, Wrap::On),
            history: None,
        };
        let reaction = self.vim.handle(event, &view);
        self.apply(reaction.effects());
        reaction
    }

    fn record_history(&mut self) {
        self.history
            .push((self.text.as_str().to_string(), self.selection.clone()));
        self.redo.clear();
    }

    fn replace(&mut self, range: Range<usize>, text: &str) {
        self.text.replace(range.clone(), text);
        let end = range.start + text.len();
        self.selection = end..end;
    }

    fn apply(&mut self, effects: &[VimEffect]) {
        // 元に戻す / やり直すは履歴を動かすので、ここでは積まない
        if effects.iter().any(|effect| {
            matches!(
                effect,
                VimEffect::Replace { .. }
                    | VimEffect::EraseTypedEscape
                    | VimEffect::BreakLine { .. }
                    | VimEffect::InsertTab { .. }
                    | VimEffect::IndentBackspace { .. }
            )
        }) {
            self.record_history();
        }
        for effect in effects {
            match effect {
                VimEffect::MoveCursor(offset) => self.selection = *offset..*offset,
                VimEffect::Select(range) => self.selection = range.clone(),
                VimEffect::SelectBlock(ranges) => {
                    // エディタと同じく、先頭の範囲が選択範囲として返ってくる
                    if let Some(first) = ranges.first() {
                        self.selection = first.clone();
                    }
                    self.block_selections.clone_from(ranges);
                }
                VimEffect::Replace { range, text } => self.replace(range.clone(), text),
                // エディタの Backspace と同じく、カーソルの前の 1 文字を消す（Harness のカーソルは 1 つ）
                VimEffect::EraseTypedEscape => {
                    let cursor = self.selection.start;
                    let previous = VimText::new(&self.text).previous(cursor);
                    self.replace(previous..cursor, "");
                    let target = super::cursor_leaving_insert(&self.text, previous);
                    self.selection = target..target;
                }
                // カーソルは 1 つなので、エディタの Tab / Backspace のあと直す分まで当てたものになる
                VimEffect::InsertTab { spaces } => {
                    let at = self.selection.clone();
                    self.replace(at, &" ".repeat(*spaces));
                }
                VimEffect::IndentBackspace { start, fill } => {
                    let cursor = self.selection.start;
                    self.replace(*start..cursor, &" ".repeat(*fill));
                }
                // エディタの Enter のあと、改行した行の字下げを消す（カーソルは新しい行のまま）
                VimEffect::BreakLine { strip } => {
                    self.enter();
                    let cursor = self.selection.start;
                    self.text.replace(strip.clone(), "");
                    let cursor = cursor - strip.len();
                    self.selection = cursor..cursor;
                }
                VimEffect::Undo => {
                    if let Some((text, selection)) = self.history.pop() {
                        self.redo
                            .push((self.text.as_str().to_string(), self.selection.clone()));
                        self.text = StringText::new(text);
                        self.selection = selection.start..selection.start;
                    }
                }
                VimEffect::Redo => {
                    if let Some((text, selection)) = self.redo.pop() {
                        self.history
                            .push((self.text.as_str().to_string(), self.selection.clone()));
                        self.text = StringText::new(text);
                        self.selection = selection;
                    }
                }
                VimEffect::Notify(notice) => self.messages.push(notice.to_string()),
                other => self.others.push(other.clone()),
            }
        }
    }
}

fn special_key(name: &str) -> Option<(Key, Modifier)> {
    if let Some(arrow) = name.strip_prefix("S-") {
        let (key, Modifier::None) = special_key(arrow)? else {
            return None;
        };
        return Some((key, Modifier::Shift));
    }
    let key = match name {
        "Esc" => Key::Escape,
        "CR" => Key::Enter,
        "BS" => Key::Backspace,
        "Tab" => Key::Tab,
        "Left" => Key::Left,
        "Right" => Key::Right,
        "Up" => Key::Up,
        "Down" => Key::Down,
        _ => {
            let ch = name.strip_prefix("C-")?;
            let mut chars = ch.chars();
            let (Some(ch), None) = (chars.next(), chars.next()) else {
                return None;
            };
            return Some((Key::Char(ch), Modifier::Control));
        }
    };
    Some((key, Modifier::None))
}
