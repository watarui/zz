//! 編集のキー: 文書の画面では上流のエディタコンポーネントが受けていた OS の編集のキー（矢印・語ごと・行頭と行末・
//! テキストの頭と終わり・ページの上下への移動と、その Shift の組で選択を広げること、1 文字・語ごと・行頭まで・
//! 行末までを消すこと、Shift-Enter の改行、字下げ）を、OS ごとの表（[`EditingKey::of`]）で操作に直し、画面のない
//! エディタのどの選択にも当てる。
//!
//! 表を引くのは Shell（押したキーを [`Key`] と押していた修飾キーの組 [`Held`] に直してから）。当てるのは、エディタと
//! して直に打つ状態（Vim を切っているか、Insert・置換モード。[`HeadlessEditor::typing_directly`]）の間だけ。文書の
//! 画面では、ほかのモードの間はエディタコンポーネントにフォーカスがなく、これらのキーは効かない。Vim に渡るキーは、
//! Vim が受けなかったときだけ当てる（[`HeadlessEditor::press_with`]）。Vim に渡らないキー（Option・Alt の組・Home・
//! End など）は [`HeadlessEditor::type_editing_key`] で当てる。
//!
//! 表に入れないもの: zz がアプリのコマンドとして持つキー（コピー・切り取り・貼り付け・すべてを選ぶ・元に戻す・
//! やり直す・検索・置換）と、カーソルを上下に足すキー・OS の文字の一覧を出すキー・コードの操作のキー。
//!
//! 語の境目は、Vim の単語の移動と同じ文字の種類（`CharClass`。英数字・記号・ひらがな・カタカナ・漢字・空白）で
//! 決める。上流は Unicode の語の境目（UAX #29）で決めるので、記号と日本語の語の切れ目は文書の画面と違う。

use std::collections::BTreeSet;
use std::ops::Range;

use super::{Editing, Erasing, HeadlessEditor, Pressed, Taken};
use crate::config::TabWidth;
use crate::key::{Key, Millis};
use crate::text::{Edit, RopeText, Selection};
use crate::transform::lists::Depth;
use crate::vim::VimEffect;
use crate::vim::text::{CharClass, DisplayColumn, VimText};

