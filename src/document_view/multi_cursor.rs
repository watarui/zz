//! 複数カーソル: 「次の同じ語を選ぶ」。
//!
//! 1 回目はカーソルのある語を選び、2 回目からは同じ文字列の次の出現を選択に足す（エディタコンポーネントの複数の選択）。
//! どこを選ぶかは `zz-core` の [`occurrence`]。足してきた範囲は、エディタコンポーネントの選択の一覧（`selections`）
//! から読む（zz の側では覚えない）。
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
        let text = self.text(cx);
        // 主の選択が先頭、ほかは前から順（エディタコンポーネントの決まり）
        let selections: Vec<Range<usize>> = self
            .editor
            .read(cx)
            .selections()
            .into_iter()
            .map(|(range, _)| range)
            .collect();
        let selection = selections.first().cloned().unwrap_or_default();
        // Vim の `Q` で置いたカーソルは消す（2 つの仕組みを同時に持たない。`gQ` で戻せる）
        let placed = self.vim.machine.placed_cursors().len();
        if placed > 0 {
            self.vim.machine.clear_placed_cursors(selection.start);
            log::debug!("cursors.cleared count={placed}");
        }
        // 主の選択が空なら、カーソルのある語を選んで始め直す（ほかの選択は消える）
        if selection.is_empty() {
            let Some(word) = occurrence::word_at(&text, selection.start) else {
                return;
            };
            self.select(word, cx);
        } else {
            // 主の選択の文字列の、主の選択より後ろ（端で頭へ回る）で、どの選択とも重ならない最初の出現。
            // 足した出現は主の選択の後ろへ順に並ぶので、主の選択の終わりから探すと、最後に足した出現の次が見つかる
            let next = text.get(selection.clone()).and_then(|needle| {
                occurrence::next_occurrence(&text, needle, selection.end, &selections)
            });
            match next {
                Some(next) => {
                    self.editor
                        .update(cx, |state, cx| state.add_selection(next.clone(), cx));
                    // 足した出現の上下に 3 段を空けて見せる（エディタコンポーネントは余白なしで寄せる）
                    self.reveal(next.end, cx);
                }
                None => self.show_notice(Shown::info(&Message::new("No other occurrences"))),
            }
        }
        self.expect_current_selection(cx);
        cx.notify();
    }
}
