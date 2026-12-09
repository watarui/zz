//! 配置の覚え: エディタコンポーネントが最後に配置したものから求めた値を、配置が変わるまで覚える。見えている行に
//! 長い行があるか（[`shows_long_line`]）もここで読む。
//!
//! 本文に重ねて描くもの（検索の一致の塗り・カーソル）は、描くたびにエディタコンポーネントに位置を尋ねる。
//! 尋ねる手間は行頭からの長さに比例する（折り返さない長い行の終わりの方では 1 回で数十ミリ秒）ので、配置が
//! 変わらないフレームでは前に求めた値を使う。配置が変わったかは、O(1) で読める値の組（配置の印
//! [`LayoutStamp`]）を比べて決める。
//!
//! 読む時は 2 つある（[`LayoutPhase`]）。描く前（render）に読む印は、テキストは新しいのに配置は前のフレームのまま、
//! ということがある（編集の直後）。その印で覚えると、配置のあとの印と同じになって古い値が残る。そこで:
//!
//! - 配置のあと（本文に重ねる `canvas` の prepaint）は、印が覚えたものと違えば求め直して覚える。
//! - 描く前は、印が覚えたものと同じときだけ覚えたものを使い（なければ求めて覚える）、スクロールだけが違うなら
//!   覚えたものを使う（スクロールは次の配置で効くので、配置はまだ前のまま）。ほかが違えばその場で求めて覚えない。
//!
//! 検索の塗りが長い行にある編集のフレームだけ、見えているバイトの範囲を 2 回求める（描く前と配置のあと）。
//!
//! 値の求め方は使う側が渡す（見えているバイトの範囲は `match_marks` の `visible_bytes`、カーソルの枠は `cursor`）。

use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;

use gpui_kit::base::input::EditorState;
use gpui_kit::{Bounds, Pixels};

use crate::rope_text::RopeText;

/// 見えている行ごとの、行の番号（折り返す前の行）と見えているバイトの範囲
pub(super) type VisibleBytes = Vec<(usize, Range<usize>)>;

/// エディタコンポーネントが最後に配置した見えている行に、長い行（[`zz_core::layout::LONG_LINE_BYTES`] より
/// 長い行）があるか。配置の前は `false`。行頭の位置だけで決めるので、覚えなくても軽い。
///
/// 長い行が見えている間は、行頭からの長さに比例して重くなるもの（角を丸める・カーソルの点滅で描き直し続ける）を
/// しない
pub(super) fn shows_long_line(state: &EditorState) -> bool {
    state
        .visible_row_range()
        .is_some_and(|rows| zz_core::layout::has_long_line(&RopeText(state.text()), rows))
}

/// 配置を読む時
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum LayoutPhase {
    /// 描く前（render）。エディタコンポーネントはまだこのフレームを配置していない
    Before,
    /// エディタコンポーネントがこのフレームを配置したあと（本文に重ねる `canvas` の prepaint）
    After,
}

/// 配置の印: エディタコンポーネントが最後に配置したものを表す、O(1) で読める値の組。同じなら配置も同じとみなす
#[derive(Debug, Clone, PartialEq)]
pub(super) struct LayoutStamp {
    /// 行の段の版（編集・折り返し直し・畳み・フォントやタブの幅の変更で変わる）
    version: usize,
    scroll_x: Pixels,
    /// 縦のスクロール（f64 のビット。大きなテキストの下の方では f32 に丸めると動きを見落とす）
    scroll_y: u64,
    /// 本文の枠
    input: Bounds<Pixels>,
    /// テキストを置いた所（スクロールの分ずれる）
    text: Option<Bounds<Pixels>>,
    /// 本文の原点までの距離（行番号の欄の幅）
    origin: Option<Pixels>,
    line_height: Option<Pixels>,
    /// 見えている行
    rows: Option<Range<usize>>,
}

impl LayoutStamp {
    pub(super) fn of(state: &EditorState) -> Self {
        Self {
            version: state.display_map().version(),
            scroll_x: state.scroll_offset().x,
            scroll_y: state.scroll_y_f64().to_bits(),
            input: state.input_bounds(),
            text: state.text_bounds(),
            origin: state.text_origin_offset(),
            line_height: state.line_height(),
            rows: state.visible_row_range(),
        }
    }

    /// スクロールのほかは同じか
    fn same_but_scroll(&self, other: &Self) -> bool {
        let scrolled = Self {
            scroll_x: other.scroll_x,
            scroll_y: other.scroll_y,
            ..self.clone()
        };
        scrolled == *other
    }
}

/// カーソルの枠（左上と高さ。幅は 0）と、カーソルの文字の幅
pub(super) type CursorBox = (Bounds<Pixels>, Pixels);

/// カーソルの枠を求めたときの、カーソルの文字（`offset..next`）と、文字の幅が読めないときに使う幅
#[derive(Debug, Clone, PartialEq)]
struct CursorKey {
    range: Range<usize>,
    space: Pixels,
}

