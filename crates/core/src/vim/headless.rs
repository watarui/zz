//! 画面のないエディタ: Vim の依頼（[`VimEffect`]）を、自分の持つテキスト・選択・元に戻す履歴に当てる。
//!
//! GUI ではエディタコンポーネントと Shell の解釈器がする仕事を、GPUI を使わずにする。テキスト・選択・元に戻す
//! 履歴は本文の型（[`TextBuffer`]）で持つ。テストの道具（`vim::harness`）は、これをテストの書き方で包んで使う。
//!
//! 元に戻す・やり直すは、Shell と同じ履歴（[`EditHistory`](crate::text::history::EditHistory)）と段のまとまり
//! （[`UndoGroups`]）で当て、カーソルも Shell と同じく [`TextBuffer::undo`] の返す所と
//! [`Vim::cursor_after_rewind`] で置く。編集は当てる直前のカーソル（[`HeadlessEditor::selection()`] の頭）と一緒に
//! 記録する。Vim が [`VimEffect::CursorBeforeChange`] で伝えたカーソルは、開いている段のまとまりに預ける
//! （[`EditHistory::set_cursor_before`](crate::text::history::EditHistory::set_cursor_before)。まとまりの段が覚える）
//!
//! Visual モードの選択は、Vim の位置のまま本文の型に入れる（`anchor` は選び始めた文字、`head` は Vim のカーソルの
//! 文字。矩形選択は行ごとの選択で、主の選択はカーソルの行）。表示の計算は、この選択を
//! [`HeadlessEditor::selection_shape`] の塗り方で描き、カーソルを主の選択の `head` に描く。Vim に渡す選択と、
//! 読む関数（[`HeadlessEditor::selection()`] など）が返す範囲は、エディタの形（カーソルの文字の後ろまで・いつも
//! 前向き・矩形選択は上の行の範囲が先頭）に直したもの

use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation as _;

use super::UndoGroups;
use super::engine::{block_ranges, visual_selection};
use super::keymap;
use super::state::{Visual, VisualKind};
use super::text::{DisplayColumn, VimText};
use super::{
    Event, ModeKind, Reaction, ScreenRows, SelectionHead, Settings, View, Viewport, Vim, VimEffect,
    Wrap,
};
use crate::config::TabWidth;
use crate::key::{Key, KeyInput, Millis, Modifier};
use crate::layout::cells::grapheme_cells;
use crate::layout::view::{CursorShape, SelectionShape};
use crate::layout::wrap::ScreenRow;
use crate::text::history::{CursorBefore, Revision, SavedLines};
use crate::text::{
    Composition, Edit, RopeText, Selection, Selections, StringText, TextBuffer, TextSource as _,
    floor_char_boundary,
};

#[cfg(test)]
mod tests;

/// 画面のないエディタ: Vim の依頼を、自分の持つテキスト・選択・元に戻す履歴に当てる。
/// GUI ではエディタコンポーネントと Shell の解釈器がする仕事。
///
/// 欄は crate の中（Core のテスト）からだけ読み書きする。crate の外は読む口（[`Self::text()`] など）だけを使う
/// （テキストと元に戻す履歴は、本文の型の中にあり、別々に入れ替えられない）
pub struct HeadlessEditor {
    pub(crate) vim: Vim,
    /// テキスト・選択の一覧・元に戻す履歴（Shell と同じ履歴）
    buffer: TextBuffer,
    /// 本文の型の選択が、どの形で入っているか
    form: SelectionForm,
    pub(crate) viewport: Viewport,
    /// 変更の始まりの行（`]c` `[c` の行き先。差分の一覧の代わり）
    pub(crate) changes: Vec<usize>,
    /// 長い行の段（`gj` `gk`）。`None` なら折り返さない（`nowrap`）
    pub(crate) wrap: Option<Box<dyn ScreenRows>>,
    /// 元に戻す段のまとまり（Shell と同じもの）
    groups: UndoGroups,
    /// コマンドライン（`:` `/` `?`）に打っている文字列。画面の側の入力欄の代わり
    typed_command: String,
    /// 打つモードの上下の矢印で保ちたい見た目の列（続けて押す間だけ。ほかのキーで忘れる。GUI のエディタ
    /// コンポーネントと Neovim の `curswant` と同じ）
    arrow_column: Option<usize>,
}

