//! ハイライトのトークン

use std::ops::Range;

/// トークンの種類。色は画面側で種類ごとに決める。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TokenKind {
    /// CSV / TSV の列番号（0 始まり）。色はパレット数で剰余を取って選ぶ。
    /// CSV / TSV の列分け（[`super::delimited`]）は [`super::delimited::Cell`] を返すので、
    /// ほかの言語のトークンと一緒に扱うときに使う。
    CsvColumn(usize),
    Keyword,
    String,
    Number,
    Comment,
    Property,
    Type,
    /// 演算子
    Operator,
    Heading,
    Punctuation,
}

/// ハイライトの最小単位。`range` は UTF-8 のバイトオフセット。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HighlightToken {
    pub range: Range<usize>,
    pub kind: TokenKind,
}

impl HighlightToken {
    #[must_use]
    pub fn new(range: Range<usize>, kind: TokenKind) -> Self {
        Self { range, kind }
    }
}
