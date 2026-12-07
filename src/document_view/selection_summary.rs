//! 選択の要約（ステータスバーの位置の左に出す。テキストは行数と文字数、表は個数・合計・平均）。
//!
//! 数えるのは `zz-core` の純粋な関数（[`zz_core::text::selection_summary`] と [`zz_core::sheet::summary`]）。
//! 数える量は選択の広さに比例するので、描くたびには数え直さない。何を選んでいるか（[`Selected`]）と結果を
//! 組にして 1 つ覚え、次に描くときも同じものを選んでいれば前の結果を使う（[`SummaryMemo`]）。
//! 全文の写し（`shared_text`）と同じく、テキストが変わったら捨てる。

use std::cell::Cell;
use std::ops::Range;

use gpui_kit::App;
use zz_core::i18n::Message;
use zz_core::sheet::summary::{CellSummary, format_number};
use zz_core::text::selection_summary::SelectionSummary;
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

/// 数えた結果
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Summary {
    Text(SelectionSummary),
    Cells(CellSummary),
}

impl Summary {
    /// ステータスバーに出す文（出すものがなければ `None`）
    pub(super) fn message(self) -> Option<Message> {
        match self {
            Self::Text(summary) => text_message(summary),
            Self::Cells(summary) => cells_message(summary),
        }
    }
}

/// テキストの選択の文。1 行の中なら文字数だけ、複数行にかかっていれば行数も出す
fn text_message(summary: SelectionSummary) -> Option<Message> {
    match (summary.lines, summary.characters) {
        (0, _) => None,
        (1, 1) => Some(zz_core::message!("1 character")),
        (1, characters) => Some(zz_core::message!("{} characters", characters)),
        (lines, 1) => Some(zz_core::message!("{} lines, 1 character", lines)),
        (lines, characters) => Some(zz_core::message!(
            "{} lines, {} characters",
            lines,
            characters
        )),
    }
}

/// 表の選択の文。セルが 2 つ以上のときだけ出す。数として読めるセルがあれば個数・合計・平均、
/// なければセルの数。合計か平均を正確な数として出せなければ（あふれた・絶対値が 1e15 以上）個数だけ
fn cells_message(summary: CellSummary) -> Option<Message> {
    if summary.cells < 2 {
        return None;
    }
    let Some(average) = summary.average() else {
        return Some(zz_core::message!("{} cells", summary.cells));
    };
    Some(match (format_number(summary.sum), format_number(average)) {
        (Some(sum), Some(average)) => {
            zz_core::message!("Count: {}  Sum: {}  Avg: {}", summary.numbers, sum, average)
        }
        _ => zz_core::message!("Count: {}", summary.numbers),
    })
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
    use zz_core::i18n::UiLanguage;

    use super::*;

    /// 出すものがない
    const NOTHING: [&str; 0] = [];

    /// 英語と日本語の文（出すものがなければ空）
    fn shown(summary: Summary) -> Vec<String> {
        summary.message().map_or_else(Vec::new, |message| {
            vec![
                message.render(UiLanguage::En),
                message.render(UiLanguage::Ja),
            ]
        })
    }

    fn text(lines: usize, characters: usize) -> Vec<String> {
        shown(Summary::Text(SelectionSummary { lines, characters }))
    }

    fn cells(cells: usize, numbers: usize, sum: f64) -> Vec<String> {
        shown(Summary::Cells(CellSummary {
            cells,
            numbers,
            sum,
        }))
    }

    #[test]
    fn text_summary_reads_in_english_and_japanese() {
        assert_eq!(text(0, 0), NOTHING);
        assert_eq!(text(1, 1), ["1 character", "1 文字"]);
        assert_eq!(text(1, 5), ["5 characters", "5 文字"]);
        assert_eq!(text(1, 0), ["0 characters", "0 文字"]);
        assert_eq!(text(3, 42), ["3 lines, 42 characters", "3 行、42 文字"]);
        // 複数行でも、1 文字なら単数形
        assert_eq!(text(2, 1), ["2 lines, 1 character", "2 行、1 文字"]);
        assert_eq!(text(2, 0), ["2 lines, 0 characters", "2 行、0 文字"]);
    }

    #[test]
    fn cell_summary_reads_in_english_and_japanese() {
        assert_eq!(
            cells(3, 2, 30.),
            ["Count: 2  Sum: 30  Avg: 15", "個数: 2  合計: 30  平均: 15"]
        );
        assert_eq!(
            cells(3, 3, 0.1 + 0.2 + 0.7),
            [
                "Count: 3  Sum: 1  Avg: 0.333333",
                "個数: 3  合計: 1  平均: 0.333333"
            ]
        );
        assert_eq!(cells(4, 0, 0.), ["4 cells", "4 セル"]);
    }

    #[test]
    fn fewer_than_two_cells_have_no_summary() {
        assert_eq!(cells(1, 1, 5.), NOTHING);
        assert_eq!(cells(0, 0, 0.), NOTHING);
    }

    /// 合計があふれたら、合計と平均は出さずに個数だけ出す
    #[test]
    fn overflowed_sum_shows_only_the_count() {
        assert_eq!(cells(2, 2, f64::INFINITY), ["Count: 2", "個数: 2"]);
    }

    /// 合計の絶対値が 1e15 以上なら、あふれと同じく個数だけ出す（平均が小さくても）
    #[test]
    fn sum_of_1e15_or_more_shows_only_the_count() {
        assert_eq!(
            cells(2, 2, 999_999_999_999_998.),
            [
                "Count: 2  Sum: 999999999999998  Avg: 499999999999999",
                "個数: 2  合計: 999999999999998  平均: 499999999999999"
            ]
        );
        assert_eq!(cells(2, 2, 1e15), ["Count: 2", "個数: 2"]);
        assert_eq!(cells(2, 2, -1e15), ["Count: 2", "個数: 2"]);
        assert_eq!(cells(2, 1, 1e300), ["Count: 1", "個数: 1"]);
    }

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
