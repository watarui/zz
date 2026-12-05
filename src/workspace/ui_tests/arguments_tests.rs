//! 起動の引数: `--diff 古い 新しい` の差分のタブ、`パス:行:列` と `+行` のカーソルの位置、開けないときの知らせ。
//!
//! 引数の読み方そのもの（`--help`・知らない引数・候補の順）は `zz-core` の `cli` のテストにある。
//! ここでは、コマンドラインに書いたままの引数を入口（`open_arguments`）に渡して、開いたタブを確かめる。

use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::app::diff::Side;

use super::{
    active_diff, active_path, file, last_told, open, open_arguments, open_with, scratch, selected,
    session, tab_ids, without_vim,
};
use crate::host::memory::MemoryHost;
use crate::workspace::Workspace;

const TEXT: &str = "one\ntwo words\nthree\n";

/// 選んでいるタブのカーソル（バイトのオフセット）
fn cursor(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Option<usize> {
    workspace.read_with(cx, |workspace, cx| {
        workspace
            .active()
            .map(|view| view.read(cx).editor().read(cx).cursor())
    })
}

/// 選んでいる差分のタブの、変更前と変更後
fn compared(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Option<(Side, Side)> {
    let view = active_diff(workspace, cx)?;
    Some(view.read_with(cx, |view, _| {
        (view.diff().old().clone(), view.diff().new_side().clone())
    }))
}

fn side(title: &str, text: &str) -> Side {
    Side {
        title: title.to_string(),
        text: text.into(),
    }
}

// ---- --diff ----

#[gpui_kit::test]
fn diff_opens_a_diff_tab_with_the_first_file_as_old_and_the_second_as_new(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/old.txt", "alpha\nbeta\n")
            .with_file("/w/new.txt", "alpha\ngamma\n"),
    );
    let (workspace, cx) = open(cx, &host, None);
    let failures = open_arguments(&workspace, cx, &["--diff", "/w/old.txt", "/w/new.txt"]);
    assert_eq!(failures, Vec::<String>::new());
    // 始めのスクラッチパッドの右に、差分のタブだけが開く（2 つのファイルのタブは開かない）
    assert_eq!(tab_ids(&workspace, cx), [1, 2]);
    assert_eq!(selected(&workspace, cx), 2);
    let (old, new) = compared(&workspace, cx).expect("the diff tab is selected");
    assert_eq!(old, side("old.txt", "alpha\nbeta\n"));
    assert_eq!(new, side("new.txt", "alpha\ngamma\n"));
}

/// 名前が同じ 2 つのファイルは、渡されたパスで見分ける
#[gpui_kit::test]
fn diff_titles_two_files_of_the_same_name_by_their_paths(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/a/x.txt", "1\n")
            .with_file("/b/x.txt", "2\n"),
    );
    let (workspace, cx) = open(cx, &host, None);
    open_arguments(&workspace, cx, &["--diff", "/a/x.txt", "/b/x.txt"]);
    let (old, new) = compared(&workspace, cx).expect("the diff tab is selected");
    assert_eq!(old, side("/a/x.txt", "1\n"));
    assert_eq!(new, side("/b/x.txt", "2\n"));
}

/// 今の動きのまま: 前回のタブを戻したうえで、差分のタブを足す
#[gpui_kit::test]
fn diff_is_added_to_the_restored_tabs(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/old.txt", "a\n")
            .with_file("/w/new.txt", "b\n"),
    );
    let saved = session(vec![scratch(1, "memo"), scratch(2, "")], 1);
    let (workspace, cx) = open(cx, &host, Some(saved));
    open_arguments(&workspace, cx, &["--diff", "/w/old.txt", "/w/new.txt"]);
    assert_eq!(tab_ids(&workspace, cx), [1, 3, 2]);
    assert_eq!(selected(&workspace, cx), 3);
    assert!(compared(&workspace, cx).is_some());
}

#[gpui_kit::test]
fn diff_with_a_missing_file_is_reported_instead_of_opened(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/old.txt", "a\n"));
    let (workspace, cx) = open(cx, &host, None);
    for arguments in [
        ["--diff", "/w/old.txt", "/w/gone.txt"],
        ["--diff", "/w/gone.txt", "/w/old.txt"],
    ] {
        let failures = open_arguments(&workspace, cx, &arguments);
        assert_eq!(tab_ids(&workspace, cx), [1]);
        assert_eq!(failures.len(), 1, "{failures:?}");
        assert!(
            failures[0].starts_with("Cannot read /w/gone.txt: "),
            "{failures:?}"
        );
        assert_eq!(last_told(&workspace, cx), failures.first().cloned());
    }
}

