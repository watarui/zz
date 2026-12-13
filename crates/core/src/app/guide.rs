//! 案内バー: 本文の下・ステータスバーの上の 1 行に、カーソルの所が何であるかを出す（純粋関数。状態機械は置かない）。
//!
//! 案内バーは、ファイルの形式によらない 1 つの部品。出す種類は [`GuideKind::of`] が言語・拡張子・本文の種類・設定から
//! 決め、中身は 1 つの enum（[`Guide`]）で返す。画面の文にするのは Shell（言語で変える）。
//!
//! - 固定長のレコード: レコードの案内（[`crate::app::records::readout`]）をそのまま使う。設定によらず出す
//! - CSV / TSV: 表表示と同じ索引（[`Sheet`]）から、列の名前・列・この行のセルの数を求める（[`table_guide`]）
//! - JSON: 値の範囲の表（[`JsonOutline`]）から、キーと配列の番号の経路を求める（[`json_guide`]）。JSON Lines は
//!   カーソルの行だけから求める（[`json_line_guide`]）
//!
//! 列の名前・キー・値は本文の文字なので、ログには書かない（書くのは種類と数だけ）。

use std::time::Duration;

use crate::app::records::RecordReadout;
use crate::config::WindowConfig;
use crate::json_outline::{JsonOutline, JsonStep};
use crate::layout::LONG_LINE_BYTES;
use crate::sheet::{CellPos, Delimiter, Sheet};
use crate::syntax::Language;

/// 本文が 1 MiB を超える JSON で、経路の代わりに薄い色で出す文（Shell が今の言語にする）
pub const TOO_LARGE: &str = crate::text!("Path not shown for a text over 1 MiB");

/// 打ち終えてから、CSV / TSV と JSON の索引を作り直すまで待つ時間。待つ間は前の案内のまま出す（打つたびに案内が
/// 消えて点滅しないように。固定長の長さの確かめ（[`crate::app::records::CHECK_DELAY`]）と同じ長さ）
pub const INDEX_DELAY: Duration = Duration::from_millis(300);

/// JSON の経路で出す段の数の上限。超えたら頭を `…` にして、終わりのこの数の段だけを出す（深い所では、終わりの
/// ほうがカーソルの所を表すため）
pub const JSON_PATH_STEPS: usize = 6;

/// JSON の言語の文法の名前（言語の定義の `grammar`）。ほかの拡張子に JSON の文法を当てた言語も JSON として扱う
const JSON_GRAMMAR: &str = "json";

/// 1 行に 1 つの JSON の値を書く形式（JSON Lines）の拡張子。大文字と小文字は区別しない
const JSON_LINES_EXTENSIONS: [&str; 2] = ["jsonl", "ndjson"];

/// 案内バーに出す種類
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuideKind {
    /// 固定長のレコード（言語にレコードの形がある）
    Records,
    /// CSV / TSV（言語に区切り文字がある）
    Table(Delimiter),
    /// JSON（全文から値の範囲の表を作って求める）
    Json,
    /// JSON Lines（カーソルの行だけから求める）
    JsonLines,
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
    /// `extension` はタブのファイルの拡張子（無題のタブは `None`）。出すのは本文がテキストのときだけで、固定長の
    /// レコードは設定によらず出し、CSV / TSV と JSON は設定 `window.guide_bar` が `true` のときだけ出す
    #[must_use]
    pub fn of(
        language: &Language,
        extension: Option<&str>,
        body: GuideBodyKind,
        window: WindowConfig,
    ) -> Option<Self> {
        if body != GuideBodyKind::Text {
            return None;
        }
        if language.records().is_some() {
            return Some(Self::Records);
        }
        if !window.guide_bar {
            return None;
        }
        if let Some(delimiter) = language.delimiter() {
            return Some(Self::Table(delimiter));
        }
        if language.grammar() == Some(JSON_GRAMMAR) {
            let lines = extension.is_some_and(|extension| {
                JSON_LINES_EXTENSIONS
                    .iter()
                    .any(|known| extension.eq_ignore_ascii_case(known))
            });
            return Some(if lines { Self::JsonLines } else { Self::Json });
        }
        None
    }
}

/// 案内バーの中身（画面の文にするのは Shell）
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Guide {
    /// 固定長のレコードの、カーソルの位置の項目の案内
    Records(RecordReadout),
    /// CSV / TSV の、カーソルのセルの列
    Table(TableGuide),
    /// JSON の、カーソルの所までのキーと配列の番号の経路
    Json(JsonGuide),
    /// 本文が大きいので JSON の経路を求めない（[`TOO_LARGE`] を薄い色で出す）
    TooLarge,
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

/// JSON の案内: 左に、根からカーソルの所までのキーと配列の番号の経路（`servers › 0 › name`）。右はなし
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct JsonGuide {
    /// 出す経路の段（終わりの [`JSON_PATH_STEPS`] 段まで）。空なら左は空（根の値の外・根の値そのものの上・壊れた所
    /// より後ろ）
    pub steps: Vec<JsonStep>,
    /// 頭で省いた段の数（0 でなければ、頭に `…` を出す）
    pub skipped: usize,
}

/// `cursor`（テキストの中の UTF-8 のオフセット）の JSON の経路。`outline` はテキスト全体から作った値の範囲の表
#[must_use]
pub fn json_guide(outline: &JsonOutline, cursor: usize) -> JsonGuide {
    let mut steps = outline.path_at(cursor);
    let skipped = steps.len().saturating_sub(JSON_PATH_STEPS);
    steps.drain(..skipped);
    JsonGuide { steps, skipped }
}

/// JSON Lines の 1 行（改行を含まない）の、`column`（行の頭からの UTF-8 のオフセット）の経路。テキストの大きさに
/// よらず求める。行が [`LONG_LINE_BYTES`] を超えたら空
#[must_use]
pub fn json_line_guide(line: &str, column: usize) -> JsonGuide {
    if line.len() > LONG_LINE_BYTES {
        return JsonGuide::default();
    }
    json_guide(&JsonOutline::scan(line), column)
}

#[cfg(test)]
mod tests;
