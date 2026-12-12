//! キーガイド: 続きのキーを待ったまま間が空いたときだけ、ステータスバーのすぐ上に帯で出る。
//! F1・`<Leader>?`・ステータスバーの右端の案内からは、基本のキーの一覧をすぐ出す。
//!
//! 待ちの種類と一覧の中身は `zz-core` のテストで確かめている。ここでは画面とのつなぎ込み
//! （間を待つタイマー・次のキーや Esc で消えること・出さない場面・描く場所・案内に出すキー）を確かめる。

use std::time::Duration;

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    Background, Bounds, Entity, Hsla, Pixels, Quad, ScaledPixels, TestAppContext,
    VisualTestContext, rgb,
};
use zz_core::app::find::BarState;
use zz_core::command::CommandId;
use zz_core::config::ShortcutKey;
use zz_core::vim::keymap::VimKey;
use zz_core::vim::{KEY_GUIDE_DELAY, ModeKind, Place, Waiting};

use super::super::DocumentView;
use super::super::find_bar::REPLACEMENT_ID;
use super::super::key_guide::BAND_ID;
use super::super::status_bar::{KEY_GUIDE_HINT_ID, MODE_BADGE_ID};
use super::super::table::TABLE_ID;
use super::{TABLE, act, keys, mode, open, table, text, without_vim};
use crate::actions::{OpenFilter, OpenFind};
use crate::test_support::render;

const TEXT: &str = "first line\nsecond \"quoted\" line\nthird line\n";

/// 時計を進める（タイマーが切れていれば、その先まで動かす）
fn wait(cx: &mut VisualTestContext, duration: Duration) {
    cx.executor().advance_clock(duration);
    cx.run_until_parked();
}

/// キーガイドが出るだけの間を空ける
fn pause(cx: &mut VisualTestContext) {
    wait(cx, KEY_GUIDE_DELAY + Duration::from_millis(1));
}

/// 出しているキーガイド（キーと説明）
fn hints(
    view: &Entity<DocumentView>,
    cx: &mut VisualTestContext,
) -> Option<Vec<(String, &'static str)>> {
    view.read_with(cx, |view, cx| {
        view.shown_key_guide(cx).map(|hints| {
            let entries = hints.entries.iter();
            entries
                .map(|hint| (hint.keys.to_string(), hint.description))
                .collect()
        })
    })
}

/// キーガイドの 1 行（キーと説明）
fn row(keys: &str, description: &'static str) -> (String, &'static str) {
    (keys.to_string(), description)
}

/// 出しているキーガイドの、中身つきの行（キーと中身）
fn contents(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> Vec<(char, String)> {
    view.read_with(cx, |view, cx| {
        let hints = view.shown_key_guide(cx);
        let contents = hints.into_iter().flat_map(|hints| hints.contents);
        contents.map(|row| (row.key, row.text)).collect()
    })
}

/// 帯を描いているか
fn drawn(cx: &mut VisualTestContext) -> bool {
    render(cx);
    cx.update(|window, _| window.try_find(BAND_ID).is_some())
}

/// 帯を、重なるもの（本文の背景・上の余白・表のセルなど）よりあとに描いている（本文に隠れない）ことを確かめる。
///
/// 描いた画素を読む口はないので、描いた四角形の順で見る。GPUI は描いた四角形を、重なるものどうしは描いた順に
/// 重ね、[`gpui_kit::Window::painted_quads`] はその重ねる順に並べて返す。帯の背景の四角形が、帯に重なるほかの
/// どの四角形よりもあとに並んでいればよい。重なるものが 1 つもなければ確かめたことにならないので、それも落とす。
/// 文字（本文の字）は四角形ではないので見ていない。重ねる順は四角形と同じく描いた順で決まる
fn assert_band_drawn_over_the_body(cx: &mut VisualTestContext) {
    render(cx);
    cx.update(|window, cx| {
        let scale = window.scale_factor();
        let band = window.find(BAND_ID).bounds().scale(scale);
        let fill = Background::from(cx.theme().status_bar);
        // 描く前に画素へ寄せるので、1 画素までのずれは帯の中とみなす
        let within = |bounds: &Bounds<ScaledPixels>| {
            bounds.left().0 >= band.left().0 - 1.
                && bounds.top().0 >= band.top().0 - 1.
                && bounds.right().0 <= band.right().0 + 1.
                && bounds.bottom().0 <= band.bottom().0 + 1.
        };
        let shown = |quad: &Quad| quad.bounds.intersect(&quad.content_mask.bounds);
        let area = |bounds: Bounds<ScaledPixels>| bounds.size.width.0 * bounds.size.height.0;
        let quads = window.painted_quads();
        // 帯の背景（枠を描くときは、枠と中に分けて描く。中のいちばん広いもの）
        let (band_index, band_quad) = quads
            .iter()
            .enumerate()
            .filter(|(_, quad)| quad.background == fill && within(&quad.bounds))
            .max_by(|(_, a), (_, b)| area(shown(a)).total_cmp(&area(shown(b))))
            .expect("the band paints its background");
        let band_area = shown(band_quad);
        let under: Vec<usize> = quads
            .iter()
            .enumerate()
            .filter(|(_, quad)| !within(&quad.bounds))
            .filter(|(_, quad)| area(shown(quad).intersect(&band_area)) > 0.)
            .map(|(index, _)| index)
            .collect();
        assert!(
            !under.is_empty(),
            "帯に重なる四角形がない（帯 {band_quad:?}）"
        );
        let over: Vec<&Quad> = under
            .iter()
            .filter(|index| **index > band_index)
            .map(|index| &quads[*index])
            .collect();
        assert!(
            over.is_empty(),
            "帯よりあとに描いて帯に重なるもの: {over:?}（帯 {band_quad:?}）"
        );
    });
}

/// 本文の `offset` の位置（カーソルを置いたときの縦棒の場所）
fn caret_at(
    view: &Entity<DocumentView>,
    cx: &mut VisualTestContext,
    offset: usize,
) -> Bounds<Pixels> {
    let caret = view.read_with(cx, |view, cx| {
        view.editor.read(cx).range_to_bounds(&(offset..offset))
    });
    caret.expect("the offset is laid out")
}

/// カーソルの縦棒の場所
fn caret(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> Bounds<Pixels> {
    let cursor = super::text_cursor(view, cx);
    caret_at(view, cx, cursor)
}

/// カーソルを最後の行に置き、その行を画面のいちばん下にする。`G` はカーソルの下に余白を空けるので、ホイールで
/// 表示だけを戻したのと同じく、カーソルを動かさずに余白の分だけ上へスクロールする
fn cursor_on_the_bottom_row(view: &Entity<DocumentView>, cx: &mut VisualTestContext) {
    keys(cx, "G");
    render(cx);
    let margin = isize::try_from(zz_core::app::screen::SCROLL_MARGIN).unwrap_or_default();
    view.update(cx, |view, cx| view.scroll_lines(-margin, cx));
    render(cx);
}

#[gpui_kit::test]
fn pausing_after_g_shows_the_keys_that_can_follow(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", TEXT, |_| {});
    assert_eq!(hints(&view, cx), None);
    assert!(!drawn(cx));
    keys(cx, "g");
    assert!(!drawn(cx), "打った直後は出さない");
    // 間が空く少し前までは出ない
    wait(cx, KEY_GUIDE_DELAY * 9 / 10);
    assert!(!drawn(cx));
    wait(cx, KEY_GUIDE_DELAY / 5);
    let shown = hints(&view, cx).expect("the hints are shown");
    assert!(
        shown.contains(&row("g", "Go to the first line")),
        "{shown:?}"
    );
    assert!(shown.contains(&row("u", "Make lowercase")), "{shown:?}");
    assert!(drawn(cx));
}

/// `g` のあとのキーガイドは 20 行までに収める（`ga` などはキーの一覧にだけ載せる）。行を足して超えたら、外す行を
/// 決める
#[gpui_kit::test]
fn the_hints_after_g_fit_in_twenty_rows(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", TEXT, |_| {});
    keys(cx, "g");
    pause(cx);
    let shown = hints(&view, cx).expect("the hints are shown");
    assert!(shown.len() <= 20, "{} rows: {shown:?}", shown.len());
}

#[gpui_kit::test]
fn typing_the_next_key_right_away_never_shows_the_hints(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", TEXT, |_| {});
    keys(cx, "jg");
    wait(cx, KEY_GUIDE_DELAY / 2);
    keys(cx, "g");
    assert_eq!(super::text_cursor(&view, cx), 0);
    // 待ちが終わったあとは、いくら待っても出ない（掛けたタイマーは取り消されている）
    pause(cx);
    assert_eq!(hints(&view, cx), None);
    assert!(!drawn(cx));
}

#[gpui_kit::test]
fn the_next_key_hides_the_hints(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", TEXT, |_| {});
    keys(cx, "jg");
    pause(cx);
    assert!(drawn(cx));
    keys(cx, "g");
    assert_eq!(hints(&view, cx), None);
    assert!(!drawn(cx));
    assert_eq!(super::text_cursor(&view, cx), 0);
}

#[gpui_kit::test]
fn escape_hides_the_hints(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", TEXT, |_| {});
    keys(cx, "d");
    pause(cx);
    assert!(drawn(cx));
    keys(cx, "<esc>");
    assert_eq!(hints(&view, cx), None);
    assert!(!drawn(cx));
    pause(cx);
    assert!(!drawn(cx));
    assert_eq!(text(&view, cx), TEXT);
}

/// 待ちが続いても、キーを打つたびに間を数え直す（`d` のあとの回数、`d` のあとの `i`）
#[gpui_kit::test]
fn each_key_restarts_the_pause(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", TEXT, |_| {});
    keys(cx, "d");
    wait(cx, KEY_GUIDE_DELAY / 2);
    keys(cx, "2");
    wait(cx, KEY_GUIDE_DELAY / 2 + Duration::from_millis(10));
    assert!(!drawn(cx), "`2` を打ってからは、まだ間が空いていない");
    pause(cx);
    let operator = hints(&view, cx).expect("the hints are shown");
    assert!(
        operator.contains(&row("d", "The whole line")),
        "{operator:?}"
    );
    // 待ちが変わったら、前のキーガイドを消して、間が空いてから次のキーガイドを出す
    keys(cx, "i");
    assert!(!drawn(cx));
    pause(cx);
    let objects = hints(&view, cx).expect("the hints are shown");
    assert!(objects.contains(&row("w", "Word")), "{objects:?}");
    assert!(
        !objects.contains(&row("d", "The whole line")),
        "{objects:?}"
    );
}

#[gpui_kit::test]
fn the_operator_hints_end_with_a_note(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", TEXT, |_| {});
    keys(cx, "y");
    pause(cx);
    let note = view.read_with(cx, |view, cx| {
        view.shown_key_guide(cx).and_then(|hints| hints.note)
    });
    assert_eq!(note, Some("Any other motion or text object works too"));
}

#[gpui_kit::test]
fn the_hints_are_shown_in_visual_mode(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", TEXT, |_| {});
    keys(cx, "jwvi");
    pause(cx);
    let shown = hints(&view, cx).expect("the hints are shown");
    assert!(shown.contains(&row("\" ' `", "Quoted string")), "{shown:?}");
    keys(cx, "\"");
    assert!(!drawn(cx));
    assert_eq!(mode(&view, cx), ModeKind::Visual);
    // 選んだだけ（待ちがない）なら出ない
    pause(cx);
    assert!(!drawn(cx));
}

#[gpui_kit::test]
fn nothing_is_shown_while_typing_text(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", TEXT, |_| {});
    keys(cx, "ig");
    pause(cx);
    assert_eq!(mode(&view, cx), ModeKind::Insert);
    assert_eq!(hints(&view, cx), None);
    assert!(!drawn(cx));
    assert!(text(&view, cx).starts_with("gfirst"));
}

#[gpui_kit::test]
fn nothing_is_shown_in_the_command_line_or_search(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", TEXT, |_| {});
    for prompt in ["/", ":"] {
        keys(cx, prompt);
        assert_eq!(mode(&view, cx), ModeKind::CommandLine);
        keys(cx, "g");
        pause(cx);
        assert_eq!(hints(&view, cx), None, "{prompt}");
        assert!(!drawn(cx), "{prompt}");
        keys(cx, "<esc>");
    }
}

/// 次の 1 文字なら何でもよい待ち（`f` `r`）と、回数だけのときはキーガイドに出すものがない
#[gpui_kit::test]
fn nothing_is_shown_when_any_character_can_follow(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", TEXT, |_| {});
    for prefix in ["f", "r", "3"] {
        keys(cx, prefix);
        pause(cx);
        assert_eq!(hints(&view, cx), None, "{prefix}");
        assert!(!drawn(cx), "{prefix}");
        keys(cx, "<esc>");
    }
}

#[gpui_kit::test]
fn the_setting_turns_the_hints_off(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", TEXT, |config| {
        config.vim.key_guide = false;
    });
    keys(cx, "g");
    pause(cx);
    assert_eq!(hints(&view, cx), None);
    assert!(!drawn(cx));
    // キーはふつうに効く
    keys(cx, "jgg");
    assert_eq!(super::text_cursor(&view, cx), 0);
}

