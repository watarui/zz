//! zz のロジック。GPUI に依存しない純粋関数を置く。
//!
//! オフセットはすべて UTF-8 のバイトオフセット。

#![cfg_attr(
    test,
    expect(
        clippy::disallowed_methods,
        reason = "テストは Neovim の一時ファイルとソースを読み書きする。製品のコードは、テストでないビルドで確かめる"
    )
)]

pub mod app;
pub mod cli;
pub mod command;
pub mod config;
pub mod encoding;
pub mod env_path;
pub mod git;
pub mod i18n;
pub mod json_outline;
pub mod jsonc;
pub mod key;
pub mod layout;
pub mod metrics;
mod mode;
pub mod pattern;
pub mod prompt;
pub mod real_path;
pub mod records;
pub mod sheet;
pub mod syntax;
pub mod text;
pub mod transform;
pub mod user_text;
pub mod vim;

#[cfg(any(test, feature = "test-support"))]
pub mod layering;
#[cfg(test)]
mod layering_tests;
#[cfg(test)]
mod robustness_tests;
#[cfg(test)]
mod user_text_fields_tests;
