//! テーマの選択。
//!
//! 今のテーマの行を選んだ状態で開く（開いてすぐ決めても、テーマは変わらない）。
//! 選んでいる行のテーマを試しに当て（[`super::PaletteEvent::PreviewTheme`]）、決めたら
//! [`super::PaletteEvent::ChooseTheme`] を返す。設定ファイルに書く・閉じたら設定のテーマに戻すのはウインドウ。
//! 打った文字での絞り込みと並べ替えは、コマンドの一覧と同じく `zz-core` のあいまい検索。

use gpui_kit::component::command::{Command, CommandItem};
use gpui_kit::{AnyElement, IntoElement as _, SharedString};
use zz_core::config::NonBlank;
use zz_core::search::fuzzy::{self, Query};

use crate::i18n::t;

pub(super) struct Themes {
    names: Vec<SharedString>,
    /// 開いたときに当たっていたテーマ（印を付ける）
    current: SharedString,
    /// 今の入力で並べたテーマ（[`Self::names`] の何番目か。並べる順）
    shown: Vec<usize>,
    /// 最後に試しに当てたテーマ（同じものを当て直さない）
    previewed: Option<usize>,
}

impl Themes {
    pub(super) fn new(names: Vec<SharedString>, current: SharedString) -> Self {
        let mut themes = Self {
            names,
            current,
            shown: Vec::new(),
            previewed: None,
        };
        themes.narrow("");
        themes
    }

    /// 打った文字で絞り込み、一致の良い順に並べ直す
    pub(super) fn narrow(&mut self, query: &str) {
        let texts: Vec<Vec<&str>> = self.names.iter().map(|name| vec![name.as_ref()]).collect();
        self.shown = fuzzy::rank(&Query::new(query), &texts, &[])
            .into_iter()
            .map(|ranked| ranked.index)
            .collect();
    }

    /// 並べた `row` 行目のテーマの名前（空の名前は選べないものとして扱う）
    pub(super) fn name(&self, row: usize) -> Option<NonBlank> {
        let index = *self.shown.get(row)?;
        self.names.get(index).and_then(|name| NonBlank::parse(name))
    }

    /// 並べた `row` 行目のテーマを試しに当てるときの名前。最後に当てたものと同じなら `None`
    pub(super) fn preview(&mut self, row: usize) -> Option<NonBlank> {
        let index = *self.shown.get(row)?;
        if self.previewed == Some(index) {
            return None;
        }
        self.previewed = Some(index);
        self.name(row)
    }

    /// 開いたときに当たっていたテーマの行（一覧にないテーマなら `None`）
    pub(super) fn current_row(&self) -> Option<usize> {
        self.shown
            .iter()
            .position(|&index| self.names.get(index) == Some(&self.current))
    }

    pub(super) fn list(&self, command: Command) -> AnyElement {
        let items = self.shown.iter().filter_map(|&index| {
            let name = self.names.get(index)?;
            Some(
                CommandItem::new()
                    .label(name.clone())
                    .checked(*name == self.current),
            )
        });
        command
            .items(items)
            .filterable(false)
            .placeholder(t("Select Theme"))
            .into_any_element()
    }
}
