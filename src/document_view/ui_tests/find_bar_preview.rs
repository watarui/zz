//! 検索バーの一括置換のプレビュー: 置換欄の Cmd-Enter（Linux は Ctrl-Enter）か `Preview` のボタンで、すべて置換した
//! 結果との差分をバーのすぐ下に出す・高さ（280 px まで、少なければ縮む）・Enter か `Apply` で当てる（`u` 1 回で戻る）・
//! Esc 2 回・打つと作り直す（一致がなくなれば 0 件）・一致がなければ出さない・読み取り専用（断ってプレビューは残す）・
//! 表表示・押してもフォーカスを取らない。

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::component::input::InputEvent;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Bounds, Entity, Pixels, ScrollDelta, TestAppContext, VisualTestContext, point, px};
use zz_core::app::find::BarState;

use super::super::DocumentView;
use super::super::find_bar::{PATTERN_ID, REPLACEMENT_ID};
use super::find_bar::{fields, find_and_replace, state};
use super::{TABLE, act, keys, message, open, press, primary, selected, table, text};
use crate::diff_preview::{ID, LINE_ID, MAX_HEIGHT};
use crate::test_support::{click, render};

/// 置換欄の Cmd-Enter（Linux は Ctrl-Enter）
fn preview_key(cx: &mut VisualTestContext) {
    press(cx, &primary("enter"));
}

/// プレビューに見せている行（記号と本文。出していなければ `None`）
fn preview_lines(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> Option<Vec<String>> {
    view.read_with(cx, |view, cx| {
        view.find.preview().map(|preview| preview.read(cx).lines())
    })
}

/// プレビューの上の行の数（置き換える数・増える行・減る行。出していなければ `None`）
fn preview_counts(
    view: &Entity<DocumentView>,
    cx: &mut VisualTestContext,
) -> Option<(usize, usize, usize)> {
    view.read_with(cx, |view, cx| {
        view.find
            .preview()
            .and_then(|preview| preview.read(cx).counts())
    })
}

/// 描いたプレビュー: 枠と、描いた行の（何行目か, 枠）
struct Drawn {
    preview: Bounds<Pixels>,
    rows: Vec<(usize, Bounds<Pixels>)>,
}

/// 描いてから、プレビューの枠と描いた行。プレビューを出していなければ `None`
fn drawn(cx: &mut VisualTestContext) -> Option<Drawn> {
    render(cx);
    cx.update(|window, _| {
        let preview = window.try_find(ID)?.bounds();
        let rows = (0..1000)
            .filter_map(|index| {
                window
                    .try_find((LINE_ID, index))
                    .map(|row| (index, row.bounds()))
            })
            .collect();
        Some(Drawn { preview, rows })
    })
}

/// 何行も変わるテキスト（`cat` の行が `count` 行）
fn many_cats(count: usize) -> String {
    "cat\n".repeat(count)
}

// MARK: 出す

/// 置換欄の Cmd-Enter（Linux は Ctrl-Enter）は、入力欄から `secondary` の Enter として届き、置き換えずにプレビューを
/// 出す（上の行に置き換える数と増減、行は変わる行）。続く Enter は `secondary` でない Enter で、すべて置換する
#[gpui_kit::test]
fn cmd_enter_in_the_replacement_field_shows_the_preview(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "cat cat\n", |_| {});
    find_and_replace(cx, "cat", "dog");
    // 入力欄が知らせた Enter（secondary, shift）
    let enters = Rc::new(RefCell::new(Vec::new()));
    cx.update(|_, cx| {
        let input = view.read(cx).find.replacement_input().clone();
        let enters = enters.clone();
        cx.subscribe(&input, move |_, event: &InputEvent, _| {
            if let InputEvent::PressEnter { secondary, shift } = event {
                enters.borrow_mut().push((*secondary, *shift));
            }
        })
        .detach();
    });
    preview_key(cx);
    assert_eq!(*enters.borrow(), [(true, false)]);
    assert_eq!(text(&view, cx), "cat cat\n", "見せるだけ");
    assert_eq!(state(&view, cx), BarState::Previewing);
    assert_eq!(preview_counts(&view, cx), Some((2, 1, 1)));
    assert_eq!(
        preview_lines(&view, cx),
        Some(vec!["-cat cat".into(), "+dog dog".into()])
    );
    keys(cx, "<enter>");
    assert_eq!(*enters.borrow(), [(true, false), (false, false)]);
    assert_eq!(text(&view, cx), "dog dog\n");
}

