//! 選択の要約（ステータスバーの位置の左に出す。テキストは行数と文字数、表は個数・合計・平均）。
//!
//! 数えるのは `zz-core` の純粋な関数（[`zz_core::text::selection_summary`] と [`zz_core::sheet::summary`]）、
//! どの文を出すかを決めるのも `zz-core`（[`zz_core::app::selection_summary`]）。
//! 数える量は選択の広さに比例するので、描くたびには数え直さない。何を選んでいるか（[`Selected`]）と結果を
//! 組にして 1 つ覚え、次に描くときも同じものを選んでいれば前の結果を使う（[`SummaryMemo`]）。
//! 全文の写し（`shared_text`）と同じく、テキストが変わったら捨てる。

use std::cell::Cell;
use std::ops::Range;

use gpui_kit::App;
use zz_core::app::selection_summary::Summary;
use zz_core::vim::ModeKind;

use super::DocumentView;
use super::table::SelectedCells;
use crate::rope_text::RopeText;

/// 何を選んでいるか（同じなら、要約も同じ）
#[derive(Clone, PartialEq)]
pub(super) enum Selected {
    /// テキストの範囲。`generation` はテキストの版、`len` はテキストの長さ
    /// （版が上がる前にテキストが変わっていても、長さが違えば古い結果を使わない）
    Text {
        generation: u64,
        len: usize,
        range: Range<usize>,
    },
    /// 表のセル
    Cells(SelectedCells),
}

/// 最後に数えた選択と、その結果。
///
/// 描くとき（`&self`）に覚えさせるので `Cell` に入れる。取り出して戻すだけなので、借用の重なりで落ちることはない
#[derive(Default)]
pub(super) struct SummaryMemo {
    latest: Cell<Option<(Selected, Summary)>>,
    /// 数えた回数（テストで、描くたびに数え直していないことを確かめる）
    #[cfg(test)]
    counted: Cell<usize>,
}

impl SummaryMemo {
    /// `selected` の要約。前に数えたものと同じ選択なら、数えずに前の結果を返す
    fn get(&self, selected: Selected, count: impl FnOnce(&Selected) -> Summary) -> Summary {
        let (selected, summary) = self
            .latest
            .take()
            .filter(|(counted, _)| *counted == selected)
            .unwrap_or_else(|| {
                #[cfg(test)]
                self.counted.set(self.counted.get() + 1);
                let summary = count(&selected);
                (selected, summary)
            });
        self.latest.set(Some((selected, summary)));
        summary
    }

    /// 覚えを捨てる（テキストが変わった・変わったかもしれない）
    pub(super) fn forget(&self) {
        self.latest.take();
    }
}

#[cfg(test)]
impl DocumentView {
    /// 選択の要約を数えた回数
    pub(super) fn selection_summary_count(&self) -> usize {
        self.selection_summary.counted.get()
    }
}

impl DocumentView {
    /// ステータスバーに出す選択の要約（出すものがなければ `None`）。
    ///
    /// テキスト表示では、エディタコンポーネントの選択範囲（複数あるときは主のもの）を数える。
    /// 表表示では、選んでいるセルのうち絞り込みで隠れていない行のものを数える。
    ///
    /// Vim の矩形選択の間は出さない（エディタコンポーネントが答える範囲は矩形の 1 行分だけなので、
    /// 数えると矩形より少ない数になる）
    pub(super) fn selection_summary(&self, cx: &App) -> Option<String> {
        let state = self.editor.read(cx);
        let selected = if let Some(pane) = self.body.table() {
            pane.read(cx).selected_cells().map(Selected::Cells)
        } else if self.active_vim_mode() == Some(ModeKind::VisualBlock) {
            None
        } else {
            let range = state.selected_range();
            (!range.is_empty()).then(|| Selected::Text {
                generation: self.document.generation(),
                len: state.text().len(),
                range,
            })
        };
        let Some(selected) = selected else {
            // 選んでいない間は覚えも持たない（表の索引を、表を閉じたあとまで抱えない）
            self.selection_summary.forget();
            return None;
        };
        let summary = self.selection_summary.get(selected, |selected| {
            let _span = crate::instrument::span("selection.summary");
            match selected {
                Selected::Text { range, .. } => {
                    Summary::Text(zz_core::text::selection_summary::summarize(
                        &RopeText(state.text()),
                        range.clone(),
                    ))
                }
                Selected::Cells(cells) => Summary::Cells(cells.summarize()),
            }
        });
        summary
            .message()
            .map(|message| crate::i18n::render(&message))
    }
}

#[cfg(test)]
mod tests {
    use zz_core::text::selection_summary::SelectionSummary;

    use super::*;

    fn selected(generation: u64, range: Range<usize>) -> Selected {
        Selected::Text {
            generation,
            len: 10,
            range,
        }
    }

    /// 同じ選択なら数え直さない（描くたびに呼んでも、数えるのは選択かテキストが変わったときだけ）
    #[test]
    fn the_same_selection_is_counted_once() {
        let memo = SummaryMemo::default();
        let counted = Cell::new(0);
        let get = |selected: Selected| {
            memo.get(selected, |_| {
                counted.set(counted.get() + 1);
                Summary::Text(SelectionSummary {
                    lines: 1,
                    characters: counted.get(),
                })
            })
        };
        let first = get(selected(1, 0..5));
        for _ in 0..100 {
            assert_eq!(get(selected(1, 0..5)), first);
        }
        assert_eq!(counted.get(), 1);
        // 範囲・版・長さのどれかが違えば数え直す
        get(selected(1, 0..6));
        assert_eq!(counted.get(), 2);
        get(selected(2, 0..6));
        assert_eq!(counted.get(), 3);
        get(Selected::Text {
            generation: 2,
            len: 11,
            range: 0..6,
        });
        assert_eq!(counted.get(), 4);
        // 捨てたら数え直す
        get(selected(3, 0..6));
        memo.forget();
        get(selected(3, 0..6));
        assert_eq!(counted.get(), 6);
    }
}
