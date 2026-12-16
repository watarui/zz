//! 描くものの列（[`super::view`]）。位置の表は、半角を 1 マス・全角を 2 マス（1 マス 10 px）で作る

use proptest::prelude::*;

use super::testing::{bounds, input, measure_all, render, rows};
use super::*;
use crate::layout::chunks::counting::Counting;
use crate::layout::scroll::testing::screen;
use crate::layout::scroll::{Left, follow};
use crate::text::{Composition, RopeText, StringText, TextBuffer};

fn selections(all: &[(usize, usize)], primary: usize) -> Selections {
    let all = all
        .iter()
        .map(|&(anchor, head)| Selection::new(anchor, head))
        .collect();
    Selections::new(all, primary).unwrap()
}

#[test]
fn rows_show_the_visible_lines_with_numbers() {
    let text = StringText::new("ab\nあい\nc\nd");
    let selections = selections(&[(0, 0)], 0);
    let list = render(
        &input(&text, &selections),
        Scroll::default(),
        &screen(3, SoftWrap::On),
    );
    assert_eq!(
        rows(&list),
        [
            (0, 0..2, 0.0, Some(1), vec![0.0]),
            (1, 0..6, 20.0, Some(2), vec![0.0]),
            (2, 0..1, 40.0, Some(3), vec![0.0]),
        ]
    );
    assert_eq!((list.rows[1].left, list.rows[1].right), (0.0, 40.0));
}

/// 折り返した続きの画面の行は、行番号がなく、その画面の行の頭を左端に描く
#[test]
fn wrapped_rows_have_no_number_and_start_at_the_left() {
    let text = StringText::new("a".repeat(25));
    let selections = selections(&[(0, 0)], 0);
    let list = render(
        &input(&text, &selections),
        Scroll::default(),
        &screen(3, SoftWrap::On),
    );
    assert_eq!(
        rows(&list),
        [
            (0, 0..20, 0.0, Some(1), vec![0.0]),
            (0, 20..25, 20.0, None, vec![-200.0]),
        ]
    );
    assert_eq!((list.rows[1].left, list.rows[1].right), (0.0, 50.0));
}

/// いちばん上の行から描く（行の途中の画面の行からも）
#[test]
fn rows_start_at_the_scroll_position() {
    let text = StringText::new(format!("{}\nb\nc", "a".repeat(45)));
    let selections = selections(&[(0, 0)], 0);
    let scroll = Scroll {
        top: LineRow { line: 0, row: 2 },
        ..Scroll::default()
    };
    let list = render(&input(&text, &selections), scroll, &screen(2, SoftWrap::On));
    assert_eq!(
        rows(&list),
        [
            (0, 40..45, 0.0, None, vec![-400.0]),
            (1, 0..1, 20.0, Some(2), vec![0.0])
        ]
    );
}

/// 折り返さないとき、横に送った分だけ左へずらして描く
#[test]
fn rows_shift_left_by_the_horizontal_scroll() {
    let text = StringText::new("a".repeat(100));
    let selections = selections(&[(50, 50)], 0);
    let scroll = Scroll {
        left: Left {
            x: 300.0,
            ..Left::default()
        },
        ..Scroll::default()
    };
    let list = render(
        &input(&text, &selections),
        scroll,
        &screen(2, SoftWrap::Off),
    );
    assert_eq!(rows(&list), [(0, 0..100, 0.0, Some(1), vec![-300.0])]);
    assert_eq!(list.cursors[0].rect.x, 200.0);
}

/// ブロックカーソルは書記素の幅（全角は 2 マス）。行の終わりは空白 1 つ分
#[test]
fn a_block_cursor_covers_its_grapheme() {
    let text = StringText::new("ab\nあい");
    let selections = selections(&[(3, 3)], 0);
    let input = ViewInput {
        shape: SelectionShape::Inclusive,
        cursor_shape: CursorShape::Block,
        ..input(&text, &selections)
    };
    let list = render(&input, Scroll::default(), &screen(3, SoftWrap::On));
    let cursor = list.cursors[0];
    assert_eq!(
        (cursor.offset, cursor.rect, cursor.role),
        (
            3,
            Rect {
                x: 0.0,
                y: 20.0,
                width: 20.0,
                height: 20.0
            },
            CursorRole::Primary
        )
    );
    assert_eq!(cursor.frame, CursorFrame::VISIBLE);
}

#[test]
fn a_bar_cursor_sits_between_graphemes() {
    let text = StringText::new("ab\nあい");
    let selections = selections(&[(6, 6)], 0);
    let list = render(
        &input(&text, &selections),
        Scroll::default(),
        &screen(3, SoftWrap::On),
    );
    assert_eq!(
        list.cursors[0].rect,
        Rect {
            x: 20.0,
            y: 20.0,
            width: BAR_WIDTH,
            height: 20.0
        }
    );
}

#[test]
fn an_underline_cursor_at_the_line_end_is_one_space_wide() {
    let text = StringText::new("ab\nあい");
    let selections = selections(&[(2, 2)], 0);
    let input = ViewInput {
        cursor_shape: CursorShape::Underline,
        ..input(&text, &selections)
    };
    let list = render(&input, Scroll::default(), &screen(3, SoftWrap::On));
    assert_eq!(
        list.cursors[0].rect,
        Rect {
            x: 20.0,
            y: 18.0,
            width: 10.0,
            height: UNDERLINE
        }
    );
}

/// 複数のカーソルは、どれも描く。主のカーソルだけが主
#[test]
fn every_selection_has_a_cursor() {
    let text = StringText::new("ab\ncd");
    let selections = selections(&[(0, 1), (3, 4)], 1);
    let list = render(
        &input(&text, &selections),
        Scroll::default(),
        &screen(3, SoftWrap::On),
    );
    let cursors: Vec<_> = list
        .cursors
        .iter()
        .map(|cursor| (cursor.offset, cursor.role))
        .collect();
    assert_eq!(
        cursors,
        [(1, CursorRole::Secondary), (4, CursorRole::Primary)]
    );
    // 現在行は主のカーソルの行
    assert_eq!(list.current_line.map(|rect| rect.y), Some(20.0));
}

/// Visual モードの選択は、終わりの書記素まで。改行を越える行は、改行の分（空白の半分）だけ右へ伸ばす
#[test]
fn a_visual_selection_includes_the_head_grapheme() {
    let text = StringText::new("ab\nあい");
    let selections = selections(&[(1, 3)], 0);
    let input = ViewInput {
        shape: SelectionShape::Inclusive,
        ..input(&text, &selections)
    };
    let list = render(&input, Scroll::default(), &screen(3, SoftWrap::On));
    assert_eq!(list.selections.len(), 1);
    assert_eq!(bounds(&list.selections), (0.0, 0.0, 25.0, 40.0));
}

