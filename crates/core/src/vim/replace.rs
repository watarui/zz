//! Replace モード（`R`）のキー。
//!
//! 打った文字でカーソルの文字を上書きし、行末では足す（改行は上書きしない）。上書きした元の文字は、BS で戻すために
//! 覚える（[`Replaced`]）。BS は上書きした文字を元に戻し、足した文字を消す。覚えたものがなくなったら、左へ動くだけ
//! （行頭なら前の行の行末へ）。
//! カーソルは主の 1 つだけ。抜け方と矢印は Insert と同じ。

use unicode_segmentation::UnicodeSegmentation as _;

use super::insert::{Erase, Keyed, Leave, TypingKey, erased, untouched_before};
use super::state::{Awaiting, Caret, Replaced, TypingKind};
use super::step::{Remember, Seam, Step};
use crate::text::Edit;

/// BS で戻す分
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Back {
    /// 1 つ（BS）
    One,
    /// この位置まで（`Ctrl-W` `Ctrl-U`）
    To(usize),
}

impl Keyed<'_> {
    pub(super) fn replace_key(&self, read: TypingKey, replaced: &[Replaced]) -> Option<Step> {
        let settings = &self.vim.settings;
        Some(match read {
            TypingKey::Escape => self.leave(Leave::Escape),
            TypingKey::Control('o') => self.leave(Leave::Pause),
            TypingKey::Arrow(arrow) => self.arrow(arrow),
            TypingKey::Char(ch) => self.overwrite(&ch.to_string(), replaced, Some(ch)),
            TypingKey::Tab => {
                let column = self
                    .text
                    .display_column(self.vim.cursor, settings.tab_width);
                self.overwrite(&settings.tab_text(column), replaced, None)
            }
            TypingKey::Enter => self.break_line_over(replaced),
            // 字下げの中では、ずらす幅の倍数の列まで戻す（Insert と同じ）
            TypingKey::Backspace => match self.indent_stop(self.vim.cursor) {
                Some((from, _)) => self.restore(replaced, Back::To(from)),
                None => self.restore(replaced, Back::One),
            },
            TypingKey::Control(ch @ ('w' | 'u')) => {
                let erase = if ch == 'w' { Erase::Word } else { Erase::Line };
                let at = self.vim.cursor;
                let mut step = if let Some(range) = erased(self.text, at, self.typing.start, erase)
                {
                    self.restore(replaced, Back::To(range.start))
                } else {
                    // テキストの頭では何もせず、記録にも足さない
                    let stack = replaced.to_vec();
                    let mut step =
                        self.replaced(at..at, String::new(), at, stack, Awaiting::Nothing);
                    step.remember.clear();
                    step
                };
                step.seam = Seam::Cut;
                step
            }
            _ => return None,
        })
    }

    /// Enter: Insert と同じに改行する（後ろの空白と、何も打っていない字下げを消し、字下げを入れる）。改行と字下げは、
    /// BS で別々に消す（字下げの中の BS は、ずらす幅の倍数の列まで戻す。`Ctrl-U` は字下げだけを消す）
    fn break_line_over(&self, replaced: &[Replaced]) -> Step {
        let caret = Caret {
            at: self.vim.cursor,
            start: self.typing.start,
            blank: self.typing.blank,
        };
        let moved = self.break_line(caret);
        let mut stack = replaced.to_vec();
        // 消した字下げは、Enter で足したもの
        if let Some(untouched) = untouched_before(self.text, caret) {
            let mut left = untouched.len();
            while left > 0
                && let Some(&Replaced::Added(length)) = stack.last()
            {
                left = left.saturating_sub(length);
                stack.pop();
            }
        }
        let indent = moved
            .edit
            .as_ref()
            .map_or("", |edit| edit.text.get(1..).unwrap_or_default());
        // カーソルの後ろで消した空白は、改行が上書きしたものとして覚え、BS で改行を消すときに戻す（Neovim と同じ）
        let dropped = moved.edit.as_ref().map_or_else(String::new, |edit| {
            self.text.substring(caret.at..edit.range.end.max(caret.at))
        });
        stack.push(if dropped.is_empty() {
            Replaced::Added(1)
        } else {
            Replaced::Over(dropped)
        });
        // 字下げは 1 文字ずつ足したものとして覚え、BS でずらす幅の倍数の列まで戻せるようにする（Neovim と同じ）
        stack.extend(
            indent
                .graphemes(true)
                .map(|grapheme| Replaced::Added(grapheme.len())),
        );
        let mut step = self.stay(
            moved.edit.into_iter().collect(),
            &[moved.caret],
            TypingKind::Replace(stack),
            Awaiting::Nothing,
        );
        step.remember.push(Remember::Key(self.key));
        step
    }

    /// カーソルの 1 文字を `inserted`（文字か、Tab の空白）で上書きする（行末では足す）。`ch` が抜ける 2 文字の
    /// 1 文字目なら、2 文字目を待つ
    fn overwrite(&self, inserted: &str, replaced: &[Replaced], ch: Option<char>) -> Step {
        let text = self.text;
        let at = self.vim.cursor;
        let line_end = text.line_range(text.line_of(at)).end;
        let mut stack = replaced.to_vec();
        let mut end = at;
        let first = inserted.graphemes(true).next().map_or(0, str::len);
        if at < line_end {
            end = text.next(at);
            stack.push(Replaced::Over(text.substring(at..end)));
        } else {
            stack.push(Replaced::Added(first));
        }
        // Tab の残りの空白は 1 文字ずつ足したものとして覚え、BS で 1 つずつ消す（Neovim と同じ）
        stack.extend(
            inserted
                .graphemes(true)
                .skip(1)
                .map(|grapheme| Replaced::Added(grapheme.len())),
        );
        let awaiting = match ch {
            Some(ch) if self.vim.settings.starts_escape(ch) => Awaiting::Escape(ch, self.key.at),
            _ => Awaiting::Nothing,
        };
        self.replaced(
            at..end,
            inserted.to_string(),
            at + inserted.len(),
            stack,
            awaiting,
        )
    }

    /// BS・`Ctrl-W`・`Ctrl-U`: 上書きした文字を元に戻し、足した文字を消す
    fn restore(&self, replaced: &[Replaced], back: Back) -> Step {
        let text = self.text;
        let end = self.vim.cursor;
        let mut stack = replaced.to_vec();
        let mut at = end;
        let mut put = String::new();
        // テキストの頭より前には戻せない（覚えた元の文字があっても。結合文字で上書きしたあとの BS は、書記素ごと
        // 戻るので、覚えたものが残ることがある。Neovim と同じ）
        while at > 0 {
            match stack.pop() {
                Some(Replaced::Over(original)) => {
                    at = text.previous(at);
                    put.insert_str(0, &original);
                }
                Some(Replaced::Added(length)) => at = at.saturating_sub(length),
                // 覚えたものがなければ左へ動くだけ（行頭なら前の行の行末へ。Neovim と同じ）
                None => {
                    let previous = text.previous(at);
                    put.insert_str(0, &text.substring(previous..at));
                    at = previous;
                }
            }
            match back {
                Back::One => break,
                Back::To(target) if at <= target => break,
                Back::To(_) => {}
            }
        }
        let mut step = self.replaced(at..end, put, at, stack, Awaiting::Nothing);
        // 何もできなかったら（テキストの頭）、記録に足さない（Neovim と同じ）
        if at == end {
            step.remember.clear();
        }
        step
    }

    /// `range` を `inserted` に置き換え、カーソルを `at`（置き換えたあとのテキストの位置）に置く Replace の `Step`
    fn replaced(
        &self,
        range: std::ops::Range<usize>,
        inserted: String,
        at: usize,
        stack: Vec<Replaced>,
        awaiting: Awaiting,
    ) -> Step {
        // 抜ける 2 文字の 1 文字目は、まだ打ったことにしない（何も打っていない字下げを、`jk` で抜けても消す）
        let blank = match awaiting {
            Awaiting::Escape(..) => self.typing.blank,
            _ => None,
        };
        let caret = Caret {
            at,
            start: self.typing.start.min(at),
            blank,
        };
        let edit = Edit::new(range, inserted);
        let mut step = self.stay(vec![edit], &[caret], TypingKind::Replace(stack), awaiting);
        step.remember.push(Remember::Key(self.key));
        step
    }
}
