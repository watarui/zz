//! 置いたカーソル（Vim の `Q`）を本物のエディタコンポーネントで動かす: エディタが書いた編集（打鍵・日本語入力の
//! 確定・Enter・Tab・Backspace・貼り付け・元に戻す・やり直す）に追従して同じ字の上に残る・主のカーソルの変更を
//! それぞれで繰り返す・読み直しで消える・ステータスバーの数・描く。
//!
//! 置いたカーソルの位置は Core が持つ（`Vim::placed_cursors`）。ここでは、Shell が編集を漏れなく知らせていることを
//! 確かめる（知らせが漏れると、置いたカーソルがずれたまま変更を繰り返し、違う所を書き換える）。

use gpui_kit::base::input::InputHitArea;
use gpui_kit::{Entity, Modifiers, Pixels, Point, TestAppContext, VisualTestContext, point, px};
use zz_core::vim::ModeKind;

use super::{DocumentView, mode, open, open_in, text, text_cursor, without_vim};
use crate::actions::SelectNextOccurrence;
use crate::host::memory::MemoryHost;
use crate::test_support::{act, clipboard_key, input, keys, press, render, set_clipboard};

/// 置いたカーソル（バイトオフセット）
fn placed(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> Vec<usize> {
    view.read_with(cx, |view, _| view.vim.machine.placed_cursors().to_vec())
}

/// 置いたカーソルの下の字（同じ字の上に残っているかを見る）
fn under(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> Vec<char> {
    let text = text(view, cx);
    placed(view, cx)
        .into_iter()
        .map(|at| text[at..].chars().next().unwrap_or('$'))
        .collect()
}

/// ステータスバーのモードの右の文字
fn status(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> String {
    view.read_with(cx, DocumentView::status)
}

/// 1 行目で打つと、2 行目と 3 行目に置いたカーソルは同じ字の上に残る（エディタが書いた編集を、Shell が Vim に
/// 知らせる）
#[gpui_kit::test]
fn cursors_stay_on_their_characters_while_typing_before_them(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\ndef\nghi\n", |_| {});
    keys(cx, "jQjQgg");
    assert_eq!(placed(&view, cx), [4, 8]);
    assert_eq!(under(&view, cx), ['d', 'g']);
    // 打鍵・Enter（字下げは付かない）・Backspace・Tab
    keys(cx, "ixy<enter>z<bs><tab>");
    assert_eq!(mode(&view, cx), ModeKind::Insert);
    assert_eq!(text(&view, cx), "xy\n    abc\ndef\nghi\n");
    assert_eq!(under(&view, cx), ['d', 'g']);
    // 貼り付け
    set_clipboard(cx, "pq\nr");
    press(cx, &clipboard_key("v"));
    assert_eq!(text(&view, cx), "xy\n    pq\nrabc\ndef\nghi\n");
    assert_eq!(under(&view, cx), ['d', 'g']);
}

/// 主のカーソルで Insert モードで打った変更は、抜けたときに置いたカーソルのそれぞれでも繰り返す（元に戻すは 1 回）
#[gpui_kit::test]
fn an_insert_is_repeated_at_each_cursor_and_undone_at_once(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\ndef\nghi\n", |_| {});
    keys(cx, "VjjQ");
    assert_eq!(mode(&view, cx), ModeKind::Normal);
    assert_eq!(placed(&view, cx), [0, 4, 8]);
    keys(cx, "I# <esc>");
    assert_eq!(text(&view, cx), "# abc\n# def\n# ghi\n");
    keys(cx, "A;<esc>");
    assert_eq!(text(&view, cx), "# abc;\n# def;\n# ghi;\n");
    assert_eq!(under(&view, cx), [';', ';', ';']);
    keys(cx, "u");
    assert_eq!(text(&view, cx), "# abc\n# def\n# ghi\n");
    keys(cx, "u");
    assert_eq!(text(&view, cx), "abc\ndef\nghi\n");
    assert_eq!(placed(&view, cx).len(), 3);
    keys(cx, "<c-r>");
    assert_eq!(text(&view, cx), "# abc\n# def\n# ghi\n");
}

/// 日本語入力で確定した文字にも追従し、抜けたときに置いたカーソルのそれぞれでも入れる
#[gpui_kit::test]
fn a_committed_composition_is_followed_and_repeated(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\ndef\n", |_| {});
    keys(cx, "jQki");
    input(cx, "日本");
    assert_eq!(text(&view, cx), "日本abc\ndef\n");
    assert_eq!(under(&view, cx), ['d']);
    keys(cx, "<esc>");
    assert_eq!(text(&view, cx), "日本abc\n日本def\n");
    assert_eq!(under(&view, cx), ['本']);
}

/// Normal モードの変更も、置いたカーソルのそれぞれで繰り返す。元に戻す・やり直すのあとも同じ字の上
#[gpui_kit::test]
fn a_normal_change_is_repeated_and_undo_keeps_the_cursors(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "foo bar baz\n", |_| {});
    keys(cx, "QwQw");
    keys(cx, "x");
    assert_eq!(text(&view, cx), "oo ar az\n");
    assert_eq!(placed(&view, cx), [0, 3]);
    keys(cx, "u");
    assert_eq!(text(&view, cx), "foo bar baz\n");
    assert_eq!(under(&view, cx), ['f', 'b']);
    keys(cx, "<c-r>");
    assert_eq!(text(&view, cx), "oo ar az\n");
    assert_eq!(under(&view, cx), ['o', 'a']);
}

/// 隣り合う字に置いたカーソルでも、変更はそれぞれの字の後ろで繰り返す。消して 1 か所に重なったカーソルも、元に
/// 戻せば元の字の上に戻る（元に戻すの段が覚えた組。エディタが当てた元に戻すでも同じ）
#[gpui_kit::test]
fn cursors_on_adjacent_characters_and_undo(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\n", |_| {});
    keys(cx, "QlQla-<esc>");
    assert_eq!(text(&view, cx), "a-b-c-\n");
    assert_eq!(under(&view, cx), ['-', '-']);
    keys(cx, "u");
    assert_eq!(text(&view, cx), "abc\n");
    assert_eq!(under(&view, cx), ['a', 'b']);
    keys(cx, "x");
    assert_eq!(text(&view, cx), "\n");
    keys(cx, "u");
    assert_eq!(text(&view, cx), "abc\n");
    assert_eq!(under(&view, cx), ['a', 'b']);
}

/// `Ctrl-L` で消し、`gQ` で戻す。`:e!` で読み直したら、置いたカーソルも前の組も消える
#[gpui_kit::test]
fn ctrl_l_and_gq_and_reloading(cx: &mut TestAppContext) {
    let host = std::sync::Arc::new(MemoryHost::default().with_file("/w/a.txt", "abc\ndef\n"));
    let (view, cx) = open_in(cx, &host, "/w/a.txt", |_| {});
    keys(cx, "QjQ<c-l>");
    assert_eq!(placed(&view, cx), Vec::<usize>::new());
    keys(cx, "gQ");
    assert_eq!(placed(&view, cx), [0, 4]);
    keys(cx, ":e!<enter>");
    assert_eq!(placed(&view, cx), Vec::<usize>::new());
    keys(cx, "gQ");
    assert_eq!(placed(&view, cx), Vec::<usize>::new());
}

/// ステータスバーに置いたカーソルの数を出す
#[gpui_kit::test]
fn the_status_bar_shows_the_count(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\ndef\nghi\n", |_| {});
    assert_eq!(status(&view, cx), "");
    keys(cx, "VjjQ");
    assert_eq!(status(&view, cx), "3 cursors");
    keys(cx, "<c-l>");
    assert_eq!(status(&view, cx), "");
    // 1 つなら単数の形
    keys(cx, "Q");
    assert_eq!(status(&view, cx), "1 cursor");
}

/// Alt キー（macOS は Option キー）
fn alt() -> Modifiers {
    Modifiers {
        alt: true,
        ..Modifiers::none()
    }
}

/// 押すと本文の `offset` にカーソルが来る所（その文字の左の端。ウインドウの座標。描いてから読む）。Alt-クリックで置く所は、
/// Alt なしのクリックで主のカーソルが来る所と同じ（文字の右の半分を押すと、上流の当たりの判定で次の文字になる）
fn point_of(
    view: &Entity<DocumentView>,
    cx: &mut VisualTestContext,
    offset: usize,
) -> Point<Pixels> {
    render(cx);
    view.read_with(cx, |view, cx| {
        view.editor
            .read(cx)
            .range_to_bounds(&(offset..offset))
            .expect("the offset is laid out")
            .center()
    })
}

/// 1 行目の行番号の上（ウインドウの座標。本文の左端から左へ探す）
fn line_number_point(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> Point<Pixels> {
    render(cx);
    view.read_with(cx, |view, cx| {
        let state = view.editor.read(cx);
        let y = state
            .row_bounds(0)
            .expect("the first row is laid out")
            .center()
            .y;
        let left = state.input_bounds().left();
        let x = (1..400_u16)
            .map(|dx| left - px(f32::from(dx)))
            .find(|&x| {
                state
                    .hit_test(point(x, y))
                    .is_some_and(|hit| matches!(hit.area, InputHitArea::Gutter { .. }))
            })
            .expect("the line numbers are laid out");
        point(x, y)
    })
}

/// `at` を、修飾キー `modifiers` を付けて押して離す
fn click(cx: &mut VisualTestContext, at: Point<Pixels>, modifiers: Modifiers) {
    cx.simulate_click(at, modifiers);
    cx.run_until_parked();
}

/// Normal モードの Alt-クリック（macOS は Option-クリック）は、押した文字にカーソルを置き、同じ所でもう一度押すと
/// 外す。主のカーソルもモードも動かない。置いたカーソルでも、主のカーソルの変更を繰り返す
#[gpui_kit::test]
fn alt_click_places_and_removes_a_cursor(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\ndef\nghi\n", |_| {});
    let e = point_of(&view, cx, 5);
    click(cx, e, alt());
    assert_eq!(placed(&view, cx), [5]);
    assert_eq!(text_cursor(&view, cx), 0);
    assert_eq!(mode(&view, cx), ModeKind::Normal);
    let h = point_of(&view, cx, 9);
    click(cx, h, alt());
    assert_eq!(placed(&view, cx), [5, 9]);
    click(cx, e, alt());
    assert_eq!(placed(&view, cx), [9]);
    assert_eq!(text_cursor(&view, cx), 0);
    keys(cx, "x");
    assert_eq!(text(&view, cx), "bc\ndef\ngi\n");
    // Alt のない Normal モードのクリックは、今のとおり主のカーソルを動かす
    let f = point_of(&view, cx, 5);
    click(cx, f, Modifiers::none());
    assert_eq!(text_cursor(&view, cx), 5);
}

/// 行番号の上の Alt-クリックは何もしない（置かず、主のカーソルも動かさない）
#[gpui_kit::test]
fn alt_click_on_the_line_numbers_does_nothing(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\ndef\n", |_| {});
    keys(cx, "jl");
    let numbers = line_number_point(&view, cx);
    click(cx, numbers, alt());
    assert_eq!(placed(&view, cx), Vec::<usize>::new());
    assert_eq!(text_cursor(&view, cx), 5);
    assert_eq!(mode(&view, cx), ModeKind::Normal);
}

/// Insert モードと Vim を使わないときは、Alt-クリックを受けない（エディタコンポーネントの Alt-クリックのまま）
#[gpui_kit::test]
fn alt_click_outside_normal_mode_is_left_to_the_editor(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\ndef\n", |_| {});
    keys(cx, "i");
    let e = point_of(&view, cx, 5);
    click(cx, e, alt());
    assert_eq!(placed(&view, cx), Vec::<usize>::new());
    assert_eq!(mode(&view, cx), ModeKind::Insert);

    let (view, cx) = open(cx, "b.txt", "abc\ndef\n", without_vim);
    let e = point_of(&view, cx, 5);
    click(cx, e, alt());
    assert_eq!(placed(&view, cx), Vec::<usize>::new());
}

/// 「次の同じ語を選ぶ」を始めたら、置いたカーソルは消す（`gQ` で戻せる）
#[gpui_kit::test]
fn select_next_occurrence_removes_the_placed_cursors(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "foo foo\n", |_| {});
    keys(cx, "Qwi");
    if cfg!(target_os = "macos") {
        press(cx, "cmd-d");
    } else {
        // Linux の Insert モードの Ctrl-D は Vim の字下げを戻すキーなので、コマンドを直接送る
        act(cx, SelectNextOccurrence);
    }
    assert_eq!(placed(&view, cx), Vec::<usize>::new());
    keys(cx, "<esc>gQ");
    assert_eq!(placed(&view, cx), [0]);
}

/// 置いたカーソルを描いても落ちない（見えている行のものだけ。描く前に読み直したテキストでも）
#[gpui_kit::test]
fn drawing_the_cursors_does_not_break(cx: &mut TestAppContext) {
    let lines = (0..200)
        .map(|line| format!("line {line}"))
        .collect::<Vec<_>>()
        .join("\n")
        + "\n";
    let (view, cx) = open(cx, "a.txt", &lines, |_| {});
    keys(cx, "VGQ");
    render(cx);
    keys(cx, "gg");
    render(cx);
    keys(cx, "x");
    render(cx);
    assert_eq!(placed(&view, cx).len(), 200);
    assert!(text(&view, cx).starts_with("ine 0\nine 1\n"));
}
