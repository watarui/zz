//! 入力の記録（パレットの `zz: record a scene` / `zz: stop recording` と `REC` の印）。
//!
//! 畳み込みの決まりは `zz_scene::record` のテストに、書き出すフォルダの決まりは `crate::host::recording_store` のテストに
//! ある。ここでは、ウインドウで打ったキーが貯める所に入り、止めると外界（`MemoryHost`）に場面として書かれること
//! （場面として読めて、手順・`open`・`size`・`config`・本文のバイト列が期待どおり）、断るわけ、印、ログにキーが
//! 出ないこと、記録していない間は横取りを登録しないこと、上限・途中の書き出し・閉じる時の書き出しを確かめる。
//! 時刻は GPUI の時計を進める（10 分も待たない）。閉じる時・終了する時の処理は、`cx.quit()` を呼ばずに、
//! そのメソッド（[`Workspace::stop_recording_on_exit`]）を直に呼ぶ。

use std::sync::Arc;
use std::time::Duration;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    ElementId, Entity, Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, Pixels, Point,
    ScrollDelta, ScrollEvent, TestAppContext, VisualTestContext, point, px, size,
};
use zz_scene::record::Input;
use zz_scene::scene::{self, FileContent, Scene};

use super::{act, last_notice, open_path, open_with, press, selected_document_text, with_vim};
use crate::actions::{CompareWithClipboard, ShowKeys, TogglePreview, ToggleTable, ToggleVim};
use crate::document_view::DocumentView;
use crate::host::memory::{MemoryHost, RECORDINGS_DIR, SavedRecording};
use crate::recording::{INTERCEPTED, Recorder};
use crate::test_support::{capture_log, click, input, primary, set_clipboard};
use crate::workspace::Workspace;

/// 記録を始めた時の知らせ（テストは英語で動く）
const STARTED: &str = "Recording input. Everything you type until you stop is kept in a file";

/// パレットでコマンドを走らせる（開くのはキー。止めるときに、開いたキーから後ろが落ちる）
fn run(cx: &mut VisualTestContext, title: &str) {
    press(cx, &primary("shift-p"));
    input(cx, title);
    press(cx, "enter");
}

/// キーを 1 つずつ打つ（GPUI の書き方。文字は `window.press` で、キーの横取りを通る）
fn strokes(cx: &mut VisualTestContext, keys: &[&str]) {
    for key in keys {
        press(cx, key);
    }
}

fn wait(cx: &mut VisualTestContext, ms: u64) {
    cx.executor().advance_clock(Duration::from_millis(ms));
    cx.run_until_parked();
}