/// Visual モードの選択の `head` が行の終わり（改行の所）にあれば、改行の分（空白の半分）まで塗る
#[test]
fn a_visual_selection_ending_at_a_line_end_includes_the_newline() {
    let text = StringText::new("ab\nc");
    let selections = selections(&[(1, 2)], 0);
    let input = ViewInput {
        shape: SelectionShape::Inclusive,
        ..input(&text, &selections)
    };
    let list = render(&input, Scroll::default(), &screen(3, SoftWrap::On));
    assert_eq!(bounds(&list.selections), (10.0, 0.0, 25.0, 20.0));
}

/// 空の行の上の Visual モードの選択は、その行の改行の分を塗る
#[test]
fn a_visual_selection_on_an_empty_line_includes_the_newline() {
    let text = StringText::new("ab\n\nc");
    let selections = selections(&[(3, 3)], 0);
    let input = ViewInput {
        shape: SelectionShape::Inclusive,
        ..input(&text, &selections)
    };
    let list = render(&input, Scroll::default(), &screen(3, SoftWrap::On));
    assert_eq!(bounds(&list.selections), (0.0, 20.0, 5.0, 40.0));
}

/// Visual Line モードの選択は、両端の行の全部
#[test]
fn a_line_selection_covers_whole_lines() {
    let text = StringText::new("ab\nあい\nc");
    let selections = selections(&[(1, 4)], 0);
    let input = ViewInput {
        shape: SelectionShape::Lines,
        ..input(&text, &selections)
    };
    let list = render(&input, Scroll::default(), &screen(3, SoftWrap::On));
    assert_eq!(bounds(&list.selections), (0.0, 0.0, 45.0, 40.0));
}

/// Insert モードの空の選択は塗らない
#[test]
fn an_empty_selection_is_not_painted() {
    let text = StringText::new("ab");
    let selections = selections(&[(1, 1)], 0);
    let list = render(
        &input(&text, &selections),
        Scroll::default(),
        &screen(3, SoftWrap::On),
    );
    assert_eq!(list.selections, []);
}

/// 矩形選択は、行ごとに別の輪郭。カーソルは主の選択の分だけ
#[test]
fn a_block_selection_is_one_outline_per_line_with_one_cursor() {
    let text = StringText::new("abc\nabc");
    let selections = selections(&[(1, 2), (5, 6)], 1);
    let input = ViewInput {
        shape: SelectionShape::Block,
        cursor_shape: CursorShape::Block,
        ..input(&text, &selections)
    };
    let list = render(&input, Scroll::default(), &screen(3, SoftWrap::On));
    assert_eq!(list.selections.len(), 2);
    assert_eq!(bounds(&list.selections[1..]), (10.0, 20.0, 30.0, 40.0));
    let cursors: Vec<usize> = list.cursors.iter().map(|cursor| cursor.offset).collect();
    assert_eq!(cursors, [6]);
}

#[test]
fn matches_mark_the_current_one() {
    let text = StringText::new("ab ab\nab");
    let selections = selections(&[(0, 0)], 0);
    let matches = [0..2, 3..5, 6..8];
    let input = ViewInput {
        matches: &matches,
        current_match: Some(1),
        ..input(&text, &selections)
    };
    let list = render(&input, Scroll::default(), &screen(3, SoftWrap::On));
    let kinds: Vec<MatchKind> = list.matches.iter().map(|found| found.kind).collect();
    assert_eq!(
        kinds,
        [MatchKind::Other, MatchKind::Current, MatchKind::Other]
    );
    assert_eq!(bounds(&list.matches[1].contours), (30.0, 0.0, 50.0, 20.0));
}

#[test]
fn composition_is_underlined() {
    let text = StringText::new("aあい");
    let selections = selections(&[(7, 7)], 0);
    let input = ViewInput {
        composition: &[Range { start: 1, end: 7 }],
        ..input(&text, &selections)
    };
    let list = render(&input, Scroll::default(), &screen(3, SoftWrap::On));
    assert_eq!(
        list.composition,
        [Rect {
            x: 10.0,
            y: 19.0,
            width: 40.0,
            height: COMPOSITION_UNDERLINE
        }]
    );
}

/// 変換中の文字は全部の選択の位置に入るので、本文の型の範囲ごとに下線を引く
#[test]
fn composition_is_underlined_at_every_selection() {
    let cursors = Selections::new(vec![Selection::cursor(1), Selection::cursor(4)], 0).unwrap();
    let mut buffer = TextBuffer::new(RopeText::new("ab\ncd"), &cursors);
    buffer.compose("あ");
    let ranges = buffer.composition().map_or(&[][..], Composition::ranges);
    let input = ViewInput {
        composition: ranges,
        ..input(buffer.text(), buffer.selections())
    };
    let list = render(&input, Scroll::default(), &screen(3, SoftWrap::On));
    let underline = |y| Rect {
        x: 10.0,
        y,
        width: 20.0,
        height: COMPOSITION_UNDERLINE,
    };
    assert_eq!(list.composition, [underline(19.0), underline(39.0)]);
}

#[test]
fn invisibles_mark_blanks_and_newlines() {
    let text = StringText::new("a b\tc\nあ\u{3000}");
    let selections = selections(&[(0, 0)], 0);
    let input = ViewInput {
        invisibles: Invisibles::Shown,
        ..input(&text, &selections)
    };
    let list = render(&input, Scroll::default(), &screen(3, SoftWrap::On));
    let found: Vec<(Invisible, f32, f32, f32)> = list
        .invisibles
        .iter()
        .map(|invisible| {
            let rect = invisible.rect;
            (invisible.kind, rect.x, rect.y, rect.width)
        })
        .collect();
    assert_eq!(
        found,
        [
            (Invisible::Newline, 50.0, 0.0, 10.0),
            (Invisible::Space, 10.0, 0.0, 10.0),
            (Invisible::Tab, 30.0, 0.0, 10.0),
            (Invisible::FullWidthSpace, 20.0, 20.0, 20.0),
        ]
    );
    let hidden = render(
        &ViewInput {
            invisibles: Invisibles::Hidden,
            ..input
        },
        Scroll::default(),
        &screen(3, SoftWrap::On),
    );
    assert_eq!(hidden.invisibles, []);
}