#[gpui_kit::test]
fn nothing_is_shown_without_vim(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", TEXT, without_vim);
    keys(cx, "g");
    pause(cx);
    assert_eq!(hints(&view, cx), None);
    assert!(!drawn(cx));
}

/// 表表示では表のキーガイドを出す: `g` のあとは、表で受け付ける `gg` `gt` `gT` だけ（本文の Vim の `gu` などは出さない）。
/// 帯はステータスバーのすぐ上。次のキーで消える
#[gpui_kit::test]
fn pausing_after_g_in_the_table_view_shows_the_keys_the_table_takes(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    keys(cx, "jg");
    assert!(!drawn(cx), "打った直後は出さない");
    pause(cx);
    assert_eq!(
        hints(&view, cx),
        Some(vec![
            row("g", "Go to the first line"),
            row("t", "Next tab"),
            row("T", "Previous tab"),
        ])
    );
    render(cx);
    cx.update(|window, _| {
        let band = window.find(BAND_ID).bounds();
        let status_top = window.find(MODE_BADGE_ID).bounds().origin.y;
        let bottom = band.origin.y + band.size.height;
        assert!(
            (bottom - status_top).abs() <= gpui_kit::px(1.),
            "{band:?} {status_top:?}"
        );
    });
    keys(cx, "g");
    assert_eq!(hints(&view, cx), None);
    assert!(!drawn(cx));
    assert_eq!(super::cursor(&view, cx), (0, 0));
    // オペレータのあとの `g` も、表で受け付けるものだけ
    keys(cx, "dg");
    pause(cx);
    assert_eq!(
        hints(&view, cx),
        Some(vec![row("g", "Go to the first line")])
    );
}

/// 表表示でも、オペレータ（`d` `y` `c`）のあとで間が空くとキーガイドを出す（表の読み替えから作ったもの）。
/// 次のキーはそのまま効き、帯は消える
#[gpui_kit::test]
fn pausing_after_an_operator_in_the_table_view_shows_what_it_applies_to(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    keys(cx, "jd");
    assert!(!drawn(cx), "打った直後は出さない");
    pause(cx);
    let shown = hints(&view, cx).expect("the hints are shown");
    assert_eq!(shown.first(), Some(&row("d", "The whole row")), "{shown:?}");
    assert!(
        shown.contains(&row(
            "l w W e E",
            "The cell (with a count, more to the right)"
        )),
        "{shown:?}"
    );
    assert!(drawn(cx));
    keys(cx, "d");
    assert_eq!(hints(&view, cx), None);
    assert!(!drawn(cx));
    assert_eq!(text(&view, cx), "a,b,c\ng,h,i\nj,k,l\n");
}

