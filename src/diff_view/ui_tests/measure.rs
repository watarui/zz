//! 大きいファイルどうし（10 MB くらいと 50 MB の CSV）の差分で、差分のタブを開く・計算する・動く・上のバーで
//! 切り替える操作 1 回が、画面のスレッドをどれだけ止めるかを測る（落とさない。時間を並べるだけ）。
//!
//! 操作ごとに、送ってから描き終えるまでの時間を出し、100 ミリ秒を超えたものに `HEAVY`、1 秒を超えたものに `HANG` を
//! 付ける。テスト用の実行環境は裏の仕事も同じスレッドで済ませるので、裏へ回している差分の計算は `(background)` と
//! 書いたものが実際には画面を止めない。
//!
//! 速さを見るので release で、1 つずつ動かす（名前が前で一致するものがあるので `--exact` で）:
//!
//! ```sh
//! cargo test --release -p zz -- --ignored --nocapture --exact \
//!     diff_view::ui_tests::measure::measure_large_diff
//! ```
//!
//! - `measure_large_diff` / `measure_huge_diff`: 少し変えた CSV どうしの差分を開く・動く・切り替える
//! - `measure_large_csv_diff_toggles`（`_replaced`）: CSV どうしの差分で、上のバーの折り返しと並べ方を往復する
//!   （1 回ずつと連打）
//! - `measure_large_csv_compare`: 変えた行の割合ごとに、差分のタブを開いて計算し終えるまで

use std::fmt::Write as _;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    AppContext as _, Entity, InputEvent as _, Modifiers, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, TestAppContext, VisualTestContext,
};
use zz_core::app::diff::{DiffInput, Granularity};
use zz_core::config::AppConfig;
use zz_core::sheet::Delimiter;

use crate::actions::{ToggleDiffLayout, ToggleDiffScope};
use crate::diff_view::DiffView;
use crate::host::memory::MemoryHost;
use crate::test_support::{DiffHolder, act, click, keys, render, settle_frames};

const SIZE: usize = 10 * 1024 * 1024;

/// 10 万行 × 10 列ほどの CSV
fn wide_csv(size: usize) -> String {
    let mut text = String::with_capacity(size + 128);
    text.push_str("id,name,city,a,b,c,d,e,f,g\n");
    let mut row = 0;
    while text.len() < size {
        let _ = writeln!(
            text,
            "{row},name {},city {},{},{},{},{},{},{},fox {}",
            row % 97,
            row % 13,
            row * 7 % 1000,
            row * 11 % 1000,
            row * 13 % 1000,
            row * 17 % 1000,
            row * 19 % 1000,
            row * 23 % 1000,
            row % 5,
        );
        row += 1;
    }
    text
}

/// 1000 行ごとに 1 行の値を変え、5000 行ごとに 1 行を足した版
fn edited(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 4096);
    for (index, line) in text.lines().enumerate() {
        if index % 1000 == 500 {
            out.push_str(&line.replace("name", "NAME"));
        } else {
            out.push_str(line);
        }
        out.push('\n');
        if index % 5000 == 2500 {
            out.push_str("added,row,0,\"\"\n");
        }
    }
    out
}

/// `every` 行ごとに 1 行の値を変えた版（1 なら全行）
fn changed_every(text: &str, every: usize) -> String {
    let mut out = String::with_capacity(text.len() + 4096);
    for (index, line) in text.lines().enumerate() {
        if index % every == every / 2 {
            out.push_str(&line.replace("name", "NAME"));
        } else {
            out.push_str(line);
        }
        out.push('\n');
    }
    out
}

/// 操作 1 回（送ってから描き終えるまで）の時間を出す。次のフレームの仕事がなくなるまでフレームを進めたところまでを
/// 測る
fn timed(cx: &mut VisualTestContext, label: &str, run: impl FnOnce(&mut VisualTestContext)) {
    let started = Instant::now();
    run(cx);
    settle_frames(cx);
    let elapsed = started.elapsed();
    let mark = if elapsed >= Duration::from_secs(1) {
        "  HANG"
    } else if elapsed >= Duration::from_millis(100) {
        "  HEAVY"
    } else {
        ""
    };
    eprintln!(
        "{label:<58} {:>10.2} ms{mark}",
        elapsed.as_secs_f64() * 1000.
    );
}

