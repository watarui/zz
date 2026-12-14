//! 字下げの線: 見えている行ごとの、字下げの深さに合わせた縦の線の本数と、カーソルのある塊の線。
//!
//! 線は桁 `0, w, 2w, …`（`w` はタブの幅）に引き、字下げが `n` 桁の行は `n / w` を切り上げた本数を引く。
//! 空白だけの行は、上下の空白でない行の浅い方より 1 段だけ深く（深い方を超えない）引く。塊の中の空いた行や、塊の
//! 始まりと終わりの空いた行でも、線が途切れない。
//!
//! カーソルのある塊の線（`active`）は、次の順に決める。
//!
//! 1. カーソルの行のすぐ下（空白だけの行を飛ばす）が深ければ、カーソルの行が始める塊の線（下へ伸びる）
//! 2. すぐ上が深ければ、カーソルの行が閉じる塊の線（上へ伸びる）
//! 3. どちらでもなければ、カーソルの行のいちばん内側の線（上下の、その線を引く行まで）

/// 見えている行の前後で、空白でない行を探す行数の上限（空いた行が長く続くテキストで、探す手間を抑える）
pub const SCAN_LINES: usize = 200;

/// 行の字下げを数える頭のバイト数の上限（字下げのとても長い行でも、読む手間を抑える）
pub const SCAN_BYTES: usize = 1024;

/// 行 1 つの字下げの線
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct LineGuides {
    /// 線の本数（桁 `0, w, 2w, …` に引く）
    pub count: usize,
    /// カーソルのある塊の線が何本目か（0 始まり。この行が引かなければ `None`）
    pub active: Option<usize>,
}

/// 行の頭 `head`（[`SCAN_BYTES`] までで切ってよい）の字下げの桁数（タブは次のタブの位置まで）。空白とタブだけの
/// 行（空の行も）は `None`
#[must_use]
pub fn indent_columns(head: &str, tab_width: usize) -> Option<usize> {
    let mut column = 0;
    for ch in head.chars() {
        match ch {
            ' ' => column += 1,
            '\t' => column = (column / tab_width.max(1) + 1) * tab_width.max(1),
            '\n' | '\r' => return None,
            _ => return Some(column),
        }
    }
    // 頭を切ったときは、切った所まで空白が続いている（空白だけの行とはみなさない）
    (head.len() >= SCAN_BYTES).then_some(column)
}

/// 見えている行（上から）の字下げの線。
///
/// - `indents`: 行ごとの字下げの桁数（空白だけの行は `None`）
/// - `above` / `below`: 最初の行より上・最後の行より下で、いちばん近い空白でない行の字下げ（なければ 0）
/// - `width`: 線の間隔（桁。タブの幅）
/// - `cursor`: カーソルの行が見えていれば、`indents` の中の位置
#[must_use]
pub fn guides(
    indents: &[Option<usize>],
    above: usize,
    below: usize,
    width: usize,
    cursor: Option<usize>,
) -> Vec<LineGuides> {
    let width = width.max(1);
    let depths = depths(indents, above, below, width);
    let mut lines: Vec<LineGuides> = depths
        .iter()
        .map(|depth| LineGuides {
            count: depth.div_ceil(width),
            active: None,
        })
        .collect();
    if let Some((level, rows)) = cursor.and_then(|at| active(indents, &lines, above, below, at)) {
        for line in &mut lines[rows] {
            line.active = Some(level);
        }
    }
    lines
}

/// 行ごとの線を引く深さ（桁）。空白だけの行は、上下の空白でない行から決める
fn depths(indents: &[Option<usize>], above: usize, below: usize, width: usize) -> Vec<usize> {
    let previous: Vec<usize> = indents
        .iter()
        .scan(above, |last, indent| {
            *last = indent.unwrap_or(*last);
            Some(*last)
        })
        .collect();
    let mut next = below;
    let mut depths = vec![0; indents.len()];
    for (at, indent) in indents.iter().enumerate().rev() {
        depths[at] = if let Some(indent) = indent {
            next = *indent;
            *indent
        } else {
            let (shallow, deep) = (previous[at].min(next), previous[at].max(next));
            (shallow + width).min(deep)
        };
    }
    depths
}

