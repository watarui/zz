//! 機微なタブ（言語の定義に `sensitive = true` と書いた言語のタブ）を、セッションと最近使ったファイルに残さない。
//!
//! 機微な言語は、テストの中で作った作り話の定義（`Sample Secret`）を、言語のメニューで選ぶのと同じ道
//! （`DocumentEvent::Choose`）で当てる。ファイルを開くときの判定（拡張子）を通すテストと、定義を読み直すテスト
//! だけが、プロセスに 1 つの言語の一覧に足す（`languages::keep_for_tests`。名前も拡張子もほかに当たらない）。

use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::{AnyWindowHandle, Entity, Modifiers, TestAppContext, VisualTestContext};
use zz_core::app::change_marks::COMPUTE_DELAY;
use zz_core::app::document::{DocumentEvent, LanguageChoice};
use zz_core::app::recent_files::RecentFiles;
use zz_core::app::tabs::TabId;
use zz_core::cli::Launch;
use zz_core::syntax::{Language, LanguageDefinition, Languages};

use super::{
    act, file, input, last_notice, open, open_arguments, open_launched, open_path, open_vim,
    open_with, press, primary, render, selected_diff, session, set_clipboard, tab_ids, untitled,
    wait_for_persist, with_vim, without_vim,
};
use crate::actions::{
    CloseTab, CompareWithClipboard, GoToFile, NewTab, Quit, RevertChange, SelectTab1, SelectTab2,
    SelectTab3, TogglePin,
};
use crate::document_view::Refusal;
use crate::host::memory::MemoryHost;
use crate::host::{SessionTab, SessionText, TextFile, TextRef};
use crate::test_support::{LogLine, capture_log, keys};
use crate::workspace::Workspace;
use crate::workspace::tab_slot::TabSlot;

/// 読めないファイル（あるが、読む権限がない）を置く。ない名前は新しいファイルとして開くので、開けないファイルには
/// これを使う
fn unreadable(host: &MemoryHost, paths: &[&str]) {
    for path in paths {
        host.write_file(path, "ZZSECRET body\n");
        host.set_readable(path, false);
    }
}

/// 作り話の言語の定義（機微かを選べる）
fn definition(name: &str, extension: &str, sensitive: bool) -> LanguageDefinition {
    LanguageDefinition::parse(&format!(
        "name = \"{name}\"\nextensions = [\"{extension}\"]\nsensitive = {sensitive}\n"
    ))
    .expect("the definition is valid")
}

/// テストの中だけの機微な言語（プロセスの一覧には足さない）
pub(super) fn sample_secret() -> Language {
    language(definition("Sample Secret", "zzsecret", true))
}

fn language(definition: LanguageDefinition) -> Language {
    let name = definition.name().to_string();
    let mut languages = Languages::builtin();
    languages.add(definition);
    languages.by_name(&name).expect("the language was added")
}

