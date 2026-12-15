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

fn entry(kind: RulerKind, rows: Range<usize>) -> RulerEntry {
    RulerEntry { kind, rows }
}

fn added(rows: Range<usize>) -> RulerEntry {
    entry(RulerKind::Added, rows)
}

fn found(rows: Range<usize>) -> RulerEntry {
    entry(RulerKind::Match, rows)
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
        entry(RulerKind::Modified, 3..5),
        entry(RulerKind::Removed, 7..7),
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
    let marks = layout(&[entry(RulerKind::Removed, 0..0)], &DENSE);
    assert_eq!(spans(&marks), [(RulerKind::Removed, 0.0, 6.0, vec![0])]);
}

#[test]
fn a_grown_mark_at_the_bottom_stays_inside_the_track() {
    let marks = layout(&[added(127..128)], &DENSE);
    assert_eq!(spans(&marks), [(RulerKind::Added, 122.0, 128.0, vec![0])]);
}

#[test]
fn a_removed_mark_is_drawn_around_the_boundary_above_its_row() {
    let marks = layout(&[entry(RulerKind::Removed, 50..50)], &DENSE);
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
    let marks = layout(&[added(10..20), entry(RulerKind::Modified, 20..30)], &DENSE);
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
            entry(RulerKind::Modified, 12..13),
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
    let marks = layout(&[added(10..20), found(10..20)], &DENSE);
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
        found(60..61),
        added(50..51),
        found(10..11),
        entry(RulerKind::Removed, 20..20),
    ];
    let marks = layout(&entries, &DENSE);
    let order: Vec<Vec<usize>> = marks.iter().map(|mark| mark.entries.clone()).collect();
    assert_eq!(order, [vec![3], vec![1], vec![2], vec![0]]);
}

#[test]
fn changes_are_in_the_left_third_and_matches_in_the_middle_third() {
    let marks = layout(&[added(1..2), found(5..6)], &GEOMETRY);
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
    let marks = layout(&[entry(RulerKind::Added, rows)], &DENSE);
    assert_eq!(spans(&marks), [(RulerKind::Added, 47.0, 53.0, vec![0])]);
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

fn any_kind() -> impl Strategy<Value = RulerKind> {
    prop::sample::select(vec![
        RulerKind::Added,
        RulerKind::Modified,
        RulerKind::Removed,
        RulerKind::Match,
    ])
}

fn any_entries(rows: usize) -> impl Strategy<Value = Vec<RulerEntry>> {
    proptest::collection::vec((any_kind(), 0..rows, 0..6_usize), 0..40).prop_map(|picks| {
        picks
            .into_iter()
            .map(|(kind, start, length)| entry(kind, start..start + length))
            .collect()
    })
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

    /// つまみは溝の中にある
    #[test]
    fn the_thumb_is_inside_the_track(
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
