//! ラベルジャンプ（`gs`）を、本物のエディタコンポーネントで: ラベルの数と位置が候補と合う・折り返した段の候補にも出る・
//! 見えている所だけを探す・見えている所が変わったら次のキーでやめる・跳んだあと・やめたあと・Insert モードで
//! ラベルが残らない・選択の動かないテキストの変更と検索バーを開いたときにやめる・表表示と Vim を使わない設定では
//! 出ない・設定で切れて、読み直しで効く。タブを替えて戻ったときは、ウインドウのテスト（`workspace` の
//! `tabs_tests`）が見る。
//!
//! 候補とラベルの決まり・跳ぶ途中のキーの受け方は `zz-core` のテスト（`vim/label_jump.rs` と `vim/tests/label_jump.rs`）が
//! 見る。ここでは画面とのつなぎ込み（見えている文字を渡すこと・描く所・設定）を見る。

use std::time::Duration;

use gpui_kit::base::input::InputHitArea;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    Background, Bounds, Entity, Hsla, Pixels, ScaledPixels, TestAppContext, VisualTestContext, rgb,
};
use zz_core::config::AppConfig;
use zz_core::vim::{KEY_GUIDE_DELAY, ModeKind};

use super::super::DocumentView;
use super::super::label_jump::MATCH_ALPHA;
use super::super::layout_memo::text_left;
use super::super::vim_effects::viewport;
use super::{TABLE, act, keys, message, mode, open, table, text, text_cursor, without_vim};
use crate::actions::OpenFind;

const TEXT: &str = "foo bar\nbaz bar\n";

/// 描き直してから、描くラベルとその枠
fn places(
    view: &Entity<DocumentView>,
    cx: &mut VisualTestContext,
) -> Vec<(String, Bounds<Pixels>)> {
    cx.update(|window, cx| {
        window.render_frame(cx);
        view.read(cx).label_places(window, cx)
    })
}

