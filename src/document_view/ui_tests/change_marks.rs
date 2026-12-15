//! 変更箇所の印の、出していないわけのログ。テキストのタブは `change_marks.withheld` をまだ書かないので、この 1 本を残す。

use gpui_kit::{Entity, VisualTestContext};
use zz_core::config::AppConfig;

use super::super::DocumentView;
use super::open;
use crate::test_support::{LogLine, capture_log};

fn set_change_marks(view: &Entity<DocumentView>, on: bool, cx: &mut VisualTestContext) {
    let mut config: AppConfig = view.read_with(cx, |view, _| view.config.clone());
    config.editor.change_marks = on;
    cx.update(|window, cx| {
        view.update(cx, |view, cx| view.set_config(config, window, cx));
    });
    cx.run_until_parked();
}

/// タブを開いただけでは、マークを出していないわけ（`change_marks.withheld`）をログに書かない。そのあと設定を切ると、
/// `reason=disabled` を 1 行書く
#[gpui_kit::test]
fn opening_a_tab_logs_no_withheld_reason(cx: &mut gpui_kit::TestAppContext) {
    let withheld = |lines: &[LogLine]| -> Vec<String> {
        lines
            .iter()
            .filter(|line| line.text.starts_with("change_marks.withheld"))
            .map(|line| line.text.clone())
            .collect()
    };
    let mut opened = None;
    let logged = capture_log(|| opened = Some(open(cx, "a.txt", "abc\n", |_| {})));
    let (view, cx) = opened.expect("タブを開いた");
    assert_eq!(withheld(&logged), [] as [&str; 0]);
    let logged = capture_log(|| set_change_marks(&view, false, cx));
    assert_eq!(withheld(&logged), ["change_marks.withheld reason=disabled"]);
}