fn recording(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> bool {
    workspace.read_with(cx, |workspace, _| workspace.recording.is_some())
}

/// 書き出された記録 1 つ（ちょうど 1 つであること）
fn only_recording(host: &MemoryHost) -> SavedRecording {
    let recordings = host.recordings();
    assert_eq!(recordings.len(), 1, "{recordings:?}");
    recordings[0].clone()
}

/// 書き出された場面を読む
fn read_scene(saved: &SavedRecording) -> Scene {
    scene::parse(&saved.scene).unwrap()
}

/// 場面の手順の説明（`result.txt` に書くもの）
fn steps(scene: &Scene) -> Vec<String> {
    scene.steps.iter().map(scene::Step::describe).collect()
}

fn host_with_file() -> Arc<MemoryHost> {
    Arc::new(MemoryHost::default().with_file("/w/a.txt", "abc\nxyz\n"))
}

/// 始めると、本文と始めの場面をフォルダに書き、知らせて印を出す。打ったキーは間とともに手順になり、パレットから
/// 止めると、パレットを開いたキーから後ろは落ちる。止めると場面を書き直し、手順の数と場所を知らせる
#[gpui_kit::test]
fn recording_keeps_the_keys_and_the_text_as_a_scene(cx: &mut TestAppContext) {
    let host = host_with_file();
    let (workspace, cx) = open_with(cx, &host, None, with_vim());
    open_path(&workspace, cx, "/w/a.txt");
    strokes(cx, &["j", "l"]);
    run(cx, "zz: record a scene");
    assert!(recording(&workspace, cx));
    assert_eq!(last_notice(&workspace, cx).as_deref(), Some(STARTED));
    let started = only_recording(&host);
    assert_eq!(
        started.body,
        Some(("a.txt".to_string(), b"abc\nxyz\n".to_vec()))
    );
    let head = read_scene(&started);
    assert_eq!(head.open, ["a.txt:2:2"]);
    assert_eq!(head.files.len(), 1);
    assert_eq!(
        head.files[0].content,
        FileContent::Source("a.txt".to_string())
    );
    assert_eq!(head.steps, []);
    assert!(started.scene.contains("# this scene holds what was typed"));

    strokes(cx, &["x"]);
    wait(cx, 500);
    strokes(cx, &[":", "w", "enter"]);
    wait(cx, 1000);
    run(cx, "zz: stop recording");
    assert!(!recording(&workspace, cx));
    let saved = only_recording(&host);
    // 途中の書き出し（`:w<CR>` のあと 1 秒あいた）と、止めた時
    assert_eq!(saved.rewrites, 2);
    let scene = read_scene(&saved);
    assert_eq!(
        steps(&scene),
        ["keys \"x\"", "keys \":w<CR>\""],
        "{}",
        saved.scene
    );
    assert!(saved.scene.contains("after = 470\n"), "{}", saved.scene);
    assert!(saved.scene.contains("after = 970\n"), "{}", saved.scene);
    assert_eq!(
        last_notice(&workspace, cx),
        Some(format!("Recorded 2 steps: {RECORDINGS_DIR}/{}", saved.name))
    );
}

/// 止める入力（パレットを開いたキーから Enter まで）は手順にならない。印で止めたときは、印の押下も記録しない
#[gpui_kit::test]
fn the_mark_stops_without_recording_the_click(cx: &mut TestAppContext) {
    let host = host_with_file();
    let (workspace, cx) = open_with(cx, &host, None, with_vim());
    open_path(&workspace, cx, "/w/a.txt");
    run(cx, "zz: record a scene");
    strokes(cx, &["j"]);
    wait(cx, 200);
    click(cx, "recording-mark");
    assert!(!recording(&workspace, cx));
    let saved = only_recording(&host);
    assert_eq!(steps(&read_scene(&saved)), ["keys \"j\""]);
    assert!(!saved.scene.contains("not recorded"), "{}", saved.scene);
}

/// 打つ・押す・回す・大きさを変える（どれも貯める所に入る入力）
fn every_input(workspace: &Entity<Workspace>, cx: &mut VisualTestContext, width: f32) {
    strokes(cx, &["j", "k"]);
    let at = text_point(workspace, cx, 5);
    cx.simulate_click(at, Modifiers::none());
    cx.simulate_event(ScrollEvent {
        position: at,
        delta: ScrollDelta::Lines(point(0., -3.)),
        ..ScrollEvent::default()
    });
    cx.simulate_resize(size(px(width), px(500.)));
    cx.run_until_parked();
}

/// 記録していない間は、キーの横取りも、マウスとウインドウの大きさの見張りも登録しない（打っても・押しても
/// 呼ばれない）。止めたあとも外れる
#[gpui_kit::test]
fn nothing_is_intercepted_while_not_recording(cx: &mut TestAppContext) {
    let host = host_with_file();
    let (workspace, cx) = open_with(cx, &host, None, with_vim());
    open_path(&workspace, cx, "/w/a.txt");
    INTERCEPTED.with(|count| count.set(0));
    every_input(&workspace, cx, 700.);
    assert_eq!(INTERCEPTED.with(std::cell::Cell::get), 0);
    run(cx, "zz: record a scene");
    INTERCEPTED.with(|count| count.set(0));
    every_input(&workspace, cx, 800.);
    assert_eq!(INTERCEPTED.with(std::cell::Cell::get), 5);
    click(cx, "recording-mark");
    INTERCEPTED.with(|count| count.set(0));
    every_input(&workspace, cx, 900.);
    assert_eq!(INTERCEPTED.with(std::cell::Cell::get), 0);
}

/// 始められないとき（記録中・使い捨てのタブ・書けない）は知らせて断り、何も書かない
#[gpui_kit::test]
fn refusals_are_told_and_write_nothing(cx: &mut TestAppContext) {
    let host = host_with_file();
    let (workspace, cx) = open_with(cx, &host, None, with_vim());
    act(cx, ShowKeys);
    run(cx, "zz: record a scene");
    assert_eq!(
        last_notice(&workspace, cx).as_deref(),
        Some("Cannot record a scene in this tab")
    );
    assert_eq!(host.recordings(), []);

    open_path(&workspace, cx, "/w/a.txt");
    host.set_recordings_writable(false);
    run(cx, "zz: record a scene");
    assert!(
        last_notice(&workspace, cx)
            .is_some_and(|notice| notice.starts_with("Cannot save the recording: ")),
    );
    assert!(!recording(&workspace, cx));
    host.set_recordings_writable(true);

    run(cx, "zz: record a scene");
    run(cx, "zz: record a scene");
    assert_eq!(
        last_notice(&workspace, cx).as_deref(),
        Some("Already recording a scene")
    );
    assert_eq!(host.recordings().len(), 1);
    click(cx, "recording-mark");
    run(cx, "zz: stop recording");
    assert_eq!(
        last_notice(&workspace, cx).as_deref(),
        Some("Not recording a scene")
    );
}

/// 流し直しても同じにならないタブ（プレビュー・差分のタブ・手で切り替えた表示）は断る。設定どおりの表表示は
/// 始められ、本文のバイト列を写す
#[gpui_kit::test]
fn tabs_that_replay_differently_are_refused(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.md", "# a\n")
            .with_file("/w/t.csv", "a,b\n1,2\n"),
    );
    let (workspace, cx) = open_with(cx, &host, None, with_vim());
    open_path(&workspace, cx, "/w/a.md");
    act(cx, TogglePreview);
    run(cx, "zz: record a scene");
    assert_eq!(
        last_notice(&workspace, cx).as_deref(),
        Some("Cannot record a scene in the preview")
    );
    act(cx, TogglePreview);
    set_clipboard(cx, "# b\n");
    act(cx, CompareWithClipboard);
    run(cx, "zz: record a scene");
    assert_eq!(
        last_notice(&workspace, cx).as_deref(),
        Some("Cannot record a scene in a diff tab")
    );
    open_path(&workspace, cx, "/w/t.csv");
    run(cx, "zz: record a scene");
    assert_eq!(last_notice(&workspace, cx).as_deref(), Some(STARTED));
    click(cx, "recording-mark");
    assert_eq!(
        only_recording(&host).body,
        Some(("t.csv".to_string(), b"a,b\n1,2\n".to_vec()))
    );
    act(cx, ToggleTable);
    run(cx, "zz: record a scene");
    assert_eq!(
        last_notice(&workspace, cx).as_deref(),
        Some("Cannot record a scene in a table view switched by hand")
    );
    assert_eq!(host.recordings().len(), 1);
}

