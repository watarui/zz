//! 大きいファイルを「開く」「比べる」ときの処理時間を測る（落とさない。スパンの表を出すだけ）。
//!
//! 直す前と後の値を比べるためのもの。速さを見るので release で動かす:
//!
//! ```sh
//! cargo test --release -p zz measure_large_csv -- --ignored --nocapture
//! ```

use std::fmt::Write as _;
use std::sync::Arc;
use std::time::Instant;

use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render, Styled as _,
    TestAppContext, Window, div,
};
use zz_core::app::diff::DiffInput;
use zz_core::config::AppConfig;

use super::{open, table, text_view};
use crate::diff_view::DiffView;
use crate::host::memory::MemoryHost;

/// 10 MB ほどの CSV（行ごとに少しずつ違う値）
fn large_csv() -> String {
    let mut text = String::from("id,name,value,comment\n");
    let mut row = 0;
    while text.len() < 10 * 1024 * 1024 {
        let _ = writeln!(
            text,
            "{row},name {},{},\"a comment, with a comma\"",
            row % 97,
            row * 7 % 1000
        );
        row += 1;
    }
    text
}

/// 1000 行ごとに 1 行の値を変え、5000 行ごとに 1 行を足した版
pub(super) fn edited(text: &str) -> String {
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

#[gpui_kit::test]
#[ignore = "測るだけ（手で動かす。release で）"]
fn measure_large_csv(cx: &mut TestAppContext) {
    let old = large_csv();
    let new = edited(&old);
    eprintln!("csv: {} bytes, {} lines", old.len(), old.lines().count());

    // 開く経路のうち、文字コードの判別と LF にそろえるところ（本物のファイルなら `file.load` のスパンに入る）
    let started = Instant::now();
    let _ = zz_core::encoding::decode(old.as_bytes());
    eprintln!("decode: {:?}", started.elapsed());

    // 残りは、タブの画面を作る（スパンの document.new など）のと、ウインドウの最初の描画（スパンの外）
    let started = Instant::now();
    let _ = open(cx, "large.csv", &old, table);
    eprintln!("open as a table: {:?}", started.elapsed());

    let started = Instant::now();
    let _ = open(cx, "large.csv", &old, text_view);
    eprintln!("open as text: {:?}", started.elapsed());

    // 折り返しの計算がどれだけかを見る（CSV は既定で折り返さないので、設定で折り返す）
    let started = Instant::now();
    let _ = open(cx, "large.csv", &old, |config| {
        text_view(config);
        config.csv.soft_wrap = true;
    });
    eprintln!("open as text with wrapping: {:?}", started.elapsed());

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

/// 差分ビューアを入れる空の画面（`add_window_view` は裏の仕事まで済ませるので、ウインドウを先に出しておく）
pub(super) struct Holder(pub(super) Option<Entity<DiffView>>);

impl Render for Holder {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().children(self.0.clone())
    }
}

/// 差分のタブを開いて「計算中」を描くまでと、裏の計算が済んで一覧を描くまでを測る
fn compare(cx: &mut TestAppContext, label: &str, old: &Arc<str>, new: Arc<str>) {
    let side = |title: &str, text: Arc<str>| DiffInput {
        title: title.to_string(),
        text,
    };
    let (old, new) = (side("old.csv", old.clone()), side("new.csv", new));
    let host: Arc<dyn crate::host::Host> = Arc::new(MemoryHost::default());
    let (holder, cx) = cx.add_window_view(|_, _| Holder(None));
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
