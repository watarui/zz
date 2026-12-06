//! AI の結果をテキストに当てる計算と、AI の結果の確認に使う差分。外部コマンドの出力を行として当てる計算。
//! 打ったキーの直し（Insert の改行・Tab・Backspace、Markdown のリストの項目）
//!
//! どれも純粋関数（Functional Core）。AI や外部コマンドを動かすのは呼び出し側（Imperative Shell）。

pub mod ai_chat;
pub mod ai_prompt;
pub mod command_output;
pub mod edit;
pub mod line_diff;
pub mod lists;
pub mod typing;

pub use edit::{Edit, Replacement, SelectionAfter, TextChanged};

/// 横方向の空白（タブと Unicode の空白）か。改行は含まない。
pub(crate) fn is_horizontal_space(c: char) -> bool {
    c == '\t'
        || (c.is_whitespace()
            && !matches!(
                c,
                '\n' | '\u{0B}' | '\u{0C}' | '\r' | '\u{85}' | '\u{2028}' | '\u{2029}'
            ))
}
