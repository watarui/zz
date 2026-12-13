//! 起動の引数: `--diff 古い 新しい` の差分のタブ、`パス:行:列` と `+行` のカーソルの位置、開けないときの知らせ、
//! 起動のときにあった空の無題のタブ（作ったもの・セッションから戻したもの）を閉じるか。
//!
//! 引数の読み方そのもの（`--help`・知らない引数・候補の順）は `zz-core` の `cli` のテストにある。
//! ここでは、コマンドラインに書いたままの引数を入口（`open_arguments`）に渡して、開いたタブを確かめる。

use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::{AnyWindowHandle, Entity, TestAppContext, VisualTestContext};
use smol::channel::{Receiver, Sender};
use zz_core::app::diff::DiffInput;
use zz_core::app::document::{DocumentEvent, LanguageChoice};
use zz_core::app::tabs::TabsEvent;

use zz_core::cli::{Invocation, Launch};
use zz_core::config::AppConfig;
use zz_core::syntax::{LanguageDefinition, Languages};

use super::{
    act, file, input, last_notice, notices_shown, open, open_arguments, open_launched, open_with,
    pinned, selected, selected_diff, selected_document_text, selected_path, session, tab_ids,
    untitled, wait_for_persist, without_vim,
};
use crate::actions::{CloseTab, NewTab, Quit};
use crate::host::Session;
use crate::host::memory::MemoryHost;
use crate::test_support::{render, room_at};
use crate::workspace::{Remembered, Workspace};

const TEXT: &str = "one\ntwo words\nthree\n";

/// 選んでいるタブのカーソル（バイトのオフセット）
fn cursor(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Option<usize> {
    workspace.read_with(cx, |workspace, cx| {
        workspace
            .selected_document()
            .map(|view| view.read(cx).editor().read(cx).cursor())
    })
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

fn side(title: &str, text: &str) -> DiffInput {
    DiffInput {
        title: title.into(),
        text: text.into(),
    }
}

// ---- --diff ----

/// 本物の起動と同じ順で始める: 引数から起動の種類を決め、保存されていたセッションを渡してウインドウを作り、
/// 引数を開く。開けなかったものの文面も返す
fn launch<'a>(
    cx: &'a mut TestAppContext,
    host: &Arc<MemoryHost>,
    session: Option<Session>,
    arguments: &[&str],
) -> (Entity<Workspace>, &'a mut VisualTestContext, Vec<String>) {
    let list: Vec<_> = arguments.iter().map(std::ffi::OsString::from).collect();
    let kind = match zz_core::cli::parse(&list) {
        Ok(Invocation::Run(run)) => Launch::of(&run.requests),
        other => unreachable!("the arguments open a window: {other:?}"),
    };
    let (workspace, cx) = open_launched(cx, host, session, AppConfig::default(), kind);
    let failures = open_arguments(&workspace, cx, arguments);
    (workspace, cx, failures)
}

/// 終了するときの書き出しを呼ぶ
fn quit(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) {
    wait_for_persist(cx);
    workspace.update(cx, |workspace, cx| workspace.persist_now(cx));
    cx.run_until_parked();
}

/// 読めないファイル（あるが、読む権限がない）を置く。ない名前は新しいファイルとして開くので、開けないファイルには
/// これを使う
fn with_unreadable(host: MemoryHost, paths: &[&str]) -> Arc<MemoryHost> {
    let host = paths
        .iter()
        .fold(host, |host, path| host.with_file(path, TEXT));
    for path in paths {
        host.set_readable(path, false);
    }
    Arc::new(host)
}

fn two_files() -> Arc<MemoryHost> {
    Arc::new(
        MemoryHost::default()
            .with_file("/w/old.txt", "alpha\nbeta\n")
            .with_file("/w/new.txt", "alpha\ngamma\n")
            .with_file("/w/c.txt", TEXT),
    )
}

#[gpui_kit::test]
fn diff_opens_only_a_diff_tab_with_the_first_file_as_old_and_the_second_as_new(
    cx: &mut TestAppContext,
) {
    let host = two_files();
    let (workspace, cx, failures) =
        launch(cx, &host, None, &["--diff", "/w/old.txt", "/w/new.txt"]);
    assert_eq!(failures, Vec::<String>::new());
    // 差分のタブだけ（始めの空の無題のタブも、2 つのファイルのタブもない）
    assert_eq!(tab_ids(&workspace, cx), [2]);
    assert_eq!(selected(&workspace, cx), 2);
    let (old, new) = compared(&workspace, cx).expect("the diff tab is selected");
    assert_eq!(old, side("old.txt", "alpha\nbeta\n"));
    assert_eq!(new, side("new.txt", "alpha\ngamma\n"));
}

/// CSV どうしの `--diff` は、変わったセルを丸ごと強調する。ふつうのテキストどうしは文字ごと
#[gpui_kit::test]
fn diff_of_two_csv_files_highlights_whole_cells(cx: &mut TestAppContext) {
    let (old, new) = ("id,name\n1,alice\n", "id,name\n1,alike\n");
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/old.csv", old)
            .with_file("/w/new.csv", new)
            .with_file("/w/old.txt", old)
            .with_file("/w/new.txt", new),
    );
    let (workspace, cx, failures) =
        launch(cx, &host, None, &["--diff", "/w/old.csv", "/w/new.csv"]);
    assert_eq!(failures, Vec::<String>::new());
    cx.run_until_parked();
    assert_eq!(super::diff_highlights(&workspace, cx), ["alice", "alike"]);
    let failures = open_arguments(&workspace, cx, &["--diff", "/w/old.txt", "/w/new.txt"]);
    assert_eq!(failures, Vec::<String>::new());
    cx.run_until_parked();
    assert_eq!(super::diff_highlights(&workspace, cx), ["c", "k"]);
}

/// 名前が同じ 2 つのファイルは、渡されたパスで見分ける
#[gpui_kit::test]
fn diff_titles_two_files_of_the_same_name_by_their_paths(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/a/x.txt", "1\n")
            .with_file("/b/x.txt", "2\n"),
    );
    let (workspace, cx, _) = launch(cx, &host, None, &["--diff", "/a/x.txt", "/b/x.txt"]);
    let (old, new) = compared(&workspace, cx).expect("the diff tab is selected");
    assert_eq!(old, side("/a/x.txt", "1\n"));
    assert_eq!(new, side("/b/x.txt", "2\n"));
}

/// 差分ビューアとして呼ばれたウインドウは、保存されていたセッションのタブを戻さない
#[gpui_kit::test]
fn diff_does_not_restore_the_saved_session(cx: &mut TestAppContext) {
    let host = two_files();
    let session = session(vec![untitled(1, "memo"), file(2, "/w/c.txt")], 1);
    let (workspace, cx, _) = launch(
        cx,
        &host,
        Some(session),
        &["--diff", "/w/old.txt", "/w/new.txt"],
    );
    assert_eq!(tab_ids(&workspace, cx), [2]);
    assert!(compared(&workspace, cx).is_some());
    assert_eq!(host.loads(std::path::Path::new("/w/c.txt")), 0);
}

