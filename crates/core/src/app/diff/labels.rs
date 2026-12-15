//! 一覧の行の飾り: 一覧の行の情報（[`LineInfo`] の並び）から、表示の計算の行の飾り（[`RowLabels`]）を答える。
//!
//! 文書の画面（上に重ねて描く）と本文の画面（表示の計算が描くものの列に入れる）が、同じ答えを使う。

use std::ops::Range;
use std::rc::Rc;

use super::{LineInfo, LineKind};
use crate::layout::row_labels::{
    FillKind, LabelDigits, RangeFill, RowBackground, RowLabel, RowLabels, RowSign, digits_of,
};

/// 一覧の行の飾り。行の情報は写さずに共有し（全行の一覧は 100 万行を超える）、欄の桁の数は作るときに 1 度だけ数える
#[derive(Debug, Clone)]
pub struct ListingLabels {
    lines: Rc<[LineInfo]>,
    digits: LabelDigits,
}

impl ListingLabels {
    /// 一覧の行の情報 `lines` の飾り（欄の桁の数を数える。時間は行の数に比例する）
    #[must_use]
    pub fn new(lines: Rc<[LineInfo]>) -> Self {
        let digits = LabelDigits {
            old: digits_of(lines.iter().map(|line| line.old)),
            new: digits_of(lines.iter().map(|line| line.new)),
        };
        Self { lines, digits }
    }

    /// 一覧の行の情報
    #[must_use]
    pub fn lines(&self) -> &Rc<[LineInfo]> {
        &self.lines
    }
}

impl RowLabels for ListingLabels {
    fn line_count(&self) -> usize {
        self.lines.len()
    }

    fn digits(&self) -> LabelDigits {
        self.digits
    }

    fn label(&self, line: usize) -> RowLabel {
        let Some(info) = self.lines.get(line) else {
            return RowLabel {
                old: None,
                new: None,
                sign: RowSign::Blank,
                background: RowBackground::Plain,
            };
        };
        let (sign, background) = match info.kind {
            LineKind::Same => (RowSign::Blank, RowBackground::Plain),
            LineKind::Added => (RowSign::Plus, RowBackground::Added),
            LineKind::Removed => (RowSign::Minus, RowBackground::Removed),
            LineKind::Skipped | LineKind::NoNewline(_) => (RowSign::Blank, RowBackground::Marker),
            LineKind::Filler => (RowSign::Blank, RowBackground::Filler),
        };
        RowLabel {
            old: info.old,
            new: info.new,
            sign,
            background,
        }
    }

    /// 変わった文字の範囲。足した行のものは足した色、ほか（消した行）は消した色で塗る
    fn fills(&self, lines: Range<usize>) -> Vec<RangeFill> {
        let end = lines.end.min(self.lines.len());
        let start = lines.start.min(end);
        self.lines[start..end]
            .iter()
            .flat_map(|info| {
                let kind = if info.kind == LineKind::Added {
                    FillKind::Added
                } else {
                    FillKind::Removed
                };
                info.changed.iter().map(move |range| RangeFill {
                    range: range.clone(),
                    kind,
                })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transform::line_diff::DiffSide;

    fn info(kind: LineKind, old: Option<usize>, new: Option<usize>) -> LineInfo {
        LineInfo {
            kind,
            old,
            new,
            changed: Vec::new(),
        }
    }

    #[expect(
        clippy::single_range_in_vec_init,
        reason = "変わった所が 1 つだけの行の範囲をそのまま書く"
    )]
    fn labels() -> ListingLabels {
        ListingLabels::new(Rc::from(vec![
            info(LineKind::Same, Some(9), Some(9)),
            LineInfo {
                changed: vec![12..13],
                ..info(LineKind::Removed, Some(10), None)
            },
            LineInfo {
                changed: vec![16..17, 18..19],
                ..info(LineKind::Added, None, Some(100))
            },
            info(LineKind::Skipped, None, None),
            info(LineKind::Filler, None, None),
            info(LineKind::NoNewline(DiffSide::New), None, None),
        ]))
    }

    /// 欄の桁の数は、それぞれの側のいちばん大きい行番号の桁
    #[test]
    fn digits_follow_the_largest_number_on_each_side() {
        assert_eq!(labels().digits(), LabelDigits { old: 2, new: 3 });
        assert_eq!(labels().line_count(), 6);
    }

    /// 足した行は `+` と足した背景、消した行は `−` と消した背景。省いた印・最後の改行がない印は印の背景、空き行は
    /// 空き行の背景。行番号は、その行のものだけ
    #[test]
    fn labels_follow_the_kind_of_each_line() {
        let labels = labels();
        let drawn: Vec<(Option<usize>, Option<usize>, RowSign, RowBackground)> = (0..6)
            .map(|line| {
                let label = labels.label(line);
                (label.old, label.new, label.sign, label.background)
            })
            .collect();
        assert_eq!(
            drawn,
            [
                (Some(9), Some(9), RowSign::Blank, RowBackground::Plain),
                (Some(10), None, RowSign::Minus, RowBackground::Removed),
                (None, Some(100), RowSign::Plus, RowBackground::Added),
                (None, None, RowSign::Blank, RowBackground::Marker),
                (None, None, RowSign::Blank, RowBackground::Filler),
                (None, None, RowSign::Blank, RowBackground::Marker),
            ]
        );
    }

    /// 塗る範囲は、頼んだ行の変わった文字だけ（足した行は足した色、消した行は消した色）。一覧の外は空
    #[test]
    fn fills_are_the_changed_ranges_of_the_asked_lines() {
        let labels = labels();
        assert_eq!(
            labels.fills(1..3),
            [
                RangeFill {
                    range: 12..13,
                    kind: FillKind::Removed,
                },
                RangeFill {
                    range: 16..17,
                    kind: FillKind::Added,
                },
                RangeFill {
                    range: 18..19,
                    kind: FillKind::Added,
                },
            ]
        );
        assert_eq!(labels.fills(2..3).len(), 2);
        assert_eq!(labels.fills(3..100), []);
        assert_eq!(labels.fills(100..200), []);
    }
}