/// キーの並びを 1 回の操作として測る
fn key(cx: &mut VisualTestContext, label: &str, typed: &str) {
    timed(cx, label, |cx| keys(cx, typed));
}

/// キーを 1 つずつ測る（打ち込みの 1 文字ごとの重さ）
fn each(cx: &mut VisualTestContext, label: &str, typed: &[&str]) {
    for one in typed {
        key(cx, &format!("{label} [{one}]"), one);
    }
}

/// 少し変えた CSV どうしを比べる（差分のタブを開くまで・計算が済んで描くまで・差分の一覧を動く）
fn measure_diff(cx: &mut TestAppContext, old: &str) {
    eprintln!("csv: {} bytes, {} lines", old.len(), old.lines().count());
    let side = |title: &str, text: Arc<str>| DiffInput {
        title: title.into(),
        text,
    };
    let new = edited(old);
    let (old, new) = (side("old.csv", old.into()), side("new.csv", new.into()));
    let host: Arc<dyn crate::host::Host> = Arc::new(MemoryHost::default());
    cx.update(|cx| {
        // 動きは減らす（端を越えたスクロールの戻りが試験用の時計では終わらず、フレームを進めても落ち着かない）
        cx.set_reduce_motion(true);
        gpui_kit::init(cx);
        crate::shortcuts::bind(cx);
        crate::theme::load(cx);
    });
    let (holder, cx) = cx.add_window_view(|_, _| DiffHolder(None));
    cx.update(|window, _| window.activate_window());
    let started = Instant::now();
    let view = cx.update(|window, cx| {
        let config = AppConfig::default();
        let view = cx.new(|cx| DiffView::new(old, new, config, host, window, cx));
        holder.update(cx, |holder, _| holder.0 = Some(view.clone()));
        gpui_kit::test::TestWindowExt::render_frame(window, cx);
        view
    });
    eprintln!(
        "diff: the tab is shown (computing) in {:?}",
        started.elapsed()
    );
    cx.run_until_parked();
    render(cx);
    let counts = view.read_with(cx, |view, _| view.diff().counts());
    eprintln!(
        "diff: computed (background) and drawn in {:?} ({:?}, +{} -{})",
        started.elapsed(),
        view.read_with(cx, |view, _| view.diff().status()),
        counts.added,
        counts.removed
    );
    cx.update(|window, cx| view.update(cx, |view, cx| view.on_selected(window, cx)));
    cx.run_until_parked();
    each(cx, "diff: next change", &["]c", "]c", "]c"]);
    key(cx, "diff: j", "j");
    key(cx, "diff: G", "G");
    key(cx, "diff: previous change", "[c");
    key(cx, "diff: gg", "gg");
    timed(cx, "diff: show all lines", |cx| act(cx, ToggleDiffScope));
    each(cx, "diff: next change (all lines)", &["]c", "]c"]);
    key(cx, "diff: G (all lines)", "G");
    key(cx, "diff: previous change (all lines)", "[c");
    timed(cx, "diff: side by side", |cx| act(cx, ToggleDiffLayout));
    each(cx, "diff: next change (side by side)", &["]c", "]c"]);
    key(cx, "diff: G (side by side)", "G");
    timed(cx, "diff: changes only again", |cx| {
        act(cx, ToggleDiffScope);
    });
    eprintln!("{}", crate::instrument::report());
}

#[gpui_kit::test]
#[ignore = "測るだけ（手で動かす。release で）"]
fn measure_large_diff(cx: &mut TestAppContext) {
    measure_diff(cx, &wide_csv(SIZE));
}

/// 行数に対する伸び方を見る（50 MB・100 万行ほど）
#[gpui_kit::test]
#[ignore = "測るだけ（手で動かす。release で）"]
fn measure_huge_diff(cx: &mut TestAppContext) {
    measure_diff(cx, &wide_csv(5 * SIZE));
}

/// 一覧の画面の折り返しの状態（上下なら 1 つ、左右なら左・右）
fn listing_soft_wraps(view: &Entity<DiffView>, cx: &mut VisualTestContext) -> Vec<bool> {
    view.read_with(cx, |view, cx| {
        view.listing_views()
            .iter()
            .map(|listing| listing.read(cx).soft_wraps())
            .collect()
    })
}

