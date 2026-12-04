//! 複数カーソル: 「次の同じ語を選ぶ」。
//!
//! 1 回目はカーソルのある語を選び、2 回目からは同じ文字列の次の出現を選択に足す（エディタコンポーネントの複数の選択）。
//! どこを選ぶかは `zz-core` の [`occurrence`]。足した範囲はここで覚えておく
//! （エディタコンポーネントから今の選択の一覧を読む手段がないため）。
//!
//! Vim の Normal / Visual では使えない（Vim は選択を 1 つとして扱い、足した選択を戻してしまう）。
//! Insert モードか Vim OFF のときに使う。

use gpui_kit::{Context, Window};
use zz_core::search::occurrence;

use super::DocumentView;
use super::messages::Severity;
use crate::i18n::t;

gpui_kit::actions!(
    zz,
    [
        /// カーソルのある語を選ぶ。選んでいれば、同じ文字列の次の出現を選択に足す
        SelectNextOccurrence,
    ]
);

impl DocumentView {
    pub(super) fn select_next_occurrence(
        &mut self,
        _: &SelectNextOccurrence,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.typing_directly() {
            self.notify_message(
                t("Select Next Occurrence works only in Insert mode or with Vim off"),
                Severity::Error,
            );
            cx.notify();
            return;
        }
        let (text, selection) = {
            let state = self.state.read(cx);
            (state.text().to_string(), state.selected_range())
        };
        // 足してきた範囲のどれかが今の選択なら続き。そうでなければ今の選択から始め直す
        if !self.occurrences.contains(&selection) {
            self.occurrences.clear();
        }
        if selection.is_empty() {
            let Some(word) = occurrence::word_at(&text, selection.start) else {
                return;
            };
            self.select(word.clone(), cx);
            self.occurrences = vec![word];
        } else {
            if self.occurrences.is_empty() {
                self.occurrences.push(selection.clone());
            }
            let after = self
                .occurrences
                .last()
                .map_or(selection.end, |last| last.end);
            let next = text.get(selection.clone()).and_then(|needle| {
                occurrence::next_occurrence(&text, needle, after, &self.occurrences)
            });
            match next {
                Some(next) => {
                    self.state
                        .update(cx, |state, cx| state.add_selection(next.clone(), cx));
                    self.occurrences.push(next);
                }
                None => self.notify_message(t("No other occurrences"), Severity::Info),
            }
        }
        self.expect_current_selection(cx);
        cx.notify();
    }
}
