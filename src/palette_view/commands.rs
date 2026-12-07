//! コマンドの一覧と、一覧の 1 行の形（Vim の `:` の一覧も同じ形を使う）。
//!
//! 打った文字での絞り込みと並べ替えは、一覧のコンポーネントに任せず `zz-core` のあいまい検索
//! （[`fuzzy`]）でする。一覧には並べ替えた項目だけを渡す（`filterable(false)`）ので、一覧が返す行の番号は
//! 並べ替えたあとの何番目か（[`Commands::chosen`] で項目に戻す）。
//!
//! 一致した文字は、あいまい検索が返した位置（[`fuzzy::highlights`] で書記素の境界に広げたもの）を
//! 少し太くして見せる（[`Marked`]）。色は増やさない: 名前は行の文字の色のまま、薄い添え書きは
//! 一覧の文字の色まで濃くする。ファイルの検索とテーマの選択も同じ形で強調する。

#[cfg(test)]
use std::fmt::Write as _;
use std::ops::Range;
use std::rc::Rc;

use gpui_kit::component::{
    command::{Command, CommandItem},
    h_flex,
    kbd::Kbd,
};
use gpui_kit::{
    Action, AnyElement, FontWeight, HighlightStyle, Hsla, IntoElement as _, ParentElement as _,
    SharedString, Styled as _, StyledText, div,
};
use zz_core::app::fuzzy::{self, FuzzyQuery, Ranked};

use super::PaletteEvent;
use crate::i18n::t;
use crate::palette_entries;

/// 一覧の文字の色（添え書きの薄い色と、一覧のふつうの文字の色）
#[derive(Clone, Copy)]
pub(super) struct Colors {
    pub(super) muted: Hsla,
    pub(super) text: Hsla,
}

impl Colors {
    /// 名前の中の一致した文字（太さだけ変え、色は行の文字の色のまま。選んでいる行でも同じ）
    pub(super) fn matched_title() -> HighlightStyle {
        HighlightStyle {
            font_weight: Some(FontWeight::SEMIBOLD),
            ..HighlightStyle::default()
        }
    }

    /// 薄い添え書きの中の一致した文字（太くして、一覧のふつうの文字の色まで濃くする）
    pub(super) fn matched_detail(self) -> HighlightStyle {
        HighlightStyle {
            color: Some(self.text),
            ..Self::matched_title()
        }
    }
}

/// コマンドパレットの中身
pub(super) struct Commands {
    entries: Vec<palette_entries::Entry>,
    /// 最近使った項目の番号（新しい順）
    recent: Vec<usize>,
    /// 今の入力で並べた項目（並べる順）
    shown: Vec<Ranked>,
}

impl Commands {
    pub(super) fn new(entries: Vec<palette_entries::Entry>, recent: Vec<usize>) -> Self {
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
        let texts: Vec<Vec<&str>> = self
            .entries
            .iter()
            .map(palette_entries::Entry::texts)
            .collect();
        self.shown = fuzzy::rank(&FuzzyQuery::new(query), &texts, &self.recent);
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
            .map(|entry| entry.name.clone())
            .collect()
    }

    /// 並べている行の名前と添え書き（強調する文字を `[…]` で囲む。並べる順）
    #[cfg(test)]
    pub(super) fn marked_rows(&self) -> Vec<String> {
        self.shown
            .iter()
            .filter_map(|ranked| self.entries.get(ranked.index).map(|entry| (entry, ranked)))
            .map(|(entry, ranked)| {
                let (title, detail) = marked(entry, &ranked.positions);
                Marked::bracketed_row(&title, &detail)
            })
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

/// 項目を選んだときのイベント（実行することと、最近使ったものとして覚えるコマンド）
pub(super) fn run(entry: &palette_entries::Entry) -> PaletteEvent {
    PaletteEvent::Run {
        run: entry.run.clone(),
        id: entry.id,
    }
}

/// コマンドの項目の行（名前・添え書き・キーの割り当て）。`positions` は一致した文字の位置
/// （[`palette_entries::Entry::texts`] の何番目か・バイトの位置）で、名前（0 番目）と添え書き（1 番目）の文字を強調する
pub(super) fn entry_row(
    entry: &palette_entries::Entry,
    positions: &[(usize, usize)],
    colors: Colors,
) -> CommandItem {
    let (title, detail) = marked(entry, positions);
    row(title, detail, entry_action(entry), colors)
}

/// 項目の行に出す名前（[`palette_entries::Entry::texts`] の 0 番目）と添え書き（1 番目）と、それぞれの強調する文字
fn marked(entry: &palette_entries::Entry, positions: &[(usize, usize)]) -> (Marked, Marked) {
    (
        Marked::new(entry.name.clone(), positions, 0),
        Marked::new(entry.label.clone(), positions, 1),
    )
}

/// 項目が送る Action（キーの割り当てを出すため。Action を送る項目だけ）
fn entry_action(entry: &palette_entries::Entry) -> Option<Rc<dyn Action>> {
    match &entry.run {
        palette_entries::Run::Action(action) => Some(Rc::from(action.boxed_clone())),
        _ => None,
    }
}

/// 行に出す文と、強調する範囲（バイト。書記素の境界で、昇順）
pub(super) struct Marked {
    text: SharedString,
    ranges: Vec<Range<usize>>,
}

impl Marked {
    /// 候補の `nth` 番目の文字列 `text`。一致した位置（`positions`: 何番目の文字列か・バイトの位置）のうち、
    /// この文字列のものを強調する
    pub(super) fn new(
        text: impl Into<SharedString>,
        positions: &[(usize, usize)],
        nth: usize,
    ) -> Self {
        let text = text.into();
        let ranges = fuzzy::highlights(positions, nth, &text);
        Self { text, ranges }
    }

    /// 強調しない文
    pub(super) fn plain(text: impl Into<SharedString>) -> Self {
        Self::new(text, &[], 0)
    }

    /// 一致した文字を `style` で描く文
    pub(super) fn styled(&self, style: HighlightStyle) -> StyledText {
        let highlights = self.ranges.iter().map(|range| (range.clone(), style));
        StyledText::new(self.text.clone()).with_highlights(highlights)
    }

    /// 強調する文字を `[…]` で囲んだ文（テストで、どこを強調するかを読む）
    #[cfg(test)]
    pub(super) fn bracketed(&self) -> String {
        let mut text = String::new();
        let mut done = 0;
        for range in &self.ranges {
            let _ = write!(
                text,
                "{}[{}]",
                &self.text[done..range.start],
                &self.text[range.clone()]
            );
            done = range.end;
        }
        text.push_str(&self.text[done..]);
        text
    }

    /// 行の名前と添え書き（添え書きが空なら名前だけ）を `[…]` で囲んで並べた文
    #[cfg(test)]
    pub(super) fn bracketed_row(title: &Self, detail: &Self) -> String {
        if detail.text.is_empty() {
            title.bracketed()
        } else {
            format!("{} | {}", title.bracketed(), detail.bracketed())
        }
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
                        .child(
                            div()
                                .flex_shrink_0()
                                .child(title.styled(Colors::matched_title())),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_xs()
                                .text_color(colors.muted)
                                .child(detail.styled(colors.matched_detail())),
                        ),
                )
                .children(keys.map(|keys| div().flex_shrink_0().child(keys)))
        })
}
