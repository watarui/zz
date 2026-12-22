//! 書き直している Vim。古い [`crate::vim`] を置き換えるまでは、本番のコードが使うのは、割り当ての表（[`keymap`]）・
//! キーガイド（[`guide`]）・Ex コマンドの一覧（[`ex_catalog`]）と、テキストを読む補助（[`text`]）だけ。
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
pub use insert::ESCAPE_TIMEOUT_MS;
pub use search::typed_search_pattern;

/// Vim が呼ぶ側に頼む、アプリの操作
pub use ex::{AppRequest, InsertSource, Overwrite, TabRequest, Toggle, VimOption};

#[cfg(test)]
mod tests;