/// 表表示でも、カーソルのセルの行が帯にかかるとき（いちばん下の行にいる）は、帯を上の端に出す
#[gpui_kit::test]
fn the_band_moves_to_the_top_when_it_would_cover_the_cursor_row_of_the_table(
    cx: &mut TestAppContext,
) {
    let (view, cx) = open(cx, "a.csv", &super::big(300, 3), table);
    keys(cx, "G");
    render(cx);
    keys(cx, "d");
    pause(cx);
    // 出す場所は、描いて帯の高さが分かってから決まる
    render(cx);
    render(cx);
    assert_eq!(super::cursor(&view, cx), (299, 0));
    cx.update(|window, _| {
        let band = window.find(BAND_ID).bounds();
        let cell = window.find(super::cell(299, 0)).bounds();
        assert!(band.bottom() <= cell.top(), "{band:?} {cell:?}");
        assert_eq!(band.size.width, window.viewport_size().width);
        let status_top = window.find(MODE_BADGE_ID).bounds().origin.y;
        assert!(cell.bottom() <= status_top, "{cell:?} {status_top:?}");
    });
    assert!(hints(&view, cx).is_some());
    assert_band_drawn_over_the_body(cx);
}

/// 表表示で本文の上に絞り込みのバーがあっても、上の端に出す帯はバーのすぐ下（表の上の端）に出て、表の上に描く
#[gpui_kit::test]
fn the_band_at_the_top_sits_just_below_the_filter_bar(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", &super::big(300, 3), table);
    // どの行にも `r` があるので、絞り込んでも全部の行が残る
    act(cx, OpenFilter);
    keys(cx, "r<enter>G");
    render(cx);
    assert_eq!(super::cursor(&view, cx), (299, 0));
    keys(cx, "d");
    pause(cx);
    render(cx);
    render(cx);
    cx.update(|window, _| {
        let band = window.find(BAND_ID).bounds();
        let cell = window.find(super::cell(299, 0)).bounds();
        assert!(band.bottom() <= cell.top(), "{band:?} {cell:?}");
        let pane = window.find(TABLE_ID).bounds();
        assert!(
            pane.top() > gpui_kit::px(0.),
            "表の上にバーがある: {pane:?}"
        );
        assert_eq!(band.top(), pane.top(), "{band:?} {pane:?}");
    });
    assert_band_drawn_over_the_body(cx);
}

/// フォーカスがほかへ移ったら（検索バーを開いた）消える
#[gpui_kit::test]
fn moving_the_focus_away_hides_the_hints(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", TEXT, |_| {});
    keys(cx, "g");
    pause(cx);
    assert!(drawn(cx));
    act(cx, OpenFind);
    assert!(!drawn(cx));
    assert_eq!(hints(&view, cx), None);
}

/// 帯はステータスバーのすぐ上に、ウインドウの幅いっぱいに重ねる（本文を動かさない）
#[gpui_kit::test]
fn the_band_sits_just_above_the_status_bar(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", TEXT, |_| {});
    render(cx);
    let editor_before = view.read_with(cx, |view, cx| view.editor.read(cx).visible_row_range());
    keys(cx, "g");
    pause(cx);
    render(cx);
    cx.update(|window, _| {
        let band = window.find(BAND_ID).bounds();
        let status_top = window.find(MODE_BADGE_ID).bounds().origin.y;
        let bottom = band.origin.y + band.size.height;
        assert!(
            (bottom - status_top).abs() <= gpui_kit::px(1.),
            "{band:?} {status_top:?}"
        );
        assert_eq!(band.origin.x, gpui_kit::px(0.));
        assert_eq!(band.size.width, window.viewport_size().width);
        assert!(band.size.height > gpui_kit::px(0.));
        assert!(band.origin.y > gpui_kit::px(0.), "{band:?}");
    });
    let editor_after = view.read_with(cx, |view, cx| view.editor.read(cx).visible_row_range());
    assert_eq!(
        editor_before, editor_after,
        "本文の見えている行は変わらない"
    );
    assert_band_drawn_over_the_body(cx);
}

/// カーソルの行が帯にかかるとき（画面のいちばん下の行にいる）は、帯を本文の上の端に出す（本文は動かさない）。
/// 上の端でも、帯は本文の上に描く（本文に隠れない）
#[gpui_kit::test]
fn the_band_moves_to_the_top_when_it_would_cover_the_cursor(cx: &mut TestAppContext) {
    let long = "line\n".repeat(300);
    let (view, cx) = open(cx, "a.txt", &long, |_| {});
    cursor_on_the_bottom_row(&view, cx);
    let rows_before = view.read_with(cx, |view, cx| view.editor.read(cx).visible_row_range());
    let caret_before = caret(&view, cx);
    keys(cx, "g");
    pause(cx);
    // 出す場所は、描いて帯の高さが分かってから決まる
    render(cx);
    render(cx);
    let caret = caret(&view, cx);
    assert_eq!(caret, caret_before, "カーソルの行の場所は変わらない");
    cx.update(|window, _| {
        let band = window.find(BAND_ID).bounds();
        assert!(band.bottom() <= caret.top(), "{band:?} {caret:?}");
        assert_eq!(band.size.width, window.viewport_size().width);
        let status_top = window.find(MODE_BADGE_ID).bounds().origin.y;
        assert!(caret.bottom() <= status_top, "{caret:?} {status_top:?}");
    });
    let rows_after = view.read_with(cx, |view, cx| view.editor.read(cx).visible_row_range());
    assert_eq!(rows_before, rows_after, "本文の見えている行は変わらない");
    assert!(hints(&view, cx).is_some());
    assert_band_drawn_over_the_body(cx);
}

/// 基本のキーの一覧も、カーソルが画面のいちばん下の行にあるときに（ステータスバーの案内を押して）開くと、本文の
/// 上の端に出て、本文の上に描く（実機で、上に置くと決まったまま見えなかったもの）
#[gpui_kit::test]
fn the_overview_at_the_top_is_drawn_over_the_body(cx: &mut TestAppContext) {
    let long = "line\n".repeat(300);
    let (view, cx) = open(cx, "a.txt", &long, |_| {});
    cursor_on_the_bottom_row(&view, cx);
    click_hint(cx);
    assert!(overview(&view, cx).is_some());
    render(cx);
    render(cx);
    let caret = caret(&view, cx);
    cx.update(|window, _| {
        let band = window.find(BAND_ID).bounds();
        assert!(band.bottom() <= caret.top(), "{band:?} {caret:?}");
    });
    assert_band_drawn_over_the_body(cx);
}

/// 本文の上にバー（検索バー）があっても、上の端に出す帯はバーのすぐ下（本文の上の端）に出て、本文の上に描く
#[gpui_kit::test]
fn the_band_at_the_top_sits_just_below_the_find_bar(cx: &mut TestAppContext) {
    let long = "line\n".repeat(300);
    let (view, cx) = open(cx, "a.txt", &long, |_| {});
    act(cx, OpenFind);
    // バーは開いたまま、本文へフォーカスを戻す（本文を押したのと同じ）
    cx.update(|window, cx| {
        let holder = view.read(cx).focus.holder.clone();
        window.focus(&holder, cx);
    });
    cx.run_until_parked();
    cursor_on_the_bottom_row(&view, cx);
    let state = view.read_with(cx, |view, _| view.find.machine().state());
    assert_eq!(state, BarState::Open);
    let first_row = view.read_with(cx, |view, cx| {
        view.editor
            .read(cx)
            .visible_row_range()
            .map(|rows| rows.start)
    });
    let first_row = caret_at(
        &view,
        cx,
        first_row.expect("rows are laid out") * "line\n".len(),
    );
    keys(cx, "<f1>");
    assert!(overview(&view, cx).is_some());
    render(cx);
    render(cx);
    let caret = caret(&view, cx);
    cx.update(|window, _| {
        let band = window.find(BAND_ID).bounds();
        assert!(band.bottom() <= caret.top(), "{band:?} {caret:?}");
        let bar_bottom = window.find(REPLACEMENT_ID).bounds().bottom();
        assert!(bar_bottom <= band.top(), "{band:?} {bar_bottom:?}");
        assert!(band.top() <= first_row.top(), "{band:?} {first_row:?}");
    });
    assert_band_drawn_over_the_body(cx);
}

