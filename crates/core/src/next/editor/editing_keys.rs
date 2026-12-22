//! OS の編集のキー（矢印・語ごと・行頭と行末・テキストの頭と終わり・ページの上下への移動と、その Shift の組の選択・1 文字・
//! 語ごと・行頭まで・行末まで消す・Shift-Enter の改行・字下げ）を、OS ごとの表（[`EditingKey::of`]）で操作に直し、どの
//! 選択にも当てる。
//!
//! 表を引くのは呼ぶ側（押したキーを [`Key`] と修飾キーの組 [`Held`] に直してから）。当てるのは、文字をそのまま打てる間
//! （[`Editor::typing_directly`]）と、打つモードの間に作った選択がある間だけ。打つモードで Vim のキーと同じ操作（矢印・
//! Backspace など）は、そのキーとして Vim に渡す。
//!
//! 表に入れないもの: アプリのコマンドとして持つキー（コピー・切り取り・貼り付け・すべてを選ぶ・元に戻す・やり直す・検索・
//! 置換）と、カーソルを上下に足すキー・OS の文字の一覧を出すキー・コードの操作のキー。
//!
//! 語の境目は、Vim の単語の移動と同じ文字の種類（[`VimText::word_class`]）で決める。

use std::collections::BTreeSet;
use std::ops::Range;

use super::{Editing, Editor, Keys, Taken, edit_each};
use crate::config::TabWidth;
use crate::key::{Key, KeyInput, Millis, Modifier};
use crate::next::command::WordKind;
use crate::next::state::Vim;
use crate::next::step::Effect;
use crate::next::text::{DisplayColumn, VimText};
use crate::text::{Edit, RopeText, Selection};
use crate::transform::lists::Depth;

/// 編集のキーの表を引く OS（編集のキーの割り当ては、macOS と Linux で違う）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Os {
    MacOs,
    Linux,
}

/// 押していた修飾キーの組（編集のキーの表が使う組だけ。ほかの組は、Shell が表を引かない）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Held {
    /// 修飾キーなし
    Nothing,
    Shift,
    Control,
    ControlShift,
    /// macOS の Option・Linux の Alt
    Alt,
    AltShift,
    /// macOS の Cmd
    Command,
    CommandShift,
}

/// 動かす先
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditingMotion {
    /// 1 文字前（行頭なら前の行の行末）
    Left,
    /// 1 文字後ろ（行末なら次の行の行頭）
    Right,
    /// 1 行上の、保ちたい見た目の列
    Up,
    /// 1 行下の、保ちたい見た目の列
    Down,
    /// 前の語の頭（間の空白と改行は飛ばす）
    WordStart,
    /// 次の語の終わり（間の空白と改行は飛ばす）
    WordEnd,
    LineStart,
    LineEnd,
    TextStart,
    TextEnd,
    /// 1 画面上（見えている行の数だけ上の行の、保ちたい見た目の列。上の行が足りなければ最初の行）
    PageUp,
    /// 1 画面下
    PageDown,
}

impl EditingMotion {
    /// 上下に動くか（続けて押す間、保ちたい見た目の列を覚える）
    const fn is_vertical(self) -> bool {
        matches!(self, Self::Up | Self::Down | Self::PageUp | Self::PageDown)
    }
}

/// 消す所（選択があれば、どれも選択を消す）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Erasure {
    /// 前の 1 文字（行頭なら前の改行）
    PreviousChar,
    /// 後ろの 1 文字（行末なら改行）
    NextChar,
    /// 前の語の頭まで（[`EditingMotion::WordStart`] と同じ所）
    PreviousWord,
    /// 次の語の終わりまで（[`EditingMotion::WordEnd`] と同じ所。macOS の Option-Delete）
    NextWord,
    /// 後ろが改行ならそれだけ、空白ならその並び（改行の前まで）、ほかは次の語の終わりまで（Linux の Ctrl-Delete）
    NextWordOrBlanks,
    /// 行頭まで（行頭なら前の改行）
    LineStart,
    /// 行末まで（行末なら改行）
    LineEnd,
}

/// 編集のキーで当てる操作（どの選択にも当てる）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditingKey {
    /// 選択をカーソルにして動かす
    Move(EditingMotion),
    /// 選択の動く側の端を動かして、選択を広げる
    Select(EditingMotion),
    /// 消す
    Erase(Erasure),
    /// 改行して、その行の字下げを次の行にも入れる（Shift-Enter）
    Newline,
    /// 選択のかかる行（範囲のない選択はカーソルの行）の頭に、字下げの幅の空白を入れる
    Indent,
    /// 選択のかかる行の頭から、字下げの幅の空白を消す（その幅の空白で始まる行だけ）
    Outdent,
}

