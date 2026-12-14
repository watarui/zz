use proptest::prelude::*;

use super::*;

/// 溝: 左 300・上 50・幅 15・高さ 128。上の余白 16・行の高さ 32・中身の高さ 256（行 `r` の高さは `58 + 16r`。
/// 行 8 からあとは溝の下端 178）。どの値も 2 進数でちょうど表せる
const GEOMETRY: RulerGeometry = RulerGeometry {
    left: 300.0,
    top: 50.0,
    width: 15.0,
    height: 128.0,
    padding_top: 16.0,
    line_height: 32.0,
    content_height: 256.0,
};

/// 1 行がちょうど 1 px になる溝（上 0・高さ 128・余白 0・中身 128 行。行 `r` の高さは `r`）。マークは最低の高さまで伸びる
const DENSE: RulerGeometry = RulerGeometry {
    left: 0.0,
    top: 0.0,
    width: 15.0,
    height: 128.0,
    padding_top: 0.0,
    line_height: 1.0,
    content_height: 128.0,
};

fn entry(kind: RulerKind, rows: Range<usize>, goal: usize) -> RulerEntry {
    RulerEntry { kind, rows, goal }
}

fn added(rows: Range<usize>) -> RulerEntry {
    entry(RulerKind::Added, rows.clone(), rows.start)
}

fn found(rows: Range<usize>, index: usize) -> RulerEntry {
    entry(RulerKind::Match, rows, index)
}

/// マークの (種類, 上端, 下端, 中のマークの元)
fn spans(marks: &[RulerMark]) -> Vec<(RulerKind, f64, f64, Vec<usize>)> {
    marks
        .iter()
        .map(|mark| (mark.kind, mark.top, mark.bottom, mark.entries.clone()))
        .collect()
}

// 行から高さへ

/// 上流の overview ruler と同じ式: 溝の上端 + 溝の高さ × clamp((上の余白 + 行の高さ × 行) ÷ 中身の高さ, 0, 1)
#[test]
fn rows_map_to_heights_like_the_editor_component() {
    let entries = [
        added(0..1),
        entry(RulerKind::Modified, 3..5, 3),
        entry(RulerKind::Removed, 7..7, 7),
    ];
    let marks = layout(&entries, &GEOMETRY);
    assert_eq!(
        spans(&marks),
        [
            (RulerKind::Added, 58.0, 74.0, vec![0]),
            (RulerKind::Modified, 106.0, 138.0, vec![1]),
            // 境目は高さ 0 なので、真ん中（170）を保って 6 px に伸ばす
            (RulerKind::Removed, 167.0, 173.0, vec![2]),
        ]
    );
}

#[test]
fn rows_past_the_content_stay_at_the_bottom_of_the_track() {
    let marks = layout(&[added(12..14)], &GEOMETRY);
    // どちらの端も溝の下端（178）に写るので、溝の中に収めて 172..178
    assert_eq!(spans(&marks), [(RulerKind::Added, 172.0, 178.0, vec![0])]);
}

// 最低の高さと溝の端

#[test]
fn a_short_mark_grows_to_the_minimum_height_around_its_centre() {
    let marks = layout(&[added(40..42)], &DENSE);
    assert_eq!(spans(&marks), [(RulerKind::Added, 38.0, 44.0, vec![0])]);
}

#[test]
fn a_grown_mark_at_the_top_stays_inside_the_track() {
    let marks = layout(&[entry(RulerKind::Removed, 0..0, 0)], &DENSE);
    assert_eq!(spans(&marks), [(RulerKind::Removed, 0.0, 6.0, vec![0])]);
}

#[test]
fn a_grown_mark_at_the_bottom_stays_inside_the_track() {
    let marks = layout(&[added(127..128)], &DENSE);
    assert_eq!(spans(&marks), [(RulerKind::Added, 122.0, 128.0, vec![0])]);
}

#[test]
fn a_removed_mark_is_drawn_around_the_boundary_above_its_row() {
    let marks = layout(&[entry(RulerKind::Removed, 50..50, 50)], &DENSE);
    assert_eq!(spans(&marks), [(RulerKind::Removed, 47.0, 53.0, vec![0])]);
}

// まとめる規則

#[test]
fn marks_of_the_same_kind_within_one_pixel_are_merged() {
    // 10..16 と、下端からちょうど 1 px の 17..23
    let marks = layout(&[added(12..14), added(19..21)], &DENSE);
    assert_eq!(spans(&marks), [(RulerKind::Added, 10.0, 23.0, vec![0, 1])]);
}

