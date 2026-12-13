//! 画面のないエディタ: Vim の依頼（[`VimEffect`]）を、自分の持つテキスト・選択・元に戻す履歴に当てる。
//!
//! GUI ではエディタコンポーネントと Shell の解釈器がする仕事を、GPUI を使わずにする。テキストは
//! [`StringText`] で持つ。テストの道具（`vim::harness`）は、これをテストの書き方で包んで使う。
//!
//! 元に戻す・やり直すは、Shell と同じ履歴（[`EditHistory`]）と段のまとまり（[`UndoGroups`]）で当て、カーソルも
//! Shell と同じく [`CursorTracker`](crate::text::history::CursorTracker) と [`Vim::cursor_after_rewind`] で置く。
//! 編集は当てる直前のカーソル（[`HeadlessEditor::selection()`] の頭）と一緒に記録する。Vim が
//! [`VimEffect::CursorBeforeChange`] で伝えたカーソルは、開いている段のまとまりに預ける
//! （[`EditHistory::set_cursor_before`]。まとまりの段が覚える）

use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation as _;

use super::UndoGroups;
use super::keymap;
use super::text::{DisplayColumn, VimText, grapheme_width};
use super::{
    Event, ModeKind, Reaction, ScreenRow, ScreenRows, SelectionHead, Settings, View, Viewport, Vim,
    VimEffect, VimUse, Wrap,
};
use crate::config::TabWidth;
use crate::key::{Key, KeyInput, Modifier};
use crate::text::history::{CursorBefore, EditHistory, Revision, SavedLines, TextPatch};
use crate::text::{StringText, TextSource as _, floor_char_boundary};

#[cfg(test)]
mod tests;

/// 画面のないエディタ: Vim の依頼を、自分の持つテキスト・選択・元に戻す履歴に当てる。
/// GUI ではエディタコンポーネントと Shell の解釈器がする仕事。
///
/// 欄は crate の中（Core のテスト）からだけ読み書きする。crate の外は読む口（[`Self::text()`] など）だけを使う
/// （テキストと元に戻す履歴を別々に入れ替えられないようにする）
pub struct HeadlessEditor {
    pub(crate) vim: Vim,
    pub(crate) text: StringText,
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
    /// コマンドライン（`:` `/` `?`）に打っている文字列。画面の側の入力欄の代わり
    typed_command: String,
    /// 打つモードの上下の矢印で保ちたい見た目の列（続けて押す間だけ。ほかのキーで忘れる。GUI のエディタ
    /// コンポーネントと Neovim の `curswant` と同じ）
    arrow_column: Option<usize>,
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
/// タブは `tab_width` の倍数の列まで。入らない全角の字は次の段へ送る。
///
/// 段の終わりに入りきらないタブも、分けずに次の段へ送る。Neovim はタブを 2 つの段にまたがって分ける
/// （`columns=12 ts=16` で `ab<Tab>x` の `x` は 2 段目の 5 列目）ので、そうした行の `gj` `gk` `g0` `g$` の段は
/// Neovim と違う。それでも合わせない: この折り返しを使うのはテストだけで（GUI は自前の折り返しを使う）、
/// 分けるには段の頭をバイトの位置で表す [`ScreenRow`] の形から変える必要がある（1 つのタブが 2 つの段の頭になる）。
/// テストのためだけに作りを変える得がない
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GraphemeWrap {
    /// 1 段の見た目の列数
    pub columns: usize,
    /// タブの幅
    pub tab_width: TabWidth,
}

impl ScreenRows for GraphemeWrap {
    fn rows(&self, _line: usize, text: &str) -> Option<Vec<ScreenRow>> {
        let tab_width = self.tab_width;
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
            typed_command: String::new(),
            arrow_column: None,
        }
    }