/// 1 つの値の覚え
struct Slot<T> {
    value: Option<T>,
    /// 求めた回数（テストで、配置が変わらないフレームで求め直していないことを確かめる）
    #[cfg(test)]
    computed: usize,
}

impl<T> Default for Slot<T> {
    fn default() -> Self {
        Self {
            value: None,
            #[cfg(test)]
            computed: 0,
        }
    }
}

#[derive(Default)]
struct Memo {
    /// 覚えた値を求めたときの印（配置のあとに覚えたもの）
    stamp: Option<LayoutStamp>,
    /// 見えている行ごとの見えているバイトの範囲
    visible: Slot<Option<VisibleBytes>>,
    /// カーソルの枠と文字の幅（カーソルの文字ごと）
    cursor: Slot<(CursorKey, Option<CursorBox>)>,
}

impl Memo {
    /// 配置が変わった: 印を置き換えて、覚えた値を捨てる
    fn restamp(&mut self, stamp: LayoutStamp) {
        self.stamp = Some(stamp);
        self.visible.value = None;
        self.cursor.value = None;
    }
}

/// 配置の覚え。本文に重ねる `canvas` の prepaint からも読むので、写しは同じものを指す
#[derive(Clone, Default)]
pub(super) struct LayoutMemo(Rc<RefCell<Memo>>);

impl LayoutMemo {
    /// 見えている行ごとの、見えているバイトの範囲。同じ配置で求めたものがなければ `compute` で求める
    pub(super) fn visible_bytes(
        &self,
        state: &EditorState,
        phase: LayoutPhase,
        compute: impl FnOnce() -> Option<VisibleBytes>,
    ) -> Option<VisibleBytes> {
        let stamp = LayoutStamp::of(state);
        self.read(&stamp, phase, |memo| &mut memo.visible, |_| true, compute)
    }

    /// カーソルの文字（`offset..next`）の枠と幅。配置のあとに読む。前に求めたのと同じ文字で配置も同じなら、
    /// 求め直さない（`compute` を呼ばない）。`space` は文字の幅が読めないときに使う幅
    pub(super) fn cursor(
        &self,
        state: &EditorState,
        (range, space): (Range<usize>, Pixels),
        compute: impl FnOnce() -> Option<CursorBox>,
    ) -> Option<CursorBox> {
        let stamp = LayoutStamp::of(state);
        let key = CursorKey { range, space };
        let (_, found) = self.read(
            &stamp,
            LayoutPhase::After,
            |memo| &mut memo.cursor,
            |(kept, _)| *kept == key,
            || (key.clone(), compute()),
        );
        found
    }

    /// `slot` の値。覚えたものが使えて `fits` を満たせば写し、なければ `compute` で求める（覚えてよいときは覚える）
    fn read<T: Clone>(
        &self,
        stamp: &LayoutStamp,
        phase: LayoutPhase,
        slot: fn(&mut Memo) -> &mut Slot<T>,
        fits: impl Fn(&T) -> bool,
        compute: impl FnOnce() -> T,
    ) -> T {
        let mut memo = self.0.borrow_mut();
        // 覚えたものを使えるか・求めたものを覚えてよいか
        let (usable, keep) = match phase {
            LayoutPhase::After => {
                if memo.stamp.as_ref() != Some(stamp) {
                    memo.restamp(stamp.clone());
                }
                (true, true)
            }
            LayoutPhase::Before => match memo.stamp.as_ref() {
                Some(kept) if kept == stamp => (true, true),
                Some(kept) if kept.same_but_scroll(stamp) => (true, false),
                _ => (false, false),
            },
        };
        let slot = slot(&mut memo);
        if usable && let Some(value) = slot.value.as_ref().filter(|value| fits(value)) {
            return value.clone();
        }
        #[cfg(test)]
        {
            slot.computed += 1;
        }
        let value = compute();
        if keep {
            slot.value = Some(value.clone());
        }
        value
    }
}

/// 値ごとの、求めた回数（テストで確かめる）
#[cfg(test)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Computed {
    pub(super) visible: usize,
    pub(super) cursor: usize,
}

#[cfg(test)]
impl LayoutMemo {
    /// 値ごとの、求めた回数
    pub(super) fn computed(&self) -> Computed {
        let memo = self.0.borrow();
        Computed {
            visible: memo.visible.computed,
            cursor: memo.cursor.computed,
        }
    }