/// `Preview` のボタンでも出す。プレビュー中でなければ `Apply` のボタンは押せない
#[gpui_kit::test]
fn the_preview_button_shows_the_preview(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "cat\n", |_| {});
    find_and_replace(cx, "cat", "dog");
    render(cx);
    let apply_disabled = |cx: &mut VisualTestContext| {
        cx.update(|window, _| window.find("apply").disabled() == Some(true))
    };
    assert!(apply_disabled(cx), "プレビュー中でない");
    click(cx, "preview");
    assert_eq!(state(&view, cx), BarState::Previewing);
    assert_eq!(
        preview_lines(&view, cx),
        Some(vec!["-cat".into(), "+dog".into()])
    );
    render(cx);
    assert!(!apply_disabled(cx), "プレビュー中");
}

/// プレビューはバーのすぐ下に、変わる行とその前後（3 行）を描く。離れた所は省略の行にまとめる
#[gpui_kit::test]
fn the_preview_draws_the_changed_lines_and_their_context(cx: &mut TestAppContext) {
    let text_before = "cat\n1\n2\n3\n4\n5\n6\n7\n8\ncat\n";
    let (view, cx) = open(cx, "a.txt", text_before, |_| {});
    find_and_replace(cx, "cat", "dog");
    preview_key(cx);
    let expected: Vec<String> = [
        "-cat", "+dog", " 1", " 2", " 3", "⋯", " 6", " 7", " 8", "-cat", "+dog",
    ]
    .map(String::from)
    .to_vec();
    assert_eq!(preview_lines(&view, cx), Some(expected.clone()));
    let Drawn { preview, rows } = drawn(cx).expect("プレビューを描く");
    let replacement = cx.update(|window, _| window.find(REPLACEMENT_ID).bounds());
    assert!(
        preview.top() >= replacement.bottom(),
        "バーの下: {preview:?} / {replacement:?}"
    );
    assert_eq!(
        rows.iter().map(|(index, _)| *index).collect::<Vec<_>>(),
        (0..expected.len()).collect::<Vec<_>>(),
        "行をすべて描く"
    );
}

/// 比べる元は、今の版の全文の写し（タブの画面が貸すものと同じ `Arc`）をそのまま使う（写し直さない）
#[gpui_kit::test]
fn the_preview_compares_against_the_shared_copy_of_the_text(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "cat\n", |_| {});
    find_and_replace(cx, "cat", "dog");
    preview_key(cx);
    let shared = view.read_with(cx, |view, cx| {
        let preview = view.find.preview().expect("プレビューを出している");
        let before = preview.read(cx).before().expect("比べ終えた");
        Arc::ptr_eq(&before, &view.text(cx))
    });
    assert!(shared, "版の写しを写し直した");
}

/// 一致がなければプレビューを出さず、「見つからない」と知らせるだけ
#[gpui_kit::test]
fn no_matches_shows_no_preview_but_the_notice(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "cat\n", |_| {});
    find_and_replace(cx, "cow", "dog");
    preview_key(cx);
    assert_eq!(state(&view, cx), BarState::Open);
    assert_eq!(preview_lines(&view, cx), None);
    assert!(drawn(cx).is_none());
    assert_eq!(message(&view, cx), ("Not found".to_string(), true));
}

// MARK: 高さ