/// 帯の場所は、帯の全体（上下の余白と枠線も）がカーソルの行にかかるかで決める: カーソルの行の下の端が、下に出した
/// 帯の上の余白に少しだけかかるときも、上の端に出す
#[gpui_kit::test]
fn the_band_moves_to_the_top_when_its_top_padding_would_cover_the_cursor(cx: &mut TestAppContext) {
    let line = "line\n";
    let (view, cx) = open(cx, "a.txt", &line.repeat(300), |_| {});
    // 下に出したときの帯の場所（カーソルは 1 行目で、帯にかからない）
    keys(cx, "<f1>");
    render(cx);
    render(cx);
    let band = cx.update(|window, _| window.find(BAND_ID).bounds());
    let window_size = cx.update(|window, _| window.viewport_size());
    keys(cx, "<f1>");
    // 帯にかかるいちばん上の行にカーソルを置く
    let rows = view.read_with(cx, |view, cx| view.editor.read(cx).visible_row_range());
    let row = rows
        .expect("rows are laid out")
        .find(|row| caret_at(&view, cx, row * line.len()).bottom() > band.top())
        .expect("a row reaches the band");
    keys(cx, &format!("{}G", row + 1));
    render(cx);
    let row_bounds = caret_at(&view, cx, row * line.len());
    assert_eq!(caret(&view, cx), row_bounds, "スクロールしていない");
    // ウインドウの高さを変えて、その行の下の端が帯の上の端から 2 px だけ帯にかかるようにする（帯の上の余白は 6 px）
    let overlap = gpui_kit::px(2.);
    let shift = row_bounds.bottom() - band.top() - overlap;
    cx.simulate_resize(gpui_kit::size(
        window_size.width,
        window_size.height + shift,
    ));
    render(cx);
    assert_eq!(caret(&view, cx), row_bounds, "本文は動かない");
    keys(cx, "<f1>");
    render(cx);
    render(cx);
    cx.update(|window, _| {
        let band = window.find(BAND_ID).bounds();
        assert!(band.bottom() <= row_bounds.top(), "{band:?} {row_bounds:?}");
    });
}

/// 出す帯の種類（基本のキーの一覧と、`g` のあとの待ちのキーガイド。高さが違う）
#[derive(Debug, Clone, Copy)]
enum BandKind {
    Overview,
    Pending,
}

impl BandKind {
    /// 帯を出し、出す場所が決まるまで描く
    fn open(self, cx: &mut VisualTestContext) {
        match self {
            Self::Overview => keys(cx, "<f1>"),
            Self::Pending => {
                keys(cx, "g");
                pause(cx);
            }
        }
        render(cx);
        render(cx);
    }

    fn close(self, cx: &mut VisualTestContext) {
        match self {
            Self::Overview => keys(cx, "<f1>"),
            Self::Pending => keys(cx, "<esc>"),
        }
    }
}

/// ウインドウの高さを 1 px ずつ変え、高さごとに、下に出す帯の上の端の前後の行へ 1 行ずつカーソルを置いて
/// 帯を出す。どの高さ・どの行でも、帯はカーソルの行に重ならない（下に出すとかかる行なら、上の端に出る）。
/// 行の下の端と帯の上の端の重なり方は、高さを 1 行分変えると一巡するので、1 行分を総当たりする。
/// 帯の種類（高さ）ごとに確かめる。
///
/// 帯が本文の半分で切られない高さで確かめる（切られる低いウインドウは
/// [`a_tall_band_in_a_low_window_is_cut_to_half_the_body_and_scrolls`]）
#[gpui_kit::test]
fn the_band_never_covers_the_cursor_row_whatever_the_window_height(cx: &mut TestAppContext) {
    let line = "line\n";
    let (view, cx) = open(cx, "a.txt", &line.repeat(300), |_| {});
    let width = cx.update(|window, _| window.viewport_size().width);
    let line_height = caret_at(&view, cx, 0).size.height;
    let base = gpui_kit::px(720.);
    let status_top = |cx: &mut VisualTestContext| {
        cx.update(|window, _| window.find(MODE_BADGE_ID).bounds().top())
    };
    let (mut above, mut covered) = (0, 0);
    for kind in [BandKind::Overview, BandKind::Pending] {
        // 下に出したときの帯の高さ（カーソルは 1 行目で、帯にかからない）。帯の下の端はステータスバーに付く
        cx.simulate_resize(gpui_kit::size(width, base));
        keys(cx, "gg");
        kind.open(cx);
        let band = cx.update(|window, _| window.find(BAND_ID).bounds());
        assert!(
            band.size.height * 2. < band.bottom(),
            "{kind:?}: 帯 {band:?} が本文の半分より高い"
        );
        let from_status = status_top(cx) - band.top();
        kind.close(cx);
        let mut extra = gpui_kit::px(0.);
        while extra <= line_height {
            let height = base + extra;
            cx.simulate_resize(gpui_kit::size(width, height));
            keys(cx, "gg");
            render(cx);
            let band_top = status_top(cx) - from_status;
            // 下に出す帯の上の端から 1 行の高さより近い行
            let rows = view.read_with(cx, |view, cx| view.editor.read(cx).visible_row_range());
            let near: Vec<usize> = rows
                .expect("rows are laid out")
                .filter(|row| {
                    let row = caret_at(&view, cx, row * line.len());
                    row.bottom() > band_top - line_height && row.top() < band_top + line_height
                })
                .collect();
            assert!(!near.is_empty(), "{height:?} {kind:?}: {band_top:?}");
            for row in near {
                keys(cx, &format!("{}G", row + 1));
                // 帯は本文を動かさないので、カーソルの行の場所は帯を出してから読んでよい
                kind.open(cx);
                let caret = caret(&view, cx);
                if caret.bottom() > band_top {
                    covered += 1;
                } else {
                    above += 1;
                }
                let band = cx.update(|window, _| window.find(BAND_ID).bounds());
                assert!(
                    band.bottom() <= caret.top() || caret.bottom() <= band.top(),
                    "高さ {height:?}・{kind:?}・{} 行目: 帯 {band:?} がカーソルの行 {caret:?} に重なる",
                    row + 1
                );
                kind.close(cx);
            }
            extra += gpui_kit::px(1.);
        }
        assert!(!drawn(cx), "{kind:?} が閉じない");
    }
    // 下に出すとかかる行も、かからない行も確かめた
    assert!(above > 0 && covered > 0, "{above} {covered}");
}

/// 低いウインドウでは、帯は本文から 1 行を除いた半分の高さまでにして（収まらない所は帯の中でスクロール）、どの行に
/// カーソルがあっても、上か下のどちらかの端の帯はカーソルの行にかからない
#[gpui_kit::test]
fn a_tall_band_in_a_low_window_is_cut_to_half_the_body_and_scrolls(cx: &mut TestAppContext) {
    let line = "line\n";
    let (view, cx) = open(cx, "a.txt", &line.repeat(300), |_| {});
    let width = cx.update(|window, _| window.viewport_size().width);
    let line_height = caret_at(&view, cx, 0).size.height;
    cx.simulate_resize(gpui_kit::size(width, gpui_kit::px(260.)));
    keys(cx, "gg");
    keys(cx, "<f1>");
    let band = cx.update(|window, _| window.find(BAND_ID).bounds());
    let body = cx.update(|window, _| window.find(MODE_BADGE_ID).bounds().top());
    assert!(
        band.size.height * 2. <= body - line_height + gpui_kit::px(1.),
        "帯 {band:?} が本文 {body:?} から 1 行を除いた半分より高い"
    );
    // 帯の上でホイールを回すと、帯の中だけが流れる（下の本文は流れない）
    let scrolled = |view: &Entity<DocumentView>, cx: &mut VisualTestContext| {
        view.read_with(cx, |view, _| view.key_guide.scroll.offset().y)
    };
    let first_row = |view: &Entity<DocumentView>, cx: &mut VisualTestContext| {
        view.read_with(cx, |view, cx| {
            view.editor
                .read(cx)
                .visible_row_range()
                .map(|rows| rows.start)
        })
    };
    assert_eq!(scrolled(&view, cx), gpui_kit::px(0.));
    let top = first_row(&view, cx);
    cx.simulate_event(gpui_kit::ScrollEvent {
        position: band.center(),
        delta: gpui_kit::ScrollDelta::Lines(gpui_kit::point(0., -3.)),
        ..Default::default()
    });
    render(cx);
    assert!(scrolled(&view, cx) < gpui_kit::px(0.), "帯の中が流れない");
    assert_eq!(first_row(&view, cx), top, "本文も流れた");
    keys(cx, "<f1>");
    let rows = view.read_with(cx, |view, cx| view.editor.read(cx).visible_row_range());
    for row in rows.expect("rows are laid out") {
        keys(cx, &format!("{}G", row + 1));
        keys(cx, "<f1>");
        let caret = caret(&view, cx);
        let band = cx.update(|window, _| window.find(BAND_ID).bounds());
        assert!(
            band.bottom() <= caret.top() || caret.bottom() <= band.top(),
            "{} 行目: 帯 {band:?} がカーソルの行 {caret:?} に重なる",
            row + 1
        );
        // 開き直した帯は頭から見せる
        assert_eq!(scrolled(&view, cx), gpui_kit::px(0.));
        keys(cx, "<f1>");
    }
}