#[test]
fn marks_of_the_same_kind_more_than_one_pixel_apart_are_not_merged() {
    // 10..16 と、下端から 2 px の 18..24
    let marks = layout(&[added(12..14), added(20..22)], &DENSE);
    assert_eq!(
        spans(&marks),
        [
            (RulerKind::Added, 10.0, 16.0, vec![0]),
            (RulerKind::Added, 18.0, 24.0, vec![1]),
        ]
    );
}

#[test]
fn touching_marks_of_different_kinds_are_not_merged() {
    let marks = layout(
        &[added(10..20), entry(RulerKind::Modified, 20..30, 20)],
        &DENSE,
    );
    assert_eq!(
        spans(&marks),
        [
            (RulerKind::Added, 10.0, 20.0, vec![0]),
            (RulerKind::Modified, 20.0, 30.0, vec![1]),
        ]
    );
}

/// まとめるのは、すぐ前のマークと同じ種類のときだけ（上流と同じ）。間に別の種類があれば、同じ種類でもまとめず、
/// あとの行のマークが上に重なる
#[test]
fn a_mark_of_another_kind_in_between_keeps_marks_apart() {
    let marks = layout(
        &[
            added(10..11),
            entry(RulerKind::Modified, 12..13, 12),
            added(14..15),
        ],
        &DENSE,
    );
    assert_eq!(
        spans(&marks),
        [
            (RulerKind::Added, 7.5, 13.5, vec![0]),
            (RulerKind::Modified, 9.5, 15.5, vec![1]),
            (RulerKind::Added, 11.5, 17.5, vec![2]),
        ]
    );
}

#[test]
fn a_merged_mark_ends_at_the_lowest_bottom() {
    let marks = layout(&[added(10..40), added(12..14)], &DENSE);
    assert_eq!(spans(&marks), [(RulerKind::Added, 10.0, 40.0, vec![0, 1])]);
}

#[test]
fn matches_are_not_merged_with_changes() {
    let marks = layout(&[added(10..20), found(10..20, 0)], &DENSE);
    assert_eq!(
        spans(&marks),
        [
            (RulerKind::Added, 10.0, 20.0, vec![0]),
            (RulerKind::Match, 10.0, 20.0, vec![1]),
        ]
    );
}

// 並べ方とレーン

#[test]
fn marks_are_sorted_by_lane_then_by_first_row() {
    let entries = [
        found(60..61, 1),
        added(50..51),
        found(10..11, 0),
        entry(RulerKind::Removed, 20..20, 20),
    ];
    let marks = layout(&entries, &DENSE);
    let order: Vec<Vec<usize>> = marks.iter().map(|mark| mark.entries.clone()).collect();
    assert_eq!(order, [vec![3], vec![1], vec![2], vec![0]]);
}

#[test]
fn changes_are_in_the_left_third_and_matches_in_the_middle_third() {
    let marks = layout(&[added(1..2), found(5..6, 0)], &GEOMETRY);
    let lanes: Vec<(f64, f64)> = marks.iter().map(|mark| (mark.left, mark.width)).collect();
    assert_eq!(lanes, [(300.0, 5.0), (305.0, 5.0)]);
}

#[test]
fn nothing_is_drawn_without_a_positive_content_height() {
    let empty = RulerGeometry {
        content_height: 0.0,
        ..GEOMETRY
    };
    assert_eq!(layout(&[added(0..1)], &empty), []);
}

#[test]
fn nothing_is_drawn_when_a_length_is_not_a_number() {
    let broken = RulerGeometry {
        line_height: f64::NAN,
        ..GEOMETRY
    };
    assert_eq!(layout(&[added(0..1)], &broken), []);
}

#[test]
fn a_reversed_range_is_drawn_as_a_boundary() {
    // 壊れた範囲を渡しても答えを返す
    let rows = Range { start: 50, end: 40 };
    let marks = layout(&[entry(RulerKind::Added, rows, 50)], &DENSE);
    assert_eq!(spans(&marks), [(RulerKind::Added, 47.0, 53.0, vec![0])]);
}

// 押した所

/// 変更箇所のマークの真ん中（溝の左の 3 分の 1）を押す
fn press_change(entries: &[RulerEntry], geometry: &RulerGeometry, y: f64) -> Option<RulerTarget> {
    let marks = layout(entries, geometry);
    press(&marks, entries, geometry, geometry.left + 2.0, y, None)
}