/// 差分ビューアとして呼ばれたウインドウは、セッションを書き出さない（変わったとき・終了するとき・
/// 最後のタブを閉じたとき）。ふつうに起動している zz のタブと無題のタブを上書きしないため
#[gpui_kit::test]
fn diff_never_writes_the_session(cx: &mut TestAppContext) {
    let host = two_files();
    let session = session(vec![untitled(1, "memo")], 1);
    let (workspace, cx, _) = launch(
        cx,
        &host,
        Some(session),
        &["--diff", "/w/old.txt", "/w/new.txt", "/w/c.txt"],
    );
    assert_eq!(tab_ids(&workspace, cx), [2, 3]);
    act(cx, NewTab);
    quit(&workspace, cx);
    assert_eq!(host.sessions().len(), 0);
    for _ in 0..3 {
        act(cx, CloseTab);
    }
    cx.run_until_parked();
    assert_eq!(host.sessions().len(), 0);
}

/// `--diff` のないふつうの起動は今までどおり: セッションを戻したうえで開き、書き出す
#[gpui_kit::test]
fn a_launch_without_diff_restores_and_writes_the_session(cx: &mut TestAppContext) {
    let host = two_files();
    let session = session(vec![untitled(1, "memo")], 1);
    let (workspace, cx, _) = launch(cx, &host, Some(session), &["/w/c.txt:2"]);
    assert_eq!(tab_ids(&workspace, cx), [1, 2]);
    quit(&workspace, cx);
    let written = host.last_session().expect("the session is written");
    assert_eq!(written.tabs.len(), 2);
}

/// 差分が開けなかったら、始めの空の無題のタブを残して、そこで知らせる
#[gpui_kit::test]
fn diff_with_a_missing_file_is_reported_instead_of_opened(cx: &mut TestAppContext) {
    let host = two_files();
    let (workspace, cx, failures) =
        launch(cx, &host, None, &["--diff", "/w/old.txt", "/w/gone.txt"]);
    assert_eq!(tab_ids(&workspace, cx), [1]);
    assert_eq!(failures.len(), 1, "{failures:?}");
    assert!(
        failures[0].starts_with("Cannot read /w/gone.txt: "),
        "{failures:?}"
    );
    assert_eq!(last_notice(&workspace, cx), failures.first().cloned());
    // 変更前が読めないときも
    let failures = open_arguments(&workspace, cx, &["--diff", "/w/gone.txt", "/w/old.txt"]);
    assert_eq!(tab_ids(&workspace, cx), [1]);
    assert!(
        failures
            .first()
            .is_some_and(|text| text.starts_with("Cannot read /w/gone.txt: ")),
        "{failures:?}"
    );
}

/// 選んでいるタブのステータスバーに出ている知らせ（差分のタブなら `None`）
fn notice_text(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Option<String> {
    workspace.read_with(cx, |workspace, cx| {
        workspace
            .selected_document()
            .and_then(|view| view.read(cx).notice_text().map(str::to_string))
    })
}

/// 開けた差分のあとの差分が開けなかったら、始めの無題のタブを残して選び、そこで知らせる
/// （選んでいるタブが差分のままだと、知らせを出す場所がない）
#[gpui_kit::test]
fn a_diff_that_fails_after_one_that_opened_is_reported_on_the_untitled_tab(
    cx: &mut TestAppContext,
) {
    let host = two_files();
    let arguments = [
        "--diff",
        "/w/old.txt",
        "/w/new.txt",
        "--diff",
        "/w/gone.txt",
        "/w/c.txt",
    ];
    let (workspace, cx, failures) = launch(cx, &host, None, &arguments);
    assert_eq!(tab_ids(&workspace, cx), [1, 2]);
    assert_eq!(selected(&workspace, cx), 1);
    assert_eq!(failures.len(), 1, "{failures:?}");
    assert_eq!(notice_text(&workspace, cx), failures.first().cloned());
}

/// 開けなかった差分のあとの差分が開けても、知らせは消えない（始めの無題のタブを閉じない）
#[gpui_kit::test]
fn a_diff_that_fails_before_one_that_opens_is_still_reported(cx: &mut TestAppContext) {
    let host = two_files();
    host.write_file("/w/missing.txt", TEXT);
    host.set_readable("/w/missing.txt", false);
    let arguments = [
        "--diff",
        "/w/gone.txt",
        "/w/c.txt",
        "--diff",
        "/w/old.txt",
        "/w/new.txt",
        "/w/missing.txt",
    ];
    let (workspace, cx, failures) = launch(cx, &host, None, &arguments);
    assert_eq!(tab_ids(&workspace, cx), [1, 2]);
    assert_eq!(selected(&workspace, cx), 1);
    // 端末に返すのは、その場で比べた差分の失敗だけ。ウインドウでは 2 つの失敗をまとめて出す
    assert_eq!(failures.len(), 1, "{failures:?}");
    assert_eq!(
        notice_text(&workspace, cx),
        Some(format!(
            "{} / Cannot open /w/missing.txt: permission denied",
            failures[0]
        ))
    );
}

/// 起動のときの問題（設定ファイルの誤りなど）も、差分を開いたあとに見える
#[gpui_kit::test]
fn startup_problems_stay_visible_after_a_diff_opens(cx: &mut TestAppContext) {
    let host = two_files();
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::shortcuts::bind(cx);
        crate::theme::load(cx);
    });
    let shared: Arc<dyn crate::host::Host> = host.clone();
    let problems = [zz_core::i18n::Message::from("config.toml: bad value")];
    let (workspace, cx) = cx.add_window_view(|window, cx| {
        let config = AppConfig::default();
        let remembered = Remembered::read(None, &config, shared.as_ref());
        Workspace::new(
            config,
            remembered,
            Launch::DiffOnly,
            &problems,
            shared,
            window,
            cx,
        )
    });
    cx.run_until_parked();
    let failures = open_arguments(&workspace, cx, &["--diff", "/w/old.txt", "/w/new.txt"]);
    assert_eq!(failures, Vec::<String>::new());
    assert_eq!(tab_ids(&workspace, cx), [1, 2]);
    assert_eq!(selected(&workspace, cx), 1);
    assert_eq!(
        notice_text(&workspace, cx).as_deref(),
        Some("config.toml: bad value")
    );
}

/// 差分のあとに書いたファイルも開く（引数の順に開き、最後に開いたものを選ぶ）
#[gpui_kit::test]
fn diff_and_files_open_in_the_order_given(cx: &mut TestAppContext) {
    let host = two_files();
    let (workspace, cx, _) = launch(
        cx,
        &host,
        None,
        &["--diff", "/w/old.txt", "/w/new.txt", "/w/c.txt:2"],
    );
    assert_eq!(tab_ids(&workspace, cx), [2, 3]);
    assert_eq!(
        selected_path(&workspace, cx),
        Some(PathBuf::from("/w/c.txt"))
    );
    assert_eq!(cursor(&workspace, cx), Some(4));
}

// ---- パス:行:列 ----

#[gpui_kit::test]
fn a_line_suffix_puts_the_cursor_at_the_start_of_that_line(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", TEXT));
    let (workspace, cx) = open(cx, &host, None);
    let failures = open_arguments(&workspace, cx, &["/w/a.txt:2"]);
    assert_eq!(failures, Vec::<String>::new());
    assert_eq!(
        selected_path(&workspace, cx),
        Some(PathBuf::from("/w/a.txt"))
    );
    assert_eq!(cursor(&workspace, cx), Some(4));
}