/// 場面の `config` は設定ファイルの既定と違う所だけ。実行中に切り替えたキーの流儀も写す。中身のない無題のタブは
/// 本文のファイルを置かない
#[gpui_kit::test]
fn the_config_keeps_only_what_differs(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_config("keymap = \"vim\"\n\n[editor]\nfont_size = 16.0\ntab_width = 4\n"),
    );
    let (_workspace, cx) = open_with(cx, &host, None, with_vim());
    act(cx, ToggleVim);
    run(cx, "zz: record a scene");
    let started = only_recording(&host);
    let head = read_scene(&started);
    assert_eq!(
        head.config.as_deref(),
        Some("keymap = \"plain\"\n\n[editor]\nfont_size = 16.0\n")
    );
    assert_eq!(started.body, None);
    assert!(head.open.is_empty() && head.files.is_empty());
}

/// ログには数とフォルダの名前（日時）だけ。打ったキーは debug 以上の行に出ない
#[gpui_kit::test]
fn the_log_has_counts_but_no_keys(cx: &mut TestAppContext) {
    let host = host_with_file();
    let (workspace, cx) = open_with(cx, &host, None, with_vim());
    open_path(&workspace, cx, "/w/a.txt");
    let lines = capture_log(|| {
        run(cx, "zz: record a scene");
        strokes(cx, &["i", "q", "z", "v"]);
        wait(cx, 300);
        click(cx, "recording-mark");
    });
    let name = only_recording(&host).name;
    let texts: Vec<&str> = lines
        .iter()
        .filter(|line| line.text.starts_with("recording."))
        .map(|line| line.text.as_str())
        .collect();
    assert_eq!(
        texts,
        [
            "recording.started".to_string(),
            "recording.stopped inputs=4 steps=1 unplayable=0".to_string(),
            format!("recording.saved folder={name} steps=1 unplayable=0"),
        ]
    );
    let leaked: Vec<&str> = lines
        .iter()
        .filter(|line| line.level <= log::Level::Debug && line.text.contains("iqzv"))
        .map(|line| line.text.as_str())
        .collect();
    assert!(leaked.is_empty(), "{leaked:?}");
}

