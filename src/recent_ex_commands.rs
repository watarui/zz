//! 最近実行した Ex コマンドを貯める所（アプリに 1 つの GPUI のグローバル）。
//!
//! タブのコマンドラインで `:` を決めたら覚え（[`remember`]）、`:` のパレットを開くときに一覧の頭に並べる
//! （[`current`]）。覚えるのはアプリを閉じるまで。並べ方と、同じものをまとめる決まりは Core の
//! [`RecentExCommands`]。

use gpui_kit::{App, Global};
use zz_core::app::ex_palette::RecentExCommands;

#[derive(Debug, Default)]
struct Recent(RecentExCommands);

impl Global for Recent {}

/// 実行した Ex コマンドを覚える
pub fn remember(text: &str, cx: &mut App) {
    cx.default_global::<Recent>().0.remember(text);
}

/// 今覚えている、最近実行した Ex コマンド
pub fn current(cx: &App) -> RecentExCommands {
    cx.try_global::<Recent>()
        .map_or_else(RecentExCommands::default, |recent| recent.0.clone())
}