impl EditingKey {
    /// OS `os` で、`key` を `held` の修飾キーと押したときの操作（OS ごとの編集のキーと、zz が macOS の文字入力に
    /// 足した Emacs 風のキー）。表になければ `None`
    #[must_use]
    pub fn of(os: Os, key: Key, held: Held) -> Option<Self> {
        common(key, held).or_else(|| match os {
            Os::MacOs => mac_os(key, held),
            Os::Linux => linux(key, held),
        })
    }

    /// テキストを変えるか（[`Editing::Blocked`] の間は止める）
    const fn edits(self) -> bool {
        !matches!(self, Self::Move(_) | Self::Select(_))
    }

    /// 表を引かずに渡されたキーのうち、どの OS でも同じもの（Enter は [`Self::Newline`]）
    pub(super) fn without_os(input: KeyInput) -> Option<Self> {
        match (input.key, input.modifier) {
            (Key::Enter, Modifier::None) => Some(Self::Newline),
            (key, Modifier::None) => common(key, Held::Nothing),
            (key, Modifier::Shift) => common(key, Held::Shift),
            (_, Modifier::Control | Modifier::Primary) => None,
        }
    }

    /// 打つモードの Vim が同じことをするキー（Vim に渡せば、保つ列も `.` の記録も Vim が決める）
    const fn typing_key(self) -> Option<Key> {
        Some(match self {
            Self::Move(EditingMotion::Left) => Key::Left,
            Self::Move(EditingMotion::Right) => Key::Right,
            Self::Move(EditingMotion::Up) => Key::Up,
            Self::Move(EditingMotion::Down) => Key::Down,
            Self::Move(EditingMotion::LineStart) => Key::Home,
            Self::Move(EditingMotion::LineEnd) => Key::End,
            Self::Erase(Erasure::PreviousChar) => Key::Backspace,
            Self::Erase(Erasure::NextChar) => Key::Delete,
            Self::Newline => Key::Enter,
            _ => return None,
        })
    }
}

/// どの OS でも同じ割り当て
fn common(key: Key, held: Held) -> Option<EditingKey> {
    use EditingKey::{Erase, Move, Newline, Outdent, Select};
    let edit = match (key, held) {
        (Key::Left, Held::Nothing) => Move(EditingMotion::Left),
        (Key::Right, Held::Nothing) => Move(EditingMotion::Right),
        (Key::Up, Held::Nothing) => Move(EditingMotion::Up),
        (Key::Down, Held::Nothing) => Move(EditingMotion::Down),
        (Key::Home, Held::Nothing) => Move(EditingMotion::LineStart),
        (Key::End, Held::Nothing) => Move(EditingMotion::LineEnd),
        (Key::PageUp, Held::Nothing) => Move(EditingMotion::PageUp),
        (Key::PageDown, Held::Nothing) => Move(EditingMotion::PageDown),
        (Key::Left, Held::Shift) => Select(EditingMotion::Left),
        (Key::Right, Held::Shift) => Select(EditingMotion::Right),
        (Key::Up, Held::Shift) => Select(EditingMotion::Up),
        (Key::Down, Held::Shift) => Select(EditingMotion::Down),
        (Key::Home, Held::Shift) => Select(EditingMotion::LineStart),
        (Key::End, Held::Shift) => Select(EditingMotion::LineEnd),
        (Key::Left, Held::AltShift) => Select(EditingMotion::WordStart),
        (Key::Right, Held::AltShift) => Select(EditingMotion::WordEnd),
        (Key::Backspace, Held::Nothing | Held::Shift) => Erase(Erasure::PreviousChar),
        // Shift-Delete は、zz では切り取り
        (Key::Delete, Held::Nothing) => Erase(Erasure::NextChar),
        (Key::Enter, Held::Shift) => Newline,
        (Key::Tab, Held::Shift) => Outdent,
        _ => return None,
    };
    Some(edit)
}