    /// 覚えているカーソルの文字と、その枠と幅
    pub(super) fn remembered_cursor(&self) -> Option<(Range<usize>, Option<CursorBox>)> {
        let memo = self.0.borrow();
        let (key, found) = memo.cursor.value.as_ref()?;
        Some((key.range.clone(), *found))
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::{point, px, size};

    use super::*;

    fn stamp(version: usize, scroll_x: f32) -> LayoutStamp {
        LayoutStamp {
            version,
            scroll_x: px(scroll_x),
            scroll_y: 0f64.to_bits(),
            input: Bounds::new(point(px(0.), px(0.)), size(px(400.), px(300.))),
            text: Some(Bounds::new(
                point(px(40.), px(0.)),
                size(px(360.), px(300.)),
            )),
            origin: Some(px(40.)),
            line_height: Some(px(20.)),
            rows: Some(0..15),
        }
    }

    /// `stamp` の印で `phase` に読む。求めたら `value` を返し、求めた回数を数える
    fn read(memo: &LayoutMemo, stamp: &LayoutStamp, phase: LayoutPhase, value: usize) -> usize {
        memo.read(
            stamp,
            phase,
            |memo| &mut memo.visible,
            |_| true,
            || Some(vec![(value, 0..value)]),
        )
        .map_or(0, |found| found[0].0)
    }

    /// 配置のあとは、同じ印なら覚えたものを使い、印が変われば求め直す
    #[test]
    fn after_layout_a_value_is_kept_until_the_stamp_changes() {
        let memo = LayoutMemo::default();
        assert_eq!(read(&memo, &stamp(1, 0.), LayoutPhase::After, 1), 1);
        assert_eq!(read(&memo, &stamp(1, 0.), LayoutPhase::After, 2), 1);
        assert_eq!(memo.computed().visible, 1);
        assert_eq!(read(&memo, &stamp(1, -50.), LayoutPhase::After, 3), 3);
        assert_eq!(read(&memo, &stamp(2, -50.), LayoutPhase::After, 4), 4);
        assert_eq!(memo.computed().visible, 3);
    }

    /// 描く前は、覚えた印と同じなら使い（なければ求めて覚える）、スクロールだけが違うなら使う
    #[test]
    fn before_layout_the_value_of_the_same_layout_is_used() {
        let memo = LayoutMemo::default();
        assert_eq!(read(&memo, &stamp(1, 0.), LayoutPhase::Before, 1), 1);
        assert_eq!(
            read(&memo, &stamp(1, 0.), LayoutPhase::Before, 2),
            2,
            "覚えた印がない"
        );
        read(&memo, &stamp(1, 0.), LayoutPhase::After, 3);
        assert_eq!(read(&memo, &stamp(1, 0.), LayoutPhase::Before, 4), 3);
        assert_eq!(
            read(&memo, &stamp(1, -50.), LayoutPhase::Before, 5),
            3,
            "スクロールだけ"
        );
        assert_eq!(memo.computed().visible, 3);
    }

    /// 描く前に印が覚えたものと違えば（編集の直後: テキストは新しく、配置は前のまま）、その場で求めて覚えない。
    /// 配置のあとで同じ印になっても、描く前に求めた値は使わない
    #[test]
    fn before_layout_a_new_stamp_is_not_remembered() {
        let memo = LayoutMemo::default();
        read(&memo, &stamp(1, 0.), LayoutPhase::After, 1);
        assert_eq!(read(&memo, &stamp(2, 0.), LayoutPhase::Before, 2), 2);
        assert_eq!(read(&memo, &stamp(2, 0.), LayoutPhase::Before, 3), 3);
        assert_eq!(read(&memo, &stamp(2, 0.), LayoutPhase::After, 4), 4);
        assert_eq!(read(&memo, &stamp(2, 0.), LayoutPhase::Before, 5), 4);
        assert_eq!(memo.computed().visible, 4);
    }

    /// 描く前にスクロールだけが違い、覚えた値がなければ、求めても覚えない
    #[test]
    fn before_layout_a_scrolled_stamp_does_not_fill_the_memo() {
        let memo = LayoutMemo::default();
        let kept = stamp(1, 0.);
        // ほかの値で印だけを覚える
        let key = CursorKey {
            range: 0..1,
            space: px(8.),
        };
        memo.read(
            &kept,
            LayoutPhase::After,
            |memo| &mut memo.cursor,
            |_| true,
            || (key, None),
        );
        assert_eq!(read(&memo, &stamp(1, -50.), LayoutPhase::Before, 1), 1);
        assert_eq!(read(&memo, &stamp(1, -50.), LayoutPhase::Before, 2), 2);
        assert_eq!(read(&memo, &kept, LayoutPhase::Before, 3), 3);
        assert_eq!(read(&memo, &kept, LayoutPhase::Before, 4), 3);
    }

    /// カーソルの枠は、カーソルの文字ごとに覚える（同じ配置でも、ほかの文字に動けば求め直す）
    #[test]
    fn cursor_boxes_are_kept_per_character() {
        let memo = LayoutMemo::default();
        let kept = stamp(1, 0.);
        let read_cursor = |range: Range<usize>, width: f32| {
            let key = CursorKey {
                range,
                space: px(8.),
            };
            memo.read(
                &kept,
                LayoutPhase::After,
                |memo| &mut memo.cursor,
                |(found, _)| *found == key,
                || (key.clone(), Some((Bounds::default(), px(width)))),
            )
            .1
            .map(|(_, width)| width)
        };
        assert_eq!(read_cursor(0..1, 1.), Some(px(1.)));
        assert_eq!(read_cursor(0..1, 2.), Some(px(1.)));
        assert_eq!(read_cursor(1..4, 3.), Some(px(3.)));
        assert_eq!(read_cursor(0..1, 4.), Some(px(4.)));
        assert_eq!(memo.computed().cursor, 3);
    }
}
