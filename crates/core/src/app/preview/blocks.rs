//! プレビューのブロックとテキストの行の対応（プレビュー ⇔ テキストで、見ていた所をだいたい保つ）。
//!
//! プレビュー（gpui-base の `TextView`）は、Markdown の一番上の段のブロック（見出し・段落・リスト・コードブロック・
//! 表など）を 1 つずつ一覧の項目にして流す。ここでは同じ解析器（`markdown` crate。同じ版と同じ設定: GFM と数式）で
//! テキストを読み、ブロックごとの頭の行を数える。上流は解析した木の一番上の段の子を 1 つずつブロックにするので、
//! 数も並びも合う（合わなければ Shell が対応をあきらめる）。
//!
//! ブロック `i` が受け持つ行は、頭の行から次のブロックの頭の行の前まで（ブロックの間の空行は前のブロックに入れる。
//! 最後のブロックはテキストの終わりまで）。最初のブロックより前の行（頭の空行）は最初のブロックの頭とみなす。
//! ブロックの中の位置は、描いたブロックの高さに対する割合と、受け持つ行の中の割合を同じとみなす（だいたい）。

use std::ops::Range;

use markdown::ParseOptions;
use markdown::mdast::Node;

use crate::app::document::LARGE_TEXT_BYTES;

/// これより大きい（改行を LF にそろえた UTF-8 のバイト数）テキストでは、ブロックを数えない（Shell は
/// [`BlockLines::of`] を呼ばず、行とブロックの対応をあきらめる。開いた・閉じたときに見ていた所は保たない）。
///
/// 解析器（`markdown::to_mdast`）の手間は、ブロックの多いテキストでは大きさの 2 乗になる（release で 1 MiB に
/// 約 2 秒、10 MiB に約 3 分）。上流のプレビューも同じ解析を裏で回すので、大きいテキストで同じ解析を二重に回して、
/// 裏のコアを分の単位で使い続けないため。境目は大きいテキストの上限（[`LARGE_TEXT_BYTES`]）にそろえる
pub const MAX_COUNTED_BYTES: usize = LARGE_TEXT_BYTES;

/// テキストの行（0 始まり）と、プレビューのブロックの対応
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlockLines {
    /// ブロックごとの頭の行（狭義の昇順。どれも `lines` より小さい）
    starts: Vec<usize>,
    /// テキストの行の数（Vim と同じ数え方: 終わりの改行の後ろの空の行は数えない。少なくとも 1）
    lines: usize,
}

/// プレビューの中の位置: ブロックと、その中の割合（0 以上 1 未満。ブロックの頭が 0）
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spot {
    block: usize,
    fraction: f64,
}

impl Spot {
    /// ブロック `block` の中の割合 `fraction` の所（0 から 1 の間に丸める。数でなければ 0）
    #[must_use]
    pub fn new(block: usize, fraction: f64) -> Self {
        let fraction = if fraction.is_nan() {
            0.0
        } else {
            fraction.clamp(0.0, 1.0)
        };
        Self { block, fraction }
    }

    /// ブロックの番号（一覧の項目の番号）
    #[must_use]
    pub const fn block(self) -> usize {
        self.block
    }

    /// ブロックの中の割合（0 から 1）
    #[must_use]
    pub const fn fraction(self) -> f64 {
        self.fraction
    }
}

impl BlockLines {
    /// `text`（LF の Markdown）のブロックの頭の行を数える。解析器が読めない（中で panic した）ときは、上流と同じく
    /// 全体を 1 つのブロックとみなす
    #[must_use]
    pub fn of(text: &str) -> Self {
        let lines = line_count(text);
        let starts = top_level_starts(text).unwrap_or_else(|| vec![0]);
        Self::from_starts(starts, lines)
    }

    /// 頭の行の並びから作る（昇順にそろえ、重なりと行の数を超えるものを除く）
    fn from_starts(mut starts: Vec<usize>, lines: usize) -> Self {
        let lines = lines.max(1);
        starts.retain(|&start| start < lines);
        starts.dedup();
        Self { starts, lines }
    }