/// 今の候補（頭のオフセットと、あと打つラベル。ラベルがなければ `-`）
fn targets(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> Vec<(usize, String)> {
    view.read_with(cx, |view, _| {
        view.vim
            .machine
            .label_jump_targets()
            .iter()
            .map(|target| {
                let label = target
                    .label
                    .map_or_else(|| "-".to_string(), |label| label.to_string());
                (target.range.start, label)
            })
            .collect()
    })
}

/// 候補を、頭のオフセットとラベルで書く（期待する値）
fn expected(labels: &[(usize, &str)]) -> Vec<(usize, String)> {
    labels
        .iter()
        .map(|(start, label)| (*start, (*label).to_string()))
        .collect()
}

/// 描き直したあとの、`offset` の文字の頭の位置（ウインドウの座標）
fn origin_of(
    view: &Entity<DocumentView>,
    offset: usize,
    cx: &mut VisualTestContext,
) -> gpui_kit::Point<Pixels> {
    cx.update(|window, cx| {
        window.render_frame(cx);
        view.read(cx)
            .editor
            .read(cx)
            .range_to_bounds(&(offset..offset))
            .expect("the offset is laid out")
            .origin
    })
}

/// ステータスバーの、モード表示の右の文字（打ちかけのキー）
fn status(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> String {
    view.read_with(cx, DocumentView::status)
}

/// `g` のあとのキーガイドに `s` が出るか（間を空けて出してから読む）
fn guide_lists_s(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> bool {
    keys(cx, "g");
    cx.executor()
        .advance_clock(KEY_GUIDE_DELAY + Duration::from_millis(1));
    cx.run_until_parked();
    let listed = view.read_with(cx, |view, cx| {
        let hints = view.shown_key_guide(cx).expect("the key guide is shown");
        hints.entries.iter().any(|entry| entry.keys == "s")
    });
    keys(cx, "<esc>");
    listed
}

/// ラベルは候補ごとに 1 つ、一致のすぐ後ろの文字の上に出る。打った文字はステータスバーに出る。跳んだらラベルは消える
#[gpui_kit::test]
fn labels_sit_on_the_character_after_each_match(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", TEXT, |_| {});
    keys(cx, "gsba");
    assert_eq!(status(&view, cx), "gsba");
    let found = targets(&view, cx);
    assert_eq!(found, expected(&[(4, "s"), (8, "d"), (12, "f")]));
    let shown = places(&view, cx);
    assert_eq!(shown.len(), found.len());
    for ((start, label), (shown_label, bounds)) in found.iter().zip(&shown) {
        assert_eq!(label, shown_label);
        // 「ba」の後ろの文字の頭
        assert_eq!(bounds.origin, origin_of(&view, start + 2, cx), "{label}");
    }
    keys(cx, "d");
    assert_eq!(text_cursor(&view, cx), 8);
    assert_eq!(places(&view, cx), []);
    assert_eq!(status(&view, cx), "");
}

/// 候補が多いと、遠い候補には 2 文字のラベルが出て、一致のすぐ後ろの 2 文字ぶんに重なる（行末なら改行の上と、その右の
/// 半角ぶん）。頭を打つと、その頭の候補だけに 2 文字目が出て、2 文字目で跳ぶ
#[gpui_kit::test]
fn two_letter_labels_are_drawn_narrowed_and_jumped_to(cx: &mut TestAppContext) {
    // 「x」が 30 個（0 から 2 バイトおき。最後は行末）。遠い 5 個（50 から）に m で始まるラベル
    let content = format!("{}x\nend\n", "x ".repeat(29));
    let (view, cx) = open(cx, "a.txt", &content, |_| {});
    keys(cx, "gsx");
    let found = targets(&view, cx);
    assert_eq!(found.len(), 30);
    assert_eq!(
        found[25..],
        expected(&[(50, "ma"), (52, "ms"), (54, "md"), (56, "mf"), (58, "mg")])[..]
    );
    let shown = places(&view, cx);
    assert_eq!(shown.len(), 30);
    let one = shown[0].1;
    for ((start, label), (shown_label, bounds)) in found.iter().zip(&shown) {
        assert_eq!(label, shown_label);
        assert_eq!(bounds.origin, origin_of(&view, start + 1, cx), "{label}");
        // 2 文字のラベルは 1 文字のラベルの 2 倍の幅（半角の 2 文字ぶん）
        let cells = if label.len() == 2 { 2. } else { 1. };
        assert!(
            (bounds.size.width - one.size.width * cells).abs() < gpui_kit::px(0.5),
            "{label} {bounds:?}"
        );
    }
    keys(cx, "m");
    assert_eq!(status(&view, cx), "gsxm");
    assert_eq!(
        targets(&view, cx),
        expected(&[(50, "a"), (52, "s"), (54, "d"), (56, "f"), (58, "g")])
    );
    let narrowed = places(&view, cx);
    assert_eq!(narrowed.len(), 5);
    for (label, bounds) in &narrowed {
        assert!(
            (bounds.size.width - one.size.width).abs() < gpui_kit::px(0.5),
            "{label} {bounds:?}"
        );
    }
    keys(cx, "g");
    assert_eq!(text_cursor(&view, cx), 58);
    assert_eq!(places(&view, cx), []);
    assert_eq!(status(&view, cx), "");
}

/// ラベルは、ラベルの色（配色で決まる。カーソルの色とは違う）で枠いっぱいに塗る
#[gpui_kit::test]
fn labels_are_painted_in_their_own_color(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", TEXT, |_| {});
    let (badge, caret) = cx.update(|_, cx| {
        let badge = crate::theme::label_badge(cx).expect("the theme is applied");
        (badge, cx.theme().caret)
    });
    let color = Hsla::from(rgb(badge.background.to_u32()));
    assert_ne!(color, caret);
    let fill = Background::from(color);
    keys(cx, "gsba");
    let shown = places(&view, cx);
    assert_eq!(shown.len(), 3);
    cx.update(|window, _| {
        let quads = window.painted_quads();
        for (label, bounds) in &shown {
            // 描く前に画素へ寄せるので、1 画素までのずれは同じ所とみなす
            let scaled = bounds.scale(window.scale_factor());
            let near = |a: ScaledPixels, b: ScaledPixels| (a.0 - b.0).abs() <= 1.;
            let painted = quads.iter().any(|quad| {
                quad.background == fill
                    && near(quad.bounds.left(), scaled.left())
                    && near(quad.bounds.right(), scaled.right())
                    && near(quad.bounds.top(), scaled.top())
                    && near(quad.bounds.bottom(), scaled.bottom())
            });
            assert!(painted, "{label}: {bounds:?}");
        }
    });
}

/// 一致は、ラベルの色を薄めた色で塗る（検索の一致の色と見分けられる。テーマに色を足さない）
#[gpui_kit::test]
fn matches_are_painted_in_the_label_color_made_faint(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", TEXT, |_| {});
    let badge = cx.update(|_, cx| crate::theme::label_badge(cx).expect("the theme is applied"));
    let fill = Background::from(Hsla::from(rgb(badge.background.to_u32())).opacity(MATCH_ALPHA));
    keys(cx, "gsba");
    let found = targets(&view, cx);
    assert_eq!(found.len(), 3);
    places(&view, cx);
    cx.update(|window, cx| {
        let quads = window.painted_quads();
        let state = view.read(cx).editor.read(cx);
        for (start, _) in &found {
            let bounds = state
                .range_to_bounds(&(*start..start + 2))
                .expect("the match is laid out")
                .scale(window.scale_factor());
            let near = |a: ScaledPixels, b: ScaledPixels| (a.0 - b.0).abs() <= 1.;
            let painted = quads.iter().any(|quad| {
                quad.background == fill
                    && near(quad.bounds.left(), bounds.left())
                    && near(quad.bounds.right(), bounds.right())
                    && near(quad.bounds.top(), bounds.top())
            });
            assert!(painted, "{start}: {bounds:?}");
        }
    });
}

/// 候補がなくなる文字は受け取らず、見つからないとエラーの色で知らせる（跳ぶ途中のまま）
#[gpui_kit::test]
fn a_character_that_leaves_no_target_is_told(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", TEXT, |_| {});
    keys(cx, "gsbx");
    assert_eq!(
        message(&view, cx),
        ("E486: Pattern not found: bx".to_string(), true)
    );
    assert_eq!(places(&view, cx).len(), 3);
}

/// 画面の位置 `at` の下にある文字のオフセット（エディタコンポーネントに位置から文字を引かせる。描いてから読む）
fn offset_at(
    view: &Entity<DocumentView>,
    at: gpui_kit::Point<Pixels>,
    cx: &mut VisualTestContext,
) -> Option<usize> {
    cx.update(|window, cx| {
        window.render_frame(cx);
        match view.read(cx).editor.read(cx).hit_test(at)?.area {
            InputHitArea::Text { offset, .. } => Some(offset),
            _ => None,
        }
    })
}

/// 折り返した行は、続きの段の候補にもラベルが出て、そこへ跳べる。ラベルは続きの段の、「zq」のすぐ後ろの文字の上に出る
/// （ラベルの真ん中の位置から文字を引いて確かめる）
#[gpui_kit::test]
fn targets_on_wrapped_rows_get_labels(cx: &mut TestAppContext) {
    let content = format!("{}zq{}\nend\n", "x ".repeat(150), " x".repeat(50));
    let at = 300;
    assert_eq!(&content[at..at + 2], "zq");
    let (view, cx) = open(cx, "a.txt", &content, |_| {});
    keys(cx, "gszq");
    // 候補は 1 つ。続く文字は空白なので、ラベルは最初の字
    assert_eq!(targets(&view, cx), expected(&[(at, "a")]));
    let shown = places(&view, cx);
    assert_eq!(shown.len(), 1);
    let (label, bounds) = &shown[0];
    assert_eq!(label, "a");
    // ラベルの下は「zq」のすぐ後ろの空白
    assert_eq!(offset_at(&view, bounds.center(), cx), Some(at + 2));
    // ラベルは 1 段目より下（続きの段）。1 段目の同じ横の位置の文字は、「zq」より前
    let first_row = gpui_kit::point(
        bounds.center().x,
        origin_of(&view, 0, cx).y + bounds.size.height / 2.,
    );
    assert!(
        bounds.top() >= first_row.y + bounds.size.height / 2.,
        "{bounds:?}"
    );
    assert!(offset_at(&view, first_row, cx).is_some_and(|offset| offset < at));
    keys(cx, "a");
    assert_eq!(text_cursor(&view, cx), at);
    assert_eq!(places(&view, cx), []);
}

/// 画面の外（下の行）の一致は候補にしない。候補はどれも、全部見えている段の中
#[gpui_kit::test]
fn only_what_is_visible_gets_targets(cx: &mut TestAppContext) {
    let content = "ab\n".repeat(300);
    let (view, cx) = open(cx, "a.txt", &content, |_| {});
    keys(cx, "gsa");
    let found = targets(&view, cx);
    let lines = view
        .read_with(cx, |view, cx| {
            viewport(view.editor.read(cx), None).visible_lines
        })
        .expect("the editor has been laid out")
        .lines();
    // 1 行に 1 つ（「ab」の「a」）。見えている行の数だけ
    assert_eq!(found.len(), lines.clone().count());
    for (start, _) in &found {
        assert!(lines.contains(&(start / 3)), "{start} {lines:?}");
    }
}

/// 折り返した長い行の途中だけが見えているときは、見えている段の一致だけ（上に隠れた段・下に隠れた段の一致に
/// ラベルを配らない）
#[gpui_kit::test]
fn a_long_wrapped_line_is_searched_only_where_it_is_seen(cx: &mut TestAppContext) {
    let content = "ab ".repeat(30_000);
    let (view, cx) = open(cx, "a.txt", &content, |_| {});
    // 長い行のあるテキストは折り返さずに開くので、折り返す
    keys(cx, ":set wrap<enter>");
    // 1 行だけで、カーソルを行の真ん中へ動かして見せる（行の頭と終わりは見えていない）
    keys(cx, "45000|");
    cx.update(TestWindowExt::render_frame);
    let lines = view.read_with(cx, |view, cx| {
        viewport(view.editor.read(cx), None)
            .visible_lines
            .map(|visible| visible.lines())
    });
    assert_eq!(lines, Some(0..=0));
    keys(cx, "gsa");
    let found = targets(&view, cx);
    let first = origin_of(&view, found[0].0, cx).y;
    assert!(
        first > origin_of(&view, 0, cx).y,
        "上に隠れた段の一致はない"
    );
    assert!(found.len() < 30_000, "下に隠れた段の一致はない");
    // ラベルは見えている段の候補に、近い順に配る（1 文字のラベルで足りなければ 2 文字のラベルを混ぜる。続く「b」でない 25 字を
    // 全部頭に回しても足りなければ、遠い候補には付かない）
    let labelled = found.iter().filter(|(_, label)| label != "-").count();
    assert_eq!(labelled, found.len().min(25 * 26));
    let shown = places(&view, cx);
    assert_eq!(shown.len(), labelled);
    for (label, bounds) in shown {
        assert!(bounds.origin.y >= first, "{label} {bounds:?}");
    }
}

/// 本文の見えている横の範囲（左端は行番号の欄の右。描いてから読む）
fn text_columns(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> (Pixels, Pixels) {
    cx.update(|window, cx| {
        window.render_frame(cx);
        let state = view.read(cx).editor.read(cx);
        let left = text_left(state).expect("the editor has been laid out");
        (left, state.input_bounds().right())
    })
}

/// 折り返さない長い行では、横にはみ出して見えていない一致（右の外・横にスクロールしたときの左の外）を候補にしない。
/// 候補はどれも頭から、ラベルを重ねるすぐ後ろの文字まで本文の中に描かれ、候補の隣の一致は外に出ている（右の隣は、
/// すぐ後ろの文字が外に出ている）
#[gpui_kit::test]
fn a_long_unwrapped_line_is_searched_only_where_it_is_seen(cx: &mut TestAppContext) {
    let content = format!("{}\nend\n", "ab ".repeat(300));
    let unwrapped = |config: &mut AppConfig| config.editor.soft_wrap = false;
    let (view, cx) = open(cx, "a.txt", &content, unwrapped);
    let check = |view: &Entity<DocumentView>, cx: &mut VisualTestContext| {
        keys(cx, "gsa");
        let found = targets(view, cx);
        assert!(found.len() < 300, "見えていない一致がある: {}", found.len());
        let (left, right) = text_columns(view, cx);
        for (start, label) in &found {
            assert_eq!(start % 3, 0, "{start}");
            // 一致の「a」の頭と、すぐ後ろの「b」の終わり
            assert!(origin_of(view, *start, cx).x >= left, "{start} {label}");
            assert!(origin_of(view, start + 2, cx).x <= right, "{start} {label}");
            assert_ne!(label, "-", "{start}");
        }
        let (first, last) = (found[0].0, found[found.len() - 1].0);
        if let Some(before) = first.checked_sub(3) {
            assert!(
                origin_of(view, before, cx).x < left,
                "{before} は見えている"
            );
        }
        assert!(
            origin_of(view, last + 5, cx).x > right,
            "{} は見えている",
            last + 4
        );
        keys(cx, "<esc>");
        first
    };
    // 行の頭が見えている: 右にはみ出した一致は外す
    assert_eq!(check(&view, cx), 0);
    // 行の真ん中へ動かして横にスクロールする: 左に隠れた一致も外す
    keys(cx, "450|");
    assert!(check(&view, cx) > 0);
}

/// 折り返さない長い行で、右の端ちょうどで終わる一致は、ラベルを重ねるすぐ後ろの文字が見えないので候補にしない。
/// 候補はどれも、すぐ後ろの文字まで本文の中に描かれ、ラベルも 2 文字とも本文の中に描く
#[gpui_kit::test]
fn a_match_whose_label_would_be_past_the_right_edge_is_not_a_target(cx: &mut TestAppContext) {
    let content = format!("{}\nend\n", "x".repeat(400));
    let unwrapped = |config: &mut AppConfig| config.editor.soft_wrap = false;
    let (view, cx) = open(cx, "a.txt", &content, unwrapped);
    let (_, right) = text_columns(&view, cx);
    let slack = gpui_kit::px(0.5);
    // 頭から終わりまで見えている最後の「x」
    let last_whole = (0..400)
        .take_while(|&at| origin_of(&view, at + 1, cx).x <= right + slack)
        .last()
        .expect("some characters are visible");
    keys(cx, "gsx");
    let found = targets(&view, cx);
    for (start, label) in &found {
        assert!(
            *start < last_whole,
            "{start} {label}: すぐ後ろの文字が欠けている"
        );
    }
    assert_eq!(found.last().map(|(start, _)| *start), Some(last_whole - 1));
    for (label, bounds) in places(&view, cx) {
        assert!(bounds.right() <= right + slack, "{label} {bounds:?}");
    }
}

/// 折り返さない長い行で、2 文字のラベルの枠が右の端にかかるときは、枠を 1 字左へずらして一致の最後の文字に重ねる
/// （2 文字とも本文の中に描く）。端にかからない 2 文字のラベルは、一致のすぐ後ろのまま。頭の字を打つと、2 文字目は
/// ずらす前と同じく一致のすぐ後ろの文字の上に出て、そのまま跳べる
#[gpui_kit::test]
fn a_two_letter_label_on_the_right_edge_moves_one_character_left(cx: &mut TestAppContext) {
    let content = format!("{}\nend\n", "x".repeat(400));
    let unwrapped = |config: &mut AppConfig| config.editor.soft_wrap = false;
    let (view, cx) = open(cx, "a.txt", &content, unwrapped);
    let (_, right) = text_columns(&view, cx);
    let slack = gpui_kit::px(0.5);
    keys(cx, "gsx");
    let found = targets(&view, cx);
    // 右の端の候補（すぐ後ろの文字が見えている最後の「x」の 1 つ前）は、行頭のカーソルからいちばん遠いので 2 文字のラベル
    let (edge, edge_label) = found.last().cloned().expect("there are targets");
    let (inner, inner_label) = found[found.len() - 2].clone();
    assert_eq!((edge_label.len(), inner_label.len()), (2, 2), "{found:?}");
    let shown = places(&view, cx);
    assert_eq!(shown.len(), found.len());
    let cell = origin_of(&view, 1, cx).x - origin_of(&view, 0, cx).x;
    let (shown_label, bounds) = shown.last().cloned().expect("labels are drawn");
    assert_eq!(shown_label, edge_label);
    // 一致の最後の文字（ここでは一致の「x」そのもの）の頭から、半角の 2 文字ぶん
    assert_eq!(bounds.origin, origin_of(&view, edge, cx), "{bounds:?}");
    assert!(
        (bounds.size.width - cell * 2.).abs() < slack,
        "{bounds:?} {cell:?}"
    );
    assert!(bounds.right() <= right + slack, "{bounds:?}");
    // 1 つ内側の候補の 2 文字のラベルは、端にかからないのでずらさない
    let (shown_label, bounds) = shown[shown.len() - 2].clone();
    assert_eq!(shown_label, inner_label);
    assert_eq!(bounds.origin, origin_of(&view, inner + 1, cx), "{bounds:?}");
    // 頭の字を打つと、2 文字目は一致のすぐ後ろの文字の上
    keys(cx, &edge_label[..1]);
    let narrowed = targets(&view, cx);
    let at = narrowed
        .iter()
        .position(|(start, _)| *start == edge)
        .expect("the edge target is left");
    let (shown_label, bounds) = places(&view, cx)[at].clone();
    assert_eq!(shown_label, edge_label[1..]);
    assert_eq!(bounds.origin, origin_of(&view, edge + 1, cx), "{bounds:?}");
    keys(cx, &edge_label[1..]);
    assert_eq!(text_cursor(&view, cx), edge);
}

/// 行末が右の端にかかる行では、行末で終わる一致は、ラベルを重ねる行末（改行の上の半角の枠）が欠けるので候補にしない
#[gpui_kit::test]
fn a_match_at_a_line_end_on_the_right_edge_is_not_a_target(cx: &mut TestAppContext) {
    let content = format!("{}\nend\n", "x".repeat(400));
    let unwrapped = |config: &mut AppConfig| config.editor.soft_wrap = false;
    let (view, cx) = open(cx, "a.txt", &content, unwrapped);
    let (_, right) = text_columns(&view, cx);
    let slack = gpui_kit::px(0.5);
    let fitting = (0..400)
        .take_while(|&at| origin_of(&view, at + 1, cx).x <= right + slack)
        .count();
    // 見えている最後の列で終わる行にする（最後の字は「y」）。Insert モードで行末へ出たときの横のスクロールは、行頭へ
    // 戻して元に戻す
    keys(cx, &format!("{fitting}|Day<esc>0"));
    assert_eq!(text(&view, cx).lines().next().map(str::len), Some(fitting));
    let space = origin_of(&view, 1, cx).x - origin_of(&view, 0, cx).x;
    let line_end = origin_of(&view, fitting, cx).x;
    assert!(line_end <= right + slack, "行の最後の字は見えている");
    assert!(line_end + space > right + slack, "行末の枠は欠けている");
    keys(cx, "gsy");
    assert_eq!(targets(&view, cx), []);
    assert_eq!(places(&view, cx), []);
}

/// 跳ぶ途中に見えている所が変わったら（ここではホイールの代わりに、Vim を通さずにスクロールする）、次のキーは
/// ラベルでも効かず、やめて知らせる
#[gpui_kit::test]
fn scrolling_while_jumping_stops_at_the_next_key(cx: &mut TestAppContext) {
    let content = "ab\n".repeat(300);
    let (view, cx) = open(cx, "a.txt", &content, |_| {});
    keys(cx, "gsa");
    let label = targets(&view, cx)[0].1.clone();
    cx.update(|window, cx| {
        view.update(cx, |view, cx| view.scroll_lines(10, cx));
        window.render_frame(cx);
    });
    keys(cx, &label);
    assert_eq!(text_cursor(&view, cx), 0);
    assert_eq!(targets(&view, cx), []);
    let pending = view.read_with(cx, |view, _| view.vim.machine.pending_keys());
    assert_eq!(pending, "");
    assert_eq!(
        message(&view, cx),
        (
            "The view moved, so gs stopped (type gs again)".to_string(),
            false
        )
    );
}

/// 検索バーを開いたら、跳ぶ途中をやめる（閉じて戻ったときにラベルが残ったまま、次の 1 打で跳ばないように）
#[gpui_kit::test]
fn opening_the_find_bar_stops_the_jump(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", TEXT, |_| {});
    keys(cx, "gsb");
    assert_eq!(places(&view, cx).len(), 3);
    act(cx, OpenFind);
    assert_eq!(targets(&view, cx), []);
    assert_eq!(places(&view, cx), []);
    assert_eq!(status(&view, cx), "");
}

/// やめたあと・跳んだあと・Insert モードに入ったあとは、ラベルが残らない
#[gpui_kit::test]
fn no_label_is_left_after_stopping_jumping_or_inserting(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", TEXT, |_| {});
    keys(cx, "gsb");
    assert_eq!(places(&view, cx).len(), 3);
    keys(cx, "<esc>");
    assert_eq!(places(&view, cx), []);
    assert_eq!(text_cursor(&view, cx), 0);
    keys(cx, "vgsbf");
    assert_eq!(mode(&view, cx), ModeKind::Visual);
    assert_eq!(places(&view, cx), []);
    keys(cx, "<esc>gsb<esc>i");
    assert_eq!(mode(&view, cx), ModeKind::Insert);
    assert_eq!(places(&view, cx), []);
    assert_eq!(text(&view, cx), TEXT);
}

/// 選択の動かないテキストの変更（カーソルより後ろだけが変わる。ここではウインドウからの書き換え）でも、跳ぶ途中を
/// やめる。古い候補の所（字の途中のことも）にラベルを残さない。次のキーはふつうのキー
#[gpui_kit::test]
fn a_text_change_that_keeps_the_selection_stops_the_jump(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", TEXT, |_| {});
    keys(cx, "gsb");
    assert_eq!(places(&view, cx).len(), 3);
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.rewrite_text(|text| text.replace("baz", "q"), window, cx);
        });
    });
    cx.run_until_parked();
    assert_eq!(text(&view, cx), "foo bar\nq bar\n");
    assert_eq!(text_cursor(&view, cx), 0);
    assert_eq!(targets(&view, cx), []);
    assert_eq!(places(&view, cx), []);
    assert_eq!(status(&view, cx), "");
    keys(cx, "w");
    assert_eq!(text_cursor(&view, cx), 4);
}