/// 入力が 1 秒途切れたら、そこまでの場面を裏で書き直す（落ちても残る）。新しい入力がなければ書き直さない
#[gpui_kit::test]
fn a_pause_writes_the_scene_so_far(cx: &mut TestAppContext) {
    let host = host_with_file();
    let (workspace, cx) = open_with(cx, &host, None, with_vim());
    open_path(&workspace, cx, "/w/a.txt");
    run(cx, "zz: record a scene");
    wait(cx, 2000);
    assert_eq!(only_recording(&host).rewrites, 0);
    strokes(cx, &["j"]);
    wait(cx, 500);
    assert_eq!(only_recording(&host).rewrites, 0);
    wait(cx, 1000);
    let written = only_recording(&host);
    assert_eq!(written.rewrites, 1);
    assert_eq!(steps(&read_scene(&written)), ["keys \"j\""]);
    wait(cx, 3000);
    assert_eq!(only_recording(&host).rewrites, 1);
    assert!(recording(&workspace, cx));
    click(cx, "recording-mark");
    let saved = only_recording(&host);
    assert_eq!(saved.rewrites, 2);
    assert_eq!(steps(&read_scene(&saved)), ["keys \"j\""]);
}

/// 入力が 5000 個に達したら止めて、上限で止めたことを知らせる
#[gpui_kit::test]
fn too_many_inputs_stop_the_recording(cx: &mut TestAppContext) {
    let host = host_with_file();
    let (workspace, cx) = open_with(cx, &host, None, with_vim());
    open_path(&workspace, cx, "/w/a.txt");
    run(cx, "zz: record a scene");
    cx.update(|_, cx| {
        for _ in 0..4999 {
            Recorder::push(
                Input::Unplayable("click with a side button".to_string()),
                cx,
            );
        }
    });
    wait(cx, 500);
    assert!(recording(&workspace, cx));
    strokes(cx, &["j"]);
    wait(cx, 300);
    assert!(!recording(&workspace, cx));
    let saved = only_recording(&host);
    assert_eq!(
        last_notice(&workspace, cx),
        Some(format!(
            "Recording stopped at the limit (10 minutes or 5000 inputs). Recorded 1 steps: {RECORDINGS_DIR}/{}",
            saved.name
        ))
    );
    assert_eq!(steps(&read_scene(&saved)), ["keys \"j\""]);
}

/// 10 分たったら止める（入力がなくても）
#[gpui_kit::test]
fn ten_minutes_stop_the_recording(cx: &mut TestAppContext) {
    let host = host_with_file();
    let (workspace, cx) = open_with(cx, &host, None, with_vim());
    open_path(&workspace, cx, "/w/a.txt");
    run(cx, "zz: record a scene");
    strokes(cx, &["j"]);
    wait(cx, 10 * 60 * 1000 - 500);
    assert!(recording(&workspace, cx));
    wait(cx, 500);
    assert!(!recording(&workspace, cx));
    assert!(
        last_notice(&workspace, cx)
            .is_some_and(|notice| notice.starts_with("Recording stopped at the limit")),
    );
    let scene = read_scene(&only_recording(&host));
    assert_eq!(steps(&scene), ["keys \"j\""]);
}

