//! 打つモード（Insert と Replace）のキーを当てる（[`typed`]）。
//!
//! 打つモードのキーも、Normal のコマンドと同じく、Vim とテキストを読むだけで [`Step`] を返す。キーは全部の
//! カーソルに同じ関数で当て（[`each`]）、カーソルごとの編集と、当てたあとの全部のカーソルを返す。`.` とマクロは
//! 打ったキーを覚えて打ち直すので、キーを当てた `Step` は、そのキーを打つモードの記録に足す（[`Remember::Key`]）。
//!
//! 入り方は `insert/enter.rs`、抜け方（Esc・`jk`・`Ctrl-O`）と入力の区切り方は `insert/leave.rs`、Replace の
//! キーは `replace` にある。

mod enter;
mod leave;

use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation as _;

use super::command::{Command, CommandKind, RegisterName, WordKind};
use super::parse::typing_alias;
use super::queue::Source;
use super::state::{Awaiting, Caret, Typing, TypingKind, Vim};
use super::step::{Change, Failed, Place, Remember, Seam, Step};
use super::text::{CharClass, DisplayColumn, VimText};
use crate::config::TabWidth;
use crate::key::{Key, KeyInput, Modifier};
use crate::layout::cells::grapheme_cells;
use crate::text::{Edit, RopeText};
use crate::transform::lists::{Around, Lists};

pub(super) use enter::rejoined;
pub(super) use leave::{Leave, cut, cut_change};

/// `jk` の 2 文字目を待つ時間（ミリ秒）
pub const ESCAPE_TIMEOUT_MS: u64 = 200;

/// 打つモードで読み替えたキー
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum TypingKey {
    Char(char),
    Enter,
    Tab,
    ShiftTab,
    Backspace,
    Delete,
    Escape,
    /// Ctrl と文字（`Ctrl-W` `Ctrl-U` `Ctrl-T` `Ctrl-D` `Ctrl-Y` `Ctrl-R` `Ctrl-O`）
    Control(char),
    Arrow(Arrow),
}

/// カーソルを動かすキー
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Arrow {
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
}

/// `Ctrl-W` と `Ctrl-U` で消すもの
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Erase {
    /// カーソルの前の空白と、その前の 1 語
    Word,
    /// 行頭まで（字下げの後ろにいれば字下げは残す）
    Line,
}

/// キーを読み替える。打つモードのキーでなければ `None`（Cmd の付いたキー・表にない Ctrl のキーなど）。
/// `Ctrl-H` は Backspace、`Ctrl-M` `Ctrl-J` は Enter、`Ctrl-I` は Tab、`Ctrl-[` `Ctrl-C` は Esc（Neovim と同じ）
const fn read(key: KeyInput) -> Option<TypingKey> {
    if let (Key::Char(ch), Modifier::Control) = (key.key, key.modifier)
        && let Some(alias) = typing_alias(ch)
    {
        return read(KeyInput::plain(alias, key.at));
    }
    Some(match (key.key, key.modifier) {
        (_, Modifier::Primary) => return None,
        (Key::Escape, _) | (Key::Char('[' | 'c'), Modifier::Control) => TypingKey::Escape,
        (Key::Backspace, Modifier::None) => TypingKey::Backspace,
        (Key::Enter, Modifier::None | Modifier::Shift) => TypingKey::Enter,
        (Key::Tab, Modifier::None) => TypingKey::Tab,
        (Key::Tab, Modifier::Shift) => TypingKey::ShiftTab,
        (Key::Delete, Modifier::None) => TypingKey::Delete,
        (Key::Char(ch @ ('w' | 'u' | 't' | 'd' | 'y' | 'r' | 'o')), Modifier::Control) => {
            TypingKey::Control(ch)
        }
        (Key::Char(ch), Modifier::None) => TypingKey::Char(ch),
        (Key::Left, Modifier::None) => TypingKey::Arrow(Arrow::Left),
        (Key::Right, Modifier::None) => TypingKey::Arrow(Arrow::Right),
        (Key::Up, Modifier::None) => TypingKey::Arrow(Arrow::Up),
        (Key::Down, Modifier::None) => TypingKey::Arrow(Arrow::Down),
        (Key::Home, Modifier::None) => TypingKey::Arrow(Arrow::Home),
        (Key::End, Modifier::None) => TypingKey::Arrow(Arrow::End),
        _ => return None,
    })
}