    /// テキスト
    #[must_use]
    pub fn text(&self) -> &StringText {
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

    /// Vim の外で Visual モードを捨てる（[`Vim::drop_visual`]。Shell が選択を置くときの代わり。テストが使う）
    #[cfg(test)]
    pub(crate) fn drop_visual(&mut self) {
        self.vim.drop_visual(&self.text);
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
        // 上下の矢印のほかのキーを押したら、保ちたい列を忘れる（最後の行で Vim が受けて動かなかった下の矢印でも
        // 忘れない。Neovim の `curswant` と同じ）
        if !matches!(typed, (Key::Up | Key::Down, Modifier::None)) {
            self.arrow_column = None;
        }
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
            // エディタの上下の矢印（Insert モード）: 1 行上・下の、保ちたい見た目の列（全角は 2 列、タブは字下げの
            // 幅の倍数の列まで）にかかる字の前へ動く。行が短ければ行末。最初の行の上・最後の行の下へは動かない。
            // 保ちたい列は、続けて押す間は最初に押したときの列（短い行で縮んでも、長い行に戻れば元の列）
            Key::Up | Key::Down => {
                let text = VimText::new(&self.text);
                let at = self.selection.start;
                let line = text.line(at);
                let target = if key == Key::Up {
                    line.checked_sub(1)
                } else {
                    Some(line + 1).filter(|&next| next <= text.raw_last_line())
                };
                let tab_width = self.vim.settings.shift_width;
                let column = self
                    .arrow_column
                    .unwrap_or_else(|| text.display_column(at, tab_width));
                let to = target.map_or(at, |target| {
                    text.display_offset(target, DisplayColumn::At(column), tab_width)
                });
                self.move_while_typing(at, to, requests, uses);
                self.arrow_column = Some(column);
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
    /// Vim に知らせる（Insert モードなら `.` の記録を区切り、置換モードなら入力を始め直す）
    fn move_while_typing(
        &mut self,
        from: usize,
        to: usize,
        requests: &mut Vec<VimEffect>,
        uses: &mut Vec<VimUse>,
    ) {
        self.selection = to..to;
        if to != from
            && self.groups.cut(&mut self.history)
            && matches!(self.mode(), ModeKind::Insert | ModeKind::Replace)
        {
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
    /// `Ctrl-C` `Ctrl-[` で閉じ、`Ctrl-U` は全部、`Ctrl-W` は語を消す。ほかのキーの別名の Ctrl と文字は、打つモードと
    /// 同じく読み替える（[`keymap::control_alias`]。`Ctrl-H` は Backspace、`Ctrl-J` `Ctrl-M` は Enter）。ほかの Ctrl の
    /// 文字は受けない（[`Taken::Nobody`]）。当てなかった依頼と使った割り当ては `requests` と `uses` に足す
    fn type_in_command_line(
        &mut self,
        key: Key,
        modifier: Modifier,
        requests: &mut Vec<VimEffect>,
        uses: &mut Vec<VimUse>,
    ) -> Taken {
        let control = modifier == Modifier::Control;
        let (key, control) = match key {
            Key::Char('c' | '[') if control => (Key::Escape, false),
            Key::Char(ch) if control => {
                keymap::control_alias(ch, true).map_or((key, true), |alias| (alias, false))
            }
            key => (key, control),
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
            self.groups.before_effects(
                &mut self.history,
                mode,
                edits,
                cut,
                self.vim.placed_cursors_before_key(),
            );
            self.apply(effects, &mut requests, &mut uses);
            let mode = Some(self.mode());
            self.groups.after_effects(
                &mut self.history,
                mode,
                edits,
                cut,
                self.vim.placed_cursors(),
            );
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
        let cursor = self.selection.start;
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
        // 写しの上で全部のパッチを確かめてから当てる。どれかが合わなければ、1 つも当てない（Shell の
        // `EditRecorder::step` と同じ）
        let mut copy = self.text.clone();
        for patch in replay.patches() {
            if patch.check(&copy).is_err() {
                self.history.clear();
                return;
            }
            copy.replace(patch.old_range(), patch.new_text());
        }
        let mut tracker =
            replay.cursor_tracker(&self.text, self.selection.start, self.vim.empty_last_line());
        let placed = self.vim.placed_cursors().to_vec();
        for patch in replay.patches() {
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
        if let Some(restored) = replay.restored_placed(&placed) {
            self.vim.restore_placed_cursors(restored);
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
                VimEffect::CursorBeforeChange(at) => self
                    .history
                    .set_cursor_before(CursorBefore::at(&self.text, *at)),
                VimEffect::Undo => self.rewind(true, requests, uses),
                VimEffect::Redo => self.rewind(false, requests, uses),
                VimEffect::DropRedo => self.history.drop_redo(),
                // 画面の側の入力欄と同じく、Vim が入れておく入力（Visual モードの `:` の `'<,'>`、`3:` の `.,.+2`）
                // から打ち始める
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
                | VimEffect::WriteCopy { .. }
                | VimEffect::SaveAs { .. }
                | VimEffect::Revert
                | VimEffect::ShowDirectory
                | VimEffect::InsertLines { .. }
                | VimEffect::RunExternal(_)
                | VimEffect::FilterThroughExternal { .. }
                // `:norm` のキーは押さない。呼ぶ側が押し、押し終えたら [`Event::NormalKeysFinished`] を渡す
                // （`Ctrl-O` で打った `:norm` は、それまで Insert モードへ戻らない）
                | VimEffect::RunNormal { .. }
                | VimEffect::RunApp(_) => requests.push(effect.clone()),
            }
        }
    }
}