/// ウインドウを閉じる時・終了する時は、止めて書き出す（知らせない）。記録していなければ何もしない
#[gpui_kit::test]
fn closing_stops_and_writes(cx: &mut TestAppContext) {
    let host = host_with_file();
    let (workspace, cx) = open_with(cx, &host, None, with_vim());
    open_path(&workspace, cx, "/w/a.txt");
    run(cx, "zz: record a scene");
    strokes(cx, &["j", "l"]);
    let notice = last_notice(&workspace, cx);
    workspace.update(cx, |workspace, cx| workspace.stop_recording_on_exit(cx));
    assert!(!recording(&workspace, cx));
    let saved = only_recording(&host);
    assert_eq!(saved.rewrites, 1);
    assert_eq!(steps(&read_scene(&saved)), ["keys \"jl\""]);
    assert_eq!(last_notice(&workspace, cx), notice);
    workspace.update(cx, |workspace, cx| workspace.stop_recording_on_exit(cx));
    assert_eq!(only_recording(&host).rewrites, 1);
    assert_eq!(last_notice(&workspace, cx), notice);
}

/// 選んでいるタブの、本文のバイトの位置 `offset` の文字を押す所
fn text_point(
    workspace: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    offset: usize,
) -> Point<Pixels> {
    workspace.read_with(cx, |workspace, cx| {
        let view = workspace.selected_document().unwrap().read(cx);
        view.point_at_offset(offset, cx).unwrap()
    })
}

/// 本文を押すと、行と桁の手順になる。本文の外・修飾キーつきは、座標つきの覚え書きになる
#[gpui_kit::test]
fn clicks_in_the_text_become_lines_and_columns(cx: &mut TestAppContext) {
    let host = host_with_file();
    let (workspace, cx) = open_with(cx, &host, None, with_vim());
    open_path(&workspace, cx, "/w/a.txt");
    run(cx, "zz: record a scene");
    // 2 行目の 2 桁目（`y`。行の最後の文字は、左半分を押しても行の終わりに当たる）
    let at = text_point(&workspace, cx, 5);
    cx.simulate_click(at, Modifiers::none());
    wait(cx, 400);
    let from = text_point(&workspace, cx, 1);
    // 修飾キーつき
    cx.simulate_click(from, Modifiers::shift());
    wait(cx, 400);
    // 本文の外（ステータスバーの左の端）
    let outside = cx.update(|window, _| {
        let size = window.viewport_size();
        point(px(2.), size.height - px(4.))
    });
    cx.simulate_click(outside, Modifiers::none());
    wait(cx, 400);
    click(cx, "recording-mark");
    let saved = only_recording(&host);
    let scene = read_scene(&saved);
    assert_eq!(
        steps(&scene),
        ["click Left editor line 2 column 2"],
        "{}",
        saved.scene
    );
    let notes: Vec<&str> = saved
        .scene
        .lines()
        .filter(|line| line.starts_with("# not recorded: click"))
        .collect();
    assert_eq!(notes.len(), 2, "{}", saved.scene);
    assert!(notes[0].ends_with("(with shift)"), "{notes:?}");
    assert!(notes[1].ends_with("(outside the text)"), "{notes:?}");
}

/// ID の付いた要素の真ん中
fn center(cx: &mut VisualTestContext, id: impl Into<ElementId>) -> Point<Pixels> {
    let id = id.into();
    cx.update(|window, _| window.find(id).bounds().center())
}

/// 左ボタンを `from` で押し、`to` まで動かして離す（OS が送る順）
fn drag(cx: &mut VisualTestContext, from: Point<Pixels>, to: Point<Pixels>) {
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(to, Some(MouseButton::Left), Modifiers::none());
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
}