/// 打つモードのキーを 1 つ当てる。Vim のキーでなければ `None`（呼ぶ側が当てる）。`jk` などの抜ける 2 文字は、押した
/// キーだけで読む（`source`。`:norm` とマクロの `jk` は文字のまま打つ）
pub(super) fn typed(
    vim: &Vim,
    typing: &Typing,
    key: KeyInput,
    source: Source,
    text: &RopeText,
) -> Option<Step> {
    let text = VimText::new(text);
    let keyed = Keyed {
        vim,
        typing,
        text: &text,
        key,
    };
    if matches!(typing.awaiting, Awaiting::Register | Awaiting::RegisterName) {
        return Some(keyed.register());
    }
    let read = read(key)?;
    if let (Awaiting::Escape(first, at), TypingKey::Char(second)) = (typing.awaiting, read)
        && source == Source::Pressed
        && key.at.0.saturating_sub(at.0) <= ESCAPE_TIMEOUT_MS
        && vim.settings.escapes(first, second)
    {
        return Some(keyed.leave(Leave::Sequence));
    }
    match &typing.kind {
        TypingKind::Insert => keyed.insert_key(read),
        TypingKind::Replace(replaced) => keyed.replace_key(read, replaced),
    }
}

/// カーソル 1 つに当てた結果: 編集（当てる前のテキストの位置）と、その編集だけを当てたテキストでのカーソル
pub(super) struct Edited {
    pub edit: Option<Edit>,
    pub caret: Caret,
}

impl Edited {
    /// 編集のないカーソル
    pub(super) const fn to(caret: Caret) -> Self {
        Self { edit: None, caret }
    }
}

/// 全部のカーソル（主のカーソルが先）に `f` を当てる。返すのは編集と、全部を当てたあとのカーソル（主のカーソルが
/// 先。同じ位置のカーソルは 1 つにする）。
///
/// 同じ行のカーソルが同じ編集を作ったら（行を丸ごと置き換える `Ctrl-T` `Ctrl-D` とリストの置き換え）、1 度だけ
/// 当てる。消す範囲が重なったら（`Ctrl-W` `Ctrl-U`）1 つにまとめ、カーソルをまとめた範囲の頭に置く。ほかの編集が
/// 前のカーソルの編集と重なったら、その編集は当てず、カーソルを前の編集の後ろに置く
pub(super) fn each(
    carets: &[Caret],
    mut f: impl FnMut(Caret) -> Edited,
) -> (Vec<Edit>, Vec<Caret>) {
    let mut edited: Vec<(usize, Edited)> =
        carets.iter().map(|&caret| f(caret)).enumerate().collect();
    edited.sort_by_key(|(_, edited)| {
        edited
            .edit
            .as_ref()
            .map_or(edited.caret.at, |edit| edit.range.start)
    });
    let mut edits: Vec<Edit> = Vec::new();
    // 当てた編集で伸び縮みした長さの合計と、最後に当てた編集の前までの合計
    let (mut shift, mut before) = (0isize, 0isize);
    for (_, edited) in &mut edited {
        let mut base = shift;
        let Some(edit) = edited.edit.take() else {
            // 編集のないカーソルが前の編集の中にあれば、置き換えた頭へ
            if let Some(last) = edits.last()
                && last.range.contains(&edited.caret.at)
            {
                edited.caret = Caret::at(last.range.start);
                base = before;
            }
            edited.caret = shift_caret(edited.caret, base);
            continue;
        };
        match edits.last_mut() {
            Some(last) if edit == *last => base = before,
            Some(last)
                if edit.range.start < last.range.end
                    && edit.text.is_empty()
                    && last.text.is_empty() =>
            {
                last.range.end = last.range.end.max(edit.range.end);
                shift = before - signed(last.range.len());
                edited.caret = Caret::at(last.range.start);
                base = before;
            }
            Some(last) if edit.range.start < last.range.end => {
                edited.caret = Caret::at(last.range.end);
            }
            _ => {
                before = shift;
                base = before;
                shift += signed(edit.text.len()) - signed(edit.range.len());
                edits.push(edit);
            }
        }
        edited.caret = shift_caret(edited.caret, base);
    }
    edited.sort_by_key(|&(index, _)| index);
    let mut carets: Vec<Caret> = Vec::with_capacity(edited.len());
    for (_, edited) in edited {
        if carets.iter().all(|caret| caret.at != edited.caret.at) {
            carets.push(edited.caret);
        }
    }
    (edits, carets)
}

