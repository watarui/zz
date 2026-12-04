//! 利用者のコマンドと AI の結果をテキストに当てる計算と、AI の結果の確認に使う差分
//!
//! どれも純粋関数（Functional Core）。コマンドや AI を動かすのは呼び出し側（Imperative Shell）。

pub mod ai_prompt;
pub mod edit;
pub mod line_diff;

pub use edit::{
    Edit, Job, Placement, Replacement, SelectionAfter, TextChanged, ai_result_edit, command_edit,
    command_jobs,
};

/// 横方向の空白（タブと Unicode の空白）か。改行は含まない。
pub(crate) fn is_horizontal_space(c: char) -> bool {
    c == '\t'
        || (c.is_whitespace()
            && !matches!(
                c,
                '\n' | '\u{0B}' | '\u{0C}' | '\r' | '\u{85}' | '\u{2028}' | '\u{2029}'
            ))
}