#[test]
fn gutter_marks_cover_their_rows() {
    let text = StringText::new("a\n".repeat(3) + &"b".repeat(25));
    let selections = selections(&[(0, 0)], 0);
    let changes = [
        ChangedLines::Added(1..2),
        ChangedLines::Removed { before: 0 },
        ChangedLines::Modified(3..4),
        ChangedLines::Added(9..10),
    ];
    let input = ViewInput {
        changes: &changes,
        ..input(&text, &selections)
    };
    let list = render(&input, Scroll::default(), &screen(5, SoftWrap::On));
    let marks: Vec<(ChangeKind, f32, f32)> = list
        .gutter
        .iter()
        .map(|mark| (mark.kind, mark.top, mark.bottom))
        .collect();
    assert_eq!(
        marks,
        [
            (ChangeKind::Added, 20.0, 40.0),
            (ChangeKind::Removed, 0.0, 0.0),
            // 折り返した行は、続きの画面の行まで
            (ChangeKind::Modified, 60.0, 100.0),
        ]
    );
}

/// 最後の改行の後ろの空の行を描かないとき、テキストの終わりで消した所は、最後に描く行の下の境目
#[test]
fn a_removal_at_the_end_marks_the_bottom_of_the_last_drawn_line() {
    let text = StringText::new("a\nb\n");
    let selections = selections(&[(0, 0)], 0);
    let changes = [ChangedLines::Removed { before: 2 }];
    let input = ViewInput {
        changes: &changes,
        ..input(&text, &selections)
    };
    let list = render(&input, Scroll::default(), &screen(5, SoftWrap::On));
    assert_eq!(
        list.gutter,
        [GutterMark {
            kind: ChangeKind::Removed,
            top: 40.0,
            bottom: 40.0,
        }]
    );
}

/// ルーラーのマークは溝の px の四角。変更箇所は左の 3 分の 1、一致は真ん中の 3 分の 1。低いマークは真ん中を
/// 保って最低の高さまで伸ばし、溝の端では溝の中に収める
#[test]
fn ruler_marks_are_placed_in_their_lanes() {
    let mark = |kind, top, bottom| RulerMark { kind, top, bottom };
    let bar = Scrollbar {
        thumb: Thumb {
            start: 0.0,
            end: 0.5,
        },
        marks: vec![
            mark(MarkKind::Change(ChangeKind::Added), 0.25, 0.5),
            mark(MarkKind::Change(ChangeKind::Removed), 0.5, 0.5),
            mark(MarkKind::Match, 0.995, 1.0),
        ],
    };
    let rects: Vec<Rect> = bar
        .ruler(12.0, 200.0, |_| true)
        .iter()
        .map(|found| found.rect)
        .collect();
    assert_eq!(
        rects,
        [
            Rect {
                x: 0.0,
                y: 50.0,
                width: 4.0,
                height: 50.0
            },
            Rect {
                x: 0.0,
                y: 100.0 - RULER_MIN_MARK_HEIGHT / 2.0,
                width: 4.0,
                height: RULER_MIN_MARK_HEIGHT
            },
            Rect {
                x: 4.0,
                y: 200.0 - RULER_MIN_MARK_HEIGHT,
                width: 4.0,
                height: RULER_MIN_MARK_HEIGHT
            },
        ]
    );
}

/// 不透明な色の種類は、続けて描く同じ種類のマークのうち、縦に重なるか接するものを 1 つの四角にまとめる。間に
/// 違う種類のマークを描くとき・透ける色の種類は、まとめない
#[test]
fn opaque_ruler_marks_of_a_kind_merge_where_they_meet() {
    let mark = |kind, top, bottom| RulerMark { kind, top, bottom };
    let (added, modified) = (
        MarkKind::Change(ChangeKind::Added),
        MarkKind::Change(ChangeKind::Modified),
    );
    let bar = Scrollbar {
        thumb: Thumb {
            start: 0.0,
            end: 0.5,
        },
        marks: vec![
            mark(added, 0.0, 0.25),
            // 接する
            mark(added, 0.25, 0.375),
            // 重なる低いマーク（真ん中を保って伸ばした 6 px が、前のマークの終わりにかかる）
            mark(added, 0.38, 0.38),
            mark(modified, 0.5, 0.625),
            // 間に違う種類を描いたので、前の足した行のマークとはまとめない
            mark(added, 0.625, 0.75),
            mark(MarkKind::Match, 0.75, 0.875),
            mark(MarkKind::Match, 0.875, 1.0),
        ],
    };
    let opaque = |kind| kind != MarkKind::Match;
    let rects: Vec<(MarkKind, f32, f32)> = bar
        .ruler(12.0, 200.0, opaque)
        .iter()
        .map(|found| (found.kind, found.rect.y, found.rect.y + found.rect.height))
        .collect();
    assert_eq!(
        rects,
        [
            (added, 0.0, 79.0),
            (modified, 100.0, 125.0),
            (added, 125.0, 150.0),
            (MarkKind::Match, 150.0, 175.0),
            (MarkKind::Match, 175.0, 200.0),
        ]
    );
    // どれも透ける色なら、マーク 1 つに 1 つ
    assert_eq!(bar.ruler(12.0, 200.0, |_| false).len(), bar.marks.len());
}

/// 溝を塗った結果: 画素の真ん中（1/4 px ごと）ごとに、塗った順の色の重なり。不透明な色は下を消すので、最後の
/// 不透明な塗りより下は捨てる（四角は上端と左端を含み、下端と右端を含まない。GPU が画素の真ん中で決めるのと同じ）
fn painted(
    rects: &[RulerRect],
    opaque: impl Fn(MarkKind) -> bool,
    width: u16,
    track: u16,
) -> Vec<Vec<MarkKind>> {
    let quarters = |length: u16| (0..length * 4).map(|at| f32::from(at) / 4.0);
    let mut pixels = Vec::new();
    for x in quarters(width) {
        for y in quarters(track) {
            let mut stack: Vec<MarkKind> = rects
                .iter()
                .filter(|found| {
                    let rect = found.rect;
                    (rect.x..rect.x + rect.width).contains(&x)
                        && (rect.y..rect.y + rect.height).contains(&y)
                })
                .map(|found| found.kind)
                .collect();
            if let Some(cover) = stack.iter().rposition(|&kind| opaque(kind)) {
                stack.drain(..cover);
            }
            pixels.push(stack);
        }
    }
    pixels
}

