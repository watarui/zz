//! 選択範囲の生成・変換と、AI の結果の確認に使う差分
//!
//! どれも純粋関数（Functional Core）。現在時刻・乱数の種は [`Environment`] で受け取り、
//! 取得は呼び出し側（Imperative Shell）に任せる。

pub mod ai_prompt;
pub mod edit;
pub mod id;
pub mod json;
pub mod line_diff;
pub mod random;
pub mod text_transform;

pub use edit::{Edit, Replacement, SelectionAfter, TextChanged, ai_result_edit, transform_edit};
pub use json::{Json, JsonError, JsonStyle};
pub use random::SplitMix64;
pub use text_transform::{
    Conversion, Direction, Environment, Generator, IdKind, TextTransform, TimeFormat,
    TransformError,
};

/// Foundation の `CharacterSet.whitespaces`（タブと Unicode の Zs）にあたる文字か。改行は含まない。
pub(crate) fn is_horizontal_space(c: char) -> bool {
    c == '\t'
        || (c.is_whitespace()
            && !matches!(
                c,
                '\n' | '\u{0B}' | '\u{0C}' | '\r' | '\u{85}' | '\u{2028}' | '\u{2029}'
            ))
}
