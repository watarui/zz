//! テキスト全体を見て、形の合わない行（長さが `width` と違う・その文字コードで書けない字がある）を挙げる。

use super::layout::RecordLayout;
use crate::encoding::{CodeWidths, EncodeError};
use crate::text::TextSource;

/// 形の合わない行（[`RecordLayout::check`]。`line` は 0 から数えた行の番号）
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecordProblem {
    /// 長さが `width` と違う（`length` は測った長さ）
    WrongLength { line: usize, length: usize },
    /// その文字コードで書けない字がある（`offset` は行頭からの UTF-8 のオフセット）
    Unencodable { line: usize, error: EncodeError },
}

impl RecordProblem {
    /// 0 から数えた行の番号
    #[must_use]
    pub const fn line(&self) -> usize {
        match self {
            Self::WrongLength { line, .. } | Self::Unencodable { line, .. } => *line,
        }
    }
}

/// レコードの数（先頭から、この数の行がレコード）。
///
/// 最後の改行のあとの空の行（と、空のテキストの 1 行）はレコードに数えない。途中の空の行と、改行で終わらない最後の
/// 行はレコード
#[must_use]
pub fn record_lines<T: TextSource + ?Sized>(text: &T) -> usize {
    let count = text.line_count();
    let last = count.saturating_sub(1);
    if text.line_start(last) == text.len() {
        last
    } else {
        count
    }
}

impl RecordLayout {
    /// テキスト全体の、形の合わない行（行の番号の順）。
    ///
    /// 最後の改行のあとの空の行（と、空のテキストの 1 行）はレコードに数えない。途中の空の行は長さの違う行。
    /// 行の数に比例する時間で、全文の写しは作らない（1 行ずつ読む）。
    ///
    /// ファイルの符号の表は使わない（標準の書き方で数える。表で数えるには [`Self::check_with`]）
    #[must_use]
    pub fn check<T: TextSource + ?Sized>(&self, text: &T) -> Vec<RecordProblem> {
        self.problems(text, None)
    }

    /// テキスト全体の、形の合わない行（[`Self::check`] と同じ。ファイルの符号の表 `codes` にある字は、その
    /// ファイルの符号のバイト数で数え、「書けない字」に数えない）
    #[must_use]
    pub fn check_with<T: TextSource + ?Sized>(
        &self,
        text: &T,
        codes: &CodeWidths,
    ) -> Vec<RecordProblem> {
        self.problems(text, Some(codes))
    }

    fn problems<T: TextSource + ?Sized>(
        &self,
        text: &T,
        codes: Option<&CodeWidths>,
    ) -> Vec<RecordProblem> {
        (0..record_lines(text))
            .filter_map(|line| match self.measure_in(&text.line(line), codes) {
                Ok(length) if length == self.width() => None,
                Ok(length) => Some(RecordProblem::WrongLength { line, length }),
                Err(error) => Some(RecordProblem::Unencodable { line, error }),
            })
            .collect()
    }
}