/// 選んでいるタブの言語を選び直す（言語のメニューで選ぶのと同じ）
pub(super) fn choose(
    workspace: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    language: &Language,
) {
    let choice = LanguageChoice::of(language, false);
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

/// 最後に書き出したセッションのタブの ID と、ファイルのタブのパス
fn session_tabs(host: &MemoryHost) -> (Vec<u128>, Vec<PathBuf>) {
    let session = host.last_session().expect("the session is written");
    let ids = session.tabs.iter().map(|tab| tab.tab.id.get()).collect();
    let paths = session
        .tabs
        .iter()
        .filter_map(|tab| tab.snapshot.location.path().map(PathBuf::from))
        .collect();
    (ids, paths)
}

/// 画面を作ってあるタブの本文（まだ作っていなければ `None`）
fn shown_text(
    workspace: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    id: u128,
) -> Option<String> {
    workspace.read_with(cx, |workspace, cx| {
        let view = workspace.content(TabId::new(id))?.document()?;
        Some(view.read(cx).text(cx).to_string())
    })
}

fn is_deferred(workspace: &Entity<Workspace>, cx: &mut VisualTestContext, id: u128) -> bool {
    workspace.read_with(cx, |workspace, _| {
        matches!(
            workspace.slots.get(&TabId::new(id)),
            Some(TabSlot::Deferred(_))
        )
    })
}

/// 開いているパレットの行の文字（並べる順）
fn palette_rows(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<String> {
    workspace.read_with(cx, |workspace, cx| {
        workspace
            .palette
            .as_ref()
            .map_or_else(Vec::new, |open| open.view.read(cx).marked_rows())
    })
}

/// 機微なタブで実行した Ex コマンドは、`:` のパレットに並べるために覚えない（ほかのタブのパレットに出さない）。
/// ふつうのタブで実行したものは覚える
#[gpui_kit::test]
fn ex_commands_run_in_a_sensitive_tab_are_not_remembered(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open_vim(cx, &host);
    let run = |cx: &mut VisualTestContext, command: &str| {
        press(cx, ":");
        input(cx, command);
        press(cx, "enter");
    };
    choose(&workspace, cx, &sample_secret());
    run(cx, "s/a/x/");
    assert_eq!(recent_ex_commands(cx), [] as [&str; 0]);
    choose(&workspace, cx, &Languages::builtin().plain());
    run(cx, "s/b/y/");
    assert_eq!(recent_ex_commands(cx), ["s/b/y/"]);
    assert_eq!(
        workspace.read_with(cx, |workspace, cx| workspace
            .selected_document()
            .map(|view| view.read(cx).text(cx).to_string())),
        Some("xyc".to_string())
    );
}

/// `:` のパレットに並べるために覚えている Ex コマンド（新しい順）
fn recent_ex_commands(cx: &mut VisualTestContext) -> Vec<String> {
    cx.update(|_, cx| {
        crate::recent_ex_commands::current(cx)
            .iter()
            .map(|text| text.as_str().to_string())
            .collect()
    })
}

/// 機微なタブは、保存していない変更があっても、本文もパスもセッションに書かない。ふつうのタブは今までどおり
#[gpui_kit::test]
fn a_sensitive_tab_is_left_out_of_the_session(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", "alpha\n")
            .with_file("/w/data.txt", "ZZSECRET\n"),
    );
    let (workspace, cx) = open_with(cx, &host, None, without_vim());
    open_path(&workspace, cx, "/w/a.txt");
    input(cx, "x");
    open_path(&workspace, cx, "/w/data.txt");
    choose(&workspace, cx, &sample_secret());
    input(cx, "y");
    assert_eq!(tab_ids(&workspace, cx), [1, 2, 3]);
    wait_for_persist(cx);
    let (ids, paths) = session_tabs(&host);
    assert_eq!(ids, [1, 2]);
    assert_eq!(paths, [PathBuf::from("/w/a.txt")]);
    // ふつうのタブの保存していない本文は書き、機微なタブの本文は書かない
    assert!(host.session_text_writes().contains(&2));
    assert!(!host.session_text_writes().contains(&3));
}

/// 中身のある無題のタブが機微になったら、次の書き出しでセッションから外れる（選んでいたなら、隣を選んでおく）
#[gpui_kit::test]
fn a_tab_that_becomes_sensitive_leaves_the_session(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open_with(cx, &host, None, without_vim());
    act(cx, NewTab);
    input(cx, "ZZSECRET memo");
    wait_for_persist(cx);
    assert_eq!(session_tabs(&host).0, [1, 2]);
    assert!(host.session_text_writes().contains(&2));
    choose(&workspace, cx, &sample_secret());
    wait_for_persist(cx);
    assert_eq!(session_tabs(&host).0, [1]);
    assert_eq!(
        host.last_session().and_then(|session| session.selected),
        Some(TabId::new(1))
    );
}

/// 機微な言語から選び直したら、その時から守らない（次の書き出しでセッションに入る）
#[gpui_kit::test]
fn a_tab_that_stops_being_sensitive_returns_to_the_session(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open_with(cx, &host, None, without_vim());
    act(cx, NewTab);
    choose(&workspace, cx, &sample_secret());
    input(cx, "memo");
    wait_for_persist(cx);
    assert_eq!(session_tabs(&host).0, [1]);
    assert!(!host.session_text_writes().contains(&2));
    choose(&workspace, cx, &Language::default());
    wait_for_persist(cx);
    assert_eq!(session_tabs(&host).0, [1, 2]);
    assert!(host.session_text_writes().contains(&2));
}

/// 前のセッションに機微なタブがあれば（定義にあとから `sensitive` を足した）、選んでいなくても起動のときに開いて
/// 本文をメモリーに読み、すぐ書き出してセッションから外す
#[gpui_kit::test]
fn a_restored_sensitive_tab_is_opened_at_once_and_dropped(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let mut secret = untitled(2, "ZZSECRET memo\n");
    secret.snapshot.language = sample_secret();
    let restored = session(vec![untitled(1, "memo"), secret, untitled(3, "")], 1);
    let (workspace, cx) = open(cx, &host, Some(restored));
    assert!(!is_deferred(&workspace, cx, 2));
    assert!(is_deferred(&workspace, cx, 3));
    assert_eq!(
        shown_text(&workspace, cx, 2).as_deref(),
        Some("ZZSECRET memo\n")
    );
    // ほかに何も変えなくても書き出す
    wait_for_persist(cx);
    assert_eq!(session_tabs(&host).0, [1, 3]);
    assert_eq!(tab_ids(&workspace, cx), [1, 2, 3]);
}

/// 本文のファイルを今は読めない、戻した機微なタブ（本文は `secret`。選んでいるのは無題のタブ 1）
fn unreadable_sensitive_session(host: &MemoryHost, saved: &str) -> crate::host::Session {
    host.set_session_text_error(saved, Some(std::io::ErrorKind::PermissionDenied));
    let mut snapshot = untitled(2, "").snapshot;
    snapshot.language = sample_secret();
    let reference = TextRef::new(saved.to_string(), 6);
    let secret = SessionTab {
        snapshot,
        text: Some(SessionText::File(TextFile::new(
            PathBuf::from(saved),
            reference,
            "secret",
        ))),
        ..untitled(2, "")
    };
    session(vec![untitled(1, "memo"), secret], 1)
}

/// `sensitive_tab_kept` の行の数
fn kept_lines(lines: &[crate::test_support::LogLine]) -> usize {
    lines
        .iter()
        .filter(|line| line.text == "session.sensitive_tab_kept reason=unreadable")
        .count()
}

/// 戻した機微なタブの本文を今は読めなければ、画面を作らずにセッションに書き続ける（外すと本文のファイルが消え、
/// 中身を失う）。見直しはタブが替わるたび・打つたびに通るが、読めなかったタブを試すのは 1 回だけ（warn の行も
/// 1 回）。定義を読み直したらもう 1 回試す。利用者が選べば、ふつうの道で読み、読めたらセッションから外れる
#[gpui_kit::test]
fn a_restored_sensitive_tab_that_cannot_be_read_stays_in_the_session(cx: &mut TestAppContext) {
    let saved = "/data/session/o/2-1.txt";
    let host = Arc::new(
        MemoryHost::default()
            .with_config("")
            .with_session_text(saved, b"secret"),
    );
    let restored = unreadable_sensitive_session(&host, saved);
    let mut opened = None;
    let mut lines =
        capture_log(|| opened = Some(open_with(cx, &host, Some(restored), without_vim())));
    let (workspace, cx) = opened.expect("the window is open");
    assert!(is_deferred(&workspace, cx, 2));
    assert_eq!(host.session_text_reads(saved), 1);
    // タブを増やす・選ぶ・打つ・書き出す: どれも見直しを通るが、もう読まない
    lines.extend(capture_log(|| {
        act(cx, NewTab);
        act(cx, SelectTab1);
        input(cx, "x");
        wait_for_persist(cx);
    }));
    assert_eq!(host.session_text_reads(saved), 1);
    assert_eq!(kept_lines(&lines), 1, "{lines:?}");
    assert_eq!(session_tabs(&host).0, [1, 3, 2]);
    // 定義を読み直したら、もう 1 回だけ試す
    let reload = capture_log(|| {
        host.write_config("");
        super::reload_settings(cx);
        input(cx, "y");
        act(cx, NewTab);
    });
    assert_eq!(host.session_text_reads(saved), 2);
    assert_eq!(kept_lines(&reload), 1, "{reload:?}");
    assert!(is_deferred(&workspace, cx, 2));
    // 利用者が選んだら、ふつうの道で読む（読めなければほかのタブを選んで知らせる）
    act(cx, crate::actions::SelectLastTab);
    assert_eq!(host.session_text_reads(saved), 3);
    assert!(is_deferred(&workspace, cx, 2));
    // 読めるようになってから選べば開き、次の書き出しでセッションから外れる
    host.set_session_text_error(saved, None);
    act(cx, crate::actions::SelectLastTab);
    assert_eq!(host.session_text_reads(saved), 4);
    assert!(!is_deferred(&workspace, cx, 2));
    assert_eq!(shown_text(&workspace, cx, 2).as_deref(), Some("secret"));
    wait_for_persist(cx);
    assert!(!session_tabs(&host).0.contains(&2));
}

/// 機微なファイルは最近使ったファイルに足さない（開いたとき・開いているタブを選び直したとき・開いたまま書き出した
/// とき）。ファイルの検索では、開いているタブとしては出るが、閉じたら出ない
#[gpui_kit::test]
fn a_sensitive_file_is_not_added_to_recent_files(cx: &mut TestAppContext) {
    crate::languages::keep_for_tests(definition("Sample Secret", "zzsecret", true));
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", "alpha\n")
            .with_file("/s/data.zzsecret", "ZZSECRET\n"),
    );
    let (workspace, cx) = open(cx, &host, None);
    open_path(&workspace, cx, "/w/a.txt");
    // 一覧のファイルには、あとで消すとしても、一度も書かない
    let saves = |lines: &[crate::test_support::LogLine]| {
        lines
            .iter()
            .filter(|line| line.text.starts_with("recent.files_saved"))
            .count()
    };
    let lines = capture_log(|| open_path(&workspace, cx, "/s/data.zzsecret"));
    assert_eq!(saves(&lines), 0, "{lines:?}");
    let sensitive = workspace.read_with(cx, |workspace, cx| {
        workspace
            .selected_document()
            .is_some_and(|view| view.read(cx).is_sensitive())
    });
    assert!(sensitive);
    assert_eq!(host.recent(), [PathBuf::from("/w/a.txt")]);
    // 開いているタブを選び直しても足さない
    act(cx, SelectTab2);
    let lines = capture_log(|| open_path(&workspace, cx, "/s/data.zzsecret"));
    assert_eq!(saves(&lines), 0, "{lines:?}");
    assert_eq!(tab_ids(&workspace, cx), [1, 2, 3]);
    // 開いたまま書き出しても（開いているファイルを一覧に足す）足さない
    wait_for_persist(cx);
    assert_eq!(host.recent(), [PathBuf::from("/w/a.txt")]);
    // ファイルの検索: 開いているタブとしては出る（a.txt を選んでいるので、同じフォルダのファイルとしては出ない）
    act(cx, SelectTab2);
    act(cx, GoToFile);
    input(cx, "zzsecret");
    let rows = palette_rows(&workspace, cx);
    assert!(rows.len() == 1 && rows[0].contains("/s/"), "{rows:?}");
    act(cx, GoToFile);
    // 閉じたら、最近使ったファイルとしても出ない
    act(cx, crate::actions::SelectLastTab);
    act(cx, CloseTab);
    assert_eq!(tab_ids(&workspace, cx), [1, 2]);
    act(cx, GoToFile);
    input(cx, "zzsecret");
    assert_eq!(palette_rows(&workspace, cx), Vec::<String>::new());
}

/// 前の一覧に機微なファイルがあれば（定義にあとから `sensitive` を足した）、起動のときに落として書き出す
#[gpui_kit::test]
fn recent_files_drop_sensitive_paths_saved_before(cx: &mut TestAppContext) {
    crate::languages::keep_for_tests(definition("Sample Secret", "zzsecret", true));
    let host = Arc::new(MemoryHost::default());
    let saved = [PathBuf::from("/s/data.zzsecret"), PathBuf::from("/w/a.txt")];
    host.save_recent(&RecentFiles::from_saved(saved, 10));
    let (_workspace, _cx) = open(cx, &host, None);
    assert_eq!(host.recent(), [PathBuf::from("/w/a.txt")]);
}

/// ふつうに開いたファイル（最近使ったファイルに入る）のタブが機微になったら、一覧から消す
#[gpui_kit::test]
fn recent_files_forget_a_path_whose_tab_becomes_sensitive(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", "alpha\n")
            .with_file("/w/data.txt", "ZZSECRET\n"),
    );
    let (workspace, cx) = open(cx, &host, None);
    open_path(&workspace, cx, "/w/a.txt");
    open_path(&workspace, cx, "/w/data.txt");
    assert_eq!(
        host.recent(),
        [PathBuf::from("/w/data.txt"), PathBuf::from("/w/a.txt")]
    );
    choose(&workspace, cx, &sample_secret());
    assert_eq!(host.recent(), [PathBuf::from("/w/a.txt")]);
    wait_for_persist(cx);
    assert_eq!(host.recent(), [PathBuf::from("/w/a.txt")]);
}

