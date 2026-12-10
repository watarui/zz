//! 複数カーソル: 「次の同じ語を選ぶ」。
//!
//! 1 回目はカーソルのある語を選び、2 回目からは同じ文字列の次の出現を選択に足す（エディタコンポーネントの複数の選択）。
//! どこを選ぶかは `zz-core` の [`occurrence`]。足した範囲はここで覚えておく
//! （エディタコンポーネントから今の選択の一覧を読む手段がないため）。
//!
//! Vim の Normal / Visual では使えない（Vim は選択を 1 つとして扱い、足した選択を戻してしまう）。
//! Insert モードか Vim OFF のときに使う。Markdown のプレビューでは使えない（検索と同じく知らせる）。

use std::ops::Range;

use gpui_kit::{Context, Window};
use zz_core::i18n::Message;
use zz_core::pattern::occurrence;

use super::DocumentView;
use super::notices::Shown;
use crate::actions::SelectNextOccurrence;

impl DocumentView {
    /// 足してきた選択を、今の選択 `selection` がその 1 つのときだけ残す。そうでなければ（ほかの所を選んだ・打って
    /// 書き換えた所へカーソルが動いた）古いので捨てる
    pub(super) fn keep_occurrences_with(&mut self, selection: &Range<usize>) {
        if !self.occurrences.contains(selection) {
            self.occurrences.clear();
        }
    }

    pub(super) fn select_next_occurrence(
        &mut self,
        _: &SelectNextOccurrence,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // プレビューでは、隠したエディタの選択を黙って動かさない
        if self.refuses_find_in_preview(cx) {
            return;
        }
        if !self.typing_directly() {
            self.show_notice(Shown::error(&Message::new(
                "Select Next Occurrence works only in Insert mode or with Vim off",
            )));
            cx.notify();
            return;
        }
        let (text, selection) = (self.text(cx), self.editor.read(cx).selected_range());
        // Vim の `Q` で置いたカーソルは消す（2 つの仕組みを同時に持たない。`gQ` で戻せる）
        let placed = self.vim.machine.placed_cursors().len();
        if placed > 0 {
            self.vim.machine.clear_placed_cursors(selection.start);
            log::debug!("cursors.cleared count={placed}");
        }
        // 足してきた範囲のどれかが今の選択なら続き。そうでなければ今の選択から始め直す
        self.keep_occurrences_with(&selection);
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
                    self.editor
                        .update(cx, |state, cx| state.add_selection(next.clone(), cx));
                    // 足した出現の上下に 3 段を空けて見せる（エディタコンポーネントは余白なしで寄せる）
                    self.reveal(next.end, cx);
                    self.occurrences.push(next);
                }
                None => self.show_notice(Shown::info(&Message::new("No other occurrences"))),
            }
        }
        self.expect_current_selection(cx);
        cx.notify();
    }
}
