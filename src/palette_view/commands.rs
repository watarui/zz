//! コマンドの一覧と、一覧の 1 行の形（Vim の `:` の一覧も同じ形を使う）。
//!
//! 打った文字での絞り込みと並べ替えは、一覧のコンポーネントに任せず `zz-core` のあいまい検索
//! （[`fuzzy`]）でする。一覧には並べ替えた項目だけを渡す（`filterable(false)`）ので、一覧が返す行の番号は
//! 並べ替えたあとの何番目か（[`Commands::chosen`] で項目に戻す）。一致した文字は強調して見せる。

use std::rc::Rc;

use gpui_kit::component::{
    command::{Command, CommandItem},
    h_flex,
    kbd::Kbd,
};
use gpui_kit::{
    Action, AnyElement, HighlightStyle, Hsla, IntoElement as _, ParentElement as _, SharedString,
    Styled as _, StyledText, div,
};
use zz_core::search::fuzzy::{self, Query, Ranked};

use super::PaletteEvent;
use crate::i18n::t;
use crate::palette;

/// 一覧の文字の色（添え書きの薄い色と、一致した文字の強調の色）
#[derive(Clone, Copy)]
pub(super) struct Colors {
    pub(super) muted: Hsla,
    pub(super) matched: Hsla,
}

/// コマンドパレットの中身
pub(super) struct Commands {
    entries: Vec<palette::Entry>,
    /// 最近使った項目の番号（新しい順）
    recent: Vec<usize>,
    /// 今の入力で並べた項目（並べる順）
    shown: Vec<Ranked>,
}

impl Commands {
    pub(super) fn new(entries: Vec<palette::Entry>, recent: Vec<usize>) -> Self {
        let mut commands = Self {
            entries,
            recent,
            shown: Vec::new(),
        };
        commands.narrow("");
        commands
    }

    /// 打った文字で絞り込み、一致の良い順に並べ直す。入力が空なら最近使ったものを上に、
    /// 入力があれば点数が同じときだけ最近使ったものを上にする
    pub(super) fn narrow(&mut self, query: &str) {
        let texts: Vec<Vec<&str>> = self.entries.iter().map(palette::Entry::texts).collect();
        self.shown = fuzzy::rank(&Query::new(query), &texts, &self.recent);
    }

    /// 並べた `row` 行目の項目で決めたときのイベント
    pub(super) fn chosen(&self, row: usize) -> Option<PaletteEvent> {
        self.entries.get(self.shown.get(row)?.index).map(run)
    }

    /// 並べている項目の主に出す名前（並べる順）
    #[cfg(test)]
    pub(super) fn names(&self) -> Vec<String> {
        self.shown
            .iter()
            .filter_map(|ranked| self.entries.get(ranked.index))
            .map(|entry| entry.english.clone())
            .collect()
    }

    pub(super) fn list(&self, command: Command, colors: Colors) -> AnyElement {
        let items = self.shown.iter().filter_map(|ranked| {
            let entry = self.entries.get(ranked.index)?;
            Some(entry_row(entry, &ranked.positions, colors))
        });
        command
            .items(items)
            .filterable(false)
            .placeholder(t("Search commands"))
            .into_any_element()
    }
}

/// 項目を選んだときのイベント（実行することと、最近使ったものとして覚える ID）
pub(super) fn run(entry: &palette::Entry) -> PaletteEvent {
    PaletteEvent::Run {
        run: entry.run.clone(),
        id: entry.id,
    }
}

/// コマンドの項目の行（名前・添え書き・キーの割り当て）。`positions` は一致した文字の位置
/// （[`palette::Entry::texts`] の何番目か・バイトの位置）で、名前（0 番目）と添え書き（1 番目）の文字を強調する
pub(super) fn entry_row(
    entry: &palette::Entry,
    positions: &[(usize, usize)],
    colors: Colors,
) -> CommandItem {
    row(
        Marked::new(entry.english.clone(), positions, 0),
        Marked::new(entry.label.clone(), positions, 1),
        entry_action(entry),
        colors,
    )
}

/// 項目が送る Action（キーの割り当てを出すため。Action を送る項目だけ）
fn entry_action(entry: &palette::Entry) -> Option<Rc<dyn Action>> {
    match &entry.run {
        palette::Run::Action(action) => Some(Rc::from(action.boxed_clone())),
        _ => None,
    }
}

/// 行に出す文と、強調する文字の位置（バイト）
pub(super) struct Marked {
    text: SharedString,
    at: Vec<usize>,
}

impl Marked {
    /// 候補の `nth` 番目の文字列 `text`。一致した位置（`positions`: 何番目の文字列か・バイトの位置）のうち、
    /// この文字列のものを強調する
    pub(super) fn new(
        text: impl Into<SharedString>,
        positions: &[(usize, usize)],
        nth: usize,
    ) -> Self {
        Self {
            text: text.into(),
            at: positions
                .iter()
                .filter(|(text, _)| *text == nth)
                .map(|(_, at)| *at)
                .collect(),
        }
    }

    /// 強調しない文
    pub(super) fn plain(text: impl Into<SharedString>) -> Self {
        Self::new(text, &[], 0)
    }

    /// 一致した文字を `color` で描く文
    pub(super) fn styled(&self, color: Hsla) -> StyledText {
        let style = HighlightStyle {
            color: Some(color),
            ..HighlightStyle::default()
        };
        let highlights: Vec<_> = self
            .at
            .iter()
            .filter_map(|&at| {
                let ch = self.text.get(at..)?.chars().next()?;
                Some((at..at + ch.len_utf8(), style))
            })
            .collect();
        StyledText::new(self.text.clone()).with_highlights(highlights)
    }
}

/// パレットの 1 行: 左に名前、そのすぐ右に添え書き（小さく薄く）、右端にキーの割り当て。
///
/// 行を 2 段にしないため、添え書きは名前と同じ行に置き、幅が足りなければ添え書きのほうを切る。
/// 右端はキーの割り当てだけに使う（Zed と同じ）
pub(super) fn row(
    title: Marked,
    detail: Marked,
    action: Option<Rc<dyn Action>>,
    colors: Colors,
) -> CommandItem {
    CommandItem::new()
        .label(title.text.clone())
        .child(move |window, _| {
            let keys = action
                .as_ref()
                .and_then(|action| Kbd::binding_for_action(action.as_ref(), None, window));
            h_flex()
                .w_full()
                .gap_4()
                .child(
                    h_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_3()
                        .items_baseline()
                        .child(div().flex_shrink_0().child(title.styled(colors.matched)))
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_xs()
                                .text_color(colors.muted)
                                .child(detail.styled(colors.matched)),
                        ),
                )
                .children(keys.map(|keys| div().flex_shrink_0().child(keys)))
        })
}