/// 本文の上のドラッグは、押した所と離した所の行と桁の手順 `drag` になる。本文の外で離したものは覚え書き
#[gpui_kit::test]
fn drags_in_the_text_become_drag_steps(cx: &mut TestAppContext) {
    let host = host_with_file();
    let (workspace, cx) = open_with(cx, &host, None, with_vim());
    open_path(&workspace, cx, "/w/a.txt");
    run(cx, "zz: record a scene");
    let from = text_point(&workspace, cx, 1);
    let to = text_point(&workspace, cx, 5);
    drag(cx, from, to);
    wait(cx, 400);
    let outside = cx.update(|window, _| {
        let size = window.viewport_size();
        point(px(2.), size.height - px(4.))
    });
    drag(cx, from, outside);
    wait(cx, 400);
    click(cx, "recording-mark");
    let saved = only_recording(&host);
    assert_eq!(
        steps(&read_scene(&saved)),
        ["drag editor line 1 column 2 to editor line 2 column 2"],
        "{}",
        saved.scene
    );
    assert!(
        saved.scene.contains("# not recorded: drag left from ")
            && saved.scene.contains("(to no named place)"),
        "{}",
        saved.scene
    );
}

/// 表のセルの上のドラッグは、押したセルと離したセルの名前の手順 `drag` になる
#[gpui_kit::test]
fn drags_over_table_cells_become_drag_steps(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/t.csv", "a,b,c\n1,2,3\n4,5,6\n"));
    let (workspace, cx) = open_with(cx, &host, None, with_vim());
    open_path(&workspace, cx, "/w/t.csv");
    run(cx, "zz: record a scene");
    // A2（行 1・列 0）から C3（行 2・列 2）へ
    let cell = |cx: &mut VisualTestContext, row: usize, column: usize| {
        center(cx, ("table-pane-cell", (row << 32) | column))
    };
    let from = cell(cx, 1, 0);
    let to = cell(cx, 2, 2);
    drag(cx, from, to);
    wait(cx, 400);
    click(cx, "recording-mark");
    let saved = only_recording(&host);
    assert_eq!(
        steps(&read_scene(&saved)),
        ["drag table cell A2 to table cell C3"],
        "{}",
        saved.scene
    );
}

/// 左ボタンを、OS が数えた続けて押した回数 `count` とともに押して離す
fn press_counted(cx: &mut VisualTestContext, at: Point<Pixels>, count: usize) {
    cx.simulate_event(MouseDownEvent {
        button: MouseButton::Left,
        position: at,
        modifiers: Modifiers::none(),
        click_count: count,
        first_mouse: false,
    });
    cx.simulate_event(MouseUpEvent {
        button: MouseButton::Left,
        position: at,
        modifiers: Modifiers::none(),
        click_count: count,
    });
}

/// 本文のダブルクリックは、1 回目の行と桁の手順 `click` に `clicks = 2` を添えたものになる
#[gpui_kit::test]
fn double_clicks_in_the_text_become_two_clicks(cx: &mut TestAppContext) {
    let host = host_with_file();
    let (workspace, cx) = open_with(cx, &host, None, with_vim());
    open_path(&workspace, cx, "/w/a.txt");
    run(cx, "zz: record a scene");
    let at = text_point(&workspace, cx, 4);
    press_counted(cx, at, 1);
    wait(cx, 200);
    press_counted(cx, at, 2);
    wait(cx, 400);
    click(cx, "recording-mark");
    let saved = only_recording(&host);
    assert_eq!(
        steps(&read_scene(&saved)),
        ["click Left editor line 2 x2"],
        "{}",
        saved.scene
    );
    assert!(saved.scene.contains("clicks = 2\n"), "{}", saved.scene);
}