/// macOS の割り当て（Option で語ごと、Cmd で行頭・行末とテキストの頭・終わり、Ctrl の文字は Emacs 風）
fn mac_os(key: Key, held: Held) -> Option<EditingKey> {
    use EditingKey::{Erase, Indent, Move, Outdent, Select};
    let edit = match (key, held) {
        (Key::Char('b'), Held::Control) => Move(EditingMotion::Left),
        (Key::Char('f'), Held::Control) => Move(EditingMotion::Right),
        (Key::Char('p'), Held::Control) => Move(EditingMotion::Up),
        (Key::Char('n'), Held::Control) => Move(EditingMotion::Down),
        (Key::Char('a'), Held::Control) | (Key::Left, Held::Command) => {
            Move(EditingMotion::LineStart)
        }
        (Key::Char('e'), Held::Control) | (Key::Right, Held::Command) => {
            Move(EditingMotion::LineEnd)
        }
        (Key::Char('a'), Held::ControlShift) | (Key::Left, Held::CommandShift) => {
            Select(EditingMotion::LineStart)
        }
        (Key::Char('e'), Held::ControlShift) | (Key::Right, Held::CommandShift) => {
            Select(EditingMotion::LineEnd)
        }
        (Key::Up, Held::Command) => Move(EditingMotion::TextStart),
        (Key::Down, Held::Command) => Move(EditingMotion::TextEnd),
        (Key::Up, Held::CommandShift) => Select(EditingMotion::TextStart),
        (Key::Down, Held::CommandShift) => Select(EditingMotion::TextEnd),
        (Key::Left, Held::Alt) => Move(EditingMotion::WordStart),
        (Key::Right, Held::Alt) => Move(EditingMotion::WordEnd),
        (Key::Char('h') | Key::Backspace, Held::Control) => Erase(Erasure::PreviousChar),
        (Key::Char('d'), Held::Control) => Erase(Erasure::NextChar),
        (Key::Backspace, Held::Alt) => Erase(Erasure::PreviousWord),
        (Key::Delete, Held::Alt) => Erase(Erasure::NextWord),
        (Key::Backspace, Held::Command) => Erase(Erasure::LineStart),
        (Key::Char('k'), Held::Control) | (Key::Delete, Held::Command) => Erase(Erasure::LineEnd),
        (Key::Char(']'), Held::Command) => Indent,
        (Key::Char('['), Held::Command) => Outdent,
        _ => return None,
    };
    Some(edit)
}

/// Linux の割り当て（Ctrl で語ごととテキストの頭・終わり）
fn linux(key: Key, held: Held) -> Option<EditingKey> {
    use EditingKey::{Erase, Indent, Move, Outdent, Select};
    let edit = match (key, held) {
        (Key::Left, Held::Control) => Move(EditingMotion::WordStart),
        (Key::Right, Held::Control) => Move(EditingMotion::WordEnd),
        (Key::Left, Held::ControlShift) => Select(EditingMotion::WordStart),
        (Key::Right, Held::ControlShift) => Select(EditingMotion::WordEnd),
        (Key::Home, Held::Control) => Move(EditingMotion::TextStart),
        (Key::End, Held::Control) => Move(EditingMotion::TextEnd),
        (Key::Home, Held::ControlShift) => Select(EditingMotion::TextStart),
        (Key::End, Held::ControlShift) => Select(EditingMotion::TextEnd),
        (Key::Backspace, Held::Control) => Erase(Erasure::PreviousWord),
        (Key::Delete, Held::Control) => Erase(Erasure::NextWordOrBlanks),
        (Key::Char(']'), Held::Control) => Indent,
        (Key::Char('['), Held::Control) => Outdent,
        _ => return None,
    };
    Some(edit)
}

impl Erasure {
    /// 選択 `selection` で押したときに消す範囲（選択があれば選択）
    fn range(self, text: &RopeText, selection: Selection) -> Range<usize> {
        if !selection.is_empty() {
            return selection.range();
        }
        let text = VimText::new(text);
        let at = selection.head();
        match self {
            Self::PreviousChar => text.previous(at)..at,
            Self::NextChar => at..text.next(at),
            Self::PreviousWord => word_start_before(&text, at)..at,
            Self::NextWord => at..word_end_after(&text, at),
            Self::NextWordOrBlanks => match text.char_at(at) {
                None => at..at,
                Some('\n') => at..text.next(at),
                Some(ch) if ch.is_whitespace() => {
                    let mut end = at;
                    while text
                        .char_at(end)
                        .is_some_and(|ch| ch != '\n' && ch.is_whitespace())
                    {
                        end = text.next(end);
                    }
                    at..end
                }
                Some(_) => at..word_end_after(&text, at),
            },
            Self::LineStart => {
                let start = text.line_range(text.line_of(at)).start;
                if start == at {
                    text.previous(at)..at
                } else {
                    start..at
                }
            }
            Self::LineEnd => {
                let end = text.line_range(text.line_of(at)).end;
                if end == at {
                    at..text.next(at)
                } else {
                    at..end
                }
            }
        }
    }
}

