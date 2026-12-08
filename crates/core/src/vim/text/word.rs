//! 単語の移動（`w` `e` `b` `ge`）

use crate::text::TextSource;

use super::{CharClass, VimText};

impl<T: TextSource + ?Sized> VimText<'_, T> {
    /// `w`: 次の単語の先頭。空行も単語として止まる。
    pub fn word_forward(&self, offset: usize, big: bool) -> usize {
        let len = self.content_end();
        let mut position = offset;
        let start = self.word_class(position, big);
        if !start.is_space() {
            while position < len && self.word_class(position, big) == start {
                position = self.next(position);
            }
        }
        while position < len {
            match self.word_class(position, big) {
                CharClass::Newline => {
                    position = self.next(position);
                    // 末尾も改行と同じ種類なので、ここで len を返しても最後の `len` と同じ
                    if self.word_class(position, big) == CharClass::Newline {
                        return position;
                    }
                }
                CharClass::Blank => position = self.next(position),
                _ => return position,
            }
        }
        len
    }

    /// `e`: 単語の末尾（少なくとも 1 文字進む）
    pub fn word_end(&self, offset: usize, big: bool) -> usize {
        let len = self.content_end();
        let mut position = self.next(offset);
        while position < len && self.word_class(position, big).is_space() {
            position = self.next(position);
        }
        // この先に単語がなければ最後の文字へ（最後の行が空ならその行。Neovim の `e` も最後の行の空の行に着く）。
        // ただし前へは戻らない（最後の空行にいるときなど）
        if position >= len {
            return self.last_char_start(self.last_line()).max(offset);
        }
        let current = self.word_class(position, big);
        while self.next(position) < len && self.word_class(self.next(position), big) == current {
            position = self.next(position);
        }
        position
    }

    /// `b`: 前の単語の先頭
    pub fn word_backward(&self, offset: usize, big: bool) -> usize {
        let mut position = self.previous(offset);
        while position > 0 && self.word_class(position, big).is_space() {
            // 空行は単語として止まる
            if self.word_class(position, big) == CharClass::Newline
                && self.word_class(self.previous(position), big) == CharClass::Newline
            {
                return position;
            }
            position = self.previous(position);
        }
        let current = self.word_class(position, big);
        while position > 0 && self.word_class(self.previous(position), big) == current {
            position = self.previous(position);
        }
        position
    }

    /// `ge`: 前の単語の末尾。空行も単語として止まる。
    pub fn word_end_backward(&self, offset: usize, big: bool) -> usize {
        let mut position = offset;
        let start = self.word_class(position, big);
        if start.is_space() {
            position = self.previous(position);
        } else {
            // いまの単語の中なら、その単語の先頭の手前まで戻る
            while position > 0 && self.word_class(position, big) == start {
                position = self.previous(position);
            }
            if self.word_class(position, big) == start {
                return position;
            }
        }
        while position > 0 && self.word_class(position, big).is_space() {
            if self.word_class(position, big) == CharClass::Newline
                && self.word_class(self.previous(position), big) == CharClass::Newline
            {
                return position;
            }
            position = self.previous(position);
        }
        position
    }

    /// 単語の最後の文字か
    pub fn is_word_end(&self, offset: usize, big: bool) -> bool {
        let next = self.next(offset);
        next >= self.len() || self.word_class(next, big) != self.word_class(offset, big)
    }
}
