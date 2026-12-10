//! 機微なタブから写したクリップボードを、あとで消す（Core の `app::clipboard_expiry` をウインドウにつないだ所）。
//!
//! 状態機械の決まり（どの順で起きても）は Core のテストにある。ここでは、写す口（Vim のヤンク・パスを写す・
//! エディタコンポーネントと入力欄のコピーとカット・差分のタブ）から期限が付き、時計を進めると消えて知らせ、
//! ほかのアプリが写したものとふつうのタブは触らず、Wayland のように前にないと待ち、終了で消すことを確かめる。
//! 60 秒は GPUI の時計を進めて待たない。クリップボードは試験用の土台のもの（本物には触らない）。
//!
//! 機微な言語は、`sensitive_tests` と同じく、テストの中で作った作り話の定義を言語のメニューと同じ道で当てる。

use std::sync::Arc;
use std::time::Duration;

use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::app::clipboard_expiry::{EXPIRY, SETTLE};
use zz_core::app::document::{DocumentEvent, LanguageChoice};
use zz_core::syntax::{Language, LanguageDefinition, Languages};

use super::{
    act, last_notice, notices_shown, open_in_root, open_path, open_with, selected_diff, with_vim,
    without_vim,
};
use crate::actions::{CompareWithClipboard, CopyPath, ToggleCommandPalette};
use crate::host::memory::MemoryHost;
use crate::test_support::{
    LogLine, capture_log, clipboard, clipboard_key, input, press, primary, set_clipboard,
};
use crate::workspace::Workspace;

/// 機微なファイルの中身（ログに出ないことの目印）
const SECRET: &str = "ZZCLIPSECRET";

/// ほかのアプリが写したもの。写した中身（`SECRET` の行）と同じ長さにする（長さでなく中身で見分けていること）
const OTHER: &str = "another app!\n";

/// 消したときの知らせ（テストは英語で動く）
const CLEARED: &str = "Clipboard cleared";

/// 機微なファイル `/w/secret.txt` と、ふつうのファイル `/w/plain.txt`
fn files() -> MemoryHost {
    MemoryHost::default()
        .with_file("/w/secret.txt", &format!("{SECRET}\n"))
        .with_file("/w/plain.txt", "plain\n")
}

/// テストの中だけの機微な言語（プロセスの一覧には足さない）
fn sample_secret() -> Language {
    let definition = LanguageDefinition::parse(
        "name = \"Sample Secret\"\nextensions = [\"zzsecret\"]\nsensitive = true\n",
    )
    .expect("the definition is valid");
    let mut languages = Languages::builtin();
    languages.add(definition);
    languages
        .by_name("Sample Secret")
        .expect("the language was added")
}

/// 選んでいるタブを機微な言語にする（言語のメニューで選ぶのと同じ）
fn make_sensitive(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) {
    let choice = LanguageChoice::of(&sample_secret(), false);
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

/// Vim を使うウインドウで、機微なタブ（`/w/secret.txt`）を開いて選ぶ
fn open_secret<'a>(
    cx: &'a mut TestAppContext,
    host: &Arc<MemoryHost>,
) -> (Entity<Workspace>, &'a mut VisualTestContext) {
    let (workspace, cx) = open_with(cx, host, None, with_vim());
    open_path(&workspace, cx, "/w/secret.txt");
    make_sensitive(&workspace, cx);
    (workspace, cx)
}

/// GPUI の時計を進める
fn advance(cx: &mut VisualTestContext, by: Duration) {
    cx.executor().advance_clock(by);
    cx.run_until_parked();
}

/// ログの `clipboard.` の行
fn clipboard_lines(lines: &[LogLine]) -> Vec<String> {
    lines
        .iter()
        .filter(|line| line.text.starts_with("clipboard."))
        .map(|line| line.text.clone())
        .collect()
}

/// `debug` までの行に、写した中身が出ていない（`trace` の行は利用者の文字を書いてよい決まり）
fn assert_no_secret(lines: &[LogLine]) {
    for line in lines.iter().filter(|line| line.level <= log::Level::Debug) {
        assert!(!line.text.contains(SECRET), "{}", line.text);
    }
}