    /// ブロックの数
    #[must_use]
    pub fn len(&self) -> usize {
        self.starts.len()
    }

    /// ブロックがないか（空のテキスト・空白だけのテキスト）
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.starts.is_empty()
    }

    /// 最後の行（0 始まり）
    #[must_use]
    pub const fn last_line(&self) -> usize {
        self.lines - 1
    }

    /// ブロック `block` が受け持つ行
    fn lines_of(&self, block: usize) -> Range<usize> {
        let start = self.starts.get(block).copied().unwrap_or(self.lines);
        let end = self.starts.get(block + 1).copied().unwrap_or(self.lines);
        start..end.max(start)
    }

    /// 行 `line` がプレビューのどこにあるか。ブロックがなければ `None`
    #[must_use]
    pub fn spot_of(&self, line: usize) -> Option<Spot> {
        let first = *self.starts.first()?;
        let line = line.clamp(first, self.last_line());
        // `line` 以下で最後の頭（最初の頭以上なので必ずある）
        let block = self.starts.partition_point(|&start| start <= line) - 1;
        let lines = self.lines_of(block);
        #[expect(
            clippy::cast_precision_loss,
            reason = "行の数は f64 で正確に表せる大きさ"
        )]
        let fraction = (line - lines.start) as f64 / lines.len() as f64;
        Some(Spot::new(block, fraction))
    }

    /// プレビューの `spot` に当たる行。ブロックの番号が範囲の外なら最後の行
    #[must_use]
    pub fn line_at(&self, spot: Spot) -> usize {
        if spot.block >= self.starts.len() {
            return self.last_line();
        }
        let lines = self.lines_of(spot.block);
        #[expect(
            clippy::cast_precision_loss,
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "割合は 0 から 1 で、行の数は f64 で正確に表せる大きさ"
        )]
        // 割合から戻すときの端数（`spot_of` の割り算）で 1 つ手前の行にならないよう、わずかに足してから切り捨てる
        let within = (spot.fraction * lines.len() as f64 + 1e-6).floor() as usize;
        (lines.start + within).min(lines.end.saturating_sub(1).max(lines.start))
    }
}

/// テキストの行の数（Vim と同じ数え方。少なくとも 1）
fn line_count(text: &str) -> usize {
    text.lines().count().max(1)
}

/// 上流のプレビューと同じ設定（GFM と、数式の `$…$` `$$…$$`）
fn parse_options() -> ParseOptions {
    let mut options = ParseOptions::gfm();
    options.constructs.math_text = true;
    options.constructs.math_flow = true;
    options
}

