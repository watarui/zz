//! 変更箇所の印を押す: 行番号の左の帯の印を左のボタンで押すと、印と同じ相手（保存されているファイルか HEAD）との
//! 差分のタブを新しく開き、計算が済んだら、その変更の頭（上下の一覧では消した行の頭）にカーソルを置く。元のタブの
//! カーソル・選択・モードは動かさない。
//!
//! 押した所から当たる印を探すことと、押してもカーソルや選択が動かないことは、テキストのタブ 1 つだけのウインドウで
//! 確かめる（ウインドウへの頼み `TextTabEvent::CompareAt` を受ける）。差分のタブを開くことは、ウインドウで確かめる。

use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Entity, Modifiers, MouseButton, Pixels, Point, TestAppContext, VisualTestContext};
use zz_core::app::change_marks::{BaseSource, COMPUTE_DELAY, RowHalf};
use zz_core::app::diff::LineKind;
use zz_core::git::{Commit, FileStatus, GitInfo, Head};
use zz_core::vim::ModeKind;

use super::super::testing::{open_file_alone, open_window, selected_tab, text_pane_config};
use super::super::{TextTab, TextTabEvent};
use super::{message, mode, open_path, text};
use crate::actions::{OpenDiffHere, PreviousTab, RevertChangeHere, TogglePreview, ToggleReadOnly};
use crate::host::memory::MemoryHost;
use crate::registry::Compare;
use crate::test_support::{LogLine, act, capture_log, keys, render};
use crate::text_pane::PaneEvent;
use crate::workspace::Workspace;

/// 保存済みの中身
const SAVED: &str = "1\n2\n3\n4\n5\n6\n7\n8\n9\n";
/// [`SAVED`] の 2 行目を変え、5 行目と終わりの 9 行目を消したもの。印は `X` の行・`6` の行の上・終わり
const EDITED: &str = "1\nX\n3\n4\n6\n7\n8\n";

/// HEAD にあって、最後のコミットから変わっていないファイルの git の情報
fn in_head() -> GitInfo {
    GitInfo {
        root: "/w".into(),
        head: Head::Branch("main".to_string()),
        file: FileStatus::Unmodified,
        last_commit: Some(Commit {
            hash: "abc1234".to_string(),
            author: "Alice".to_string(),
            when: "2 days ago".to_string(),
            subject: "Add lines".to_string(),
        }),
    }
}

/// `path` に `text` を置いた外界。`head` があれば HEAD にあり、HEAD の中身はそれ。なければリポジトリの外
fn host_with(path: &str, text: &str, head: Option<&str>) -> Arc<MemoryHost> {
    let host = MemoryHost::default().with_file(path, text);
    Arc::new(match head {
        Some(head) => host
            .with_git_status(path, in_head())
            .with_git_head(path, head.as_bytes()),
        None => host,
    })
}

/// 打つのが止まってから、印を計算し終えるまで待って描く
fn wait_for_marks(cx: &mut VisualTestContext) {
    cx.executor().advance_clock(COMPUTE_DELAY);
    cx.run_until_parked();
    render(cx);
}

/// git の外の [`SAVED`] をテキストのタブ 1 つだけのウインドウで開いて Vim で [`EDITED`] にし、印を計算し終えて
/// 1 行目にいるところ
fn edited_alone(cx: &mut TestAppContext) -> (Entity<TextTab>, &mut VisualTestContext) {
    let host = host_with("/w/a.txt", SAVED, None);
    let (tab, cx) = open_file_alone(cx, &host, "/w/a.txt", text_pane_config());
    keys(cx, "jrX3jddGddgg");
    wait_for_marks(cx);
    assert_eq!(text(&tab, cx), EDITED);
    (tab, cx)
}

/// 帯の `line` 行目（0 始まり）の `half` の、押す所（ウインドウの座標。描いてから読む）
fn strip_point(
    tab: &Entity<TextTab>,
    cx: &mut VisualTestContext,
    line: usize,
    half: RowHalf,
) -> Point<Pixels> {
    render(cx);
    cx.update(|_, cx| tab.read(cx).pane().read(cx).strip_point(line, half))
        .expect("the strip is drawn")
}