fn any_mark_kind() -> impl Strategy<Value = MarkKind> {
    prop_oneof![
        Just(MarkKind::Change(ChangeKind::Added)),
        Just(MarkKind::Change(ChangeKind::Modified)),
        Just(MarkKind::Change(ChangeKind::Removed)),
        Just(MarkKind::Match),
    ]
}

proptest! {
    /// まとめた四角を塗っても、マーク 1 つに 1 つの四角を塗ったのと同じ絵になる（不透明と透ける色が混ざっても。
    /// 位置は 1/64 ごとにして、四角の端の計算に丸めが入らないようにする）
    #[test]
    fn merged_ruler_marks_paint_the_same_picture(
        marks in proptest::collection::vec((any_mark_kind(), 0u8..=64, 0u8..=8), 0..24),
        opaque in proptest::collection::vec(proptest::bool::ANY, 4),
    ) {
        let index = |kind| match kind {
            MarkKind::Change(ChangeKind::Added) => 0,
            MarkKind::Change(ChangeKind::Modified) => 1,
            MarkKind::Change(ChangeKind::Removed) => 2,
            MarkKind::Match => 3,
        };
        let opaque = |kind| opaque[index(kind)];
        let bar = Scrollbar {
            thumb: Thumb {
                start: 0.0,
                end: 1.0,
            },
            marks: marks
                .iter()
                .map(|&(kind, top, length)| RulerMark {
                    kind,
                    top: f32::from(top) / 64.0,
                    bottom: (f32::from(top) + f32::from(length)) / 64.0,
                })
                .collect(),
        };
        let (width, track) = (12, 64);
        let one_each = bar.ruler(f32::from(width), f32::from(track), |_| false);
        prop_assert_eq!(one_each.len(), bar.marks.len());
        let merged = bar.ruler(f32::from(width), f32::from(track), opaque);
        prop_assert_eq!(
            painted(&merged, opaque, width, track),
            painted(&one_each, opaque, width, track)
        );
    }
}

/// つまみの位置は、測っていない行を画面の行 1 つと数えた見積もり
#[test]
fn the_scrollbar_estimates_unmeasured_lines() {
    let text = StringText::new(format!("{}\n{}", "a".repeat(45), "b\n".repeat(98)));
    let selections = selections(&[(0, 0)], 0);
    let matches = [Range { start: 46, end: 47 }];
    let input = ViewInput {
        ruler_matches: &matches,
        ..input(&text, &selections)
    };
    let list = render(&input, Scroll::default(), &screen(10, SoftWrap::On));
    // 100 行のうち 1 行目が画面の行 3 つ: 全部で 102。溝は 102 + 10 - 1
    let length = 111.0;
    assert_eq!(list.scrollbar.thumb.start, 0.0);
    assert_eq!(list.scrollbar.thumb.end, 10.0 / length);
    assert_eq!(
        list.scrollbar.marks,
        [RulerMark {
            kind: MarkKind::Match,
            top: 3.0 / length,
            bottom: 4.0 / length,
        }]
    );
}

/// ルーラーの一致のマークは、ルーラーに渡した一致（ファイル全体の一致の、近いものをまとめた範囲）の行に出す。行を
/// またぐ範囲は頭の行から終わりの行まで（終わりが行頭ちょうどなら、その行は入れない）。テキストの外の範囲（数え直す前の
/// 古い一致）は出さない。本文に塗る一致（見えている行の分）は出さない
#[test]
fn the_ruler_marks_the_lines_of_the_ruler_matches() {
    let text = StringText::new("a\nb\nc\nd\ne\n");
    let selections = selections(&[(0, 0)], 0);
    let shown = [Range { start: 0, end: 1 }];
    // 2 行目の 2 つの一致は、同じ行なので 1 つのマークにする
    let ruler = [
        Range { start: 2, end: 3 },
        Range { start: 3, end: 3 },
        Range { start: 4, end: 8 },
        Range { start: 8, end: 10 },
        Range { start: 20, end: 21 },
    ];
    let input = ViewInput {
        matches: &shown,
        ruler_matches: &ruler,
        ..input(&text, &selections)
    };
    let list = render(&input, Scroll::default(), &screen(10, SoftWrap::On));
    // 6 行（最後の改行の後ろの空の行も描く）。溝は 6 + 10 - 1
    let length = 15.0;
    let mark = |top: f32, bottom: f32| RulerMark {
        kind: MarkKind::Match,
        top: top / length,
        bottom: bottom / length,
    };
    assert_eq!(
        list.scrollbar.marks,
        [mark(1.0, 2.0), mark(2.0, 4.0), mark(4.0, 5.0)]
    );
}

/// つまみは溝の割合を px にしたもの。短すぎるつまみは最短の長さまで伸ばし、両端に着ける
#[test]
fn the_thumb_has_a_minimum_length() {
    let bar = |start: f32, end: f32| Thumb { start, end };
    assert_eq!(bar(0.25, 0.75).span(200.0), 50.0..150.0);
    assert_eq!(bar(0.25, 0.75).fraction_at(50.0, 200.0), 0.25);
    // 1% のつまみは 48 px。上端は 0 から 200 − 48 まで
    assert_eq!(bar(0.0, 0.01).span(200.0), 0.0..48.0);
    assert_eq!(bar(0.99, 1.0).span(200.0), 152.0..200.0);
    assert_eq!(bar(0.99, 1.0).fraction_at(152.0, 200.0), 0.99);
    assert_eq!(bar(0.0, 0.01).fraction_at(-10.0, 200.0), 0.0);
}

/// 溝の割合から、いちばん上の画面の行を選ぶ（つまみの逆。折り返した行は画面の行で数える）
#[test]
fn the_top_follows_the_fraction_of_the_track() {
    let text = StringText::new(format!("{}\n{}", "a".repeat(45), "b\n".repeat(98)));
    let selections = selections(&[(0, 0)], 0);
    let screen = screen(10, SoftWrap::On);
    let mut cache = LayoutCache::default();
    measure_all(
        &input(&text, &selections),
        Scroll::default(),
        &screen,
        &mut cache,
    );
    // 溝は 102 + 10 - 1 = 111 の画面の行
    assert_eq!(
        top_at(text.line_count(), 0.0, &screen, &cache),
        LineRow { line: 0, row: 0 }
    );
    assert_eq!(
        top_at(text.line_count(), 2.0 / 111.0, &screen, &cache),
        LineRow { line: 0, row: 2 }
    );
    assert_eq!(
        top_at(text.line_count(), 3.0 / 111.0, &screen, &cache),
        LineRow { line: 1, row: 0 }
    );
    assert_eq!(
        top_at(text.line_count(), 1.0, &screen, &cache),
        LineRow { line: 99, row: 0 }
    );
    let scroll = Scroll {
        top: top_at(text.line_count(), 50.0 / 111.0, &screen, &cache),
        ..Scroll::default()
    };
    let list = view(&input(&text, &selections), scroll, &screen, &cache, 0);
    assert_eq!(list.scrollbar.thumb.start, 50.0 / 111.0);
}