/// 変わる行が少なければ、その分の高さに縮む（上の行と、描いた行と、下の線だけ）
#[gpui_kit::test]
fn the_preview_shrinks_to_a_few_lines(cx: &mut TestAppContext) {
    let (_view, cx) = open(cx, "a.txt", "cat\n", |_| {});
    find_and_replace(cx, "cat", "dog");
    preview_key(cx);
    let Drawn { preview, rows } = drawn(cx).expect("プレビューを描く");
    assert_eq!(rows.len(), 2);
    let (_, last) = rows[1];
    assert_eq!(preview.bottom() - last.bottom(), px(1.), "下の線だけ");
    assert!(
        preview.size.height < MAX_HEIGHT / 2.,
        "縮む: {:?}",
        preview.size.height
    );
}

/// 変わる行が多ければ、高さは 280 px まで。行は途中で切れず、残りはホイールでスクロールして見る
/// （スクロールしても、フォーカスは置換欄のまま）
#[gpui_kit::test]
fn the_preview_is_at_most_280_px_and_scrolls(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", &many_cats(100), |_| {});
    find_and_replace(cx, "cat", "dog");
    preview_key(cx);
    let Drawn { preview, rows } = drawn(cx).expect("プレビューを描く");
    assert!(preview.size.height <= MAX_HEIGHT, "{preview:?}");
    let row_height = rows[0].1.size.height;
    assert!(
        preview.size.height + row_height > MAX_HEIGHT,
        "収まるだけ高くする: {preview:?}"
    );
    assert!(rows.len() < 200, "見えている行だけ描く: {}", rows.len());
    for (index, row) in &rows {
        assert!(
            row.top() >= preview.top() && row.bottom() < preview.bottom(),
            "{index} 行目が切れない: {row:?} / {preview:?}"
        );
    }
    cx.update(|window, cx| {
        window.scroll(ID, ScrollDelta::Pixels(point(px(0.), px(-200.))), cx);
    });
    let scrolled = drawn(cx).expect("プレビューを描く").rows;
    assert!(
        scrolled.first().is_some_and(|(index, _)| *index > 0),
        "下へスクロールした: {:?}",
        scrolled.first()
    );
    assert_eq!(fields(&view, cx).0, Some("replacement"));
}

// MARK: 当てる・閉じる

/// プレビュー中の Enter はすべて置換して、プレビューを閉じる（バーは開いたまま）。`u` 1 回で戻る
#[gpui_kit::test]
fn enter_applies_the_preview_and_one_undo_brings_it_back(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "cat x cat x cat\n", |_| {});
    find_and_replace(cx, "cat", "dog");
    preview_key(cx);
    keys(cx, "<enter>");
    assert_eq!(text(&view, cx), "dog x dog x dog\n");
    assert_eq!(message(&view, cx), ("3 replaced".to_string(), false));
    assert_eq!(state(&view, cx), BarState::Open);
    assert_eq!(preview_lines(&view, cx), None);
    assert!(drawn(cx).is_none());
    // Esc でバーを閉じ、Vim の `u`
    keys(cx, "<esc>u");
    assert_eq!(text(&view, cx), "cat x cat x cat\n");
}

/// 当てたあとのカーソルは、すべて置換と同じく、最後に置き換えた所の行の最初の空白でない文字
#[gpui_kit::test]
fn applying_puts_the_cursor_on_the_first_non_blank_of_the_last_replaced_line(
    cx: &mut TestAppContext,
) {
    let (view, cx) = open(cx, "a.txt", "mark\n  a mark b\nc\n", |_| {});
    find_and_replace(cx, "mark", "X");
    preview_key(cx);
    keys(cx, "<enter>");
    assert_eq!(text(&view, cx), "X\n  a X b\nc\n");
    assert_eq!(selected(&view, cx), 4..4);
}