/// 待ち行列にたまったクリックが、止まっていた画面のスレッドに一度に届いたのと同じように、
/// `ids` のボタンを描き直さずに続けて押す（ボタンの位置は、押す前に描いた画面のもの）
fn burst(cx: &mut VisualTestContext, ids: &[&'static str]) {
    cx.update(|window, cx| {
        window.render_frame(cx);
        let positions: Vec<_> = ids
            .iter()
            .map(|id| window.find(*id).bounds().center())
            .collect();
        let modifiers = Modifiers::default();
        for position in positions {
            let (button, click_count) = (MouseButton::Left, 1);
            let events = [
                MouseMoveEvent {
                    position,
                    pressed_button: None,
                    modifiers,
                }
                .to_platform_input(),
                MouseDownEvent {
                    button,
                    position,
                    modifiers,
                    click_count,
                    first_mouse: false,
                }
                .to_platform_input(),
                MouseUpEvent {
                    button,
                    position,
                    modifiers,
                    click_count,
                }
                .to_platform_input(),
            ];
            for event in events {
                window.dispatch_event(event, cx);
            }
        }
    });
}

/// 10 万行 × 10 列ほどの CSV で、[`wide_csv`] とはどの行も違うもの（別のファイルどうしを比べたとき）
fn other_csv(size: usize) -> String {
    let mut text = String::with_capacity(size + 128);
    text.push_str("year,industry,area,count,a,b,c,d,e,f\n");
    let mut row = 0;
    while text.len() < size {
        let _ = writeln!(
            text,
            "{},industry {},area {},{},{},{},{},{},{},cat {}",
            2000 + row % 27,
            row % 89,
            row % 31,
            row * 3 % 1000,
            row * 29 % 1000,
            row * 31 % 1000,
            row * 37 % 1000,
            row * 41 % 1000,
            row * 43 % 1000,
            row % 7,
        );
        row += 1;
    }
    text
}

/// 少し変えた CSV どうし（変わった行は 1000 行に 1 行ほど）
#[gpui_kit::test]
#[ignore = "測るだけ（手で動かす。release で）"]
fn measure_large_csv_diff_toggles(cx: &mut TestAppContext) {
    let old = wide_csv(SIZE);
    let new = edited(&old);
    measure_toggles(cx, old, new);
}

/// どの行も違う CSV どうし（別のファイルを比べた。変更箇所だけでも両方の全行が並び、計算は時間の上限で打ち切る）
#[gpui_kit::test]
#[ignore = "測るだけ（手で動かす。release で）"]
fn measure_large_csv_diff_toggles_replaced(cx: &mut TestAppContext) {
    measure_toggles(cx, wide_csv(SIZE), other_csv(SIZE));
}

/// CSV どうし（比較のコマンドで開くのと同じく、行の中はセルごとに比べる）の差分で、
/// 上のバーの折り返しと並べ方を往復する。変更箇所だけと全行の両方で、1 回ずつと連打（描き直さずに 5 回）を測る。
///
/// テストの実行環境の文字の計測は何もしない偽物（`NoopTextSystem`。1 文字を決まった幅にするだけ）なので、
/// 折り返しの計算（全行を幅で測る）は実機よりずっと軽く出る。実機の重さはログの `perf.slow` の行で見る
fn measure_toggles(cx: &mut TestAppContext, old: String, new: String) {
    eprintln!(
        "csv: {} / {} bytes, {} / {} lines",
        old.len(),
        new.len(),
        old.lines().count(),
        new.lines().count()
    );
    let side = |title: &str, text: String| DiffInput {
        title: title.into(),
        text: text.into(),
    };
    let (old, new) = (side("old.csv", old), side("new.csv", new));
    let host: Arc<dyn crate::host::Host> = Arc::new(MemoryHost::default());
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::shortcuts::bind(cx);
        crate::theme::load(cx);
    });
    let (holder, cx) = cx.add_window_view(|_, _| DiffHolder(None));
    cx.update(|window, _| window.activate_window());
    let started = Instant::now();
    let view = cx.update(|window, cx| {
        let config = AppConfig::default();
        let granularity = Granularity::Cells(Delimiter::Comma);
        let view = cx
            .new(|cx| DiffView::with_granularity(old, new, granularity, config, host, window, cx));
        holder.update(cx, |holder, _| holder.0 = Some(view.clone()));
        view
    });
    cx.run_until_parked();
    render(cx);
    let (status, rows) = view.read_with(cx, |view, cx| {
        let rows = view
            .listing_views()
            .first()
            .map_or(0, |listing| listing.read(cx).text(cx).lines().count());
        (view.diff().status(), rows)
    });
    eprintln!(
        "diff: computed (background) and drawn in {:?} ({status:?}, {rows} rows, wraps: {:?})",
        started.elapsed(),
        listing_soft_wraps(&view, cx)
    );
    cx.update(|window, cx| view.update(cx, |view, cx| view.on_selected(window, cx)));
    cx.run_until_parked();
    let soft_wraps = |cx: &mut VisualTestContext| {
        eprintln!("{:<58} {:?}", "  wraps", listing_soft_wraps(&view, cx));
    };
    let alternating = [
        "diff-split",
        "diff-unified",
        "diff-split",
        "diff-unified",
        "diff-split",
    ];
    for scope in ["changes", "all lines"] {
        let label = |what: &str| format!("diff ({scope}): {what}");
        if scope == "all lines" {
            // 選んだ折り返しのまま一覧を作り直す
            timed(cx, &label("show all lines"), |cx| click(cx, "diff-scope"));
            soft_wraps(cx);
        }
        timed(cx, &label("wrap button"), |cx| click(cx, "diff-wrap"));
        soft_wraps(cx);
        timed(cx, &label("wrap button again"), |cx| click(cx, "diff-wrap"));
        soft_wraps(cx);
        timed(cx, &label("split"), |cx| click(cx, "diff-split"));
        timed(cx, &label("unified"), |cx| click(cx, "diff-unified"));
        timed(cx, &label("wrap button x5 at once"), |cx| {
            burst(cx, &["diff-wrap"; 5]);
        });
        soft_wraps(cx);
        timed(cx, &label("split/unified x5 at once"), |cx| {
            burst(cx, &alternating);
        });
        timed(cx, &label("unified"), |cx| click(cx, "diff-unified"));
        timed(cx, &label("wrap button"), |cx| click(cx, "diff-wrap"));
        soft_wraps(cx);
    }
    eprintln!("{}", crate::instrument::report());
}