/// 溝の全体を占めるつまみ（全部が見えている）だけを、描かないつまみとみなす
#[test]
fn only_a_thumb_over_the_whole_track_fills_it() {
    let thumb = |start: f32, end: f32| Thumb { start, end };
    assert!(thumb(0.0, 1.0).fills_track());
    assert!(!thumb(0.0, 0.99).fills_track());
    assert!(!thumb(0.01, 1.0).fills_track());
}

/// 横に送った量 `x`（px。1 行目から数える）の、いちばん上が行 `top` のスクロール位置で、`text` を描いた横の
/// スクロールバー（画面は幅 200 px・高さ 5 行。1 マス 10 px）
fn sideways_of(text: &str, top: usize, x: f64, soft_wrap: SoftWrap) -> Option<SidewaysBar> {
    let text = StringText::new(text);
    let selections = selections(&[(0, 0)], 0);
    let scroll = Scroll {
        top: LineRow { line: top, row: 0 },
        left: Left {
            x,
            ..Left::default()
        },
    };
    render(&input(&text, &selections), scroll, &screen(5, soft_wrap)).sideways
}

/// 横のスクロールバーは、折り返さないとき、見えている行のどれかが本文の幅より広いときだけ出る。溝の全体は、
/// いちばん広い行に行の終わりの空白 1 つを足した幅で、つまみは見えている所
#[test]
fn the_sideways_bar_appears_for_a_wide_visible_line() {
    let wide = format!("{}\nb\nc", "a".repeat(30));
    assert_eq!(
        sideways_of(&wide, 0, 0.0, SoftWrap::Off),
        Some(SidewaysBar {
            thumb: Thumb {
                start: 0.0,
                end: 200.0 / 310.0,
            },
            width: 310.0,
        })
    );
    assert_eq!(sideways_of(&wide, 0, 0.0, SoftWrap::On), None);
    assert_eq!(sideways_of("abc\ndef", 0, 0.0, SoftWrap::Off), None);
    // 19 マスと行の終わりの空白 1 つは、20 マスの本文にちょうど収まる。20 マスは収まらない
    assert_eq!(sideways_of(&"a".repeat(19), 0, 0.0, SoftWrap::Off), None);
    assert!(sideways_of(&"a".repeat(20), 0, 0.0, SoftWrap::Off).is_some());
}

/// 見えていない行が広くても、横のスクロールバーは出ない。右へ送ってあれば、見えている行が短くても、戻れるように
/// 出す（溝の全体は、今の左端から本文の幅の所まで）
#[test]
fn the_sideways_bar_counts_only_the_visible_lines() {
    let text = format!("{}{}", "s\n".repeat(10), "a".repeat(30));
    assert_eq!(sideways_of(&text, 0, 0.0, SoftWrap::Off), None);
    assert!(sideways_of(&text, 8, 0.0, SoftWrap::Off).is_some());
    assert_eq!(
        sideways_of(&text, 0, 100.0, SoftWrap::Off),
        Some(SidewaysBar {
            thumb: Thumb {
                start: 100.0 / 300.0,
                end: 1.0,
            },
            width: 300.0,
        })
    );
}

/// 横のつまみを溝の割合の所に置くと、その割合の所まで横に送る。右は、いちばん広い行の終わりの空白 1 つが見える所まで
#[test]
fn the_sideways_thumb_moves_the_left_edge() {
    let text = StringText::new(format!("{}\nb", "a".repeat(30)));
    let selections = selections(&[(0, 0)], 0);
    let screen = screen(5, SoftWrap::Off);
    let mut cache = LayoutCache::default();
    let input = input(&text, &selections);
    measure_all(&input, Scroll::default(), &screen, &mut cache);
    let list = view(&input, Scroll::default(), &screen, &cache, 0);
    let bar = list
        .sideways
        .expect("the first line is wider than the screen");
    // 溝を 310 px にすると、つまみは 200 px で、溝の 1 px が 1 px 送る
    let edge = |fraction: f32| {
        bar.scroll_at(fraction, Scroll::default(), &screen, &cache)
            .left
            .edge(&cache, &screen)
    };
    let near = |at: f32, expected: f64| {
        let edge = edge(bar.thumb.fraction_at(at, 310.0));
        assert!((edge - expected).abs() < 1e-3, "{at} px: {edge}");
    };
    near(55.0, 55.0);
    near(500.0, 110.0);
    near(-5.0, 0.0);
    let right = bar.scroll_at(1.0, Scroll::default(), &screen, &cache);
    let list = view(&input, right, &screen, &cache, 0);
    assert_eq!(list.sideways.map(|bar| bar.thumb.end), Some(1.0));
}

/// 改行で終わるテキストの後ろの空の行は、行に数えないなら描かない（行番号も出さない）。スクロールバーの溝も、
/// その行を数えない
#[test]
fn the_empty_line_after_the_final_newline_is_not_drawn() {
    let text = StringText::new("a\nb\n");
    let selections = selections(&[(0, 0)], 0);
    let uncounted = ViewInput {
        empty_last_line: EmptyLastLine::Uncounted,
        ..input(&text, &selections)
    };
    let list = render(&uncounted, Scroll::default(), &screen(1, SoftWrap::On));
    assert_eq!(rows(&list).len(), 1);
    assert_eq!(
        (list.scrollbar.thumb.start, list.scrollbar.thumb.end),
        (0.0, 0.5)
    );
    let list = render(&uncounted, Scroll::default(), &screen(5, SoftWrap::On));
    let numbers: Vec<Option<usize>> = list.rows.iter().map(|row| row.number).collect();
    assert_eq!(numbers, [Some(1), Some(2)]);
    // 最後の行の改行は、改行で終わる行として描く（不可視文字の記号も出る）
    let shown = ViewInput {
        invisibles: Invisibles::Shown,
        ..uncounted
    };
    let list = render(&shown, Scroll::default(), &screen(5, SoftWrap::On));
    let newlines = list
        .invisibles
        .iter()
        .filter(|mark| mark.kind == Invisible::Newline)
        .count();
    assert_eq!(newlines, 2);
}

