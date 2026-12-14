//! テーマの選択。
//!
//! 今のテーマの行を選んだ状態で開く（開いてすぐ決めても、テーマは変わらない）。
//! 選んでいる行のテーマを試しに当て（[`super::PaletteEvent::PreviewTheme`]）、決めたら
//! [`super::PaletteEvent::ChooseTheme`] を返す。決めたテーマを当てる・閉じたら設定のテーマに戻すのはウインドウ。
//! 打った文字での絞り込みと並べ替え・一致した文字の強調は、コマンドの一覧と同じく `zz-core` のあいまい検索。

use gpui_kit::component::{
    command::{Command, CommandItem},
    h_flex,
};
use gpui_kit::{AnyElement, IntoElement as _, ParentElement as _, SharedString, Styled as _};
use zz_core::app::fuzzy::{self, FuzzyQuery, Ranked};
use zz_core::config::NonBlank;

use super::commands::{Colors, Marked};
use crate::i18n::t;

pub(super) struct Themes {
    names: Vec<SharedString>,
    /// 開いたときに当たっていたテーマ（印を付ける）
    current: SharedString,
    /// 今の入力で並べたテーマ（[`Self::names`] の何番目か・一致した文字の位置。並べる順）
    shown: Vec<Ranked>,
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
        self.shown = fuzzy::rank(&FuzzyQuery::new(query), &texts, &[]);
    }

    /// 並べた `row` 行目のテーマの名前（空の名前は選べないものとして扱う）
    pub(super) fn name(&self, row: usize) -> Option<NonBlank> {
        let index = self.shown.get(row)?.index;
        self.names.get(index).and_then(|name| NonBlank::parse(name))
    }

    /// 並べた `row` 行目のテーマを試しに当てるときの名前。最後に当てたものと同じなら `None`
    pub(super) fn preview(&mut self, row: usize) -> Option<NonBlank> {
        let index = self.shown.get(row)?.index;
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
            .position(|ranked| self.names.get(ranked.index) == Some(&self.current))
    }

    /// 行に出す名前と、強調する文字
    fn marked(&self, ranked: &Ranked) -> Option<(&SharedString, Marked)> {
        let name = self.names.get(ranked.index)?;
        Some((name, Marked::new(name.clone(), &ranked.positions, 0)))
    }

    /// 並べている行の名前（強調する文字を `[…]` で囲む。並べる順）
    #[cfg(test)]
    pub(super) fn marked_rows(&self) -> Vec<String> {
        self.shown
            .iter()
            .filter_map(|ranked| self.marked(ranked))
            .map(|(_, marked)| marked.bracketed())
            .collect()
    }

    pub(super) fn list(&self, command: Command, colors: Colors) -> AnyElement {
        let items = self.shown.iter().filter_map(|ranked| {
            let (name, marked) = self.marked(ranked)?;
            // 行の中身を自分で描いても、今のテーマの印（右端の印）は一覧のコンポーネントが付ける
            Some(
                CommandItem::new()
                    .label(name.clone())
                    .checked(*name == self.current)
                    .child(move |_, _| {
                        h_flex()
                            .flex_1()
                            .items_center()
                            .child(marked.styled(colors.matched()))
                    }),
            )
        });
        command
            .items(items)
            .filterable(false)
            .placeholder(t("Select Theme"))
            .into_any_element()
    }
}