#[test]
fn pressing_a_merged_mark_picks_the_entry_nearest_to_the_pressed_row() {
    // 10..16 と 17..23 をまとめた 1 つのマーク
    let entries = [added(12..14), added(19..21)];
    assert_eq!(
        press_change(&entries, &DENSE, 11.0),
        Some(RulerTarget::Change { row: 12 })
    );
    assert_eq!(
        press_change(&entries, &DENSE, 22.5),
        Some(RulerTarget::Change { row: 19 })
    );
}

#[test]
fn pressing_inside_the_rows_of_an_entry_picks_that_entry() {
    let entries = [added(10..40), added(20..22)];
    assert_eq!(
        press_change(&entries, &DENSE, 21.0),
        Some(RulerTarget::Change { row: 10 }),
        "どちらも差は 0 なので前の行"
    );
    assert_eq!(
        press_change(&entries, &DENSE, 39.0),
        Some(RulerTarget::Change { row: 10 })
    );
}

#[test]
fn an_even_distance_picks_the_earlier_row() {
    // 行 14 と行 16 から等しく 1 行離れた所（高さ 15.0 は行 15.0）
    let entries = [added(13..14), added(16..17)];
    assert_eq!(
        press_change(&entries, &DENSE, 15.0),
        Some(RulerTarget::Change { row: 13 })
    );
}

#[test]
fn the_entry_goal_is_the_target_row_not_the_display_row() {
    // 折り返しで表示上の行と行き先の行は違う
    let entries = [entry(RulerKind::Modified, 40..44, 31)];
    assert_eq!(
        press_change(&entries, &DENSE, 42.0),
        Some(RulerTarget::Change { row: 31 })
    );
}

#[test]
fn pressing_a_match_selects_its_index() {
    let entries = [found(40..41, 7)];
    let marks = layout(&entries, &DENSE);
    assert_eq!(
        press(&marks, &entries, &DENSE, 7.0, 40.0, None),
        Some(RulerTarget::Match { index: 7 })
    );
}

#[test]
fn pressing_where_there_is_no_mark_passes_through() {
    let entries = [added(40..41)];
    assert_eq!(press_change(&entries, &DENSE, 60.0), None);
}

#[test]
fn pressing_on_the_thumb_passes_through() {
    let entries = [added(40..41)];
    let marks = layout(&entries, &DENSE);
    assert_eq!(
        press(&marks, &entries, &DENSE, 2.0, 40.0, Some(30.0..50.0)),
        None
    );
}

#[test]
fn the_thumb_is_widened_by_the_slack_above_and_below() {
    // マークは 20..30 と 50..60、つまみは 30..50。上は 26.0 から、下は 54.0 の手前まで、つまみとして通す
    let entries = [added(20..30), added(50..60)];
    let marks = layout(&entries, &DENSE);
    let at = |y: f64| press(&marks, &entries, &DENSE, 2.0, y, Some(30.0..50.0));
    assert_eq!(at(25.9), Some(RulerTarget::Change { row: 20 }));
    assert_eq!(at(26.0), None);
    assert_eq!(at(53.9), None);
    assert_eq!(at(54.0), Some(RulerTarget::Change { row: 50 }));
}

#[test]
fn with_marks_in_both_lanes_the_horizontal_position_chooses() {
    let entries = [added(40..41), found(40..41, 3)];
    let marks = layout(&entries, &DENSE);
    let at = |x: f64| press(&marks, &entries, &DENSE, x, 40.0, None);
    assert_eq!(at(0.0), Some(RulerTarget::Change { row: 40 }));
    assert_eq!(at(4.9), Some(RulerTarget::Change { row: 40 }));
    assert_eq!(at(5.0), Some(RulerTarget::Match { index: 3 }));
    assert_eq!(
        at(14.9),
        Some(RulerTarget::Match { index: 3 }),
        "右の 3 分の 1 は一致"
    );
}

#[test]
fn with_a_mark_in_one_lane_any_horizontal_position_picks_it() {
    let changes = [added(40..41)];
    let marks = layout(&changes, &DENSE);
    assert_eq!(
        press(&marks, &changes, &DENSE, 12.0, 40.0, None),
        Some(RulerTarget::Change { row: 40 })
    );
    let matches = [found(40..41, 0)];
    let marks = layout(&matches, &DENSE);
    assert_eq!(
        press(&marks, &matches, &DENSE, 1.0, 40.0, None),
        Some(RulerTarget::Match { index: 0 })
    );
}