/// 行として数える（Vim が覚えている）なら、終わりの空の行も行番号を付けて描く
#[test]
fn a_counted_empty_last_line_is_drawn() {
    let text = StringText::new("a\nb\n");
    let selections = selections(&[(0, 0)], 0);
    let list = render(
        &input(&text, &selections),
        Scroll::default(),
        &screen(5, SoftWrap::On),
    );
    let numbers: Vec<Option<usize>> = list.rows.iter().map(|row| row.number).collect();
    assert_eq!(numbers, [Some(1), Some(2), Some(3)]);
}

/// カーソルが終わりの空の行にあれば、行に数えなくても描く（カーソルの置き場をなくさない）
#[test]
fn the_empty_last_line_is_drawn_while_a_cursor_is_on_it() {
    let text = StringText::new("a\nb\n");
    let selections = selections(&[(0, 0), (4, 4)], 0);
    let input = ViewInput {
        empty_last_line: EmptyLastLine::Uncounted,
        ..input(&text, &selections)
    };
    assert_eq!(input.lines(), 3);
    let list = render(&input, Scroll::default(), &screen(5, SoftWrap::On));
    assert_eq!(list.rows.len(), 3);
    assert_eq!(list.cursors.len(), 2);
}

/// 改行で終わらないテキストと、空のテキストは、行の数のまま
#[test]
fn texts_without_a_final_newline_draw_every_line() {
    let cursor = selections(&[(0, 0)], 0);
    for (text, lines) in [("a\nb", 2), ("", 1), ("\n", 1)] {
        let text = StringText::new(text);
        assert_eq!(
            drawn_lines(&text, &cursor, EmptyLastLine::Uncounted),
            lines,
            "{text:?}"
        );
    }
}

/// 描く行の数より下へは、スクロールも溝の割合も行かない
#[test]
fn scrolling_stops_at_the_last_drawn_line() {
    let text = StringText::new("a\nb\nc\n");
    let selections = selections(&[(0, 0)], 0);
    let input = ViewInput {
        empty_last_line: EmptyLastLine::Uncounted,
        ..input(&text, &selections)
    };
    let screen = screen(1, SoftWrap::On);
    let cache = LayoutCache::default();
    let lines = input.lines();
    assert_eq!(lines, 3);
    assert_eq!(
        Scroll::default().down(100, lines, &cache).top,
        LineRow { line: 2, row: 0 }
    );
    assert_eq!(
        top_at(lines, 1.0, &screen, &cache),
        LineRow { line: 2, row: 0 }
    );
}

/// 測った文字列は、もう 1 度配置するために、同じ中身で作り直せる
#[test]
fn a_planned_piece_can_be_made_again() {
    let long = "a".repeat(40_000);
    let text = StringText::new(format!("x\t1\n{long}"));
    let selections = selections(&[(0, 0)], 0);
    let screen = screen(3, SoftWrap::Off);
    let pieces = plan(
        &input(&text, &selections),
        Scroll::default(),
        &screen,
        &LayoutCache::default(),
    );
    assert!(pieces.len() >= 2, "{}", pieces.len());
    for planned in pieces {
        assert_eq!(piece(&text, planned.key()), planned);
    }
}

/// 次に描き直す時は、カーソルの点滅が決める
#[test]
fn blinking_decides_the_next_redraw() {
    let text = StringText::new("a");
    let selections = selections(&[(0, 0)], 0);
    let blink = ViewInput {
        blinking: CursorBlinking::Blink,
        ..input(&text, &selections)
    };
    assert_eq!(
        render(&blink, Scroll::default(), &screen(3, SoftWrap::On)).redraw,
        Redraw::After(500)
    );
    assert_eq!(
        render(
            &input(&text, &selections),
            Scroll::default(),
            &screen(3, SoftWrap::On)
        )
        .redraw,
        Redraw::Never
    );
}

/// カーソルを描かないなら、現在行も塗らず、点滅していても描き直さない（選択は塗る）
#[test]
fn a_hidden_cursor_draws_neither_the_cursor_nor_the_current_line() {
    let text = StringText::new("ab\ncd");
    let selections = selections(&[(0, 1)], 0);
    let hidden = ViewInput {
        blinking: CursorBlinking::Blink,
        cursor_display: CursorDisplay::Hidden,
        ..input(&text, &selections)
    };
    let list = render(&hidden, Scroll::default(), &screen(3, SoftWrap::On));
    assert!(list.cursors.is_empty(), "{:?}", list.cursors);
    assert_eq!(list.current_line, None);
    assert_eq!(list.redraw, Redraw::Never);
    let shown = render(
        &input(&text, &selections),
        Scroll::default(),
        &screen(3, SoftWrap::On),
    );
    assert_eq!(shown.cursors.len(), 1);
    assert!(shown.current_line.is_some());
    assert_eq!(list.selections, shown.selections, "選択は同じに塗る");
    assert_eq!(list.selections.len(), 1);
}

/// 4 MiB の 1 行の終わりにカーソルを置いて描いても、読むのは見えているかたまりの近くだけ（行の長さに比例しない）
#[test]
fn a_huge_line_reads_only_what_is_visible() {
    let long = "a".repeat(4 * 1024 * 1024);
    let text = Counting::new(&format!("x\n{long}\ny"));
    let end = 2 + long.len();
    let selections = selections(&[(end, end)], 0);
    let input = input(&text, &selections);
    let screen = screen(3, SoftWrap::Off);
    let mut cache = LayoutCache::default();
    measure_all(&input, Scroll::default(), &screen, &mut cache);
    let scroll = follow(Scroll::default(), end, &text, &screen, &cache);
    measure_all(&input, scroll, &screen, &mut cache);
    let list = view(&input, scroll, &screen, &cache, 0);
    assert!(text.read.get() < 16 * 1024, "{}", text.read.get());
    // カーソルは画面の右端に見えていて、長い行は見えているかたまりを描く
    let cursor = list.cursors[0].rect;
    assert!((0.0..=200.0).contains(&cursor.x), "{cursor:?}");
    assert_eq!(cursor.y, 20.0);
    let pieces: Vec<PieceKey> = list.rows[1].pieces.iter().map(|piece| piece.key).collect();
    assert_eq!(
        pieces,
        [PieceKey {
            line: 1,
            part: Part::Chunk(4095)
        }]
    );
}

