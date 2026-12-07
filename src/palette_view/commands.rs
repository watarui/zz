//! コマンドの一覧と、一覧の 1 行の形（Vim の `:` の一覧とすべてを検索も同じ形を使う）。
//!
//! 打った文字での絞り込みと並べ替えは、一覧のコンポーネントに任せず `zz-core` のあいまい検索
//! （[`fuzzy`]）でする。並べ方はすべてを検索の `>` と同じもの（[`zz_core::app::search_everywhere`] の
//! [`Query::Commands`]）で、入力が空なら最近使ったものを上にして、その行の右に薄く `recently used` と添える
//! （[`recently_used`]）。一覧には並べ替えた項目だけを渡す（`filterable(false)`）ので、一覧が返す行の番号は
//! 並べ替えたあとの何番目か（[`Commands::chosen`] で項目に戻す）。
//!
//! 一致した文字は、あいまい検索が返した位置（[`fuzzy::emphasis`] で書記素の境界に広げたもの）を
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
use zz_core::app::fuzzy::{self, FuzzyQuery};
use zz_core::app::search_everywhere::{Candidates, Listed, Query, Row};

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
    /// 今の入力で並べた項目（並べる順。行は [`Row::Command`] だけ）
    shown: Vec<Listed>,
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
    /// 入力があれば点数が同じときだけ最近使ったものを上にする。
    ///
    /// 並べ方はすべてを検索の `>` のあとと同じ（ファイルを渡さない [`Query::Commands`]）。入力欄の文字は
    /// 読み分けずにそのまま渡す（コマンドパレットでは `>` もふつうの字）
    pub(super) fn narrow(&mut self, query: &str) {
        let texts: Vec<Vec<&str>> = self
            .entries
            .iter()
            .map(palette_entries::Entry::texts)
            .collect();
        let candidates = Candidates {
            commands: &texts,
            recent_commands: &self.recent,
            files: &[],
        };
        self.shown = candidates.list(&Query::Commands(FuzzyQuery::new(query)));
    }

    /// 並べた行の項目
    fn entry_at(&self, listed: &Listed) -> Option<&palette_entries::Entry> {
        match listed.row {
            Row::Command(index) => self.entries.get(index),
            Row::File(_) => None,
        }
    }

    /// 並べた `row` 行目の項目で決めたときのイベント
    pub(super) fn chosen(&self, row: usize) -> Option<PaletteEvent> {
        self.entry_at(self.shown.get(row)?).map(run)
    }

    /// 並べている項目の主に出す名前（並べる順）
    #[cfg(test)]
    pub(super) fn names(&self) -> Vec<String> {
        self.shown
            .iter()
            .filter_map(|listed| self.entry_at(listed))
            .map(|entry| entry.name.clone())
            .collect()
    }

    /// 並べている行の名前と添え書き（強調する文字を `[…]` で囲み、印は `<…>`。並べる順）
    #[cfg(test)]
    pub(super) fn marked_rows(&self) -> Vec<String> {
        self.shown
            .iter()
            .filter_map(|listed| Some((self.entry_at(listed)?, listed)))
            .map(|(entry, listed)| {
                let (title, detail) = marked(entry, listed.positions());
                Marked::bracketed_row(&title, &detail, recently_used(listed))
            })
            .collect()
    }

    pub(super) fn list(&self, command: Command, colors: Colors) -> AnyElement {
        let items = self.shown.iter().filter_map(|listed| {
            let entry = self.entry_at(listed)?;
            Some(entry_row(
                entry,
                listed.positions(),
                recently_used(listed),
                colors,
            ))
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

/// 入力が空で、最近使ったので上に来ている行に添える印（コマンドパレットとすべてを検索で同じ）
pub(super) fn recently_used(listed: &Listed) -> Option<&'static str> {
    listed.recently_used().then(|| t("recently used"))
}

/// コマンドの項目の行（名前・添え書き・印・キーの割り当て）。`positions` は一致した文字の位置
/// （[`palette_entries::Entry::texts`] の何番目か・バイトの位置）で、名前（0 番目）と添え書き（1 番目）の文字を強調する
pub(super) fn entry_row(
    entry: &palette_entries::Entry,
    positions: &[(usize, usize)],
    note: Option<&'static str>,
    colors: Colors,
) -> CommandItem {
    let (title, detail) = marked(entry, positions);
    row(title, detail, note, entry_action(entry), colors)
}

/// 項目の行に出す名前（[`palette_entries::Entry::texts`] の 0 番目）と添え書き（1 番目）と、それぞれの強調する文字
pub(super) fn marked(
    entry: &palette_entries::Entry,
    positions: &[(usize, usize)],
) -> (Marked, Marked) {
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
        let ranges = fuzzy::emphasis(positions, nth, &text);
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

    /// 行の名前と添え書き（添え書きが空なら名前だけ）を `[…]` で囲んで並べ、印があれば `<…>` で後ろに付けた文
    #[cfg(test)]
    pub(super) fn bracketed_row(title: &Self, detail: &Self, note: Option<&str>) -> String {
        let row = if detail.text.is_empty() {
            title.bracketed()
        } else {
            format!("{} | {}", title.bracketed(), detail.bracketed())
        };
        match note {
            Some(note) => format!("{row} <{note}>"),
            None => row,
        }
    }
}

/// パレットの 1 行: 左に名前、そのすぐ右に添え書き（小さく薄く）、右に印（添え書きと同じく小さく薄く）、
/// 右端にキーの割り当て。
///
/// 行を 2 段にしないため、添え書きは名前と同じ行に置き、幅が足りなければ添え書きのほうを切る。
/// 右端はキーの割り当てだけに使う（Zed と同じ）。印（`recently used` `open`）はキーの左隣
pub(super) fn row(
    title: Marked,
    detail: Marked,
    note: Option<&'static str>,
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
                .children(note.map(|note| {
                    div()
                        .flex_shrink_0()
                        .text_xs()
                        .text_color(colors.muted)
                        .child(note)
                }))
                .children(keys.map(|keys| div().flex_shrink_0().child(keys)))
        })
}
