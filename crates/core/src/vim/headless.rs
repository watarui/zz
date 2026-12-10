//! 画面のないエディタ: Vim の依頼（[`VimEffect`]）を、自分の持つテキスト・選択・元に戻す履歴に当てる。
//!
//! GUI ではエディタコンポーネントと Shell の解釈器がする仕事を、GPUI を使わずにする。テキストは
//! [`EditableText`] 越しに書き換えるので、テストは [`StringText`]、ターミナル版は Rope で持てる。テストの道具
//! （`vim::harness`）は、これをテストの書き方で包んで使う。
//!
//! 元に戻す・やり直すは、Shell と同じ履歴（[`EditHistory`]）と段のまとまり（[`UndoGroups`]）で当て、カーソルも
//! Shell と同じく [`CursorTracker`](crate::text::history::CursorTracker) と [`Vim::cursor_after_rewind`] で置く。
//! 編集は当てる直前のカーソル（[`HeadlessEditor::selection()`] の頭。Vim が [`VimEffect::CursorBeforeChange`] で
//! 伝えたならそれ）と一緒に記録する

use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation as _;

use super::UndoGroups;
use super::keymap;
use super::text::{DisplayColumn, VimText, grapheme_width};
use super::{
    Event, ModeKind, Reaction, ScreenRow, ScreenRows, SelectionHead, Settings, View, Viewport, Vim,
    VimEffect, VimUse, Wrap,
};
use crate::key::{Key, KeyInput, Millis, Modifier};
use crate::text::history::{CursorBefore, EditHistory, Revision, SavedLines, TextPatch};
use crate::text::{EditableText, StringText, floor_char_boundary};

mod screen;
#[cfg(test)]
mod tests;

pub use screen::{Screen, ShownRow};

/// 画面のないエディタ: Vim の依頼を、自分の持つテキスト・選択・元に戻す履歴に当てる。
/// GUI ではエディタコンポーネントと Shell の解釈器がする仕事。
///
/// 欄は crate の中（Core のテスト）からだけ読み書きする。crate の外は読む口（[`Self::text()`] など）だけを使う
/// （テキストと元に戻す履歴を別々に入れ替えられないようにする）
pub struct HeadlessEditor<T> {
    pub(crate) vim: Vim,
    pub(crate) text: T,
    pub(crate) selection: Range<usize>,
    /// 次の [`Self::handle`] で渡す、選択のどちらの端にカーソルがあるか（Vim の外で選んだように置くときだけ。
    /// 渡したら終わりの側に戻る。Shell が Vim のキーで置く選択も終わりの側）
    pub(crate) head: SelectionHead,
    pub(crate) viewport: Viewport,
    /// 変更の始まりの行（`]c` `[c` の行き先。差分の一覧の代わり）
    pub(crate) changes: Vec<usize>,
    /// 長い行の段（`gj` `gk`）。`None` なら折り返さない（`nowrap`）
    pub(crate) wrap: Option<Box<dyn ScreenRows>>,
    /// 矩形選択で選んだ範囲
    pub(crate) block_selections: Vec<Range<usize>>,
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
    /// Vim は受けず、エディタの打鍵として当てた（文字・矢印・Home・End・Enter・Backspace・Delete）
    Editor,
    /// コマンドラインの入力欄が受けた
    CommandLine,
    /// だれも受けなかった（何も変えていない）
    Nobody,
}

/// 決まった見た目の列数で、書記素ごとに段を切る折り返し（Neovim の既定の `wrap` と同じ形。字下げはしない）。
/// タブは `tab_width` の倍数の列まで。入らない全角の字は次の段へ送る
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GraphemeWrap {
    /// 1 段の見た目の列数
    pub columns: usize,
    /// タブの幅（0 なら 1 として数える）
    pub tab_width: usize,
}