/// 行を指して開くと、その行の上下に 3 段を空けて見せる。開いたばかりの（まだ描いていない）タブでも、
/// 開いてあるタブをもう 1 度指したときも
#[gpui_kit::test]
fn a_line_suffix_shows_the_line_with_the_margin(cx: &mut TestAppContext) {
    let text = (1..=200)
        .map(|n| format!("l{n}"))
        .collect::<Vec<_>>()
        .join("\n")
        + "\n";
    let host = Arc::new(MemoryHost::default().with_file("/w/long.txt", &text));
    let (workspace, cx) = open(cx, &host, None);
    open_arguments(&workspace, cx, &["/w/long.txt:150"]);
    let view = workspace.read_with(cx, |workspace, _| {
        workspace.selected_document().cloned().expect("a document")
    });
    let cursor = |view: &crate::document_view::DocumentView, cx: &gpui_kit::App| {
        view.editor().read(cx).cursor()
    };
    // 描いてから見せ直すので、次の描画で当たる
    render(cx);
    let opened = room_at(&view, cx, cursor);
    assert_eq!((opened.row, opened.below), (149, 3), "{opened:?}");
    open_arguments(&workspace, cx, &["/w/long.txt:20"]);
    let again = room_at(&view, cx, cursor);
    assert_eq!((again.row, again.above), (19, 3), "{again:?}");
}

#[gpui_kit::test]
fn a_line_and_column_suffix_puts_the_cursor_there(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", TEXT));
    let (workspace, cx) = open(cx, &host, None);
    open_arguments(&workspace, cx, &["/w/a.txt:2:5"]);
    assert_eq!(
        selected_path(&workspace, cx),
        Some(PathBuf::from("/w/a.txt"))
    );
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
    assert_eq!(selected_path(&workspace, cx), Some(PathBuf::from("/w/a:2")));
    assert_eq!(cursor(&workspace, cx), Some(0));
    open_arguments(&workspace, cx, &["/w/a:2:3"]);
    assert_eq!(
        selected_path(&workspace, cx),
        Some(PathBuf::from("/w/a:2:3"))
    );
    assert_eq!(cursor(&workspace, cx), Some(0));
}

/// `a:2:3` で `a` がなく `a:2` があるなら、`a:2` の 3 行目
#[gpui_kit::test]
fn a_name_with_a_colon_can_still_take_a_line(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a:2", TEXT));
    let (workspace, cx) = open(cx, &host, None);
    open_arguments(&workspace, cx, &["/w/a:2:3"]);
    assert_eq!(selected_path(&workspace, cx), Some(PathBuf::from("/w/a:2")));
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
    let session = session(vec![untitled(1, "memo"), file(2, "/w/a.txt")], 1);
    let (workspace, cx) = open(cx, &host, Some(session));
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

/// どの読み方のファイルもなければ、書いたままの名前の新しいファイルとして開く（VS Code の `code` も `-g` なしでは
/// 同じ）
#[gpui_kit::test]
fn a_missing_file_with_a_suffix_opens_a_new_file_by_the_name_as_written(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open(cx, &host, None);
    let failures = open_arguments(&workspace, cx, &["/w/gone.txt:3:4"]);
    assert_eq!(failures, Vec::<String>::new());
    assert_eq!(
        selected_path(&workspace, cx),
        Some(PathBuf::from("/w/gone.txt:3:4"))
    );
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
    assert_eq!(
        selected_path(&workspace, cx),
        Some(PathBuf::from("/w/b.txt"))
    );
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
    // `a.txt` ではなく、`a.txt:3` という名前の新しいファイル
    assert_eq!(failures, Vec::<String>::new());
    assert_eq!(
        selected_path(&workspace, cx),
        Some(PathBuf::from("/w/a.txt:3"))
    );
}

// ---- 起動のときにあった空の無題のタブ ----

/// タブの名前（並びの順）
fn titles(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<String> {
    workspace.read_with(cx, |workspace, cx| {
        workspace
            .slots_in_order()
            .map(|(_, slot)| slot.title(cx))
            .collect()
    })
}

/// 戻すタブがないときにファイルを 1 つ渡して起動したら、タブはそのファイルの 1 つだけ（始めに作った無題のタブは閉じる）
#[gpui_kit::test]
fn one_file_argument_leaves_only_its_tab(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", TEXT));
    let (workspace, cx, failures) = launch(cx, &host, None, &["/w/a.txt"]);
    assert_eq!(failures, Vec::<String>::new());
    assert_eq!(titles(&workspace, cx), ["a.txt"]);
    assert_eq!(
        selected_path(&workspace, cx),
        Some(PathBuf::from("/w/a.txt"))
    );
    // 次の起動にも残さない
    quit(&workspace, cx);
    let written = host.last_session().expect("the session is written");
    assert_eq!(written.tabs.len(), 1);
}

/// 開けたものが 1 つでもあれば閉じる。開けなかったものは、開けたタブで知らせる
#[gpui_kit::test]
fn the_untitled_tab_is_closed_if_any_argument_opens(cx: &mut TestAppContext) {
    let host = with_unreadable(
        MemoryHost::default().with_file("/w/a.txt", TEXT),
        &["/w/gone.txt"],
    );
    let (workspace, cx, failures) = launch(cx, &host, None, &["/w/gone.txt", "/w/a.txt"]);
    assert_eq!(titles(&workspace, cx), ["a.txt"]);
    // 開けなかったファイルは端末に返さず、ウインドウでだけ知らせる
    assert_eq!(failures, Vec::<String>::new());
    assert_eq!(
        notice_text(&workspace, cx).as_deref(),
        Some("Cannot open /w/gone.txt: permission denied")
    );
}

/// 渡したファイルがどれも開けなければ、無題のタブを残して、そこで知らせる（タブを 0 にしない）
#[gpui_kit::test]
fn the_untitled_tab_stays_if_no_argument_opens(cx: &mut TestAppContext) {
    let host = with_unreadable(MemoryHost::default(), &["/w/gone.txt", "/w/missing.txt"]);
    let (workspace, cx, failures) = launch(cx, &host, None, &["/w/gone.txt", "/w/missing.txt"]);
    assert_eq!(titles(&workspace, cx), ["Untitled"]);
    assert_eq!(selected_path(&workspace, cx), None);
    assert_eq!(failures, Vec::<String>::new());
    assert_eq!(
        notice_text(&workspace, cx).as_deref(),
        Some(
            "Cannot open /w/gone.txt: permission denied / Cannot open /w/missing.txt: permission denied"
        )
    );
}

/// 引数なしの起動は今までどおり、無題のタブ 1 つ
#[gpui_kit::test]
fn no_argument_starts_with_one_untitled_tab(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx, failures) = launch(cx, &host, None, &[]);
    assert_eq!(failures, Vec::<String>::new());
    assert_eq!(titles(&workspace, cx), ["Untitled"]);
}

/// セッションから戻した空の無題のタブも、起動のときに作ったものと同じく閉じる。いくつあっても全部
/// （選んでいて画面を作ったものも、まだ画面を作っていないものも）。次の起動にも残さない
#[gpui_kit::test]
fn restored_empty_untitled_tabs_are_closed(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", TEXT));
    let session = session(vec![untitled(1, ""), untitled(2, ""), untitled(3, "")], 1);
    let (workspace, cx, failures) = launch(cx, &host, Some(session), &["/w/a.txt"]);
    assert_eq!(failures, Vec::<String>::new());
    assert_eq!(titles(&workspace, cx), ["a.txt"]);
    quit(&workspace, cx);
    let written = host.last_session().expect("the session is written");
    assert_eq!(written.tabs.len(), 1);
}

/// 渡したファイルを戻したタブで開いていても（そのタブを選ぶだけでも）、開けたことになるので閉じる
#[gpui_kit::test]
fn a_restored_empty_untitled_tab_is_closed_when_the_file_was_already_open(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", TEXT));
    let session = session(vec![untitled(1, ""), file(2, "/w/a.txt")], 1);
    let (workspace, cx, _) = launch(cx, &host, Some(session), &["/w/a.txt"]);
    assert_eq!(tab_ids(&workspace, cx), [2]);
    assert_eq!(selected(&workspace, cx), 2);
}

/// 戻したタブのうち、中身のある無題のタブ（空白だけでも）・保存先のあるタブ（中身が空のファイルでも）・
/// ピン留めしたタブ（中身が空でも。`Cmd-W` と同じ決まり）は閉じない
#[gpui_kit::test]
fn restored_tabs_with_text_a_file_or_a_pin_are_kept(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", TEXT)
            .with_file("/w/empty.txt", ""),
    );
    let session = session(
        vec![
            pinned(untitled(1, "")),
            untitled(2, "memo"),
            untitled(3, " "),
            file(4, "/w/empty.txt"),
        ],
        4,
    );
    let (workspace, cx, _) = launch(cx, &host, Some(session), &["/w/a.txt"]);
    assert_eq!(tab_ids(&workspace, cx), [1, 2, 3, 4, 5]);
    assert_eq!(
        titles(&workspace, cx),
        ["Untitled", "memo", "Untitled", "empty.txt", "a.txt"]
    );
}

