//! 場面（`scene-player` の feature）が、本文の行・表のセルを押す所を、タブの画面に聞く

use gpui_kit::base::input::{InputHitArea, RopeExt as _};
use gpui_kit::{App, ElementId, Pixels, Point, point, px};
use zz_core::sheet::CellPos;

use super::DocumentView;
use super::table::cell_id;

impl DocumentView {
    /// 本文の `line` 行目（1 から）の頭の文字の左の端（ウインドウの座標）。表表示・行がない・本文の見えている所の
    /// 外なら `Err`（押しても思った所に当たらない）
    pub(crate) fn line_point(&self, line: usize, cx: &App) -> Result<Point<Pixels>, String> {
        if self.body.table().is_some() {
            return Err(format!("line {line}: the tab shows a table"));
        }
        let state = self.editor.read(cx);
        let text = state.text();
        let count = text.lines_len().max(1);
        let Some(index) = line.checked_sub(1).filter(|index| *index < count) else {
            return Err(format!("line {line}: the text has {count} lines"));
        };
        let offset = text.line_start_offset(index);
        let Some(caret) = state.range_to_bounds(&(offset..offset)) else {
            return Err(format!("line {line} is not laid out"));
        };
        // 縦棒の少し右（頭の文字の左半分）を押す。縦棒そのものの上は、行番号との境に近い
        let at = point(caret.left() + px(1.), caret.center().y);
        // 描いた結果で、そこがその行の文字の上かを確かめる（横にスクロールしていると行番号の欄に重なり、
        // 本文の外なら当たらない）
        match state.hit_test(at) {
            Some(hit)
                if matches!(hit.area, InputHitArea::Text { .. })
                    && !hit.spacer
                    && hit.row == Some(index) =>
            {
                Ok(at)
            }
            _ => Err(format!("line {line} is out of the view")),
        }
    }

    /// 表のセル（`B3` の形）の要素の id と、見出しに隠れずに見える上の境（ウインドウの座標）。
    /// 表表示でない・名前が読めないなら `Err`
    pub(crate) fn cell_element(&self, name: &str, cx: &App) -> Result<(ElementId, Pixels), String> {
        let Some(table) = self.body.table() else {
            return Err(format!("cell {name}: the tab does not show a table"));
        };
        let pos = CellPos::parse_a1(name)
            .ok_or_else(|| format!("cell {name:?} is not a cell name like B3"))?;
        Ok((cell_id(pos), table.read(cx).uncovered_top(pos.row, cx)))
    }
}