/// 定義を読み直して機微になった言語の、まだ画面を作っていないタブは、言語を今の定義に差し替えて開き、セッション
/// から外す。最近使ったファイルからも、パスでその言語に当たるものを消す
#[gpui_kit::test]
fn a_definition_made_sensitive_on_reload_reaches_tabs_not_shown_yet(cx: &mut TestAppContext) {
    // ほかのテストに響かないよう、このテストだけの名前と拡張子にする
    let (name, extension) = ("Sample Vault", "zzvault");
    let host = Arc::new(
        MemoryHost::default()
            .with_config("")
            .with_file("/w/v.zzvault", "ZZSECRET\n"),
    );
    // 開いていない（閉じた）機微なファイルも、最近使ったファイルに残っている
    let recent = [
        PathBuf::from("/w/v.zzvault"),
        PathBuf::from("/w/closed.zzvault"),
        PathBuf::from("/w/a.txt"),
    ];
    host.save_recent(&RecentFiles::from_saved(recent.clone(), 10));
    let mut vault = super::file(2, "/w/v.zzvault");
    vault.snapshot.language = language(definition(name, extension, false));
    let restored = session(vec![untitled(1, "memo"), vault], 1);
    let (workspace, cx) = open(cx, &host, Some(restored));
    act(cx, NewTab);
    wait_for_persist(cx);
    assert!(is_deferred(&workspace, cx, 2));
    assert_eq!(session_tabs(&host).0, [1, 3, 2]);
    assert_eq!(host.recent(), recent);
    crate::languages::keep_for_tests(definition(name, extension, true));
    host.write_config("");
    assert!(!logs_switched(&workspace, cx));
    super::reload_settings(cx);
    assert!(!is_deferred(&workspace, cx, 2));
    assert!(logs_switched(&workspace, cx));
    wait_for_persist(cx);
    assert_eq!(session_tabs(&host).0, [1, 3]);
    assert_eq!(host.recent(), [PathBuf::from("/w/a.txt")]);
}

/// 戻したタブを裏で読み込んでいる間に、定義を読み直して機微になった言語は、読んでいる間のタブ（保存しておいた中身
/// から答える）にも、読み終えたタブにも当てる（読み始めたときの古い定義のままにしない）
#[gpui_kit::test]
fn a_definition_made_sensitive_while_restoring_reaches_the_tab_once_read(cx: &mut TestAppContext) {
    // ほかのテストに響かないよう、このテストだけの名前と拡張子にする
    let (name, extension) = ("Sample Loading Vault", "zzloadingvault");
    let host = Arc::new(
        MemoryHost::default()
            .with_config("")
            .with_file("/w/v.zzloadingvault", "data\n"),
    );
    let mut vault = super::file(2, "/w/v.zzloadingvault");
    vault.snapshot.language = language(definition(name, extension, false));
    let restored = session(vec![untitled(1, "memo"), vault], 1);
    let (workspace, cx) = open(cx, &host, Some(restored));
    host.hold_lane("/w/v.zzloadingvault");
    act(cx, SelectTab2);
    crate::languages::keep_for_tests(definition(name, extension, true));
    host.write_config("");
    super::reload_settings(cx);
    // 読んでいる間も、保存しておいた中身から答えるタブは機微になる（ログを切り替える）
    assert!(logs_switched(&workspace, cx));
    host.release_lane("/w/v.zzloadingvault");
    cx.run_until_parked();
    let sensitive = workspace.read_with(cx, |workspace, cx| {
        workspace
            .selected_document()
            .is_some_and(|view| view.read(cx).is_sensitive())
    });
    assert!(sensitive, "読み終えたタブが機微でない");
    assert!(logs_switched(&workspace, cx));
}

/// 定義を読み直したとき、開いているタブと最近使ったファイルも、開くときと同じように解いたパス（リンクの先）でも
/// 当てる（足した定義にリンクの先だけが当たるタブを機微にし、最近使ったファイルからもセッションからも消す）。
/// リンクは `MemoryHost` が持ち、解いたパスは I/O ワーカーの仕事が解いて表に入れる（開いたファイルは読む仕事が、
/// 閉じたファイルは機微な定義があるときの調べる仕事が解く）。定義のフォルダの名前は、ほかのテストに当たらないもの
#[gpui_kit::test]
fn a_definition_matching_only_through_a_link_reaches_an_open_tab(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_config("")
            .with_symlink("/w/link", "/w/zzlinkedvault")
            .with_file("/w/zzlinkedvault/data.txt", "secret\n"),
    );
    let path = PathBuf::from("/w/link/data.txt");
    // 開いていない（閉じた）ファイルも、最近使ったファイルに残っている
    let closed = PathBuf::from("/w/link/closed.txt");
    let kept = PathBuf::from("/w/a.txt");
    host.save_recent(&RecentFiles::from_saved([closed.clone(), kept.clone()], 10));
    let (workspace, cx) = open(cx, &host, None);
    open_path(&workspace, cx, "/w/link/data.txt");
    assert_eq!(host.recent(), [path.clone(), closed, kept.clone()]);
    wait_for_persist(cx);
    assert_eq!(session_tabs(&host).1, std::slice::from_ref(&path));
    assert!(!logs_switched(&workspace, cx));
    crate::languages::keep_for_tests(
        LanguageDefinition::parse(
            "name = \"Sample Linked Vault\"\npaths = [\"zzlinkedvault/*\"]\nsensitive = true\n",
        )
        .expect("the definition is valid"),
    );
    host.write_config("");
    super::reload_settings(cx);
    // 開いているタブは機微になり（ログの切り替えが入る）、開いているパスも閉じたパスも一覧から消える
    assert!(logs_switched(&workspace, cx));
    assert_eq!(host.recent(), [kept]);
    wait_for_persist(cx);
    assert_eq!(session_tabs(&host).1, Vec::<PathBuf>::new());
}

/// 機微な定義があれば、起動のときに、最近使ったファイルと戻したタブのまだ解いていないパスを I/O ワーカーの調べる
/// 仕事で解き、解いたパス（リンクの先）で機微な定義に当たるものを、最近使ったファイルから消し、まだ画面を作って
/// いないタブは機微なタブにする（すぐ読んでセッションから外す）。画面のスレッドはファイルシステムに触らない。
/// 定義のフォルダの名前は、ほかのテストに当たらないもの
#[gpui_kit::test]
fn paths_sensitive_only_through_a_link_are_resolved_at_launch(cx: &mut TestAppContext) {
    crate::languages::keep_for_tests(
        LanguageDefinition::parse(
            "name = \"Sample Launch Vault\"\npaths = [\"zzlaunchvault/*\"]\nsensitive = true\n",
        )
        .expect("the definition is valid"),
    );
    let host = Arc::new(
        MemoryHost::default()
            .with_symlink("/w/launch", "/w/zzlaunchvault")
            .with_file("/w/zzlaunchvault/restored.txt", "ZZSECRET\n")
            .with_file("/w/a.txt", "alpha\n"),
    );
    let kept = PathBuf::from("/w/a.txt");
    host.save_recent(&RecentFiles::from_saved(
        [PathBuf::from("/w/launch/closed.txt"), kept.clone()],
        10,
    ));
    let restored = session(
        vec![
            untitled(1, "memo"),
            super::file(2, "/w/launch/restored.txt"),
        ],
        1,
    );
    let (workspace, cx) = open(cx, &host, Some(restored));
    assert_eq!(host.recent(), [kept]);
    assert!(!is_deferred(&workspace, cx, 2));
    assert!(logs_switched(&workspace, cx));
    wait_for_persist(cx);
    assert_eq!(session_tabs(&host).0, [1]);
}

/// 終了・ウインドウを閉じるときに、機微なタブについて尋ねる説明
const QUIT_DETAIL: &str =
    "Sensitive tabs are not kept for the next launch. Unsaved changes will be lost.";

/// 機微なタブでも、`:q!` は保存していない変更を捨てて、尋ねずに閉じる（ディスクのファイルは変えない）
#[gpui_kit::test]
fn vim_quit_with_a_bang_closes_a_sensitive_tab_without_asking(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", "alpha\n")
            .with_file("/w/data.txt", "one\n"),
    );
    let (workspace, cx) = open_with(cx, &host, None, with_vim());
    open_path(&workspace, cx, "/w/a.txt");
    open_path(&workspace, cx, "/w/data.txt");
    choose(&workspace, cx, &sample_secret());
    let before = tab_ids(&workspace, cx);
    keys(cx, "x:q!<enter>");
    assert!(!cx.has_pending_prompt());
    assert_eq!(tab_ids(&workspace, cx).len(), before.len() - 1);
    assert_eq!(host.bytes("/w/data.txt").as_deref(), Some(&b"one\n"[..]));
}

