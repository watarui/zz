//! テキストの一部の置き換え（表の編集が使う）と、タブの差分ビューアに使う差分。外部コマンドの出力を行として当てる計算。
//! 打ったキーの直し（Insert の改行・Tab・Backspace、Markdown のリストの項目）
//!
//! どれも純粋関数（Functional Core）。外部コマンドを動かすのは呼び出し側（Imperative Shell）。

pub mod command_output;
pub mod edit;
pub mod json;
pub mod line_diff;
pub mod lists;
pub mod typing;