impl ScreenRows for GraphemeWrap {
    fn rows(&self, _line: usize, text: &str) -> Option<Vec<ScreenRow>> {
        let tab_width = self.tab_width.max(1);
        let mut rows = vec![ScreenRow {
            start: 0,
            indent: 0,
        }];
        let (mut column, mut row_column) = (0, 0);
        for (at, grapheme) in text.grapheme_indices(true) {
            let width = grapheme_width(grapheme, column, tab_width);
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

/// 利用者のキーから起きたことか（動いたカーソルを見せる）。GUI と同じく、Vim の外で選択が変わった知らせ・Vim を
/// ON にした知らせ・クリップボードを読んだ知らせでは、カーソルを見せるためにスクロールしない
const fn follows_keys(event: &Event<'_>) -> bool {
    matches!(
        event,
        Event::Key(_)
            | Event::CommandLineChanged(_)
            | Event::CommandLineSubmitted(_)
            | Event::CommandLineCancelled
    )
}

/// コマンドラインの `Ctrl-W` で残す長さ: 後ろの ASCII の空白を飛ばし、その前の同じ種類の文字の並びを消す（Neovim の
/// `:` の行と同じ。種類は単語の移動と同じ `CharClass` で、全角の空白も空白の種類）
fn word_erased(typed: &str) -> usize {
    let source = StringText::new(typed);
    let text = VimText::new(&source);
    let mut end = typed
        .trim_end_matches(|ch: char| ch.is_ascii_whitespace())
        .len();
    if end == 0 {
        return 0;
    }
    let class = text.class(text.previous(end));
    while end > 0 && text.class(text.previous(end)) == class {
        end = text.previous(end);
    }
    end
}

impl<T: EditableText> HeadlessEditor<T> {
    /// Normal モードで、カーソルを `cursor` に置いて始める
    #[must_use]
    pub fn new(text: T, cursor: usize, settings: Settings) -> Self {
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

    /// テキスト
    #[must_use]
    pub fn text(&self) -> &T {
        &self.text
    }

    /// 選択（空ならカーソルの位置）
    #[must_use]
    pub fn selection(&self) -> Range<usize> {
        self.selection.clone()
    }

    /// Vim の状態機械（モード・打ちかけのキー・キーガイド・検索の強調などは、Vim の口で読む）
    #[must_use]
    pub fn vim(&self) -> &Vim {
        &self.vim
    }

    /// 矩形選択で選んだ範囲（行ごと。上の行から）
    #[must_use]
    pub fn block_selections(&self) -> &[Range<usize>] {
        &self.block_selections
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

    /// 描くカーソル: Visual モードなら選択の動く側の端の文字（文字の境界に丸める）、ほかは選択の頭。GUI が描く所と
    /// 同じ決め（マウスで選んでいる途中の分はない）。ステータスバーの行と列、上下に余白を空けて見せる所もここを読む
    #[must_use]
    pub fn shown_cursor(&self) -> usize {
        match self.vim.visual_head() {
            Some(head) => floor_char_boundary(&self.text, head),
            None => self.selection.start,
        }
    }

    /// テキストの版（保存したときの版と比べて、保存していない変更があるかを決める）
    #[must_use]
    pub fn revision(&self) -> Revision {
        self.history.revision()
    }

    /// 設定を替える（設定ファイルを読み直したとき・`:set` のあと）
    pub fn set_settings(&mut self, settings: Settings) {
        self.vim.set_settings(settings);
    }

    /// 次の編集を、元に戻す新しい段にして（保存の前と後の打鍵を 1 段にまとめない）、今の版を返す。保存するときに
    /// 書く前と、終わりの改行を足したあとに呼び、返った版を保存した版として覚える。打つモードの途中なら、入ってから
    /// 抜けるまでの段はつないだまま（GUI の保存と同じ）
    pub fn seal(&mut self) -> Revision {
        self.history.seal();
        self.history.revision()
    }

    /// 保存で書いたテキストにそろえて、終わりに改行を足す（足すかは呼ぶ側が決める）。編集として履歴に記録し、
    /// 選択は動かさない（打っている途中なら、打っている段に入る）。終わりの空の行を行として覚えていたら、Vim は
    /// 忘れる（足した改行が、その行の終わりの印になる）
    pub fn append_final_newline(&mut self) {
        let (selection, end) = (self.selection.clone(), self.text.len());
        self.replace(end..end, "\n");
        self.selection = selection;
        self.vim.final_newline_added();
    }

    /// 画面つきでキーを押す（製品の入口）。押す前に、画面から見えている範囲と折り返しを入れる。押したあと、
    /// スクロールの依頼（`Ctrl-E` `zt` など）を画面に当てて `requests` から除き、スクロールの依頼がなくて描く
    /// カーソルが動いたなら、上下に余白を空けて見せる
    pub fn press_on(&mut self, screen: &mut Screen, input: KeyInput) -> Pressed {
        self.view_through(screen);
        let before = self.shown_cursor();
        let mut pressed = self.press(input);
        self.follow(screen, &mut pressed.requests, before, true);
        pressed
    }

    /// 画面つきで、キーでないイベント（`Activated`・`ClipboardRead` など）を渡す。画面への当て方は
    /// [`Self::press_on`] と同じだが、カーソルを見せるのはキーから起きたイベント（コマンドラインの入力）だけ
    pub fn handle_on(&mut self, screen: &mut Screen, event: Event<'_>) -> Handled {
        self.view_through(screen);
        let before = self.shown_cursor();
        let follows = follows_keys(&event);
        let mut handled = self.handle(event);
        self.follow(screen, &mut handled.requests, before, follows);
        handled
    }

    /// 画面つきで、まとめて貼る（端末のブラケットペースト）。`jk`・自動の字下げ・リストの続きを通さず、1 つの編集で
    /// 入れる。改行は CR LF・CR も LF にする（Neovim の貼り付けと同じ）。
    ///
    /// - Insert モード: 選択を置き換える。入ってから抜けるまでの元に戻す段と、`.` で繰り返す入力に入る
    /// - Replace モード: カーソルから、貼る字の数だけ行の中の字を置き換え、カーソルは貼ったものの後ろ
    /// - Normal モード: カーソルの字の後ろに入れ、カーソルは入れた最後の字（`p` と同じ向き）。元に戻す 1 段で、
    ///   `.` は同じものを後ろに入れる（`a` で入れてから抜けたのと同じ）。打ちかけのキーがあれば貼らない
    /// - コマンドライン: 最初の行だけを入力に足す
    /// - Visual モード: 貼らない（[`Taken::Nobody`]）
    ///
    /// 画面への当て方は [`Self::press_on`] と同じ
    pub fn paste_on(&mut self, screen: &mut Screen, text: &str) -> Pressed {
        self.view_through(screen);
        let before = self.shown_cursor();
        let mut pasted = self.paste(text);
        self.follow(screen, &mut pasted.requests, before, true);
        pasted
    }

    /// 次に Vim に渡す見えている範囲と折り返しを、画面のものにする
    fn view_through(&mut self, screen: &Screen) {
        self.viewport = screen.viewport(&self.text);
        self.wrap = Some(Box::new(screen.wrap()));
    }

    /// 当てたあとの画面: スクロールの依頼を並んだ順に画面に当てて `requests` から除く。スクロールの依頼がなく、
    /// キーから起きたこと（`follows_keys`）で、描くカーソルが `before` から動いたなら、上下に余白を空けて見せる
    /// （GUI と同じ。スクロールの依頼があれば、Vim がその表示の中に置いたカーソルのまま。カーソルが動かなければ、
    /// 画面の側で動かした表示のまま）
    fn follow(
        &self,
        screen: &mut Screen,
        requests: &mut Vec<VimEffect>,
        before: usize,
        follows_keys: bool,
    ) {
        let mut scrolled = false;
        requests.retain(|request| match request {
            VimEffect::ScrollLines(rows) => {
                screen.scroll_by(&self.text, *rows);
                scrolled = true;
                false
            }
            VimEffect::ScrollCursorTo(to) => {
                screen.scroll_cursor_to(&self.text, self.shown_cursor(), *to);
                scrolled = true;
                false
            }
            _ => true,
        });
        let cursor = self.shown_cursor();
        if follows_keys && !scrolled && cursor != before {
            screen.reveal(&self.text, cursor);
        }
    }

    /// まとめて貼る（[`Self::paste_on`] の画面に当てる前まで）
    fn paste(&mut self, text: &str) -> Pressed {
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        let (mut requests, mut uses) = (Vec::new(), Vec::new());
        let taken = match self.mode() {
            ModeKind::Insert => {
                let at = self.selection.clone();
                self.replace(at, &text);
                Taken::Editor
            }
            ModeKind::Replace => {
                self.overwrite(&text);
                Taken::Editor
            }
            ModeKind::Normal if self.vim.pending_keys().is_empty() => {
                self.paste_after_cursor(&text, &mut requests);
                Taken::Editor
            }
            ModeKind::CommandLine => {
                let first = text.split('\n').next().unwrap_or_default();
                if !first.is_empty() {
                    self.typed_command.push_str(first);
                    let typed = self.typed_command.clone();
                    let handled = self.handle(Event::CommandLineChanged(typed.as_str().into()));
                    requests.extend(handled.requests);
                    uses.extend(handled.uses);
                }
                Taken::CommandLine
            }
            _ => Taken::Nobody,
        };
        Pressed {
            taken,
            requests,
            uses,
        }
    }

    /// Replace モードの貼り付け: カーソルから、貼る字（改行を除く）の数だけ行の中の字を `text` に置き換え、
    /// カーソルは貼ったものの後ろへ（打って置き換えたのと同じ所）
    fn overwrite(&mut self, text: &str) {
        let source = VimText::new(&self.text);
        let at = self.selection.start;
        let line_end = source.line_range(source.line(at)).end;
        let count = text
            .graphemes(true)
            .filter(|&grapheme| grapheme != "\n")
            .count();
        let mut end = at;
        for _ in 0..count {
            if end >= line_end {
                break;
            }
            end = source.next(end).min(line_end);
        }
        self.replace(at..end, text);
    }

    /// Normal モードの貼り付け: Vim で `a` を押して入り、貼るものをエディタの打鍵で入れ、Esc で抜ける（Neovim の
    /// 貼り付けと同じく、`.` は `a` で入れて抜けたのと同じに繰り返し、元に戻すと貼る前のカーソルへ戻る）。
    /// 押した `a` と Esc は使った割り当てに数えない（貼り付けはキーを使っていない）
    fn paste_after_cursor(&mut self, text: &str, requests: &mut Vec<VimEffect>) {
        let before = self.selection.start;
        let append = KeyInput::plain(Key::Char('a'), Millis(0));
        requests.extend(self.handle(Event::Key(append)).requests);
        if self.mode() != ModeKind::Insert {
            return;
        }
        self.change_from = Some(before);
        let at = self.selection.clone();
        self.replace(at, text);
        let escape = KeyInput::plain(Key::Escape, Millis(0));
        requests.extend(self.handle(Event::Key(escape)).requests);
    }

    /// キーを押す。コマンドラインの間は入力欄へ、ほかは Vim へ。Vim が受けなかった文字・矢印・Home・End・Enter・
    /// Backspace・Delete は、エディタの打鍵として当てる
    pub fn press(&mut self, input: KeyInput) -> Pressed {
        let KeyInput { key, modifier, .. } = input;
        if self.mode() == ModeKind::CommandLine {
            let (mut requests, mut uses) = (Vec::new(), Vec::new());
            let taken = self.type_in_command_line(key, modifier, &mut requests, &mut uses);
            return Pressed {
                taken,
                requests,
                uses,
            };
        }
        // 打つモードの、ほかのキーの別名の Ctrl と文字（`Ctrl-H` は Backspace など）は、Vim が受けなければ、
        // 読み替えた先のキーとしてエディタに当てる
        let typed = match (key, modifier) {
            (Key::Char(ch), Modifier::Control) if self.mode().types_text() => {
                keymap::control_alias(ch, true).map_or((key, modifier), |key| (key, Modifier::None))
            }
            _ => (key, modifier),
        };
        let Handled {
            reaction,
            mut requests,
            mut uses,
        } = self.handle(Event::Key(input));
        let taken = match reaction {
            Reaction::Handled(_) => Taken::Vim,
            Reaction::PassThrough => {
                self.type_in_editor(typed.0, typed.1, &mut requests, &mut uses)
            }
        };
        Pressed {
            taken,
            requests,
            uses,
        }
    }

    /// Vim が受けなかったキーを、エディタの打鍵として当てる。Vim の状態機械を通さない打鍵は、ここにまとめる。
    /// 当てたら [`Taken::Editor`]、当てるものがなければ [`Taken::Nobody`]。当てる途中で Vim に知らせた分の依頼と
    /// 割り当ては `requests` と `uses` に足す
    fn type_in_editor(
        &mut self,
        key: Key,
        modifier: Modifier,
        requests: &mut Vec<VimEffect>,
        uses: &mut Vec<VimUse>,
    ) -> Taken {
        if modifier != Modifier::None {
            return Taken::Nobody;
        }
        // Vim はどのモードでも Delete・Home・End を受けない。打つモードの間だけ、エディタの打鍵として当てる
        if matches!(key, Key::Delete | Key::Home | Key::End) && !self.mode().types_text() {
            return Taken::Nobody;
        }
        match key {
            // エディタが文字を入力したことにする
            Key::Char(ch) => {
                let at = self.selection.clone();
                self.replace(at, &ch.to_string());
            }
            // エディタの左右の矢印（Insert モード）: 1 文字ずつ動く（行もまたぐ）
            Key::Left | Key::Right => {
                let text = VimText::new(&self.text);
                let at = self.selection.start;
                let to = if key == Key::Left {
                    text.previous(at)
                } else {
                    text.next(at).min(self.text.len())
                };
                self.move_while_typing(at, to, requests, uses);
            }
            // エディタの上下の矢印（Insert モード）: 1 行上・下の、今の見た目の列（全角は 2 列、タブは字下げの幅の
            // 倍数の列まで）にかかる字の前へ動く。行が短ければ行末。最初の行の上・最後の行の下へは動かない。
            // 保ちたい列は覚えない（続けて押すと、短い行で列が縮む）
            Key::Up | Key::Down => {
                let text = VimText::new(&self.text);
                let at = self.selection.start;
                let line = text.line(at);
                let target = if key == Key::Up {
                    line.checked_sub(1)
                } else {
                    Some(line + 1).filter(|&next| next <= text.raw_last_line())
                };
                let to = target.map_or(at, |target| {
                    let tab_width = self.vim.settings.shift_width.get();
                    let column = text.display_column(at, tab_width);
                    text.display_offset(target, DisplayColumn::At(column), tab_width)
                });
                self.move_while_typing(at, to, requests, uses);
            }
            // エディタの Home・End: 行頭（字下げの前）・行末へ動く。動いたら矢印と同じく段を切る
            Key::Home | Key::End => {
                let text = VimText::new(&self.text);
                let at = self.selection.start;
                let line = text.line_range(text.line(at));
                let to = if key == Key::Home {
                    line.start
                } else {
                    line.end
                };
                self.move_while_typing(at, to, requests, uses);
            }
            Key::Enter => self.enter(),
            // エディタの Backspace・Delete: 選択があれば消し、なければカーソルの前・後ろの 1 文字を消す（行頭・行末
            // なら行をつなぐ）。段は切らない
            Key::Backspace | Key::Delete => {
                let at = self.selection.clone();
                let text = VimText::new(&self.text);
                let erased = match key {
                    _ if !at.is_empty() => at,
                    Key::Backspace => text.previous(at.start)..at.end,
                    _ => at.start..text.next(at.end).min(self.text.len()),
                };
                if erased.start < erased.end {
                    self.replace(erased, "");
                }
            }
            _ => return Taken::Nobody,
        }
        Taken::Editor
    }

    /// エディタの打鍵でカーソルを `from` から `to` へ動かす。動いたら、Shell と同じく打つモードの元に戻す段を切り、
    /// Insert モードなら Vim に知らせる（`.` の記録を区切る）
    fn move_while_typing(
        &mut self,
        from: usize,
        to: usize,
        requests: &mut Vec<VimEffect>,
        uses: &mut Vec<VimUse>,
    ) {
        self.selection = to..to;
        if to != from && self.groups.cut(&mut self.history) && self.mode() == ModeKind::Insert {
            let moved = self.handle(Event::InsertCursorMoved { from });
            requests.extend(moved.requests);
            uses.extend(moved.uses);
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
    /// Enter で送り、Esc（と空での Backspace）で閉じる。Ctrl の付いた文字は入れず、Neovim の `:` の行と同じく
    /// `Ctrl-C` `Ctrl-[` で閉じ、`Ctrl-H` は Backspace、`Ctrl-U` は全部、`Ctrl-W` は語を消す（ほかの Ctrl の文字は
    /// 受けない: [`Taken::Nobody`]）。当てなかった依頼と使った割り当ては `requests` と `uses` に足す
    fn type_in_command_line(
        &mut self,
        key: Key,
        modifier: Modifier,
        requests: &mut Vec<VimEffect>,
        uses: &mut Vec<VimUse>,
    ) -> Taken {
        let control = modifier == Modifier::Control;
        let key = match key {
            Key::Char('c' | '[') if control => Key::Escape,
            Key::Char('h') if control => Key::Backspace,
            key => key,
        };
        let handled = match key {
            Key::Char(ch @ ('u' | 'w')) if control => {
                let kept = if ch == 'u' {
                    0
                } else {
                    word_erased(&self.typed_command)
                };
                if kept == self.typed_command.len() {
                    return Taken::CommandLine;
                }
                self.typed_command.truncate(kept);
                let typed = self.typed_command.clone();
                self.handle(Event::CommandLineChanged(typed.as_str().into()))
            }
            Key::Char(_) if control => return Taken::Nobody,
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
            _ => return Taken::CommandLine,
        };
        requests.extend(handled.requests);
        uses.extend(handled.uses);
        Taken::CommandLine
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

    /// [`Self::replace`] と同じだが、元に戻す段が保存する行を `saved` にする。Vim の外の編集なので、置いたカーソルを
    /// 追従させる（Shell と同じく、Vim が頼んだ置き換えのほかの編集を知らせる: [`Vim::text_edited`]）
    fn replace_saving(&mut self, range: Range<usize>, text: &str, saved: SavedLines) {
        let old = self
            .vim
            .follows_edits()
            .then(|| self.text.slice(range.clone()));
        if self.write(range.clone(), text, saved)
            && let Some(old) = old
        {
            self.vim.text_edited(&range, &old, text);
        }
    }

    /// `range` を `text` に置き換えて記録する（Vim が頼んだ置き換えは、Vim が自分で追うので、これだけを当てる）。
    /// 範囲がテキストの外・文字の途中で記録できない置き換えは当てない（履歴に残らない編集を作らない）。当てたなら true
    fn write(&mut self, range: Range<usize>, text: &str, saved: SavedLines) -> bool {
        let cursor = self.change_from.take().unwrap_or(self.selection.start);
        let Ok(patch) = TextPatch::replacing(&self.text, range.clone(), text, saved) else {
            return false;
        };
        self.history
            .record(patch, CursorBefore::at(&self.text, cursor));
        self.text.replace(range.clone(), text);
        let end = range.start + text.len();
        self.selection = end..end;
        true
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
            let old = self
                .vim
                .follows_edits()
                .then(|| self.text.slice(patch.old_range()));
            self.text.replace(patch.old_range(), patch.new_text());
            if let Some(old) = old {
                self.vim
                    .text_edited(&patch.old_range(), &old, patch.new_text());
            }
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
                    self.write(range.clone(), text, *saved);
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
                    let cursor = cursor.saturating_sub(strip.len());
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
                | VimEffect::Discard
                | VimEffect::Exit(_)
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