/// ふつうの起動でも、セッションに残らない機微なタブに保存していない変更（か中身のある無題）があれば、ウインドウを
/// 閉じる・終了する前に確かめる（ピン留めしたタブも）。ふつうのタブの変更はセッションに残るので数えない。取り消せば
/// 残り、閉じると答えれば閉じる
#[gpui_kit::test]
fn quitting_asks_about_unsaved_sensitive_tabs(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", "alpha\n")
            .with_file("/w/data.txt", "one\n"),
    );
    let (workspace, cx) = open_with(cx, &host, None, without_vim());
    open_path(&workspace, cx, "/w/a.txt");
    input(cx, "x");
    open_path(&workspace, cx, "/w/data.txt");
    choose(&workspace, cx, &sample_secret());
    input(cx, "y");
    assert!(!cx.simulate_close(), "the window must not close yet");
    assert_eq!(
        cx.pending_prompt(),
        Some(("Close \"data.txt\"?".to_string(), QUIT_DETAIL.to_string()))
    );
    cx.simulate_prompt_answer("Cancel");
    cx.run_until_parked();
    assert_eq!(cx.windows().len(), 1);
    let tabs = tab_ids(&workspace, cx);
    // ピン留めしても数える。機微な無題のタブも、中身があれば数える
    act(cx, TogglePin);
    act(cx, NewTab);
    choose(&workspace, cx, &sample_secret());
    input(cx, "memo");
    let lines = capture_log(|| act(cx, Quit));
    assert_eq!(
        cx.pending_prompt(),
        Some((
            "2 tabs have unsaved changes. Close them?".to_string(),
            QUIT_DETAIL.to_string()
        ))
    );
    assert!(
        lines
            .iter()
            .any(|line| line.text == "tabs.close_asked count=2 loss=several"),
        "{lines:?}"
    );
    cx.simulate_prompt_answer("Cancel");
    cx.run_until_parked();
    assert_eq!(cx.windows().len(), 1);
    assert_eq!(tab_ids(&workspace, cx).len(), tabs.len() + 1);
    act(cx, Quit);
    cx.simulate_prompt_answer("Close");
    cx.run_until_parked();
    assert_eq!(cx.windows(), Vec::<AnyWindowHandle>::new());
}

/// アプリ全体の終了の受け口（最小化したウインドウだけのときなど、終了が Workspace を通らない道）でも、失うものが
/// あれば終える前に確かめる。取り消せば残り、閉じると答えれば閉じる。失うものがなければ尋ねずに終えてよい
#[gpui_kit::test]
fn quitting_without_a_main_window_still_asks_about_unsaved_sensitive_tabs(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/data.txt", "one\n"));
    let (workspace, cx) = open_with(cx, &host, None, without_vim());
    open_path(&workspace, cx, "/w/data.txt");
    choose(&workspace, cx, &sample_secret());
    assert!(
        cx.cx.update(Workspace::may_quit),
        "nothing to lose yet: quit right away"
    );
    assert!(!cx.has_pending_prompt());
    input(cx, "y");
    assert!(!cx.cx.update(Workspace::may_quit), "it must ask first");
    assert_eq!(
        cx.pending_prompt(),
        Some(("Close \"data.txt\"?".to_string(), QUIT_DETAIL.to_string()))
    );
    cx.simulate_prompt_answer("Cancel");
    cx.run_until_parked();
    assert_eq!(cx.windows().len(), 1);
    assert!(!cx.cx.update(Workspace::may_quit));
    cx.simulate_prompt_answer("Close");
    cx.run_until_parked();
    assert_eq!(cx.windows(), Vec::<AnyWindowHandle>::new());
}

/// 機微なタブでも、保存してあれば（無題なら空なら）確かめずに閉じる。ふつうのタブの保存していない変更も、
/// セッションに残るので確かめない
#[gpui_kit::test]
fn quitting_does_not_ask_when_sensitive_tabs_are_saved(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", "alpha\n")
            .with_file("/w/data.txt", "one\n"),
    );
    let (workspace, cx) = open_with(cx, &host, None, without_vim());
    open_path(&workspace, cx, "/w/a.txt");
    input(cx, "x");
    open_path(&workspace, cx, "/w/data.txt");
    choose(&workspace, cx, &sample_secret());
    act(cx, TogglePin);
    act(cx, NewTab);
    choose(&workspace, cx, &sample_secret());
    act(cx, Quit);
    assert!(!cx.has_pending_prompt());
    assert_eq!(cx.windows().len(), 1);
    assert!(cx.simulate_close());
    assert!(!cx.has_pending_prompt());
}

/// ログの切り替えが入っているか（[`Workspace::logs_switched`]。テストではログの細かさは変えない）
fn logs_switched(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> bool {
    workspace.read_with(cx, |workspace, _| workspace.logs_switched)
}

/// 切り替えが変わったときの行（`on=` の値の並び）
fn logs_switched_lines(lines: &[LogLine]) -> Vec<&str> {
    lines
        .iter()
        .filter_map(|line| line.text.strip_prefix("document.logs_switched on="))
        .collect()
}

/// `mark` が、`trace` でない行に出ていない。Event → Effect の行（`.handled`）の利用者の文字は、テストのビルドでは
/// 中身を見せる型が書くので見ない（製品では伏せ、機微なタブが開いている間はファイルの名前も伏せる。伏せた形は
/// 場面で見る）
fn assert_not_logged_above_trace(lines: &[LogLine], mark: &str) {
    let leaks: Vec<_> = lines
        .iter()
        .filter(|line| {
            line.level != log::Level::Trace
                && !line.text.contains(".handled ")
                && line.text.contains(mark)
        })
        .collect();
    assert!(leaks.is_empty(), "{mark:?} が出た: {leaks:#?}");
}

/// 開けなかったファイルの行（`file.open_failed name=…`）
fn open_failed(lines: &[LogLine]) -> Vec<&str> {
    lines
        .iter()
        .filter(|line| line.text.starts_with("file.open_failed "))
        .map(|line| line.text.as_str())
        .collect()
}

/// 機微なタブが開いている間は、どのファイルの名前もログに書かない（伏せた形 `<sensitive>` だけ）。パスが機微な
/// 定義に当たるファイルの名前は、タブがなくても書かない。機微なタブを閉じたら、ふつうのファイルの名前に戻る
#[gpui_kit::test]
fn file_names_are_hidden_while_a_sensitive_tab_is_open(cx: &mut TestAppContext) {
    crate::languages::keep_for_tests(definition("Sample Secret", "zzsecret", true));
    let host =
        Arc::new(MemoryHost::default().with_file("/w/ZZSECRETname.zzsecret", "ZZSECRET body\n"));
    unreadable(&host, &["/w/gone.txt", "/w/ZZSECRETgone.zzsecret"]);
    let restored = session(vec![untitled(1, "memo")], 1);
    let (workspace, cx) = open_with(cx, &host, Some(restored), without_vim());
    let mut all = Vec::new();
    // 別々に渡す（一緒に渡すと、ふつうのファイルを読み終えたときに、機微なファイルの読み込み中のタブが開いているので
    // 名前を伏せる）
    let lines = capture_log(|| {
        open_arguments(&workspace, cx, &["/w/gone.txt"]);
        open_arguments(&workspace, cx, &["/w/ZZSECRETgone.zzsecret"]);
    });
    assert_eq!(
        open_failed(&lines),
        [
            "file.open_failed name=gone.txt",
            "file.open_failed name=<sensitive>"
        ]
    );
    assert!(!logs_switched(&workspace, cx));
    all.extend(lines);
    let lines = capture_log(|| open_path(&workspace, cx, "/w/ZZSECRETname.zzsecret"));
    assert!(logs_switched(&workspace, cx));
    assert_eq!(logs_switched_lines(&lines), ["true"]);
    all.extend(lines);
    let lines = capture_log(|| {
        open_arguments(&workspace, cx, &["/w/gone.txt"]);
    });
    assert_eq!(open_failed(&lines), ["file.open_failed name=<sensitive>"]);
    all.extend(lines);
    // 2・3 番は、開けなかったファイルの読み込み中のタブが使った
    assert_eq!(tab_ids(&workspace, cx), [1, 4]);
    let lines = capture_log(|| {
        act(cx, SelectTab2);
        act(cx, CloseTab);
    });
    assert_eq!(tab_ids(&workspace, cx), [1]);
    assert!(!logs_switched(&workspace, cx));
    assert_eq!(logs_switched_lines(&lines), ["false"]);
    all.extend(lines);
    let lines = capture_log(|| {
        open_arguments(&workspace, cx, &["/w/gone.txt"]);
    });
    assert_eq!(open_failed(&lines), ["file.open_failed name=gone.txt"]);
    all.extend(lines);
    assert_not_logged_above_trace(&all, "ZZSECRET");
}

/// ログの切り替えは、機微なタブが 1 つでも開いている間だけ入る（開く・閉じる・言語を選び直す）。比べた片方が
/// 機微な差分のタブも数える（元のタブを閉じても、差分のタブが開いている間は入ったまま）
#[gpui_kit::test]
fn the_log_switch_follows_open_sensitive_tabs(cx: &mut TestAppContext) {
    crate::languages::keep_for_tests(definition("Sample Secret", "zzsecret", true));
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/one.zzsecret", "one\n")
            .with_file("/w/two.zzsecret", "two\n"),
    );
    let restored = session(vec![untitled(1, "memo")], 1);
    let (workspace, cx) = open_with(cx, &host, Some(restored), without_vim());
    assert!(!logs_switched(&workspace, cx));
    let lines = capture_log(|| {
        open_path(&workspace, cx, "/w/one.zzsecret");
        assert!(logs_switched(&workspace, cx));
        open_path(&workspace, cx, "/w/two.zzsecret");
        act(cx, CloseTab);
        assert_eq!(tab_ids(&workspace, cx), [1, 2]);
        assert!(logs_switched(&workspace, cx));
        // 機微なタブを比べた差分のタブだけが残っても、入ったまま
        act(cx, SelectTab2);
        set_clipboard(cx, "abc");
        act(cx, CompareWithClipboard);
        assert_eq!(tab_ids(&workspace, cx), [1, 2, 4]);
        act(cx, SelectTab2);
        act(cx, CloseTab);
        assert_eq!(tab_ids(&workspace, cx), [1, 4]);
        assert!(logs_switched(&workspace, cx));
        act(cx, SelectTab2);
        act(cx, CloseTab);
        assert_eq!(tab_ids(&workspace, cx), [1]);
        assert!(!logs_switched(&workspace, cx));
        // 言語を選び直す
        choose(&workspace, cx, &sample_secret());
        assert!(logs_switched(&workspace, cx));
        choose(&workspace, cx, &Languages::builtin().plain());
        assert!(!logs_switched(&workspace, cx));
    });
    assert_eq!(
        logs_switched_lines(&lines),
        ["true", "false", "true", "false"]
    );
}