/// `Apply` のボタンでも当たる
#[gpui_kit::test]
fn the_apply_button_applies_the_preview(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "cat cat\n", |_| {});
    find_and_replace(cx, "cat", "dog");
    click(cx, "preview");
    click(cx, "apply");
    assert_eq!(text(&view, cx), "dog dog\n");
    assert_eq!(state(&view, cx), BarState::Open);
}

/// Esc はプレビューだけを閉じ（フォーカスは置換欄のまま。Enter は 1 つ置換に戻る）、もう 1 回でバーを閉じる
#[gpui_kit::test]
fn escape_closes_the_preview_then_the_bar(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "cat cat\n", |_| {});
    find_and_replace(cx, "cat", "dog");
    preview_key(cx);
    keys(cx, "<esc>");
    assert_eq!(state(&view, cx), BarState::Open);
    assert_eq!(preview_lines(&view, cx), None);
    assert!(drawn(cx).is_none());
    assert_eq!(fields(&view, cx).0, Some("replacement"));
    keys(cx, "<enter>");
    assert_eq!(text(&view, cx), "dog cat\n");
    keys(cx, "<esc>");
    assert_eq!(state(&view, cx), BarState::Hidden);
}

/// 読み取り専用でもプレビューは出せる。当てると（`Apply`・Enter・すべて置換）、置換と同じく断って、テキストは
/// 変えず、プレビューは出したまま
#[gpui_kit::test]
fn apply_in_a_read_only_tab_changes_nothing(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "cat cat\n", |_| {});
    act(cx, crate::actions::ToggleReadOnly);
    find_and_replace(cx, "cat", "dog");
    preview_key(cx);
    assert_eq!(state(&view, cx), BarState::Previewing);
    let refused = ("Cannot edit: the tab is read-only".to_string(), true);
    let shown = Some(vec!["-cat cat".to_string(), "+dog dog".to_string()]);
    for apply in ["apply", "<enter>", "replace-all"] {
        if apply == "<enter>" {
            keys(cx, apply);
        } else {
            click(cx, apply);
        }
        assert_eq!(text(&view, cx), "cat cat\n", "{apply}");
        assert_eq!(message(&view, cx), refused, "{apply}");
        assert_eq!(state(&view, cx), BarState::Previewing, "{apply}");
        assert_eq!(preview_lines(&view, cx), shown, "{apply}");
        assert!(drawn(cx).is_some(), "{apply}");
    }
}

// MARK: 作り直す

/// プレビュー中に置換文字列・検索語を変えると作り直す。一致がなくなっても閉じずに 0 件（上の行だけ）にし、
/// 一致が戻れば差分を出し直す
#[gpui_kit::test]
fn typing_rebuilds_the_preview(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "cat cow\n", |_| {});
    find_and_replace(cx, "cat", "dog");
    preview_key(cx);
    keys(cx, "s");
    assert_eq!(
        preview_lines(&view, cx),
        Some(vec!["-cat cow".into(), "+dogs cow".into()])
    );
    click(cx, PATTERN_ID);
    keys(cx, "<bs><bs>ow");
    let cow = Some(vec!["-cat cow".into(), "+cat dogs".into()]);
    assert_eq!(preview_lines(&view, cx), cow);
    keys(cx, "l");
    assert_eq!(state(&view, cx), BarState::Previewing, "一致がなくなった");
    assert_eq!(preview_counts(&view, cx), Some((0, 0, 0)));
    assert_eq!(preview_lines(&view, cx), Some(Vec::new()));
    let Drawn { preview, rows } = drawn(cx).expect("0 件のプレビューを描く");
    assert!(rows.is_empty(), "差分の行はない");
    assert!(preview.size.height > px(0.), "上の行は出す");
    keys(cx, "<bs>");
    assert_eq!(preview_lines(&view, cx), cow, "一致が戻った");
}

