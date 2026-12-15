//! Insert モードの改行・Tab・字下げの中の Backspace のあとで、Vim の字下げに合わせる直し。
//!
//! 画面のないエディタ（`HeadlessEditor`）が使うのは [`after_line_break_at_cursors`] だけ: 複数のカーソルで改行
//! したとき、どのカーソルにも改行と字下げを入れたあと、カーソルごとに改行した行の字下げを消す。カーソルが
//! 1 つなら、画面のないエディタは Vim が頼む置き換えをそのまま当てる。
//! 1 つのカーソルの直し（[`after_line_break`]・[`after_tab`]・[`after_indent_backspace`] が返す [`Fixup`]）は、
//! 消したエディタコンポーネントに改行・Tab・Backspace を当てさせたあとで直すためのもので、本番のコードで呼ぶ所は
//! 今はない（テストだけが使う）。
//! どの関数も、置き換えはカーソルより前で、直したあとのカーソルは置き換えの伸び縮みの分だけずれる。

use std::ops::Range;

use crate::text::TextSource;

/// 当てさせたあとで直す置き換えと、直したあとのカーソル
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fixup {
    /// 置き換える範囲（カーソルより前）
    pub range: Range<usize>,
    /// 入れる文字列（消すだけなら空）
    pub text: String,
    /// 置き換えたあとのカーソル
    pub cursor: usize,
}

/// 改行のあと（[`crate::vim::VimEffect::BreakLine`]）: 改行した行に残った字下げ `strip`（改行した位置より前）を消す。
///
/// `grown` は改行で伸びた長さ、`cursor` は改行したあとのカーソル、`new_line` はカーソルの行の頭。
/// 伸びが主のカーソルの分（改行と、新しい行の頭からカーソルまでの字下げ）でなければ、ほかのカーソルにも
/// 改行が入ったので直さない。消す字下げが新しい行より前にないとき（改行が字下げより前に入った）も直さない
#[must_use]
pub fn after_line_break(
    strip: Range<usize>,
    grown: usize,
    cursor: usize,
    new_line: usize,
) -> Option<Fixup> {
    let indent = cursor.checked_sub(new_line)?;
    let only_this_cursor = grown == indent + 1;
    if !only_this_cursor || new_line <= strip.end {
        return None;
    }
    Some(Fixup {
        cursor: cursor - strip.len(),
        range: strip,
        text: String::new(),
    })
}

/// 複数のカーソルで改行したあと（[`crate::vim::VimEffect::BreakLine`]）: カーソルごとに、1 つのカーソルのときの
/// [`after_line_break`] と同じく、改行した行に残った字下げを消す。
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

/// Tab のあと（[`crate::vim::VimEffect::InsertTab`]）: 伸びが字下げの幅 `width` 1 つ分なら（カーソルが 1 つなら）、
/// 入った空白を `spaces` 個に減らす（次の字下げの位置までの空白だけにする）
#[must_use]
pub fn after_tab(grown: usize, cursor: usize, width: usize, spaces: usize) -> Option<Fixup> {
    if grown != width || spaces >= width {
        return None;
    }
    let start = cursor.checked_sub(width - spaces)?;
    Some(Fixup {
        range: start..cursor,
        text: String::new(),
        cursor: start,
    })
}