/// 本文の型の選択が、どの形で入っているか（[`HeadlessEditor::form`]）。読む関数は、これを見てエディタの形の範囲に
/// 直す。Vim のモードからは決められない: Vim の外で置いた選択は、Vim に知らせるまで Visual モードの間も範囲の形で、
/// Visual モードから開いた検索のコマンドラインは、Vim の選択のあとに検索の一致を選ぶ
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SelectionForm {
    /// Visual モードで Vim が選んだ形（[`HeadlessEditor::select_visual`]）。`anchor` は選び始めた文字、`head` は Vim の
    /// カーソルの文字。矩形選択は、矩形に届く行ごとの選択（両端は矩形の左右の端の文字）とカーソルの行の選択で、
    /// 主の選択はカーソルの行
    Visual(VisualKind),
    /// 範囲の形: 選んでいるのは `anchor` と `head` の間（カーソル・打つモード・検索の一致・Vim の外で置いた選択）
    Range,
}

/// [`HeadlessEditor::handle`] の結果
pub struct Handled {
    /// Vim の反応そのまま（当てた依頼も入っている）
    pub reaction: Reaction,
    /// 当てなかった依頼（並んだ順。当てる途中で Vim に渡した知らせの分も、その場所に入る）
    pub requests: Vec<VimEffect>,
}

/// [`HeadlessEditor::press`] の結果
pub struct Pressed {
    pub taken: Taken,
    /// 当てなかった依頼（[`Handled::requests`] と同じ）
    pub requests: Vec<VimEffect>,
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
            let width = grapheme_cells(grapheme, column, tab_width);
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
    pub fn new(text: RopeText, cursor: usize, settings: Settings) -> Self {
        Self {
            vim: Vim::new(settings),
            buffer: TextBuffer::new(text, &Selections::cursor(cursor)),
            form: SelectionForm::Range,
            viewport: Viewport::default(),
            changes: Vec::new(),
            wrap: None,
            groups: UndoGroups::default(),
            typed_command: String::new(),
            arrow_column: None,
        }
    }

    /// テキスト
    #[must_use]
    pub fn text(&self) -> &RopeText {
        self.buffer.text()
    }

    /// 本文の型（テキスト・選択の一覧・元に戻す履歴。読むだけ）
    #[must_use]
    pub fn buffer(&self) -> &TextBuffer {
        &self.buffer
    }

    /// 選択（主の選択の範囲。空ならカーソルの位置）。Visual モードで Vim が選んだ選択なら、エディタの形の範囲
    /// （カーソルの文字の後ろまで。行単位なら行末の改行まで。矩形選択なら、矩形に届くいちばん上の行の範囲）
    #[must_use]
    pub fn selection(&self) -> Range<usize> {
        let primary = self.buffer.selections().primary();
        match self.form {
            SelectionForm::Range => primary.range(),
            SelectionForm::Visual(VisualKind::Block) => self
                .block_line_ranges()
                .next()
                .unwrap_or_else(|| primary.range()),
            SelectionForm::Visual(kind) => {
                let visual = Visual {
                    kind,
                    anchor: primary.anchor(),
                    head: primary.head(),
                };
                visual_selection(&VimText::new(self.buffer.text()), visual)
            }
        }
    }