/// 0 件のプレビューの間の Enter・`Apply` は、置き換えずに一致なしのすべて置換と同じく知らせ、プレビューは出したまま。
/// 正規表現が読めなくなっても 0 件のまま（誤りはバーに出す）。読めるようになれば差分を出し直す
#[gpui_kit::test]
fn an_empty_preview_only_notifies_when_applied(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "cat\n", |_| {});
    find_and_replace(cx, "cat", "dog");
    preview_key(cx);
    click(cx, PATTERN_ID);
    keys(cx, "s");
    click(cx, REPLACEMENT_ID);
    for apply in ["<enter>", "apply"] {
        if apply == "<enter>" {
            keys(cx, apply);
        } else {
            click(cx, apply);
        }
        assert_eq!(text(&view, cx), "cat\n", "{apply}");
        assert_eq!(
            message(&view, cx),
            ("Not found".to_string(), true),
            "{apply}"
        );
        assert_eq!(state(&view, cx), BarState::Previewing, "{apply}");
        assert_eq!(preview_counts(&view, cx), Some((0, 0, 0)), "{apply}");
    }
    click(cx, "regex");
    click(cx, PATTERN_ID);
    keys(cx, "<bs>(");
    assert!(
        view.read_with(cx, |view, _| view.find.machine().error().is_some()),
        "誤りはバーに出す"
    );
    assert_eq!(state(&view, cx), BarState::Previewing);
    assert_eq!(preview_counts(&view, cx), Some((0, 0, 0)));
    keys(cx, ")");
    assert_eq!(
        preview_lines(&view, cx),
        Some(vec!["-cat".into(), "+dog".into()])
    );
}

/// プレビュー中に本文を押して書き換えると、プレビューは出したまま作り直す
#[gpui_kit::test]
fn editing_the_text_rebuilds_the_preview(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "cat\n", super::without_vim);
    find_and_replace(cx, "cat", "dog");
    preview_key(cx);
    let line_end = cx.update(|window, cx| {
        window.render_frame(cx);
        view.read(cx)
            .editor
            .read(cx)
            .range_to_bounds(&(3..3))
            .expect("the line is laid out")
            .center()
    });
    cx.simulate_click(line_end, gpui_kit::Modifiers::none());
    cx.run_until_parked();
    keys(cx, " cat");
    assert_eq!(text(&view, cx), "cat cat\n");
    assert_eq!(state(&view, cx), BarState::Previewing);
    assert_eq!(preview_counts(&view, cx), Some((2, 1, 1)));
    assert_eq!(
        preview_lines(&view, cx),
        Some(vec!["-cat cat".into(), "+dog dog".into()])
    );
}

// MARK: 表表示・フォーカス

/// 表表示のタブでも出せる（比べるのはテキストどうし）。Enter で当たり、表も作り直る
#[gpui_kit::test]
fn the_preview_works_in_the_table_view(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    keys(cx, "/e");
    press(cx, "tab");
    keys(cx, "E");
    preview_key(cx);
    assert_eq!(state(&view, cx), BarState::Previewing);
    assert_eq!(
        preview_lines(&view, cx),
        Some(
            [" a,b,c", "-d,e,f", "+d,E,f", " g,h,i", " j,k,l"]
                .map(String::from)
                .to_vec()
        )
    );
    assert!(drawn(cx).is_some());
    keys(cx, "<enter>");
    assert_eq!(text(&view, cx), "a,b,c\nd,E,f\ng,h,i\nj,k,l\n");
}

/// プレビューを押しても、フォーカスは置換欄のまま（Enter で当たる）
#[gpui_kit::test]
fn clicking_the_preview_keeps_enter_working(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "cat cat\n", |_| {});
    find_and_replace(cx, "cat", "dog");
    preview_key(cx);
    click(cx, ID);
    click(cx, (LINE_ID, 0_usize));
    assert_eq!(fields(&view, cx).0, Some("replacement"));
    keys(cx, "<enter>");
    assert_eq!(text(&view, cx), "dog dog\n");
}