/// 一番上の段のブロックの頭の行（0 始まり）。解析器が読めなければ `None`
fn top_level_starts(text: &str) -> Option<Vec<usize>> {
    // 解析器はまれな入力で panic する（上流もここで受け止めて、全体を 1 つの段落で見せる）。外から来たテキストで
    // アプリを落とさないため、同じく受け止める
    let root = std::panic::catch_unwind(|| markdown::to_mdast(text, &parse_options()))
        .ok()?
        .ok()?;
    let Node::Root(root) = root else {
        return None;
    };
    Some(
        root.children
            .iter()
            .map(|child| {
                child
                    .position()
                    .map_or(0, |position| position.start.line.saturating_sub(1))
            })
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn starts(text: &str) -> Vec<usize> {
        BlockLines::of(text).starts
    }

    #[test]
    fn each_top_level_block_starts_a_block() {
        let text = "# Title\n\nSome *text*\nmore.\n\n- a\n- b\n\n```rust\nfn x() {}\n```\n\n| a | b |\n| - | - |\n| 1 | 2 |\n";
        assert_eq!(starts(text), [0, 2, 5, 8, 12]);
        let blocks = BlockLines::of(text);
        assert_eq!(blocks.last_line(), 14);
    }

    #[test]
    fn leading_blank_lines_and_math_blocks() {
        assert_eq!(starts("\n\n# A\n$$\nx\n$$\ntext\n"), [2, 3, 6]);
        // 空のテキストにはブロックがない
        let empty = BlockLines::of("");
        assert!(empty.is_empty());
        assert_eq!(empty.spot_of(0), None);
        assert_eq!(empty.line_at(Spot::new(0, 0.0)), 0);
    }

    #[test]
    fn lines_map_to_blocks_and_back() {
        let blocks = BlockLines::of("# A\n\npara\npara\npara\n\n# B\n");
        assert_eq!(blocks.starts, [0, 2, 6]);
        assert_eq!(blocks.spot_of(0), Some(Spot::new(0, 0.0)));
        assert_eq!(blocks.spot_of(1), Some(Spot::new(0, 0.5)));
        assert_eq!(blocks.spot_of(3), Some(Spot::new(1, 0.25)));
        assert_eq!(blocks.spot_of(6), Some(Spot::new(2, 0.0)));
        // 行の数を超える行は最後の行
        assert_eq!(blocks.spot_of(99), Some(Spot::new(2, 0.0)));
        assert_eq!(blocks.line_at(Spot::new(1, 0.5)), 4);
        assert_eq!(blocks.line_at(Spot::new(1, 1.0)), 5);
        assert_eq!(blocks.line_at(Spot::new(7, 0.0)), 6);
    }

    /// Markdown の行の種（ブロックの種類が混ざるように）
    fn markdown_line() -> impl Strategy<Value = &'static str> {
        prop::sample::select(vec![
            "",
            "",
            "# Head",
            "text",
            "*em* and **b**",
            "- item",
            "1. one",
            "> quote",
            "```",
            "    code",
            "| a | b |",
            "| - | - |",
            "---",
            "$$",
            "<div>",
            "[x]: http://e.x",
            "  - nested",
        ])
    }

    proptest! {
        /// 頭の行は狭義の昇順で、どれも行の数より小さい
        #[test]
        fn starts_are_ascending_and_inside_the_text(lines in prop::collection::vec(markdown_line(), 0..40)) {
            let text = lines.join("\n");
            let blocks = BlockLines::of(&text);
            prop_assert!(blocks.starts.windows(2).all(|pair| pair[0] < pair[1]));
            prop_assert!(blocks.starts.iter().all(|&start| start <= blocks.last_line()));
        }

        /// 行 → プレビューの位置は単調（下の行ほど下）で、ブロックの中の行は行 → 位置 → 行で元に戻る
        #[test]
        fn spots_are_monotonic_and_round_trip(lines in prop::collection::vec(markdown_line(), 1..40)) {
            let text = lines.join("\n");
            let blocks = BlockLines::of(&text);
            let Some(&first) = blocks.starts.first() else {
                return Ok(());
            };
            let mut previous: Option<(usize, f64)> = None;
            for line in 0..=blocks.last_line() {
                let spot = blocks.spot_of(line).unwrap();
                let key = (spot.block(), spot.fraction());
                if let Some(previous) = previous {
                    prop_assert!(previous <= key, "{previous:?} {key:?}");
                }
                previous = Some(key);
                if line >= first {
                    prop_assert_eq!(blocks.line_at(spot), line);
                }
            }
        }

        /// 位置 → 行も単調
        #[test]
        fn lines_at_spots_are_monotonic(
            lines in prop::collection::vec(markdown_line(), 1..40),
            spots in prop::collection::vec((0usize..30, 0.0f64..1.0), 2..20),
        ) {
            let text = lines.join("\n");
            let blocks = BlockLines::of(&text);
            let mut spots: Vec<Spot> = spots.into_iter().map(|(block, fraction)| Spot::new(block, fraction)).collect();
            spots.sort_by(|a, b| (a.block, a.fraction).partial_cmp(&(b.block, b.fraction)).unwrap());
            let lines: Vec<usize> = spots.iter().map(|&spot| blocks.line_at(spot)).collect();
            prop_assert!(lines.windows(2).all(|pair| pair[0] <= pair[1]), "{lines:?}");
            prop_assert!(lines.iter().all(|&line| line <= blocks.last_line()));
        }
    }
}