/// 渡したファイルがどれも開けなければ、戻した空の無題のタブも閉じない（全部閉じるとタブが 0 になる）
#[gpui_kit::test]
fn restored_empty_untitled_tabs_stay_if_no_argument_opens(cx: &mut TestAppContext) {
    let host = with_unreadable(MemoryHost::default(), &["/w/gone.txt"]);
    let session = session(vec![untitled(1, ""), untitled(2, "")], 2);
    let (workspace, cx, failures) = launch(cx, &host, Some(session), &["/w/gone.txt"]);
    assert_eq!(tab_ids(&workspace, cx), [1, 2]);
    assert_eq!(failures, Vec::<String>::new());
    assert_eq!(
        notice_text(&workspace, cx).as_deref(),
        Some("Cannot open /w/gone.txt: permission denied")
    );
}

/// 引数なしの起動では、戻した空の無題のタブをそのまま残す
#[gpui_kit::test]
fn no_argument_keeps_restored_empty_untitled_tabs(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", TEXT));
    let session = session(
        vec![untitled(1, ""), file(2, "/w/a.txt"), untitled(3, "")],
        1,
    );
    let (workspace, cx, _) = launch(cx, &host, Some(session), &[]);
    assert_eq!(tab_ids(&workspace, cx), [1, 2, 3]);
}

/// 戻したタブがどれも読めなくて作った無題のタブも、起動のときに作ったものなので閉じる
#[gpui_kit::test]
fn the_untitled_tab_made_when_no_restored_tab_opens_is_closed(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", TEXT));
    let session = session(vec![file(1, "/w/gone.txt")], 1);
    let (workspace, cx, _) = launch(cx, &host, Some(session), &["/w/a.txt"]);
    assert_eq!(titles(&workspace, cx), ["a.txt"]);
}

/// 起動のときに作った無題のタブでも、書いてあれば閉じない（引数を開く前に書くことは、ふつうはない）
#[gpui_kit::test]
fn the_untitled_tab_written_in_is_kept(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", TEXT));
    let (workspace, cx) = open_with(cx, &host, None, without_vim());
    input(cx, "memo");
    open_arguments(&workspace, cx, &["/w/a.txt"]);
    assert_eq!(titles(&workspace, cx), ["memo", "a.txt"]);
}

// ---- Finder などから渡されたファイル（macOS の「このアプリで開く」） ----

/// 渡されたファイルの送り手（本物は `on_open_urls` が `file://` の URL を送る）と受け口
fn handed_over() -> (Sender<Vec<String>>, Receiver<Vec<String>>) {
    smol::channel::unbounded()
}

/// 渡す `file://` の URL
fn urls(list: &[&str]) -> Vec<String> {
    list.iter().map(ToString::to_string).collect()
}

/// 本物の起動と同じ順で、引数なしで始める: セッションを渡してウインドウを作り、起動の入口（`open_on_launch`）に
/// 渡されたファイルの受け口を渡す。開けなかったものの文面も返す
fn launch_handed<'a>(
    cx: &'a mut TestAppContext,
    host: &Arc<MemoryHost>,
    session: Option<Session>,
    handed: Receiver<Vec<String>>,
) -> (Entity<Workspace>, &'a mut VisualTestContext, Vec<String>) {
    let (workspace, cx) = open_launched(cx, host, session, AppConfig::default(), Launch::Normal);
    let failures = cx.update(|window, cx| {
        workspace.update(cx, |workspace, cx| {
            workspace.open_on_launch(&[], handed, window, cx)
        })
    });
    cx.run_until_parked();
    let failures = failures.iter().map(crate::i18n::render).collect();
    (workspace, cx, failures)
}

/// Finder で開いて起動したとき（ウインドウを作る前にファイルが届いている）は、引数で渡したときと同じ:
/// 起動のときに作った空の無題のタブを閉じて、そのファイルのタブだけにする
#[gpui_kit::test]
fn a_file_handed_over_at_launch_leaves_only_its_tab(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", TEXT));
    let (sender, receiver) = handed_over();
    sender
        .try_send(urls(&["file:///w/a.txt"]))
        .expect("the channel is open");
    let (workspace, cx, failures) = launch_handed(cx, &host, None, receiver);
    assert_eq!(failures, Vec::<String>::new());
    assert_eq!(titles(&workspace, cx), ["a.txt"]);
    assert_eq!(
        selected_path(&workspace, cx),
        Some(PathBuf::from("/w/a.txt"))
    );
}

/// 起動のときに届いたファイルは、引数と同じに扱う: セッションから戻した空の無題のタブも閉じ（中身のあるメモは
/// 残す）、開けなかったものは開き終えてから、開いたタブで知らせる（端末には返さない）
#[gpui_kit::test]
fn files_handed_over_at_launch_are_opened_like_arguments(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", TEXT)
            .with_file("/w/b c.txt", TEXT),
    );
    let session = session(vec![untitled(1, ""), untitled(2, "memo")], 2);
    let (sender, receiver) = handed_over();
    sender
        .try_send(urls(&["file:///w/a.txt", "file:///w/gone.txt"]))
        .expect("the channel is open");
    sender
        .try_send(urls(&["file:///w/b%20c.txt"]))
        .expect("the channel is open");
    let (workspace, cx, failures) = launch_handed(cx, &host, Some(session), receiver);
    assert_eq!(titles(&workspace, cx), ["memo", "a.txt", "b c.txt"]);
    assert_eq!(failures, Vec::<String>::new());
    let notice = notice_text(&workspace, cx).unwrap_or_default();
    assert!(notice.starts_with("Cannot open /w/gone.txt: "), "{notice}");
}

/// Finder などから渡されたない名前は、端末で書いた名前と違い、新しいファイルとして開かずに知らせる（あるはずの
/// ファイルなので）
#[gpui_kit::test]
fn a_missing_file_handed_over_by_the_os_is_told(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (sender, receiver) = handed_over();
    sender
        .try_send(urls(&["file:///w/new.txt"]))
        .expect("the channel is open");
    let (workspace, cx, failures) = launch_handed(cx, &host, None, receiver);
    assert_eq!(titles(&workspace, cx), ["Untitled"]);
    assert_eq!(failures, Vec::<String>::new());
    let notice = notice_text(&workspace, cx).unwrap_or_default();
    assert!(notice.starts_with("Cannot open /w/new.txt: "), "{notice}");
}