/// 帯の中は段組み: 幅があれば横に並べ、狭ければ段を増やす（はみ出さない）
#[gpui_kit::test]
fn the_entries_flow_into_as_many_columns_as_fit(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", TEXT, |_| {});
    keys(cx, "g");
    pause(cx);
    let count = hints(&view, cx).expect("the hints are shown").len();
    let band = |cx: &mut VisualTestContext| {
        render(cx);
        cx.update(|window, _| {
            let band = window.find(BAND_ID).bounds();
            assert_eq!(band.size.width, window.viewport_size().width);
            band.size.height
        })
    };
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(1200.), gpui_kit::px(800.)));
    let wide = band(cx);
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(320.), gpui_kit::px(800.)));
    let narrow = band(cx);
    assert!(wide < narrow, "{wide:?} {narrow:?}");
    // 広ければ 1 行に 1 つではない（1 つの高さは 16 px より大きい）
    assert!(count >= 12, "{count}");
    assert!(wide < gpui_kit::px(16. * 12.), "{wide:?}");
    // 狭くても、キーガイドは出たまま（待ちは変わっていない）
    assert_eq!(hints(&view, cx).map(|shown| shown.len()), Some(count));
}

/// レジスタの待ちでは、中身のあるレジスタを中身つきで出す（表はそのあとに残る）
#[gpui_kit::test]
fn pausing_after_a_quote_shows_the_registers_with_their_contents(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", TEXT, |_| {});
    keys(cx, "\"");
    pause(cx);
    // ファイルの名前（`"%`。読むだけのレジスタ）はいつも出る
    let file = view.read_with(cx, |view, _| {
        view.path().map(|path| path.display().to_string())
    });
    let file = file.expect("a file");
    assert_eq!(
        contents(&view, cx),
        [('%', file.clone())],
        "何も入れていなければファイルの名前と表だけ"
    );
    assert!(drawn(cx));
    keys(cx, "ayy");
    assert_eq!(hints(&view, cx), None);
    keys(cx, "\"");
    assert!(!drawn(cx), "打った直後は出さない");
    pause(cx);
    let first = "first line↵".to_string();
    assert_eq!(
        contents(&view, cx),
        [('"', first.clone()), ('a', first), ('%', file)]
    );
    let table = hints(&view, cx).expect("the hints are shown");
    assert!(table.contains(&row("a-z", "Named register")), "{table:?}");
    assert!(drawn(cx));
    // 出ている行のキーを打てば、そのレジスタが選ばれる
    keys(cx, "ap");
    assert_eq!(text(&view, cx), format!("first line\n{TEXT}"));
}

/// 印の待ちでは、置いてある印を行番号とその行の先頭つきで出す（今のテキストから読む）
#[gpui_kit::test]
fn pausing_after_an_apostrophe_shows_the_marks_with_their_lines(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", TEXT, |_| {});
    keys(cx, "jmagg'");
    pause(cx);
    assert_eq!(
        contents(&view, cx),
        [
            ('\'', "2: second \"quoted\" line".to_string()),
            ('a', "2: second \"quoted\" line".to_string()),
        ]
    );
    assert!(drawn(cx));
    keys(cx, "a");
    assert_eq!(super::text_cursor(&view, cx), "first line\n".len());
    // 行を書き換えたら、出るのは書き換えたあとの行
    keys(cx, "ggxj0Dix<esc>`");
    pause(cx);
    let shown = contents(&view, cx);
    assert!(shown.contains(&('a', "2: x".to_string())), "{shown:?}");
}

/// マクロの待ちでは、記録したマクロを打ったキーの並びで出す
#[gpui_kit::test]
fn pausing_after_an_at_sign_shows_the_recorded_macros(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", TEXT, |_| {});
    keys(cx, "qaxjq@");
    pause(cx);
    assert_eq!(contents(&view, cx), [('a', "xj".to_string())]);
    assert!(drawn(cx));
}

// MARK: 基本のキーの一覧（F1・`<Leader>?`）

/// 出している基本のキーの一覧の段（見出しと、キーの並び）。一覧を出していなければ `None`
fn overview(
    view: &Entity<DocumentView>,
    cx: &mut VisualTestContext,
) -> Option<Vec<(&'static str, Vec<String>)>> {
    view.read_with(cx, |view, cx| {
        let guide = view.shown_key_guide(cx)?;
        let sections = guide.sections.iter().map(|section| {
            let keys = section.entries.iter().map(|entry| entry.keys.to_string());
            (section.title, keys.collect())
        });
        Some(sections.collect::<Vec<_>>()).filter(|sections| !sections.is_empty())
    })
}