/// 機微なタブ（と、機微なタブを比べた差分のタブ）を選んでいる間、ウインドウの題は `zz` だけ（無題のタブなら
/// 題になる本文の 1 行目も出さない）
#[gpui_kit::test]
fn the_window_title_hides_a_sensitive_tab(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let restored = session(vec![untitled(1, "abc")], 1);
    let (workspace, cx) = open_with(cx, &host, Some(restored), without_vim());
    act(cx, NewTab);
    input(cx, "ZZSECRET first line");
    render(cx);
    assert_eq!(
        cx.window_title().as_deref(),
        Some("ZZSECRET first line — zz")
    );
    choose(&workspace, cx, &sample_secret());
    render(cx);
    assert_eq!(cx.window_title().as_deref(), Some("zz"));
    act(cx, SelectTab1);
    render(cx);
    assert_eq!(cx.window_title().as_deref(), Some("abc — zz"));
    act(cx, SelectTab2);
    set_clipboard(cx, "abc");
    act(cx, CompareWithClipboard);
    assert_eq!(tab_ids(&workspace, cx), [1, 2, 3]);
    render(cx);
    assert_eq!(cx.window_title().as_deref(), Some("zz"));
    act(cx, SelectTab1);
    render(cx);
    assert_eq!(cx.window_title().as_deref(), Some("abc — zz"));
}

/// 差分ビューアとして呼ばれたウインドウでも、比べるファイルのどちらかが機微な定義に当たれば、差分のタブを機微と
/// して数える（ログの切り替えとウインドウの題）。開けなかったときの行も、名前を伏せる
#[gpui_kit::test]
fn a_diff_of_a_sensitive_file_counts_as_sensitive(cx: &mut TestAppContext) {
    crate::languages::keep_for_tests(definition("Sample Secret", "zzsecret", true));
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", "one\n")
            .with_file("/w/b.txt", "two\n")
            .with_file("/w/ZZSECRETc.zzsecret", "three\n"),
    );
    let (workspace, cx) = open_launched(cx, &host, None, without_vim(), Launch::DiffOnly);
    let lines = capture_log(|| {
        open_arguments(&workspace, cx, &["--diff", "/w/a.txt", "/w/b.txt"]);
        assert!(!logs_switched(&workspace, cx));
        open_arguments(
            &workspace,
            cx,
            &["--diff", "/w/a.txt", "/w/ZZSECRETc.zzsecret"],
        );
        assert!(logs_switched(&workspace, cx));
        render(cx);
        assert_eq!(cx.window_title().as_deref(), Some("zz"));
        open_arguments(&workspace, cx, &["--diff", "/w/gone.txt", "/w/b.txt"]);
    });
    assert!(
        lines
            .iter()
            .any(|line| line.text == "diff.compare_failed old=<sensitive> new=<sensitive>"),
        "{lines:#?}"
    );
    assert_not_logged_above_trace(&lines, "ZZSECRET");
}

/// パレットでコマンドを走らせる
fn run(cx: &mut VisualTestContext, title: &str) {
    press(cx, &primary("shift-p"));
    input(cx, title);
    press(cx, "enter");
}

fn recording(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> bool {
    workspace.read_with(cx, |workspace, _| workspace.recording.is_some())
}

/// 機微なタブが開いている間は、入力の記録を始めない（選んでいるタブが機微でなくても。記録は全部のタブのキーを
/// 拾うので）。記録の途中で機微なタブが開いたら、そこで止めて記録を捨て（始めた時と途中で書いたフォルダも
/// 消す）、そう知らせる
#[gpui_kit::test]
fn recording_is_refused_and_discarded_by_a_sensitive_tab(cx: &mut TestAppContext) {
    crate::languages::keep_for_tests(definition("Sample Secret", "zzsecret", true));
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", "abc\nxyz\n")
            .with_file("/w/data.zzsecret", "ZZSECRET\n"),
    );
    let restored = session(vec![untitled(1, "memo")], 1);
    let (workspace, cx) = open_with(cx, &host, Some(restored), with_vim());
    open_path(&workspace, cx, "/w/a.txt");
    open_path(&workspace, cx, "/w/data.zzsecret");
    // 機微なタブそのものも、記録を始める状態を写さない
    let refusal = cx.update(|_, cx| {
        let view = workspace.read(cx).selected_document().cloned();
        view.map(|view| view.read(cx).starting_tab(cx).map(|_| ()))
    });
    assert_eq!(refusal, Some(Err(Refusal::Sensitive)));
    act(cx, SelectTab2);
    let lines = capture_log(|| run(cx, "zz: record a scene"));
    assert!(!recording(&workspace, cx));
    assert_eq!(
        last_notice(&workspace, cx).as_deref(),
        Some("Cannot record a scene while a sensitive tab is open")
    );
    assert!(
        lines
            .iter()
            .any(|line| line.text == "recording.refused reason=sensitive"),
        "{lines:#?}"
    );
    assert_eq!(host.recordings(), []);
    // 機微なタブを閉じれば始められる（始めた時に記録のフォルダを書く）
    act(cx, SelectTab3);
    act(cx, CloseTab);
    assert_eq!(tab_ids(&workspace, cx), [1, 2]);
    act(cx, SelectTab2);
    run(cx, "zz: record a scene");
    assert!(recording(&workspace, cx));
    press(cx, "j");
    // 入力が途切れると、途中の場面を書き直す
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(1500));
    cx.run_until_parked();
    let recordings = host.recordings();
    assert_eq!(recordings.len(), 1, "{recordings:?}");
    assert_eq!(recordings[0].rewrites, 1);
    // 途中で機微なタブが開いたら、記録を捨てる: 記録のフォルダもファイルも 1 つも残らない
    let lines = capture_log(|| open_path(&workspace, cx, "/w/data.zzsecret"));
    assert!(!recording(&workspace, cx));
    assert_eq!(host.recordings(), []);
    assert_eq!(
        last_notice(&workspace, cx).as_deref(),
        Some("Recording discarded because a sensitive tab was opened")
    );
    let recorded: Vec<_> = lines
        .iter()
        .filter(|line| line.text.starts_with("recording."))
        .map(|line| line.text.as_str())
        .collect();
    assert_eq!(
        recorded,
        ["recording.discarded reason=sensitive_tab inputs=1"],
        "{lines:#?}"
    );
    // 開いている間は、もう始めない
    run(cx, "zz: record a scene");
    assert!(!recording(&workspace, cx));
    assert_eq!(host.recordings(), []);
}

/// タブバーの隅の印（タブごとに、左上・右上・左下・右下の色）
fn corner_marks(
    workspace: &Entity<Workspace>,
    cx: &mut VisualTestContext,
) -> Vec<[Option<gpui_kit::Hsla>; 4]> {
    cx.update(|_, cx| workspace.read(cx).tab_corner_marks(cx))
}

/// 機微なタブは、タブの右下の隅に danger の色の印を出す（選んでいないタブにも、読めずにまだ画面を作っていない
/// タブにも）。言語を選び直せば、その時から印が付く・消える。ほかの 3 隅の印は変えない。保存していない変更の
/// 右上の印（warning）とは、色でも見分けられる
#[gpui_kit::test]
fn a_sensitive_tab_is_marked_in_its_bottom_right_corner(cx: &mut TestAppContext) {
    use gpui_kit::component::ActiveTheme as _;

    let saved = "/data/session/o/2-1.txt";
    let host = Arc::new(MemoryHost::default().with_session_text(saved, b"secret"));
    let restored = unreadable_sensitive_session(&host, saved);
    let (workspace, cx) = open_with(cx, &host, Some(restored), without_vim());
    // 新しいタブは、選んでいるタブ（1）のすぐ右に入る
    act(cx, NewTab);
    assert!(is_deferred(&workspace, cx, 2));
    assert_eq!(tab_ids(&workspace, cx), [1, 3, 2]);
    let (warning, danger) = cx.update(|_, cx| (cx.theme().warning, cx.theme().danger));
    assert_ne!(warning, danger);
    let before = corner_marks(&workspace, cx);
    let bottom_right: Vec<_> = before.iter().map(|marks| marks[3]).collect();
    assert_eq!(bottom_right, [None, None, Some(danger)]);
    // 選んでいる無題のタブ（中身がない）を機微な言語にすると、そのタブだけに付く
    choose(&workspace, cx, &sample_secret());
    let [top_left, top_right, bottom_left, _] = before[1];
    assert_eq!(
        corner_marks(&workspace, cx),
        [
            before[0],
            [top_left, top_right, bottom_left, Some(danger)],
            before[2]
        ]
    );
    // 機微でない言語に戻せば消える
    choose(&workspace, cx, &Language::default());
    assert_eq!(corner_marks(&workspace, cx), before);
    // 保存していない変更のあるタブ（右上に warning の印）でも、右上はそのまま、右下に付く
    act(cx, SelectTab1);
    input(cx, "x");
    let unsaved = corner_marks(&workspace, cx);
    assert_eq!(unsaved[0], [None, Some(warning), None, None]);
    choose(&workspace, cx, &sample_secret());
    assert_eq!(
        corner_marks(&workspace, cx),
        [
            [None, Some(warning), None, Some(danger)],
            unsaved[1],
            unsaved[2]
        ]
    );
    choose(&workspace, cx, &Language::default());
    assert_eq!(corner_marks(&workspace, cx), unsaved);
}

