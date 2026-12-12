//! 不可視文字: エディタコンポーネントが描かない全角スペース・制御文字の枠と、行末の改行の記号と、スペースとタブの
//! 片方だけを描くときの記号。
//!
//! 枠は、打ち続けている間は調べ直さず、少し待ってから付け直す。
#![expect(
    clippy::single_range_in_vec_init,
    reason = "枠が 1 つだけの期待値をそのまま書く"
)]

use std::ops::Range;
use std::time::Duration;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::config::AppConfig;
use zz_core::layout::LONG_LINE_BYTES;
use zz_core::layout::invisibles::Blank;

use super::super::DocumentView;
use super::super::cursor::shape;
use super::super::invisibles::{BlankCell, blank_cells};
use super::{keys, open};

/// 全角スペース（1..4）と制御文字の BEL（5..6）を含むテキスト
const MIXED: &str = "a\u{3000}b\u{7}c\n";

/// 枠を付け直すのを待つ（打ち続けている間は調べ直さない）
fn wait_for_marks(cx: &mut VisualTestContext) {
    cx.executor().advance_clock(Duration::from_millis(500));
    cx.run_until_parked();
}

/// 枠で囲んでいる範囲
fn framed(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> Vec<Range<usize>> {
    view.read_with(cx, |view, cx| view.invisibles.framed(cx))
}

/// 改行の記号を重ねて描くか
fn draws_newline_marks(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> bool {
    cx.update(|window, cx| {
        let view = view.read(cx);
        view.invisibles
            .render_newline_marks(&view.editor, &view.config.invisibles, window, cx)
            .is_some()
    })
}

/// スペースかタブの片方だけの記号を重ねて描くか
fn draws_blank_marks(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> bool {
    cx.update(|window, cx| {
        let view = view.read(cx);
        view.invisibles
            .render_blank_marks(&view.editor, &view.config.invisibles, None, window, cx)
            .is_some()
    })
}

/// 見えている所の `blank` の、記号を重ねる場所（本文のスペース 1 つの幅は、描くときと同じく字の形から）
fn cells(
    view: &Entity<DocumentView>,
    cx: &mut VisualTestContext,
    blank: Blank,
) -> Option<Vec<BlankCell>> {
    cx.update(|window, cx| {
        let space = shape(window, " ", gpui_kit::Hsla::default(), cx).width;
        blank_cells(view.read(cx).editor.read(cx), &[blank], space, |_| false)
    })
}

/// 見えている所の `blank` の場所が、エディタコンポーネントが `ranges` を配置した場所と同じ
#[track_caller]
fn assert_cells(
    view: &Entity<DocumentView>,
    cx: &mut VisualTestContext,
    blank: Blank,
    ranges: &[Range<usize>],
) {
    let bounds: Option<Vec<_>> = view.read_with(cx, |view, cx| {
        let state = view.editor.read(cx);
        ranges
            .iter()
            .map(|range| state.range_to_bounds(range))
            .collect()
    });
    let cells = cells(view, cx, blank).map(|cells| cells.iter().map(|cell| cell.cell).collect());
    assert!(cells.is_some());
    assert_eq!(cells, bounds);
}

fn set_config(view: &Entity<DocumentView>, cx: &mut VisualTestContext, config: AppConfig) {
    cx.update(|window, cx| {
        view.update(cx, |view, cx| view.set_config(config, window, cx));
    });
    cx.run_until_parked();
}

#[gpui_kit::test]
fn showing_invisibles_frames_full_width_spaces_and_control_characters(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", MIXED, |_| {});
    keys(cx, ":set list<enter>");
    wait_for_marks(cx);
    assert_eq!(framed(&view, cx), [1..4, 5..6]);
}

/// 不可視文字は、開いたときから見せる（見せるかどうかの設定はない。`:set nolist`・メニューでタブごとに隠す）
#[gpui_kit::test]
fn invisibles_are_framed_when_the_file_opens(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", MIXED, |_| {});
    wait_for_marks(cx);
    assert_eq!(framed(&view, cx), [1..4, 5..6]);
    assert!(draws_newline_marks(&view, cx));
}

#[gpui_kit::test]
fn frames_follow_the_text_after_a_short_pause(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "ab\n", |_| {});
    keys(cx, "i\u{3000}<esc>");
    wait_for_marks(cx);
    assert_eq!(framed(&view, cx), [0..3]);
    keys(cx, "x");
    wait_for_marks(cx);
    assert_eq!(framed(&view, cx), [0usize..0; 0]);
}

#[gpui_kit::test]
fn hiding_invisibles_removes_the_frames_at_once(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", MIXED, |_| {});
    wait_for_marks(cx);
    keys(cx, ":set nolist<enter>");
    assert_eq!(framed(&view, cx), [0usize..0; 0]);
    // あとから付け直しが届いても、隠したまま
    wait_for_marks(cx);
    assert_eq!(framed(&view, cx), [0usize..0; 0]);
}

/// 種類ごとの ON / OFF は設定ファイルで決め、読み直すと付け直す
#[gpui_kit::test]
fn the_settings_choose_which_kinds_are_framed(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", MIXED, |config| {
        config.invisibles.full_width_space = false;
    });
    wait_for_marks(cx);
    assert_eq!(framed(&view, cx), [5..6]);
    let mut config = AppConfig::default();
    config.invisibles.control = false;
    set_config(&view, cx, config);
    wait_for_marks(cx);
    assert_eq!(framed(&view, cx), [1..4]);
}

