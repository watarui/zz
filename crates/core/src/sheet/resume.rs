//! 表表示とテキスト表示を行き来するときの、カーソルの位置の受け渡し。
//!
//! 表表示に入るときにテキストのカーソルがどのセルの何バイト目にあったかを覚えておき（[`TableEntry`]）、
//! テキスト表示に戻るときに、表のカーソルからテキストのカーソルの位置を決める。
//! 同じセルのまま戻れば元の位置から、別のセルへ動いていればそのセルの先頭から続けられる。

use super::{CellPos, Sheet};

/// 表表示に入ったときの位置（セルと、セルの頭からのバイト数）。
///
/// 2 つの値は組でしか意味を持たないので、不透明型にして [`TableEntry::at`] でだけ作る
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TableEntry {
    pos: CellPos,
    within: usize,
}

impl TableEntry {
    /// テキストのカーソル（`offset`）から作る
    #[must_use]
    pub fn at(sheet: &Sheet, offset: usize) -> Self {
        let pos = sheet.locate(offset);
        Self {
            pos,
            within: offset.saturating_sub(sheet.offset_of(pos)),
        }
    }

    /// テキスト表示に戻るときのカーソルの位置（total function。いつも文字の境界を返す）。
    ///
    /// `sheet` と `text` は戻るときのもの（表で編集していれば、入ったときとは違う）。
    /// 入ったときと同じセルなら、セルの中の位置も戻す（セルが短くなっていれば末尾）。
    /// ほかのセルなら、そのセルの先頭
    #[must_use]
    pub fn resume(self, sheet: &Sheet, text: &str, cursor: CellPos) -> usize {
        let pos = sheet.clamp(cursor);
        let start = sheet.offset_of(pos);
        match sheet.cell_range(pos) {
            Some(cell) if self.pos == pos => {
                let mut offset = (start + self.within).min(cell.end);
                while !text.is_char_boundary(offset) {
                    offset -= 1;
                }
                offset
            }
            _ => start,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sheet::Delimiter;
    use proptest::prelude::*;

    fn sheet(text: &str) -> Sheet {
        Sheet::parse(text, Delimiter::Comma)
    }

    #[test]
    fn returns_to_same_position_in_same_cell() {
        let text = "ab,cdef\ngh,ij\n";
        let sheet = sheet(text);
        let entry = TableEntry::at(&sheet, 5);
        assert_eq!(entry.resume(&sheet, text, CellPos::new(0, 1)), 5);
    }

    #[test]
    fn starts_at_cell_head_after_moving_to_another_cell() {
        let text = "ab,cdef\ngh,ij\n";
        let sheet = sheet(text);
        let entry = TableEntry::at(&sheet, 5);
        assert_eq!(entry.resume(&sheet, text, CellPos::new(1, 1)), 11);
    }

    #[test]
    fn stops_at_cell_end_when_cell_got_shorter() {
        let before = "ab,cdef\n";
        let entry = TableEntry::at(&sheet(before), 6);
        let after = "ab,c\n";
        assert_eq!(entry.resume(&sheet(after), after, CellPos::new(0, 1)), 4);
    }

    #[test]
    fn steps_back_to_char_boundary() {
        let before = "abcd,x\n";
        let entry = TableEntry::at(&sheet(before), 2);
        let after = "あい,x\n";
        assert_eq!(entry.resume(&sheet(after), after, CellPos::new(0, 0)), 0);
    }

    #[test]
    fn cursor_outside_table_is_clamped() {
        let text = "a,b\nc,d\n";
        let sheet = sheet(text);
        let entry = TableEntry::at(&sheet, 0);
        assert_eq!(entry.resume(&sheet, text, CellPos::new(9, 9)), 6);
    }

    fn any_text() -> impl Strategy<Value = String> {
        proptest::collection::vec(
            prop_oneof![
                Just(','),
                Just('\n'),
                Just('"'),
                Just('a'),
                Just('あ'),
                Just('😀')
            ],
            0..40,
        )
        .prop_map(|chars| chars.into_iter().collect())
    }

    proptest! {
        /// どのテキスト・どのカーソルでも、テキストの中の文字の境界を返す
        #[test]
        fn resumes_on_char_boundary(
            before in any_text(),
            after in any_text(),
            offset in 0..200_usize,
            row in 0..50_usize,
            column in 0..50_usize,
        ) {
            let entered = floor(&before, offset);
            let entry = TableEntry::at(&sheet(&before), entered);
            let resumed = entry.resume(&sheet(&after), &after, CellPos::new(row, column));
            prop_assert!(after.is_char_boundary(resumed));
        }

        /// 何も変えずに同じセルから戻れば、入ったときの位置に戻る（セルの中にいたとき）
        #[test]
        fn round_trips_without_changes(text in any_text(), offset in 0..200_usize) {
            let sheet = sheet(&text);
            let entered = floor(&text, offset);
            let pos = sheet.locate(entered);
            prop_assume!(sheet.cell_range(pos).is_some_and(|cell| cell.contains(&entered) || cell.end == entered));
            let entry = TableEntry::at(&sheet, entered);
            prop_assert_eq!(entry.resume(&sheet, &text, pos), entered);
        }
    }

    /// `offset` 以下で一番近い文字の境界
    fn floor(text: &str, offset: usize) -> usize {
        let mut offset = offset.min(text.len());
        while !text.is_char_boundary(offset) {
            offset -= 1;
        }
        offset
    }
}
