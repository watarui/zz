//! 書き直している Vim。古い [`crate::vim`] を置き換えるまでは、本番のコードから使わない。
//!
//! キーを読む関数（[`parse::parse`]。キーの列を [`command::Command`] にする）と、コマンドを当てる関数の 2 つの
//! 純粋な関数に分ける。キーを読む関数はテキストを見ない。どのキーで何をするかは 1 つの表（[`keymap`]）に置き、
//! キーを読む関数とキーガイド（[`guide`]）の両方がそれを読む。
//!
//! 古い Vim を消したら、このモジュールの名前を `vim` に戻す。

pub mod command;
mod edit;
mod execute;
pub mod guide;
#[cfg(test)]
pub mod harness;
pub mod keymap;
pub mod machine;
pub mod mark;
pub mod motion;
pub mod notice;
mod number;
mod object;
mod operate;
pub mod parse;
mod reach;
pub mod register;
mod span;
pub mod state;
pub mod step;
pub mod text;
mod visual;

#[cfg(test)]
mod tests;