/// 段の見出しの並び
fn titles(sections: &[(&'static str, Vec<String>)]) -> Vec<&'static str> {
    sections.iter().map(|(title, _)| *title).collect()
}

/// 見出しの段のキーの並び
fn section_keys(sections: &[(&'static str, Vec<String>)], title: &str) -> Vec<String> {
    sections
        .iter()
        .find(|(shown, _)| *shown == title)
        .map_or_default(|(_, keys)| keys.clone())
}

/// F1 で、間を空けずに基本のキーの一覧を出す（見出しつきの段。`<Leader>` の段は設定のキー）。もう一度 F1 で閉じる。
/// テキストは変わらない
#[gpui_kit::test]
fn f1_opens_the_overview_right_away_and_f1_closes_it(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", TEXT, |_| {});
    keys(cx, "<f1>");
    let sections = overview(&view, cx).expect("the overview is shown");
    assert_eq!(
        titles(&sections),
        [
            "Move",
            "Edit",
            "Select and search",
            "<Leader> (app commands)"
        ]
    );
    assert!(
        section_keys(&sections, "Move").contains(&"h j k l".to_string()),
        "{sections:?}"
    );
    let leader = section_keys(&sections, "<Leader> (app commands)");
    assert!(leader.contains(&"Space ?".to_string()), "{leader:?}");
    assert!(drawn(cx), "間を空けずに出す");
    // 時間がたっても出たまま
    pause(cx);
    assert!(drawn(cx));
    keys(cx, "<f1>");
    assert_eq!(overview(&view, cx), None);
    assert!(!drawn(cx));
    assert_eq!(text(&view, cx), TEXT);
    assert_eq!(mode(&view, cx), ModeKind::Normal);
}

/// `<Leader>?` でも開く（`?` は後ろ向きの検索のまま。`<Leader>` のあとだけ一覧になる）
#[gpui_kit::test]
fn leader_and_question_mark_open_the_overview(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", TEXT, |_| {});
    keys(cx, " ?");
    assert!(overview(&view, cx).is_some());
    assert_eq!(mode(&view, cx), ModeKind::Normal);
    assert!(drawn(cx));
    keys(cx, "<esc>?");
    assert_eq!(mode(&view, cx), ModeKind::CommandLine, "`?` だけなら検索");
    assert_eq!(overview(&view, cx), None);
}

/// 一覧を出している間の `<Leader>?` は閉じる（`<Leader>` のキーで閉じたあと、`?` で開き直さない。macOS の
/// ステータスバーの案内 `Space ?` で開いた一覧を、同じキーで閉じられる）。F1 で開いた一覧も同じ。閉じたあとの
/// `<Leader>?` はまた開く
#[gpui_kit::test]
fn leader_and_question_mark_close_the_overview(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", TEXT, |_| {});
    keys(cx, " ?");
    assert!(overview(&view, cx).is_some());
    keys(cx, " ?");
    assert_eq!(overview(&view, cx), None);
    assert!(!drawn(cx));
    assert_eq!(mode(&view, cx), ModeKind::Normal);
    keys(cx, " ?");
    assert!(overview(&view, cx).is_some(), "閉じたあとはまた開く");
    keys(cx, "<f1><f1> ?");
    assert_eq!(overview(&view, cx), None);
    assert_eq!(text(&view, cx), TEXT);
}

/// `<Leader>` と、一覧を開くキーを設定で変えていても、一覧を出している間にそのキーで閉じる
#[gpui_kit::test]
fn the_leader_keys_of_the_settings_also_close_the_overview(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", TEXT, |config| {
        config.vim.leader = Some(VimKey::Char(','));
        config.keys.leader.insert('?', None);
        config
            .keys
            .leader
            .insert('h', Some(CommandId::ToggleKeyGuide));
    });
    keys(cx, ",h");
    assert!(overview(&view, cx).is_some());
    keys(cx, ",h");
    assert_eq!(overview(&view, cx), None);
    assert!(!drawn(cx));
}

/// 一覧を出している間に `<Leader>` のあとほかのキーを打てば、今までどおり閉じてそのコマンドが走る（`<Leader>/` で
/// 検索バーが開く）。割り当てのないキーで終えても閉じ、そのあとの `<Leader>?` は一覧を開く
#[gpui_kit::test]
fn other_keys_after_the_leader_close_the_overview_and_run(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", TEXT, |_| {});
    keys(cx, "<f1> x");
    assert_eq!(overview(&view, cx), None);
    assert_eq!(
        text(&view, cx),
        TEXT,
        "割り当てのないキーは打ちかけごと捨てる"
    );
    keys(cx, " ?");
    assert!(overview(&view, cx).is_some());
    keys(cx, " /");
    assert_eq!(overview(&view, cx), None);
    let state = view.read_with(cx, |view, _| view.find.machine().state());
    assert_eq!(state, BarState::Open);
}

/// Esc は一覧を閉じるだけ（Visual のまま）。ほかのキーは、閉じてからそのまま効く
#[gpui_kit::test]
fn escape_only_closes_the_overview_and_other_keys_still_work(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", TEXT, |_| {});
    keys(cx, "v<f1>");
    assert!(overview(&view, cx).is_some());
    keys(cx, "<esc>");
    assert_eq!(overview(&view, cx), None);
    assert!(!drawn(cx));
    assert_eq!(mode(&view, cx), ModeKind::Visual, "Esc は一覧を閉じるだけ");
    keys(cx, "<esc><f1>j");
    assert_eq!(overview(&view, cx), None);
    assert!(!drawn(cx));
    assert_eq!(
        super::text_cursor(&view, cx),
        "first line\n".len(),
        "j は効く"
    );
    // 続きのキーを待つキーなら、待ちのキーガイドがいつもどおり出る
    keys(cx, "<f1>g");
    assert_eq!(overview(&view, cx), None);
    pause(cx);
    let shown = hints(&view, cx).expect("the hints are shown");
    assert!(
        shown.contains(&row("g", "Go to the first line")),
        "{shown:?}"
    );
}

/// 一覧を閉じたキーは打ったキー（入力）なので、debug の行には書かず、trace の行にだけ書く
#[gpui_kit::test]
fn the_key_that_closed_the_overview_is_logged_only_at_trace(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", TEXT, |_| {});
    keys(cx, "<f1>");
    assert!(overview(&view, cx).is_some());
    let lines = crate::test_support::capture_log(|| keys(cx, "j"));
    let closed: Vec<_> = lines
        .iter()
        .filter(|line| line.text.starts_with("key_guide.overview_closed by=key "))
        .map(|line| (line.level, line.text.as_str()))
        .collect();
    assert_eq!(
        closed,
        [
            (
                log::Level::Debug,
                "key_guide.overview_closed by=key used_up=false"
            ),
            (
                log::Level::Trace,
                "key_guide.overview_closed by=key key=j used_up=false"
            ),
        ]
    );
}

/// 表表示では、表で効くキーの一覧を出す。ほかのキーは閉じてから表で効く
#[gpui_kit::test]
fn the_overview_in_the_table_view_lists_the_table_keys(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    keys(cx, "<f1>");
    let sections = overview(&view, cx).expect("the overview is shown");
    assert_eq!(
        section_keys(&sections, "Select and search"),
        ["v V", "/", "n N", ":"]
    );
    assert!(drawn(cx));
    keys(cx, "j");
    assert_eq!(overview(&view, cx), None);
    assert!(!drawn(cx));
    assert_eq!(super::cursor(&view, cx), (1, 0));
}

/// 表表示でも、一覧を出している間の `<Leader>?` は閉じる
#[gpui_kit::test]
fn leader_and_question_mark_close_the_overview_in_the_table_view(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    keys(cx, " ?");
    assert!(overview(&view, cx).is_some());
    keys(cx, " ?");
    assert_eq!(overview(&view, cx), None);
    assert!(!drawn(cx));
}

/// 設定でキーガイドを切っていても、F1 の一覧は出す（開くと頼まれたもの）
#[gpui_kit::test]
fn the_overview_opens_even_with_the_key_guide_setting_off(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", TEXT, |config| {
        config.vim.key_guide = false;
    });
    keys(cx, "<f1>");
    assert!(overview(&view, cx).is_some());
    assert!(drawn(cx));
}

/// Vim を使っていなければ開かない
#[gpui_kit::test]
fn the_overview_needs_vim(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", TEXT, without_vim);
    keys(cx, "<f1>");
    assert_eq!(overview(&view, cx), None);
    assert!(!drawn(cx));
}

/// フォーカスがほかへ移ったら（検索バーを開いた）閉じる
#[gpui_kit::test]
fn moving_the_focus_away_closes_the_overview(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", TEXT, |_| {});
    keys(cx, "<f1>");
    assert!(drawn(cx));
    act(cx, OpenFind);
    assert_eq!(overview(&view, cx), None);
    assert!(!drawn(cx));
}

// MARK: ステータスバーの案内

/// ステータスバーの右端の案内に出しているキー（案内を描いていなければ `None`）
fn hint(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> Option<String> {
    render(cx);
    let drawn = cx.update(|window, _| window.try_find(KEY_GUIDE_HINT_ID).is_some());
    let keys = cx.update(|window, cx| view.read(cx).key_guide_hint(window));
    assert_eq!(drawn, keys.is_some(), "描くのはキーがあるときだけ");
    keys
}

/// ステータスバーの右端の案内を押す（押したあとの後回しの処理も済ませる）
fn click_hint(cx: &mut VisualTestContext) {
    cx.update(|window, cx| window.click(KEY_GUIDE_HINT_ID, cx));
    cx.run_until_parked();
}

/// 右端の案内は、どちらの OS も `Space ?`（F1 も効くが見せない）。押しても一覧を開き、もう一度押すと閉じる
#[gpui_kit::test]
fn the_status_bar_shows_the_key_and_a_click_opens_the_overview(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", TEXT, |_| {});
    assert_eq!(hint(&view, cx).as_deref(), Some("Space ?"));
    click_hint(cx);
    assert!(overview(&view, cx).is_some());
    assert!(drawn(cx));
    click_hint(cx);
    assert_eq!(overview(&view, cx), None);
    assert!(!drawn(cx));
    // 押したあとも本文のキーが効く
    keys(cx, "j");
    assert_eq!(super::text_cursor(&view, cx), "first line\n".len());
}

/// 割り当てを変えたら、変えたキーを出す（F1 を外すと `<Leader>` のキー。`<Leader>` も変えたらそのキー）
#[gpui_kit::test]
fn the_status_bar_shows_the_leader_of_the_settings_without_f1(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", TEXT, |config| {
        config
            .keys
            .shortcuts
            .insert(CommandId::ToggleKeyGuide, Vec::new());
        config.vim.leader = Some(VimKey::Char(','));
    });
    assert_eq!(hint(&view, cx).as_deref(), Some(", ?"));
}