/// 差分のあとに書いたファイルも開く（引数の順に開き、最後に開いたものを選ぶ）
#[gpui_kit::test]
fn diff_and_files_open_in_the_order_given(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/old.txt", "a\n")
            .with_file("/w/new.txt", "b\n")
            .with_file("/w/c.txt", TEXT),
    );
    let (workspace, cx) = open(cx, &host, None);
    open_arguments(
        &workspace,
        cx,
        &["--diff", "/w/old.txt", "/w/new.txt", "/w/c.txt:2"],
    );
    assert_eq!(tab_ids(&workspace, cx), [1, 2, 3]);
    assert_eq!(active_path(&workspace, cx), Some(PathBuf::from("/w/c.txt")));
    assert_eq!(cursor(&workspace, cx), Some(4));
}

// ---- パス:行:列 ----

#[gpui_kit::test]
fn a_line_suffix_puts_the_cursor_at_the_start_of_that_line(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", TEXT));
    let (workspace, cx) = open(cx, &host, None);
    let failures = open_arguments(&workspace, cx, &["/w/a.txt:2"]);
    assert_eq!(failures, Vec::<String>::new());
    assert_eq!(active_path(&workspace, cx), Some(PathBuf::from("/w/a.txt")));
    assert_eq!(cursor(&workspace, cx), Some(4));
}

#[gpui_kit::test]
fn a_line_and_column_suffix_puts_the_cursor_there(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", TEXT));
    let (workspace, cx) = open(cx, &host, None);
    open_arguments(&workspace, cx, &["/w/a.txt:2:5"]);
    assert_eq!(active_path(&workspace, cx), Some(PathBuf::from("/w/a.txt")));
    // 2 行目（4 から）の 5 文字目 = `w`
    assert_eq!(cursor(&workspace, cx), Some(8));
}

/// 列は文字で数える（バイトではない）
#[gpui_kit::test]
fn the_column_counts_characters(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", "あいう\n"));
    let (workspace, cx) = open(cx, &host, None);
    open_arguments(&workspace, cx, &["/w/a.txt:1:3"]);
    assert_eq!(cursor(&workspace, cx), Some(6));
}

/// その名前のファイルが実際にあるなら、位置として読まずに名前として開く
#[gpui_kit::test]
fn a_file_really_named_with_a_number_suffix_is_opened_as_named(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a", TEXT)
            .with_file("/w/a:2", TEXT)
            .with_file("/w/a:2:3", TEXT),
    );
    let (workspace, cx) = open(cx, &host, None);
    open_arguments(&workspace, cx, &["/w/a:2"]);
    assert_eq!(active_path(&workspace, cx), Some(PathBuf::from("/w/a:2")));
    assert_eq!(cursor(&workspace, cx), Some(0));
    open_arguments(&workspace, cx, &["/w/a:2:3"]);
    assert_eq!(active_path(&workspace, cx), Some(PathBuf::from("/w/a:2:3")));
    assert_eq!(cursor(&workspace, cx), Some(0));
}

/// `a:2:3` で `a` がなく `a:2` があるなら、`a:2` の 3 行目
#[gpui_kit::test]
fn a_name_with_a_colon_can_still_take_a_line(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a:2", TEXT));
    let (workspace, cx) = open(cx, &host, None);
    open_arguments(&workspace, cx, &["/w/a:2:3"]);
    assert_eq!(active_path(&workspace, cx), Some(PathBuf::from("/w/a:2")));
    assert_eq!(cursor(&workspace, cx), Some(14));
}

#[gpui_kit::test]
fn a_line_past_the_end_is_rounded_to_the_last_line(cx: &mut TestAppContext) {
    // 改行で終わらないテキスト: 最後の行は `three`
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", "one\ntwo\nthree"));
    let (workspace, cx) = open(cx, &host, None);
    open_arguments(&workspace, cx, &["/w/a.txt:99"]);
    assert_eq!(cursor(&workspace, cx), Some(8));
    // 0 行目は 1 行目
    open_arguments(&workspace, cx, &["/w/a.txt:0"]);
    assert_eq!(selected(&workspace, cx), 2);
    assert_eq!(cursor(&workspace, cx), Some(0));
}

/// 行の長さを超える列は行の終わり。Vim の Normal モードでは、置ける位置（行の最後の文字）
#[gpui_kit::test]
fn a_column_past_the_end_is_rounded_to_the_end_of_the_line(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", TEXT));
    let (workspace, cx) = open_with(cx, &host, None, without_vim());
    open_arguments(&workspace, cx, &["/w/a.txt:1:99"]);
    assert_eq!(cursor(&workspace, cx), Some(3));
}