#[test]
fn pressing_outside_the_track_passes_through() {
    let entries = [added(0..128)];
    let marks = layout(&entries, &DENSE);
    let at = |x: f64, y: f64| press(&marks, &entries, &DENSE, x, y, None);
    assert_eq!(at(-0.1, 50.0), None, "左");
    assert_eq!(at(15.0, 50.0), None, "右");
    assert_eq!(at(5.0, -0.1), None, "上");
    assert_eq!(at(5.0, 128.0), None, "下");
    assert_eq!(at(5.0, 50.0), Some(RulerTarget::Change { row: 0 }));
}

/// 重なったマークは、上に描いたもの（あとの行のマーク）が当たる
#[test]
fn overlapping_marks_hit_the_one_drawn_on_top() {
    // 7.5..13.5（足した）・9.5..15.5（変えた）・11.5..17.5（足した）
    let entries = [
        added(10..11),
        entry(RulerKind::Modified, 12..13, 12),
        added(14..15),
    ];
    assert_eq!(
        press_change(&entries, &DENSE, 8.0),
        Some(RulerTarget::Change { row: 10 })
    );
    assert_eq!(
        press_change(&entries, &DENSE, 10.0),
        Some(RulerTarget::Change { row: 12 })
    );
    assert_eq!(
        press_change(&entries, &DENSE, 12.0),
        Some(RulerTarget::Change { row: 14 })
    );
}

// つまみの範囲

#[test]
fn the_thumb_follows_the_scroll_position() {
    let geometry = RulerGeometry {
        top: 50.0,
        height: 100.0,
        content_height: 400.0,
        ..GEOMETRY
    };
    // 長さは 100 × 100 ÷ 400 = 25 を 48 に伸ばし、端の空き 4 を除いて 40。動く幅は 100 − 48 = 52
    assert_eq!(thumb_span(&geometry, 0.0), Some(54.0..94.0));
    assert_eq!(thumb_span(&geometry, -150.0), Some(80.0..120.0));
    assert_eq!(thumb_span(&geometry, -300.0), Some(106.0..146.0));
    assert_eq!(
        thumb_span(&geometry, -999.0),
        Some(106.0..146.0),
        "端で止まる"
    );
}

#[test]
fn a_long_thumb_is_the_share_of_the_view() {
    let geometry = RulerGeometry {
        top: 0.0,
        height: 300.0,
        content_height: 500.0,
        ..GEOMETRY
    };
    // 300 × 300 ÷ 500 = 180
    assert_eq!(thumb_span(&geometry, 0.0), Some(4.0..176.0));
}

#[test]
fn there_is_no_thumb_when_the_content_fits() {
    let geometry = RulerGeometry {
        height: 200.0,
        content_height: 200.0,
        ..GEOMETRY
    };
    assert_eq!(thumb_span(&geometry, 0.0), None);
}

#[test]
fn there_is_no_thumb_when_a_length_is_not_a_number() {
    assert_eq!(thumb_span(&GEOMETRY, f64::NAN), None);
}

// 性質

// まとめた一致の中の元

/// まとめたマークの中に入るのは、頭がマークの範囲の中にある元
#[test]
fn members_are_the_items_starting_inside_each_group() {
    let items = [0..2, 3..5, 9..10, 12..14, 20..22];
    assert_eq!(members(&[0..5, 9..14, 20..22], &items), [0..2, 2..4, 4..5]);
}

/// どの元も入らないまとめたマークは、空の範囲（前の元の後ろ）になる
#[test]
fn a_group_without_items_has_no_members() {
    assert_eq!(
        members(&[0..2, 5..6, 8..9], &[0..2, 8..9]),
        [0..1, 1..1, 1..2]
    );
}

/// 表示上の行の範囲を、番号から求める（[`nearest`] のテスト用。呼んだ番号も記録する）
fn rows_from<'a>(
    rows: &'a [Range<usize>],
    asked: &'a std::cell::RefCell<Vec<usize>>,
) -> impl FnMut(usize) -> Range<usize> + 'a {
    move |index| {
        asked.borrow_mut().push(index);
        rows[index].clone()
    }
}

/// 押した行を範囲に含む元を選ぶ
#[test]
fn nearest_picks_the_item_whose_rows_contain_the_row() {
    let rows = [0..1, 4..6, 9..10];
    let asked = std::cell::RefCell::default();
    assert_eq!(nearest(0..3, 5.5, rows_from(&rows, &asked)), Some(1));
}