fn was_notified(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> bool {
    notices_shown(workspace, cx)
        .iter()
        .any(|shown| shown == CLEARED)
}

const MILLI: Duration = Duration::from_millis(1);

/// 期限の少し前（写してから）
const JUST_BEFORE: Duration = EXPIRY.saturating_sub(MILLI);

/// 機微なタブでヤンクすると、写してから 60 秒で空にして知らせる。それまでは触らない。ログには、わけと秒だけ
#[gpui_kit::test]
fn a_yank_in_a_sensitive_tab_is_cleared_after_a_minute(cx: &mut TestAppContext) {
    let host = Arc::new(files());
    let (workspace, cx) = open_secret(cx, &host);
    let lines = capture_log(|| {
        input(cx, "yy");
        assert_eq!(clipboard(cx), Some(format!("{SECRET}\n")));
        advance(cx, JUST_BEFORE);
        assert_eq!(clipboard(cx), Some(format!("{SECRET}\n")));
        assert_eq!(host.clipboard_clears(), 0);
        assert!(!was_notified(&workspace, cx));
        advance(cx, MILLI);
    });
    assert_eq!(clipboard(cx), None);
    assert_eq!(host.clipboard_clears(), 1);
    assert_eq!(last_notice(&workspace, cx).as_deref(), Some(CLEARED));
    assert_eq!(
        clipboard_lines(&lines),
        [
            "clipboard.expiry_set after_ms=60000",
            "clipboard.expiry_cleared reason=expired elapsed_s=60",
        ]
    );
    assert_no_secret(&lines);
}

/// ふつうのタブで写したものは見ない（期限を付けない・ログにも書かない）
#[gpui_kit::test]
fn a_yank_in_an_ordinary_tab_is_left_alone(cx: &mut TestAppContext) {
    let host = Arc::new(files());
    let (workspace, cx) = open_secret(cx, &host);
    open_path(&workspace, cx, "/w/plain.txt");
    let lines = capture_log(|| {
        input(cx, "yy");
        advance(cx, EXPIRY * 2);
    });
    assert_eq!(clipboard(cx).as_deref(), Some("plain\n"));
    assert_eq!(host.clipboard_clears(), 0);
    assert!(!was_notified(&workspace, cx));
    assert_eq!(clipboard_lines(&lines), Vec::<String>::new());
}

/// 期限までにほかのアプリが写したものは消さない（テキストでないものも同じ道。Core のテストが確かめる）
#[gpui_kit::test]
fn something_copied_by_another_app_is_left_alone(cx: &mut TestAppContext) {
    let host = Arc::new(files());
    let (workspace, cx) = open_secret(cx, &host);
    let lines = capture_log(|| {
        input(cx, "yy");
        assert_eq!(clipboard(cx).map(|text| text.len()), Some(OTHER.len()));
        advance(cx, SETTLE);
        set_clipboard(cx, OTHER);
        advance(cx, EXPIRY);
    });
    assert_eq!(clipboard(cx).as_deref(), Some(OTHER));
    assert_eq!(host.clipboard_clears(), 0);
    assert!(!was_notified(&workspace, cx));
    assert_eq!(
        clipboard_lines(&lines),
        [
            "clipboard.expiry_set after_ms=60000",
            "clipboard.expiry_dropped reason=replaced elapsed_s=60",
        ]
    );
}

/// 続けて写すと、最後に写した時から 60 秒を数え直す
#[gpui_kit::test]
fn copying_again_counts_the_minute_from_the_last_copy(cx: &mut TestAppContext) {
    let host = Arc::new(files());
    let (_workspace, cx) = open_secret(cx, &host);
    let lines = capture_log(|| {
        input(cx, "yy");
        advance(cx, Duration::from_secs(40));
        input(cx, "yy");
        advance(cx, JUST_BEFORE);
        assert_eq!(host.clipboard_clears(), 0);
        advance(cx, MILLI);
    });
    assert_eq!(host.clipboard_clears(), 1);
    assert_eq!(
        clipboard_lines(&lines),
        [
            "clipboard.expiry_set after_ms=60000",
            "clipboard.expiry_set after_ms=60000",
            "clipboard.expiry_cleared reason=expired elapsed_s=60",
        ]
    );
}

/// Wayland のようにウインドウが前にないと書けないときは、期限が来ても待ち、前に来て少したってから消す
#[gpui_kit::test]
fn an_unreachable_clipboard_is_cleared_after_the_window_comes_back(cx: &mut TestAppContext) {
    let host = Arc::new(files().like_wayland());
    let (workspace, cx) = open_secret(cx, &host);
    let lines = capture_log(|| {
        input(cx, "yy");
        cx.deactivate_window();
        advance(cx, EXPIRY * 2);
        assert_eq!(clipboard(cx), Some(format!("{SECRET}\n")));
        assert_eq!(host.clipboard_clears(), 0);
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        // 前に来た直後は古い中身が読めることがあるので、少し待ってから読み直す
        assert_eq!(host.clipboard_clears(), 0);
        advance(cx, SETTLE);
    });
    assert_eq!(clipboard(cx), None);
    assert_eq!(host.clipboard_clears(), 1);
    assert_eq!(last_notice(&workspace, cx).as_deref(), Some(CLEARED));
    assert_eq!(
        clipboard_lines(&lines),
        [
            "clipboard.expiry_set after_ms=60000",
            "clipboard.expiry_waiting reason=out_of_reach elapsed_s=60",
            "clipboard.expiry_cleared reason=expired elapsed_s=120",
        ]
    );
}

/// 機微なタブでヤンクして `wait` だけたってから終了し、クリップボードを空にした回数を返す
fn clears_after_quitting(cx: &mut TestAppContext, wait: Duration) -> usize {
    let host = Arc::new(files());
    let (workspace, cx) = open_secret(cx, &host);
    input(cx, "yy");
    advance(cx, wait);
    // この `cx`（ウインドウの文脈）は終了の処理の中で解放されるので、複製から呼ぶ（このあと `cx` は使わない）
    cx.cx.clone().quit();
    drop(workspace);
    host.clipboard_clears()
}

/// 終了するときは、期限の前でも、zz が写した中身なら消す（知らせはしない）
#[gpui_kit::test]
fn quitting_clears_what_zz_copied(cx: &mut TestAppContext) {
    assert_eq!(clears_after_quitting(cx, Duration::from_secs(1)), 1);
}

/// 印を取る前（写した直後）に終了しても消す（zz が今書いたばかり）
#[gpui_kit::test]
fn quitting_right_after_copying_clears_it(cx: &mut TestAppContext) {
    assert_eq!(clears_after_quitting(cx, Duration::ZERO), 1);
}

/// 終了するときも、ほかのアプリが写したものは消さない
#[gpui_kit::test]
fn quitting_leaves_what_another_app_copied(cx: &mut TestAppContext) {
    let host = Arc::new(files());
    let (workspace, cx) = open_secret(cx, &host);
    input(cx, "yy");
    advance(cx, SETTLE);
    set_clipboard(cx, OTHER);
    cx.cx.clone().quit();
    assert_eq!(host.clipboard_clears(), 0);
    drop(workspace);
}

/// ウインドウを閉じたとき（`Workspace` が消えるとき）も、zz が写した中身なら消す
#[gpui_kit::test]
fn closing_the_window_clears_what_zz_copied(cx: &mut TestAppContext) {
    let host = Arc::new(files());
    let (workspace, cx) = open_secret(cx, &host);
    input(cx, "yy");
    advance(cx, SETTLE);
    drop(workspace);
    cx.update(|window, _| window.remove_window());
    cx.run_until_parked();
    assert_eq!(host.clipboard_clears(), 1);
}

/// 期限を付けたものがなければ、閉じるときにクリップボードを読まない（Linux で読むのは、ほかのアプリとの
/// やり取りになる）
#[gpui_kit::test]
fn closing_without_a_sensitive_copy_does_not_read_the_clipboard(cx: &mut TestAppContext) {
    let host = Arc::new(files());
    let (workspace, cx) = open_secret(cx, &host);
    open_path(&workspace, cx, "/w/plain.txt");
    input(cx, "yy");
    advance(cx, EXPIRY);
    let reads = host.clipboard_reads();
    drop(workspace);
    cx.update(|window, _| window.remove_window());
    cx.run_until_parked();
    assert_eq!(host.clipboard_reads(), reads);
}

/// 機微なタブのパスを写したときも、期限を付ける
#[gpui_kit::test]
fn copying_the_path_of_a_sensitive_tab_expires(cx: &mut TestAppContext) {
    let host = Arc::new(files());
    let (_workspace, cx) = open_secret(cx, &host);
    act(cx, CopyPath);
    assert_eq!(clipboard(cx).as_deref(), Some("/w/secret.txt"));
    advance(cx, EXPIRY);
    assert_eq!(clipboard(cx), None);
    assert_eq!(host.clipboard_clears(), 1);
}

/// Vim を使わない機微なタブで、全部を選んでコピーかカットのキー（`clipboard_key` の `c`・`x`）を押し、期限まで
/// 待つ。本物のアプリと同じく `Root` で包んだウインドウで。空にした回数を返す
fn clears_after_editor_key(cx: &mut TestAppContext, key: &str) -> usize {
    let host = Arc::new(files());
    let (workspace, cx) = open_in_root(cx, &host, without_vim());
    open_path(&workspace, cx, "/w/secret.txt");
    make_sensitive(&workspace, cx);
    press(cx, &primary("a"));
    press(cx, &clipboard_key(key));
    assert_eq!(clipboard(cx), Some(format!("{SECRET}\n")), "{key}");
    advance(cx, EXPIRY);
    assert_eq!(clipboard(cx), None, "{key}");
    host.clipboard_clears()
}

/// Vim を使わないタブでも、コピーのキー（エディタコンポーネントが書く）で期限を付ける
#[gpui_kit::test]
fn the_copy_key_of_the_editor_expires(cx: &mut TestAppContext) {
    assert_eq!(clears_after_editor_key(cx, "c"), 1);
}

/// カットのキーでも期限を付ける
#[gpui_kit::test]
fn the_cut_key_of_the_editor_expires(cx: &mut TestAppContext) {
    assert_eq!(clears_after_editor_key(cx, "x"), 1);
}

/// パレットの入力欄でのコピーも根で見る（選んでいるタブが機微なら期限を付ける）
#[gpui_kit::test]
fn copying_in_the_palette_of_a_sensitive_tab_expires(cx: &mut TestAppContext) {
    let host = Arc::new(files());
    let (workspace, cx) = open_in_root(cx, &host, with_vim());
    open_path(&workspace, cx, "/w/secret.txt");
    make_sensitive(&workspace, cx);
    act(cx, ToggleCommandPalette);
    input(cx, "typed");
    press(cx, &primary("a"));
    press(cx, &clipboard_key("c"));
    assert_eq!(clipboard(cx).as_deref(), Some("typed"));
    advance(cx, EXPIRY);
    assert_eq!(clipboard(cx), None);
    assert_eq!(host.clipboard_clears(), 1);
}

/// 機微なタブを比べた差分のタブで、一覧からヤンクしたときも期限を付ける
#[gpui_kit::test]
fn a_yank_in_a_sensitive_diff_tab_expires(cx: &mut TestAppContext) {
    let host = Arc::new(files());
    let (workspace, cx) = open_secret(cx, &host);
    // 一覧のどの行とも違う中身（ヤンクで書き替わったことが分かる）
    set_clipboard(cx, "other");
    act(cx, CompareWithClipboard);
    assert!(selected_diff(&workspace, cx).is_some());
    input(cx, "yy");
    assert_ne!(
        clipboard(cx).as_deref(),
        Some("other"),
        "the listing was yanked"
    );
    advance(cx, EXPIRY);
    assert_eq!(clipboard(cx), None);
    assert_eq!(host.clipboard_clears(), 1);
}
