//! Vim の `:` で開くパレット。
//!
//! コマンドパレットと同じ場所に開き（入力欄に `:` は入れない）、打つたびに候補を作り直す。
//! 候補の並びと選んだものの判断は `zz-core` の [`ExPalette`]。ここは候補を行の形にするだけ。
//!
//! 開いている間、Vim はコマンドラインの状態のまま待つ（Visual モードから開いたなら、選択を見せたまま待ち、決めたら
//! Normal モードへ戻って選択の始まりから実行するため）。
//! Vim に渡す・取り消すのはウインドウ（[`super::PaletteEvent::SubmitEx`] と `Dismissed` を受けて）。

use gpui_kit::component::command::Command;
use gpui_kit::{AnyElement, IntoElement as _};
use zz_core::app::ex_palette::{ExChoice, ExItem, ExPalette, RecentExCommands, SearchTerms};

use super::PaletteEvent;
use super::commands::{self, Colors, Marked, entry_row, row};
use crate::i18n::t;
use crate::palette_entries;

pub(super) struct Ex {
    /// ふつうのコマンド（候補は [`ExItem::AppCommand`] の番号でこの並びを指す）
    entries: Vec<palette_entries::Entry>,
    palette: ExPalette,
}

impl Ex {
    pub(super) fn new(entries: Vec<palette_entries::Entry>, recent: RecentExCommands) -> Self {
        let palette = ExPalette::new(
            entries
                .iter()
                .map(|entry| {
                    SearchTerms::new(
                        std::iter::once(entry.name.clone()).chain(entry.search_terms()),
                    )
                })
                .collect(),
        )
        .with_recent(recent);
        Self { entries, palette }
    }

    /// 入力欄が `query` のとき、`row` 行目を選んだらすること
    pub(super) fn choose(&self, query: &str, row: usize) -> Option<ExChoice> {
        self.palette.choose(query, row)
    }

    /// `index` 番目のふつうのコマンドを選んだときのイベント
    pub(super) fn run(&self, index: usize) -> Option<PaletteEvent> {
        self.entries.get(index).map(commands::run)
    }

    pub(super) fn list(&self, command: Command, query: &str, colors: Colors) -> AnyElement {
        let rows = self
            .palette
            .items(query)
            .into_iter()
            .filter_map(|item| match item {
                ExItem::Run(text) => Some(row(
                    Marked::plain(format!(":{}", text.as_str())),
                    Marked::plain(""),
                    None,
                    None,
                    colors,
                )),
                ExItem::Recent(text) => Some(row(
                    Marked::plain(format!(":{}", text.as_str())),
                    Marked::plain(t("recently used")),
                    None,
                    None,
                    colors,
                )),
                ExItem::Catalog(entry) => Some(row(
                    Marked::plain(format!(":{}", entry.name)),
                    Marked::plain(t(entry.description)),
                    None,
                    None,
                    colors,
                )),
                ExItem::AppCommand(index) => self
                    .entries
                    .get(index)
                    .map(|entry| entry_row(entry, &[], None, colors)),
            });
        command
            .items(rows)
            .filterable(false)
            .placeholder(t("Vim command (w  %s/old/new/g  ls)"))
            .into_any_element()
    }
}