#[gpui_kit::test]
fn newline_marks_are_drawn_only_while_invisibles_are_shown(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "ab\ncd\n", |_| {});
    assert!(draws_newline_marks(&view, cx));
    keys(cx, ":set nolist<enter>");
    assert!(!draws_newline_marks(&view, cx));
    keys(cx, ":set list<enter>");
    assert!(draws_newline_marks(&view, cx));
}

#[gpui_kit::test]
fn newline_marks_can_be_turned_off_in_the_settings(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "ab\ncd\n", |config| {
        config.invisibles.newline = false;
    });
    assert!(!draws_newline_marks(&view, cx));
}

/// スペースとタブは、設定で選んだ種類の記号を重ねて描く（両方でも片方だけでも。エディタコンポーネントには
/// 描かせない）
#[gpui_kit::test]
fn spaces_and_tabs_are_drawn_over_the_editor(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "a b\tc\n", |_| {});
    assert!(draws_blank_marks(&view, cx));
    assert_cells(&view, cx, Blank::Space, &[1..2]);
    assert_cells(&view, cx, Blank::Tab, &[3..4]);
    let only = |space, tab| {
        let mut config = AppConfig::default();
        config.invisibles.space = space;
        config.invisibles.tab = tab;
        config
    };
    set_config(&view, cx, only(false, true));
    assert!(draws_blank_marks(&view, cx));
    assert_cells(&view, cx, Blank::Tab, &[3..4]);
    set_config(&view, cx, only(true, false));
    assert!(draws_blank_marks(&view, cx));
    assert_cells(&view, cx, Blank::Space, &[1..2]);
    // 隠すと描かない
    keys(cx, ":set nolist<enter>");
    assert!(!draws_blank_marks(&view, cx));
    set_config(&view, cx, only(false, false));
    keys(cx, ":set list<enter>");
    assert!(!draws_blank_marks(&view, cx));
}

/// 既定（不可視文字を見せる）で、折り返さない長い 1 行を開いても、記号は見えている所の分だけ（固まらない）。
/// 長さが上限ちょうどの行には描き、上限を 1 バイトでも超える行（長い行）には描かない
#[gpui_kit::test]
fn a_long_unwrapped_line_opens_with_the_invisibles_shown(cx: &mut TestAppContext) {
    let unit = "fox\tbar ";
    let at_limit = unit.repeat(LONG_LINE_BYTES / unit.len());
    assert_eq!(at_limit.len(), LONG_LINE_BYTES);
    for (name, line, drawn) in [
        ("a.txt", at_limit.clone(), true),
        ("b.txt", format!("{at_limit}x"), false),
    ] {
        let (view, cx) = open(cx, name, &format!("{line}\n"), |config| {
            config.editor.soft_wrap = false;
        });
        keys(cx, "$");
        for blank in [Blank::Space, Blank::Tab] {
            let cells = cells(&view, cx, blank).map(|cells| cells.len());
            let expected = if drawn {
                cells.is_some_and(|cells| 0 < cells && cells < 1000)
            } else {
                cells == Some(0)
            };
            assert!(expected, "{name} {blank:?}: {cells:?}");
        }
    }
}

/// 長い行の前後のふつうの行には、スペースとタブの記号を描く（飛ばすのは長い行だけ。長い行にもスペースとタブを
/// 入れておく）
#[gpui_kit::test]
fn the_lines_around_a_long_line_keep_their_invisibles(cx: &mut TestAppContext) {
    let long = "x \t".repeat(LONG_LINE_BYTES / 3 + 1);
    assert!(long.len() > LONG_LINE_BYTES);
    let text = format!("a b\n{long}\nc\td\n");
    let (view, cx) = open(cx, "a.txt", &text, |config| config.editor.soft_wrap = false);
    let tab = 4 + long.len() + 1 + 1;
    assert_cells(&view, cx, Blank::Space, &[1..2]);
    assert_cells(&view, cx, Blank::Tab, &[tab..tab + 1]);
}

