//! 書き直した Vim と、Vim を使う画面のないエディタ（[`editor`]）。古い [`crate::vim`] は、もう本番のコードから使って
//! いない（消すまで残っている）。
//!
//! キーを読む関数（[`parse::parse`]。キーの列を [`command::Command`] にする）と、コマンドを当てる関数の 2 つの
//! 純粋な関数に分ける。キーを読む関数はテキストを見ない。どのキーで何をするかは 1 つの表（[`keymap`]）に置き、
//! キーを読む関数とキーガイド（[`guide`]）の両方がそれを読む。
//!
//! 古い Vim を消したら、このモジュールの名前を `vim` に戻す。

pub mod command;
mod command_line;
mod edit;
pub mod editor;
mod ex;
mod execute;
mod follow;
pub mod guide;
#[cfg(test)]
pub mod harness;
mod incoming;
mod insert;
pub mod keymap;
pub mod machine;
pub mod mark;
pub mod motion;
pub mod notice;
mod number;
mod object;
mod operate;
pub mod parse;
mod queue;
mod reach;
pub mod register;
mod renumber;
mod repeat;
mod replace;
mod search;
mod span;
pub mod state;
pub mod step;
pub mod text;
mod visual;

/// `:` の候補とキーの一覧に出す Ex コマンドの一覧
pub use ex::catalog as ex_catalog;
/// タブを選ぶキー（`gt` など）の頼み。表も同じ読み方で使う
pub use execute::tab_requests;
/// 外から届く行を当てる頼み（[`AppRequest`] が持つ）
pub use incoming::IncomingLines;
pub use insert::ESCAPE_TIMEOUT_MS;
pub use search::{SearchHighlight, typed_search_pattern};

/// ステータスバーに出すモード
pub use crate::mode::ModeKind;
/// Vim が呼ぶ側に頼む、アプリの操作
pub use ex::{AppRequest, InsertSource, Overwrite, TabRequest, Toggle, VimOption};

/// 打った Ex コマンドを読む関数（`:` のパレットが打ったとおりのコマンドを渡すかのテストが使う）
#[cfg(test)]
pub(crate) use ex::{Scene, parse as parse_ex};

#[cfg(test)]
mod tests;