/// 読めずにまだ作っていないまま残った機微なタブは、セッションに書き続ける（失うものがない）ので、終了で尋ねない。
/// 読めて開いた機微なタブに保存していない変更があれば、そのタブだけを尋ねる
#[gpui_kit::test]
fn quitting_does_not_ask_about_a_sensitive_tab_kept_unread(cx: &mut TestAppContext) {
    let saved = "/data/session/o/2-1.txt";
    let host = Arc::new(
        MemoryHost::default()
            .with_session_text(saved, b"secret")
            .with_file("/w/data.txt", "one\n"),
    );
    let restored = unreadable_sensitive_session(&host, saved);
    let (workspace, cx) = open_with(cx, &host, Some(restored), without_vim());
    assert!(is_deferred(&workspace, cx, 2));
    act(cx, Quit);
    assert!(!cx.has_pending_prompt());
    assert_eq!(cx.windows().len(), 1);
    open_path(&workspace, cx, "/w/data.txt");
    choose(&workspace, cx, &sample_secret());
    input(cx, "y");
    act(cx, Quit);
    assert_eq!(
        cx.pending_prompt(),
        Some(("Close \"data.txt\"?".to_string(), QUIT_DETAIL.to_string()))
    );
    cx.simulate_prompt_answer("Cancel");
    cx.run_until_parked();
    assert!(is_deferred(&workspace, cx, 2));
}

/// 選んでいるタブが機微か
fn selected_is_sensitive(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> bool {
    workspace.read_with(cx, |workspace, cx| {
        workspace
            .selected_document()
            .is_some_and(|view| view.read(cx).is_sensitive())
    })
}

/// 機微なファイルを指すシンボリックリンク（字面は機微でない名前）へ保存すると、書く前にログを切り替え、タブを機微に
/// する（保存の行にも名前を出さず、セッションにも最近使ったファイルにも残さない）。リンクは `MemoryHost` が持ち、
/// 書く仕事が解いて表に入れる。定義の拡張子は、ほかのテストに当たらないもの
#[gpui_kit::test]
fn saving_to_a_link_to_a_sensitive_file_makes_the_tab_sensitive(cx: &mut TestAppContext) {
    crate::languages::keep_for_tests(definition("Sample Link Save", "zzlinksave", true));
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.md", "# a\n")
            .with_file("/s/ZZSECRETreal.zzlinksave", "x")
            .with_symlink("/s/ZZSECRETlink.txt", "/s/ZZSECRETreal.zzlinksave"),
    );
    let link = PathBuf::from("/s/ZZSECRETlink.txt");
    let (workspace, cx) = open(cx, &host, None);
    open_path(&workspace, cx, "/w/a.md");
    // リンクの先のファイルはあるので、上書きする `:sav!` で保存する
    let lines = capture_log(|| {
        keys(cx, &format!(":sav! {}<enter>", link.display()));
    });
    assert_eq!(super::selected_path(&workspace, cx), Some(link.clone()));
    assert!(selected_is_sensitive(&workspace, cx));
    assert!(logs_switched(&workspace, cx));
    keys(cx, "x");
    wait_for_persist(cx);
    let (ids, paths) = session_tabs(&host);
    assert_eq!(ids, [1]);
    assert!(paths.is_empty(), "{paths:?}");
    assert_eq!(host.recent(), [PathBuf::from("/w/a.md")]);
    assert_not_logged_above_trace(&lines, "ZZSECRET");
}

/// 言語のあるタブ（Markdown）を機微な定義に当たる名前で保存すると、今の言語によらず機微になる（機微が勝つ）:
/// 保存していない変更があってもセッションに書かず、最近使ったファイルにも足さず、ウインドウの題も `zz` だけ
#[gpui_kit::test]
fn saving_a_tab_under_a_sensitive_name_makes_it_sensitive(cx: &mut TestAppContext) {
    crate::languages::keep_for_tests(definition("Sample Secret", "zzsecret", true));
    let host = Arc::new(MemoryHost::default().with_file("/w/a.md", "# a\nZZSECRET\n"));
    let (workspace, cx) = open(cx, &host, None);
    open_path(&workspace, cx, "/w/a.md");
    assert!(!selected_is_sensitive(&workspace, cx));
    keys(cx, ":sav /s/b.zzsecret<enter>");
    assert_eq!(
        super::selected_path(&workspace, cx),
        Some(PathBuf::from("/s/b.zzsecret"))
    );
    assert!(selected_is_sensitive(&workspace, cx));
    assert!(logs_switched(&workspace, cx));
    // 保存していない変更を足しても、本文もパスも書かない
    keys(cx, "x");
    wait_for_persist(cx);
    let (ids, paths) = session_tabs(&host);
    assert_eq!(ids, [1]);
    assert!(paths.is_empty(), "{paths:?}");
    assert_eq!(host.recent(), [PathBuf::from("/w/a.md")]);
    render(cx);
    assert_eq!(cx.window_title().as_deref(), Some("zz"));
}

/// 定義がなくてプレーンテキストで開いたタブも、あとから機微な定義を読めば機微になる（画面を作ったタブも、まだ
/// 作っていないタブも）。最近使ったファイルから消え、開いているタブを書き出しても足し直さない
#[gpui_kit::test]
fn a_tab_opened_before_its_sensitive_definition_becomes_sensitive_on_reload(
    cx: &mut TestAppContext,
) {
    // ほかのテストに響かないよう、このテストだけの名前と拡張子にする
    let (name, extension) = ("Sample Late", "zzlate");
    let host = Arc::new(
        MemoryHost::default()
            .with_config("")
            .with_file("/w/a.txt", "alpha\n")
            .with_file("/w/shown.zzlate", "ZZSECRET\n")
            .with_file("/w/deferred.zzlate", "ZZSECRET\n"),
    );
    let restored = session(
        vec![untitled(1, "memo"), super::file(2, "/w/deferred.zzlate")],
        1,
    );
    let (workspace, cx) = open(cx, &host, Some(restored));
    open_path(&workspace, cx, "/w/a.txt");
    open_path(&workspace, cx, "/w/shown.zzlate");
    assert!(!selected_is_sensitive(&workspace, cx));
    assert!(is_deferred(&workspace, cx, 2));
    wait_for_persist(cx);
    let mut ids = session_tabs(&host).0;
    ids.sort_unstable();
    assert_eq!(ids, [1, 2, 3, 4]);
    assert!(host.recent().contains(&PathBuf::from("/w/shown.zzlate")));
    crate::languages::keep_for_tests(definition(name, extension, true));
    host.write_config("");
    super::reload_settings(cx);
    assert!(selected_is_sensitive(&workspace, cx));
    assert!(!is_deferred(&workspace, cx, 2));
    assert!(logs_switched(&workspace, cx));
    wait_for_persist(cx);
    assert_eq!(session_tabs(&host).0, [1, 3]);
    assert_eq!(host.recent(), [PathBuf::from("/w/a.txt")]);
}

/// 前の起動で定義を読めずにプレーンテキストのまま残ったタブも、パスが機微な定義に当たれば、戻したときに機微な
/// タブとして開き、セッションから外す
#[gpui_kit::test]
fn a_restored_tab_whose_path_is_sensitive_is_opened_and_dropped(cx: &mut TestAppContext) {
    crate::languages::keep_for_tests(definition("Sample Secret", "zzsecret", true));
    let host = Arc::new(MemoryHost::default().with_file("/w/data.zzsecret", "ZZSECRET\n"));
    let restored = session(
        vec![untitled(1, "memo"), super::file(2, "/w/data.zzsecret")],
        1,
    );
    let (workspace, cx) = open(cx, &host, Some(restored));
    assert!(!is_deferred(&workspace, cx, 2));
    assert!(logs_switched(&workspace, cx));
    wait_for_persist(cx);
    assert_eq!(session_tabs(&host).0, [1]);
}

