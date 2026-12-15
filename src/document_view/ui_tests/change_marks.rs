//! 変更箇所の印の、出していないわけのログ。テキストのタブは `change_marks.withheld` をまだ書かないので、この 1 本を残す。
//! `host_with` はルーラーのテストも使う。

use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::{Entity, VisualTestContext};
use zz_core::config::AppConfig;
use zz_core::git::{Commit, FileStatus, GitInfo, Head};

use super::super::DocumentView;
use super::open;
use crate::host::memory::MemoryHost;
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

/// HEAD にあって、最後のコミットから変わっていないファイルの git の情報
fn in_head() -> GitInfo {
    GitInfo {
        root: PathBuf::from("/w"),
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
pub(super) fn host_with(path: &str, text: &str, head: Option<&str>) -> Arc<MemoryHost> {
    let host = MemoryHost::default().with_file(path, text);
    Arc::new(match head {
        Some(head) => host
            .with_git_status(path, in_head())
            .with_git_head(path, head.as_bytes()),
        None => host,
    })
}