/// 字下げの中の Backspace のあと（[`crate::vim::VimEffect::IndentBackspace`]）: テキストが 1 文字だけ縮んだなら
/// （カーソルが 1 つなら）、`start` から残りの字下げも消して空白を `fill` 個入れる
#[must_use]
pub fn after_indent_backspace(
    shrunk: usize,
    cursor: usize,
    start: usize,
    fill: usize,
) -> Option<Fixup> {
    if shrunk != 1 || start > cursor {
        return None;
    }
    Some(Fixup {
        range: start..cursor,
        text: " ".repeat(fill),
        cursor: start + fill,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    /// `    a|b`（字下げ 4）で改行して `    a\n    |b` になった: 改行した行の字下げは残っていない（`strip` は空）。
    /// `    |`（空白だけの行）で改行したなら、その行の字下げ（0..4）を消す
    #[test]
    fn a_line_break_strips_the_indent_left_on_the_broken_line() {
        // `    |` → `    \n    |`（伸び 5 = 改行 1 + 字下げ 4、カーソル 9、新しい行の頭 5）
        assert_eq!(
            after_line_break(0..4, 5, 9, 5),
            Some(Fixup {
                range: 0..4,
                text: String::new(),
                cursor: 5
            })
        );
        // 消すものがなくても、空の置き換えで同じ所に置く
        assert_eq!(
            after_line_break(2..2, 1, 3, 3).map(|fixup| fixup.cursor),
            Some(3)
        );
    }

    #[test]
    fn a_line_break_with_other_cursors_is_left_alone() {
        // 2 つのカーソルに改行が入った（伸びが主のカーソルの分より長い）
        assert_eq!(after_line_break(0..4, 10, 9, 5), None);
        // 改行が消す字下げより前に入った
        assert_eq!(after_line_break(0..4, 1, 4, 4), None);
        // カーソルが行の頭より前（届かない値）
        assert_eq!(after_line_break(0..0, 1, 2, 3), None);
    }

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

    #[test]
    fn a_tab_keeps_only_the_spaces_to_the_next_stop() {
        // 幅 4 の Tab で 4 つ入ったが、次の字下げの位置までは 1 つ
        assert_eq!(
            after_tab(4, 10, 4, 1),
            Some(Fixup {
                range: 7..10,
                text: String::new(),
                cursor: 7
            })
        );
        // ちょうど 1 つ分なら直さない・伸びが違えば（複数のカーソル）直さない
        assert_eq!(after_tab(4, 10, 4, 4), None);
        assert_eq!(after_tab(8, 10, 4, 1), None);
        assert_eq!(after_tab(4, 2, 4, 1), None);
    }

    #[test]
    fn a_backspace_in_the_indent_refills_it() {
        // `      |`（字下げ 6）で Backspace: エディタが 1 つ消して 5。字下げの位置 4 に合わせる
        assert_eq!(
            after_indent_backspace(1, 5, 0, 4),
            Some(Fixup {
                range: 0..5,
                text: "    ".to_string(),
                cursor: 4
            })
        );
        assert_eq!(after_indent_backspace(2, 5, 0, 4), None);
        assert_eq!(after_indent_backspace(1, 5, 6, 4), None);
    }

    /// 直しを 1 つの関数の結果にまとめる（どれでも同じ法則が成り立つ）
    fn fixups(a: usize, b: usize, c: usize, d: usize) -> [Option<Fixup>; 3] {
        [
            after_line_break(a.min(b)..a.max(b), c, d, b.max(1)),
            after_tab(a, d, b, c),
            after_indent_backspace(a % 2, d, b, c),
        ]
    }

    proptest! {
        /// 置き換えはカーソルより前で、直したあとのカーソルは置き換えの伸び縮みの分だけずれる
        #[test]
        fn the_cursor_moves_by_the_size_of_the_fixup(
            a in 0usize..12,
            b in 0usize..12,
            c in 0usize..12,
            d in 0usize..24,
        ) {
            for fixup in fixups(a, b, c, d).into_iter().flatten() {
                prop_assert!(fixup.range.start <= fixup.range.end && fixup.range.end <= d);
                prop_assert_eq!(fixup.cursor + fixup.range.len(), d + fixup.text.len());
            }
        }
    }

    /// カーソルがちょうど `start` にいても（消す字下げが残っていなくても）、空白は入れる
    #[test]
    fn an_indent_backspace_at_the_start_still_fills() {
        assert_eq!(
            after_indent_backspace(1, 3, 3, 2),
            Some(Fixup {
                range: 3..3,
                text: "  ".to_string(),
                cursor: 5,
            })
        );
    }
}
