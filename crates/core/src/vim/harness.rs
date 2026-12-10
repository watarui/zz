//! 画面のないエディタをテストの書き方で包む道具（テストで使う）。
//!
//! [`Harness`] は Vim が返した依頼（[`VimEffect`]）をテキストとカーソルに当てる。zz-core のテストと、Shell の
//! 差分テスト（本物のエディタコンポーネントと結果を比べる）が使う。Shell からは `test-support` の機能で使う。
//! カーソル位置はテキスト中の `|` で表す（`|` 自体はテキストに含めない）。
//!
//! 依頼を当てるのは中の [`HeadlessEditor`]。[`Harness`] はそれをテストの書き方（`|` のカーソル・`<Esc>` の
//! キーの書き方・時計・当てなかった依頼をためる欄）で包み、中の欄と関数は [`std::ops::Deref`] 越しに見せる。
//!
//! 元に戻す・やり直すは、Shell と同じ履歴（[`EditHistory`]）と段のまとまり（[`UndoGroups`]）で当て、カーソルも
//! Shell と同じく [`CursorTracker`](crate::text::history::CursorTracker) と [`Vim::cursor_after_rewind`] で置く。
//! 編集は当てる直前のカーソル（[`HeadlessEditor::selection`] の頭。Vim が [`VimEffect::CursorBeforeChange`] で
//! 伝えたならそれ）と一緒に記録する

use std::ops::{Deref, DerefMut, Range};

use unicode_segmentation::UnicodeSegmentation as _;

use super::UndoGroups;
use super::state::{Insert, Mode};
use super::text::{VimText, grapheme_width};
use super::{
    Event, ModeKind, Reaction, ScreenRow, ScreenRows, SelectionHead, Settings, View, Viewport, Vim,
    VimEffect, VimUse, Wrap,
};
use crate::key::{Key, KeyInput, Millis, Modifier};
use crate::text::history::{CursorBefore, EditHistory, SavedLines, TextPatch};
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

/// 画面のないエディタ: Vim の依頼を、自分の持つテキスト・選択・元に戻す履歴に当てる。
/// GUI ではエディタコンポーネントと Shell の解釈器がする仕事
pub struct HeadlessEditor {
    pub vim: Vim,
    pub text: StringText,
    pub selection: Range<usize>,
    /// 次の [`Self::handle`] で渡す、選択のどちらの端にカーソルがあるか（Vim の外で選んだように置くときだけ。
    /// 渡したら終わりの側に戻る。Shell が Vim のキーで置く選択も終わりの側）
    pub head: SelectionHead,
    pub viewport: Viewport,
    /// 変更の始まりの行（`]c` `[c` の行き先。差分の一覧の代わり）
    pub changes: Vec<usize>,
    /// 長い行の段（`gj` `gk`）。`None` なら折り返さない（`nowrap`）
    pub wrap: Option<Box<dyn ScreenRows>>,
    /// 矩形選択で選んだ範囲
    pub block_selections: Vec<Range<usize>>,
    /// 元に戻す履歴（Shell と同じもの）
    history: EditHistory,
    /// 元に戻す段のまとまり（Shell と同じもの）
    groups: UndoGroups,
    /// 預かった、次の置き換えの変える前のカーソル（[`VimEffect::CursorBeforeChange`]。キーの依頼を当て終えたら捨てる）
    change_from: Option<usize>,
    /// コマンドライン（`:` `/` `?`）に打っている文字列。画面の側の入力欄の代わり
    typed_command: String,
}

/// [`HeadlessEditor::handle`] の結果
pub struct Handled {
    /// Vim の反応そのまま（当てた依頼も入っている）
    pub reaction: Reaction,
    /// 当てなかった依頼（並んだ順。当てる途中で Vim に渡した知らせの分も、その場所に入る）
    pub requests: Vec<VimEffect>,
    /// Vim が使った割り当て（[`Vim::used`]。依頼を当てる前に読んだもの。途中で渡した知らせの分も順に）
    pub uses: Vec<VimUse>,
}

/// [`HeadlessEditor::press`] の結果
pub struct Pressed {
    pub taken: Taken,
    /// 当てなかった依頼（[`Handled::requests`] と同じ）
    pub requests: Vec<VimEffect>,
    /// Vim が使った割り当て（[`Handled::uses`] と同じ）
    pub uses: Vec<VimUse>,
}

/// 押したキーをだれが受けたか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Taken {
    /// Vim が受けた
    Vim,
    /// Vim は受けず、エディタの打鍵として当てた（文字・左右の矢印・Enter・Backspace）
    Editor,
    /// コマンドラインの入力欄が受けた
    CommandLine,
    /// だれも受けなかった（何も変えていない）
    Nobody,
}

impl HeadlessEditor {
    /// Normal モードで、カーソルを `cursor` に置いて始める
    #[must_use]
    pub fn new(text: StringText, cursor: usize, settings: Settings) -> Self {
        Self {
            vim: Vim::new(settings),
            text,
            selection: cursor..cursor,
            head: SelectionHead::End,
            viewport: Viewport::default(),
            changes: Vec::new(),
            wrap: None,
            block_selections: Vec::new(),
            history: EditHistory::new(),
            groups: UndoGroups::default(),
            change_from: None,
            typed_command: String::new(),
        }
    }