/// カーソルのある塊の線が何本目かと、それを引く行（`lines` の中の範囲）
fn active(
    indents: &[Option<usize>],
    lines: &[LineGuides],
    above: usize,
    below: usize,
    cursor: usize,
) -> Option<(usize, std::ops::Range<usize>)> {
    let here = lines.get(cursor)?.count;
    let draws = |row: usize, level: usize| lines[row].count > level;
    // 線 `level` を引く行が、`cursor` の行から上下に続く所
    let run = |from: usize, level: usize| {
        let start = (0..from)
            .rev()
            .find(|&row| !draws(row, level))
            .map_or(0, |row| row + 1);
        let end = (from..lines.len())
            .find(|&row| !draws(row, level))
            .unwrap_or(lines.len());
        start..end
    };
    if let Some(indent) = indents[cursor] {
        let next = indents[cursor + 1..].iter().find_map(|indent| *indent);
        let previous = indents[..cursor].iter().rev().find_map(|indent| *indent);
        let level = here;
        // カーソルの行が始める塊（すぐ下の行の線 `level` が、下へ続く所）
        if next.unwrap_or(below) > indent {
            let rows = run(cursor + 1, level);
            return (rows.start > cursor && !rows.is_empty()).then_some((level, rows));
        }
        // カーソルの行が閉じる塊（すぐ上の行の線 `level` が、上へ続く所）
        if previous.unwrap_or(above) > indent && cursor > 0 {
            let rows = run(cursor - 1, level);
            return (rows.end <= cursor && !rows.is_empty()).then_some((level, rows));
        }
    }
    let level = here.checked_sub(1)?;
    Some((level, run(cursor, level)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn counts(indents: &[Option<usize>], above: usize, below: usize) -> Vec<usize> {
        guides(indents, above, below, 4, None)
            .iter()
            .map(|line| line.count)
            .collect()
    }

    fn actives(indents: &[Option<usize>], cursor: usize) -> Vec<Option<usize>> {
        guides(indents, 0, 0, 4, Some(cursor))
            .iter()
            .map(|line| line.active)
            .collect()
    }

    #[test]
    fn indent_counts_spaces_and_tab_stops() {
        assert_eq!(indent_columns("    x", 4), Some(4));
        assert_eq!(indent_columns("\tx", 4), Some(4));
        assert_eq!(indent_columns("  \tx", 4), Some(4));
        assert_eq!(indent_columns("\t  x", 8), Some(10));
        assert_eq!(indent_columns("x", 4), Some(0));
    }

    #[test]
    fn blank_lines_have_no_indent() {
        assert_eq!(indent_columns("", 4), None);
        assert_eq!(indent_columns("   ", 4), None);
        assert_eq!(indent_columns(" \t\n", 4), None);
    }

    #[test]
    fn a_cut_head_of_blanks_counts_as_indent() {
        let head = " ".repeat(SCAN_BYTES);
        assert_eq!(indent_columns(&head, 4), Some(SCAN_BYTES));
    }

    #[test]
    fn one_guide_per_level() {
        let indents = [Some(0), Some(4), Some(8), Some(4), Some(0)];
        assert_eq!(counts(&indents, 0, 0), [0, 1, 2, 1, 0]);
    }

    #[test]
    fn a_partial_level_draws_a_guide() {
        let indents = [Some(2), Some(5)];
        assert_eq!(counts(&indents, 0, 0), [1, 2]);
    }

    #[test]
    fn blank_lines_inside_a_block_keep_the_guides() {
        let indents = [Some(0), Some(8), None, None, Some(8), Some(0)];
        assert_eq!(counts(&indents, 0, 0), [0, 2, 2, 2, 2, 0]);
    }

    #[test]
    fn blank_lines_after_a_block_go_one_level_inside_the_next_line() {
        let indents = [Some(0), Some(12), None, Some(0)];
        assert_eq!(counts(&indents, 0, 0), [0, 3, 1, 0]);
    }

    #[test]
    fn blank_lines_at_the_edges_look_beyond_the_screen() {
        let indents = [None, Some(4)];
        assert_eq!(counts(&indents, 8, 0), [2, 1]);
        let indents = [Some(4), None];
        assert_eq!(counts(&indents, 0, 4), [1, 1]);
    }

    #[test]
    fn the_cursor_on_an_opener_marks_the_block_below() {
        let indents = [Some(0), Some(4), Some(4), Some(0)];
        assert_eq!(actives(&indents, 0), [None, Some(0), Some(0), None]);
    }

    #[test]
    fn the_cursor_on_a_closer_marks_the_block_above() {
        let indents = [Some(0), Some(4), Some(4), Some(0)];
        assert_eq!(actives(&indents, 3), [None, Some(0), Some(0), None]);
    }

    #[test]
    fn the_cursor_inside_a_block_marks_its_innermost_guide() {
        let indents = [Some(0), Some(4), Some(8), Some(8), Some(4), Some(0)];
        assert_eq!(
            actives(&indents, 2),
            [None, None, Some(1), Some(1), None, None]
        );
    }

    #[test]
    fn the_cursor_on_a_line_without_indent_marks_nothing() {
        let indents = [Some(0), Some(0)];
        assert_eq!(actives(&indents, 0), [None, None]);
    }

    #[test]
    fn a_zero_width_is_read_as_one() {
        assert_eq!(
            guides(&[Some(2)], 0, 0, 0, None),
            [LineGuides {
                count: 2,
                active: None
            }]
        );
    }
}