/// `at` の前の語の頭: 前の空白と改行を飛ばし、その前の同じ種類の文字の並びの頭（テキストの頭で止まる）
fn word_start_before(text: &VimText<'_, RopeText>, mut at: usize) -> usize {
    let class = |at: usize| text.word_class(at, WordKind::Word);
    while at > 0 && class(text.previous(at)).is_space() {
        at = text.previous(at);
    }
    if at == 0 {
        return 0;
    }
    let word = class(text.previous(at));
    while at > 0 && class(text.previous(at)) == word {
        at = text.previous(at);
    }
    at
}

/// `at` の次の語の終わり: 後ろの空白と改行を飛ばし、その後ろの同じ種類の文字の並びの終わり（テキストの終わりで
/// 止まる）
fn word_end_after(text: &VimText<'_, RopeText>, mut at: usize) -> usize {
    let class = |at: usize| text.word_class(at, WordKind::Word);
    let end = text.len();
    while at < end && class(at).is_space() {
        at = text.next(at);
    }
    if at >= end {
        return end;
    }
    let word = class(at);
    while at < end && class(at) == word {
        at = text.next(at);
    }
    at
}

/// `at` から `motion`（上下の動き）で動いた先: 動いた先の行の、見た目の列 `column`（`None` なら `at` の列）にかかる
/// 字の前（行が短ければ行末）。1 行の上下は、最初の行の上・最後の行の下へは動かない。1 画面の上下は、最初・最後の
/// 行で止まる
fn vertical(
    text: &VimText<'_, RopeText>,
    at: usize,
    motion: EditingMotion,
    page: usize,
    column: Option<DisplayColumn>,
    tab_width: TabWidth,
) -> usize {
    let line = text.line_of(at);
    let last = text.line_of(text.len());
    let target = match motion {
        EditingMotion::Up => line.checked_sub(1),
        EditingMotion::Down => Some(line + 1).filter(|&next| next <= last),
        EditingMotion::PageUp => (line > 0).then(|| line.saturating_sub(page)),
        EditingMotion::PageDown => (line < last).then(|| line.saturating_add(page).min(last)),
        _ => None,
    };
    let column = column.unwrap_or_else(|| DisplayColumn::At(text.display_column(at, tab_width)));
    target.map_or(at, |target| text.display_offset(target, column, tab_width))
}

/// 動かすのは選択のどちらの端か
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Moved {
    /// 選択をカーソルにして、選択の頭から動かす
    Cursor,
    /// 動く側の端だけを動かして、選択を広げる
    Head,
}

impl Editor {
    /// 編集のキーを当てる。文字をそのまま打てる間と、打つモードの間に作った選択（Visual を抜けたら打つモードに戻る）が
    /// ある間だけで、ほかは [`Taken::Nobody`]。Vim なら、当てたあとの選択に合わせてもらう（打つモードなら入力を区切り、
    /// 選択を作れば Visual になる）
    pub(super) fn apply_editing_key(
        &mut self,
        key: EditingKey,
        at: Millis,
        requests: &mut Vec<Effect>,
    ) -> Taken {
        let paused_visual = self.vim().is_some_and(Vim::paused) && self.mode().is_visual();
        if !self.typing_directly() && !paused_visual {
            return Taken::Nobody;
        }
        if key.edits() && self.editing == Editing::Blocked {
            return Taken::Blocked;
        }
        if self.mode().types_text()
            && let Some(key) = key.typing_key()
        {
            return self.press_vim(KeyInput::plain(key, at), None, requests);
        }
        match key {
            EditingKey::Move(motion) => self.move_each(motion, Moved::Cursor),
            EditingKey::Select(motion) => self.move_each(motion, Moved::Head),
            EditingKey::Erase(erasure) => self.edit(|buffer| {
                edit_each(buffer, |text, selection| {
                    Edit::new(erasure.range(text, selection), "")
                })
            }),
            EditingKey::Newline => self.edit(|buffer| {
                edit_each(buffer, |text, selection| {
                    let text = VimText::new(text);
                    let indent = text.indentation(text.line_of(selection.start()));
                    Edit::new(selection.range(), format!("\n{indent}"))
                })
            }),
            EditingKey::Indent => self.shift_lines(Depth::Deeper),
            EditingKey::Outdent => self.shift_lines(Depth::Shallower),
        }
        Taken::Editor
    }

