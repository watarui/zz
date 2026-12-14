//! 案内バー: 本文の下・ステータスバーの上の 1 行に、カーソルの所が何であるかを出す（純粋関数。状態機械は置かない）。
//!
//! 案内バーは、ファイルの形式によらない 1 つの部品。出す種類は [`GuideKind::of`] が言語・拡張子・本文の種類・設定から
//! 決め、中身は 1 つの enum（[`Guide`]）で返す。画面の文にするのは Shell。
//!
//! - CSV / TSV: 表表示と同じ索引（[`Sheet`]）から、列の名前・列・この行のセルの数を求める（[`table_guide`]）
//!
//! 列の名前は本文の文字なので、ログには書かない（書くのは種類と数だけ）。

use std::time::Duration;

use crate::config::WindowConfig;
use crate::sheet::{CellPos, Delimiter, Sheet};
use crate::syntax::Language;

/// 打ち終えてから、CSV / TSV の索引を作り直すまで待つ時間。待つ間は前の案内のまま出す（打つたびに案内が
/// 消えて点滅しないように）
pub const INDEX_DELAY: Duration = Duration::from_millis(300);

/// 案内バーに出す種類
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuideKind {
    /// CSV / TSV（言語に区切り文字がある）
    Table(Delimiter),
}

/// 本文の種類を、案内バーから見て分けたもの。案内バーを出すのはテキストだけ
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuideBodyKind {
    /// テキスト（エディタコンポーネント）
    Text,
    /// 差分の一覧
    DiffListing,
    /// CSV / TSV の表（列の名前は表の上に見えている）
    Table,
    /// Markdown のプレビュー
    Preview,
}

impl GuideKind {
    /// 案内バーに出す種類。出さないなら `None`。
    ///
    /// 出すのは本文がテキストで、設定 `window.guide_bar` が `true` のときだけ
    #[must_use]
    pub fn of(language: &Language, body: GuideBodyKind, window: WindowConfig) -> Option<Self> {
        if body != GuideBodyKind::Text || !window.guide_bar {
            return None;
        }
        language.delimiter().map(Self::Table)
    }
}

/// 案内バーの中身（画面の文にするのは Shell）
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Guide {
    /// CSV / TSV の、カーソルのセルの列
    Table(TableGuide),
}

/// CSV / TSV の案内: 左に「列の名前 · 列の英字」（列の名前がなければ英字だけ）、右に「列の番号 / この行のセルの数」
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TableGuide {
    /// カーソルのセルの列（0 から。画面には列の英字と、1 からの番号で出す）
    pub column: usize,
    /// カーソルの行のセルの数
    pub cells: usize,
    pub header: TableGuideHeader,
}

/// 見出しの行（表表示と同じく、タブの `header_row`）
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TableGuideHeader {
    /// 見出しなしのタブ（見出しの行がテキストの外にあるときも）。比べる行がないので、セルの数の違いは知らせない
    Absent,
    Present {
        /// 見出しの行の、同じ列のセルの値（改行は空白にして 1 行にする）。空のセルと、見出しの行にその列がない
        /// ときは `None`
        name: Option<String>,
        /// 見出しの行のセルの数
        cells: usize,
    },
}

impl TableGuide {
    /// 列の名前（見出しの行の、同じ列のセルの値）。見出しなしのタブと、空のセルは `None`
    #[must_use]
    pub fn name(&self) -> Option<&str> {
        match &self.header {
            TableGuideHeader::Present {
                name: Some(name), ..
            } => Some(name),
            TableGuideHeader::Present { name: None, .. } | TableGuideHeader::Absent => None,
        }
    }

    /// 見出しの行とセルの数が違うか（右を注意の色にする）。見出しなしのタブでは違わない
    #[must_use]
    pub fn cell_count_differs(&self) -> bool {
        match self.header {
            TableGuideHeader::Present { cells, .. } => cells != self.cells,
            TableGuideHeader::Absent => false,
        }
    }
}

/// `cursor`（テキストの中の UTF-8 のオフセット。終わりより先なら終わり）のセルの案内。
///
/// `sheet` は `text` から作った索引（表表示と同じ [`Sheet::parse`]）。クォートの中の改行の続きの行も、そのセルになる。
/// 最後の改行のあとの空の行は表の行でないので `None`。`header_row` は見出しにする行（0 から。`None` は見出しなし）
#[must_use]
pub fn table_guide(
    sheet: &Sheet,
    text: &str,
    cursor: usize,
    header_row: Option<usize>,
) -> Option<TableGuide> {
    let cursor = cursor.min(sheet.text_len());
    if cursor == sheet.text_len() && sheet.ends_with_newline() {
        return None;
    }
    let at = sheet.locate(cursor);
    let header = match header_row.filter(|&row| row < sheet.row_count()) {
        None => TableGuideHeader::Absent,
        Some(row) => TableGuideHeader::Present {
            name: column_name(sheet, text, CellPos::new(row, at.column)),
            cells: sheet.row_cell_count(row),
        },
    };
    Some(TableGuide {
        column: at.column,
        cells: sheet.row_cell_count(at.row),
        header,
    })
}

/// 見出しのセルの値を 1 行にしたもの（空白だけなら `None`）
fn column_name(sheet: &Sheet, text: &str, pos: CellPos) -> Option<String> {
    let value = sheet.value(text, pos);
    (!value.trim().is_empty()).then(|| value.replace('\n', " "))
}

#[cfg(test)]
mod tests;
