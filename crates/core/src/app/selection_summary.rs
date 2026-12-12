//! ステータスバーに出す選択の要約の文（位置の左に出す。テキストは行数と文字数、表は個数・合計・平均）。
//!
//! 数えるのは [`crate::text::selection_summary`]（テキスト）と [`crate::sheet::summary`]（表のセル）。
//! ここは、数えた結果からどの文を出すか（1 行か複数行か、セルが 2 つ未満なら出さない、合計があふれたら個数だけ）
//! を決める。`text` は文を作る `i18n` と同じ層なので、文はこの層で作る。数えた結果を覚えておくのは Shell

use crate::i18n::Message;
use crate::sheet::summary::{CellSummary, format_number};
use crate::text::selection_summary::SelectionSummary;

/// 数えた結果。テキストの選択か、表のセルの選択か
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Summary {
    Text(SelectionSummary),
    Cells(CellSummary),
}

impl Summary {
    /// ステータスバーに出す文（出すものがなければ `None`）
    #[must_use]
    pub fn message(self) -> Option<Message> {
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
        (1, 1) => Some(crate::message!("1 character")),
        (1, characters) => Some(crate::message!("{} characters", characters)),
        (lines, 1) => Some(crate::message!("{} lines, 1 character", lines)),
        (lines, characters) => Some(crate::message!(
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
        return Some(crate::message!("{} cells", summary.cells));
    };
    Some(match (format_number(summary.sum), format_number(average)) {
        (Some(sum), Some(average)) => {
            crate::message!("Count: {}  Sum: {}  Avg: {}", summary.numbers, sum, average)
        }
        _ => crate::message!("Count: {}", summary.numbers),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::UiLanguage;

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
}
