//! テーマの選択。
//!
//! 今のテーマの行を選んだ状態で開く（開いてすぐ決めても、テーマは変わらない）。
//! 選んでいる行のテーマを試しに当て（[`super::PaletteEvent::PreviewTheme`]）、決めたら
//! [`super::PaletteEvent::ChooseTheme`] を返す。設定ファイルに書く・閉じたら設定のテーマに戻すのはウインドウ。

use gpui_kit::component::command::{Command, CommandItem};
use gpui_kit::{AnyElement, IntoElement as _, SharedString};
use zz_core::config::NonBlank;

use crate::i18n::t;

pub(super) struct Themes {
    names: Vec<SharedString>,
    /// 開いたときに当たっていたテーマ（印を付ける）
    current: SharedString,
}

impl Themes {
    pub(super) fn new(names: Vec<SharedString>, current: SharedString) -> Self {
        Self { names, current }
    }

    /// `row` 行目のテーマの名前（空の名前は選べないものとして扱う）
    pub(super) fn name(&self, row: usize) -> Option<NonBlank> {
        self.names.get(row).and_then(|name| NonBlank::parse(name))
    }

    /// 開いたときに当たっていたテーマの行（一覧にないテーマなら `None`）
    pub(super) fn current_row(&self) -> Option<usize> {
        self.names.iter().position(|name| *name == self.current)
    }

    pub(super) fn list(&self, command: Command) -> AnyElement {
        let items = self.names.iter().map(|name| {
            CommandItem::new()
                .label(name.clone())
                .checked(*name == self.current)
        });
        command
            .items(items)
            .placeholder(t("Select Theme"))
            .into_any_element()
    }
}