/// 表のセルのダブルクリックは、セルの名前の手順 `click` に `clicks = 2` を添えたものになる
#[gpui_kit::test]
fn double_clicks_on_table_cells_become_two_clicks(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/t.csv", "a,b,c\n1,2,3\n4,5,6\n"));
    let (workspace, cx) = open_with(cx, &host, None, with_vim());
    open_path(&workspace, cx, "/w/t.csv");
    run(cx, "zz: record a scene");
    let at = center(cx, ("table-pane-cell", (1_usize << 32) | 1));
    press_counted(cx, at, 1);
    press_counted(cx, at, 2);
    wait(cx, 400);
    cx.simulate_keystrokes("escape");
    click(cx, "recording-mark");
    let saved = only_recording(&host);
    assert_eq!(
        steps(&read_scene(&saved)),
        ["click Left table cell B2 x2", "keys \"<Esc>\""],
        "{}",
        saved.scene
    );
}

/// 表のセルを押すと、セルの名前の手順になる
#[gpui_kit::test]
fn clicks_on_table_cells_become_cell_names(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/t.csv", "a,b,c\n1,2,3\n4,5,6\n"));
    let (workspace, cx) = open_with(cx, &host, None, with_vim());
    open_path(&workspace, cx, "/w/t.csv");
    run(cx, "zz: record a scene");
    // B2（行 1・列 1。どちらも 0 から）
    click(cx, ("table-pane-cell", (1_usize << 32) | 1));
    wait(cx, 400);
    click(cx, "recording-mark");
    let scene = read_scene(&only_recording(&host));
    assert_eq!(steps(&scene), ["click Left table cell B2"]);
}

/// ホイールは、場面の向き（下が正）の目盛りになる。続けて回したものは 1 つにまとめる
#[gpui_kit::test]
fn wheels_become_notches_downward(cx: &mut TestAppContext) {
    let host = host_with_file();
    let (workspace, cx) = open_with(cx, &host, None, with_vim());
    open_path(&workspace, cx, "/w/a.txt");
    run(cx, "zz: record a scene");
    let at = text_point(&workspace, cx, 0);
    let scroll = |cx: &mut VisualTestContext, delta: ScrollDelta| {
        cx.simulate_event(ScrollEvent {
            position: at,
            delta,
            ..ScrollEvent::default()
        });
    };
    // GPUI の負は下（場面の正）
    scroll(cx, ScrollDelta::Lines(point(0., -3.)));
    scroll(cx, ScrollDelta::Lines(point(0., -3.)));
    wait(cx, 400);
    scroll(cx, ScrollDelta::Lines(point(0., 3.)));
    wait(cx, 400);
    click(cx, "recording-mark");
    let saved = only_recording(&host);
    let scene = read_scene(&saved);
    let [x, y] = [at.x, at.y].map(|side| f64::from(side.as_f32()));
    assert_eq!(
        steps(&scene),
        [
            format!("wheel 2 at {:?}", [x, y]),
            format!("wheel -1 at {:?}", [x, y]),
        ],
        "{}",
        saved.scene
    );
}

/// 横のホイールは、場面の向き（右が正）の手順 `wheel_sideways` になる。縦と横を一度に回したものは、縦と横の
/// 2 つの手順になる
#[gpui_kit::test]
fn sideways_wheels_become_wheel_sideways_steps(cx: &mut TestAppContext) {
    let host = host_with_file();
    let (workspace, cx) = open_with(cx, &host, None, with_vim());
    open_path(&workspace, cx, "/w/a.txt");
    run(cx, "zz: record a scene");
    let at = text_point(&workspace, cx, 0);
    let scroll = |cx: &mut VisualTestContext, delta: ScrollDelta| {
        cx.simulate_event(ScrollEvent {
            position: at,
            delta,
            ..ScrollEvent::default()
        });
    };
    // GPUI の負は右（場面の正）
    scroll(cx, ScrollDelta::Lines(point(-3., 0.)));
    scroll(cx, ScrollDelta::Lines(point(-3., 0.)));
    wait(cx, 400);
    scroll(cx, ScrollDelta::Lines(point(3., -3.)));
    wait(cx, 400);
    click(cx, "recording-mark");
    let saved = only_recording(&host);
    let [x, y] = [at.x, at.y].map(|side| f64::from(side.as_f32()));
    assert_eq!(
        steps(&read_scene(&saved)),
        [
            format!("wheel_sideways 2 at {:?}", [x, y]),
            format!("wheel 1 at {:?}", [x, y]),
            format!("wheel_sideways -1 at {:?}", [x, y]),
        ],
        "{}",
        saved.scene
    );
    assert!(!saved.scene.contains("not recorded"), "{}", saved.scene);
}

