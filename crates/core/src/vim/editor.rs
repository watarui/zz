//! 画面のないエディタ: Vim の依頼（[`VimEffect`]）を、自分の持つテキスト・選択・元に戻す履歴に当てる。
//!
//! GPUI を使わずにする。Shell のテキストのタブはこれを持ち、当てなかった依頼（保存・外部コマンドなど）だけを自分で
//! 実行し、描くのは Shell の本文の画面がする。テキスト・選択・元に戻す履歴は本文の型（[`TextBuffer`]）で持つ。
//! テストの道具（`vim::harness`）は、これをテストの書き方で包んで使う。
//!
//! 元に戻す・やり直すは、履歴（[`EditHistory`](crate::text::history::EditHistory)）と段のまとまり
//! （[`UndoGroups`]）で当て、カーソルは [`TextBuffer::undo`] の返す所と [`Vim::cursor_after_rewind`] で置く。
//! 編集は当てる直前のカーソル（[`Editor::selection()`] の頭）と一緒に記録する。Vim が
//! [`VimEffect::CursorBeforeChange`] で伝えたカーソルは、開いている段のまとまりに預ける
//! （[`EditHistory::set_cursor_before`](crate::text::history::EditHistory::set_cursor_before)。まとまりの段が覚える）
//!
//! Visual モードの選択は、Vim の位置のまま本文の型に入れる（`anchor` は選び始めた文字、`head` は Vim のカーソルの
//! 文字。矩形選択は行ごとの選択で、主の選択はカーソルの行）。表示の計算は、この選択を
//! [`Editor::selection_shape`] の塗り方で描き、カーソルを主の選択の `head` に描く。Vim に渡す選択と、
//! 読む関数（[`Editor::selection()`] など）が返す範囲は、エディタの形（カーソルの文字の後ろまで・いつも
//! 前向き・矩形選択は上の行の範囲が先頭）に直したもの
//!
//! `:norm` のキーも、ここで押す（[`normal`]）。外から届く行（`:r` の中身・`:{範囲}!` の出力）は、Shell が読んで・
//! 動かして、届いたものをここで当てる（[`incoming`]）

use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation as _;

use super::UndoGroups;
use super::engine::{Erase, block_ranges, erased, visual_selection};
use super::keymap;
use super::state::{Mode, Visual, VisualKind};
use super::text::{DisplayColumn, VimText};
use super::{
    CommandLineKind, Event, ModeKind, Reaction, SelectionHead, Settings, View, Vim, VimEffect,
    VimSearchReading,
};
use crate::config::{KeyStyle, TabWidth};
use crate::encoding::LineEnding;
use crate::key::{Key, KeyInput, Millis, Modifier};
use crate::layout::cells::grapheme_cells;
use crate::layout::screen::{ScreenRows, Viewport, Wrap};
use crate::layout::soft_wrap::ScreenRow;
use crate::layout::view::{CursorShape, SelectionShape};
use crate::text::history::{CursorBefore, Revision, SavedLines};
use crate::text::{
    Composition, Edit, RopeText, Selection, Selections, StringText, TextBuffer, TextChanges,
    TextSource as _, floor_char_boundary,
};
use crate::transform::typing::after_line_break_at_cursors;

mod editing_keys;
mod incoming;
mod list_keys;
mod normal;

pub use editing_keys::{EditingKey, EditingMotion, Erasure, Held, Os};
pub use incoming::{IncomingLines, Received};

#[cfg(test)]
mod editing_keys_tests;
#[cfg(test)]
mod find_bar_tests;
#[cfg(test)]
mod incoming_tests;
#[cfg(test)]
mod list_keys_tests;
#[cfg(test)]
mod normal_tests;
#[cfg(test)]
mod outside_command_line_tests;
#[cfg(test)]
mod outside_tests;
#[cfg(test)]
mod tests;

/// 画面のないエディタ: Vim の依頼を、自分の持つテキスト・選択・元に戻す履歴に当てる。
/// Shell のテキストのタブも、これを持って使う。
///
/// 欄は crate の中（Core のテスト）からだけ読み書きする。crate の外は読む口（[`Self::text()`] など）だけを使う
/// （テキストと元に戻す履歴は、本文の型の中にあり、別々に入れ替えられない）
pub struct Editor {
    pub(crate) vim: Vim,
    /// テキスト・選択の一覧・元に戻す履歴
    buffer: TextBuffer,
    /// 本文の型の選択が、どの形で入っているか
    form: SelectionForm,
    pub(crate) viewport: Viewport,
    /// 変更の始まりの行（`]c` `[c` の行き先。差分の一覧の代わり）
    pub(crate) changes: Vec<usize>,
    /// 長い行の段（`gj` `gk`）。`None` なら折り返さない（`nowrap`）
    pub(crate) wrap: Option<Box<dyn ScreenRows>>,
    /// 元に戻す段のまとまり
    groups: UndoGroups,
    /// コマンドライン（`:` `/` `?`）に打っている文字列。画面の側の入力欄の代わり
    typed_command: String,
    /// 打つモードの上下の矢印で保ちたい見た目の列（続けて押す間だけ。ほかのキーで忘れる。Neovim の `curswant` と
    /// 同じ）
    arrow_column: Option<usize>,
    /// キーを Vim に通すか（[`KeyStyle::Plain`] なら、キーは全部エディタの打鍵として当てる）
    keys: KeyStyle,
    /// テキストを変える操作を通すか（読み取り専用のテキストでは止める）
    editing: Editing,
    /// Vim に Event を渡すたびに呼ぶ口（呼ぶ側がログの Event → Effect の行を書く。[`Self::on_vim_handled`]）
    on_vim: fn(&VimHandled<'_>),
}

/// Vim に渡した Event 1 つと、その反応（[`Editor::on_vim_handled`] の口に渡す）。キーで渡したものも、Vim の外の
/// 知らせ（選択が変わった・クリップボードを読んだなど）も、`:norm` が押したキーも、渡すたびに 1 つ。テキストを変える
/// 操作を止めて Vim を操作の前に戻すときも、戻す前に渡す
pub struct VimHandled<'a> {
    pub event: Event<'a>,
    /// 渡す前のモード
    pub before: ModeKind,
    /// 渡したあとのモード
    pub after: ModeKind,
    /// 渡す前に開いていたコマンドラインの種類（`:` の確定と `/` `?` の確定を分ける。開いていなければ `None`）
    pub command_line: Option<CommandLineKind>,
    /// Vim の反応そのまま（当てた依頼も入っている）
    pub reaction: &'a Reaction,
    /// 走った Ex コマンドの一覧の行の名前（[`Vim::ran_ex`]。依頼を当てる前に読む）
    pub ran_ex: Option<&'static str>,
}

/// テキストを変える操作を通すか（[`Editor::set_editing`]）。止めるのは、テキストを変える操作と、文字を
/// 打つモード（Insert・置換）に入る操作。カーソルの移動・選択・写すことは通す
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Editing {
    /// 通す
    Allowed,
    /// 止める（読み取り専用のテキスト）
    Blocked,
}

/// テキストを変える操作を止めた（[`Editing::Blocked`]。何も変えていない）
struct Blocked;

/// [`Editor::dispatch`] で Vim に渡して、依頼を当てた結果
struct Dispatched {
    handled: Handled,
    /// Vim がイベントを失敗にしたか（[`Vim::failed`]。依頼を当てる間に Vim に渡す知らせで変わるので、当てる前に
    /// 読む）。`:norm` は、キーが失敗したら、その行の残りのキーを押さない
    failed: bool,
    /// 当てた `:norm` が押したキーを止めたか
    normal: NormalKeys,
}