/// `at` を左のボタンで押したときに当たる印の、比べる相手と差分のタブの行（1 始まり）
fn pressed_at(
    tab: &Entity<TextTab>,
    cx: &mut VisualTestContext,
    at: Point<Pixels>,
) -> Option<(BaseSource, usize)> {
    cx.update(|_, cx| {
        tab.read(cx)
            .pane()
            .read(cx)
            .pressed_at(at)
            .map(|press| (press.source, press.line))
    })
}

/// このタブが頼んだ「印を押した」（比べる相手と行）を貯める
fn record_compare_at(
    tab: &Entity<TextTab>,
    cx: &mut VisualTestContext,
) -> Rc<RefCell<Vec<(Compare, usize)>>> {
    let asked = Rc::new(RefCell::new(Vec::new()));
    let sink = asked.clone();
    cx.update(|_, cx| {
        cx.subscribe(tab, move |_, event: &TextTabEvent, _| {
            if let TextTabEvent::CompareAt { with, line } = event {
                sink.borrow_mut().push((*with, *line));
            }
        })
        .detach();
    });
    asked
}

/// 主の選択の範囲（空ならカーソルの位置）
fn selected(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> Range<usize> {
    cx.update(|_, cx| tab.read(cx).selected())
}

/// カーソルのある行（1 始まり）
fn cursor_line(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> usize {
    cx.update(|_, cx| tab.read(cx).cursor_row(cx) + 1)
}

// ---- 押した所から当たる印 ----

/// 帯の印の上で押すと、その印と、比べる相手・差分のタブでカーソルを置く行が分かる（足した・変えた印は最初の行、
/// 消した所の印は境目のすぐ下の行）。消した所の印は、境目の上の行の下半分と、下の行の上半分で当たる。終わりで消した
/// 所の印は、最後の行の下半分で当たる（改行で終わるテキストの後ろの空の行は、Vim が行として覚えていなければ描かない）
#[gpui_kit::test]
fn pressing_the_strip_finds_the_mark_on_the_row(cx: &mut TestAppContext) {
    use RowHalf::{Lower, Upper};
    let (tab, cx) = edited_alone(cx);
    for (row, half, line) in [
        (0, Upper, None),
        (0, Lower, None),
        (1, Upper, Some(2)),
        (1, Lower, Some(2)),
        (3, Upper, None),
        (3, Lower, Some(5)),
        (4, Upper, Some(5)),
        (4, Lower, None),
        (6, Upper, None),
        (6, Lower, Some(8)),
    ] {
        let at = strip_point(&tab, cx, row, half);
        assert_eq!(
            pressed_at(&tab, cx, at),
            line.map(|line| (BaseSource::Saved, line)),
            "{row} 行目の {half:?}"
        );
    }
}

/// 行番号の上・本文の上では、印のある行でも当たらない。HEAD と比べている印は、HEAD と比べる
#[gpui_kit::test]
fn only_the_strip_finds_a_mark(cx: &mut TestAppContext) {
    let host = host_with("/w/a.txt", EDITED, Some(SAVED));
    let (tab, cx) = open_file_alone(cx, &host, "/w/a.txt", text_pane_config());
    let on_strip = strip_point(&tab, cx, 1, RowHalf::Upper);
    assert_eq!(pressed_at(&tab, cx, on_strip), Some((BaseSource::Head, 2)));
    let (numbers, on_text) = cx.update(|_, cx| {
        let pane = tab.read(cx).pane().read(cx);
        (
            pane.numbers_x().expect("the numbers are drawn"),
            pane.point_of(2).expect("the text is drawn").x,
        )
    });
    for x in [numbers, on_text] {
        let at = gpui_kit::point(x, on_strip.y);
        assert_eq!(pressed_at(&tab, cx, at), None, "{x:?}");
    }
}

// ---- 押したとき ----

/// 帯の印を押すと、差分のタブを開くよう頼み、カーソルも選択もモードも動かさない。帯の印のない行を押したときは、
/// 今までどおり、押した行の頭にカーソルを置く
#[gpui_kit::test]
fn clicking_a_mark_asks_for_the_diff_and_leaves_the_cursor(cx: &mut TestAppContext) {
    let (tab, cx) = edited_alone(cx);
    let asked = record_compare_at(&tab, cx);
    keys(cx, "5GVj");
    let before = (selected(&tab, cx), mode(&tab, cx));
    let on_mark = strip_point(&tab, cx, 1, RowHalf::Upper);
    let logged = capture_log(|| {
        cx.simulate_click(on_mark, Modifiers::none());
        cx.run_until_parked();
    });
    assert_eq!(*asked.borrow(), [(Compare::Saved, 2)]);
    assert_eq!(pressed(&logged), ["change_marks.pressed line=2 with=saved"]);
    assert_eq!((selected(&tab, cx), mode(&tab, cx)), before);
    // 押したあとも Vim のキーはそのまま効く
    keys(cx, "<esc>gg");
    assert_eq!(cursor_line(&tab, cx), 1);
    // 印のない行（`3`）は、押した行にカーソルを置く
    let no_mark = strip_point(&tab, cx, 2, RowHalf::Upper);
    cx.simulate_click(no_mark, Modifiers::none());
    cx.run_until_parked();
    assert_eq!(asked.borrow().len(), 1);
    assert_eq!(cursor_line(&tab, cx), 3);
}

/// 押したことのログ（debug の `change_marks.pressed`）
fn pressed(lines: &[LogLine]) -> Vec<String> {
    lines
        .iter()
        .filter(|line| line.level == log::Level::Debug)
        .filter(|line| line.text.starts_with("change_marks.pressed"))
        .map(|line| line.text.clone())
        .collect()
}

/// ステータスバーのメニュー（改行コード）を開いたまま帯の印を押すと、印のない所を押したときと同じくメニューは閉じ、
/// 差分のタブを開くよう頼む（カーソルは動かない）。印のない行を押したときも閉じる
#[gpui_kit::test]
fn clicking_a_mark_with_a_status_bar_menu_open_closes_the_menu(cx: &mut TestAppContext) {
    let (tab, cx) = edited_alone(cx);
    let asked = record_compare_at(&tab, cx);
    let menu_open = |cx: &mut VisualTestContext| {
        render(cx);
        cx.update(|window, _| window.try_find("popup-menu").is_some())
    };
    let open_menu = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| window.click("line-ending", cx));
        cx.run_until_parked();
        assert!(menu_open(cx));
    };
    open_menu(cx);
    let on_mark = strip_point(&tab, cx, 1, RowHalf::Upper);
    cx.simulate_click(on_mark, Modifiers::none());
    cx.run_until_parked();
    assert!(!menu_open(cx), "閉じる");
    assert_eq!(*asked.borrow(), [(Compare::Saved, 2)]);
    assert_eq!(cursor_line(&tab, cx), 1);
    open_menu(cx);
    let no_mark = strip_point(&tab, cx, 2, RowHalf::Upper);
    cx.simulate_click(no_mark, Modifiers::none());
    cx.run_until_parked();
    assert!(!menu_open(cx));
    assert_eq!(asked.borrow().len(), 1);
}

