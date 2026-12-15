//! テキストのタブでは Linux の Vim の Insert モードの Ctrl-V がどこにも届かず貼り付けないので、この 1 本を残す。
//!
//! Linux の Insert の Ctrl-V は、貼り付けのまま（Vim は受けない）。Linux だけのモジュール。

use gpui_kit::TestAppContext;
use zz_core::vim::ModeKind;

use super::{mode, open, press, text};
use crate::test_support::keys;

const LINES: &str = "abcd\n  efgh\nij\nklmn\n";

/// Linux の Insert の Ctrl-V は、エディタコンポーネントの貼り付けのまま（Vim は受けない）
#[gpui_kit::test]
fn ctrl_v_in_insert_mode_still_pastes_on_linux(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", LINES, |_| {});
    crate::test_support::set_clipboard(cx, "XY");
    keys(cx, "i");
    press(cx, "ctrl-v");
    assert_eq!(text(&view, cx), "XYabcd\n  efgh\nij\nklmn\n");
    assert_eq!(mode(&view, cx), ModeKind::Insert);
}