/// カーソルの位置を `shift` だけずらす
fn shift_caret(caret: Caret, shift: isize) -> Caret {
    let shifted = |at: usize| at.saturating_add_signed(shift);
    Caret {
        at: shifted(caret.at),
        start: shifted(caret.start),
        blank: caret.blank.map(shifted),
    }
}

/// 行頭から始まる `text` の見た目の幅
pub(super) fn display_width(text: &str, tab_width: TabWidth) -> usize {
    text.graphemes(true).fold(0, |column, grapheme| {
        column + grapheme_cells(grapheme, column, tab_width)
    })
}

fn signed(length: usize) -> isize {
    isize::try_from(length).unwrap_or(isize::MAX)
}

/// `replaced` を長さ `inserted` の文字列に置き換えたあとの、覚えていた位置。置き換えより後ろなら伸び縮みの分だけ
/// ずらし、置き換えた中なら置き換えの頭へ寄せる
pub(super) const fn shifted(position: usize, replaced: &Range<usize>, inserted: usize) -> usize {
    if position <= replaced.start {
        position
    } else if position >= replaced.end {
        position - (replaced.end - replaced.start) + inserted
    } else {
        replaced.start
    }
}

/// `Ctrl-W` `Ctrl-U` で消す範囲（Neovim の 'backspace' の既定 `indent,eol,start`）。行頭なら前の行の改行を消し、
/// 1 文字ずつ前へ消していき、入力の始まり（`start`）に着いたら 1 度止まる
pub(super) fn erased(
    text: &VimText<'_, RopeText>,
    cursor: usize,
    start: usize,
    erase: Erase,
) -> Option<Range<usize>> {
    let line = text.line_of(cursor);
    let line_start = text.line_range(line).start;
    if cursor == line_start {
        return (cursor > 0).then(|| text.previous(cursor)..cursor);
    }
    let min = match erase {
        Erase::Line if text.indent_end(line) < cursor => text.indent_end(line),
        Erase::Line | Erase::Word => line_start,
    };
    // `Word` は、空白を消している間は `None`、語に入ったらその文字の種類
    let mut word: Option<CharClass> = None;
    let mut at = cursor;
    loop {
        let previous = text.previous(at);
        if erase == Erase::Word {
            let class = text.word_class(previous, WordKind::Word);
            match word {
                None if class != CharClass::Blank => word = Some(class),
                Some(current) if class != current => break,
                _ => {}
            }
        }
        at = previous;
        if at <= min || at == start {
            break;
        }
    }
    (at < cursor).then_some(at..cursor)
}

/// 何も打っていない空白（自動の字下げ・矩形の `A` で埋めた空白）に何も打たずに抜けたら消す範囲。カーソルが
/// 行末にあって、空白の頭からカーソルまでが空白だけのとき
pub(super) fn untouched(text: &VimText<'_, RopeText>, caret: Caret) -> Option<Range<usize>> {
    let range = text.line_range(text.line_of(caret.at));
    untouched_before(text, caret).filter(|_| caret.at == range.end)
}

/// 改行したら消す、何も打っていない空白の範囲（空白の頭からカーソルまで）。カーソルの後ろは次の行へ移るので、
/// 行末でなくてもよい
pub(super) fn untouched_before(text: &VimText<'_, RopeText>, caret: Caret) -> Option<Range<usize>> {
    let blank = caret.blank?;
    let range = text.line_range(text.line_of(caret.at));
    let blanks = text.substring(blank.min(caret.at)..caret.at);
    (blank >= range.start && blank < caret.at && blanks.chars().all(|ch| ch == ' ' || ch == '\t'))
        .then_some(blank..caret.at)
}