/// 設定 `[editor] change_marks` を替えて、開いているタブに当てる（設定を読み直したのと同じ）
fn set_change_marks(tab: &Entity<TextTab>, on: bool, cx: &mut VisualTestContext) {
    let mut config = text_pane_config();
    config.editor.change_marks = on;
    cx.update(|window, cx| tab.update(cx, |tab, cx| tab.set_config(config, window, cx)));
    cx.run_until_parked();
    render(cx);
}

/// プレビューの間と、設定を切ったタブでは、帯の場所を押しても頼まない
#[gpui_kit::test]
fn clicking_where_no_strip_is_shown_asks_for_nothing(cx: &mut TestAppContext) {
    let host = host_with("/w/a.md", "# A\n\nX\n", Some("# A\n\nb\n"));
    let (tab, cx) = open_file_alone(cx, &host, "/w/a.md", text_pane_config());
    let asked = record_compare_at(&tab, cx);
    let on_mark = strip_point(&tab, cx, 2, RowHalf::Upper);
    act(cx, TogglePreview);
    cx.simulate_click(on_mark, Modifiers::none());
    cx.run_until_parked();
    assert_eq!(asked.borrow().len(), 0, "プレビュー");
    act(cx, TogglePreview);
    set_change_marks(&tab, false, cx);
    cx.simulate_click(on_mark, Modifiers::none());
    cx.run_until_parked();
    assert_eq!(asked.borrow().len(), 0, "設定を切った");
    assert_eq!(message(&tab, cx), None);
}