/// 字下げの線の、左端・上端・カーソルのある塊の線か
fn guides(list: &DrawList) -> Vec<(f32, f32, GuideRole)> {
    list.indent_guides
        .iter()
        .map(|guide| (guide.rect.x, guide.rect.y, guide.role))
        .collect()
}

/// 字下げの段ごとに、タブの幅の桁の所へ線を引く。カーソルの行が始める塊の線は、カーソルのある塊の線
#[test]
fn indent_guides_mark_each_level() {
    let text = StringText::new("a\n    b\n        c\nd");
    let selections = selections(&[(0, 0)], 0);
    let input = ViewInput {
        indent_guides: IndentGuides::Shown,
        ..input(&text, &selections)
    };
    let list = render(&input, Scroll::default(), &screen(5, SoftWrap::On));
    assert_eq!(
        guides(&list),
        [
            (0.0, 20.0, GuideRole::Active),
            (0.0, 40.0, GuideRole::Active),
            (40.0, 40.0, GuideRole::Other),
        ]
    );
    assert!(
        list.indent_guides
            .iter()
            .all(
                |guide| (guide.rect.width - GUIDE_WIDTH).abs() < f32::EPSILON
                    && (guide.rect.height - 20.0).abs() < f32::EPSILON
            )
    );
    let hidden = render(
        &ViewInput {
            indent_guides: IndentGuides::Hidden,
            ..input
        },
        Scroll::default(),
        &screen(5, SoftWrap::On),
    );
    assert_eq!(hidden.indent_guides, []);
}

/// 空白だけの行も、塊の中なら線を引く（見えている行の外の行も見て決める）
#[test]
fn indent_guides_run_through_blank_lines() {
    let text = StringText::new("a\n    b\n\n    c\nd");
    let selections = selections(&[(0, 0)], 0);
    let input = ViewInput {
        indent_guides: IndentGuides::Shown,
        ..input(&text, &selections)
    };
    let scroll = Scroll {
        top: LineRow { line: 2, row: 0 },
        ..Scroll::default()
    };
    let list = render(&input, scroll, &screen(1, SoftWrap::On));
    assert_eq!(guides(&list), [(0.0, 0.0, GuideRole::Other)]);
}

/// 折り返さないとき、横に送った分だけ左へずらし、画面の左の外の線は引かない
#[test]
fn indent_guides_shift_left_by_the_horizontal_scroll() {
    let text = StringText::new(format!("a\n        {}", "b".repeat(40)));
    let selections = selections(&[(0, 0)], 0);
    let input = ViewInput {
        indent_guides: IndentGuides::Shown,
        ..input(&text, &selections)
    };
    let scroll = Scroll {
        left: Left {
            x: 20.0,
            ..Left::default()
        },
        ..Scroll::default()
    };
    let list = render(&input, scroll, &screen(2, SoftWrap::Off));
    // 0 桁の線（カーソルの行が始める塊の線）は画面の左の外。4 桁の線だけを引く
    assert_eq!(guides(&list), [(20.0, 20.0, GuideRole::Other)]);
}

/// 折り返した続きの画面の行には、線を引かない（頭から文字がある）
#[test]
fn indent_guides_skip_wrapped_rows() {
    let text = StringText::new(format!("a\n    {}", "b".repeat(30)));
    let selections = selections(&[(0, 0)], 0);
    let input = ViewInput {
        indent_guides: IndentGuides::Shown,
        ..input(&text, &selections)
    };
    let list = render(&input, Scroll::default(), &screen(4, SoftWrap::On));
    assert!(list.rows.len() > 2, "{:?}", rows(&list));
    assert_eq!(guides(&list), [(0.0, 20.0, GuideRole::Active)]);
}

/// 行ごとに決まった飾りを返す読み口（読んだ行を覚えて、見えている行の分だけ読むことを確かめる）
#[derive(Debug)]
struct Labels {
    rows: Vec<RowLabel>,
    fills: Vec<RangeFill>,
    read: std::cell::RefCell<Vec<usize>>,
}

impl Labels {
    fn new(rows: Vec<RowLabel>, fills: Vec<RangeFill>) -> Self {
        Self {
            rows,
            fills,
            read: std::cell::RefCell::default(),
        }
    }
}

impl RowLabels for Labels {
    fn line_count(&self) -> usize {
        self.rows.len()
    }

    fn digits(&self) -> crate::layout::row_labels::LabelDigits {
        crate::layout::row_labels::LabelDigits::default()
    }

    fn label(&self, line: usize) -> RowLabel {
        self.read.borrow_mut().push(line);
        self.rows[line]
    }

    fn fills(&self, _: Range<usize>) -> Vec<RangeFill> {
        self.fills.clone()
    }
}

fn label(old: Option<usize>, new: Option<usize>) -> RowLabel {
    use crate::layout::row_labels::{RowBackground, RowSign};
    let (sign, background) = match (old, new) {
        (Some(_), None) => (RowSign::Minus, RowBackground::Removed),
        (None, Some(_)) => (RowSign::Plus, RowBackground::Added),
        _ => (RowSign::Blank, RowBackground::Plain),
    };
    RowLabel {
        old,
        new,
        sign,
        background,
    }
}

/// 行の飾りは、見えている画面の行の分だけ読む。折り返した続きの画面の行にも同じ飾りが入る（背景を塗るため）
#[test]
fn row_labels_are_read_only_for_the_visible_rows() {
    let text = StringText::new(format!("a\n{}\nc\nd\ne", "b".repeat(25)));
    let selections = selections(&[(0, 0)], 0);
    let labels = Labels::new(
        vec![
            label(Some(1), Some(1)),
            label(Some(2), None),
            label(None, Some(2)),
            label(Some(3), Some(3)),
            label(Some(4), Some(4)),
        ],
        Vec::new(),
    );
    let input = ViewInput {
        row_labels: Some(&labels),
        ..input(&text, &selections)
    };
    let list = render(&input, Scroll::default(), &screen(3, SoftWrap::On));
    let drawn: Vec<(usize, Option<usize>, Option<RowLabel>)> = list
        .rows
        .iter()
        .map(|row| (row.line, row.number, row.label))
        .collect();
    assert_eq!(
        drawn,
        [
            (0, Some(1), Some(label(Some(1), Some(1)))),
            (1, Some(2), Some(label(Some(2), None))),
            (1, None, Some(label(Some(2), None))),
        ]
    );
    let mut read = labels.read.borrow().clone();
    read.sort_unstable();
    read.dedup();
    assert_eq!(read, [0, 1], "見えていない行は読まない");
}