    /// 元に戻せる段の数
    #[must_use]
    pub fn undo_steps(&self) -> usize {
        self.history.undo_steps()
    }

    /// やり直せる段の数
    #[must_use]
    pub fn redo_steps(&self) -> usize {
        self.history.redo_steps()
    }

    #[must_use]
    pub fn mode(&self) -> ModeKind {
        self.vim.mode()
    }

    #[must_use]
    pub fn selected_text(&self) -> String {
        self.text.slice(self.selection.clone())
    }

    /// キーを押す。コマンドラインの間は入力欄へ、ほかは Vim へ。Vim が受けなかった文字・左右の矢印・Enter・
    /// Backspace は、エディタの打鍵として当てる
    pub fn press(&mut self, input: KeyInput) -> Pressed {
        let KeyInput { key, modifier, .. } = input;
        if self.mode() == ModeKind::CommandLine {
            let (mut requests, mut uses) = (Vec::new(), Vec::new());
            self.type_in_command_line(key, &mut requests, &mut uses);
            return Pressed {
                taken: Taken::CommandLine,
                requests,
                uses,
            };
        }
        let Handled {
            reaction,
            mut requests,
            mut uses,
        } = self.handle(Event::Key(input));
        let taken = match (reaction, modifier, key) {
            (Reaction::Handled(_), ..) => Taken::Vim,
            // エディタが文字を入力したことにする
            (Reaction::PassThrough, Modifier::None, Key::Char(ch)) => {
                let at = self.selection.clone();
                self.replace(at, &ch.to_string());
                Taken::Editor
            }
            // エディタの左右の矢印（Insert モード）: 1 文字ずつ動く（行もまたぐ）。動いたら、Shell と同じく
            // 打つモードの元に戻す段を切り、Insert モードの Vim に知らせる
            (Reaction::PassThrough, Modifier::None, Key::Left | Key::Right) => {
                let text = VimText::new(&self.text);
                let at = self.selection.start;
                let to = if key == Key::Left {
                    text.previous(at)
                } else {
                    text.next(at).min(self.text.len())
                };
                self.selection = to..to;
                if to != at && self.groups.cut(&mut self.history) && self.mode() == ModeKind::Insert
                {
                    let moved = self.handle(Event::InsertCursorMoved { from: at });
                    requests.extend(moved.requests);
                    uses.extend(moved.uses);
                }
                Taken::Editor
            }
            (Reaction::PassThrough, Modifier::None, Key::Enter) => {
                self.enter();
                Taken::Editor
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
                    self.replace(start..at.end, "");
                }
                Taken::Editor
            }
            _ => Taken::Nobody,
        };
        Pressed {
            taken,
            requests,
            uses,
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
    /// Enter で送り、Esc（と空での Backspace）で閉じる。当てなかった依頼と使った割り当ては `requests` と
    /// `uses` に足す
    fn type_in_command_line(
        &mut self,
        key: Key,
        requests: &mut Vec<VimEffect>,
        uses: &mut Vec<VimUse>,
    ) {
        let handled = match key {
            Key::Char(ch) => {
                self.typed_command.push(ch);
                let typed = self.typed_command.clone();
                self.handle(Event::CommandLineChanged(typed.as_str().into()))
            }
            Key::Backspace if !self.typed_command.is_empty() => {
                self.typed_command.pop();
                let typed = self.typed_command.clone();
                self.handle(Event::CommandLineChanged(typed.as_str().into()))
            }
            Key::Enter => {
                let typed = std::mem::take(&mut self.typed_command);
                self.handle(Event::CommandLineSubmitted(typed.as_str().into()))
            }
            Key::Escape | Key::Backspace => {
                self.typed_command.clear();
                self.handle(Event::CommandLineCancelled)
            }
            _ => return,
        };
        requests.extend(handled.requests);
        uses.extend(handled.uses);
    }

    /// Vim に `event` を渡し、返った依頼を当てる（Shell と同じく、テキストを変える依頼の全部と、打つモードの間を
    /// 元に戻す 1 段にまとめる）
    pub fn handle(&mut self, event: Event<'_>) -> Handled {
        let view = View {
            text: &self.text,
            selection: self.selection.clone(),
            head: std::mem::take(&mut self.head),
            viewport: self.viewport.clone(),
            changes: &self.changes,
            wrap: self.wrap.as_deref().map_or(Wrap::Off, Wrap::On),
            history: Some(&self.history),
        };
        let reaction = self.vim.handle(event, &view);
        let mut requests = Vec::new();
        let mut uses: Vec<VimUse> = self.vim.used().into_iter().collect();
        if let Reaction::Handled(effects) = &reaction {
            let edits = effects.iter().any(VimEffect::edits_text);
            let mode = Some(self.mode());
            let cut = self.vim.step_cut();
            self.groups
                .before_effects(&mut self.history, mode, edits, cut);
            self.apply(effects, &mut requests, &mut uses);
            let mode = Some(self.mode());
            self.groups
                .after_effects(&mut self.history, mode, edits, cut);
            self.change_from = None;
        }
        Handled {
            reaction,
            requests,
            uses,
        }
    }

    /// `range` を `text` に置き換え、カーソルを置き換えた後ろへ。置き換える前のカーソルと一緒に履歴に記録する
    /// （Shell と同じく、頼んだ置き換えのパッチ: [`TextPatch::replacing`]。段は変わった行だけを保存する）
    fn replace(&mut self, range: Range<usize>, text: &str) {
        self.replace_saving(range, text, SavedLines::Changed);
    }

    /// [`Self::replace`] と同じだが、元に戻す段が保存する行を `saved` にする（Vim の置き換えの依頼のとおり）
    fn replace_saving(&mut self, range: Range<usize>, text: &str, saved: SavedLines) {
        let cursor = self.change_from.take().unwrap_or(self.selection.start);
        if let Ok(patch) = TextPatch::replacing(&self.text, range.clone(), text, saved) {
            self.history
                .record(patch, CursorBefore::at(&self.text, cursor));
        }
        self.text.replace(range.clone(), text);
        let end = range.start + text.len();
        self.selection = end..end;
    }

    /// 元に戻す（`undo` が false ならやり直す）。Shell と同じく、パッチを当てながら置く所を追い、Vim が決めた所へ
    /// カーソルを置いて、打つモードでなければ Vim に知らせる（Normal モードの位置に直す。知らせて当てなかった依頼と
    /// 使った割り当ては `requests` と `uses` に足す）
    fn rewind(&mut self, undo: bool, requests: &mut Vec<VimEffect>, uses: &mut Vec<VimUse>) {
        let replay = if undo {
            self.history.undo()
        } else {
            self.history.redo()
        };
        let Some(replay) = replay else {
            return;
        };
        let mut tracker =
            replay.cursor_tracker(&self.text, self.selection.start, self.vim.empty_last_line());
        for patch in replay.patches() {
            if patch.check(&self.text).is_err() {
                self.history.clear();
                return;
            }
            tracker.before_patch(patch, &self.text);
            self.text.replace(patch.old_range(), patch.new_text());
        }
        let at = self
            .vim
            .cursor_after_rewind(&self.text, tracker.finish(&self.text));
        self.selection = at..at;
        if !self.mode().types_text() {
            let handled = self.handle(Event::SelectionChanged);
            requests.extend(handled.requests);
            uses.extend(handled.uses);
        }
    }

    /// 依頼を並んだ順に当てる。当てない依頼は `requests` に足す（依頼を足したら、ここで当てるか返すかを決めるまで
    /// コンパイルが通らないよう、すべての依頼を並べる）
    fn apply(
        &mut self,
        effects: &[VimEffect],
        requests: &mut Vec<VimEffect>,
        uses: &mut Vec<VimUse>,
    ) {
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
                VimEffect::Replace { range, text, saved } => {
                    self.replace_saving(range.clone(), text, *saved);
                }
                // エディタの Backspace と同じく、カーソルの前の 1 文字を消す（画面のないエディタのカーソルは 1 つ）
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
                    self.replace(strip.clone(), "");
                    let cursor = cursor - strip.len();
                    self.selection = cursor..cursor;
                }
                VimEffect::CursorBeforeChange(at) => self.change_from = Some(*at),
                VimEffect::Undo => self.rewind(true, requests, uses),
                VimEffect::Redo => self.rewind(false, requests, uses),
                VimEffect::DropRedo => self.history.drop_redo(),
                // 画面の側の入力欄と同じく、Vim が入れておく入力（`3:` の `.,.+2`）から打ち始める
                VimEffect::OpenCommandLine(_) => {
                    self.typed_command = self
                        .vim
                        .command_line()
                        .map_or_else(String::new, |(_, text)| text.to_string());
                    requests.push(effect.clone());
                }
                VimEffect::Notify(_)
                | VimEffect::CopyToClipboard { .. }
                | VimEffect::Write(_)
                | VimEffect::Close
                | VimEffect::Tabs(_)
                | VimEffect::ScrollLines(_)
                | VimEffect::ScrollCursorTo(_)
                | VimEffect::SetOption(..)
                | VimEffect::SetTabWidth(_)
                | VimEffect::SaveAs { .. }
                | VimEffect::Revert
                | VimEffect::ShowDirectory
                | VimEffect::InsertLines { .. }
                | VimEffect::RunExternal(_)
                | VimEffect::FilterThroughExternal { .. }
                | VimEffect::RunNormal { .. }
                | VimEffect::RunApp(_) => requests.push(effect.clone()),
            }
        }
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
    /// Vim が使った割り当て（[`Vim::used`]）。Shell と同じく [`Self::handle`] のたびに、依頼を当てる前に読んで、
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