/// 渡されたパスは、名前のまま開く（引数と違い、末尾の `:行` を位置として読まない。Finder が渡すのは実際のファイル）
#[gpui_kit::test]
fn a_handed_name_is_not_read_as_a_position(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a", TEXT));
    let (sender, receiver) = handed_over();
    sender
        .try_send(urls(&["file:///w/a:2"]))
        .expect("the channel is open");
    let (workspace, cx, _) = launch_handed(cx, &host, None, receiver);
    assert_eq!(titles(&workspace, cx), ["Untitled"]);
    assert!(
        notice_text(&workspace, cx).is_some_and(|text| text.starts_with("Cannot open /w/a:2: ")),
        "{:?}",
        notice_text(&workspace, cx)
    );
}

/// 動いている zz にあとから渡されたファイルは、今までどおり開くだけ（起動のときの無題のタブは閉じない）
#[gpui_kit::test]
fn a_file_handed_over_later_keeps_the_untitled_tab(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", TEXT));
    let (sender, receiver) = handed_over();
    let (workspace, cx, _) = launch_handed(cx, &host, None, receiver);
    assert_eq!(titles(&workspace, cx), ["Untitled"]);
    sender
        .try_send(urls(&["file:///w/a.txt"]))
        .expect("the channel is open");
    cx.run_until_parked();
    assert_eq!(titles(&workspace, cx), ["Untitled", "a.txt"]);
    assert_eq!(
        selected_path(&workspace, cx),
        Some(PathBuf::from("/w/a.txt"))
    );
}

/// あとから渡されたときは、セッションから戻した空の無題のタブも閉じない
#[gpui_kit::test]
fn a_file_handed_over_later_keeps_restored_empty_untitled_tabs(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", TEXT));
    let session = session(vec![untitled(1, ""), untitled(2, "")], 1);
    let (sender, receiver) = handed_over();
    let (workspace, cx, _) = launch_handed(cx, &host, Some(session), receiver);
    sender
        .try_send(urls(&["file:///w/a.txt"]))
        .expect("the channel is open");
    cx.run_until_parked();
    assert_eq!(tab_ids(&workspace, cx), [1, 3, 2]);
}

// ---- ふつうの起動で開けなかったもの・起動のときの問題 ----

/// 開けなかったファイルのあとに開けたファイルがあっても、知らせは選んでいるタブ（最後に開いたもの）に出る
#[gpui_kit::test]
fn a_file_that_fails_before_one_that_opens_is_reported_on_the_selected_tab(
    cx: &mut TestAppContext,
) {
    let host = with_unreadable(
        MemoryHost::default().with_file("/w/a.txt", TEXT),
        &["/w/gone.txt", "/w/missing.txt"],
    );
    let arguments = ["/w/gone.txt", "/w/a.txt", "/w/missing.txt"];
    let (workspace, cx, failures) = launch(cx, &host, None, &arguments);
    assert_eq!(
        selected_path(&workspace, cx),
        Some(PathBuf::from("/w/a.txt"))
    );
    assert_eq!(failures, Vec::<String>::new());
    // 2 つの失敗を、渡された順にまとめて出す
    assert_eq!(
        notice_text(&workspace, cx).as_deref(),
        Some(
            "Cannot open /w/gone.txt: permission denied / Cannot open /w/missing.txt: permission denied"
        )
    );
}

/// 起動のときの問題（設定ファイルの誤りなど）も、引数のファイルを開いたあとに、選んでいるタブで見える
#[gpui_kit::test]
fn startup_problems_stay_visible_after_a_file_opens(cx: &mut TestAppContext) {
    let host = with_unreadable(
        MemoryHost::default().with_file("/w/a.txt", TEXT),
        &["/w/gone.txt", "/w/missing.txt"],
    );
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::shortcuts::bind(cx);
        crate::theme::load(cx);
    });
    let shared: Arc<dyn crate::host::Host> = host.clone();
    let problems = [zz_core::i18n::Message::from("config.toml: bad value")];
    let (workspace, cx) = cx.add_window_view(|window, cx| {
        let config = AppConfig::default();
        let remembered = Remembered::read(None, &config, shared.as_ref());
        Workspace::new(
            config,
            remembered,
            Launch::Normal,
            &problems,
            shared,
            window,
            cx,
        )
    });
    cx.run_until_parked();
    let failures = open_arguments(&workspace, cx, &["/w/a.txt", "/w/gone.txt"]);
    assert_eq!(failures, Vec::<String>::new());
    // 始めの無題のタブは閉じて、開いたタブで知らせる
    assert_eq!(titles(&workspace, cx), ["a.txt"]);
    assert_eq!(
        selected_path(&workspace, cx),
        Some(PathBuf::from("/w/a.txt"))
    );
    assert_eq!(
        notice_text(&workspace, cx).as_deref(),
        Some("config.toml: bad value / Cannot open /w/gone.txt: permission denied")
    );
    // あとから開いたもの（起動の引数ではない）には、起動のときの問題を繰り返さない
    open_arguments(&workspace, cx, &["/w/missing.txt"]);
    assert_eq!(
        notice_text(&workspace, cx).as_deref(),
        Some("Cannot open /w/missing.txt: permission denied")
    );
}

/// 起動のときの問題つきで、本物の起動と同じ順で始める: ウインドウを作り、起動の引数を開いてから、動いている zz への
/// 頼みを受け始める。頼みを送る口も返す
fn launch_with_problems<'a>(
    cx: &'a mut TestAppContext,
    host: &Arc<MemoryHost>,
    session: Option<Session>,
    problems: &[&'static str],
    arguments: &[&str],
) -> (
    Entity<Workspace>,
    &'a mut VisualTestContext,
    Sender<crate::handoff::listen::Arrival>,
) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::shortcuts::bind(cx);
        crate::theme::load(cx);
    });
    let shared: Arc<dyn crate::host::Host> = host.clone();
    let problems: Vec<_> = problems
        .iter()
        .map(|problem| zz_core::i18n::Message::from(*problem))
        .collect();
    let (workspace, cx) = cx.add_window_view(|window, cx| {
        let config = AppConfig::default();
        let remembered = Remembered::read(session, &config, shared.as_ref());
        Workspace::new(
            config,
            remembered,
            Launch::Normal,
            &problems,
            shared,
            window,
            cx,
        )
    });
    open_arguments(&workspace, cx, arguments);
    let (sender, arrivals) = smol::channel::unbounded();
    cx.update(|window, cx| {
        workspace.update(cx, |_, cx| {
            Workspace::receive_handoffs(arrivals, window, cx);
        });
    });
    cx.run_until_parked();
    (workspace, cx, sender)
}

/// ログの、エラーの知らせの行（`warn` の行。ひな形だけを書くほう）の数
fn error_notice_lines(lines: &[crate::test_support::LogLine]) -> usize {
    lines
        .iter()
        .filter(|line| line.level == log::Level::Warn)
        .filter(|line| line.text.starts_with("notice.shown kind=error"))
        .count()
}