/// 範囲の外なら、差のいちばん小さい元を選ぶ
#[test]
fn nearest_picks_the_closest_item_between_two() {
    let rows = [0..1, 4..6, 9..10];
    let asked = std::cell::RefCell::default();
    assert_eq!(nearest(0..3, 8.0, rows_from(&rows, &asked)), Some(2));
    assert_eq!(nearest(0..3, 6.5, rows_from(&rows, &asked)), Some(1));
}

/// 差が同じなら前の元を選ぶ（同じ行の一致が並ぶときは、その行のいちばん前の一致）
#[test]
fn an_even_distance_picks_the_earlier_item() {
    let rows = [0..1, 2..3, 2..3, 2..3, 6..7];
    let asked = std::cell::RefCell::default();
    assert_eq!(nearest(0..5, 4.5, rows_from(&rows, &asked)), Some(1));
}

/// 候補の外の元は選ばない（まとめたマークの中だけから選ぶ）
#[test]
fn nearest_keeps_to_the_candidates() {
    let rows = [0..1, 4..5, 9..10, 20..21];
    let asked = std::cell::RefCell::default();
    assert_eq!(nearest(1..3, 0.0, rows_from(&rows, &asked)), Some(1));
    assert_eq!(nearest(1..3, 30.0, rows_from(&rows, &asked)), Some(2));
    assert!(asked.borrow().iter().all(|index| (1..3).contains(index)));
}

/// 候補がなければ選ばない
#[test]
fn nearest_of_no_candidates_is_none() {
    let asked = std::cell::RefCell::default();
    assert_eq!(nearest(2..2, 1.0, rows_from(&[0..1, 1..2], &asked)), None);
}

/// 行に直す回数は、候補の数の対数ほど（2 万個の一致でも数十回）
#[test]
fn nearest_asks_for_few_rows() {
    let rows: Vec<Range<usize>> = (0..20_000).map(|row| row..row + 1).collect();
    let asked = std::cell::RefCell::default();
    assert_eq!(
        nearest(0..20_000, 12_345.5, rows_from(&rows, &asked)),
        Some(12_345)
    );
    assert!(asked.borrow().len() <= 64, "{}", asked.borrow().len());
}

fn any_kind() -> impl Strategy<Value = RulerKind> {
    prop::sample::select(vec![
        RulerKind::Added,
        RulerKind::Modified,
        RulerKind::Removed,
        RulerKind::Match,
    ])
}

fn any_entries(rows: usize) -> impl Strategy<Value = Vec<RulerEntry>> {
    proptest::collection::vec((any_kind(), 0..rows, 0..6_usize, 0..50_usize), 0..40).prop_map(
        |picks| {
            picks
                .into_iter()
                .map(|(kind, start, length, goal)| entry(kind, start..start + length, goal))
                .collect()
        },
    )
}

fn any_geometry() -> impl Strategy<Value = RulerGeometry> {
    (
        0.0..100.0_f64,
        6.0..30.0_f64,
        20.0..800.0_f64,
        0.0..20.0_f64,
        1.0..30.0_f64,
        1..400_usize,
    )
        .prop_map(|(top, width, height, padding_top, line_height, lines)| {
            #[expect(clippy::cast_precision_loss, reason = "行の数は小さい")]
            let content_height = padding_top * 2.0 + line_height * lines as f64;
            RulerGeometry {
                left: 10.0,
                top,
                width,
                height,
                padding_top,
                line_height,
                content_height,
            }
        })
}

/// 番号の順に始まりも終わりも減らない、表示上の行の範囲の並び（昇順で重ならない一致を行に直したもの）
fn any_sorted_rows() -> impl Strategy<Value = Vec<Range<usize>>> {
    prop::collection::vec((0..4_usize, 0..3_usize), 0..60).prop_map(|steps| {
        let (mut start, mut end) = (0, 0);
        steps
            .into_iter()
            .map(|(step, length)| {
                start += step;
                end = (start + length).max(end);
                start..end
            })
            .collect()
    })
}