/// 表表示（CSV）と Vim を使わない設定では効かない
#[gpui_kit::test]
fn not_in_the_table_or_without_vim(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    keys(cx, "gs");
    assert_eq!(targets(&view, cx), []);
    assert_eq!(places(&view, cx), []);
    assert_eq!(text(&view, cx), TABLE);

    let (view, cx) = open(cx, "a.txt", TEXT, without_vim);
    keys(cx, "gsb");
    assert_eq!(places(&view, cx), []);
    assert_eq!(text(&view, cx), format!("gsb{TEXT}"));
}

/// 設定（`vim.label_jump`）で切ると、`gs` は打ちかけを捨てるだけで、`g` のあとのキーガイドにも出ない。
/// 設定ファイルを読み直したとき（`set_config`）に効く
#[gpui_kit::test]
fn the_setting_turns_it_off_and_on(cx: &mut TestAppContext) {
    let off = |config: &mut AppConfig| config.vim.label_jump = false;
    let (view, cx) = open(cx, "a.txt", TEXT, off);
    assert!(!guide_lists_s(&view, cx));
    keys(cx, "gsw");
    // `gs` を捨てたので、`w` は次の単語へ
    assert_eq!(targets(&view, cx), []);
    assert_eq!(text_cursor(&view, cx), 4);
    assert_eq!(status(&view, cx), "");

    let set = |view: &Entity<DocumentView>, on: bool, cx: &mut VisualTestContext| {
        let mut config = AppConfig::default();
        config.vim.label_jump = on;
        cx.update(|window, cx| view.update(cx, |view, cx| view.set_config(config, window, cx)));
        cx.run_until_parked();
    };
    set(&view, true, cx);
    assert!(guide_lists_s(&view, cx));
    keys(cx, "gsb");
    assert_eq!(places(&view, cx).len(), 3);
    // 跳ぶ途中に切ったら、跳ぶ途中もやめる
    set(&view, false, cx);
    assert_eq!(places(&view, cx), []);
    assert_eq!(status(&view, cx), "");
    assert!(!guide_lists_s(&view, cx));
}