/// 行 `line`（中身は `content`）に当てる Markdown のリストの決まり（コードブロックの中なら切る）と、行のまわり
/// （上は近い行から）
pub(super) fn lists_at<'t>(
    vim: &Vim,
    text: &'t VimText<'_, RopeText>,
    line: usize,
    content: &str,
) -> (
    Lists,
    Around<impl Iterator<Item = String> + 't, impl Iterator<Item = String> + 't>,
) {
    let above = move || (0..line).rev().map(move |above| text.line_text(above));
    let lists = vim.settings.lists.at(content, above());
    let around = Around {
        above: above(),
        below: (line + 1..=text.last_line()).map(move |below| text.line_text(below)),
    };
    (lists, around)
}

impl Caret {
    /// 入力をここから始めるカーソル
    pub(super) const fn at(at: usize) -> Self {
        Self {
            at,
            start: at,
            blank: None,
        }
    }
}

/// 打つモードのキー 1 つを当てるときに読むもの
pub(super) struct Keyed<'a> {
    pub vim: &'a Vim,
    pub typing: &'a Typing,
    pub text: &'a VimText<'a, RopeText>,
    pub key: KeyInput,
}

impl Keyed<'_> {
    /// 全部のカーソル（主のカーソルが先）
    fn carets(&self) -> Vec<Caret> {
        self.typing.carets(self.vim.cursor)
    }

    /// 打つモードのまま、`edits` を当てて `carets`（主のカーソルが先）に置く。何も変えず主のカーソルも動かない
    /// キー（消せない BS、写すもののない `Ctrl-Y`、動けない矢印、`Ctrl-R` のあとの空のレジスタ）は、保ちたい列を
    /// 残す（Neovim と同じ）
    pub(super) fn stay(
        &self,
        edits: Vec<Edit>,
        carets: &[Caret],
        kind: TypingKind,
        awaiting: Awaiting,
    ) -> Step {
        let mut step = Step::stay(self.vim);
        step.change = Change::of(self.text, edits);
        step.typing(self.vim, kind, self.typing.command, carets, awaiting);
        if step.change == Change::None && step.place == Place::At(self.vim.cursor) {
            step.column = self.vim.column;
        }
        step
    }

    /// 全部のカーソルに `f` を当て、このキーを打つモードの記録に足す
    fn typing(&self, f: impl FnMut(Caret) -> Edited) -> Step {
        let (edits, carets) = each(&self.carets(), f);
        let mut step = self.stay(edits, &carets, self.typing.kind.clone(), Awaiting::Nothing);
        step.remember.push(Remember::Key(self.key));
        step
    }

    /// 前を消すキー（BS・`Ctrl-W`・`Ctrl-U`）: 何も消せなかったら（テキストの頭）、記録に足さない（Neovim と同じ）
    fn erasing(&self, f: impl FnMut(Caret) -> Edited) -> Step {
        let mut step = self.typing(f);
        if step.change == Change::None {
            step.remember.clear();
        }
        step
    }

    fn insert_key(&self, read: TypingKey) -> Option<Step> {
        Some(match read {
            TypingKey::Escape => self.leave(Leave::Escape),
            TypingKey::Control('o') => self.leave(Leave::Pause),
            TypingKey::Control('r') => self.stay(
                Vec::new(),
                &self.carets(),
                self.typing.kind.clone(),
                Awaiting::Register,
            ),
            TypingKey::Arrow(arrow) => self.arrow(arrow),
            TypingKey::Char(ch) => self.insert_char(ch),
            TypingKey::Enter => self.typing(|caret| {
                self.list_edit(Key::Enter, Modifier::None, caret)
                    .unwrap_or_else(|| self.break_line(caret))
            }),
            TypingKey::Tab => self.typing(|caret| {
                self.list_edit(Key::Tab, Modifier::None, caret)
                    .unwrap_or_else(|| self.tab(caret))
            }),
            // リストの項目の行がなければ、アプリに任せる
            TypingKey::ShiftTab => {
                let mut edited: Vec<Option<Edited>> = self
                    .carets()
                    .into_iter()
                    .map(|caret| self.list_edit(Key::Tab, Modifier::Shift, caret))
                    .collect();
                if edited.iter().all(Option::is_none) {
                    return None;
                }
                edited.reverse();
                self.typing(|caret| edited.pop().flatten().unwrap_or(Edited::to(caret)))
            }
            TypingKey::Backspace => self.erasing(|caret| self.backspace(caret)),
            TypingKey::Delete => self.typing(|caret| self.delete(caret)),
            TypingKey::Control(ch @ ('w' | 'u')) => {
                let erase = if ch == 'w' { Erase::Word } else { Erase::Line };
                let mut step = self.erasing(|caret| self.erase(caret, erase));
                step.seam = Seam::Cut;
                step
            }
            TypingKey::Control(ch @ ('t' | 'd')) => {
                self.typing(|caret| self.shift(caret, ch == 't'))
            }
            TypingKey::Control('y') => self.typing(|caret| self.copy_above(caret)),
            TypingKey::Control(_) => return None,
        })
    }

    /// 文字を入れる。抜ける 2 文字の 1 文字目なら、2 文字目を待つ（何も打っていない空白は、まだ打ったことにしない）
    fn insert_char(&self, ch: char) -> Step {
        let starts = self.vim.settings.starts_escape(ch);
        let (edits, carets) = each(&self.carets(), |caret| Edited {
            edit: Some(Edit::new(caret.at..caret.at, ch.to_string())),
            caret: Caret {
                at: caret.at + ch.len_utf8(),
                blank: caret.blank.filter(|_| starts),
                ..caret
            },
        });
        let awaiting = if starts {
            Awaiting::Escape(ch, self.key.at)
        } else {
            Awaiting::Nothing
        };
        let mut step = self.stay(edits, &carets, TypingKind::Insert, awaiting);
        step.remember.push(Remember::Key(self.key));
        step
    }

    /// 字下げの中の BS が戻る所: ずらす幅の倍数の列（Neovim の 'smarttab'）と、その列まで戻る位置。字下げの中で
    /// なければ `None`
    pub(super) fn indent_stop(&self, at: usize) -> Option<(usize, usize)> {
        let text = self.text;
        let line_start = text.line_range(text.line_of(at)).start;
        let in_indent = at > line_start
            && text
                .substring(line_start..at)
                .chars()
                .all(|ch| matches!(ch, ' ' | '\t'));
        if !in_indent {
            return None;
        }
        let tab_width = self.vim.settings.tab_width;
        let width = self.vim.settings.shift_width.get();
        let target = (text.display_column(at, tab_width) - 1) / width * width;
        let mut from = at;
        while from > line_start && text.display_column(from, tab_width) > target {
            from = text.previous(from);
        }
        Some((from, target))
    }

    /// Enter: カーソルの後ろの空白を消して改行し、カーソルより前の字下げを入れる。何も打っていない字下げは消す
    pub(super) fn break_line(&self, caret: Caret) -> Edited {
        let text = self.text;
        let line = text.line_of(caret.at);
        // 字下げは、カーソルより前の部分の字下げ（字下げの中で改行したら、カーソルまでの空白。Neovim と同じ）
        let before = text.substring(text.line_range(line).start..caret.at);
        let indent = &before[..before.len() - before.trim_start_matches([' ', '\t']).len()];
        let indent = self.vim.settings.auto_indent(indent.to_string());
        let from = untouched_before(text, caret).map_or(caret.at, |range| range.start);
        let rest = text.substring(caret.at..text.line_range(line).end);
        let to = caret.at + rest.len() - rest.trim_start_matches([' ', '\t']).len();
        let inserted = format!("\n{indent}");
        Edited {
            caret: Caret {
                at: from + inserted.len(),
                start: caret.start.min(from),
                blank: Some(from + 1),
            },
            edit: Some(Edit::new(from..to, inserted)),
        }
    }

    /// Tab: 設定のとおりに、次の字下げの幅の倍数の列まで空白か、タブを入れる
    fn tab(&self, caret: Caret) -> Edited {
        let settings = &self.vim.settings;
        let inserted = settings.tab_text(self.text.display_column(caret.at, settings.tab_width));
        Edited {
            caret: Caret {
                at: caret.at + inserted.len(),
                blank: None,
                ..caret
            },
            edit: Some(Edit::new(caret.at..caret.at, inserted)),
        }
    }

    /// Markdown のリストの項目の行なら、Enter・Tab・Shift-Tab の置き換え（[`Lists::key_edit`]）
    fn list_edit(&self, key: Key, modifier: Modifier, caret: Caret) -> Option<Edited> {
        if self.vim.settings.lists == Lists::Off {
            return None;
        }
        let text = self.text;
        let line = text.line_of(caret.at);
        let range = text.line_range(line);
        let content = text.line_text(line);
        let (lists, around) = lists_at(self.vim, text, line, &content);
        let edit = lists.key_edit(
            key,
            modifier,
            &content,
            caret.at - range.start,
            around,
            self.vim.settings.shift_width,
        )?;
        let replaced = range.start + edit.range.start..range.start + edit.range.end;
        Some(Edited {
            caret: Caret {
                at: range.start + edit.cursor,
                start: shifted(caret.start, &replaced, edit.text.len()),
                blank: None,
            },
            edit: Some(Edit::new(replaced, edit.text)),
        })
    }

    /// Backspace: 1 文字消す（行頭なら前の行とつなぐ）。字下げの中なら、1 つ前の字下げの幅の倍数の列まで消す
    /// （Neovim の 'smarttab'。タブを消して行き過ぎたら空白で埋める）。何も打っていない字下げを行頭まで消したら、
    /// そのあと `Ctrl-T` で入れた字下げは打ったものになる（Neovim と同じ）
    fn backspace(&self, caret: Caret) -> Edited {
        let text = self.text;
        if caret.at == 0 {
            return Edited::to(caret);
        }
        if let Some((from, target)) = self.indent_stop(caret.at) {
            let tab_width = self.vim.settings.tab_width;
            let fill = " ".repeat(target.saturating_sub(text.display_column(from, tab_width)));
            let at = from + fill.len();
            let line_start = text.line_range(text.line_of(at)).start;
            return Edited {
                caret: Caret {
                    at,
                    start: caret.start.min(at),
                    blank: caret.blank.filter(|_| at > line_start),
                },
                edit: Some(Edit::new(from..caret.at, fill)),
            };
        }
        let from = text.previous(caret.at);
        Edited {
            caret: Caret {
                at: from,
                start: caret.start.min(from),
                blank: None,
            },
            edit: Some(Edit::new(from..caret.at, "")),
        }
    }

    /// Delete: カーソルの文字を消す（最後の行の行末では、最後の改行を消さない）
    fn delete(&self, caret: Caret) -> Edited {
        let text = self.text;
        let line = text.line_of(caret.at);
        let end = if caret.at == text.line_range(line).end && line >= text.last_line() {
            caret.at
        } else {
            text.next(caret.at)
        };
        Edited {
            edit: Some(Edit::new(caret.at..end, "")),
            caret: Caret {
                blank: None,
                ..caret
            },
        }
    }

    /// `Ctrl-W` `Ctrl-U`（[`erased`]）。`o` `O` で開いた行の字下げの中では、入力の始まりで止まらない（自動の字下げも、
    /// 打った空白と同じに消す。Neovim は、開いた行の頭を入力の始まりにする）
    fn erase(&self, caret: Caret, erase: Erase) -> Edited {
        let opened = matches!(
            self.typing.command,
            Some(Command {
                kind: CommandKind::OpenLine(_),
                ..
            })
        );
        // 上の行とつないだあとは、元からあった文字の後ろが入力の始まりになる
        let in_indent = caret.start <= self.text.indent_end(self.text.line_of(caret.start));
        let start = if opened && in_indent { 0 } else { caret.start };
        match erased(self.text, caret.at, start, erase) {
            Some(range) => Edited {
                caret: Caret {
                    at: range.start,
                    start: caret.start.min(range.start),
                    blank: None,
                },
                edit: Some(Edit::new(range, "")),
            },
            None => Edited::to(caret),
        }
    }

    /// `Ctrl-T`（`deeper`）`Ctrl-D`: 行の字下げを 1 段ずらす（字下げの幅の倍数にそろえ、空白で入れ直す）。カーソルは
    /// 同じ文字の上に残り、字下げの中なら最初の空白でない文字までの列の差を保つ。行に空白でない文字があれば、
    /// 何も打っていない字下げは打ったものになる（空白だけの行なら、ずらした字下げもまだ打っていない。Neovim と同じ）
    fn shift(&self, caret: Caret, deeper: bool) -> Edited {
        let text = self.text;
        let tab_width = self.vim.settings.tab_width;
        let width = self.vim.settings.shift_width.get();
        let range = text.line_range(text.line_of(caret.at));
        let line = text.substring(range.clone());
        let display = |end: usize| display_width(line.get(..end).unwrap_or_default(), tab_width);
        let body = line.len() - line.trim_start_matches([' ', '\t']).len();
        let indent = display(body);
        let new_indent = if deeper {
            (indent / width + 1) * width
        } else {
            indent.saturating_sub(1) / width * width
        };
        // 行の中の位置を、字下げを替えたあとの位置へ（字下げの中なら、見た目の幅の差だけずらす）
        let moved = |offset: usize| {
            let column = offset - range.start;
            range.start
                + if column < body {
                    new_indent.saturating_sub(indent - display(column))
                } else {
                    column - body + new_indent
                }
        };
        let content = line.get(body..).unwrap_or_default();
        let new_line = format!("{}{content}", " ".repeat(new_indent));
        let at = moved(caret.at);
        // 入力の始まりも同じだけずらす（行頭のままのものと、前の行のものは動かさない。Neovim と同じ）
        let start = if caret.start > range.start && caret.start <= range.end {
            moved(caret.start).min(at)
        } else {
            caret.start
        };
        let blank = caret.blank.filter(|_| content.is_empty());
        Edited {
            caret: Caret { at, start, blank },
            edit: Some(Edit::new(range, new_line)),
        }
    }

    /// `Ctrl-Y`: 上の行の、同じ見た目の列にかかる文字を入れる（上の行がない・短いなら何もしない）
    fn copy_above(&self, caret: Caret) -> Edited {
        let text = self.text;
        let tab_width = self.vim.settings.tab_width;
        let Some(above) = text.line_of(caret.at).checked_sub(1) else {
            return Edited::to(caret);
        };
        let column = text.display_column(caret.at, tab_width);
        let at = text.display_offset(above, DisplayColumn::At(column), tab_width);
        if at >= text.line_range(above).end {
            return Edited::to(caret);
        }
        let copied = text.substring(at..text.next(at));
        Edited {
            caret: Caret {
                at: caret.at + copied.len(),
                blank: None,
                ..caret
            },
            edit: Some(Edit::new(caret.at..caret.at, copied)),
        }
    }

    /// 矢印・Home・End: 全部のカーソルを動かし、入力を区切る（[`cut`]）。動けなかった矢印は何もしない（Home と
    /// End は、動かなくても入力を区切る）
    pub(super) fn arrow(&self, arrow: Arrow) -> Step {
        let text = self.text;
        let tab_width = self.vim.settings.tab_width;
        let carets = self.carets();
        // 上下は、主のカーソルの保ちたい列（前の上下・Home・End で決めた列）へ動く
        let primary = carets.first().map_or(self.vim.cursor, |caret| caret.at);
        let kept = self
            .vim
            .column
            .unwrap_or_else(|| DisplayColumn::At(text.display_column(primary, tab_width)));
        let mut moved = false;
        let (edits, carets) = each(&carets, |caret| {
            let column = if caret.at == primary {
                kept
            } else {
                DisplayColumn::At(text.display_column(caret.at, tab_width))
            };
            let at = self.arrowed(arrow, caret.at, column);
            moved |= at != caret.at;
            self.moved_to(caret, at)
        });
        if !moved && matches!(arrow, Arrow::Left | Arrow::Right | Arrow::Up | Arrow::Down) {
            return self.stay(
                Vec::new(),
                &self.carets(),
                self.typing.kind.clone(),
                Awaiting::Nothing,
            );
        }
        let mut step = cut(self.vim, self.typing, text, edits, &carets);
        step.column = match arrow {
            Arrow::Up | Arrow::Down => Some(kept),
            Arrow::Home => Some(DisplayColumn::At(0)),
            Arrow::End => Some(DisplayColumn::End),
            Arrow::Left | Arrow::Right => None,
        };
        step
    }

    /// 矢印で `at` から動いた先（上下は見た目の列 `column` へ）。動けなければ `at`
    fn arrowed(&self, arrow: Arrow, at: usize, column: DisplayColumn) -> usize {
        let text = self.text;
        let tab_width = self.vim.settings.tab_width;
        let line = text.line_of(at);
        let range = text.line_range(line);
        match arrow {
            Arrow::Left if at > range.start => text.previous(at),
            Arrow::Right if at < range.end => text.next(at),
            Arrow::Up if line > 0 => text.display_offset(line - 1, column, tab_width),
            Arrow::Down if line < text.last_line() => {
                text.display_offset(line + 1, column, tab_width)
            }
            Arrow::Home => range.start,
            Arrow::End => range.end,
            Arrow::Left | Arrow::Right | Arrow::Up | Arrow::Down => at,
        }
    }

    /// `caret` を `at` へ動かす。何も打っていない字下げは、ほかの行へ動いたら消す（同じ行で動いたら、打ったもの
    /// として残す）
    fn moved_to(&self, caret: Caret, at: usize) -> Edited {
        let range = self.text.line_range(self.text.line_of(caret.at));
        match untouched(self.text, caret).filter(|_| !range.contains(&at) && at != range.end) {
            Some(blank) if at > caret.at => Edited {
                caret: Caret::at(at - blank.len()),
                edit: Some(Edit::new(blank, "")),
            },
            Some(blank) => Edited {
                caret: Caret::at(at),
                edit: Some(Edit::new(blank, "")),
            },
            None => Edited::to(Caret::at(at)),
        }
    }

    /// `Ctrl-R` のあとのキー: レジスタの中身を、そのまま 1 つの編集で入れる（どのレジスタも。改行のあとに字下げを
    /// 足さない）。`Ctrl-R` のすぐあとの `Ctrl-R` `Ctrl-O` `Ctrl-P` は読み捨てて、次のレジスタの名前を待つ
    /// （`Ctrl-R Ctrl-R a` も `Ctrl-R a` と同じに入れる）。ほかのキー（Esc も）は取りやめる
    fn register(&self) -> Step {
        let carets = self.carets();
        let kind = self.typing.kind.clone();
        let read = read(self.key);
        if let (Some(TypingKey::Control('r' | 'o' | 'p')), Awaiting::Register) =
            (read, self.typing.awaiting)
        {
            return self.stay(Vec::new(), &carets, kind, Awaiting::RegisterName);
        }
        let mut step = self.stay(Vec::new(), &carets, kind, Awaiting::Nothing);
        let Some(TypingKey::Char(name)) = read else {
            return step;
        };
        let Some(content) = self.register_text(name) else {
            step.result = Err(Failed);
            return step;
        };
        // 空のレジスタは何も入れない（自動の字下げも、まだ打っていないまま。Neovim と同じ）
        if content.is_empty() {
            return step;
        }
        self.paste(&carets, &content)
    }

    /// 中身をそのまま 1 つの編集で入れる（打つモードの記録には `Ctrl-R a` を足す。`.` はレジスタを読み直す）
    fn paste(&self, carets: &[Caret], content: &str) -> Step {
        let (edits, carets) = each(carets, |caret| Edited {
            edit: Some(Edit::new(caret.at..caret.at, content)),
            caret: Caret {
                at: caret.at + content.len(),
                blank: None,
                ..caret
            },
        });
        let mut step = self.stay(edits, &carets, self.typing.kind.clone(), Awaiting::Nothing);
        let control = KeyInput {
            modifier: Modifier::Control,
            ..KeyInput::plain(Key::Char('r'), self.key.at)
        };
        step.remember.extend([control, self.key].map(Remember::Key));
        step
    }

    /// `Ctrl-R` で入れるレジスタの中身（空のレジスタは空の文字列。レジスタの名前でなければ `None`）
    fn register_text(&self, name: char) -> Option<String> {
        let memory = &self.vim.memory;
        Some(match RegisterName::parse(name)? {
            RegisterName::ReadOnly('.') => memory.last_inserted.clone(),
            RegisterName::ReadOnly('%') => self.vim.settings.file_name.clone().unwrap_or_default(),
            RegisterName::ReadOnly(':') => memory
                .last_ex
                .as_ref()
                .map_or_default(|last| last.as_str().to_string()),
            RegisterName::ReadOnly('/') => memory
                .last_search
                .as_ref()
                .map_or_default(|last| last.pattern.source().to_string()),
            RegisterName::ReadOnly(_) | RegisterName::BlackHole => String::new(),
            RegisterName::Unsupported(_) => return None,
            name => memory
                .registers
                .get(Some(name))
                .map_or_default(|register| register.text.clone()),
        })
    }
}
