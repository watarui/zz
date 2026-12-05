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

use gpui_kit::TestAppContext;
use zz_core::app::diff::{Diff, Side};
use zz_core::config::AppConfig;

use super::{colored, open, table};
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
    let _ = open(cx, "large.csv", &old, colored);
    eprintln!("open as text: {:?}", started.elapsed());

    // 折り返しの計算がどれだけかを見る（CSV は既定で折り返さないので、設定で折り返す）
    let started = Instant::now();
    let _ = open(cx, "large.csv", &old, |config| {
        colored(config);
        config.csv.soft_wrap = true;
    });
    eprintln!("open as text with wrapping: {:?}", started.elapsed());

    let started = Instant::now();
    let diff = {
        let _span = crate::telemetry::span("diff.build");
        Diff::new(
            Side {
                title: "old.csv".to_string(),
                text: old.into(),
            },
            Side {
                title: "new.csv".to_string(),
                text: new.into(),
            },
        )
    };
    let host: Arc<dyn crate::host::Host> = Arc::new(MemoryHost::default());
    let (_view, cx) = cx
        .add_window_view(|window, cx| DiffView::new(diff, AppConfig::default(), host, window, cx));
    cx.run_until_parked();
    eprintln!("compare: {:?}", started.elapsed());

    eprintln!("{}", crate::telemetry::report());
}
