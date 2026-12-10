//! 画面の絵（[`Picture`]）を ratatui の `Buffer` に書く。判断は持たない（どの字をどの幅で描くかは絵が決めている）。
//!
//! 幅の広い字は、左のセルに字を書き、覆うセルは空にする（ratatui が字の列を書くときと同じ）。ratatui は端末へ
//! 送る差分を、セルの字の幅で数えて覆うセルを飛ばす。ratatui の数える幅が絵の幅（Core の数え方）と違う字だけは、
//! 絵の幅をセルに持たせる（`CellDiffOption::ForcedWidth`）。そうしないと、違う所から右の字がずれたり消えたりする

use std::num::NonZeroU16;

use ratatui::buffer::{Buffer, CellDiffOption, CellWidth as _};
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::widgets::Widget;

use crate::picture::Picture;

impl Widget for &Picture {
    /// 絵の左上を `area` の左上に合わせて書く。`area` からはみ出る段・字は書かない。置いたカーソルのセルは字を
    /// 反転する
    fn render(self, area: Rect, buf: &mut Buffer) {
        for (y, row) in (area.top()..area.bottom()).zip(&self.rows) {
            let mut x = area.left();
            for glyph in row {
                let Ok(width) = u16::try_from(glyph.width) else {
                    break;
                };
                if x.saturating_add(width) > area.right() {
                    break;
                }
                if let Some(cell) = buf.cell_mut((x, y)) {
                    cell.reset();
                    cell.set_symbol(&glyph.text);
                    if cell.cell_width() != width
                        && let Some(width) = NonZeroU16::new(width)
                    {
                        cell.set_diff_option(CellDiffOption::ForcedWidth(width));
                    }
                }
                for covered in x.saturating_add(1)..x.saturating_add(width) {
                    if let Some(cell) = buf.cell_mut((covered, y)) {
                        cell.reset();
                    }
                }
                x = x.saturating_add(width);
            }
        }
        for &(row, column) in &self.placed {
            let (Ok(row), Ok(column)) = (u16::try_from(row), u16::try_from(column)) else {
                continue;
            };
            let (x, y) = (
                area.left().saturating_add(column),
                area.top().saturating_add(row),
            );
            if x < area.right()
                && y < area.bottom()
                && let Some(cell) = buf.cell_mut((x, y))
            {
                cell.set_style(Style::new().add_modifier(Modifier::REVERSED));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use zz_core::text::StringText;
    use zz_core::vim::{GraphemeWrap, Screen};

    use super::*;
    use crate::picture;

    /// `text` の頭からの絵を、`columns` × `rows` の端末に描いた画面
    fn drawn(text: &str, columns: u16, rows: u16) -> Terminal<TestBackend> {
        let text = StringText::new(text);
        let wrap = GraphemeWrap {
            columns: usize::from(columns),
            tab_width: 4,
        };
        let screen = Screen::new(usize::from(rows), wrap);
        let picture = picture::body(&text, &screen, 0);
        let mut terminal = Terminal::new(TestBackend::new(columns, rows)).unwrap();
        terminal
            .draw(|frame| frame.render_widget(&picture, frame.area()))
            .unwrap();
        terminal
    }

    /// 全角は 2 セル（右のセルは空）、タブは次のタブの位置までの空白。全角のあとの字も、Core の数えた列に出る
    #[test]
    fn wide_characters_and_tabs_take_their_columns() {
        let terminal = drawn("あ\tx\n\tあ\nab\tc", 8, 3);
        terminal
            .backend()
            .assert_buffer_lines(["あ  x   ", "    あ  ", "ab  c   "]);
        assert_eq!(terminal.backend().buffer()[(4, 0)].symbol(), "x");
        assert_eq!(terminal.backend().buffer()[(4, 1)].symbol(), "あ");
    }

    /// 結合文字は前の字と 1 セル。つながった絵文字は 2 セル
    #[test]
    fn combined_characters_share_a_cell() {
        let terminal = drawn("e\u{301}x\n👨\u{200d}👩\u{200d}👧y", 4, 2);
        terminal
            .backend()
            .assert_buffer_lines(["e\u{301}x  ", "👨\u{200d}👩\u{200d}👧y "]);
        assert_eq!(terminal.backend().buffer()[(1, 0)].symbol(), "x");
    }

    /// 制御文字は絵の字・置き換えの字にして、端末へ送るセルに制御文字を入れない
    #[test]
    fn control_characters_never_reach_the_terminal() {
        let terminal = drawn("\u{1b}]0;title\u{7}\n\u{9b}2J\u{7f}", 12, 2);
        terminal
            .backend()
            .assert_buffer_lines(["␛]0;title␇  ", "\u{fffd}2J␡        "]);
        let buffer = terminal.backend().buffer();
        assert!(
            buffer
                .content
                .iter()
                .all(|cell| !cell.symbol().contains(char::is_control))
        );
    }

    /// 折り返した段も、段の頭から描く。全角が段の終わりに収まらなければ次の段へ送り、空いた最後の列に `>`。
    /// テキストの終わりより下の段は `~`（どちらも Neovim の画面と同じ）
    #[test]
    fn wrapped_rows_and_rows_past_the_end_look_like_neovim() {
        let terminal = drawn("aaaaaaaaaaaあb", 12, 4);
        terminal.backend().assert_buffer_lines([
            "aaaaaaaaaaa>",
            "あb         ",
            "~           ",
            "~           ",
        ]);
    }

    /// ratatui の数える幅が Core と違う字（半角カナと濁点。Core は 2、ratatui は濁点を足して 3）も、絵の幅
    /// （Core の数え方）で数えて次の字を書く
    #[test]
    fn the_picture_width_wins_over_the_ratatui_width() {
        let terminal = drawn("ｶﾞx", 4, 1);
        let buffer = terminal.backend().buffer();
        assert_eq!(buffer[(0, 0)].symbol(), "ｶﾞ");
        assert_eq!(buffer[(2, 0)].symbol(), "x");
    }

    /// 書いた所に前の中身を残さない（幅の広い字の覆うセルも空にする）
    #[test]
    fn written_cells_replace_what_was_there() {
        let text = StringText::new("あb");
        let wrap = GraphemeWrap {
            columns: 4,
            tab_width: 4,
        };
        let picture = picture::body(&text, &Screen::new(1, wrap), 0);
        let mut buffer = Buffer::with_lines(["xxxx"]);
        (&picture).render(buffer.area, &mut buffer);
        assert_eq!(buffer, Buffer::with_lines(["あb "]));
    }

    /// 置いたカーソルのセルは字を反転する（字はそのまま）。絵の外のセルには書かない
    #[test]
    fn placed_cursors_are_drawn_reversed() {
        let text = StringText::new("abc");
        let wrap = GraphemeWrap {
            columns: 4,
            tab_width: 4,
        };
        let mut picture = picture::body(&text, &Screen::new(1, wrap), 0);
        picture.placed = vec![(0, 1), (0, 9)];
        let mut buffer = Buffer::empty(Rect::new(0, 0, 4, 1));
        (&picture).render(buffer.area, &mut buffer);
        assert_eq!(buffer[(1, 0)].symbol(), "b");
        assert!(buffer[(1, 0)].modifier.contains(Modifier::REVERSED));
        assert!(!buffer[(0, 0)].modifier.contains(Modifier::REVERSED));
    }

    /// 絵より狭い所には、収まる分だけ書く（はみ出る幅の広い字は書かない）
    #[test]
    fn glyphs_outside_the_area_are_not_written() {
        let text = StringText::new("aあb\nc");
        let wrap = GraphemeWrap {
            columns: 8,
            tab_width: 4,
        };
        let picture = picture::body(&text, &Screen::new(2, wrap), 0);
        let mut buffer = Buffer::empty(Rect::new(0, 0, 2, 1));
        (&picture).render(buffer.area, &mut buffer);
        assert_eq!(buffer, Buffer::with_lines(["a "]));
    }
}
