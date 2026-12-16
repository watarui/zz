//! テストで使う: 本文の画面の Core の状態と、最後に描いた描くものの列（`DrawList`）を読むヘルパー

use std::ops::Range;
use std::time::Instant;

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{App, Bounds, Hsla, Pixels, Point, Window};
use zz_core::app::change_marks::{MarkPress, RowHalf};
use zz_core::layout::cursor::CursorFrame;
use zz_core::layout::invisibles::Invisible;
use zz_core::layout::row_labels::{FillKind, RowLabel};
use zz_core::layout::scroll::{LineRow, Screen};
use zz_core::layout::view::{ChangeKind, CursorShape, GuideRole, MarkKind, MatchKind, Rect};
use zz_core::text::TextSource as _;

use super::TextPane;
use super::input::{Input, sideways_track, track};

/// 最後に描いた画面の行 1 つ
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ShownRow {
    pub(crate) line: usize,
    /// 行番号（折り返した続きの画面の行は `None`）
    pub(crate) number: Option<usize>,
    /// その画面の行の中身
    pub(crate) text: String,
}

impl TextPane {
    /// 最後に描いた画面の行（まだ描いていなければ空）
    pub(crate) fn shown_rows(&self) -> Vec<ShownRow> {
        let Some(drawn) = &self.drawn else {
            return Vec::new();
        };
        drawn
            .list
            .rows
            .iter()
            .map(|row| {
                let start = self.text.line_start(row.line);
                ShownRow {
                    line: row.line,
                    number: row.number,
                    text: self
                        .text
                        .slice(start + row.bytes.start..start + row.bytes.end),
                }
            })
            .collect()
    }

    /// 最後に描いた画面の行の中身
    pub(crate) fn shown_text(&self) -> Vec<String> {
        self.shown_rows().into_iter().map(|row| row.text).collect()
    }

    /// キーを受けるようにする（スクロールを受ける画面だけ）
    pub(crate) fn focus(&self, window: &mut Window, cx: &mut App) {
        if let Input::Scrolls(scrolling) | Input::Edits(scrolling) = &self.input {
            window.focus(scrolling.focus(), cx);
        }
    }

    /// いちばん上に見えている画面の行（Core のスクロール位置）
    pub(crate) fn top(&self) -> LineRow {
        self.scroll.top
    }

    /// 主のカーソルの位置（テキストの頭からのバイト）と、最後に描いた描くものの列の、その四角（本文の左上から）
    pub(crate) fn cursor(&self) -> (usize, Option<Rect>) {
        let head = self.selections.primary().head();
        let rect = self.drawn.as_ref().and_then(|drawn| {
            drawn
                .list
                .cursors
                .iter()
                .find(|cursor| cursor.offset == head)
                .map(|cursor| cursor.rect)
        });
        (head, rect)
    }

    /// 最後に描いた、テキストの位置 `offset` のカーソルの四角（本文の左上から。描いていなければ `None`）
    pub(crate) fn cursor_rect(&self, offset: usize) -> Option<Rect> {
        self.drawn
            .as_ref()?
            .list
            .cursors
            .iter()
            .find(|cursor| cursor.offset == offset)
            .map(|cursor| cursor.rect)
    }

    /// 最後に描いたカーソルの位置と形
    pub(crate) fn drawn_cursors(&self) -> Vec<(usize, CursorShape)> {
        self.drawn.as_ref().map_or_else(Vec::new, |drawn| {
            drawn
                .list
                .cursors
                .iter()
                .map(|cursor| (cursor.offset, cursor.shape))
                .collect()
        })
    }

    /// 最後に描いた、IME の変換中の文字の下線の数
    pub(crate) fn composition_underlines(&self) -> usize {
        self.drawn
            .as_ref()
            .map_or(0, |drawn| drawn.list.composition.len())
    }

    /// 最後に描いた選択の輪郭の数
    pub(crate) fn selection_contours(&self) -> usize {
        self.drawn
            .as_ref()
            .map_or(0, |drawn| drawn.list.selections.len())
    }

    /// 最後に描いた現在行の背景の四角（本文の左上から）
    pub(crate) fn current_line(&self) -> Option<Rect> {
        self.drawn.as_ref()?.list.current_line
    }

    /// スクロールバーのつまみの上端と下端（ウインドウの座標の px）
    pub(crate) fn thumb(&self) -> Option<Range<f32>> {
        let drawn = self.drawn.as_ref()?;
        let track = track(drawn.bounds);
        let thumb = drawn
            .list
            .scrollbar
            .thumb
            .span(f32::from(track.size.height));
        let top = f32::from(track.top());
        Some(top + thumb.start..top + thumb.end)
    }

    /// 縦のスクロールバーの溝（ウインドウの座標。まだ描いていなければ `None`）
    pub(crate) fn track_bounds(&self) -> Option<Bounds<Pixels>> {
        Some(track(self.drawn.as_ref()?.bounds))
    }

