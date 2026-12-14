//! コマンドの項目の一覧の 1 行の形（すべてを検索と Vim の `:` の一覧で使う）。
//!
//! 一致した文字は、あいまい検索が返した位置（[`fuzzy::emphasis`] で書記素の境界に広げたもの）を
//! 一致の色（[`crate::theme::palette_match_color`]）で見せる（[`Marked`]）。太さは変えない（太さの段が少ない
//! フォントでは見分けにくい）。名前も薄い添え書きも同じ色にする。ファイルの検索とテーマの選択も同じ形で強調する。

#[cfg(test)]
use std::fmt::Write as _;
use std::ops::Range;
use std::rc::Rc;

use gpui_kit::component::{command::CommandItem, h_flex, kbd::Kbd};
use gpui_kit::{
    Action, HighlightStyle, Hsla, ParentElement as _, SharedString, Styled as _, StyledText, div,
};
use zz_core::app::fuzzy;
use zz_core::app::search_everywhere::Listed;

use super::PaletteEvent;
use crate::i18n::t;
use crate::palette_entries;

/// 一覧の文字の色（添え書きの薄い色と、一致した文字の色）
#[derive(Clone, Copy)]
pub(super) struct Colors {
    pub(super) muted: Hsla,
    pub(super) matched: Hsla,
}

impl Colors {
    /// 名前と添え書きの中の一致した文字（色だけ変える。選んでいる行でも同じ）
    pub(super) fn matched(self) -> HighlightStyle {
        HighlightStyle {
            color: Some(self.matched),
            ..HighlightStyle::default()
        }
    }
}

/// 項目を選んだときのイベント（実行することと、最近使ったものとして覚えるコマンド）
pub(super) fn run(entry: &palette_entries::Entry) -> PaletteEvent {
    PaletteEvent::Run {
        run: entry.run.clone(),
        id: entry.id,
    }
}

/// 入力が空で、最近使ったので上に来ている行に添える印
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
                        .child(div().flex_shrink_0().child(title.styled(colors.matched())))
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_xs()
                                .text_color(colors.muted)
                                .child(detail.styled(colors.matched())),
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