/// `:norm` が押したキーを、テキストを変える操作として止めたか（[`Editing::Blocked`]）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NormalKeys {
    /// 止めなかった（`:norm` を当てなかったときも）
    Pressed,
    /// どれかを止めた。`:norm` を走らせたキーを [`Taken::Blocked`] にして、呼ぶ側に止めたと知らせてもらう
    Blocked,
}

/// Insert モードで押した、カーソルの前か後ろを消すキー
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Erasing {
    /// Backspace: 前の 1 文字
    Backward,
    /// Delete: 後ろの 1 文字
    Forward,
    /// `Ctrl-W`（前の 1 語）・`Ctrl-U`（行頭か字下げの終わりまで）。`typed` は、押したときに主のカーソルの前に、
    /// その行でこの入力に打った長さ（バイト。入力の始まりがその行のカーソルより前になければ `None`）。どのカーソルも
    /// 同じ文字列を打っているので、どのカーソルでも、その長さだけ前を入力の始まりとして 1 度止まる
    Back { erase: Erase, typed: Option<usize> },
}

impl Erasing {
    /// Insert モードで押したキー `input` が消すキーなら、その消し方（`Ctrl-H` は Backspace の別名）。`typed` は
    /// [`Self::Back`] の `typed`
    fn of(input: &KeyInput, typed: Option<usize>) -> Option<Self> {
        let key = match (input.key, input.modifier) {
            (key, Modifier::None) => key,
            (Key::Char('w'), Modifier::Control) => {
                let erase = Erase::Word;
                return Some(Self::Back { erase, typed });
            }
            (Key::Char('u'), Modifier::Control) => {
                let erase = Erase::Line;
                return Some(Self::Back { erase, typed });
            }
            (Key::Char(ch), Modifier::Control) => keymap::control_alias(ch, true)?,
            _ => return None,
        };
        match key {
            Key::Backspace => Some(Self::Backward),
            Key::Delete => Some(Self::Forward),
            _ => None,
        }
    }

    /// 選択 `selection` で押したときに消す範囲。1 文字を消すキーは、選択があれば選択、なければカーソルの前・後ろの
    /// 1 文字（行頭・行末なら行をつなぐ）。`Ctrl-W` `Ctrl-U` は、Vim が主のカーソルで消すのと同じ決まり（[`erased`]）
    /// で、選択があるときと消すものがないときは何も消さない（空の範囲）
    fn range(self, text: &RopeText, selection: Selection) -> Range<usize> {
        let text = VimText::new(text);
        let at = selection.range();
        match self {
            Self::Back { .. } if !at.is_empty() => at.start..at.start,
            Self::Back { erase, typed } => {
                let start = typed.and_then(|typed| at.start.checked_sub(typed));
                erased(&text, at.start, start, erase).unwrap_or(at.start..at.start)
            }
            _ if !at.is_empty() => at,
            Self::Backward => text.previous(at.start)..at.end,
            Self::Forward => at.start..text.next(at.end).min(text.len()),
        }
    }
}

/// 本文の型の選択が、どの形で入っているか（[`Editor::form`]）。読む関数は、これを見てエディタの形の範囲に
/// 直す。Vim のモードからは決められない: Vim の外で置いた選択は、Vim に知らせるまで Visual モードの間も範囲の形で、
/// Visual モードから開いた検索のコマンドラインは、Vim の選択のあとに検索の一致を選ぶ
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SelectionForm {
    /// Visual モードで Vim が選んだ形（[`Editor::select_visual`]）。`anchor` は選び始めた文字、`head` は Vim の
    /// カーソルの文字。矩形選択は、矩形に届く行ごとの選択（両端は矩形の左右の端の文字）とカーソルの行の選択で、
    /// 主の選択はカーソルの行
    Visual(VisualKind),
    /// 範囲の形: 選んでいるのは `anchor` と `head` の間（カーソル・打つモード・検索の一致・Vim の外で置いた選択）
    Range,
}

/// [`Editor::handle`] の結果
pub struct Handled {
    /// Vim の反応そのまま（当てた依頼も入っている）
    pub reaction: Reaction,
    /// 当てなかった依頼（並んだ順。当てる途中で Vim に渡した知らせの分も、その場所に入る）
    pub requests: Vec<VimEffect>,
}

/// [`Editor::press`] の結果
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
    /// Vim は受けず、エディタの打鍵として当てた（文字・矢印・Home・End・Enter・Backspace・Delete・編集のキー・
    /// Vim を切っているときのリストの項目の続き）
    Editor,
    /// コマンドラインの入力欄が受けた
    CommandLine,
    /// だれも受けなかった（何も変えていない）
    Nobody,
    /// テキストを変える操作なので止めた（[`Editing::Blocked`]。何も変えておらず、Vim も操作の前に戻した。呼ぶ側は
    /// 止めたことを知らせる）。`:norm` が押したキーを止めたときは、`:norm` を走らせたキー（確定の Enter・`@:` など）も
    /// これを返す（止めたキーより前に押したキーの分は、当てたまま）
    Blocked,
}

/// 変更箇所の印の変更を戻したあとのカーソル（[`Editor::restore`]）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RestoredCursor {
    /// 戻した行の頭（パレットの「この変更を戻す」。カーソルの行の印を戻す）
    LineStart,
    /// 今の文字の上に残す。置き換えた所の中にあれば、戻した行の頭（印の右クリックのメニュー。押した印を戻す）
    Kept,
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

/// Vim の Insert モードの Enter で、範囲 `range`（カーソルか選択）に当てる編集（Neovim の 'autoindent' の改行）:
/// 範囲を改行に置き換え、範囲の前までの字下げ（範囲が字下げの中から始まるなら、そこまでの空白）を新しい行に入れ、
/// 範囲の後ろの空白（その行の中のスペースとタブ）も消す。Vim を切っているときの Enter は、後ろの空白を残し、行の
/// 字下げ全体を入れる（[`Editor::type_in_editor`]）
fn insert_line_break(text: &RopeText, range: Range<usize>) -> Edit {
    let text = VimText::new(text);
    let line = text.line(range.start);
    let indent = text.line_range(line).start..text.indent_end(line).min(range.start);
    let mut end = range.end;
    while matches!(text.char_at(end), Some(' ' | '\t')) {
        end += 1;
    }
    Edit::new(range.start..end, format!("\n{}", text.substring(indent)))
}