    /// 矩形選択の行ごとの選択（Vim の位置）を、エディタの形の範囲（カーソルの文字の後ろまで。行の改行は入れない）に
    /// したもの。矩形に届かない行（カーソルの行の空の選択）は除く
    fn block_line_ranges(&self) -> impl Iterator<Item = Range<usize>> + '_ {
        let text = VimText::new(self.buffer.text());
        self.buffer
            .selections()
            .as_slice()
            .iter()
            .map(move |selection| {
                let last = selection.end();
                let line_end = text.line_range(text.line(last)).end;
                selection.start()..text.next(last).min(line_end)
            })
            .filter(|range| !range.is_empty())
    }

    /// 選択のどちらの端にカーソルがあるか（Vim に渡す）: Visual モードで Vim が選んだ選択は、エディタの形では前向き
    /// なので終わりの側。ほかは主の選択の向き
    fn head(&self) -> SelectionHead {
        let primary = self.buffer.selections().primary();
        match self.form {
            SelectionForm::Range if primary.head() < primary.anchor() => SelectionHead::Start,
            SelectionForm::Visual(_) | SelectionForm::Range => SelectionHead::End,
        }
    }

    /// 選択の塗り方（Shell が表示の入力を作るときに読む）。Visual モードで Vim が選んだ選択なら、モードの種類で
    /// 決める: 文字単位はカーソルの文字まで、行単位は両端の行の全部、矩形選択は行ごと。Visual モードから開いた
    /// コマンドラインの間も、その選択を同じく塗る。ほか（カーソル・打つモード・検索の一致・Vim の外で置いた選択）は
    /// 範囲だけ
    #[must_use]
    pub fn selection_shape(&self) -> SelectionShape {
        match self.form {
            SelectionForm::Visual(VisualKind::Char) => SelectionShape::Inclusive,
            SelectionForm::Visual(VisualKind::Line) => SelectionShape::Lines,
            SelectionForm::Visual(VisualKind::Block) => SelectionShape::Block,
            SelectionForm::Range => SelectionShape::Exclusive,
        }
    }

    /// カーソルの形（Shell が表示の入力を作るときに読む）: Insert モードは縦線、置換モードは下線、ほか（Normal・
    /// Visual・コマンドライン）はブロック
    #[must_use]
    pub fn cursor_shape(&self) -> CursorShape {
        match self.mode() {
            ModeKind::Insert => CursorShape::Bar,
            ModeKind::Replace => CursorShape::Underline,
            ModeKind::Normal
            | ModeKind::Visual
            | ModeKind::VisualLine
            | ModeKind::VisualBlock
            | ModeKind::CommandLine => CursorShape::Block,
        }
    }

    /// Vim の状態機械（モード・打ちかけのキー・キーガイド・検索の強調などは、Vim の口で読む）
    #[must_use]
    pub fn vim(&self) -> &Vim {
        &self.vim
    }

    /// Vim の外で Visual モードを捨てる（[`Vim::drop_visual`]。Shell が選択を置くときの代わり。テストが使う）
    #[cfg(test)]
    pub(crate) fn drop_visual(&mut self) {
        self.vim.drop_visual(self.buffer.text());
        self.settle_form();
    }

    /// テストが、Vim の外でテキストを入れ替える（履歴に残さない。選択はテキストの中に丸める）
    #[cfg(test)]
    pub(crate) fn set_text(&mut self, text: &str) {
        self.buffer.set_text_unrecorded(text);
    }

    /// テストが、Vim の外で選択を置く（Shell がマウスで選んだ代わり。カーソルは終わりの側）
    #[cfg(test)]
    pub(crate) fn set_selection(&mut self, range: Range<usize>) {
        self.set_selection_with_head(range, SelectionHead::End);
    }

    /// テストが、Vim の外で選択を置く（カーソルは `head` の側）
    #[cfg(test)]
    pub(crate) fn set_selection_with_head(&mut self, range: Range<usize>, head: SelectionHead) {
        let selection = match head {
            SelectionHead::End => Selection::new(range.start, range.end),
            SelectionHead::Start => Selection::new(range.end, range.start),
        };
        self.place(&Selections::single(selection));
    }

    /// 選択の一覧の範囲（上の行から）。Visual モードで Vim が選んだ選択なら、エディタの形の範囲（[`Self::selection()`]
    /// と同じ）。矩形選択なら、矩形に届く行ごとの範囲で、どの行も届かなければカーソルの所
    #[must_use]
    pub fn block_selections(&self) -> Vec<Range<usize>> {
        let selections = self.buffer.selections();
        match self.form {
            SelectionForm::Range => selections
                .as_slice()
                .iter()
                .copied()
                .map(Selection::range)
                .collect(),
            SelectionForm::Visual(VisualKind::Block) => {
                let ranges: Vec<Range<usize>> = self.block_line_ranges().collect();
                if ranges.is_empty() {
                    vec![selections.primary().range()]
                } else {
                    ranges
                }
            }
            SelectionForm::Visual(_) => vec![self.selection()],
        }
    }

    /// 元に戻せる段の数
    #[must_use]
    pub fn undo_steps(&self) -> usize {
        self.buffer.history().undo_steps()
    }

    /// やり直せる段の数
    #[must_use]
    pub fn redo_steps(&self) -> usize {
        self.buffer.history().redo_steps()
    }

    #[must_use]
    pub fn mode(&self) -> ModeKind {
        self.vim.mode()
    }

    #[must_use]
    pub fn selected_text(&self) -> String {
        self.text().slice(self.selection())
    }

    /// 描くカーソル: Visual モードなら選択の動く側の端の文字（Vim が選んだ選択なら主の選択の `head`。Vim の外で
    /// 置いた選択を Vim がまだ受け入れていなければ、Vim のカーソルを文字の境界に丸めた所）、ほかは選択の頭。GUI が
    /// 描く所と同じ決め（マウスで選んでいる途中の分はない）。ステータスバーの行と列、上下に余白を空けて見せる所も
    /// ここを読む
    #[must_use]
    pub fn shown_cursor(&self) -> usize {
        match (self.form, self.vim.visual_head()) {
            (SelectionForm::Visual(_), Some(_)) => self.buffer.selections().primary().head(),
            (SelectionForm::Range, Some(head)) => floor_char_boundary(self.text(), head),
            (_, None) => self.selection().start,
        }
    }

    /// テキストの版（保存したときの版と比べて、保存していない変更があるかを決める）
    #[must_use]
    pub fn revision(&self) -> Revision {
        self.buffer.revision()
    }

    /// 設定を替える（設定ファイルを読み直したとき・`:set` のあと）
    pub fn set_settings(&mut self, settings: Settings) {
        self.vim.set_settings(settings);
    }

    /// 次の編集を、元に戻す新しい段にして（保存の前と後の打鍵を 1 段にまとめない）、今の版を返す。保存するときに
    /// 書く前と、終わりの改行を足したあとに呼び、返った版を保存した版として覚える。打つモードの途中なら、入ってから
    /// 抜けるまでの段はつないだまま（GUI の保存と同じ）
    pub fn seal(&mut self) -> Revision {
        self.buffer.seal();
        self.buffer.revision()
    }

    /// 保存で書いたテキストにそろえて、終わりに改行を足す（足すかは呼ぶ側が決める）。編集として履歴に記録し、
    /// 選択は動かさない（打っている途中なら、打っている段に入る）。終わりの空の行を行として覚えていたら、Vim は
    /// 忘れる（足した改行が、その行の終わりの印になる）
    pub fn append_final_newline(&mut self) {
        let (kept, form) = (self.buffer.selections().clone(), self.form);
        // 履歴が覚える変える前のカーソルは、エディタの形の選択の頭
        self.settle_form();
        let (selections, end) = (self.buffer.selections().clone(), self.text().len());
        // 終わりの位置への挿入なので、当たらないことはない（当たらなければ何も変えない）
        let _ = self
            .buffer
            .edit(vec![Edit::new(end..end, "\n")], &selections);
        // 選択は終わりより前なので、動かない
        self.buffer.select(&kept);
        self.form = form;
        self.vim.final_newline_added();
    }

    /// IME の変換中の文字を受けるか: 文字を打てるモード（Insert・置換モード）の間だけ。Shell は、受けるときだけ
    /// IME の受け口を登録する
    #[must_use]
    pub fn accepts_composition(&self) -> bool {
        self.mode().types_text()
    }

    /// IME の変換中の文字（変換していなければ `None`）
    #[must_use]
    pub fn composition(&self) -> Option<&Composition> {
        self.buffer.composition()
    }

    /// IME の変換中の文字を `text` に入れ替える（変換していなければ、選択ごとに始める）。テキストには入れるが、Vim
    /// にも履歴にも伝えない。置換モードでも上書きせずに挿入として見せ、確定したときに上書きする。受けないモード
    /// （[`Self::accepts_composition`]）では何もしない
    pub fn compose(&mut self, text: &str) {
        if self.accepts_composition() {
            self.buffer.compose(text);
        }
    }

    /// IME の変換中の文字を `text` で確定する: 変換の前のテキストと選択に戻してから、`text` の文字を時刻 `at` に
    /// 1 つずつ打ったことにする（[`Self::press`]）。Vim から見て打った文字なので、`.` の繰り返しに入り、置換モード
    /// では上書きし、元に戻す段は打つモードの 1 回分に入る。打つ途中で打つモードを抜けたら（`jk` などの脱出
    /// シーケンス）、残りの文字は打たない。受けないモードでは何もしない。返すのは、当てなかった依頼
    pub fn commit(&mut self, text: &str, at: Millis) -> Vec<VimEffect> {
        let mut requests = Vec::new();
        if !self.accepts_composition() {
            return requests;
        }
        self.buffer.cancel_composition();
        for ch in text.chars() {
            if !self.accepts_composition() {
                break;
            }
            let pressed = self.press(KeyInput::plain(Key::Char(ch), at));
            requests.extend(pressed.requests);
        }
        requests
    }

    /// IME の変換を取り消す: 変換の前のテキストと選択に戻す。Vim にも履歴にも何も残らない。変換していなければ
    /// 何もしない
    pub fn cancel_composition(&mut self) {
        self.buffer.cancel_composition();
    }

    /// 変換中なら、今の変換中の文字で確定する（[`Self::commit`]。打った文字として Vim に伝わる）。返すのは、
    /// 当てなかった依頼
    fn finish_composition(&mut self, at: Millis) -> Vec<VimEffect> {
        match self.buffer.composition() {
            Some(composition) => {
                let text = composition.text().to_string();
                self.commit(&text, at)
            }
            None => Vec::new(),
        }
    }

    /// キーを押す。コマンドラインの間は入力欄へ、ほかは Vim へ。Vim が受けなかった文字・矢印・Home・End・Enter・
    /// Backspace・Delete は、エディタの打鍵として当てる。IME の変換中なら、今の変換中の文字で先に確定する
    pub fn press(&mut self, input: KeyInput) -> Pressed {
        let mut requests = self.finish_composition(input.at);
        let pressed = self.press_key(input);
        requests.extend(pressed.requests);
        Pressed {
            taken: pressed.taken,
            requests,
        }
    }

    /// [`Self::press`] の中身（変換中でないこと）
    fn press_key(&mut self, input: KeyInput) -> Pressed {
        let KeyInput { key, modifier, .. } = input;
        if self.mode() == ModeKind::CommandLine {
            let mut requests = Vec::new();
            let taken = self.type_in_command_line(key, modifier, &mut requests);
            return Pressed { taken, requests };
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
        } = self.handle(Event::Key(input));
        let taken = match reaction {
            Reaction::Handled(_) => Taken::Vim,
            Reaction::PassThrough => self.type_in_editor(typed.0, typed.1, &mut requests),
        };
        // 上下の矢印のほかのキーを押したら、保ちたい列を忘れる（最後の行で Vim が受けて動かなかった下の矢印でも
        // 忘れない。Neovim の `curswant` と同じ）
        if !matches!(typed, (Key::Up | Key::Down, Modifier::None)) {
            self.arrow_column = None;
        }
        Pressed { taken, requests }
    }

    /// Vim が受けなかったキーを、エディタの打鍵として当てる。Vim の状態機械を通さない打鍵は、ここにまとめる。
    /// 当てたら [`Taken::Editor`]、当てるものがなければ [`Taken::Nobody`]。当てる途中で Vim に知らせた分の依頼は
    /// `requests` に足す
    fn type_in_editor(
        &mut self,
        key: Key,
        modifier: Modifier,
        requests: &mut Vec<VimEffect>,
    ) -> Taken {
        if modifier != Modifier::None {
            return Taken::Nobody;
        }
        // Vim はどのモードでも Delete・Home・End を受けない。打つモードの間だけ、エディタの打鍵として当てる
        if matches!(key, Key::Delete | Key::Home | Key::End) && !self.mode().types_text() {
            return Taken::Nobody;
        }
        match key {
            // エディタが文字を入力したことにする。選択ごとに入れる（IME で確定した文字も、変換を始めた選択ごとに
            // 入る）
            Key::Char(ch) => {
                let typed = ch.to_string();
                // 選択はどれもテキストの中の文字の境界にあるので、外れることはない（外れたら何も変えない）
                let _ = self
                    .buffer
                    .edit_each(|_, selection| Edit::new(selection.range(), typed.as_str()));
            }
            // エディタの左右の矢印（Insert モード）: 1 文字ずつ動く（行もまたぐ）
            Key::Left | Key::Right => {
                let text = VimText::new(self.buffer.text());
                let at = self.selection().start;
                let to = if key == Key::Left {
                    text.previous(at)
                } else {
                    text.next(at).min(text.len())
                };
                self.move_while_typing(at, to, requests);
            }
            // エディタの上下の矢印（Insert モード）: 1 行上・下の、保ちたい見た目の列（全角は 2 列、タブは字下げの
            // 幅の倍数の列まで）にかかる字の前へ動く。行が短ければ行末。最初の行の上・最後の行の下へは動かない。
            // 保ちたい列は、続けて押す間は最初に押したときの列（短い行で縮んでも、長い行に戻れば元の列）
            Key::Up | Key::Down => {
                let text = VimText::new(self.buffer.text());
                let at = self.selection().start;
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
                self.move_while_typing(at, to, requests);
                self.arrow_column = Some(column);
            }
            // エディタの Home・End: 行頭（字下げの前）・行末へ動く。動いたら矢印と同じく段を切る
            Key::Home | Key::End => {
                let text = VimText::new(self.buffer.text());
                let at = self.selection().start;
                let line = text.line_range(text.line(at));
                let to = if key == Key::Home {
                    line.start
                } else {
                    line.end
                };
                self.move_while_typing(at, to, requests);
            }
            Key::Enter => self.enter(),
            // エディタの Backspace・Delete: 選択があれば消し、なければカーソルの前・後ろの 1 文字を消す（行頭・行末
            // なら行をつなぐ）。段は切らない
            Key::Backspace | Key::Delete => {
                let at = self.selection();
                let text = VimText::new(self.buffer.text());
                let erased = match key {
                    _ if !at.is_empty() => at,
                    Key::Backspace => text.previous(at.start)..at.end,
                    _ => at.start..text.next(at.end).min(text.len()),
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
    fn move_while_typing(&mut self, from: usize, to: usize, requests: &mut Vec<VimEffect>) {
        self.set_cursor(to);
        if to != from
            && self.groups.cut(self.buffer.history_mut())
            && matches!(self.mode(), ModeKind::Insert | ModeKind::Replace)
        {
            let moved = self.handle(Event::InsertCursorMoved { from });
            requests.extend(moved.requests);
        }
    }

    /// エディタの Enter の代わり: 改行して、カーソルの行の字下げを次の行にも入れる
    fn enter(&mut self) {
        let text = VimText::new(self.buffer.text());
        let at = self.selection();
        let indent = text.indentation(text.line(at.start));
        self.replace(at, &format!("\n{indent}"));
    }

    /// コマンドラインのモードで押したキー: 画面の側の入力欄と同じく、文字はためて打つたびに知らせ、
    /// Enter で送り、Esc（と空での Backspace）で閉じる。Ctrl の付いた文字は入れず、Neovim の `:` の行と同じく
    /// `Ctrl-C` `Ctrl-[` で閉じ、`Ctrl-U` は全部、`Ctrl-W` は語を消す。ほかのキーの別名の Ctrl と文字は、打つモードと
    /// 同じく読み替える（[`keymap::control_alias`]。`Ctrl-H` は Backspace、`Ctrl-J` `Ctrl-M` は Enter）。ほかの Ctrl の
    /// 文字は受けない（[`Taken::Nobody`]）。当てなかった依頼は `requests` に足す
    fn type_in_command_line(
        &mut self,
        key: Key,
        modifier: Modifier,
        requests: &mut Vec<VimEffect>,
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
        Taken::CommandLine
    }

    /// Vim に `event` を渡し、返った依頼を当てる（Shell と同じく、テキストを変える依頼の全部と、打つモードの間を
    /// 元に戻す 1 段にまとめる）。IME の変換中なら、今の変換中の文字で先に確定する
    pub fn handle(&mut self, event: Event<'_>) -> Handled {
        // IME の変換中なら、今の変換中の文字で先に確定する（打った文字として）。キーでなければ時刻が分からないので、
        // 時刻 0 に打ったことにする（続けて打つキーと、脱出シーケンスにならない）
        let at = match &event {
            Event::Key(input) => input.at,
            _ => Millis::default(),
        };
        let mut requests = self.finish_composition(at);
        let view = View {
            text: self.buffer.text(),
            selection: self.selection(),
            head: self.head(),
            viewport: self.viewport.clone(),
            changes: &self.changes,
            wrap: self.wrap.as_deref().map_or(Wrap::Off, Wrap::On),
            history: Some(self.buffer.history()),
        };
        let reaction = self.vim.handle(event, &view);
        if let Reaction::Handled(effects) = &reaction {
            let edits = effects.iter().any(VimEffect::edits_text);
            let mode = Some(self.mode());
            let cut = self.vim.step_cut();
            self.groups
                .before_effects(self.buffer.history_mut(), mode, edits, cut);
            self.apply(effects, &mut requests);
            let mode = Some(self.mode());
            self.groups
                .after_effects(self.buffer.history_mut(), mode, edits, cut);
        }
        // Visual モードなら、Vim の選択を Vim の位置のまま本文の型に入れ直す（Vim の外で置いた選択を Vim が
        // 受け入れて、選択の依頼を返さなかったときも）。Visual の選択が画面から消えたのに、選択の依頼がなくて
        // Vim の位置のまま残っていれば、エディタの形に直す
        match self.vim.mode.visual() {
            Some(visual) => self.select_visual(visual),
            None if !self.vim.mode.shows_visual_selection() => self.settle_form(),
            None => {}
        }
        Handled { reaction, requests }
    }

    /// Visual モードの選択 `visual` を、Vim の位置のまま本文の型に入れる（[`SelectionForm::Visual`]）: 文字単位・
    /// 行単位は、選び始めた文字から Vim のカーソルの文字までの選択 1 つ。矩形選択は、矩形に届く行ごとの選択で、
    /// 両端は矩形の左右の端の文字、カーソルの側の端が `head`。カーソルの行は、矩形に届かなくても（空の行・短い行）
    /// カーソルの所に選択を置き、主の選択にする
    fn select_visual(&mut self, visual: Visual) {
        let selections = match visual.kind {
            VisualKind::Char | VisualKind::Line => {
                Selections::single(Selection::new(visual.anchor, visual.head))
            }
            VisualKind::Block => {
                let text = VimText::new(self.buffer.text());
                let desired = self.vim.memory.desired_column;
                // カーソルが矩形の左端の側にある（右端が行末まで（`$`）なら、右端の側）
                let on_left = desired != Some(DisplayColumn::End)
                    && text.column(visual.head) < text.column(visual.anchor);
                let first = text.line(visual.lower());
                let cursor_line = text.line(visual.head);
                let mut primary = 0;
                let mut all = Vec::new();
                for (line, range) in (first..).zip(block_ranges(&text, visual, desired)) {
                    if line != cursor_line && range.is_empty() {
                        continue;
                    }
                    let (left, right) = (range.start, text.previous(range.end).max(range.start));
                    let selection = match (line == cursor_line, on_left) {
                        (true, _) if range.is_empty() => Selection::cursor(visual.head),
                        (true, true) => Selection::new(right, visual.head),
                        (true, false) => Selection::new(left, visual.head),
                        (false, true) => Selection::new(right, left),
                        (false, false) => Selection::new(left, right),
                    };
                    if line == cursor_line {
                        primary = all.len();
                    }
                    all.push(selection);
                }
                Selections::new(all, primary).unwrap_or_else(|| Selections::cursor(visual.head))
            }
        };
        self.buffer.select(&selections);
        self.form = SelectionForm::Visual(visual.kind);
    }

    /// `range` を `text` に置き換え、カーソルを置き換えた後ろへ。置き換える前のカーソルと一緒に履歴に記録する
    /// （Shell と同じく、頼んだ置き換えのパッチ:
    /// [`TextPatch::replacing`](crate::text::history::TextPatch::replacing)。段は変わった行だけを保存する）
    fn replace(&mut self, range: Range<usize>, text: &str) {
        self.replace_saving(range, text, SavedLines::Changed);
    }

    /// [`Self::replace`] と同じだが、元に戻す段が保存する行を `saved` にする
    fn replace_saving(&mut self, range: Range<usize>, text: &str, saved: SavedLines) {
        self.write(range, text, saved);
    }

    /// `range` を `text` に置き換えて記録し、カーソルを置き換えた後ろへ置く（Vim が頼んだ置き換えは、Vim が自分で
    /// 追うので、これだけを当てる）。範囲がテキストの外・文字の途中で記録できない置き換えは当てない（履歴に残らない
    /// 編集を作らない）
    fn write(&mut self, range: Range<usize>, text: &str, saved: SavedLines) {
        self.settle_form();
        let end = Selections::cursor(range.start + text.len());
        let edit = Edit {
            range,
            text: text.to_string(),
            saved,
        };
        // 当たらない置き換えは、テキストも選択も履歴も変えない
        let _ = self.buffer.edit(vec![edit], &end);
    }

    /// 選択をカーソル 1 つにして `at` に置く
    fn set_cursor(&mut self, at: usize) {
        self.place(&Selections::cursor(at));
    }

    /// Vim の位置の選択を、エディタの形の範囲の選択に置き直す（[`Self::block_selections`] の範囲。主の選択は先頭の
    /// 範囲）。編集の前に呼ぶ: 履歴は、編集の前の主の選択の頭を、変える前のカーソルとして覚える
    fn settle_form(&mut self) {
        if self.form != SelectionForm::Range {
            let ranges = self.block_selections();
            self.select_ranges(&ranges);
        }
    }

    /// 範囲の形の選択を置く（[`SelectionForm::Range`]）
    fn place(&mut self, selections: &Selections) {
        self.buffer.select(selections);
        self.form = SelectionForm::Range;
    }

    /// 選択の一覧を、範囲の列（どれもカーソルは終わりの側）にする。最初の範囲を主の選択にする（矩形選択は、
    /// エディタと同じく先頭の範囲が選択範囲として返ってくる）。範囲がなければ変えない。Visual モードなら、
    /// [`Self::handle`] がこのあと Vim の位置の選択に入れ直す
    pub(crate) fn select_ranges(&mut self, ranges: &[Range<usize>]) {
        let all = ranges
            .iter()
            .map(|range| Selection::new(range.start, range.end))
            .collect();
        if let Some(selections) = Selections::new(all, 0) {
            self.place(&selections);
        }
    }

    /// 元に戻す（`undo` が false ならやり直す）。Shell と同じく、パッチを当てながら置く所を追い、Vim が決めた所へ
    /// カーソルを置いて、打つモードでなければ Vim に知らせる（Normal モードの位置に直す。知らせて当てなかった依頼は
    /// `requests` に足す）
    fn rewind(&mut self, undo: bool, requests: &mut Vec<VimEffect>) {
        // 戻す段がないか、段のパッチがテキストと合わなければ（履歴を捨てて。Shell の `EditRecorder::step` と同じ）
        // 何も変えない
        let empty_last_line = self.vim.empty_last_line();
        let landing = if undo {
            self.buffer.undo(empty_last_line)
        } else {
            self.buffer.redo(empty_last_line)
        };
        let Some(landing) = landing else {
            return;
        };
        let at = self.vim.cursor_after_rewind(self.buffer.text(), landing);
        self.set_cursor(at);
        if !self.mode().types_text() {
            let handled = self.handle(Event::SelectionChanged);
            requests.extend(handled.requests);
        }
    }

    /// 依頼を並んだ順に当てる。当てない依頼は `requests` に足す（依頼を足したら、ここで当てるか返すかを決めるまで
    /// コンパイルが通らないよう、すべての依頼を並べる）
    fn apply(&mut self, effects: &[VimEffect], requests: &mut Vec<VimEffect>) {
        for effect in effects {
            match effect {
                VimEffect::MoveCursor(offset) => self.set_cursor(*offset),
                VimEffect::Select(range) => self.select_ranges(std::slice::from_ref(range)),
                VimEffect::SelectBlock(ranges) => self.select_ranges(ranges),
                VimEffect::Replace { range, text, saved } => {
                    self.write(range.clone(), text, *saved);
                }
                // エディタの Backspace と同じく、カーソルの前の 1 文字を消す（画面のないエディタのカーソルは 1 つ）
                VimEffect::EraseTypedEscape => {
                    let cursor = self.selection().start;
                    let previous = VimText::new(self.buffer.text()).previous(cursor);
                    self.replace(previous..cursor, "");
                    let target = super::cursor_leaving_insert(self.buffer.text(), previous);
                    self.set_cursor(target);
                }
                // カーソルは 1 つなので、エディタの Tab / Backspace のあと直す分まで当てたものになる
                VimEffect::InsertTab { spaces } => {
                    let at = self.selection();
                    self.replace(at, &" ".repeat(*spaces));
                }
                VimEffect::IndentBackspace { start, fill } => {
                    let cursor = self.selection().start;
                    self.replace(*start..cursor, &" ".repeat(*fill));
                }
                // エディタの Enter のあと、改行した行の字下げを消す（カーソルは新しい行のまま）
                VimEffect::BreakLine { strip } => {
                    self.enter();
                    let cursor = self.selection().start;
                    self.replace(strip.clone(), "");
                    self.set_cursor(cursor.saturating_sub(strip.len()));
                }
                VimEffect::CursorBeforeChange(at) => {
                    let cursor = CursorBefore::at(self.buffer.text(), *at);
                    self.buffer.history_mut().set_cursor_before(cursor);
                }
                VimEffect::Undo => self.rewind(true, requests),
                VimEffect::Redo => self.rewind(false, requests),
                VimEffect::DropRedo => self.buffer.history_mut().drop_redo(),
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