// ---- 右クリックのメニュー ----

/// 本文の画面が持ち主に伝えた、印のメニューと本文のメニューの頼み（印のメニューは押した印の差分のタブの行）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Asked {
    MarkMenu(usize),
    TextMenu,
}

/// 本文の画面が持ち主に伝えた右クリックのメニューの頼みを貯める
fn record_menus(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> Rc<RefCell<Vec<Asked>>> {
    let asked = Rc::new(RefCell::new(Vec::new()));
    let sink = asked.clone();
    let pane = cx.update(|_, cx| tab.read(cx).pane().clone());
    cx.update(|_, cx| {
        cx.subscribe(&pane, move |_, event: &PaneEvent, _| match event {
            PaneEvent::MarkMenu { press, .. } => {
                sink.borrow_mut().push(Asked::MarkMenu(press.line));
            }
            PaneEvent::ContextMenu { .. } => sink.borrow_mut().push(Asked::TextMenu),
            _ => {}
        })
        .detach();
    });
    asked
}

/// `at` を右クリックする
fn right_click_at(cx: &mut VisualTestContext, at: Point<Pixels>) {
    cx.simulate_mouse_move(at, None, Modifiers::none());
    cx.simulate_mouse_down(at, MouseButton::Right, Modifiers::none());
    cx.simulate_mouse_up(at, MouseButton::Right, Modifiers::none());
    cx.run_until_parked();
}

/// 変更箇所の印の上の右クリックは、本文のメニューの代わりに、押した印のメニューを頼む（カーソル・選択・モードは
/// 動かない）。帯の上でも印のない行なら、今までどおり本文のメニュー
#[gpui_kit::test]
fn right_clicking_a_mark_asks_for_the_mark_menu_instead_of_the_text_menu(cx: &mut TestAppContext) {
    let (tab, cx) = edited_alone(cx);
    let asked = record_menus(&tab, cx);
    keys(cx, "5GVj");
    let before = (selected(&tab, cx), mode(&tab, cx));
    let on_mark = strip_point(&tab, cx, 1, RowHalf::Upper);
    let logged = capture_log(|| right_click_at(cx, on_mark));
    assert_eq!(*asked.borrow(), [Asked::MarkMenu(2)]);
    let menu = logged
        .iter()
        .filter(|line| line.text.starts_with("change_marks.menu"))
        .map(|line| line.text.clone())
        .collect::<Vec<_>>();
    assert_eq!(menu, ["change_marks.menu line=2"]);
    assert_eq!((selected(&tab, cx), mode(&tab, cx)), before);
    let no_mark = strip_point(&tab, cx, 2, RowHalf::Upper);
    right_click_at(cx, no_mark);
    assert_eq!(*asked.borrow(), [Asked::MarkMenu(2), Asked::TextMenu]);
}

/// 印のメニューの「この変更を戻す」は、押した印（カーソルの行ではない）を比べる相手の行に戻し、カーソルは同じ字の
/// 上のまま（`u` 1 回で戻る）。「ここの差分を開く」は、押した印の差分のタブを頼む
#[gpui_kit::test]
fn the_mark_menu_items_act_on_the_pressed_mark(cx: &mut TestAppContext) {
    let host = host_with("/w/a.txt", "a\nb\nc\nd\ne\n", None);
    let (tab, cx) = open_file_alone(cx, &host, "/w/a.txt", text_pane_config());
    let asked = record_compare_at(&tab, cx);
    keys(cx, "jrX2jrY");
    wait_for_marks(cx);
    let upper = RowHalf::Upper;
    act(
        cx,
        RevertChangeHere {
            row: 1,
            half: upper,
        },
    );
    assert_eq!(text(&tab, cx), "a\nb\nc\nY\ne\n");
    assert_eq!(
        cx.update(|_, cx| tab.read(cx).text_cursor()),
        6,
        "Y の上のまま"
    );
    keys(cx, "u");
    assert_eq!(text(&tab, cx), "a\nX\nc\nY\ne\n");
    wait_for_marks(cx);
    act(
        cx,
        OpenDiffHere {
            row: 1,
            half: upper,
        },
    );
    assert_eq!(*asked.borrow(), [(Compare::Saved, 2)]);
    assert_eq!(text(&tab, cx), "a\nX\nc\nY\ne\n");
}

/// 選んだときに押した印がなくなっていれば、どちらの項目も何もしない（知らせもしない）
#[gpui_kit::test]
fn the_mark_menu_items_do_nothing_once_the_mark_is_gone(cx: &mut TestAppContext) {
    let (tab, cx) = edited_alone(cx);
    let asked = record_compare_at(&tab, cx);
    let upper = RowHalf::Upper;
    let logged = capture_log(|| {
        act(
            cx,
            RevertChangeHere {
                row: 0,
                half: upper,
            },
        );
        act(
            cx,
            OpenDiffHere {
                row: 0,
                half: upper,
            },
        );
    });
    assert_eq!(text(&tab, cx), EDITED);
    assert_eq!(message(&tab, cx), None);
    assert_eq!(asked.borrow().len(), 0);
    let refused = logged
        .iter()
        .filter(|line| line.text.contains("_refused"))
        .map(|line| line.text.clone())
        .collect::<Vec<_>>();
    assert_eq!(
        refused,
        [
            "change_marks.revert_refused reason=no_mark",
            "change_marks.open_refused reason=no_mark"
        ]
    );
}

/// 読み取り専用のタブでは、印のメニューの「この変更を戻す」も戻さず、止めたことを知らせる
#[gpui_kit::test]
fn read_only_blocks_revert_change_here(cx: &mut TestAppContext) {
    let (tab, cx) = edited_alone(cx);
    act(cx, ToggleReadOnly);
    act(
        cx,
        RevertChangeHere {
            row: 1,
            half: RowHalf::Upper,
        },
    );
    assert_eq!(text(&tab, cx), EDITED);
    assert_eq!(
        message(&tab, cx).as_deref(),
        Some("Cannot edit: the tab is read-only")
    );
}

// ---- 差分のタブを開く ----

/// 選んでいる差分のタブの、カーソルのある一覧の行の種類と、変更前・変更後の行番号（左右なら側ごと）
fn diff_cursor(
    workspace: &Entity<Workspace>,
    cx: &mut VisualTestContext,
) -> Vec<(LineKind, Option<usize>, Option<usize>)> {
    let view = workspace
        .read_with(cx, |workspace, _| workspace.selected_diff().cloned())
        .expect("a diff tab is selected");
    view.read_with(cx, |view, cx| {
        view.text_listings()
            .iter()
            .map(|listing| {
                let listing = listing.read(cx);
                let lines = listing.listing_lines().unwrap_or_default();
                let line = &lines[listing.cursor_row(cx)];
                (line.kind, line.old, line.new)
            })
            .collect()
    })
}

/// 押したこと・差分を開いたことのログ（debug の `change_marks.pressed` と `diff.opened`）
fn pressed_and_opened(lines: &[LogLine]) -> Vec<String> {
    lines
        .iter()
        .filter(|line| line.level == log::Level::Debug)
        .filter(|line| {
            line.text.starts_with("change_marks.pressed") || line.text.starts_with("diff.opened")
        })
        .map(|line| line.text.clone())
        .collect()
}

fn tab_ids(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<u128> {
    workspace.read_with(cx, |workspace, _| workspace.tab_ids())
}

/// テキストのタブの帯の `line` 行目（0 始まり）の `half` を押す
fn click_strip(tab: &Entity<TextTab>, cx: &mut VisualTestContext, line: usize, half: RowHalf) {
    let at = strip_point(tab, cx, line, half);
    cx.simulate_click(at, Modifiers::none());
    cx.run_until_parked();
}

/// ウインドウで git の外のファイルを Vim で [`EDITED`] にして、印を計算し終えたところ（タブは 1 が始めの無題、2 が
/// このファイル）
fn edited_in_window(
    cx: &mut TestAppContext,
) -> (Entity<Workspace>, Entity<TextTab>, &mut VisualTestContext) {
    let host = host_with("/w/a.txt", SAVED, None);
    let (workspace, cx) = open_window(cx, &host, None, text_pane_config());
    open_path(&workspace, cx, "/w/a.txt");
    let tab = selected_tab(&workspace, cx);
    keys(cx, "jrX3jddGddgg");
    wait_for_marks(cx);
    assert_eq!(tab_ids(&workspace, cx), [1, 2]);
    (workspace, tab, cx)
}

/// git の外のファイルの印を押すと、保存されているファイルとの差分のタブを開き、その変更の頭へ: 変えた行は消した
/// 行の頭、途中で消した所と終わりで消した所は、消した行の頭。元のタブのカーソルは動かない
#[gpui_kit::test]
fn clicking_a_mark_opens_the_diff_with_the_saved_file_at_the_change(cx: &mut TestAppContext) {
    let (workspace, tab, cx) = edited_in_window(cx);
    keys(cx, "6G");
    let cursor = cursor_line(&tab, cx);
    let logged = capture_log(|| click_strip(&tab, cx, 1, RowHalf::Upper));
    assert_eq!(
        pressed_and_opened(&logged),
        [
            "change_marks.pressed line=2 with=saved",
            "diff.opened old=saved granularity=characters",
        ]
    );
    assert_eq!(tab_ids(&workspace, cx), [1, 2, 3]);
    assert_eq!(
        diff_cursor(&workspace, cx),
        [(LineKind::Removed, Some(2), None)]
    );
    assert_eq!(cursor_line(&tab, cx), cursor);
    // `6` の行の上で消した所（`6` の行の上半分）と、終わりで消した所（最後の行の下半分）
    for (line, half, removed) in [(4, RowHalf::Upper, 5), (6, RowHalf::Lower, 9)] {
        act(cx, PreviousTab);
        assert_eq!(selected_tab(&workspace, cx), tab);
        click_strip(&tab, cx, line, half);
        assert_eq!(
            diff_cursor(&workspace, cx),
            [(LineKind::Removed, Some(removed), None)],
            "{line} 行目"
        );
        assert_eq!(cursor_line(&tab, cx), cursor);
    }
    // 押すたびに新しいタブ（元のタブのすぐ右に開く）
    assert_eq!(tab_ids(&workspace, cx), [1, 2, 5, 4, 3]);
}

/// HEAD にあるファイルの印を押すと、HEAD との差分のタブを開く
#[gpui_kit::test]
fn clicking_a_mark_of_a_file_in_head_opens_the_diff_with_head(cx: &mut TestAppContext) {
    let host = host_with("/w/a.txt", EDITED, Some(SAVED));
    let (workspace, cx) = open_window(cx, &host, None, text_pane_config());
    open_path(&workspace, cx, "/w/a.txt");
    let tab = selected_tab(&workspace, cx);
    let logged = capture_log(|| click_strip(&tab, cx, 1, RowHalf::Upper));
    assert_eq!(
        pressed_and_opened(&logged),
        [
            "change_marks.pressed line=2 with=head",
            "diff.opened old=head granularity=characters",
        ]
    );
    assert_eq!(tab_ids(&workspace, cx), [1, 2, 3]);
    assert_eq!(
        diff_cursor(&workspace, cx),
        [(LineKind::Removed, Some(2), None)]
    );
    assert_eq!(cursor_line(&tab, cx), 1);
}

/// Visual モードで印を押しても、差分のタブを開く。離れた元のタブは、ほかの入口で差分のタブを開いたときと同じく
/// Visual モードを抜けて Normal モードになる（カーソルは動かしていた側の端）。戻って `gv` で選び直せる
#[gpui_kit::test]
fn clicking_a_mark_in_visual_mode_leaves_visual_mode_like_other_ways_out(cx: &mut TestAppContext) {
    let (workspace, tab, cx) = edited_in_window(cx);
    keys(cx, "5GVj");
    let state = |cx: &mut VisualTestContext| (mode(&tab, cx), selected(&tab, cx));
    let (shown, chosen) = state(cx);
    assert_eq!(shown, ModeKind::VisualLine);
    click_strip(&tab, cx, 1, RowHalf::Upper);
    assert!(workspace.read_with(cx, |workspace, _| workspace.selected_diff().is_some()));
    assert_eq!(state(cx), (ModeKind::Normal, 10..10));
    act(cx, PreviousTab);
    assert_eq!(state(cx), (ModeKind::Normal, 10..10));
    keys(cx, "gv");
    assert_eq!(state(cx), (ModeKind::VisualLine, chosen));
}