/// `<Leader>` から外して F1 を F2 にすると、F2 を出す
#[gpui_kit::test]
fn the_status_bar_shows_the_shortcut_of_the_settings(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", TEXT, |config| {
        let f2 = ShortcutKey::parse("f2").expect("a key");
        config
            .keys
            .shortcuts
            .insert(CommandId::ToggleKeyGuide, vec![f2]);
        config.keys.leader.insert('?', None);
    });
    assert_eq!(hint(&view, cx).as_deref(), Some("F2"));
}

/// 開くキーがなければ、案内を出さない
#[gpui_kit::test]
fn the_status_bar_hint_needs_a_key(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", TEXT, |config| {
        config
            .keys
            .shortcuts
            .insert(CommandId::ToggleKeyGuide, Vec::new());
        config.keys.leader.insert('?', None);
    });
    assert_eq!(hint(&view, cx), None);
}

/// Vim を使っていなければ出さない（一覧は Vim のキーの一覧なので）
#[gpui_kit::test]
fn the_status_bar_hint_needs_vim(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", TEXT, without_vim);
    assert_eq!(hint(&view, cx), None);
}

/// 右端の案内は、左下のモード表示と同じく高さいっぱいに塗った箱で、右端に付ける。色は配色で決まる 1 色で、
/// モードを替えても変わらない
#[gpui_kit::test]
fn the_status_bar_hint_is_a_block_at_the_right_end_in_one_color(cx: &mut TestAppContext) {
    let (_view, cx) = open(cx, "a.txt", TEXT, |_| {});
    let badge = cx
        .update(|_, cx| crate::theme::key_guide_badge(cx))
        .expect("the theme is applied");
    let fill = Background::from(Hsla::from(rgb(badge.background.to_u32())));
    for typed in ["", "i", "<esc>v"] {
        keys(cx, typed);
        render(cx);
        cx.update(|window, _| {
            let hint = window.find(KEY_GUIDE_HINT_ID).bounds();
            let mode = window.find(MODE_BADGE_ID).bounds();
            assert_eq!(hint.right(), window.viewport_size().width, "{typed}");
            assert_eq!(
                (hint.top(), hint.bottom()),
                (mode.top(), mode.bottom()),
                "{typed}"
            );
            // 描く前に画素へ寄せるので、1 画素までのずれは同じ所とみなす
            let scaled = hint.scale(window.scale_factor());
            let near = |a: ScaledPixels, b: ScaledPixels| (a.0 - b.0).abs() <= 1.;
            let painted = window.painted_quads().iter().any(|quad| {
                quad.background == fill
                    && near(quad.bounds.left(), scaled.left())
                    && near(quad.bounds.right(), scaled.right())
                    && near(quad.bounds.top(), scaled.top())
                    && near(quad.bounds.bottom(), scaled.bottom())
            });
            assert!(painted, "{typed}: {hint:?}");
        });
    }
}

// MARK: Markdown のプレビュー

/// プレビューで見せる Markdown
const NOTES: &str = "# Title\n\nSome *text*.\n";

/// プレビューの一覧の段の見出し（キーの台帳の見出しと同じ）
const PREVIEW_TITLE: &str = "Markdown preview";

/// Markdown のタブを開いて、プレビューにする
fn open_preview<'a>(
    cx: &'a mut TestAppContext,
    text: &str,
    configure: impl FnOnce(&mut zz_core::config::AppConfig),
) -> (Entity<DocumentView>, &'a mut VisualTestContext) {
    let (view, cx) = open(cx, "a.md", text, configure);
    act(cx, crate::actions::TogglePreview);
    assert!(previews(&view, cx));
    (view, cx)
}