/// 引数のない起動で、起動のときの問題は、画面に 1 度・ログにも 1 度だけ出る
/// （ウインドウを作ったときと引数を開き終えたときの 2 度、同じ行を書いていた）
#[gpui_kit::test]
fn startup_problems_are_shown_and_logged_once_without_arguments(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let mut launched = None;
    let lines = crate::test_support::capture_log(|| {
        let cx = cx;
        let problems = ["config.toml: bad value"];
        launched = Some(launch_with_problems(cx, &host, None, &problems, &[]));
    });
    let (workspace, cx, _sender) = launched.unwrap();
    assert_eq!(error_notice_lines(&lines), 1, "{lines:?}");
    assert_eq!(notices_shown(&workspace, cx), ["config.toml: bad value"]);
    assert_eq!(
        notice_text(&workspace, cx).as_deref(),
        Some("config.toml: bad value")
    );
}

/// 引数つきの起動でも 1 度だけ: 開いたタブ（選んでいるタブ）で知らせ、ログにも 1 行
#[gpui_kit::test]
fn startup_problems_are_shown_and_logged_once_with_an_argument(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", TEXT));
    let mut launched = None;
    let lines = crate::test_support::capture_log(|| {
        let cx = cx;
        let problems = ["config.toml: bad value"];
        launched = Some(launch_with_problems(
            cx,
            &host,
            None,
            &problems,
            &["/w/a.txt"],
        ));
    });
    let (workspace, cx, _sender) = launched.unwrap();
    assert_eq!(error_notice_lines(&lines), 1, "{lines:?}");
    assert_eq!(notices_shown(&workspace, cx), ["config.toml: bad value"]);
    assert_eq!(titles(&workspace, cx), ["a.txt"]);
    assert_eq!(
        notice_text(&workspace, cx).as_deref(),
        Some("config.toml: bad value")
    );
}

/// セッションを戻した起動でも 1 度だけ: 戻して選んでいるタブで知らせる。引数で別のファイルを開いたら、開いたタブで
/// 1 度だけ知らせる
#[gpui_kit::test]
fn startup_problems_are_shown_and_logged_once_after_a_session_is_restored(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", TEXT)
            .with_file("/w/b.txt", TEXT),
    );
    let restored = || Some(session(vec![file(1, "/w/a.txt")], 1));
    let mut launched = None;
    let lines = crate::test_support::capture_log(|| {
        let cx = cx;
        let problems = ["config.toml: bad value"];
        launched = Some(launch_with_problems(cx, &host, restored(), &problems, &[]));
    });
    let (workspace, cx, _sender) = launched.unwrap();
    assert_eq!(error_notice_lines(&lines), 1, "{lines:?}");
    assert_eq!(notices_shown(&workspace, cx), ["config.toml: bad value"]);
    assert_eq!(titles(&workspace, cx), ["a.txt"]);
    assert_eq!(
        notice_text(&workspace, cx).as_deref(),
        Some("config.toml: bad value")
    );
}

/// 戻したタブがあり、引数で別のファイルを開いた起動でも、知らせるのは開いたタブで 1 度だけ
#[gpui_kit::test]
fn startup_problems_are_shown_once_on_the_tab_an_argument_opened_beside_restored_tabs(
    cx: &mut TestAppContext,
) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", TEXT)
            .with_file("/w/b.txt", TEXT),
    );
    let restored = Some(session(vec![file(1, "/w/a.txt")], 1));
    let problems = ["config.toml: bad value"];
    let (workspace, cx, _sender) =
        launch_with_problems(cx, &host, restored, &problems, &["/w/b.txt"]);
    assert_eq!(titles(&workspace, cx), ["a.txt", "b.txt"]);
    assert_eq!(
        selected_path(&workspace, cx),
        Some(PathBuf::from("/w/b.txt"))
    );
    assert_eq!(notices_shown(&workspace, cx), ["config.toml: bad value"]);
    assert_eq!(
        notice_text(&workspace, cx).as_deref(),
        Some("config.toml: bad value")
    );
}

/// 動いている zz に渡されたファイル（端末の `zz ファイル`）を開いても、起動のときの問題は繰り返さず、
/// 始めに知らせたタブに残っている
#[gpui_kit::test]
fn a_handoff_neither_repeats_nor_clears_the_startup_problems(cx: &mut TestAppContext) {
    use zz_core::cli::handoff::{HandedFile, Handoff};
    use zz_core::cli::{Place, Wait};

    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", TEXT));
    let problems = ["config.toml: bad value"];
    let (workspace, cx, sender) = launch_with_problems(cx, &host, None, &problems, &[]);
    let mut handed = None;
    let lines = crate::test_support::capture_log(|| {
        let handoff = Handoff {
            wait: Wait::No,
            files: vec![HandedFile {
                path: PathBuf::from("/w/a.txt").into(),
                place: Place::AsIs,
            }],
        };
        let answer = crate::handoff::listen::Answer::new(|_| Ok(()));
        handed = Some(sender.try_send(crate::handoff::listen::Arrival::new(handoff, answer)));
        cx.run_until_parked();
    });
    assert!(handed.is_some_and(|sent| sent.is_ok()));
    // 渡されたファイルのタブを選んでいて、知らせは増えていない
    assert_eq!(titles(&workspace, cx), ["Untitled", "a.txt"]);
    assert_eq!(
        selected_path(&workspace, cx),
        Some(PathBuf::from("/w/a.txt"))
    );
    assert_eq!(error_notice_lines(&lines), 0, "{lines:?}");
    assert_eq!(notices_shown(&workspace, cx), ["config.toml: bad value"]);
    assert_eq!(notice_text(&workspace, cx), None);
    // 始めのタブに戻ると、知らせは残っている
    cx.update(|window, cx| {
        workspace.update(cx, |workspace, cx| {
            workspace.send(TabsEvent::SelectIndex(0), window, cx);
        });
    });
    cx.run_until_parked();
    assert_eq!(
        notice_text(&workspace, cx).as_deref(),
        Some("config.toml: bad value")
    );
}

// ---- 戻せなかった前回のタブ ----

/// 前回のタブ（`a.txt` と、選んでいた `gone.txt`）のうち `gone.txt` が消えていて、ほかに `c.txt` がある
fn a_restored_file_gone() -> (Arc<MemoryHost>, Session) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", TEXT)
            .with_file("/w/c.txt", TEXT),
    );
    let restored = session(vec![file(1, "/w/a.txt"), file(2, "/w/gone.txt")], 2);
    (host, restored)
}

/// 選んでいた前回のタブのファイルが消えていて、引数で別のファイルを開いた起動: 引数のタブが前面になったあとに、
/// そのタブで戻せなかったタブを（名前つきで）知らせる。知らせるのは 1 度だけ
#[gpui_kit::test]
fn a_restored_tab_that_is_gone_is_told_on_the_tab_an_argument_opened(cx: &mut TestAppContext) {
    let (host, restored) = a_restored_file_gone();
    let (workspace, cx, failures) = launch(cx, &host, Some(restored), &["/w/c.txt"]);
    assert!(failures.is_empty(), "{failures:?}");
    assert_eq!(titles(&workspace, cx), ["a.txt", "c.txt"]);
    assert_eq!(
        selected_path(&workspace, cx),
        Some(PathBuf::from("/w/c.txt"))
    );
    let notice = notice_text(&workspace, cx);
    assert!(
        notice
            .as_deref()
            .is_some_and(|text| text.contains("Cannot restore the tab for /w/gone.txt: ")),
        "{notice:?}"
    );
    assert_eq!(notices_shown(&workspace, cx).len(), 1);
}