/// 編集のキーの表を引く OS（上流のエディタコンポーネントの割り当ては、macOS と Linux で違う）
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

    /// エディタの打鍵の矢印・Home・End（[`HeadlessEditor::type_in_editor`] が受けるキー）の動かす先
    pub(super) const fn of_arrow(key: Key) -> Option<Self> {
        match key {
            Key::Left => Some(Self::Left),
            Key::Right => Some(Self::Right),
            Key::Up => Some(Self::Up),
            Key::Down => Some(Self::Down),
            Key::Home => Some(Self::LineStart),
            Key::End => Some(Self::LineEnd),
            _ => None,
        }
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
    /// OS `os` で、`key` を `held` の修飾キーと押したときの操作（上流のエディタコンポーネントの割り当てと、zz が
    /// macOS の文字入力に足した Emacs 風のキー）。表になければ `None`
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

    /// 上下の保ちたい列を覚えたままにするか（上下に動く操作だけ）
    pub(super) const fn keeps_column(self) -> bool {
        match self {
            Self::Move(motion) | Self::Select(motion) => motion.is_vertical(),
            Self::Erase(_) | Self::Newline | Self::Indent | Self::Outdent => false,
        }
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

/// 動かすのは選択のどちらの端か
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Moved {
    /// 選択をカーソルにして、選択の頭から動かす（Vim のエディタの打鍵と同じ）
    Cursor,
    /// 動く側の端（`head`）だけを動かして、選択を広げる
    Head,
}

impl Erasure {
    /// 選択 `selection` で押したときに消す範囲
    fn range(self, text: &RopeText, selection: Selection) -> Range<usize> {
        match self {
            Self::PreviousChar => return Erasing::Backward.range(text, selection),
            Self::NextChar => return Erasing::Forward.range(text, selection),
            _ if !selection.is_empty() => return selection.range(),
            _ => {}
        }
        let text = VimText::new(text);
        let at = selection.head();
        match self {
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
                let start = text.line_range(text.line(at)).start;
                if start == at {
                    text.previous(at)..at
                } else {
                    start..at
                }
            }
            Self::LineEnd => {
                let end = text.line_range(text.line(at)).end;
                if end == at {
                    at..text.next(at).min(text.len())
                } else {
                    at..end
                }
            }
            Self::PreviousChar | Self::NextChar => at..at,
        }
    }
}

/// 語の境目で飛ばす空白か（空白・改行・テキストの終わり）
fn is_blank(class: CharClass) -> bool {
    matches!(class, CharClass::Blank | CharClass::Newline)
}

/// `at` の前の語の頭: 前の空白と改行を飛ばし、その前の同じ種類の文字の並びの頭（テキストの頭で止まる）
fn word_start_before(text: &VimText<'_, RopeText>, mut at: usize) -> usize {
    while at > 0 && is_blank(text.class(text.previous(at))) {
        at = text.previous(at);
    }
    if at == 0 {
        return 0;
    }
    let class = text.class(text.previous(at));
    while at > 0 && text.class(text.previous(at)) == class {
        at = text.previous(at);
    }
    at
}

/// `at` の次の語の終わり: 後ろの空白と改行を飛ばし、その後ろの同じ種類の文字の並びの終わり（テキストの終わりで
/// 止まる）
fn word_end_after(text: &VimText<'_, RopeText>, mut at: usize) -> usize {
    let end = text.len();
    while at < end && is_blank(text.class(at)) {
        at = text.next(at);
    }
    if at >= end {
        return end;
    }
    let class = text.class(at);
    while at < end && text.class(at) == class {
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
    column: Option<usize>,
    tab_width: TabWidth,
) -> usize {
    let line = text.line(at);
    let last = text.raw_last_line();
    let target = match motion {
        EditingMotion::Up => line.checked_sub(1),
        EditingMotion::Down => Some(line + 1).filter(|&next| next <= last),
        EditingMotion::PageUp => (line > 0).then(|| line.saturating_sub(page)),
        EditingMotion::PageDown => (line < last).then(|| line.saturating_add(page).min(last)),
        _ => None,
    };
    let column = column.unwrap_or_else(|| text.display_column(at, tab_width));
    target.map_or(at, |target| {
        text.display_offset(target, DisplayColumn::At(column), tab_width)
    })
}

impl HeadlessEditor {
    /// Vim に渡らない編集のキー `key`（Option・Alt の組・Home・End など。表は [`EditingKey::of`]）を押す: エディタと
    /// して直に打つ状態（[`Self::typing_directly`]）なら当てる。ほかのモード（Normal・Visual・コマンドライン）では
    /// 何もしない（[`Taken::Nobody`]）。テキストを変える操作を止めていれば [`Taken::Blocked`]。IME の変換中なら、
    /// 先に確定する。返すのは、当てなかった依頼
    pub fn type_editing_key(&mut self, key: EditingKey) -> Pressed {
        let mut requests = self.finish_composition(Millis::default());
        let taken = if self.typing_directly() {
            self.apply_editing_key(key, &mut requests)
        } else {
            Taken::Nobody
        };
        if !key.keeps_column() {
            self.arrow_column = None;
        }
        Pressed { taken, requests }
    }

    /// 編集のキーを当てる（エディタとして直に打つ状態のとき）。移動と選択は、主の選択が動いたら打つモードの元に
    /// 戻す段を切って Vim に知らせる（矢印と同じ）。消す・改行・字下げは、どの選択にも当てる 1 回の編集で、段は
    /// 切らない（Backspace と同じ）。当てなかった依頼は `requests` に足す
    pub(super) fn apply_editing_key(
        &mut self,
        key: EditingKey,
        requests: &mut Vec<VimEffect>,
    ) -> Taken {
        if key.edits() && self.editing == Editing::Blocked {
            return Taken::Blocked;
        }
        match key {
            EditingKey::Move(motion) => self.move_each(motion, Moved::Cursor, requests),
            EditingKey::Select(motion) => self.move_each(motion, Moved::Head, requests),
            EditingKey::Erase(erasure) => {
                self.edit_each(|text, selection| Edit::new(erasure.range(text, selection), ""));
            }
            EditingKey::Newline => self.edit_each(|text, selection| {
                let text = VimText::new(text);
                let indent = text.indentation(text.line(selection.start()));
                Edit::new(selection.range(), format!("\n{indent}"))
            }),
            EditingKey::Indent => self.shift_lines(Depth::Deeper),
            EditingKey::Outdent => self.shift_lines(Depth::Shallower),
        }
        Taken::Editor
    }

    /// エディタの打鍵の移動で、どの選択も `motion` へ動かす（`moved` が [`Moved::Head`] なら、動く側の端だけを動かして
    /// 選択を広げる）。上下は、保ちたい見た目の列（全角は 2 列、タブは字下げの幅の倍数の列まで）にかかる字の前
    /// （行が短ければ行末。保ちたい列は、続けて押す間は主の選択で最初に押したときの列）。[`Moved::Cursor`] は、選択の
    /// 頭（Vim のエディタの打鍵と同じ）から動かす。主の選択が動いたら、Shell と同じく打つモードの元に戻す段を切り、
    /// Vim に知らせる
    pub(super) fn move_each(
        &mut self,
        motion: EditingMotion,
        moved: Moved,
        requests: &mut Vec<VimEffect>,
    ) {
        self.settle_form();
        let tab_width = self.vim.settings.shift_width;
        let page = self.viewport.page_lines.max(1);
        let from = self.selection().start;
        let primary_head = self.buffer.selections().primary().head();
        let column = self.arrow_column;
        let moved_to = {
            let text = VimText::new(self.buffer.text());
            let to = |at: usize, column: Option<usize>| match motion {
                EditingMotion::Left => text.previous(at),
                EditingMotion::Right => text.next(at).min(text.len()),
                EditingMotion::Up
                | EditingMotion::Down
                | EditingMotion::PageUp
                | EditingMotion::PageDown => vertical(&text, at, motion, page, column, tab_width),
                EditingMotion::WordStart => word_start_before(&text, at),
                EditingMotion::WordEnd => word_end_after(&text, at),
                EditingMotion::LineStart => text.line_range(text.line(at)).start,
                EditingMotion::LineEnd => text.line_range(text.line(at)).end,
                EditingMotion::TextStart => 0,
                EditingMotion::TextEnd => text.len(),
            };
            self.buffer.selections().map(|selection| {
                let primary = selection.head() == primary_head;
                let column = column.filter(|_| primary);
                match moved {
                    Moved::Head => Selection::new(selection.anchor(), to(selection.head(), column)),
                    Moved::Cursor => Selection::cursor(to(selection.start(), column)),
                }
            })
        };
        if motion.is_vertical() {
            let text = VimText::new(self.buffer.text());
            let at = match moved {
                Moved::Head => primary_head,
                Moved::Cursor => from,
            };
            self.arrow_column = Some(column.unwrap_or_else(|| text.display_column(at, tab_width)));
        }
        let to = moved_to.primary().start();
        self.place(&moved_to);
        if to != from {
            self.cut_typing_step(from, requests);
        }
    }

    /// 選択のかかる行（範囲のない選択はカーソルの行。選択の終わりが行頭でも、その行を含める）の頭に字下げの幅の
    /// 空白を入れる（[`Depth::Deeper`]）か、頭から消す（[`Depth::Shallower`]。その幅の空白で始まる行だけ）。どの
    /// 選択も、編集に合わせて動かす（消した字下げの中にあった端は、行頭へ）。1 回の編集として記録する。変える行が
    /// なければ何もしない
    fn shift_lines(&mut self, depth: Depth) {
        self.settle_form();
        let width = self.vim.settings.shift_width.get();
        let indent = " ".repeat(width);
        let edits: Vec<Edit> = {
            let text = VimText::new(self.buffer.text());
            let lines: BTreeSet<usize> = self
                .buffer
                .selections()
                .as_slice()
                .iter()
                .flat_map(|selection| text.line(selection.start())..=text.line(selection.end()))
                .collect();
            lines
                .into_iter()
                .filter_map(|line| {
                    let start = text.line_range(line).start;
                    match depth {
                        Depth::Deeper => Some(Edit::new(start..start, indent.as_str())),
                        Depth::Shallower => (0..width)
                            .all(|column| text.char_at(start + column) == Some(' '))
                            .then(|| Edit::new(start..start + width, "")),
                    }
                })
                .collect()
        };
        if edits.is_empty() {
            return;
        }
        // 編集の前の位置 `at` の、編集のあとの位置
        let shifted = |at: usize| match depth {
            Depth::Deeper => {
                at + width * edits.iter().filter(|edit| edit.range.start <= at).count()
            }
            Depth::Shallower => {
                at - edits
                    .iter()
                    .map(|edit| edit.range.end.min(at) - edit.range.start.min(at))
                    .sum::<usize>()
            }
        };
        let after = self.buffer.selections().map(|selection| {
            Selection::new(shifted(selection.anchor()), shifted(selection.head()))
        });
        // 後ろの行から当てる（前の行の位置はずれない）。どれもテキストの中の行頭の空白なので、外れることはない
        // （外れたら何も変えない）
        let _ = self.buffer.edit(edits.into_iter().rev().collect(), &after);
    }
}