/// 戻した機微なタブが読めず、本文も持たない（保存済みのファイルを指すだけ）なら、残さずに閉じる（失うものが
/// なく、残すとセッションにパスを書き続ける）。本文を持つタブは残す（別のテスト）
#[gpui_kit::test]
fn a_restored_sensitive_tab_without_text_that_cannot_be_read_is_closed(cx: &mut TestAppContext) {
    crate::languages::keep_for_tests(definition("Sample Secret", "zzsecret", true));
    let host = Arc::new(MemoryHost::default());
    let mut gone = super::file(2, "/w/gone.zzsecret");
    gone.snapshot.language = sample_secret();
    let restored = session(vec![untitled(1, "memo"), gone], 1);
    let mut opened = None;
    let lines = capture_log(|| opened = Some(open(cx, &host, Some(restored))));
    let (workspace, cx) = opened.expect("the window is open");
    assert_eq!(tab_ids(&workspace, cx), [1]);
    assert!(
        lines
            .iter()
            .any(|line| line.text == "session.sensitive_tab_closed reason=unreadable"),
        "{lines:#?}"
    );
    assert_eq!(kept_lines(&lines), 0);
    assert!(!logs_switched(&workspace, cx));
    wait_for_persist(cx);
    assert_eq!(session_tabs(&host).0, [1]);
    act(cx, Quit);
    assert!(!cx.has_pending_prompt());
}

/// 起動の引数で開けなかったファイルは、端末に返さず、ウインドウの知らせにパスとわけを出す（機微な定義に当たる
/// パスも。比べられなかった差分の引数も）
#[gpui_kit::test]
fn a_sensitive_file_that_cannot_be_opened_is_reported_only_in_the_window(cx: &mut TestAppContext) {
    crate::languages::keep_for_tests(definition("Sample Secret", "zzsecret", true));
    let host = Arc::new(MemoryHost::default());
    unreadable(&host, &["/w/ZZSECRETgone.zzsecret", "/w/gone.txt"]);
    let (workspace, cx) = open(cx, &host, None);
    open_arguments(&workspace, cx, &["/w/ZZSECRETgone.zzsecret"]);
    let notice = last_notice(&workspace, cx).unwrap_or_default();
    assert!(notice.contains("/w/ZZSECRETgone.zzsecret"), "{notice}");
    open_arguments(&workspace, cx, &["/w/gone.txt"]);
    let notice = last_notice(&workspace, cx).unwrap_or_default();
    assert!(notice.contains("/w/gone.txt"), "{notice}");
    open_arguments(&workspace, cx, &["--diff", "/w/gone.txt", "/w/b.zzsecret"]);
    let notice = last_notice(&workspace, cx).unwrap_or_default();
    assert!(notice.contains("/w/gone.txt"), "{notice}");
}

/// 2 成分の `paths`（今のフォルダの名前 `/*.zzrel`）の機微な定義に当たるファイルを、相対パスの引数で渡して開け
/// なくても、ログにパスを書かない（引数は相対のまま届く。開けなかったことは端末に返さない）
#[gpui_kit::test]
fn a_relative_argument_is_judged_as_an_absolute_path(cx: &mut TestAppContext) {
    let here = std::env::current_dir().expect("the tests run in a folder");
    let folder = here
        .file_name()
        .expect("the folder has a name")
        .to_string_lossy();
    crate::languages::keep_for_tests(
        LanguageDefinition::parse(&format!(
            "name = \"Sample Relative\"\npaths = [\"{folder}/*.zzrel\"]\nsensitive = true\n"
        ))
        .expect("the definition is valid"),
    );
    let host = Arc::new(MemoryHost::default());
    // 開くときは絶対パスにしてから読むので、絶対パスでも置く
    let absolute = std::path::absolute("ZZSECRETgone.zzrel").expect("the folder is known");
    unreadable(&host, &["ZZSECRETgone.zzrel", &absolute.to_string_lossy()]);
    let (workspace, cx) = open(cx, &host, None);
    let lines = capture_log(|| {
        for path in [
            "ZZSECRETgone.zzrel",
            "./ZZSECRETgone.zzrel",
            "sub/../ZZSECRETgone.zzrel",
        ] {
            open_arguments(&workspace, cx, &[path]);
        }
    });
    assert_eq!(
        open_failed(&lines),
        ["file.open_failed name=<sensitive>"; 3]
    );
    assert_not_logged_above_trace(&lines, "ZZSECRET");
}

/// 機微な定義に当たるない名前を渡したら、新しいファイルの機微なタブとして開く。開く途中のログにも名前を出さない
#[gpui_kit::test]
fn a_missing_sensitive_argument_opens_a_sensitive_new_file_without_logging_its_name(
    cx: &mut TestAppContext,
) {
    crate::languages::keep_for_tests(definition("Sample Secret", "zzsecret", true));
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open_with(cx, &host, None, without_vim());
    let lines = capture_log(|| {
        open_arguments(&workspace, cx, &["/w/ZZSECRETnew.zzsecret"]);
    });
    assert!(logs_switched(&workspace, cx));
    assert_not_logged_above_trace(&lines, "ZZSECRET");
}

/// 無いファイルを `名前:行` `名前:行:列` で渡すと、位置を取った名前のファイルもないので、名前そのままで開こうと
/// する。位置を取った名前が機微な定義に当たれば、ログにパスを書かない（起動の引数・`--wait`・動いている zz への
/// 渡しは、どれもここを通る。開けなかったことは端末に返さない）
#[gpui_kit::test]
fn a_missing_argument_with_a_place_is_judged_without_the_place(cx: &mut TestAppContext) {
    crate::languages::keep_for_tests(definition("Sample Secret", "zzsecret", true));
    let host = Arc::new(MemoryHost::default());
    // 開くときは絶対パスにしてから読むので、絶対パスでも置く
    let absolute = std::path::absolute("ZZSECRETgone.zzsecret").expect("the folder is known");
    unreadable(
        &host,
        &[
            "/w/ZZSECRETgone.zzsecret",
            "ZZSECRETgone.zzsecret",
            &absolute.to_string_lossy(),
        ],
    );
    let (workspace, cx) = open(cx, &host, None);
    let lines = capture_log(|| {
        for path in [
            "/w/ZZSECRETgone.zzsecret:120",
            "/w/ZZSECRETgone.zzsecret:3:4",
            "ZZSECRETgone.zzsecret:7",
        ] {
            open_arguments(&workspace, cx, &[path]);
        }
    });
    assert_eq!(
        open_failed(&lines),
        ["file.open_failed name=<sensitive>"; 3]
    );
    assert_not_logged_above_trace(&lines, "ZZSECRET");
}

/// 機微なタブで変更箇所の印を押すと、開いた差分のタブも機微として数える（ウインドウの題は `zz` だけ・ログの
/// 切り替えは、元のタブを閉じても差分のタブがある間は続く）。押した・開いた・戻したの行には名前を書かない。
/// パレットの「この変更を戻す」で戻せる
#[gpui_kit::test]
fn a_change_mark_on_a_sensitive_tab_opens_a_sensitive_diff(cx: &mut TestAppContext) {
    crate::languages::keep_for_tests(definition("Sample Secret", "zzsecret", true));
    let host = Arc::new(MemoryHost::default().with_file("/w/ZZSECRETd.zzsecret", "one\ntwo\n"));
    let (workspace, cx) = open_with(cx, &host, None, with_vim());
    let lines = capture_log(|| {
        open_path(&workspace, cx, "/w/ZZSECRETd.zzsecret");
        keys(cx, "ccZZSECRET changed<esc>");
        cx.executor().advance_clock(COMPUTE_DELAY);
        cx.run_until_parked();
        render(cx);
        let view = workspace.read_with(cx, |workspace, _| workspace.selected_document().cloned());
        let view = view.expect("a document tab is selected");
        let at = view.read_with(cx, |view, cx| view.change_mark_point(0, cx));
        cx.simulate_click(at.expect("the strip is laid out"), Modifiers::none());
        cx.run_until_parked();
        assert_eq!(tab_ids(&workspace, cx), [1, 2, 3]);
        assert!(selected_diff(&workspace, cx).is_some());
        render(cx);
        assert_eq!(cx.window_title().as_deref(), Some("zz"));
        act(cx, SelectTab2);
        act(cx, RevertChange);
        assert_eq!(shown_text(&workspace, cx, 2).as_deref(), Some("one\ntwo\n"));
        keys(cx, ":w<enter>");
        act(cx, CloseTab);
        assert_eq!(tab_ids(&workspace, cx), [1, 3]);
        assert!(logs_switched(&workspace, cx));
        // 差分のタブにも、機微なタブの右下の印（元のタブを閉じたあとも）
        let danger = cx.update(|_, cx| gpui_kit::component::ActiveTheme::theme(cx).danger);
        let bottom_right: Vec<_> = corner_marks(&workspace, cx)
            .iter()
            .map(|marks| marks[3])
            .collect();
        assert_eq!(bottom_right, [None, Some(danger)]);
    });
    let logged: Vec<&str> = lines
        .iter()
        .map(|line| line.text.as_str())
        .filter(|text| {
            [
                "change_marks.pressed",
                "change_marks.reverted",
                "diff.opened",
            ]
            .iter()
            .any(|head| text.starts_with(head))
        })
        .collect();
    assert_eq!(
        logged,
        [
            "change_marks.pressed line=1 with=saved",
            "diff.opened old=saved granularity=characters",
            "change_marks.reverted bytes_out=17 bytes_in=4",
        ]
    );
    assert_not_logged_above_trace(&lines, "ZZSECRET");
}