/// 前回のタブがどれも戻せず、引数で別のファイルを開いた起動: 戻せなかったときに作った無題のタブは閉じ、
/// 引数のタブで戻せなかったタブを知らせる
#[gpui_kit::test]
fn the_only_restored_tab_that_is_gone_is_told_on_the_tab_an_argument_opened(
    cx: &mut TestAppContext,
) {
    let host = Arc::new(MemoryHost::default().with_file("/w/c.txt", TEXT));
    let restored = session(vec![file(1, "/w/gone.txt")], 1);
    let (workspace, cx, _) = launch(cx, &host, Some(restored), &["/w/c.txt"]);
    assert_eq!(titles(&workspace, cx), ["c.txt"]);
    let notice = notice_text(&workspace, cx);
    assert!(
        notice
            .as_deref()
            .is_some_and(|text| text.contains("Cannot restore the tab for /w/gone.txt: ")),
        "{notice:?}"
    );
}

/// 引数のない起動でも、戻せなかったタブは、起動のときの問題（設定ファイルの誤りなど）と並べて、選んでいるタブで
/// 知らせる（あとから出す起動のときの問題が、戻せなかった知らせを上書きしない）
#[gpui_kit::test]
fn a_restored_tab_that_is_gone_is_told_together_with_the_startup_problems(cx: &mut TestAppContext) {
    let (host, restored) = a_restored_file_gone();
    let problems = ["config.toml: bad value"];
    let (workspace, cx, _sender) = launch_with_problems(cx, &host, Some(restored), &problems, &[]);
    assert_eq!(titles(&workspace, cx), ["a.txt"]);
    let notice = notice_text(&workspace, cx);
    assert!(
        notice.as_deref().is_some_and(|text| {
            text.starts_with("config.toml: bad value / Cannot restore the tab for /w/gone.txt: ")
        }),
        "{notice:?}"
    );
    assert_eq!(notices_shown(&workspace, cx).len(), 1);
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
                .selected_document()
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

// ---- --diff のウインドウを閉じる前の確認 ----

/// `--diff` に c.txt を添えて起動し、c.txt（選んでいるタブ）に 1 文字打つ
fn diff_with_an_edited_file<'a>(
    cx: &'a mut TestAppContext,
    host: &Arc<MemoryHost>,
) -> (Entity<Workspace>, &'a mut VisualTestContext) {
    let (workspace, cx) = open_launched(cx, host, None, without_vim(), Launch::DiffOnly);
    open_arguments(
        &workspace,
        cx,
        &["--diff", "/w/old.txt", "/w/new.txt", "/w/c.txt"],
    );
    input(cx, "x");
    (workspace, cx)
}

/// 差分ビューアとして呼ばれたウインドウはセッションに残さないので、未保存の変更があれば閉じる前に確かめる。
/// 取り消せば残り、閉じると答えれば閉じる
#[gpui_kit::test]
fn closing_a_diff_window_with_unsaved_changes_asks_first(cx: &mut TestAppContext) {
    let host = two_files();
    let (workspace, cx) = diff_with_an_edited_file(cx, &host);
    assert!(!cx.simulate_close(), "the window must not close yet");
    assert_eq!(
        cx.pending_prompt(),
        Some((
            "Close \"c.txt\"?".to_string(),
            "Unsaved changes will be lost.".to_string()
        ))
    );
    cx.simulate_prompt_answer("Cancel");
    cx.run_until_parked();
    assert_eq!(cx.windows().len(), 1);
    assert_eq!(tab_ids(&workspace, cx), [2, 3]);
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("xone\ntwo words\nthree\n")
    );
    // もう一度閉じようとして、閉じると答える
    assert!(!cx.simulate_close());
    cx.simulate_prompt_answer("Close");
    cx.run_until_parked();
    assert_eq!(cx.windows(), Vec::<AnyWindowHandle>::new());
    assert_eq!(host.sessions().len(), 0);
}

/// 終了（Quit）も同じ。新しく開いて書いた無題のタブも失うものに数える
#[gpui_kit::test]
fn quitting_a_diff_window_with_unsaved_tabs_asks_first(cx: &mut TestAppContext) {
    let host = two_files();
    let (workspace, cx) = diff_with_an_edited_file(cx, &host);
    act(cx, NewTab);
    input(cx, "memo");
    act(cx, Quit);
    assert_eq!(
        cx.pending_prompt(),
        Some((
            "2 tabs have unsaved changes. Close them?".to_string(),
            "Unsaved changes and the contents of untitled tabs will be lost.".to_string()
        ))
    );
    cx.simulate_prompt_answer("Cancel");
    cx.run_until_parked();
    assert_eq!(cx.windows().len(), 1);
    assert_eq!(tab_ids(&workspace, cx), [2, 3, 4]);
    act(cx, Quit);
    cx.simulate_prompt_answer("Close");
    cx.run_until_parked();
    assert_eq!(cx.windows(), Vec::<AnyWindowHandle>::new());
}

/// 失うものがなければ（差分だけ・開いただけのファイル）、確かめずに閉じる
#[gpui_kit::test]
fn a_diff_window_with_nothing_to_lose_closes_without_asking(cx: &mut TestAppContext) {
    let host = two_files();
    let (_workspace, cx, _) = launch(
        cx,
        &host,
        None,
        &["--diff", "/w/old.txt", "/w/new.txt", "/w/c.txt"],
    );
    assert!(cx.simulate_close());
    assert!(!cx.has_pending_prompt());
    act(cx, Quit);
    assert!(!cx.has_pending_prompt());
}

/// Linux ではタイトルバーの閉じるボタンを自分で描く（OS の「閉じてよいか」を通らない）ので、その受け口でも確かめる。
/// 画面を出さないテストのウインドウには閉じるボタンが描かれないので、ボタンの受け口を直に呼ぶ
#[gpui_kit::test]
fn the_title_bar_close_button_of_a_diff_window_asks_first(cx: &mut TestAppContext) {
    let host = two_files();
    let (workspace, cx) = diff_with_an_edited_file(cx, &host);
    let close = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| workspace.update(cx, |this, cx| this.close_window(window, cx)));
        cx.run_until_parked();
    };
    close(cx);
    assert!(cx.has_pending_prompt());
    cx.simulate_prompt_answer("Cancel");
    cx.run_until_parked();
    assert_eq!(tab_ids(&workspace, cx), [2, 3]);
    close(cx);
    cx.simulate_prompt_answer("Close");
    cx.run_until_parked();
    assert_eq!(cx.windows(), Vec::<AnyWindowHandle>::new());
}

/// ふつうの起動は今までどおり: 未保存の変更はセッションに残るので、確かめずに閉じる
#[gpui_kit::test]
fn a_normal_window_with_unsaved_changes_closes_without_asking(cx: &mut TestAppContext) {
    let host = two_files();
    let (workspace, cx) = open_with(cx, &host, None, without_vim());
    open_arguments(&workspace, cx, &["/w/c.txt"]);
    input(cx, "x");
    assert!(cx.simulate_close());
    assert!(!cx.has_pending_prompt());
    act(cx, Quit);
    assert!(!cx.has_pending_prompt());
}

// ---- ほかの zz がセッションを使っているときのウインドウ ----