fn previews(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> bool {
    view.read_with(cx, |view, _| view.shows_preview())
}

/// プレビューでは、`?` でプレビューのキーの一覧（キーの台帳と同じ表）を出し、もう一度 `?` で閉じる（閉じてから
/// 開き直さない）。F1 でも開き、Esc は閉じるだけでプレビューのまま
#[gpui_kit::test]
fn question_mark_in_the_preview_toggles_the_preview_keys(cx: &mut TestAppContext) {
    let (view, cx) = open_preview(cx, NOTES, |_| {});
    keys(cx, "?");
    let sections = overview(&view, cx).expect("the overview is shown");
    assert_eq!(titles(&sections), [PREVIEW_TITLE]);
    let listed = section_keys(&sections, PREVIEW_TITLE);
    let ledger: Vec<String> = zz_core::app::preview::KEYS
        .iter()
        .map(|row| row.names().join(" "))
        .collect();
    assert_eq!(listed, ledger);
    // 表から作った期待値だけでは、表の書き方を壊しても一緒に変わるので、決まった文字列でも確かめる
    assert_eq!(listed.first().map(String::as_str), Some("j k Down Up"));
    assert!(listed.iter().any(|keys| keys == "gg Home"), "{listed:?}");
    assert!(listed.iter().any(|keys| keys == "G End"), "{listed:?}");
    assert!(drawn(cx));
    keys(cx, "?");
    assert_eq!(overview(&view, cx), None, "? で閉じ、開き直さない");
    assert!(!drawn(cx));
    keys(cx, "<f1>");
    assert!(overview(&view, cx).is_some());
    keys(cx, "<f1>");
    assert_eq!(overview(&view, cx), None);
    keys(cx, "<f1><esc>");
    assert_eq!(overview(&view, cx), None);
    assert!(previews(&view, cx), "Esc は一覧を閉じるだけ");
    assert_eq!(text(&view, cx), NOTES);
}

/// 一覧を出している間のほかのキーは、閉じてからプレビューのキーとして効く（`q` でテキストに戻る）
#[gpui_kit::test]
fn other_keys_close_the_preview_overview_and_still_work(cx: &mut TestAppContext) {
    let (view, cx) = open_preview(cx, NOTES, |_| {});
    keys(cx, "?");
    assert!(overview(&view, cx).is_some());
    keys(cx, "q");
    assert_eq!(overview(&view, cx), None);
    assert!(!previews(&view, cx), "q はいつもどおり効く");
}

/// プレビューの `g` のあとに打てるキー（`gg` と `gs` の続き）
fn preview_after_g() -> Vec<(String, &'static str)> {
    vec![
        row("g", "Go to the top"),
        row(
            "s",
            "Jump to a place on the screen: type its first characters, then its label",
        ),
    ]
}

/// プレビューの `g` のあとで間が空くと、テキストと同じく待ちのキーガイドを出す（`gg` と `gs` の続き）。続けて
/// `g` を打てば消える
#[gpui_kit::test]
fn pausing_after_g_in_the_preview_shows_gg(cx: &mut TestAppContext) {
    let (view, cx) = open_preview(cx, NOTES, |_| {});
    keys(cx, "g");
    assert!(!drawn(cx), "打った直後は出さない");
    pause(cx);
    assert_eq!(hints(&view, cx), Some(preview_after_g()));
    assert!(drawn(cx));
    keys(cx, "g");
    assert_eq!(hints(&view, cx), None);
    assert!(!drawn(cx));
}

/// 設定 `vim.label_jump` を切ると、プレビューの一覧にも `g` の待ちにも `gs` の行を出さない（テキストと同じ）
#[gpui_kit::test]
fn the_preview_key_guide_leaves_out_gs_when_label_jump_is_off(cx: &mut TestAppContext) {
    let (view, cx) = open_preview(cx, NOTES, |config| config.vim.label_jump = false);
    keys(cx, "?");
    let sections = overview(&view, cx).expect("the overview is shown");
    let listed = section_keys(&sections, PREVIEW_TITLE);
    assert!(!listed.iter().any(|keys| keys == "gs"), "{listed:?}");
    assert!(listed.iter().any(|keys| keys == "gg Home"), "{listed:?}");
    keys(cx, "<esc>g");
    pause(cx);
    assert_eq!(hints(&view, cx), Some(vec![row("g", "Go to the top")]));
}

/// 設定でキーガイドを切ると、プレビューの `g` の待ちでも出さない（一覧は頼まれたものなので出す）
#[gpui_kit::test]
fn the_setting_turns_the_preview_hints_off(cx: &mut TestAppContext) {
    let (view, cx) = open_preview(cx, NOTES, |config| config.vim.key_guide = false);
    keys(cx, "g");
    pause(cx);
    assert_eq!(hints(&view, cx), None);
    assert!(!drawn(cx));
    keys(cx, "<esc>?");
    assert!(overview(&view, cx).is_some());
}

/// プレビューのキーは Vim を使わないときも同じなので、キーガイドも Vim なしで出す（一覧・`g` の待ち・案内）
#[gpui_kit::test]
fn the_preview_key_guide_works_without_vim(cx: &mut TestAppContext) {
    let (view, cx) = open_preview(cx, NOTES, without_vim);
    assert!(hint(&view, cx).is_some());
    keys(cx, "?");
    let sections = overview(&view, cx).expect("the overview is shown");
    assert_eq!(titles(&sections), [PREVIEW_TITLE]);
    keys(cx, "<esc>g");
    pause(cx);
    assert_eq!(hints(&view, cx), Some(preview_after_g()));
    // テキストに戻れば、今までどおり出さない
    keys(cx, "<esc>q");
    assert!(!previews(&view, cx));
    assert_eq!(hint(&view, cx), None);
    keys(cx, "<f1>");
    assert_eq!(overview(&view, cx), None);
}

/// プレビューの文字をマウスで選んで、フォーカスがプレビューの中にあっても `?` で開く
#[gpui_kit::test]
fn question_mark_opens_the_overview_with_the_focus_inside_the_preview(cx: &mut TestAppContext) {
    let (view, cx) = open_preview(cx, NOTES, |_| {});
    cx.update(|window, cx| {
        let super::super::Body::Preview(pane) = &view.read(cx).body else {
            unreachable!("プレビューで見せていない");
        };
        let inside = pane.read(cx).inner_focus_handle(cx);
        window.focus(&inside, cx);
    });
    cx.run_until_parked();
    keys(cx, "?");
    assert!(overview(&view, cx).is_some());
    assert!(drawn(cx));
}

/// プレビューにはカーソルがないので、帯はいつもステータスバーのすぐ上に出す（下に隠したエディタのカーソルが
/// 画面のいちばん下の行にあっても）。帯はプレビューの上に描く
#[gpui_kit::test]
fn the_band_in_the_preview_sits_just_above_the_status_bar(cx: &mut TestAppContext) {
    let long = "line\n\n".repeat(150);
    let (view, cx) = open(cx, "a.md", &long, |_| {});
    cursor_on_the_bottom_row(&view, cx);
    act(cx, crate::actions::TogglePreview);
    assert!(previews(&view, cx));
    keys(cx, "?");
    // 出す場所は、描いて帯の高さが分かってから決まる
    render(cx);
    render(cx);
    cx.update(|window, _| {
        let band = window.find(BAND_ID).bounds();
        let status_top = window.find(MODE_BADGE_ID).bounds().origin.y;
        assert!(
            (band.bottom() - status_top).abs() <= gpui_kit::px(1.),
            "{band:?} {status_top:?}"
        );
    });
    assert_band_drawn_over_the_body(cx);
}

/// プレビューでも `<Leader>` はテキストと同じなので、案内は `Space ?`。押すとプレビューのキーの一覧を開く
#[gpui_kit::test]
fn the_status_bar_in_the_preview_shows_the_leader_key(cx: &mut TestAppContext) {
    let (view, cx) = open_preview(cx, NOTES, |_| {});
    assert_eq!(hint(&view, cx).as_deref(), Some("Space ?"));
    click_hint(cx);
    let sections = overview(&view, cx).expect("the overview is shown");
    assert_eq!(titles(&sections), [PREVIEW_TITLE]);
}

/// `<Leader>?` に何も割り当てていなければ、プレビューの案内はプレビューの `?`（テキストでは出さない）
#[gpui_kit::test]
fn the_status_bar_in_the_preview_shows_the_question_mark_without_the_leader_key(
    cx: &mut TestAppContext,
) {
    let (view, cx) = open_preview(cx, NOTES, |config| {
        config
            .keys
            .shortcuts
            .insert(CommandId::ToggleKeyGuide, Vec::new());
        config.keys.leader.insert('?', None);
    });
    assert_eq!(hint(&view, cx).as_deref(), Some("?"));
    keys(cx, "q");
    assert_eq!(hint(&view, cx).as_deref(), None);
}

/// プレビューの `<Leader>?` でプレビューのキーの一覧を開き、もう 1 度の `<Leader>?` で閉じる（Vim を使わないときも）。
/// `<Leader>` を打つとテキストと同じ `<Leader>` のキーガイドを出す
#[gpui_kit::test]
fn leader_question_mark_toggles_the_overview_in_the_preview(cx: &mut TestAppContext) {
    for vim in [true, false] {
        let (view, cx) = open_preview(cx, NOTES, |config| {
            if !vim {
                super::without_vim(config);
            }
        });
        keys(cx, "<space>?");
        let sections = overview(&view, cx).expect("the overview is shown");
        assert_eq!(titles(&sections), [PREVIEW_TITLE], "vim {vim}");
        keys(cx, "<space>?");
        assert!(overview(&view, cx).is_none(), "vim {vim}");
        keys(cx, "<space>");
        let waiting = view.read_with(cx, |view, cx| {
            let super::super::Body::Preview(pane) = &view.body else {
                unreachable!("プレビューで見せていない");
            };
            pane.read(cx).keys().waiting()
        });
        assert_eq!(waiting, Some(Waiting::Leader(Place::Normal)), "vim {vim}");
        keys(cx, "<escape>");
    }
}

/// 一覧を出したまま、キーを通らない切り替え（macOS のメニューバーの「Toggle Markdown Preview」）でテキストと
/// プレビューを行き来したら、一覧は閉じる（前の本文での置き場所のまま残って、プレビューの頭や、テキストの
/// 末尾の行のカーソルを隠さない）
#[gpui_kit::test]
fn switching_between_the_text_and_the_preview_without_keys_closes_the_overview(
    cx: &mut TestAppContext,
) {
    let (view, cx) = open(cx, "a.md", NOTES, |_| {});
    keys(cx, "<f1>");
    assert!(overview(&view, cx).is_some());
    act(cx, crate::actions::TogglePreview);
    assert!(previews(&view, cx));
    assert_eq!(overview(&view, cx), None);
    keys(cx, "?");
    assert!(overview(&view, cx).is_some());
    act(cx, crate::actions::TogglePreview);
    assert!(!previews(&view, cx));
    assert_eq!(overview(&view, cx), None);
}

/// 一覧を出したまま、キーを通らない切り替え（macOS のメニューバーの「Toggle Table View」）でテキストと表を
/// 行き来しても、一覧は閉じる（前の本文での置き場所のまま残らない）
#[gpui_kit::test]
fn switching_between_the_text_and_the_table_without_keys_closes_the_overview(
    cx: &mut TestAppContext,
) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    let shows_table = |view: &Entity<DocumentView>, cx: &mut VisualTestContext| {
        view.read_with(cx, |view, _| view.shows_table())
    };
    keys(cx, "<f1>");
    assert!(overview(&view, cx).is_some());
    act(cx, crate::actions::ToggleTable);
    assert!(!shows_table(&view, cx));
    assert_eq!(overview(&view, cx), None);
    assert!(!drawn(cx));
    keys(cx, "<f1>");
    assert!(overview(&view, cx).is_some());
    act(cx, crate::actions::ToggleTable);
    assert!(shows_table(&view, cx));
    assert_eq!(overview(&view, cx), None);
    assert!(!drawn(cx));
}
