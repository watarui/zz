//! コマンドの一覧と、一覧の 1 行の形（Vim の `:` の一覧も同じ形を使う）。

use std::rc::Rc;

use gpui_kit::component::{
    command::{Command, CommandItem},
    h_flex,
    kbd::Kbd,
};
use gpui_kit::{Action, AnyElement, IntoElement as _, ParentElement as _, Styled as _, div};

use crate::i18n::t;
use crate::palette;

/// コマンドパレットの一覧
pub(super) fn list(
    command: Command,
    entries: &[palette::Entry],
    muted: gpui_kit::Hsla,
) -> AnyElement {
    let items = entries.iter().map(|entry| entry_row(entry, muted));
    command
        .items(items)
        .placeholder(t("Search commands"))
        .into_any_element()
}

/// コマンドの項目の行（名前・添え書き・キーの割り当て。探すための語も付ける）
pub(super) fn entry_row(entry: &palette::Entry, muted: gpui_kit::Hsla) -> CommandItem {
    row(
        entry.english.clone(),
        entry.label.clone(),
        entry_action(entry),
        muted,
    )
    .keywords(entry.search_terms())
}

/// 項目が送る Action（キーの割り当てを出すため。Action を送る項目だけ）
fn entry_action(entry: &palette::Entry) -> Option<Rc<dyn Action>> {
    match &entry.run {
        palette::Run::Action(action) => Some(Rc::from(action.boxed_clone())),
        _ => None,
    }
}

/// パレットの 1 行: 左に名前、そのすぐ右に添え書き（小さく薄く）、右端にキーの割り当て。
///
/// 行を 2 段にしないため、添え書きは名前と同じ行に置き、幅が足りなければ添え書きのほうを切る。
/// 右端はキーの割り当てだけに使う（Zed と同じ）
pub(super) fn row(
    title: String,
    detail: String,
    action: Option<Rc<dyn Action>>,
    muted: gpui_kit::Hsla,
) -> CommandItem {
    CommandItem::new()
        .label(title.clone())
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
                        .child(div().flex_shrink_0().child(title.clone()))
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_xs()
                                .text_color(muted)
                                .child(detail.clone()),
                        ),
                )
                .children(keys.map(|keys| div().flex_shrink_0().child(keys)))
        })
}