    /// どの選択も `motion` へ動かす。上下は、保つ見た目の列（続けて動く間は、主の選択で最初に押したときの列）にかかる字の
    /// 前へ
    fn move_each(&mut self, motion: EditingMotion, moved: Moved) {
        let tab_width = self.keys.settings().tab_width;
        let page = self.screen.viewport.page_lines.max(1);
        let primary = self.buffer.selections().primary();
        let from = |selection: Selection| match moved {
            Moved::Head => selection.head(),
            Moved::Cursor => selection.start(),
        };
        let text = VimText::new(self.buffer.text());
        let kept = match &self.keys {
            Keys::Vim(vim) => vim.column,
            Keys::Plain(plain) => plain.column.map(DisplayColumn::At),
        };
        let column = motion.is_vertical().then(|| {
            kept.unwrap_or_else(|| DisplayColumn::At(text.display_column(from(primary), tab_width)))
        });
        let to = |at: usize, column: Option<DisplayColumn>| match motion {
            EditingMotion::Left => text.previous(at),
            EditingMotion::Right => text.next(at),
            EditingMotion::Up
            | EditingMotion::Down
            | EditingMotion::PageUp
            | EditingMotion::PageDown => vertical(&text, at, motion, page, column, tab_width),
            EditingMotion::WordStart => word_start_before(&text, at),
            EditingMotion::WordEnd => word_end_after(&text, at),
            EditingMotion::LineStart => text.line_range(text.line_of(at)).start,
            EditingMotion::LineEnd => text.line_range(text.line_of(at)).end,
            EditingMotion::TextStart => 0,
            EditingMotion::TextEnd => text.len(),
        };
        let selections = self.buffer.selections().map(|selection| {
            let to = to(from(selection), column.filter(|_| selection == primary));
            match moved {
                Moved::Head => Selection::new(selection.anchor(), to),
                Moved::Cursor => Selection::cursor(to),
            }
        });
        // 打つモードと、そこで作った選択の間だけなので、コマンドラインを閉じる頼みは出ない
        self.place(&selections);
        if let Some(column) = column {
            match (&mut self.keys, column) {
                (Keys::Vim(vim), column) => vim.keep_column(column),
                (Keys::Plain(plain), DisplayColumn::At(column)) => plain.column = Some(column),
                (Keys::Plain(_), DisplayColumn::End) => {}
            }
        }
    }

    /// 選択のかかる行（範囲のない選択はカーソルの行。選択の終わりが行頭でも、その行を含める）の頭に字下げの幅の空白を
    /// 入れるか、頭から消す（その幅の空白で始まる行だけ）。どの選択も、編集に合わせて動かす
    fn shift_lines(&mut self, depth: Depth) {
        let width = self.keys.settings().shift_width.get();
        let text = VimText::new(self.buffer.text());
        let lines: BTreeSet<usize> = self
            .buffer
            .selections()
            .as_slice()
            .iter()
            .flat_map(|selection| text.line_of(selection.start())..=text.line_of(selection.end()))
            .collect();
        let indent = " ".repeat(width);
        // 後ろの行から当てる（前の行の位置はずれない）
        let edits: Vec<Edit> = lines
            .into_iter()
            .rev()
            .filter_map(|line| {
                let start = text.line_range(line).start;
                match depth {
                    Depth::Deeper => Some(Edit::new(start..start, indent.as_str())),
                    Depth::Shallower => (0..width)
                        .all(|column| text.char_at(start + column) == Some(' '))
                        .then(|| Edit::new(start..start + width, "")),
                }
            })
            .collect();
        if edits.is_empty() {
            return;
        }
        let after = self.buffer.selections().map(|selection| {
            Selection::new(
                shifted(selection.anchor(), &edits, width),
                shifted(selection.head(), &edits, width),
            )
        });
        self.edit(|buffer| match buffer.edit(edits.clone(), &after) {
            Ok(()) => edits,
            Err(_) => Vec::new(),
        });
    }
}

/// 字下げを幅 `width` だけ変える編集 `edits` を当てたあとの、位置 `at`（消した字下げの中なら、行頭へ）
fn shifted(at: usize, edits: &[Edit], width: usize) -> usize {
    edits.iter().fold(at, |moved, edit| {
        if edit.range.is_empty() {
            moved + if edit.range.start <= at { width } else { 0 }
        } else {
            moved - (edit.range.end.min(at) - edit.range.start.min(at))
        }
    })
}
