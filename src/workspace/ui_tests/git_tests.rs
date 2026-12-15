//! git: 文字コードを指定して開き直したタブを HEAD と比べる（テキストのタブは、文字コードを指定して開き直すことを
//! まだできないので、文書の画面で確かめる）。
//!
//! git は [`Host`](crate::host::Host) 越しに動かす。テストでは `git` を動かさず、[`MemoryHost`] に置いた
//! `HEAD` の中身（`with_git_head`）を返す。ステータスバーの git の表示とメニュー・読み直す時・HEAD との比較
//! （比べる操作）は、テキストのタブの `text_tab::ui_tests` の `git` と `compare` にある。

use std::sync::Arc;

use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::app::diff::DiffInput;
use zz_core::app::tab_title::SideTitle;
use zz_core::encoding::TextEncoding;

use super::{act, open, open_path, selected_diff};
use crate::host::memory::MemoryHost;
use crate::workspace::Workspace;
use crate::workspace::actions::CompareWithHead;

fn side(title: &str, text: &str) -> DiffInput {
    DiffInput {
        title: title.into(),
        text: text.into(),
    }
}

/// 版の目印（`version`）を添えた名前の片側
fn versioned(name: &str, version: &str, text: &str) -> DiffInput {
    DiffInput {
        title: SideTitle::versioned(name, version),
        text: text.into(),
    }
}

/// 選んでいる差分のタブの、変更前と変更後
fn compared(
    workspace: &Entity<Workspace>,
    cx: &mut VisualTestContext,
) -> Option<(DiffInput, DiffInput)> {
    let view = selected_diff(workspace, cx)?;
    Some(view.read_with(cx, |view, _| {
        (view.diff().old().clone(), view.diff().new_side().clone())
    }))
}

/// 文字コードを指定して開き直したタブを HEAD と比べるときは、HEAD の中身もタブの文字コードで読む（判別し直すと
/// 別の文字コードに読み違える）
#[gpui_kit::test]
fn head_contents_are_read_in_the_encoding_the_tab_was_reopened_with(cx: &mut TestAppContext) {
    // EUC-JP の「あい」と判別されるが、Shift_JIS の半角カナ「､｢､､」でもある
    let bytes = [0xA4, 0xA2, 0xA4, 0xA4, b'\n'];
    let host = Arc::new(
        MemoryHost::default()
            .with_bytes("/w/a.txt", &bytes)
            .with_git_head("/w/a.txt", &bytes),
    );
    let (workspace, cx) = open(cx, &host, None);
    open_path(&workspace, cx, "/w/a.txt");
    let view = workspace
        .read_with(cx, |workspace, _| workspace.selected_document().cloned())
        .expect("a document tab");
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.file_op(
                crate::document_view::FileOp::Reopen(TextEncoding::ShiftJis),
                window,
                cx,
            );
        });
    });
    cx.run_until_parked();
    act(cx, CompareWithHead);
    let (old, new) = compared(&workspace, cx).expect("the diff tab is selected");
    assert_eq!(new, side("a.txt", "､｢､､\n"));
    assert_eq!(old, versioned("a.txt", " (HEAD)", "､｢､､\n"));
}
