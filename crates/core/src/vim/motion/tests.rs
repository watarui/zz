use proptest::prelude::*;

use super::*;

#[test]
fn screen_lines_count_from_the_top_and_bottom_of_the_visible_lines() {
    let visible = 10..=19;
    assert_eq!(screen_line(ScreenLine::Top, 1, &visible, 100), 10);
    assert_eq!(screen_line(ScreenLine::Top, 3, &visible, 100), 12);
    assert_eq!(screen_line(ScreenLine::Middle, 1, &visible, 100), 14);
    assert_eq!(screen_line(ScreenLine::Bottom, 3, &visible, 100), 17);
    // 回数が見えている行より多ければ反対の端で止まる
    assert_eq!(screen_line(ScreenLine::Top, 50, &visible, 100), 19);
    assert_eq!(screen_line(ScreenLine::Bottom, 50, &visible, 100), 10);
}

#[test]
fn screen_lines_ignore_lines_past_the_end_of_the_text() {
    assert_eq!(screen_line(ScreenLine::Bottom, 1, &(10..=19), 15), 15);
    assert_eq!(screen_line(ScreenLine::Middle, 1, &(10..=19), 15), 12);
}

#[test]
fn change_lines_stop_at_the_last_change() {
    let changes = [3, 10, 20];
    assert_eq!(change_line(&changes, 0, Direction::Forward, 1), Some(3));
    assert_eq!(change_line(&changes, 0, Direction::Forward, 9), Some(20));
    assert_eq!(change_line(&changes, 12, Direction::Backward, 1), Some(10));
    assert_eq!(change_line(&changes, 20, Direction::Forward, 1), None);
}

proptest! {
    /// `H` `M` `L` の行き先は、見えている行（テキストの中にある分）から出ない
    #[test]
    fn screen_line_stays_within_the_visible_lines(
        start in 0usize..200,
        height in 0usize..100,
        last_line in 0usize..300,
        number in 1usize..150,
    ) {
        let visible = start..=start + height;
        let top = start.min(last_line);
        let bottom = (start + height).min(last_line);
        for screen in [ScreenLine::Top, ScreenLine::Middle, ScreenLine::Bottom] {
            let line = screen_line(screen, number, &visible, last_line);
            prop_assert!((top..=bottom).contains(&line), "{screen:?} → {line}");
        }
    }
}