/// 保存されているファイルを読み終える前に元のタブが機微になった（機微な言語を選んだ）ら、開いた差分のタブも
/// 機微として数える（ウインドウの題は `zz` だけ・隅の印。元のタブを機微でなくしても、ログの切り替えは続く）
#[gpui_kit::test]
fn a_tab_that_becomes_sensitive_while_its_diff_is_read_makes_the_diff_sensitive(
    cx: &mut TestAppContext,
) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", "one\n"));
    let (workspace, cx) = open(cx, &host, None);
    open_path(&workspace, cx, "/w/a.txt");
    cx.update(|window, cx| {
        workspace.update(cx, |workspace, cx| {
            workspace.compare(crate::registry::Compare::Saved, window, cx);
        });
    });
    choose(&workspace, cx, &sample_secret());
    assert_eq!(tab_ids(&workspace, cx), [1, 2, 3]);
    assert!(selected_diff(&workspace, cx).is_some());
    render(cx);
    assert_eq!(cx.window_title().as_deref(), Some("zz"));
    act(cx, SelectTab2);
    choose(
        &workspace,
        cx,
        &language(definition("Sample Open", "zzopen", false)),
    );
    assert!(logs_switched(&workspace, cx));
    let danger = cx.update(|_, cx| gpui_kit::component::ActiveTheme::theme(cx).danger);
    let bottom_right: Vec<_> = corner_marks(&workspace, cx)
        .iter()
        .map(|marks| marks[3])
        .collect();
    assert_eq!(bottom_right, [None, None, Some(danger)]);
}

/// 差分のタブを開き終えたあとで元のタブが機微になれば（機微な言語を選んだ。機微な名前で保存したときも同じ見直しを
/// 通る）、元のタブを閉じても、差分のタブを機微として数える（ウインドウの題は `zz` だけ・ログの切り替え・隅の印）
#[gpui_kit::test]
fn a_tab_that_becomes_sensitive_after_its_diff_opened_makes_the_diff_sensitive(
    cx: &mut TestAppContext,
) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", "one\n"));
    let (workspace, cx) = open(cx, &host, None);
    open_path(&workspace, cx, "/w/a.txt");
    cx.update(|window, cx| {
        workspace.update(cx, |workspace, cx| {
            workspace.compare(crate::registry::Compare::Saved, window, cx);
        });
    });
    cx.run_until_parked();
    assert_eq!(tab_ids(&workspace, cx), [1, 2, 3]);
    assert!(!logs_switched(&workspace, cx));
    act(cx, SelectTab2);
    choose(&workspace, cx, &sample_secret());
    act(cx, CloseTab);
    assert_eq!(tab_ids(&workspace, cx), [1, 3]);
    act(cx, SelectTab2);
    assert!(selected_diff(&workspace, cx).is_some());
    render(cx);
    assert_eq!(cx.window_title().as_deref(), Some("zz"));
    assert!(logs_switched(&workspace, cx));
    let danger = cx.update(|_, cx| gpui_kit::component::ActiveTheme::theme(cx).danger);
    let bottom_right: Vec<_> = corner_marks(&workspace, cx)
        .iter()
        .map(|marks| marks[3])
        .collect();
    assert_eq!(bottom_right, [None, Some(danger)]);
}

/// 選んでいる文書のタブが出している知らせ
fn document_notice(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Option<String> {
    workspace.read_with(cx, |workspace, cx| {
        workspace
            .selected_document()
            .and_then(|view| view.read(cx).notice_text().map(str::to_string))
    })
}

/// 戻したタブ（保存していない本文つき）の 1 行目が、前のセッションのあとで足した機微な定義（`first_line`）に
/// 当たれば、機微なタブになり、言語を選び直しても替えない（パスだけで引き直すと当たらない）。セッションにも残さない
#[gpui_kit::test]
fn a_restored_tab_whose_first_line_matches_a_sensitive_definition_is_sensitive(
    cx: &mut TestAppContext,
) {
    crate::languages::keep_for_tests(
        LanguageDefinition::parse(
            "name = \"Sample Secret Head\"\nfirst_line = '^ZZHEAD'\nsensitive = true\n",
        )
        .expect("the definition is valid"),
    );
    let host = Arc::new(MemoryHost::default().with_file("/s/notes.txt", "ZZHEAD saved\n"));
    let mut notes = file(2, "/s/notes.txt");
    notes.text = Some("ZZHEAD unsaved\n".into());
    let (workspace, cx) = open(
        cx,
        &host,
        Some(session(vec![untitled(1, "memo"), notes], 1)),
    );
    act(cx, SelectTab2);
    assert!(selected_is_sensitive(&workspace, cx));
    choose(
        &workspace,
        cx,
        &language(definition("Sample Open", "zzopen", false)),
    );
    assert!(selected_is_sensitive(&workspace, cx));
    assert_eq!(
        document_notice(&workspace, cx).as_deref(),
        Some("Cannot change the language: the file matches a sensitive definition")
    );
    wait_for_persist(cx);
    assert_eq!(session_tabs(&host).0, [1]);
}

/// 開いているファイルの 1 行目が、あとから足した機微な定義（`first_line`）に当たれば、設定を読み直したときに
/// 機微なタブになる（パスだけで引き直すと当たらない）。定義の名前と 1 行目は、ほかのテストに当たらないもの
#[gpui_kit::test]
fn an_open_tab_whose_first_line_matches_a_definition_added_later_becomes_sensitive(
    cx: &mut TestAppContext,
) {
    let host = Arc::new(MemoryHost::default().with_file("/w/late.txt", "ZZLATEHEAD x\n"));
    let (workspace, cx) = open(cx, &host, None);
    open_path(&workspace, cx, "/w/late.txt");
    assert!(!selected_is_sensitive(&workspace, cx));
    crate::languages::keep_for_tests(
        LanguageDefinition::parse(
            "name = \"Sample Late Head\"\nfirst_line = '^ZZLATEHEAD'\nsensitive = true\n",
        )
        .expect("the definition is valid"),
    );
    host.write_config("");
    super::reload_settings(cx);
    assert!(selected_is_sensitive(&workspace, cx));
    assert!(logs_switched(&workspace, cx));
}

/// ファイルが機微な定義に当たるタブは、言語のメニューで機微でない言語を選んでも替えず、替えられないと知らせる
/// （セッションにも最近使ったファイルにも出ないまま）。戻したタブ（前のセッションのあとで定義に `sensitive` を
/// 足した）も、開いたタブも同じ。手で機微な言語を選んだだけのタブは、選び直せば守りが外れる
#[gpui_kit::test]
fn a_tab_whose_file_matches_a_sensitive_definition_keeps_its_language(cx: &mut TestAppContext) {
    crate::languages::keep_for_tests(definition("Sample Secret", "zzsecret", true));
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", "alpha\n")
            .with_file("/s/ZZSECRETopened.zzsecret", "ZZSECRET opened\n")
            .with_file("/s/ZZSECRETrestored.zzsecret", "ZZSECRET restored\n"),
    );
    let restored = session(
        vec![untitled(1, "memo"), file(2, "/s/ZZSECRETrestored.zzsecret")],
        1,
    );
    let (workspace, cx) = open(cx, &host, Some(restored));
    let ordinary = language(definition("Sample Open", "zzopen", false));
    let kept = "Cannot change the language: the file matches a sensitive definition";
    act(cx, SelectTab2);
    assert!(selected_is_sensitive(&workspace, cx));
    choose(&workspace, cx, &ordinary);
    assert!(selected_is_sensitive(&workspace, cx));
    assert_eq!(document_notice(&workspace, cx).as_deref(), Some(kept));
    open_path(&workspace, cx, "/s/ZZSECRETopened.zzsecret");
    choose(&workspace, cx, &ordinary);
    assert!(selected_is_sensitive(&workspace, cx));
    assert_eq!(document_notice(&workspace, cx).as_deref(), Some(kept));
    wait_for_persist(cx);
    assert_eq!(session_tabs(&host).0, [1]);
    assert!(host.recent().is_empty(), "{:?}", host.recent());
    // 手で機微な言語を選んだだけのタブ
    open_path(&workspace, cx, "/w/a.txt");
    choose(&workspace, cx, &sample_secret());
    assert!(selected_is_sensitive(&workspace, cx));
    choose(&workspace, cx, &ordinary);
    assert!(!selected_is_sensitive(&workspace, cx));
    assert_eq!(tab_ids(&workspace, cx), [1, 2, 3, 4]);
}
