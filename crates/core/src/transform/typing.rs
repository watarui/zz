//! Insert モードで複数のカーソルで改行したあとで、Vim の字下げに合わせる直し（[`after_line_break_at_cursors`]）。
//!
//! 画面のないエディタ（`Editor`）が、どのカーソルにも改行と字下げを入れたあと、カーソルごとに改行した行の字下げを
//! 消すのに使う。カーソルが 1 つなら、画面のないエディタは Vim が頼む置き換えをそのまま当てる。

use std::ops::Range;

use crate::text::TextSource;

/// 複数のカーソルで改行したあと（[`crate::vim::VimEffect::BreakLine`]）: カーソルごとに、1 つのカーソルのときに
/// Vim が消すのと同じく、改行した行に残った字下げを消す。
///
/// 消すのは、改行した行（カーソルの 1 つ前の行）が空白だけで、カーソルが新しい行の終わりにある（行末で改行した）
/// ときだけ（Vim が字下げを消すと決める [`crate::vim`] の条件と同じ）。字下げのあとに何も打っていないことは、
/// 呼ぶ前に Vim が主のカーソルで決める（どのカーソルも同じキーを受けたので、どのカーソルでも同じ）。
///
/// `cursors` は改行したあとのカーソル（どの順でもよい）。消す範囲（昇順で重ならない）と、消したあとのカーソル
/// （`cursors` と同じ順）を返す
#[must_use]
pub fn after_line_break_at_cursors(
    text: &(impl TextSource + ?Sized),
    cursors: &[usize],
) -> (Vec<Range<usize>>, Vec<usize>) {
    let mut strips: Vec<Range<usize>> = cursors
        .iter()
        .filter_map(|&cursor| {
            let line = text.line_of(cursor);
            let at_line_end = cursor == text.line_start(line) + text.line(line).len();
            let broken = line.checked_sub(1).filter(|_| at_line_end)?;
            let content = text.line(broken);
            let blank = !content.is_empty() && content.chars().all(|ch| ch == ' ' || ch == '\t');
            let start = text.line_start(broken);
            blank.then(|| start..start + content.len())
        })
        .collect();
    strips.sort_by_key(|strip| strip.start);
    strips.dedup();
    let moved = cursors
        .iter()
        .map(|&cursor| {
            let removed: usize = strips
                .iter()
                .filter(|strip| strip.end <= cursor)
                .map(ExactSizeIterator::len)
                .sum();
            cursor - removed
        })
        .collect();
    (strips, moved)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 複数のカーソルで改行した: 空白だけの行を行末で改行したカーソルだけ、その行の字下げを消す
    #[test]
    fn a_line_break_at_many_cursors_strips_each_blank_broken_line() {
        use crate::text::StringText;
        // `  |\n  |\n  x|y` を改行した: 1・2 つ目は空白だけの行を行末で、3 つ目は行の途中で改行した
        let text = StringText::new("  \n  |\n  \n  |\n  x\n  |y".replace('|', ""));
        // カーソルの順は主のカーソルが先頭（前から順でなくてもよい）
        assert_eq!(
            after_line_break_at_cursors(&text, &[11, 5, 18]),
            (vec![0..2, 6..8], vec![7, 3, 14])
        );
    }

    /// 改行した行が空（字下げがない）か、字下げのあとに文字があれば消さない。最初の行のカーソルも消さない
    #[test]
    fn a_line_break_at_many_cursors_leaves_lines_that_are_not_blank() {
        use crate::text::StringText;
        let text = StringText::new("\n  a\n  ".to_string());
        assert_eq!(
            after_line_break_at_cursors(&text, &[0, 4, 7]),
            (vec![], vec![0, 4, 7])
        );
    }
}