/// 飾りのある行の数より後ろの行と、飾りを渡さない画面には、飾りを入れない
#[test]
fn rows_past_the_labels_have_no_label() {
    let text = StringText::new("a\nb");
    let selections = selections(&[(0, 0)], 0);
    let labels = Labels::new(vec![label(Some(1), Some(1))], Vec::new());
    let labeled = ViewInput {
        row_labels: Some(&labels),
        ..input(&text, &selections)
    };
    let list = render(&labeled, Scroll::default(), &screen(3, SoftWrap::On));
    assert_eq!(list.rows[1].label, None);
    let plain = render(
        &input(&text, &selections),
        Scroll::default(),
        &screen(3, SoftWrap::On),
    );
    assert!(plain.rows.iter().all(|row| row.label.is_none()));
}

/// 範囲の塗りは、画面の行ごとの四角（角は丸めない）。折り返した行は画面の行ごとに分け、見えていない所は入れない
#[test]
fn fills_are_rectangles_per_screen_row() {
    use crate::layout::row_labels::FillKind;
    let text = StringText::new(format!("ab\n{}\nc\nd", "x".repeat(25)));
    let selections = selections(&[(0, 0)], 0);
    let fills = [
        RangeFill {
            range: 1..2,
            kind: FillKind::Removed,
        },
        RangeFill {
            range: 3 + 18..3 + 22,
            kind: FillKind::Added,
        },
        RangeFill {
            range: 29..29,
            kind: FillKind::Added,
        },
        // 画面の外（3 行の画面で、4 行目）
        RangeFill {
            range: 31..32,
            kind: FillKind::Added,
        },
    ];
    let input = ViewInput {
        fills: &fills,
        ..input(&text, &selections)
    };
    let list = render(&input, Scroll::default(), &screen(3, SoftWrap::On));
    let rect = |x: f32, y: f32, width: f32| Rect {
        x,
        y,
        width,
        height: 20.0,
    };
    assert_eq!(
        list.fills,
        [
            FillDraw {
                kind: FillKind::Removed,
                rect: rect(10.0, 0.0, 10.0),
            },
            FillDraw {
                kind: FillKind::Added,
                rect: rect(180.0, 20.0, 20.0),
            },
            FillDraw {
                kind: FillKind::Added,
                rect: rect(0.0, 40.0, 20.0),
            },
        ]
    );
}

/// 前の素朴な形のガターのマーク: マークごとに、画面の行を全部見る（[`ScreenView::gutter`] が同じ結果を返すことを
/// 確かめる）
fn gutter_scanning_every_row<T: TextSource + ?Sized>(
    view: &ScreenView<'_, '_, T>,
    changes: &[ChangedLines],
    lines: usize,
) -> Vec<GutterMark> {
    let height = view.screen.line_height;
    changes
        .iter()
        .filter_map(|change| match change {
            ChangedLines::Added(lines) | ChangedLines::Modified(lines) => {
                let mut rows = view.rows.iter().filter(|row| lines.contains(&row.line));
                let first = rows.next()?;
                let last = rows.next_back().unwrap_or(first);
                let kind = if matches!(change, ChangedLines::Added(_)) {
                    ChangeKind::Added
                } else {
                    ChangeKind::Modified
                };
                Some(GutterMark {
                    kind,
                    top: first.y,
                    bottom: last.y + height,
                })
            }
            ChangedLines::Removed { before } => {
                let first = view
                    .rows
                    .iter()
                    .find(|row| row.line == *before && row.nth == 0);
                let y = if let Some(row) = first {
                    row.y
                } else {
                    let last = view.rows.last()?;
                    (*before >= lines && last.last && last.line + 1 >= lines)
                        .then_some(last.y + height)?
                };
                Some(GutterMark {
                    kind: ChangeKind::Removed,
                    top: y,
                    bottom: y,
                })
            }
        })
        .collect()
}

/// どんなマークでもよい（並びの順は問わず、範囲が空・逆さ・テキストの外でもよい）
fn any_change() -> impl Strategy<Value = ChangedLines> {
    prop_oneof![
        (0usize..14, 0usize..14).prop_map(|(start, end)| ChangedLines::Added(start..end)),
        (0usize..14, 0usize..14).prop_map(|(start, end)| ChangedLines::Modified(start..end)),
        (0usize..14).prop_map(|before| ChangedLines::Removed { before }),
    ]
}

proptest! {
    /// 見えている行の外のマークを先に捨てても、ガターのマークは、マークごとに画面の行を全部見たものと同じ（折り返した
    /// 行の途中から描くときも、最後の改行の後ろの空の行を描かないときも）
    #[test]
    fn gutter_marks_are_those_found_by_scanning_every_row(
        lines in proptest::collection::vec("[ab]{0,30}", 1..12),
        trailing in proptest::bool::ANY,
        top in 0usize..12,
        row in 0usize..3,
        visible in 1u16..5,
        wrap in proptest::bool::ANY,
        uncounted in proptest::bool::ANY,
        changes in proptest::collection::vec(any_change(), 0..8),
    ) {
        let mut text = lines.join("\n");
        if trailing {
            text.push('\n');
        }
        let text = StringText::new(text);
        let selections = selections(&[(0, 0)], 0);
        let screen = screen(visible, if wrap { SoftWrap::On } else { SoftWrap::Off });
        let scroll = Scroll {
            top: LineRow {
                line: top.min(text.line_count() - 1),
                row,
            },
            ..Scroll::default()
        };
        let input = ViewInput {
            changes: &changes,
            empty_last_line: if uncounted {
                EmptyLastLine::Uncounted
            } else {
                EmptyLastLine::Counted
            },
            ..input(&text, &selections)
        };
        let mut cache = LayoutCache::default();
        measure_all(&input, scroll, &screen, &mut cache);
        let list = view(&input, scroll, &screen, &cache, 0);
        // `view` と同じ画面の行
        let edge = edge(scroll, &screen, &cache);
        let rows: Vec<Row<'_>> = visible_rows(&text, input.lines(), scroll, &screen, &cache)
            .into_iter()
            .enumerate()
            .map(|(index, at)| Row::new(&text, &cache, at, index, edge, &screen))
            .collect();
        let scanned = ScreenView {
            text: &text,
            rows: &rows,
            screen: &screen,
        };
        prop_assert_eq!(
            list.gutter,
            gutter_scanning_every_row(&scanned, &changes, input.lines())
        );
    }
}