/// 変えた行の割合ごとに、差分のタブを開いて「計算中」を描くまでと、裏の計算が済んで一覧を描くまでを測る
#[gpui_kit::test]
#[ignore = "測るだけ（手で動かす。release で）"]
fn measure_large_csv_compare(cx: &mut TestAppContext) {
    let old = wide_csv(SIZE);
    eprintln!("csv: {} bytes, {} lines", old.len(), old.lines().count());
    let new = edited(&old);
    let old: Arc<str> = old.into();
    compare(cx, "compare (0.1% of lines changed)", &old, new.into());
    for (label, every) in [
        ("compare (1% of lines changed)", 100),
        ("compare (10% of lines changed)", 10),
        ("compare (all lines changed)", 1),
    ] {
        compare(cx, label, &old, changed_every(&old, every).into());
    }
    eprintln!("{}", crate::instrument::report());
}

/// 差分のタブを開いて「計算中」を描くまでと、裏の計算が済んで一覧を描くまでを測る
fn compare(cx: &mut TestAppContext, label: &str, old: &Arc<str>, new: Arc<str>) {
    let side = |title: &str, text: Arc<str>| DiffInput {
        title: title.into(),
        text,
    };
    let (old, new) = (side("old.csv", old.clone()), side("new.csv", new));
    let host: Arc<dyn crate::host::Host> = Arc::new(MemoryHost::default());
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::theme::load(cx);
    });
    let (holder, cx) = cx.add_window_view(|_, _| DiffHolder(None));
    let started = Instant::now();
    let view = cx.update(|window, cx| {
        let view = cx.new(|cx| DiffView::new(old, new, AppConfig::default(), host, window, cx));
        holder.update(cx, |holder, _| holder.0 = Some(view.clone()));
        window.render_frame(cx);
        view
    });
    let shown = started.elapsed();
    assert!(view.read_with(cx, |view, _| view.is_computing()));
    cx.run_until_parked();
    cx.update(TestWindowExt::render_frame);
    let (status, counts) =
        view.read_with(cx, |view, _| (view.diff().status(), view.diff().counts()));
    eprintln!(
        "{label}: computing shown in {shown:?}, done in {:?} ({status:?}, +{} -{})",
        started.elapsed(),
        counts.added,
        counts.removed
    );
}