/// ほかの zz がセッションを使っているときのウインドウは、渡されたセッションを戻さず（空の無題のタブで始める）、
/// 打って書き出しを待っても・終了しても書き出さない（持ち主の zz のタブの並びと本文を上書きしない）
#[gpui_kit::test]
fn a_window_without_the_session_does_not_restore_or_write_it(cx: &mut TestAppContext) {
    let host = two_files();
    let saved = session(vec![untitled(1, "memo"), file(2, "/w/c.txt")], 1);
    let (workspace, cx) = open_launched(cx, &host, Some(saved), without_vim(), Launch::SessionHeld);
    assert_eq!(tab_ids(&workspace, cx), [1]);
    assert_eq!(selected_document_text(&workspace, cx).as_deref(), Some(""));
    assert_eq!(host.loads(std::path::Path::new("/w/c.txt")), 0);
    input(cx, "x");
    wait_for_persist(cx);
    assert_eq!(host.sessions().len(), 0);
    quit(&workspace, cx);
    assert_eq!(host.sessions().len(), 0);
}

/// 機微な言語（作り話の定義。プロセスの言語の一覧には足さない）を、選んでいるタブに当てる（言語のメニューで
/// 選ぶのと同じ道）
fn make_sensitive(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) {
    let mut languages = Languages::builtin();
    languages.add(
        LanguageDefinition::parse(
            "name = \"Sample Secret\"\nextensions = [\"zzsecret\"]\nsensitive = true\n",
        )
        .expect("the definition is valid"),
    );
    let language = languages
        .by_name("Sample Secret")
        .expect("the language was added");
    let choice = LanguageChoice::of(&language, false);
    cx.update(|window, cx| {
        let view = workspace
            .read(cx)
            .selected_document()
            .cloned()
            .expect("a document tab");
        view.update(cx, |view, cx| {
            view.send_document(DocumentEvent::Choose(choice), window, cx);
        });
    });
    cx.run_until_parked();
}

/// ほかの zz がセッションを使っているときのウインドウはタブを残さないので、失うもののあるタブ（中身のある無題の
/// タブ・保存していないファイル・機微なタブ）があれば、ウインドウを閉じる・終了する前に、タブをまとめて閉じるときと
/// 同じ文で確かめる（機微なタブも、終了の「次の起動に残らない」の文でなく同じ文）。失うものがなければ尋ねない。
/// 取り消せば残り、閉じると答えれば閉じる
#[gpui_kit::test]
fn closing_a_window_without_the_session_asks_first(cx: &mut TestAppContext) {
    const SEVERAL: &str = "Unsaved changes and the contents of untitled tabs will be lost.";
    let host = two_files();
    let (workspace, cx) = open_launched(cx, &host, None, without_vim(), Launch::SessionHeld);
    assert!(cx.simulate_close());
    assert!(!cx.has_pending_prompt());
    // 中身のある無題のタブ
    input(cx, "memo");
    assert!(!cx.simulate_close(), "the window must not close yet");
    assert_eq!(
        cx.pending_prompt(),
        Some((
            "Close \"memo\"?".to_string(),
            "The contents of this untitled tab will be lost.".to_string()
        ))
    );
    cx.simulate_prompt_answer("Cancel");
    cx.run_until_parked();
    assert_eq!(cx.windows().len(), 1);
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("memo")
    );
    // 保存していないファイル
    open_arguments(&workspace, cx, &["/w/c.txt"]);
    input(cx, "x");
    act(cx, Quit);
    assert_eq!(
        cx.pending_prompt(),
        Some((
            "2 tabs have unsaved changes. Close them?".to_string(),
            SEVERAL.to_string()
        ))
    );
    cx.simulate_prompt_answer("Cancel");
    cx.run_until_parked();
    assert_eq!(tab_ids(&workspace, cx), [1, 2]);
    // 機微なタブ
    open_arguments(&workspace, cx, &["/w/old.txt"]);
    make_sensitive(&workspace, cx);
    input(cx, "y");
    assert!(!cx.simulate_close());
    assert_eq!(
        cx.pending_prompt(),
        Some((
            "3 tabs have unsaved changes. Close them?".to_string(),
            SEVERAL.to_string()
        ))
    );
    cx.simulate_prompt_answer("Cancel");
    cx.run_until_parked();
    assert_eq!(tab_ids(&workspace, cx), [1, 2, 3]);
    act(cx, Quit);
    cx.simulate_prompt_answer("Close");
    cx.run_until_parked();
    assert_eq!(cx.windows(), Vec::<AnyWindowHandle>::new());
    assert_eq!(host.sessions().len(), 0);
}

// ---- 裏で読む ----

/// 止めていたレーン `paths` を離し、預かっていた仕事（開くときに解く・読む）を実行して結果を渡す（そのあとに頼んだ
/// 仕事は、その場で実行する）
fn release_reads(host: &MemoryHost, paths: &[&str], cx: &mut VisualTestContext) {
    for path in paths {
        host.release_lane(path);
    }
    cx.run_until_parked();
}

/// 引数のファイルも、タブをすぐ出して裏で読む（読み込み中と出す）。起動のときの無題のタブを閉じるか・開けなかった
/// ものの知らせ・カーソルの位置は、全部読み終えてから決める（開けなかったことは端末に返さない）
#[gpui_kit::test]
fn argument_files_show_their_tabs_at_once_and_are_read_in_the_background(cx: &mut TestAppContext) {
    let host = with_unreadable(
        MemoryHost::default().with_file("/w/a.txt", TEXT),
        &["/w/gone.txt"],
    );
    let (workspace, cx) = open_launched(cx, &host, None, AppConfig::default(), Launch::Normal);
    host.hold_lane("/w/a.txt");
    host.hold_lane("/w/gone.txt");
    let failures = open_arguments(&workspace, cx, &["/w/a.txt:2", "/w/gone.txt"]);
    assert_eq!(failures, Vec::<String>::new());
    assert_eq!(titles(&workspace, cx), ["Untitled", "a.txt", "gone.txt"]);
    assert_eq!(selected_document_text(&workspace, cx).as_deref(), Some(""));
    assert_eq!(
        notice_text(&workspace, cx),
        None,
        "読み終えるまで知らせない"
    );

    release_reads(&host, &["/w/a.txt", "/w/gone.txt"], cx);
    assert_eq!(titles(&workspace, cx), ["a.txt"]);
    assert_eq!(
        selected_path(&workspace, cx),
        Some(PathBuf::from("/w/a.txt"))
    );
    assert_eq!(cursor(&workspace, cx), Some(4), "2 行目の頭");
    assert_eq!(
        notice_text(&workspace, cx).as_deref(),
        Some("Cannot open /w/gone.txt: permission denied")
    );
}

/// 読んでいる間に読み込み中のタブを閉じたら、そのファイルは開けなかった扱い（知らせない）。ほかに開けたものが
/// なければ、起動のときの無題のタブを残す
#[gpui_kit::test]
fn closing_an_argument_tab_while_it_is_read_keeps_the_untitled_tab(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", TEXT));
    let (workspace, cx) = open_launched(cx, &host, None, AppConfig::default(), Launch::Normal);
    host.hold_lane("/w/a.txt");
    open_arguments(&workspace, cx, &["/w/a.txt"]);
    assert_eq!(titles(&workspace, cx), ["Untitled", "a.txt"]);
    act(cx, CloseTab);
    release_reads(&host, &["/w/a.txt"], cx);
    assert_eq!(titles(&workspace, cx), ["Untitled"]);
    assert_eq!(notice_text(&workspace, cx), None);
}