    /// 横のスクロールバーの溝（ウインドウの座標。横のスクロールバーがなければ `None`）
    pub(crate) fn sideways_track_bounds(&self) -> Option<Bounds<Pixels>> {
        let drawn = self.drawn.as_ref()?;
        drawn.list.sideways?;
        Some(sideways_track(drawn.bounds, drawn.text_origin.x))
    }

    /// 横のスクロールバーのつまみの左端と右端（ウインドウの座標の px。横のスクロールバーがなければ `None`）
    pub(crate) fn sideways_thumb(&self) -> Option<Range<f32>> {
        let drawn = self.drawn.as_ref()?;
        let bar = drawn.list.sideways?;
        let track = sideways_track(drawn.bounds, drawn.text_origin.x);
        let thumb = bar.thumb.span(f32::from(track.size.width));
        let left = f32::from(track.left());
        Some(left + thumb.start..left + thumb.end)
    }

    /// スクロールバーの溝の真ん中の x（ウインドウの座標の px）
    pub(crate) fn track_x(&self) -> Option<f32> {
        let drawn = self.drawn.as_ref()?;
        let track = track(drawn.bounds);
        Some(f32::from(track.left() + track.size.width / 2.0))
    }

    /// 最後に描いた不可視文字の種類（Core が返した順。画面の行ごとに、行の終わりの改行が先）
    pub(crate) fn drawn_invisibles(&self) -> Vec<Invisible> {
        self.drawn.as_ref().map_or_else(Vec::new, |drawn| {
            drawn.list.invisibles.iter().map(|mark| mark.kind).collect()
        })
    }

    /// 最後に描いた字下げの線の、左端・上端（本文の左上から）とカーソルのある塊の線か
    pub(crate) fn drawn_guides(&self) -> Vec<(f32, f32, GuideRole)> {
        self.drawn.as_ref().map_or_else(Vec::new, |drawn| {
            drawn
                .list
                .indent_guides
                .iter()
                .map(|guide| (guide.rect.x, guide.rect.y, guide.role))
                .collect()
        })
    }

