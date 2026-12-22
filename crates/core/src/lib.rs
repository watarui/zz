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
pub mod jsonc;
pub mod key;
pub mod layout;
pub mod metrics;
mod mode;
pub mod next;
pub mod pattern;
pub mod prompt;
pub mod real_path;
pub mod sheet;
pub mod syntax;
pub mod text;
pub mod transform;
pub mod user_text;
#[expect(
    unused_imports,
    reason = "表のキーガイドが書き直した Vim（`next`）のものを使うようになり、`guide::overview` を外へ出す行が余った。古い Vim は消すまで変えない"
)]
pub mod vim;

#[cfg(any(test, feature = "test-support"))]
pub mod layering;
#[cfg(test)]
mod layering_tests;
#[cfg(test)]
mod robustness_tests;
#[cfg(test)]
mod user_text_fields_tests;