/// ウインドウが前から外れた・戻ったことは、手順 `window` になる
#[gpui_kit::test]
fn window_focus_changes_become_window_steps(cx: &mut TestAppContext) {
    let host = host_with_file();
    let (workspace, cx) = open_with(cx, &host, None, with_vim());
    open_path(&workspace, cx, "/w/a.txt");
    run(cx, "zz: record a scene");
    cx.deactivate_window();
    wait(cx, 1000);
    cx.update(|window, _| window.activate_window());
    wait(cx, 400);
    click(cx, "recording-mark");
    let saved = only_recording(&host);
    assert_eq!(
        steps(&read_scene(&saved)),
        ["window deactivate", "window activate"],
        "{}",
        saved.scene
    );
    assert!(saved.scene.contains("after = 1000\n"), "{}", saved.scene);
}

/// ウインドウの大きさを変えると、大きさの手順になる（続けて変えたら最後の大きさ）
#[gpui_kit::test]
fn resizing_becomes_a_step(cx: &mut TestAppContext) {
    let host = host_with_file();
    let (workspace, cx) = open_with(cx, &host, None, with_vim());
    open_path(&workspace, cx, "/w/a.txt");
    run(cx, "zz: record a scene");
    cx.simulate_resize(size(px(700.), px(500.)));
    cx.simulate_resize(size(px(800.), px(600.)));
    wait(cx, 400);
    click(cx, "recording-mark");
    let scene = read_scene(&only_recording(&host));
    assert_eq!(steps(&scene), ["resize to [800, 600]"]);
}

/// 日本語入力の文字を、選んでいるタブの本文に打つ（`marked` なら変換の途中）
fn ime(workspace: &Entity<Workspace>, cx: &mut VisualTestContext, text: &str, marked: bool) {
    let view = workspace.read_with(cx, |workspace, _| {
        workspace.selected_document().unwrap().clone()
    });
    cx.update(|window, cx| DocumentView::type_by_ime(&view, text, marked, window, cx));
    cx.run_until_parked();
}

/// 日本語入力で確定した文字（打鍵で説明のつかない本文の直の編集）は、手順 `text` になる。打鍵で打った文字・
/// 貼り付けは、キーの手順だけ（文字は二重にしない）。変換の途中は記録せず、確定した文字だけ。取り消した変換は
/// 何も残さない
#[gpui_kit::test]
fn committed_text_becomes_a_text_step(cx: &mut TestAppContext) {
    let host = host_with_file();
    let (workspace, cx) = open_with(cx, &host, None, with_vim());
    open_path(&workspace, cx, "/w/a.txt");
    run(cx, "zz: record a scene");
    strokes(cx, &["i", "a", "b"]);
    wait(cx, 300);
    ime(&workspace, cx, "日本", false);
    wait(cx, 300);
    // 変換の途中（読み → 変換）と確定
    ime(&workspace, cx, "ご", true);
    wait(cx, 200);
    ime(&workspace, cx, "語", true);
    wait(cx, 200);
    ime(&workspace, cx, "語", false);
    wait(cx, 300);
    // 取り消した変換（下線の文字を消して終わる）
    ime(&workspace, cx, "か", true);
    wait(cx, 200);
    ime(&workspace, cx, "", false);
    wait(cx, 300);
    strokes(cx, &["escape"]);
    wait(cx, 300);
    click(cx, "recording-mark");
    let saved = only_recording(&host);
    assert_eq!(
        steps(&read_scene(&saved)),
        [
            "keys \"iab\"",
            "text \"日本\"",
            "text \"語\"",
            "keys \"<Esc>\"",
        ],
        "{}",
        saved.scene
    );
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("ab日本語abc\nxyz\n")
    );
}