    /// 最後に描いた変更箇所の印の種類と、上端・下端（画面の行の境目の番号。消した所は上端と下端が同じ）
    pub(crate) fn drawn_change_marks(&self) -> Vec<(ChangeKind, Range<usize>)> {
        self.drawn.as_ref().map_or_else(Vec::new, |drawn| {
            let row = |y: f32| {
                #[expect(
                    clippy::cast_possible_truncation,
                    clippy::cast_sign_loss,
                    reason = "テストの小さい画面の行の番号"
                )]
                let row = (y / drawn.screen.line_height).round() as usize;
                row
            };
            drawn
                .list
                .gutter
                .iter()
                .map(|mark| (mark.kind, row(mark.top)..row(mark.bottom)))
                .collect()
        })
    }

    /// 出している変更箇所の印の、今のテキストのバイトの範囲（印の行を今のテキストに当てたもの）
    pub(crate) fn mark_ranges(&self) -> Vec<Range<usize>> {
        self.change_ranges()
    }

    /// 変更箇所の印を出しているか、出していないわけ
    pub(crate) fn change_marks_display(&self) -> zz_core::app::change_marks::ChangeMarksDisplay {
        self.changes.display()
    }

    /// 最後に描いたルーラーの変更箇所のマークの種類（前から順に）
    pub(crate) fn ruler_changes(&self) -> Vec<ChangeKind> {
        self.drawn.as_ref().map_or_else(Vec::new, |drawn| {
            drawn
                .list
                .scrollbar
                .marks
                .iter()
                .filter_map(|mark| match mark.kind {
                    MarkKind::Change(kind) => Some(kind),
                    MarkKind::Match => None,
                })
                .collect()
        })
    }

    /// 最後に描いたルーラーの一致のマークの数
    pub(crate) fn ruler_match_count(&self) -> usize {
        self.drawn.as_ref().map_or(0, |drawn| {
            drawn
                .list
                .scrollbar
                .marks
                .iter()
                .filter(|mark| mark.kind == MarkKind::Match)
                .count()
        })
    }

    /// ルーラーに出す一致（持ち主が渡した、近い一致をまとめた範囲）
    pub(crate) fn ruler_matches(&self) -> &[Range<usize>] {
        &self.ruler_matches
    }

    /// 最後に描いた画面の行ごとの、行と行番号と行の飾り
    pub(crate) fn drawn_labels(&self) -> Vec<(usize, Option<usize>, Option<RowLabel>)> {
        self.drawn.as_ref().map_or_else(Vec::new, |drawn| {
            drawn
                .list
                .rows
                .iter()
                .map(|row| (row.line, row.number, row.label))
                .collect()
        })
    }

    /// 最後に描いた変わった文字の塗りの種類と四角（本文の左上から）
    pub(crate) fn drawn_fills(&self) -> Vec<(FillKind, Rect)> {
        self.drawn.as_ref().map_or_else(Vec::new, |drawn| {
            drawn
                .list
                .fills
                .iter()
                .map(|fill| (fill.kind, fill.rect))
                .collect()
        })
    }

    /// 最後に描いた検索の一致の種類（前から順に）
    pub(crate) fn drawn_matches(&self) -> Vec<MatchKind> {
        self.drawn.as_ref().map_or_else(Vec::new, |drawn| {
            drawn.list.matches.iter().map(|found| found.kind).collect()
        })
    }

    /// カーソルの点滅を数え始めた時
    pub(crate) fn blink_started(&self) -> Instant {
        self.blink.started()
    }

    /// カーソルの点滅かつまみの出し方で、描き直すタイマーを仕掛けているか
    pub(crate) fn waits_to_redraw(&self) -> bool {
        self.redraw.is_waiting()
    }

    /// 最後に描いたカーソルの見え方（濃さと高さの割合）
    pub(crate) fn cursor_frames(&self) -> Vec<CursorFrame> {
        self.drawn.as_ref().map_or_else(Vec::new, |drawn| {
            drawn
                .list
                .cursors
                .iter()
                .map(|cursor| cursor.frame)
                .collect()
        })
    }

    /// 最後に描いた画面の値（タブの幅・折り返すか・余白など）
    pub(crate) fn drawn_screen(&self) -> Option<Screen> {
        Some(self.drawn.as_ref()?.screen)
    }

    /// 最後に描いたガターの幅（px。画面の左端から本文の左端まで）
    pub(crate) fn gutter_width(&self) -> Option<f32> {
        let drawn = self.drawn.as_ref()?;
        Some(f32::from(drawn.text_origin.x - drawn.bounds.left()))
    }

    /// 最後に描いた画面で、全部見えている行（上の端と下の端）
    pub(crate) fn full_lines(&self) -> Option<std::ops::RangeInclusive<usize>> {
        Some(self.viewport().visible_lines?.lines())
    }

    /// 行番号の左の帯の、`line` 行目（0 始まり）の上半分か下半分の点（ウインドウの座標。帯の左端から 1 px 右、
    /// 行の上端から 2 px 下か、下端から 2 px 上。マウスで押す所）。帯がないか、その行を描いていなければ `None`
    pub(crate) fn strip_point(&self, line: usize, half: RowHalf) -> Option<Point<Pixels>> {
        let drawn = self.drawn.as_ref()?;
        let left = drawn.gutter.marks_left?;
        let mut rows = drawn.list.rows.iter().filter(|row| row.line == line);
        let first = rows.next()?;
        let last = rows.next_back().unwrap_or(first);
        let y = match half {
            RowHalf::Upper => first.y + 2.0,
            RowHalf::Lower => last.y + drawn.screen.line_height - 2.0,
        };
        Some(gpui_kit::point(
            drawn.bounds.left() + gpui_kit::px(left + 1.0),
            drawn.text_origin.y + gpui_kit::px(y),
        ))
    }

    /// `position`（ウインドウの座標）を左のボタンで押したときに当たる変更箇所の印（帯の外・印のない行なら `None`）
    pub(crate) fn pressed_at(&self, position: Point<Pixels>) -> Option<MarkPress> {
        let (row, half) = self.strip_row(position)?;
        self.mark_press(row, half)
    }

    /// 行番号の列の右端から 1 px 左の x（ウインドウの座標。行番号の上を押す所）
    pub(crate) fn numbers_x(&self) -> Option<Pixels> {
        let drawn = self.drawn.as_ref()?;
        Some(drawn.bounds.left() + gpui_kit::px(drawn.gutter.numbers_right - 1.0))
    }

    /// 最後に描いた画面の真ん中（ウインドウの座標）
    pub(crate) fn middle(&self) -> Option<Point<Pixels>> {
        Some(self.drawn.as_ref()?.bounds.center())
    }

    /// 横に送った量（px。本文の左端に見えている、行の頭からの x。折り返すときと、まだ描いていなければ 0）
    pub(crate) fn left_edge(&self) -> f64 {
        self.drawn.as_ref().map_or(0.0, |drawn| {
            self.scroll.left.edge(&self.layout, &drawn.screen)
        })
    }

    /// 最後に描いた本文の左端と右端（ウインドウの座標の x。ガターの右から、本文の幅だけ）
    pub(crate) fn text_left_and_right(&self) -> Option<(Pixels, Pixels)> {
        let drawn = self.drawn.as_ref()?;
        let left = drawn.text_origin.x;
        Some((left, left + gpui_kit::px(drawn.screen.width)))
    }

    /// 裏で色分けの解析をしているか
    pub(crate) fn is_parsing(&self) -> bool {
        self.colors.is_parsing()
    }

    /// 行 `line` の色を付けた所（行の頭からのバイトの範囲と色）
    pub(crate) fn line_colors(&self, line: usize, cx: &App) -> Vec<(Range<usize>, Hsla)> {
        let start = self.text.line_start(line);
        let end = start + self.text.line(line).len();
        self.colors
            .styles(&(start..end), &*cx.theme().highlight_theme)
            .into_iter()
            .filter_map(|(range, style)| {
                Some((range.start - start..range.end - start, style.color?))
            })
            .collect()
    }
}