proptest! {
    /// どのマークの元も、描いたマークのちょうど 1 つに入る
    #[test]
    fn every_entry_is_in_exactly_one_mark(entries in any_entries(400), geometry in any_geometry()) {
        let marks = layout(&entries, &geometry);
        let mut seen: Vec<usize> = marks.iter().flat_map(|mark| mark.entries.clone()).collect();
        seen.sort_unstable();
        prop_assert_eq!(seen, (0..entries.len()).collect::<Vec<_>>());
        for mark in &marks {
            for &index in &mark.entries {
                prop_assert_eq!(entries[index].kind, mark.kind);
            }
        }
    }

    /// すぐ前のマークと同じ種類のマークは、その下端から 1 px より離れている（近ければまとめている）
    #[test]
    fn consecutive_marks_of_one_kind_are_apart(entries in any_entries(400), geometry in any_geometry()) {
        let marks = layout(&entries, &geometry);
        for pair in marks.windows(2) {
            if pair[0].kind == pair[1].kind {
                prop_assert!(pair[1].top > pair[0].bottom + MERGE_GAP, "{:?}", pair);
            }
        }
    }

    /// マークは最低の高さ以上で、溝の中に収まる
    #[test]
    fn marks_are_tall_enough_and_inside_the_track(entries in any_entries(400), geometry in any_geometry()) {
        for mark in layout(&entries, &geometry) {
            prop_assert!(mark.bottom - mark.top >= MIN_MARK_HEIGHT - 1e-9);
            prop_assert!(mark.top >= geometry.top);
            prop_assert!(mark.bottom <= geometry.top + geometry.height + 1e-9);
            prop_assert!(mark.left >= geometry.left);
            prop_assert!(mark.left + mark.width <= geometry.left + geometry.width + 1e-9);
        }
    }

    /// 描いたマークの真ん中を（つまみなしで）押すと、その高さで上に描かれているマーク（そのマークか、あとの行の
    /// マーク）の中の、押した行にいちばん近いマークの元に当たる
    #[test]
    fn pressing_the_middle_of_a_mark_hits_an_entry_drawn_there(
        entries in any_entries(400),
        geometry in any_geometry(),
    ) {
        let marks = layout(&entries, &geometry);
        for mark in &marks {
            let y = f64::midpoint(mark.top, mark.bottom);
            let x = mark.left + mark.width / 2.0;
            let shown = marks
                .iter()
                .rev()
                .find(|other| other.kind.lane() == mark.kind.lane() && other.covers(y))
                .unwrap();
            let row = geometry.row_at(y);
            let nearest = |hit: &dyn Fn(&RulerEntry) -> bool| {
                shown
                    .entries
                    .iter()
                    .map(|&index| &entries[index])
                    .filter(|entry| hit(entry))
                    .map(|entry| distance(entry, row))
                    .fold(f64::INFINITY, f64::min)
            };
            let target = press(&marks, &entries, &geometry, x, y, None);
            let chosen = nearest(&|entry| Some(entry.target()) == target);
            prop_assert!(chosen.is_finite(), "{:?} {:?}", target, shown);
            prop_assert!(chosen <= nearest(&|_| true));
        }
    }

    /// つまみは溝の中にあり、つまみの範囲を押すとマークがあっても通す
    #[test]
    fn the_thumb_is_inside_the_track_and_passes_presses(
        entries in any_entries(400),
        geometry in any_geometry(),
        scrolled in 0.0..=1.0_f64,
    ) {
        let scroll_y = -(geometry.content_height - geometry.height).max(0.0) * scrolled;
        let Some(thumb) = thumb_span(&geometry, scroll_y) else {
            prop_assert!(geometry.content_height <= geometry.height);
            return Ok(());
        };
        prop_assert!(thumb.start >= geometry.top);
        prop_assert!(thumb.end <= geometry.top + geometry.height + 1e-9);
        let marks = layout(&entries, &geometry);
        let y = f64::midpoint(thumb.start, thumb.end);
        for x in [geometry.left + 1.0, geometry.left + geometry.width / 2.0] {
            prop_assert_eq!(press(&marks, &entries, &geometry, x, y, Some(thumb.clone())), None);
        }
    }

    /// 二分探索で選んだ元は、候補を全部比べて選んだもの（差がいちばん小さく、同じなら前のもの）と同じ
    #[test]
    fn nearest_matches_a_full_scan(rows in any_sorted_rows(), row in -2.0..200.0_f64) {
        let asked = std::cell::RefCell::default();
        let expected = (0..rows.len()).min_by(|&a, &b| {
            row_distance(&rows[a], row)
                .total_cmp(&row_distance(&rows[b], row))
                .then(a.cmp(&b))
        });
        prop_assert_eq!(nearest(0..rows.len(), row, rows_from(&rows, &asked)), expected);
    }
}

/// 本文の画面のルーラー（`layout::view`）のマークの最低の高さは、ここと同じ
#[test]
fn the_text_pane_ruler_uses_the_same_minimum_height() {
    assert_eq!(
        f64::from(crate::layout::view::RULER_MIN_MARK_HEIGHT),
        MIN_MARK_HEIGHT
    );
}