#[gpui_kit::test]
fn a_column_past_the_end_is_the_last_character_in_normal_mode(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", TEXT));
    let (workspace, cx) = open(cx, &host, None);
    open_arguments(&workspace, cx, &["/w/a.txt:1:99"]);
    assert_eq!(cursor(&workspace, cx), Some(2));
}

/// 開いているファイルなら、読み直さずにそのタブを選んでカーソルを動かす（まだ画面を作っていないタブでも）
#[gpui_kit::test]
fn a_position_moves_the_cursor_of_a_tab_that_is_already_open(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", TEXT)
            .with_file("/w/b.txt", TEXT),
    );
    let saved = session(vec![scratch(1, ""), file(2, "/w/a.txt")], 1);
    let (workspace, cx) = open(cx, &host, Some(saved));
    open_arguments(&workspace, cx, &["/w/a.txt:3"]);
    assert_eq!(tab_ids(&workspace, cx), [1, 2]);
    assert_eq!(selected(&workspace, cx), 2);
    assert_eq!(cursor(&workspace, cx), Some(14));
    assert_eq!(host.loads(std::path::Path::new("/w/a.txt")), 1);
    // 選んでいるタブにも
    open_arguments(&workspace, cx, &["/w/a.txt:2:2"]);
    assert_eq!(tab_ids(&workspace, cx), [1, 2]);
    assert_eq!(cursor(&workspace, cx), Some(5));
    assert_eq!(host.loads(std::path::Path::new("/w/a.txt")), 1);
}

/// どの読み方のファイルもなければ、書いたままの名前で「開けない」と知らせる
#[gpui_kit::test]
fn a_missing_file_with_a_suffix_is_reported_by_the_name_as_written(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open(cx, &host, None);
    let failures = open_arguments(&workspace, cx, &["/w/gone.txt:3:4"]);
    assert_eq!(tab_ids(&workspace, cx), [1]);
    assert_eq!(failures.len(), 1, "{failures:?}");
    assert!(
        failures[0].starts_with("Cannot open /w/gone.txt:3:4: "),
        "{failures:?}"
    );
    assert_eq!(last_told(&workspace, cx), failures.first().cloned());
}

// ---- +行 ----

#[gpui_kit::test]
fn plus_line_puts_the_cursor_on_that_line_of_the_next_file(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", TEXT)
            .with_file("/w/b.txt", TEXT),
    );
    let (workspace, cx) = open(cx, &host, None);
    open_arguments(&workspace, cx, &["+3", "/w/a.txt", "/w/b.txt"]);
    // 次のファイルだけ。その次は先頭のまま
    assert_eq!(active_path(&workspace, cx), Some(PathBuf::from("/w/b.txt")));
    assert_eq!(cursor(&workspace, cx), Some(0));
    open_arguments(&workspace, cx, &["/w/a.txt"]);
    assert_eq!(cursor(&workspace, cx), Some(14));
}

/// `+行` を書いたら、名前はそのまま使う（末尾の `:数字` を位置として読まない）
#[gpui_kit::test]
fn plus_line_takes_the_name_as_written(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", TEXT));
    let (workspace, cx) = open(cx, &host, None);
    let failures = open_arguments(&workspace, cx, &["+2", "/w/a.txt:3"]);
    assert_eq!(tab_ids(&workspace, cx), [1]);
    assert!(
        failures
            .first()
            .is_some_and(|text| text.starts_with("Cannot open /w/a.txt:3: ")),
        "{failures:?}"
    );
}

// ---- 見える所 ----

/// 選んでいるタブの、見えている行
fn visible_rows(
    workspace: &Entity<Workspace>,
    cx: &mut VisualTestContext,
) -> std::ops::Range<usize> {
    crate::test_support::render(cx);
    workspace
        .read_with(cx, |workspace, cx| {
            workspace
                .active()
                .and_then(|view| view.read(cx).editor().read(cx).visible_row_range())
        })
        .expect("the editor has been laid out")
}

/// 画面の外の行を指定したら、その行が見える所までスクロールする
#[gpui_kit::test]
fn a_far_line_is_scrolled_into_view(cx: &mut TestAppContext) {
    let text = "line\n".repeat(2000);
    let host = Arc::new(MemoryHost::default().with_file("/w/long.txt", &text));
    let (workspace, cx) = open(cx, &host, None);
    // 位置なしで開けば先頭が見えていて、1500 行目は画面の外
    open_arguments(&workspace, cx, &["/w/long.txt"]);
    let rows = visible_rows(&workspace, cx);
    assert!(rows.contains(&0) && !rows.contains(&1499), "{rows:?}");
    open_arguments(&workspace, cx, &["/w/long.txt:1500"]);
    let rows = visible_rows(&workspace, cx);
    assert!(rows.contains(&1499), "{rows:?}");
}