/// 折り返した段の末尾に残るスペースにも、その段の中に 1 字分の場所がある（次の段の頭にかからない）
#[gpui_kit::test]
fn a_space_at_the_end_of_a_wrapped_row_has_its_own_cell(cx: &mut TestAppContext) {
    let text = format!("{}\n", "abcd ".repeat(200));
    let (view, cx) = open(cx, "a.txt", &text, |config| {
        config.editor.soft_wrap = true;
        config.invisibles.tab = false;
    });
    let (line_height, rows) = view.read_with(cx, |view, cx| {
        let state = view.editor.read(cx);
        (state.line_height(), state.display_map().wrap_row_count())
    });
    let (cells, line_height) = (
        cells(&view, cx, Blank::Space).unwrap(),
        line_height.unwrap(),
    );
    assert!(rows > 2, "折り返している（{rows} 段）");
    assert_eq!(cells.len(), 200);
    for BlankCell { cell, .. } in cells {
        assert!(cell.size.width > gpui_kit::px(0.), "{cell:?}");
        assert_eq!(cell.size.height, line_height, "{cell:?}");
    }
}

/// 折り返した段の末尾に残るタブ文字にも、その段の中に 1 字分の場所がある（スペースと同じ描き方。次の段の頭に
/// かからない）
#[gpui_kit::test]
fn a_tab_at_the_end_of_a_wrapped_row_has_its_own_cell(cx: &mut TestAppContext) {
    let text = format!("{}\n", "abcd\t".repeat(200));
    let (view, cx) = open(cx, "a.txt", &text, |config| {
        config.editor.soft_wrap = true;
        config.invisibles.space = false;
    });
    let (line_height, rows) = view.read_with(cx, |view, cx| {
        let state = view.editor.read(cx);
        (state.line_height(), state.display_map().wrap_row_count())
    });
    let (cells, line_height) = (cells(&view, cx, Blank::Tab).unwrap(), line_height.unwrap());
    assert!(rows > 2, "折り返している（{rows} 段）");
    assert_eq!(cells.len(), 200);
    for BlankCell { cell, .. } in cells {
        assert!(cell.size.width > gpui_kit::px(0.), "{cell:?}");
        assert_eq!(cell.size.height, line_height, "{cell:?}");
    }
}

/// 横にスクロールして、左の端で一部が行番号の欄の下に隠れたタブの記号は、行番号の上に描かない
#[gpui_kit::test]
fn a_tab_partly_hidden_at_the_left_edge_is_not_drawn_over_the_line_numbers(
    cx: &mut TestAppContext,
) {
    use gpui_kit::{point, px};

    let text = format!("ab\tc{}\n", "d".repeat(400));
    let (view, cx) = open(cx, "a.txt", &text, |config| {
        config.editor.soft_wrap = false;
        config.invisibles.space = false;
    });
    // 本文の左端と、タブの場所（まだ横にスクロールしていない）
    let (left, tab) = view.read_with(cx, |view, cx| {
        let state = view.editor.read(cx);
        (
            state.range_to_bounds(&(0..0)).unwrap().left(),
            state.range_to_bounds(&(2..3)).unwrap(),
        )
    });
    // タブの左の 4 分の 1 が隠れるまで横にスクロールする（半分より多く隠れた文字は描かない）
    let scroll = tab.left() - left + tab.size.width / 4.;
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.editor.update(cx, |state, cx| {
                state.set_scroll_offset(point(-scroll, px(0.)), cx);
            });
        });
        window.render_frame(cx);
    });
    let cells = cells(&view, cx, Blank::Tab).unwrap();
    assert_eq!(cells.len(), 1, "{cells:?}");
    let BlankCell { cell, shown, .. } = cells[0];
    assert!(
        cell.left() < left,
        "タブは本文の左端より左から始まる: {cell:?}"
    );
    // 本文の左端は、横にスクロールしていても枠の左端に行番号の欄の幅を足した所
    assert!(
        left <= shown.left() && shown.left() < left + px(0.5),
        "記号は本文の左端から（{left:?}）: {shown:?}"
    );
    assert_eq!(shown.right(), cell.right());
}

/// 重ねて描くのは見えている所の分だけ（折り返さない長い行でも、描く手間は画面の大きさで決まる）
#[gpui_kit::test]
fn blank_marks_are_only_for_the_visible_part(cx: &mut TestAppContext) {
    let text = format!("{}\n", "a ".repeat(5000));
    let (view, cx) = open(cx, "a.txt", &text, |config| {
        config.editor.soft_wrap = false;
        config.invisibles.tab = false;
    });
    let cells = cells(&view, cx, Blank::Space).map(|cells| cells.len());
    assert!(
        cells.is_some_and(|cells| 0 < cells && cells < 1000),
        "{cells:?}"
    );
}