impl Editor {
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
            keys: KeyStyle::Vim,
            editing: Editing::Allowed,
            on_vim: |_| {},
        }
    }

    /// Vim に Event を渡すたびに `on_vim` を呼ぶ（呼ぶ側がログに書く。Core はログを書かない）
    pub fn on_vim_handled(&mut self, on_vim: fn(&VimHandled<'_>)) {
        self.on_vim = on_vim;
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
    /// Visual・コマンドライン）はブロック。Vim を切っていれば、いつも縦線
    #[must_use]
    pub fn cursor_shape(&self) -> CursorShape {
        if self.keys == KeyStyle::Plain {
            return CursorShape::Bar;
        }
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

    /// 開いているコマンドライン（`:` `/` `?`）の種類と、入力欄に打ってある文字列。コマンドラインのモードでなければ
    /// `None`。Enter を渡す前に、打ってある `:` のコマンドを呼ぶ側が先に読むときに使う
    #[must_use]
    pub fn command_line(&self) -> Option<(CommandLineKind, &str)> {
        self.vim
            .command_line()
            .map(|(kind, _)| (kind, self.typed_command.as_str()))
    }

    #[must_use]
    pub fn selected_text(&self) -> String {
        self.text().slice(self.selection())
    }

    /// 描くカーソル: Visual モードなら選択の動く側の端の文字（Vim が選んだ選択なら主の選択の `head`。Vim の外で
    /// 置いた選択を Vim がまだ受け入れていなければ、Vim のカーソルを文字の境界に丸めた所）。文字を打てるモードか
    /// Vim を切っていれば主の選択の `head`（選択の動く側の端）、ほかは選択の頭。GUI が描く所と同じ決め（マウスで
    /// 選んでいる途中の分はない）。ステータスバーの行と列、上下に余白を空けて見せる所もここを読む
    #[must_use]
    pub fn shown_cursor(&self) -> usize {
        match (self.form, self.vim.visual_head()) {
            (SelectionForm::Visual(_), Some(_)) => self.buffer.selections().primary().head(),
            (SelectionForm::Range, Some(head)) => floor_char_boundary(self.text(), head),
            (_, None) if self.typing_directly() => self.buffer.selections().primary().head(),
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

    /// キーの受け方を替える（設定の `keymap`）。Vim を切ると（[`KeyStyle::Plain`]）、キーを Vim の状態機械に通さず、
    /// エディタの打鍵として当てる（[`Self::press`]）。Vim の選択の形は、エディタの形に直す
    pub fn set_key_style(&mut self, keys: KeyStyle) {
        self.keys = keys;
        if keys == KeyStyle::Plain {
            self.settle_form();
        }
    }

    /// キーの受け方
    #[must_use]
    pub fn key_style(&self) -> KeyStyle {
        self.keys
    }

    /// テキストを変える操作を通すかを替える（読み取り専用のテキストなら [`Editing::Blocked`]）。止めるときは、
    /// IME の変換を取り消す（変換中の文字を受けなくなる: [`Self::accepts_composition`]）
    pub fn set_editing(&mut self, editing: Editing) {
        self.editing = editing;
        if editing == Editing::Blocked {
            self.buffer.cancel_composition();
        }
    }

    /// 変更の始まりの行（0 始まり、昇順）を替える。`]c` `[c` の行き先（差分の一覧なら、一覧の変更の始まり）
    pub fn set_change_starts(&mut self, starts: Vec<usize>) {
        self.changes = starts;
    }

    /// 変更の始まりの行（`]c` `[c` の行き先。[`Self::set_change_starts`] で渡したもの）
    #[must_use]
    pub fn change_starts(&self) -> &[usize] {
        &self.changes
    }

    /// 前に取り出してからのテキストの変更の一覧（[`TextBuffer::take_changes`]。Shell は描く前に取り出し、表示の
    /// キャッシュと色分けに渡す）
    pub fn take_changes(&mut self) -> TextChanges {
        self.buffer.take_changes()
    }

    /// 画面に見えている範囲と、折り返した行の段を替える（Shell が、キーを渡す前に、最後に描いた画面から作って渡す）。
    /// `Ctrl-D` `Ctrl-F` `H` `M` `L` が見えている範囲を、`gj` `gk` が段を使う。`rows` が `None` なら折り返さない
    pub fn set_screen(&mut self, viewport: Viewport, rows: Option<Box<dyn ScreenRows>>) {
        self.viewport = viewport;
        self.wrap = rows;
    }

    /// 次の編集を、元に戻す新しい段にして（保存の前と後の打鍵を 1 段にまとめない）、今の版を返す。保存するときに
    /// 書く前と、終わりの改行を足したあとに呼び、返った版を保存した版として覚える。打つモードの途中なら、入ってから
    /// 抜けるまでの段はつないだまま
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

    /// ファイルを読み直した中身 `text` でテキスト全体を置き換える（利用者の編集ではないので、テキストを変える操作を
    /// 止めていても通す）。元に戻す 1 段にし、打っている途中なら、打った分・あとで打つ分と別の段にして、入力を区切る
    /// （Vim の外でカーソルを動かしたときと同じ。`Ctrl-U` と `.` は読み直したあとに打った分だけに効く）。IME の
    /// 変換中の文字は取り消す。Vim は、終わりの空の行を行として覚えていたら忘れる（開いただけのファイルと同じ）。
    /// カーソルは呼ぶ側が置き直す。返すのは、当てなかった依頼
    pub fn reload(&mut self, text: &str) -> Vec<VimEffect> {
        self.buffer.cancel_composition();
        self.settle_form();
        let mut requests = Vec::new();
        let from = self.selection().start;
        self.buffer.seal();
        self.cut_typing_step(from, &mut requests);
        let (selections, end) = (self.buffer.selections().clone(), self.text().len());
        // 全体の範囲への置き換えなので、当たらないことはない（当たらなければ何も変えない）
        let _ = self.buffer.edit(vec![Edit::new(0..end, text)], &selections);
        self.buffer.seal();
        self.cut_typing_step(from, &mut requests);
        self.vim.text_reloaded();
        requests
    }

    /// IME の変換中の文字を受けるか: 文字を打てるモード（Insert・置換モード）の間と、Vim を切っているとき。テキストを
    /// 変える操作を止めている間（[`Editing::Blocked`]）は受けない。Shell は、受けるときだけ IME の受け口を登録する
    #[must_use]
    pub fn accepts_composition(&self) -> bool {
        self.editing == Editing::Allowed && self.typing_directly()
    }

    /// エディタとして直に文字を打つ状態か: Vim を切っているか、文字を打てるモード（Insert・置換モード）。複数の
    /// 選択を足すコマンドは、この間だけ使える（Vim の Normal・Visual モードは選択を 1 つとして扱う）
    #[must_use]
    pub fn typing_directly(&self) -> bool {
        self.keys == KeyStyle::Plain || self.mode().types_text()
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

    /// Vim の外（マウス・次の同じ語を選ぶ）で選択の一覧を置き、Vim の外で選択が変わったと Vim に知らせる
    /// （[`Event::SelectionChanged`]。範囲のある選択なら Vim は Visual モードに入り、空の選択なら Visual モードを
    /// 抜ける。打つモードの途中なら入力を区切る）。今と同じ選択なら何もしない。Vim を切っているか、コマンドライン・
    /// 置換モードなら知らせない（置換モードは、次のキーでカーソルが動いたのに気づく）。空の選択を Normal・Visual
    /// モードで改行で終わるテキストの後ろの空の行に置いたら、Vim がその行を覚えていなければ最後の行へ置き直す。
    /// 返すのは、当てなかった依頼
    pub fn select(&mut self, selections: &Selections) -> Vec<VimEffect> {
        let selections = selections.clamped(self.text());
        if self.form == SelectionForm::Range && *self.buffer.selections() == selections {
            return Vec::new();
        }
        let from = self.selection().start;
        self.place(&selections);
        let mut requests = Vec::new();
        // 打つモードの途中でカーソルが動いたら、矢印で動いたときと同じく入力を区切る
        if selections.primary().start() != from {
            self.cut_typing_step(from, &mut requests);
        }
        requests.extend(self.tell_selection_changed());
        requests
    }

    /// 検索バーが一致 `range` を選んだ: 選択を一致にするが、[`Self::select`] と違って Vim には知らせない（知らせると、
    /// 範囲のある選択で Vim が Visual モードに入る）。Vim の Visual モードなら先に捨てる（[`Vim::drop_visual`]。Normal
    /// モードへ。Insert モードの `Ctrl-O` から入った Visual モードなら Insert モードへ）。カーソル（選択の動く側の端）は、
    /// Vim のキーで動かす状態なら一致の頭（次のキーは一致の頭に効く）、エディタとして直に打つ状態
    /// （[`Self::typing_directly`]）なら一致の後ろ。打つモードの途中でカーソルが動いたら、入力を区切る。返すのは、
    /// 当てなかった依頼
    pub fn select_match(&mut self, range: Range<usize>) -> Vec<VimEffect> {
        let from = self.selection().start;
        if self.keys == KeyStyle::Vim {
            self.drop_visual_outside_vim();
        }
        let selection = if self.typing_directly() {
            Selection::new(range.start, range.end)
        } else {
            Selection::new(range.end, range.start)
        };
        self.place(&Selections::single(selection).clamped(self.text()));
        let mut requests = Vec::new();
        if self.selection().start != from {
            self.cut_typing_step(from, &mut requests);
        }
        requests
    }

    /// 検索バーが一致 `range` を `text` に置き換える（1 つ置換・すべて置換）: 元に戻す 1 回分（打つモードの途中でも、
    /// 打った分とも、あとで打つ分とも別の段）で、カーソルは置き換えた文字の後ろ。Vim には選択が変わったと知らせない
    /// （[`Self::select_match`] と同じ）。代わりに、知らせたときに Vim が置くのと同じ所へ直す: Vim のキーで動かす状態
    /// なら Visual モードを捨て、Normal モードなら、改行で終わるテキストの後ろの空の行には入らず、置ける所（行末なら
    /// 行の最後の文字）へ置く。止めていれば何も変えない（[`Taken::Blocked`]）
    pub fn replace_match(&mut self, range: Range<usize>, text: &str) -> Pressed {
        if self.editing == Editing::Blocked {
            return Pressed {
                taken: Taken::Blocked,
                requests: Vec::new(),
            };
        }
        let mut requests = self.finish_composition(Millis::default());
        let from = self.selection().start;
        self.buffer.seal();
        self.cut_typing_step(from, &mut requests);
        self.write(range, text, SavedLines::Changed);
        self.buffer.seal();
        self.cut_typing_step(from, &mut requests);
        if !self.typing_directly() {
            self.drop_visual_outside_vim();
            if self.mode() == ModeKind::Normal {
                let start = self.selection().start;
                let off_trailing = self.vim.off_trailing_line(self.buffer.text(), start);
                let placed = super::clamp_normal(self.buffer.text(), off_trailing);
                if placed != start {
                    self.set_cursor(placed);
                }
            }
        }
        Pressed {
            taken: Taken::Editor,
            requests,
        }
    }

    /// 変更箇所の印の変更を戻す: `range` を `text`（比べる相手の行。`app::change_marks::restoration` が作る置き換え）
    /// にする。元に戻す 1 回分（打つモードの途中でも、打った分とも、あとで打つ分とも別の段）。カーソルは `cursor` の
    /// とおり（戻した行の頭は、改行で終わらないテキストの終わりへ戻して頭に改行を足したなら、その改行の後ろ）。
    /// Vim のキーで動かす状態なら、Vim に選択が変わったと知らせ、置ける所へ直してもらう（Visual モードなら抜ける）。
    /// 止めていれば何も変えない（[`Taken::Blocked`]）
    pub fn restore(&mut self, range: Range<usize>, text: &str, cursor: RestoredCursor) -> Pressed {
        if self.editing == Editing::Blocked {
            return Pressed {
                taken: Taken::Blocked,
                requests: Vec::new(),
            };
        }
        let mut requests = self.finish_composition(Millis::default());
        let from = self.selection().start;
        let kept = self.shown_cursor();
        let (start, end, inserted) = (range.start, range.end, text.len());
        let now = self.buffer.text();
        let after_newline = start == 0 || now.line_start(now.line_of(start)) == start;
        let lead = usize::from(!after_newline && text.starts_with('\n'));
        self.buffer.seal();
        self.cut_typing_step(from, &mut requests);
        self.write(range, text, SavedLines::Changed);
        self.buffer.seal();
        let at = match cursor {
            RestoredCursor::Kept if kept < start => kept,
            RestoredCursor::Kept if kept >= end => kept - (end - start) + inserted,
            RestoredCursor::Kept | RestoredCursor::LineStart => start + lead,
        };
        self.set_cursor(at);
        if self.typing_directly() {
            self.cut_typing_step(from, &mut requests);
        } else {
            requests.extend(self.tell_selection_changed());
        }
        Pressed {
            taken: Taken::Editor,
            requests,
        }
    }

    /// ほかのタブへ移ったので、Visual モードを抜ける（[`Vim::drop_visual_for_tab`]。Visual の `gt` と同じく、上下に
    /// 動くときの列は保つ）。カーソルは動かしていた側の端（Normal モードなら置ける所）。Insert モードの `Ctrl-O` から
    /// 入った Visual モードなら Insert モードへ戻る。Visual モードでなければ何もしない
    pub fn leave_visual_for_tab(&mut self) {
        let Some(head) = self.vim.visual_head() else {
            return;
        };
        self.drop_visual_outside_vim_with(Vim::drop_visual_for_tab);
        let text = self.buffer.text();
        let head = floor_char_boundary(text, head.min(text.len()));
        let cursor = if self.mode() == ModeKind::Normal {
            super::clamp_normal(text, head)
        } else {
            head
        };
        self.set_cursor(cursor);
    }

    /// Vim の外で Visual モードを捨てる（[`Vim::drop_visual`]）。Insert モードの `Ctrl-O` から入った Visual モードで、
    /// 捨てて Insert モードへ戻ったなら、段のまとまりにも Insert モードに入ったと伝える（このあと打つ分が、キーで
    /// Insert モードに入ったときと同じく 1 つの段になる）
    fn drop_visual_outside_vim(&mut self) {
        self.drop_visual_outside_vim_with(Vim::drop_visual);
    }

    /// [`Self::drop_visual_outside_vim`] の中身。Visual モードを捨てるのは `drop`
    fn drop_visual_outside_vim_with(&mut self, drop: fn(&mut Vim, &RopeText)) {
        let before = self.mode();
        drop(&mut self.vim, self.buffer.text());
        if before != ModeKind::Insert && self.mode() == ModeKind::Insert {
            let mode = Some(self.mode());
            let history = self.buffer.history_mut();
            self.groups.before_effects(history, mode, false, None);
            self.groups.after_effects(history, mode, false, None);
        }
    }

    /// Vim の外で選択が変わったことを Vim に知らせる（[`Self::select`]）
    fn tell_selection_changed(&mut self) -> Vec<VimEffect> {
        if self.keys == KeyStyle::Plain
            || matches!(self.mode(), ModeKind::CommandLine | ModeKind::Replace)
        {
            return Vec::new();
        }
        let primary = self.buffer.selections().primary();
        if primary.is_empty() && self.mode() != ModeKind::Insert {
            let placed = self
                .vim
                .off_trailing_line(self.buffer.text(), primary.head());
            if placed != primary.head() {
                self.set_cursor(placed);
            }
        }
        self.handle(Event::SelectionChanged).requests
    }

    /// アプリのコピー・切り取りで写す文字列: 空でない選択の中身（Vim の Visual の選択なら、エディタの形の範囲）を、
    /// テキストの順に改行でつないだもの。どれも空なら `None`
    #[must_use]
    pub fn copied_text(&self) -> Option<String> {
        let texts: Vec<String> = self
            .block_selections()
            .into_iter()
            .filter(|range| !range.is_empty())
            .map(|range| self.text().slice(range))
            .collect();
        (!texts.is_empty()).then(|| texts.join("\n"))
    }

    /// アプリのコピー・切り取りで写す直前に呼ぶ: Vim の Visual モードなら Vim に知らせる（[`Event::SelectionCopied`]。
    /// 次に読むクリップボードがその選択なら、Vim のキーで写したときの種類でレジスタに入れる）
    pub fn selection_copied(&mut self) {
        if self.keys == KeyStyle::Vim && self.vim.visual_head().is_some() {
            // 写すことを知らせるだけで、テキストも選択も変わらず、返る依頼もない
            let _ = self.handle(Event::SelectionCopied);
        }
    }

    /// 全部の選択を `text` に入れ替える（アプリの切り取りは空の文字列で、貼り付けは [`Self::paste`] から）。
    /// 元に戻す 1 回分（打つモードの途中でも、打った分と別の段）。Vim の Visual の選択は、エディタの形の範囲を
    /// 入れ替える。入れ替えたあと、Vim には Vim の外で選択が変わったと知らせる（Visual モードなら抜ける）。
    /// どの選択も空で `text` も空なら何もしない（[`Taken::Nobody`]）。止めていれば [`Taken::Blocked`]
    pub fn replace_selections(&mut self, text: &str) -> Pressed {
        let mut requests = self.finish_composition(Millis::default());
        let empty = self
            .block_selections()
            .iter()
            .all(std::ops::Range::is_empty);
        let taken = if self.editing == Editing::Blocked {
            Taken::Blocked
        } else if empty && text.is_empty() {
            Taken::Nobody
        } else {
            let text = LineEnding::normalize(text);
            let from = self.selection().start;
            // 打鍵の自動のつながり（Vim を切っているとき）と、打つモードの段のどちらとも別の段にする
            self.buffer.seal();
            self.cut_typing_step(from, &mut requests);
            self.edit_lines_or_whole(&text);
            self.buffer.seal();
            self.cut_typing_step(from, &mut requests);
            requests.extend(self.tell_selection_changed());
            Taken::Editor
        };
        Pressed { taken, requests }
    }

    /// どの選択も `text` に入れ替える。選択が 2 つ以上で、`text` の行の数（最後の改行の後ろは数えない）が選択の数と
    /// 同じなら、選択ごとに 1 行ずつ入れる
    fn edit_lines_or_whole(&mut self, text: &str) {
        let lines: Vec<&str> = text.split_terminator('\n').collect();
        let count = self.block_selections().len();
        if count > 1 && lines.len() == count {
            let mut lines = lines.into_iter();
            self.edit_each(|_, selection| Edit::new(selection.range(), lines.next().unwrap_or("")));
        } else {
            self.edit_each(|_, selection| Edit::new(selection.range(), text));
        }
    }

    /// アプリの貼り付け: Vim の Normal モードなら、カーソルの文字の後ろに入れ、貼った最後の文字の上に置く
    /// （[`normal_mode_paste`](super::normal_mode_paste)。Neovim の `nvim_paste` と同じ）。ほかのモードと Vim を
    /// 切っているときは、全部の選択を入れ替える（[`Self::replace_selections`]）。元に戻す 1 回分。空の文字列なら
    /// 何もしない
    pub fn paste(&mut self, text: &str) -> Pressed {
        if self.editing == Editing::Blocked {
            return Pressed {
                taken: Taken::Blocked,
                requests: Vec::new(),
            };
        }
        if text.is_empty() {
            return Pressed {
                taken: Taken::Nobody,
                requests: Vec::new(),
            };
        }
        if self.keys == KeyStyle::Plain || self.mode() != ModeKind::Normal {
            return self.replace_selections(text);
        }
        let text = LineEnding::normalize(text);
        let cursor = self.selection().start;
        let (at, after) = super::normal_mode_paste(self.buffer.text(), cursor, &text);
        self.settle_form();
        self.buffer.seal();
        let _ = self.buffer.edit(
            vec![Edit::new(at..at, text.as_ref())],
            &Selections::cursor(after),
        );
        self.buffer.seal();
        let requests = self.handle(Event::SelectionChanged).requests;
        Pressed {
            taken: Taken::Editor,
            requests,
        }
    }

    /// アプリのコマンドの元に戻す（Vim のキーを通さない。どのモードでも）。Vim を使っていれば、変わった行に置くときの
    /// 列を今のカーソルの保ちたい列にしてから戻し（[`Vim::prepare_rewind`]）、Vim が決めた所へカーソルを
    /// 置く（Insert モードでなければ Vim に知らせ、Insert モードなら打つモードの段を切る）。Vim を切っていれば、
    /// 戻した段の前の選択の一覧に戻す。戻す段がなければ [`Taken::Nobody`]、止めていれば [`Taken::Blocked`]
    pub fn undo_outside_vim(&mut self) -> Pressed {
        self.rewind_outside_vim(true)
    }

    /// アプリのコマンドのやり直す（[`Self::undo_outside_vim`] と同じ決まり。戻すのは、その段の後の選択の一覧）
    pub fn redo_outside_vim(&mut self) -> Pressed {
        self.rewind_outside_vim(false)
    }

    /// [`Self::undo_outside_vim`] と [`Self::redo_outside_vim`] の中身（`undo` が false ならやり直す）
    fn rewind_outside_vim(&mut self, undo: bool) -> Pressed {
        let mut requests = Vec::new();
        if self.editing == Editing::Blocked {
            return Pressed {
                taken: Taken::Blocked,
                requests,
            };
        }
        // 変換中の文字は、戻す前に確定する（本文の型が戻す前に確定するのと同じ。打った文字として Vim に渡す）
        requests.extend(self.finish_composition(Millis::default()));
        self.settle_form();
        let from = self.shown_cursor();
        let vim = self.keys == KeyStyle::Vim;
        if vim {
            self.vim.prepare_rewind(self.buffer.text(), from);
        }
        let empty_last_line = if vim {
            self.vim.empty_last_line()
        } else {
            crate::text::history::EmptyLastLine::Uncounted
        };
        let landing = if undo {
            self.buffer.undo(empty_last_line)
        } else {
            self.buffer.redo(empty_last_line)
        };
        let Some(landing) = landing else {
            return Pressed {
                taken: Taken::Nobody,
                requests,
            };
        };
        if !vim {
            // 本文の型が戻した選択の一覧のまま
            return Pressed {
                taken: Taken::Editor,
                requests,
            };
        }
        let at = self.vim.cursor_after_rewind(self.buffer.text(), landing);
        self.set_cursor(at);
        if self.mode() == ModeKind::Insert {
            if at != from {
                self.cut_typing_step(from, &mut requests);
            }
        } else {
            requests.extend(self.handle(Event::SelectionChanged).requests);
        }
        Pressed {
            taken: Taken::Editor,
            requests,
        }
    }

    /// コマンドラインを、打ったコマンドを実行せずに閉じる（Esc と同じ。検索の途中なら、探す前の所へカーソルが戻る）。
    /// コマンドラインのモードでなければ何もしない。返すのは、当てなかった依頼
    pub fn cancel_command_line(&mut self) -> Vec<VimEffect> {
        if self.mode() != ModeKind::CommandLine {
            return Vec::new();
        }
        self.typed_command.clear();
        self.handle(Event::CommandLineCancelled).requests
    }

    /// キーを押す。コマンドラインの間は入力欄へ、ほかは Vim へ。Vim が受けなかった文字・矢印・Home・End・Enter・
    /// Backspace・Delete は、エディタの打鍵として当てる。IME の変換中なら、今の変換中の文字で先に確定する
    pub fn press(&mut self, input: KeyInput) -> Pressed {
        self.press_with(input, None)
    }

    /// キーを押す（[`Self::press`]）。`editing` は、押したキーが編集のキーの表（[`EditingKey::of`]）にあれば、その
    /// 操作。Vim が受けなかったら（Vim を切っていればいつも）、エディタとして直に打つ状態なら、エディタの打鍵の
    /// 代わりにその操作を当てる
    pub fn press_with(&mut self, input: KeyInput, editing: Option<EditingKey>) -> Pressed {
        let mut requests = self.finish_composition(input.at);
        let pressed = self.press_key(input, editing);
        requests.extend(pressed.requests);
        Pressed {
            taken: pressed.taken,
            requests,
        }
    }

    /// [`Self::press_with`] の中身（変換中でないこと）。Vim を切っていれば、キーはエディタの打鍵として当てる
    fn press_key(&mut self, input: KeyInput, editing: Option<EditingKey>) -> Pressed {
        let KeyInput { key, modifier, .. } = input;
        let mut requests = Vec::new();
        let (taken, typed) = match self.keys {
            KeyStyle::Plain => (
                self.type_in_editor(key, modifier, editing, &mut requests),
                (key, modifier),
            ),
            KeyStyle::Vim if self.mode() == ModeKind::CommandLine => {
                let taken = self.type_in_command_line(key, modifier, &mut requests);
                return Pressed { taken, requests };
            }
            KeyStyle::Vim => {
                // 打つモードの、ほかのキーの別名の Ctrl と文字（`Ctrl-H` は Backspace など）は、Vim が受けなければ、
                // 読み替えた先のキーとしてエディタに当てる
                let typed = match (key, modifier) {
                    (Key::Char(ch), Modifier::Control) if self.mode().types_text() => {
                        keymap::control_alias(ch, true)
                            .map_or((key, modifier), |key| (key, Modifier::None))
                    }
                    _ => (key, modifier),
                };
                let taken = match self.dispatch(Event::Key(input)) {
                    Err(Blocked) => Taken::Blocked,
                    Ok(Dispatched {
                        handled:
                            Handled {
                                reaction,
                                requests: handled,
                            },
                        normal,
                        ..
                    }) => {
                        requests = handled;
                        match (reaction, normal) {
                            // `@:` などで走らせた `:norm` のキーを止めた
                            (_, NormalKeys::Blocked) => Taken::Blocked,
                            (Reaction::Handled(_), NormalKeys::Pressed) => Taken::Vim,
                            (Reaction::PassThrough, NormalKeys::Pressed) => {
                                self.type_in_editor(typed.0, typed.1, editing, &mut requests)
                            }
                        }
                    }
                };
                (taken, typed)
            }
        };
        // 上下に動くほかのキーを押したら、保ちたい列を忘れる（最後の行で Vim が受けて動かなかった下の矢印でも
        // 忘れない。Neovim の `curswant` と同じ）
        let keeps_column = match editing {
            Some(editing) => editing.keeps_column(),
            None => matches!(
                typed,
                (Key::Up | Key::Down, Modifier::None | Modifier::Shift)
            ),
        };
        if !keeps_column {
            self.arrow_column = None;
        }
        Pressed { taken, requests }
    }

    /// Vim が受けなかったキー（Vim を切っていれば全部のキー）を、エディタの打鍵として当てる。Vim の状態機械を
    /// 通さない打鍵は、ここにまとめる。当てたら [`Taken::Editor`]、当てるものがなければ [`Taken::Nobody`]、テキストを
    /// 変える打鍵を止めたら [`Taken::Blocked`]。当てる途中で Vim に知らせた分の依頼は `requests` に足す。
    ///
    /// 編集と移動は、どの選択にも当てる（複数のカーソル）。Shift を押しながらの矢印・Home・End は、選択の動く側の端を
    /// 動かして選択を広げる（Vim を切っているときだけ。Vim は自分で受ける）。押したキーが編集のキーの表にあれば
    /// （`editing`）、エディタとして直に打つ状態なら、その操作を当てる（[`Self::apply_editing_key`]）。Vim を切って
    /// いるときの Enter・Tab・Shift-Tab は、先にリストの項目かを見る（[`Self::list_key`]）
    fn type_in_editor(
        &mut self,
        key: Key,
        modifier: Modifier,
        editing: Option<EditingKey>,
        requests: &mut Vec<VimEffect>,
    ) -> Taken {
        if self.keys == KeyStyle::Plain
            && let Some(taken) = self.list_key(key, modifier)
        {
            return taken;
        }
        if let Some(editing) = editing
            && self.typing_directly()
        {
            return self.apply_editing_key(editing, requests);
        }
        let moved = match modifier {
            Modifier::None => editing_keys::Moved::Cursor,
            Modifier::Shift
                if self.keys == KeyStyle::Plain
                    && matches!(
                        key,
                        Key::Left | Key::Right | Key::Up | Key::Down | Key::Home | Key::End
                    ) =>
            {
                editing_keys::Moved::Head
            }
            _ => return Taken::Nobody,
        };
        // Vim はどのモードでも Delete・Home・End を受けない。打つモードの間だけ、エディタの打鍵として当てる
        if matches!(key, Key::Delete | Key::Home | Key::End) && !self.typing_directly() {
            return Taken::Nobody;
        }
        let edits = matches!(
            key,
            Key::Char(_) | Key::Enter | Key::Backspace | Key::Delete | Key::Tab
        );
        if edits && self.editing == Editing::Blocked {
            return Taken::Blocked;
        }
        match key {
            // エディタが文字を入力したことにする。選択ごとに入れる（IME で確定した文字も、変換を始めた選択ごとに
            // 入る）
            Key::Char(ch) => {
                let typed = ch.to_string();
                self.edit_each(|_, selection| Edit::new(selection.range(), typed.as_str()));
            }
            // エディタの Tab（Vim を切っているとき。Vim は自分で受ける）: どの選択にも、字下げの幅の空白を入れる
            // （次の字下げの位置までではなく、決まった数）。選択のあるときの、行ごとの
            // 字下げはしない
            Key::Tab => {
                if self.keys != KeyStyle::Plain
                    || self
                        .buffer
                        .selections()
                        .as_slice()
                        .iter()
                        .any(|selection| !selection.is_empty())
                {
                    return Taken::Nobody;
                }
                let spaces = " ".repeat(self.vim.settings.shift_width.get());
                self.edit_each(|_, selection| Edit::new(selection.range(), spaces.as_str()));
            }
            // エディタの矢印・Home・End: どの選択も動かす（打つモードの上下の矢印は、主の選択で保ちたい列を覚える）
            Key::Left | Key::Right | Key::Up | Key::Down | Key::Home | Key::End => {
                if let Some(motion) = editing_keys::EditingMotion::of_arrow(key) {
                    self.move_each(motion, moved, requests);
                }
            }
            // Vim の Insert モードの Enter（Vim が受けなかった Enter）: どの選択も、カーソルの後ろの空白を消して
            // 改行する
            Key::Enter if self.keys == KeyStyle::Vim => {
                self.edit_each(|text, selection| insert_line_break(text, selection.range()));
            }
            // Vim を切っているときの Enter: どの選択も、改行して、その行の字下げを次の行にも入れる（カーソルの後ろの
            // 空白は残す）
            Key::Enter => {
                self.edit_each(|text, selection| {
                    let text = VimText::new(text);
                    let indent = text.indentation(text.line(selection.start()));
                    Edit::new(selection.range(), format!("\n{indent}"))
                });
            }
            // エディタの Backspace・Delete: どの選択も、選択があれば消し、なければカーソルの前・後ろの 1 文字を消す
            // （行頭・行末なら行をつなぐ）。段は切らない
            Key::Backspace | Key::Delete => {
                let erasing = if key == Key::Backspace {
                    Erasing::Backward
                } else {
                    Erasing::Forward
                };
                self.edit_each(|text, selection| Edit::new(erasing.range(text, selection), ""));
            }
            _ => return Taken::Nobody,
        }
        Taken::Editor
    }

    /// どの選択にも `f` で作った編集を当てる（1 回の編集として記録する。Vim の位置の選択は、先にエディタの形に直す）
    fn edit_each(&mut self, f: impl FnMut(&RopeText, Selection) -> Edit) {
        self.settle_form();
        // 選択はどれもテキストの中の文字の境界にあるので、外れることはない（外れたら何も変えない）
        let _ = self.buffer.edit_each(f);
    }

    /// Vim の外でテキストを変えずにカーソルが `from` から動いた（エディタの打鍵・Vim の外での元に戻す）: Shell と
    /// 同じく打つモードの元に戻す段を切り、Vim に知らせる（Insert モードなら `.` の記録を区切り、置換モードなら入力を
    /// 始め直す）。知らせて当てなかった依頼は `requests` に足す
    fn cut_typing_step(&mut self, from: usize, requests: &mut Vec<VimEffect>) {
        if self.groups.cut(self.buffer.history_mut())
            && self.keys == KeyStyle::Vim
            && matches!(self.mode(), ModeKind::Insert | ModeKind::Replace)
        {
            let moved = self.handle(Event::InsertCursorMoved { from });
            requests.extend(moved.requests);
        }
    }

    /// Vim の Insert モードの Enter の代わり（[`insert_line_break`]。カーソルは 1 つ）
    fn enter(&mut self) {
        let edit = insert_line_break(self.buffer.text(), self.selection());
        self.replace(edit.range, &edit.text);
    }

    /// 複数のカーソルのとき、Insert モードの打鍵で Vim が主のカーソルにだけ当てる依頼（打った 1 文字目を消す・Tab・
    /// 字下げの中の Backspace・改行した行の字下げを消す）を、どのカーソルにも同じ決まりで当てる。当てたら true
    /// （ほかの依頼は当てずに false）
    fn apply_at_every_cursor(&mut self, effect: &VimEffect) -> bool {
        let width = self.vim.settings.shift_width;
        match effect {
            // エディタの Backspace と同じく、カーソルの前の 1 文字を消し（どのカーソルの前からも）、消したあとの
            // 主のカーソルから Normal モードの位置を決めて、カーソルを 1 つにする
            VimEffect::EraseTypedEscape => {
                self.edit_each(|text, selection| {
                    Edit::new(Erasing::Backward.range(text, selection), "")
                });
                let primary = self.buffer.selections().primary().start();
                let target = super::cursor_leaving_insert(self.buffer.text(), primary);
                self.set_cursor(target);
            }
            // どのカーソルにも、そのカーソルから次の字下げの位置までの空白を入れる（`smarttab`）
            VimEffect::InsertTab { .. } => {
                self.edit_each(|text, selection| {
                    let column = VimText::new(text).display_column(selection.start(), width);
                    let spaces = width.get() - column % width.get();
                    Edit::new(selection.range(), " ".repeat(spaces))
                });
            }
            // どのカーソルでも、字下げの中なら 1 つ前の字下げの幅の倍数の列まで消し（`smarttab`）、字下げの
            // 外ならエディタの Backspace と同じく 1 文字消す
            VimEffect::IndentBackspace { .. } => {
                self.edit_each(|text, selection| {
                    let cursor = selection.start();
                    let indent = VimText::new(text).indent_backspace(cursor, width);
                    match indent.filter(|_| selection.is_empty()) {
                        Some((start, fill)) => Edit::new(start..cursor, " ".repeat(fill)),
                        None => Edit::new(Erasing::Backward.range(text, selection), ""),
                    }
                });
            }
            VimEffect::BreakLine { .. } => self.break_line_at_cursors(),
            _ => return false,
        }
        true
    }

    /// 複数のカーソルで、自動で入れた字下げに何も打たずに改行した（[`VimEffect::BreakLine`]）: どのカーソルも
    /// Insert モードの Enter と同じく改行して字下げを続け（[`insert_line_break`]）、カーソルごとに、改行した行に
    /// 残った字下げを消す（[`after_line_break_at_cursors`]）。どのカーソルも残す
    fn break_line_at_cursors(&mut self) {
        self.edit_each(|text, selection| insert_line_break(text, selection.range()));
        let selections = self.buffer.selections().clone();
        let heads: Vec<usize> = selections.as_slice().iter().map(|s| s.head()).collect();
        let (strips, moved) = after_line_break_at_cursors(self.buffer.text(), &heads);
        if strips.is_empty() {
            return;
        }
        let moved = moved.into_iter().map(Selection::cursor).collect();
        let Some(after) = Selections::new(moved, selections.primary_index()) else {
            return;
        };
        // 後ろから消す（前の位置がずれない）
        let edits = strips
            .into_iter()
            .rev()
            .map(|strip| Edit::new(strip, ""))
            .collect();
        // 消す範囲はどれもテキストの中の行の字下げなので、外れることはない（外れたら何も変えない）
        let _ = self.buffer.edit(edits, &after);
    }

    /// Insert モードで、主のカーソルの前に、その行でこの入力に打った長さ（バイト）。入力の始まり（Vim の
    /// `Insstart`）がその行のカーソルより前になければ `None`（[`Erasing::Back`]）
    fn typed_on_line(&self) -> Option<usize> {
        let Mode::Insert(insert) = &self.vim.mode else {
            return None;
        };
        let cursor = self.selection().start;
        let text = VimText::new(self.buffer.text());
        let line_start = text.line_range(text.line(cursor)).start;
        insert
            .start
            .filter(|start| (line_start..=cursor).contains(start))
            .map(|start| cursor - start)
    }

    /// Vim が消す範囲 `range` が、主のカーソルで `erasing` のキーを押したときに消す範囲か（そうなら、どの
    /// カーソルにも当て直す。[`Self::apply`]）
    fn erases_at_primary(&self, erasing: Option<Erasing>, range: &Range<usize>) -> bool {
        erasing.is_some_and(|erasing| {
            let primary = self.buffer.selections().primary();
            primary.is_empty() && erasing.range(self.buffer.text(), primary) == *range
        })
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
            Key::Enter => return self.submit_typed(requests),
            Key::Escape | Key::Backspace => {
                requests.extend(self.cancel_command_line());
                return Taken::CommandLine;
            }
            _ => return Taken::CommandLine,
        };
        requests.extend(handled.requests);
        Taken::CommandLine
    }

    /// 打ってある文字列でコマンドラインを確定する（Enter）。当てなかった依頼は `requests` に足す。確定したコマンドの
    /// テキストを変える操作か、`:norm` が押したキーを止めたら [`Taken::Blocked`]
    fn submit_typed(&mut self, requests: &mut Vec<VimEffect>) -> Taken {
        let typed = std::mem::take(&mut self.typed_command);
        match self.dispatch(Event::CommandLineSubmitted(typed.as_str().into())) {
            // 確定した `:norm` が押したキーを止めた
            Ok(Dispatched {
                handled,
                normal: NormalKeys::Blocked,
                ..
            }) => {
                requests.extend(handled.requests);
                Taken::Blocked
            }
            Ok(dispatched) => {
                requests.extend(dispatched.handled.requests);
                Taken::CommandLine
            }
            Err(Blocked) => Taken::Blocked,
        }
    }

    /// 入力欄を呼ぶ側が持つコマンドライン（`:` のパレット・検索バーで打つ `/` `?`）の、打ってある文字列が `text` に
    /// 変わった（キーで打ったときの [`Self::press`] の代わり。`/` `?` なら、開いた所から探して一致へ動く）。
    /// コマンドラインのモードでなければ何もしない。返すのは、当てなかった依頼
    pub fn change_command_line(&mut self, text: &str) -> Vec<VimEffect> {
        if self.mode() != ModeKind::CommandLine {
            return Vec::new();
        }
        text.clone_into(&mut self.typed_command);
        self.handle(Event::CommandLineChanged(text.into())).requests
    }

    /// 入力欄を呼ぶ側が持つコマンドラインを、`text` で確定する（キーで打ったときの Enter と同じ）。コマンドラインの
    /// モードでなければ何もしない（[`Taken::Nobody`]）
    pub fn submit_command_line(&mut self, text: &str) -> Pressed {
        let mut requests = Vec::new();
        if self.mode() != ModeKind::CommandLine {
            return Pressed {
                taken: Taken::Nobody,
                requests,
            };
        }
        text.clone_into(&mut self.typed_command);
        let taken = self.submit_typed(&mut requests);
        Pressed { taken, requests }
    }

    /// 開いている `/` `?` で打つパターンを `reading` で読む（[`Vim::read_typed_searches`]。検索バーで `/` `?` を打つ
    /// 画面が、バーで決めた読み方に合わせる）。`/` `?` を開いていなければ何もしない
    pub fn read_typed_searches(&mut self, reading: VimSearchReading) {
        self.vim.read_typed_searches(reading);
    }

    /// Vim に `event` を渡し、返った依頼を当てる（テキストを変える依頼の全部と、打つモードの間を
    /// 元に戻す 1 段にまとめる）。IME の変換中なら、今の変換中の文字で先に確定する。テキストを変える操作を止めて
    /// いて（[`Editing::Blocked`]）、`event` がテキストを変えるなら、何も当てずに Vim を操作の前に戻し、反応は空で返す
    /// （キーなら [`Self::press`] が [`Taken::Blocked`] を返す）
    pub fn handle(&mut self, event: Event<'_>) -> Handled {
        match self.dispatch(event) {
            Ok(dispatched) => dispatched.handled,
            Err(Blocked) => Handled {
                reaction: Reaction::Handled(Vec::new()),
                requests: Vec::new(),
            },
        }
    }

    /// [`Self::handle`] の中身。テキストを変える操作を止めたら `Err`（Vim を操作の前に戻す。確定した
    /// Ex コマンドを止めたなら、コマンドラインを閉じて Normal モードに戻す）
    fn dispatch(&mut self, event: Event<'_>) -> Result<Dispatched, Blocked> {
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
        // Insert モードで押した、カーソルの前か後ろを消すキー（Vim は主のカーソルの所だけを消す依頼を返す。
        // [`Self::apply`]）
        let erasing = match &event {
            Event::Key(input) if self.mode() == ModeKind::Insert => {
                Erasing::of(input, self.typed_on_line())
            }
            _ => None,
        };
        // 止めたときに戻せるよう、操作の前の Vim を取っておく（止めるときだけ）
        let before = (self.editing == Editing::Blocked).then(|| self.vim.clone());
        let (mode_before, command_line) = (
            self.vim.mode(),
            self.vim.command_line().map(|(kind, _)| kind),
        );
        let reaction = self.vim.handle(event, &view);
        // 依頼を当てる間に Vim に渡す知らせ（元に戻したあとの選択の変化など）で変わる前に読む
        let failed = self.vim.failed();
        (self.on_vim)(&VimHandled {
            event,
            before: mode_before,
            after: self.vim.mode(),
            command_line,
            reaction: &reaction,
            ran_ex: self.vim.ran_ex(),
        });
        if let (Some(before), Reaction::Handled(effects)) = (before, &reaction) {
            // テキストを変える依頼と、文字を打つモードに入る操作を止める（入ってから打つ文字は Vim を通らない）
            let enters_typing = self.mode().types_text() && !before.mode().types_text();
            if effects.iter().any(VimEffect::edits_text) || enters_typing {
                self.vim = before;
                if matches!(event, Event::CommandLineSubmitted(_)) {
                    let _ = self.dispatch(Event::CommandLineCancelled);
                }
                return Err(Blocked);
            }
        }
        let mut normal = NormalKeys::Pressed;
        if let Reaction::Handled(effects) = &reaction {
            let edits = effects.iter().any(VimEffect::edits_text);
            let mode = Some(self.mode());
            let cut = self.vim.step_cut();
            self.groups
                .before_effects(self.buffer.history_mut(), mode, edits, cut);
            normal = self.apply(effects, erasing, at, &mut requests);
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
        Ok(Dispatched {
            handled: Handled { reaction, requests },
            failed,
            normal,
        })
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
    /// （頼んだ置き換えのパッチ:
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

    /// 元に戻す（`undo` が false ならやり直す）。パッチを当てながら置く所を追い、Vim が決めた所へ
    /// カーソルを置いて、打つモードでなければ Vim に知らせる（Normal モードの位置に直す。知らせて当てなかった依頼は
    /// `requests` に足す）
    fn rewind(&mut self, undo: bool, requests: &mut Vec<VimEffect>) {
        // 戻す段がないか、段のパッチがテキストと合わなければ（履歴を捨てて）何も変えない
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
    /// コンパイルが通らないよう、すべての依頼を並べる）。
    ///
    /// Insert モードの打鍵で Vim が主のカーソルにだけ当てる依頼（打った 1 文字目を消す・Tab・字下げの中の
    /// Backspace・改行した行の字下げを消す・`erasing` のキーで主のカーソルの前か後ろを消す）は、複数のカーソルなら、
    /// どのカーソルにも同じ決まりで当て、どのカーソルも残す。
    ///
    /// `:norm` のキーは、ここで時刻 `now` に押す（[`Self::run_normal`]）。返すのは、そのキーを止めたか
    fn apply(
        &mut self,
        effects: &[VimEffect],
        erasing: Option<Erasing>,
        now: Millis,
        requests: &mut Vec<VimEffect>,
    ) -> NormalKeys {
        // 消す依頼をどのカーソルにも当てたら、続くカーソルの移動は当てない（どのカーソルも残す）
        let mut spread = false;
        let mut normal = NormalKeys::Pressed;
        for effect in effects {
            let every = self.buffer.selections().as_slice().len() > 1;
            if every && self.apply_at_every_cursor(effect) {
                continue;
            }
            match effect {
                VimEffect::MoveCursor(_) if std::mem::take(&mut spread) => {}
                VimEffect::MoveCursor(offset) => self.set_cursor(*offset),
                VimEffect::Select(range) => self.select_ranges(std::slice::from_ref(range)),
                VimEffect::SelectBlock(ranges) => self.select_ranges(ranges),
                VimEffect::Replace { range, text, .. }
                    if every && text.is_empty() && self.erases_at_primary(erasing, range) =>
                {
                    if let Some(erasing) = erasing {
                        self.edit_each(|text, selection| {
                            Edit::new(erasing.range(text, selection), "")
                        });
                    }
                    spread = true;
                }
                VimEffect::Replace { range, text, saved } => {
                    self.write(range.clone(), text, *saved);
                }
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
                    // `:norm` が押したキーで開いたものは、呼ぶ側に見せない（その行のキーが終われば取りやめる）
                    if !self.vim.pressing_normal() {
                        requests.push(effect.clone());
                    }
                }
                VimEffect::RunNormal {
                    lines,
                    keys,
                    global_jumps,
                } => {
                    let pressed =
                        self.run_normal(lines, keys, global_jumps.clone(), now, requests);
                    if pressed == NormalKeys::Blocked {
                        normal = NormalKeys::Blocked;
                    }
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
                // ファイルを読む・外部コマンドを動かすのは呼ぶ側。届いた行は [`Self::receive_lines`] で当てる
                | VimEffect::InsertLines { .. }
                | VimEffect::RunExternal(_)
                | VimEffect::FilterThroughExternal { .. }
                | VimEffect::RunApp(_) => requests.push(effect.clone()),
            }
        }
        normal
    }
}
