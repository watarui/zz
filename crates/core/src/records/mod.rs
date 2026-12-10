//! 固定長のレコード: 1 行が 1 件のデータで、行の長さと「何桁目から何桁が何の項目か」が決まっているテキスト。
//!
//! 言語の定義ファイルの `[records]`（読むのは [`crate::syntax`]）を確かめた形が [`RecordLayout`]。
//! 桁は 1 から数え、数え方は 2 つ（[`ColumnUnit`]）: ファイルの文字コードで符号化したバイト（既定）か、文字。
//!
//! - 行の長さ: [`RecordLayout::measure`]
//! - 1 行の対応表（文字ごとの UTF-8 のオフセットと桁）: [`RecordLayout::columns`]。行の種類
//!   （[`LineColumns::classify`]）・位置の項目（[`LineColumns::field_at`]）・項目の並びと値（[`LineColumns::fields`]・
//!   [`LineColumns::value`]）・項目の置き換え（[`LineColumns::fill`]）は、どれもこの表から引く
//! - テキスト全体の形の合わない行: [`RecordLayout::check`]（レコードに数える行は [`record_lines`]）
//! - 項目の値の読める形（日付・金額）: [`FieldFormat::read`]
//!
//! 純粋な計算だけ（画面もファイルも触らない）。本文は LF にそろえた UTF-8 のまま受け取り、期待する改行
//! （[`RecordLayout::line_ending`]）は値として持つだけ（改行の記録は別の所にある）。

mod check;
mod format;
mod layout;
mod line;

#[cfg(test)]
mod tests;

pub use check::{RecordProblem, record_lines};
pub use format::{FieldReading, FormatOutcome};
pub use layout::{
    ColumnSpan, ColumnUnit, ConditionSpec, FieldAlign, FieldFormat, FieldSpec, KindCondition,
    KindSpec, LayoutSpec, RecordField, RecordKind, RecordLayout, RecordLayoutError,
};
pub use line::{
    FieldAt, FieldOnLine, FieldReplacement, FieldValue, FillError, LineColumns, RecordArea,
};
