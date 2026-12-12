//! 画面のないエディタをテストの書き方で包む道具（テストで使う）。
//!
//! [`Harness`] は Vim が返した依頼（[`VimEffect`]）をテキストとカーソルに当てる。zz-core のテストと、Shell の
//! 差分テスト（本物のエディタコンポーネントと結果を比べる）が使う。Shell からは `test-support` の機能で使う。
//! カーソル位置はテキスト中の `|` で表す（`|` 自体はテキストに含めない）。
//!
//! 依頼を当てるのは製品の画面のないエディタ（[`HeadlessEditor`]）。[`Harness`] はそれを [`StringText`] で持ち、
//! テストの書き方（`|` のカーソル・`<Esc>` のキーの書き方・時計・当てなかった依頼をためる欄）で包む。中の欄と
//! 関数は [`Deref`] 越しに同じ名前で見せる。

use std::ops::{Deref, DerefMut};

use super::state::{Insert, Mode};
use super::{
    Event, GraphemeWrap, HeadlessEditor, Reaction, ScreenRow, ScreenRows, Settings, Taken,
    VimEffect, VimUse,
};
use crate::key::{Key, KeyInput, Millis, Modifier};
use crate::text::StringText;

/// 決まった見た目の列数で、書記素ごとに段を切る折り返し（タブの幅を 4 にした [`GraphemeWrap`]）
pub struct FixedWidth(pub usize);

impl ScreenRows for FixedWidth {
    fn rows(&self, line: usize, text: &str) -> Option<Vec<ScreenRow>> {
        GraphemeWrap {
            columns: self.0,
            tab_width: crate::config::TabWidth::DEFAULT,
        }
        .rows(line, text)
    }
}

/// 画面のないエディタ（[`HeadlessEditor`]）を、テストの書き方で包んだもの。中の欄と関数は [`Deref`] 越しに
/// 同じ名前で読み書きできる
pub struct Harness {
    editor: HeadlessEditor,
    pub(in crate::vim) now: u64,
    /// 知らせ（文面）
    pub messages: Vec<String>,
    /// テキスト・カーソル・履歴・知らせ以外の依頼
    pub others: Vec<VimEffect>,
    /// 直前のキーを Vim が受け取ったか
    pub last_handled: bool,
    /// Vim が使った割り当て（[`Vim::used`](super::Vim::used)）。Shell と同じく [`Self::handle`] のたびに、依頼を当てる前に読んで、
    /// あれば足す
    pub uses: Vec<VimUse>,
}

impl Deref for Harness {
    type Target = HeadlessEditor;

    fn deref(&self) -> &Self::Target {
        &self.editor
    }
}

impl DerefMut for Harness {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.editor
    }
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
        let text = StringText::new(marked.replacen('|', "", 1));
        Self {
            editor: HeadlessEditor::new(text, cursor, settings),
            now: 1_000,
            messages: Vec::new(),
            others: Vec::new(),
            last_handled: true,
            uses: Vec::new(),
        }
    }

    #[must_use]
    pub fn insert_with_settings(marked: &str, settings: Settings) -> Self {
        let mut harness = Self::with_settings(marked, settings);
        harness.editor.vim.mode = Mode::Insert(Insert::default());
        harness
    }

    /// カーソル位置に `|` を入れたテキスト
    #[must_use]
    pub fn marked(&self) -> String {
        let mut text = self.text.as_str().to_string();
        text.insert(self.selection.start.min(text.len()), '|');
        text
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

    /// 時計を `interval` だけ進めてキーを押す（[`HeadlessEditor::press`]）。Vim が受けたかを
    /// [`Self::last_handled`] に残す（コマンドラインの入力欄が受けたときは変えない）
    pub fn press(&mut self, (key, modifier): (Key, Modifier), interval: u64) {
        self.now += interval;
        let pressed = self.editor.press(KeyInput {
            key,
            modifier,
            at: Millis(self.now),
        });
        match pressed.taken {
            Taken::Vim => self.last_handled = true,
            Taken::Editor | Taken::Nobody => self.last_handled = false,
            Taken::CommandLine => {}
        }
        self.collect(pressed.requests, pressed.uses);
    }

    /// コマンドラインに入力して Enter を押す
    pub fn command_line(&mut self, input: &str) {
        self.handle(Event::CommandLineChanged(input.into()));
        self.handle(Event::CommandLineSubmitted(input.into()));
    }

    /// Vim に `event` を渡し、返った依頼を当てる（[`HeadlessEditor::handle`]）。当てなかった依頼をためる
    pub fn handle(&mut self, event: Event<'_>) -> Reaction {
        let handled = self.editor.handle(event);
        self.collect(handled.requests, handled.uses);
        handled.reaction
    }

    /// 当てなかった依頼と使った割り当てをためる。知らせは文面にする
    fn collect(&mut self, requests: Vec<VimEffect>, uses: Vec<VimUse>) {
        for request in requests {
            match request {
                VimEffect::Notify(notice) => self.messages.push(notice.to_string()),
                other => self.others.push(other),
            }
        }
        self.uses.extend(uses);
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
        "Del" => Key::Delete,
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
