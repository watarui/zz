//! テキストのタブの画面を出さないテスト: 設定での切り替え・セッション・閉じる前の確かめと、キーと Vim

use std::fmt::Write as _;
use std::path::Path;
use std::sync::Arc;

use gpui_kit::{Entity, EntityInputHandler as _, TestAppContext, VisualTestContext};
use zz_core::app::document::{
    Access, Document, DocumentEvent, DocumentNotice, KnownDisk, Location,
};
use zz_core::app::screen::SCROLL_MARGIN;
use zz_core::app::tabs::{Pin, Tab, TabId};
use zz_core::config::{AppConfig, KeyStyle};
use zz_core::layout::view::CursorShape;
use zz_core::vim::ModeKind;

use super::TextTab;
use super::testing::{open_window, selected_tab, summary, text_pane_config};
use crate::actions::CloseTab;
use crate::host::memory::MemoryHost;
use crate::host::{Session, SessionTab};
use crate::test_support::{
    act, clipboard, clipboard_key, document_view_config, keys, press, primary, set_clipboard,
};
use crate::workspace::Workspace;

/// 中身 `text` の無題のタブ 1 つのセッション
fn untitled_session(text: &str) -> Session {
    Session {
        tabs: vec![SessionTab {
            tab: Tab {
                id: TabId::new(1),
                pin: Pin::Unpinned,
            },
            snapshot: Document::untitled().snapshot(),
            text: Some(text.into()),
            cursor: 0,
            top_line: 0,
        }],
        selected: Some(TabId::new(1)),
        save_temporaries: Vec::new(),
    }
}

/// テキストのタブで、中身 `text` の無題のタブを開く
fn open_text<'a>(
    cx: &'a mut TestAppContext,
    text: &str,
) -> (
    Entity<Workspace>,
    Entity<TextTab>,
    &'a mut VisualTestContext,
) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open_window(cx, &host, Some(untitled_session(text)), text_pane_config());
    let tab = selected_tab(&workspace, cx);
    (workspace, tab, cx)
}

fn open_path(workspace: &Entity<Workspace>, cx: &mut VisualTestContext, path: &str) {
    cx.update(|window, cx| {
        workspace.update(cx, |workspace, cx| {
            workspace.open_path(Path::new(path), window, cx);
        });
    });
    cx.run_until_parked();
}

fn text(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> String {
    cx.update(|_, cx| tab.read(cx).text())
}

fn mode(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> ModeKind {
    cx.update(|_, cx| tab.read(cx).mode())
}

fn cursor(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> usize {
    cx.update(|_, cx| tab.read(cx).text_cursor())
}

fn message(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> Option<String> {
    cx.update(|_, cx| tab.read(cx).message())
}

fn shown_text(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> Vec<String> {
    cx.update(|_, cx| tab.read(cx).pane().read(cx).shown_text())
}

// ---- 切り替え ----

/// 設定を書かなければ、ファイルはテキストのタブで開く
#[gpui_kit::test]
fn files_open_in_a_text_tab_by_default(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", "one\ntwo\n"));
    let (workspace, cx) = open_window(cx, &host, None, AppConfig::default());
    open_path(&workspace, cx, "/w/a.txt");
    let (document, text_tab) = cx.update(|_, cx| {
        let workspace = workspace.read(cx);
        (
            workspace.selected_document().is_some(),
            workspace.selected_text_tab().is_some(),
        )
    });
    assert!(text_tab && !document);
}

/// 設定 `text_pane = false` を書けば、ファイルは文書の画面で開く
#[gpui_kit::test]
fn turning_the_setting_off_opens_files_in_the_document_view(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", "one\ntwo\n"));
    let (workspace, cx) = open_window(cx, &host, None, document_view_config());
    open_path(&workspace, cx, "/w/a.txt");
    let (document, text_tab) = cx.update(|_, cx| {
        let workspace = workspace.read(cx);
        (
            workspace.selected_document().is_some(),
            workspace.selected_text_tab().is_some(),
        )
    });
    assert!(document && !text_tab);
}

/// 設定を入れると、読み終えたファイルをテキストのタブで開き、本文の画面が行を描く
#[gpui_kit::test]
fn the_setting_opens_files_in_a_text_tab(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", "one\ntwo\n"));
    let (workspace, cx) = open_window(cx, &host, None, text_pane_config());
    open_path(&workspace, cx, "/w/a.txt");
    let tab = selected_tab(&workspace, cx);
    assert_eq!(text(&tab, cx), "one\ntwo\n");
    assert_eq!(shown_text(&tab, cx)[..2], ["one", "two"]);
    let path = cx.update(|_, cx| tab.read(cx).path().map(Path::to_path_buf));
    assert_eq!(path.as_deref(), Some(Path::new("/w/a.txt")));
    let title = cx.update(|_, cx| tab.read(cx).title());
    assert_eq!(title, "a.txt");
}

/// 設定を入れると、表で開く CSV もテキストのタブで開き、表で見せる
#[gpui_kit::test]
fn a_table_opens_in_a_text_tab_with_the_setting(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.csv", "a,b\n1,2\n"));
    let (workspace, cx) = open_window(cx, &host, None, text_pane_config());
    open_path(&workspace, cx, "/w/a.csv");
    let tab = selected_tab(&workspace, cx);
    assert!(tab.read_with(cx, |tab, _| tab.shows_table()));
}

/// 読み取り専用で残したタブも、設定を入れればテキストのタブで開く（編集はテキストのタブが止める）
#[gpui_kit::test]
fn a_read_only_tab_opens_in_a_text_tab_with_the_setting(cx: &mut TestAppContext) {
    let (tab, cx) = open_read_only(cx, "memo");
    let read_only = cx.update(|_, cx| tab.read(cx).is_read_only());
    assert!(read_only);
    assert_eq!(text(&tab, cx), "memo");
}

// ---- 大きいテキスト ----

/// 大きいプレーンテキストを開いたときの知らせ（Vim を使うとき。色はもともとないので挙げない）
const LARGE_PLAIN_TEXT: &str =
    "Large text: soft wrap and invisibles are off. To turn on: :set wrap, :set list";

/// 同じ（色のある言語）
const LARGE_TEXT: &str = "Large text: soft wrap, invisibles and syntax highlighting are off. To turn on: :set wrap, :set list, :set syntax";

/// [`zz_core::app::document::LARGE_TEXT_BYTES`] を超える、短い行のテキスト
fn large_text(line: &str) -> String {
    line.repeat(zz_core::app::document::LARGE_TEXT_BYTES / line.len() + 1)
}

/// 大きいファイルを開くと、文書の画面と同じく、切ったものと戻し方を知らせる
#[gpui_kit::test]
fn a_large_file_tells_what_is_turned_off(cx: &mut TestAppContext) {
    let (_, _, tab, cx) = open_file(
        cx,
        "/w/a.txt",
        &large_text("line of text\n"),
        text_pane_config(),
    );
    assert_eq!(message(&tab, cx).as_deref(), Some(LARGE_PLAIN_TEXT));
}

/// 色のある言語の大きいファイルでは、色付けを切ったことも知らせる
#[gpui_kit::test]
fn a_large_code_file_also_tells_that_highlighting_is_off(cx: &mut TestAppContext) {
    let (_, _, tab, cx) = open_file(
        cx,
        "/w/a.rs",
        &large_text("fn main() {}\n"),
        text_pane_config(),
    );
    assert_eq!(message(&tab, cx).as_deref(), Some(LARGE_TEXT));
}

/// セッションから戻した大きい無題のタブも、同じく知らせる
#[gpui_kit::test]
fn a_large_tab_restored_from_the_session_tells_what_is_turned_off(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, &large_text("line of text\n"));
    assert_eq!(message(&tab, cx).as_deref(), Some(LARGE_PLAIN_TEXT));
}

/// 小さいファイルでは知らせない
#[gpui_kit::test]
fn a_small_file_tells_nothing_on_opening(cx: &mut TestAppContext) {
    let (_, _, tab, cx) = open_file(cx, "/w/a.rs", "fn main() {}\n", text_pane_config());
    assert_eq!(message(&tab, cx), None);
}

/// 残した無題のタブはテキストのタブで戻り、本文の画面が描き、本文をセッションに残し直す
#[gpui_kit::test]
fn a_restored_untitled_tab_keeps_its_text_in_the_session(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "abc\ndef");
    assert_eq!(shown_text(&tab, cx)[..2], ["abc", "def"]);
    let (location, kept) = cx.update(|_, cx| {
        let (snapshot, text, _) = tab.read(cx).session_parts().unwrap();
        (snapshot.location, text.map(|text| text.len()))
    });
    assert_eq!(location, Location::Untitled);
    assert_eq!(kept, Some(7));
}

/// 打った本文はセッションに残す（保存していない本文を失わない）
#[gpui_kit::test]
fn unsaved_text_of_a_text_tab_is_kept_in_the_session(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "abc");
    keys(cx, "x");
    assert_eq!(text(&tab, cx), "bc", "{}", summary(&tab, cx));
    let (location, kept, cursor) = cx.update(|_, cx| {
        let (snapshot, text, cursor) = tab.read(cx).session_parts().unwrap();
        (snapshot.location, text.map(|text| text.len()), cursor)
    });
    assert_eq!(location, Location::Untitled);
    assert_eq!(kept, Some(2));
    assert_eq!(cursor, 0);
}

/// 保存していない変更のあるファイルのタブは、印を出し、本文をセッションに残す
#[gpui_kit::test]
fn an_edited_file_tab_has_unsaved_changes(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", "one\n"));
    let (workspace, cx) = open_window(cx, &host, None, text_pane_config());
    open_path(&workspace, cx, "/w/a.txt");
    let tab = selected_tab(&workspace, cx);
    let unsaved =
        |cx: &mut VisualTestContext| cx.update(|_, cx| tab.read(cx).has_unsaved_changes());
    assert!(!unsaved(cx));
    keys(cx, "x");
    assert!(unsaved(cx), "{}", summary(&tab, cx));
    let kept = cx.update(|_, cx| tab.read(cx).session_parts().unwrap().1.is_some());
    assert!(kept);
    // 元に戻すと、保存した版に戻る
    keys(cx, "u");
    assert!(!unsaved(cx), "{}", summary(&tab, cx));
}

/// 保存済みのファイルのタブは、次に起動したときにファイルを読み、残したカーソルの位置に置く
#[gpui_kit::test]
fn a_restored_file_tab_puts_the_cursor_back(cx: &mut TestAppContext) {
    let text = "one\ntwo\n";
    let path = std::path::PathBuf::from("/w/a.txt");
    let decoded = zz_core::encoding::decode(text.as_bytes()).unwrap();
    let language = crate::languages::detect(&path, text);
    let document = Document::from_file(path, &decoded, language, KnownDisk::Unknown);
    let session = Session {
        tabs: vec![SessionTab {
            tab: Tab {
                id: TabId::new(1),
                pin: Pin::Unpinned,
            },
            snapshot: document.snapshot(),
            text: None,
            cursor: 5,
            top_line: 0,
        }],
        selected: Some(TabId::new(1)),
        save_temporaries: Vec::new(),
    };
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", text));
    let (workspace, cx) = open_window(cx, &host, Some(session), text_pane_config());
    let tab = selected_tab(&workspace, cx);
    assert_eq!(cursor(&tab, cx), 5, "{}", summary(&tab, cx));
    let kept = cx.update(|_, cx| tab.read(cx).session_parts().unwrap());
    assert!(kept.1.is_none(), "a saved file keeps no text");
    assert_eq!(kept.2, 5);
}

/// 0 から 299 までの番号を 1 行ずつ並べたファイル `/w/a.txt` を、カーソルを行 `cursor_line`、いちばん上を行
/// `top_line` にして残したセッション
fn numbered_file_session(cursor_line: usize, top_line: usize) -> (Session, Arc<MemoryHost>) {
    let text = (0..300).fold(String::new(), |mut text, line| {
        let _ = writeln!(text, "{line}");
        text
    });
    let path = std::path::PathBuf::from("/w/a.txt");
    let decoded = zz_core::encoding::decode(text.as_bytes()).unwrap();
    let language = crate::languages::detect(&path, &text);
    let document = Document::from_file(path, &decoded, language, KnownDisk::Unknown);
    let cursor = text
        .find(&format!("\n{cursor_line}\n"))
        .map_or(0, |at| at + 1);
    let session = Session {
        tabs: vec![SessionTab {
            tab: Tab {
                id: TabId::new(1),
                pin: Pin::Unpinned,
            },
            snapshot: document.snapshot(),
            text: None,
            cursor,
            top_line,
        }],
        selected: Some(TabId::new(1)),
        save_temporaries: Vec::new(),
    };
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", &text));
    (session, host)
}

/// 戻したテキストのタブは、残したスクロール位置（いちばん上の行）から描く。カーソルが見えていれば動かさない
#[gpui_kit::test]
fn a_restored_file_tab_puts_the_top_line_back(cx: &mut TestAppContext) {
    let (session, host) = numbered_file_session(105, 100);
    let (workspace, cx) = open_window(cx, &host, Some(session), text_pane_config());
    let tab = selected_tab(&workspace, cx);
    let shown = shown_text(&tab, cx);
    assert_eq!(shown.first().map(String::as_str), Some("100"), "{shown:?}");
    assert_eq!(
        cursor(&tab, cx),
        "0\n".len() * 10 + "00\n".len() * 90 + "000\n".len() * 5
    );
}

/// 残したいちばん上の行からではカーソルが見えなければ、カーソルが見えるようにスクロールする
#[gpui_kit::test]
fn a_restored_file_tab_shows_the_cursor_hidden_from_the_kept_top_line(cx: &mut TestAppContext) {
    let (session, host) = numbered_file_session(0, 100);
    let (workspace, cx) = open_window(cx, &host, Some(session), text_pane_config());
    let tab = selected_tab(&workspace, cx);
    let shown = shown_text(&tab, cx);
    assert_eq!(shown.first().map(String::as_str), Some("0"), "{shown:?}");
}

/// 残したいちばん上の行がテキストより後ろなら（ファイルが短くなった）、最後の行で止める
#[gpui_kit::test]
fn a_kept_top_line_past_the_end_stops_at_the_last_line(cx: &mut TestAppContext) {
    let (session, host) = numbered_file_session(299, 1000);
    let (workspace, cx) = open_window(cx, &host, Some(session), text_pane_config());
    let tab = selected_tab(&workspace, cx);
    let shown = shown_text(&tab, cx);
    assert!(shown.iter().any(|line| line == "299"), "{shown:?}");
    assert!(shown.len() > 1, "{shown:?}");
}

// ---- 位置を指定して開く ----

/// 起動の引数（コマンドラインに書いたまま）を開く
fn open_arguments(workspace: &Entity<Workspace>, cx: &mut VisualTestContext, arguments: &[&str]) {
    let arguments: Vec<_> = arguments.iter().map(std::ffi::OsString::from).collect();
    let parsed = zz_core::cli::parse(&arguments).expect("the arguments are valid");
    let zz_core::cli::Invocation::Run(zz_core::cli::Run { requests, .. }) = parsed else {
        unreachable!("the arguments open a window: {arguments:?}");
    };
    cx.update(|window, cx| {
        workspace.update(cx, |workspace, cx| {
            workspace.open_arguments(&requests, window, cx);
        });
    });
    cx.run_until_parked();
}

/// 0 から 299 までの番号を 1 行ずつ並べたファイル `/w/a.txt` のある外界
fn numbered_file() -> Arc<MemoryHost> {
    let text = (0..300).fold(String::new(), |mut text, line| {
        let _ = writeln!(text, "{line}");
        text
    });
    Arc::new(MemoryHost::default().with_file("/w/a.txt", &text))
}

/// `/w/a.txt:251:2`（行 `250` の 2 文字目）の位置
const LINE_251_COLUMN_2: usize = "0\n".len() * 10 + "00\n".len() * 90 + "000\n".len() * 150 + 1;

/// 開いているテキストのタブのファイルを `ファイル:行:列` で開くと、そのタブのカーソルがその位置へ動き、見える
#[gpui_kit::test]
fn a_position_moves_the_cursor_of_an_open_text_tab(cx: &mut TestAppContext) {
    let host = numbered_file();
    let (workspace, cx) = open_window(cx, &host, None, text_pane_config());
    open_path(&workspace, cx, "/w/a.txt");
    let tab = selected_tab(&workspace, cx);
    assert_eq!(cursor(&tab, cx), 0);
    open_arguments(&workspace, cx, &["/w/a.txt:251:2"]);
    assert_eq!(selected_tab(&workspace, cx), tab);
    assert_eq!(cursor(&tab, cx), LINE_251_COLUMN_2, "{}", summary(&tab, cx));
    crate::test_support::render(cx);
    let shown = shown_text(&tab, cx);
    assert!(shown.iter().any(|line| line == "250"), "{shown:?}");
}

/// 開いていないファイルを `ファイル:行:列` で開いても、テキストのタブのカーソルがその位置にあり、見える
#[gpui_kit::test]
fn a_position_places_the_cursor_of_a_new_text_tab(cx: &mut TestAppContext) {
    let host = numbered_file();
    let (workspace, cx) = open_window(cx, &host, None, text_pane_config());
    open_arguments(&workspace, cx, &["/w/a.txt:251:2"]);
    let tab = selected_tab(&workspace, cx);
    assert_eq!(cursor(&tab, cx), LINE_251_COLUMN_2, "{}", summary(&tab, cx));
    crate::test_support::render(cx);
    let shown = shown_text(&tab, cx);
    assert!(shown.iter().any(|line| line == "250"), "{shown:?}");
}

/// Vim を切っていれば、開いていないファイルを行の長さを超える列で開くと、カーソルは行の終わり（改行の前）。Vim を
/// 使うなら、Normal モードで置ける位置（行の最後の文字）
#[gpui_kit::test]
fn a_column_past_the_end_puts_the_cursor_at_the_end_of_the_line_without_vim(
    cx: &mut TestAppContext,
) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", "one\ntwo\n"));
    let config = AppConfig {
        keymap: KeyStyle::Plain,
        ..text_pane_config()
    };
    let (workspace, cx) = open_window(cx, &host, None, config);
    open_arguments(&workspace, cx, &["/w/a.txt:1:99"]);
    let tab = selected_tab(&workspace, cx);
    assert_eq!(cursor(&tab, cx), 3, "{}", summary(&tab, cx));
}

#[gpui_kit::test]
fn a_column_past_the_end_is_the_last_character_with_vim(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", "one\ntwo\n"));
    let (workspace, cx) = open_window(cx, &host, None, text_pane_config());
    open_arguments(&workspace, cx, &["/w/a.txt:1:99"]);
    let tab = selected_tab(&workspace, cx);
    assert_eq!(cursor(&tab, cx), 2, "{}", summary(&tab, cx));
}

/// 中身のある無題のテキストのタブは、閉じる前に尋ねる
#[gpui_kit::test]
fn closing_a_text_tab_with_text_asks_first(cx: &mut TestAppContext) {
    let (_, _, cx) = open_text(cx, "memo");
    act(cx, CloseTab);
    assert!(cx.has_pending_prompt());
}

/// Visual モードのままほかのタブへ移ると、Visual モードを抜け、`gt` と同じく上下に動くときの列を保つ（`$` で
/// 動いたなら、戻って `k` を打つと行末へ）
#[gpui_kit::test]
fn leaving_the_tab_in_visual_mode_keeps_the_column_like_gt(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "abc def\nghi\n");
    keys(cx, "lvj$");
    cx.update(|window, cx| tab.update(cx, |tab, cx| tab.on_left(window, cx)));
    assert_eq!(mode(&tab, cx), ModeKind::Normal);
    assert_eq!(cursor(&tab, cx), 10, "{}", summary(&tab, cx));
    cx.update(|window, cx| tab.update(cx, |tab, cx| tab.on_selected(window, cx)));
    keys(cx, "k");
    assert_eq!(cursor(&tab, cx), 6, "{}", summary(&tab, cx));
}

// ---- キーと Vim ----

/// 移動とオペレーター: `j` `dd` `w` `dw`
#[gpui_kit::test]
fn motions_and_operators_edit_the_text(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "one two\nthree\nfour");
    keys(cx, "jdd");
    assert_eq!(text(&tab, cx), "one two\nfour", "{}", summary(&tab, cx));
    keys(cx, "ggwdw");
    assert_eq!(text(&tab, cx), "one \nfour", "{}", summary(&tab, cx));
}

/// Insert モードで打った文字が入り、Esc で Normal モードに戻る。カーソルは Insert で縦線、Normal でブロック
#[gpui_kit::test]
fn insert_mode_types_text_and_escape_returns_to_normal(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "abc");
    keys(cx, "A");
    assert_eq!(mode(&tab, cx), ModeKind::Insert);
    let shapes = cx.update(|_, cx| tab.read(cx).pane().read(cx).drawn_cursors());
    assert_eq!(shapes, [(3, CursorShape::Bar)]);
    keys(cx, "de<esc>");
    assert_eq!(text(&tab, cx), "abcde", "{}", summary(&tab, cx));
    assert_eq!(mode(&tab, cx), ModeKind::Normal);
    let shapes = cx.update(|_, cx| tab.read(cx).pane().read(cx).drawn_cursors());
    assert_eq!(shapes, [(4, CursorShape::Block)]);
}

/// 元に戻すとやり直す（`u` `Ctrl-R`）
#[gpui_kit::test]
fn undo_and_redo_restore_the_text(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "abc");
    keys(cx, "xx");
    assert_eq!(text(&tab, cx), "c");
    keys(cx, "u");
    assert_eq!(text(&tab, cx), "bc", "{}", summary(&tab, cx));
    keys(cx, "<c-r>");
    assert_eq!(text(&tab, cx), "c", "{}", summary(&tab, cx));
}

/// `.` が直前の変更を繰り返す
#[gpui_kit::test]
fn dot_repeats_the_last_change(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "a\nb\nc");
    keys(cx, "A!<esc>j.j.");
    assert_eq!(text(&tab, cx), "a!\nb!\nc!", "{}", summary(&tab, cx));
}

/// Visual モードで選んだ範囲を本文の画面が塗り、`d` で消す
#[gpui_kit::test]
fn a_visual_selection_is_drawn_and_deleted(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "abcdef");
    keys(cx, "lvl");
    assert_eq!(mode(&tab, cx), ModeKind::Visual);
    let contours = cx.update(|_, cx| tab.read(cx).pane().read(cx).selection_contours());
    assert_eq!(contours, 1, "{}", summary(&tab, cx));
    let shapes = cx.update(|_, cx| tab.read(cx).pane().read(cx).drawn_cursors());
    assert_eq!(shapes, [(2, CursorShape::Block)]);
    keys(cx, "d");
    assert_eq!(text(&tab, cx), "adef", "{}", summary(&tab, cx));
}

/// ヤンクは OS のクリップボードに写し、ほかでコピーしたものを `p` で貼る
#[gpui_kit::test]
fn registers_follow_the_clipboard(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "abc");
    keys(cx, "yy");
    assert_eq!(clipboard(cx).as_deref(), Some("abc\n"));
    set_clipboard(cx, "XY");
    keys(cx, "$p");
    assert_eq!(text(&tab, cx), "abcXY", "{}", summary(&tab, cx));
}

// ---- 保存 ----

/// ファイル `path`（中身 `text`）を、設定 `config` のテキストのタブで開く
fn open_file<'a>(
    cx: &'a mut TestAppContext,
    path: &str,
    text: &str,
    config: AppConfig,
) -> (
    Arc<MemoryHost>,
    Entity<Workspace>,
    Entity<TextTab>,
    &'a mut VisualTestContext,
) {
    let host = Arc::new(MemoryHost::default().with_file(path, text));
    let (workspace, cx) = open_window(cx, &host, None, config);
    open_path(&workspace, cx, path);
    let tab = selected_tab(&workspace, cx);
    (host, workspace, tab, cx)
}

fn file_text(host: &MemoryHost, path: &str) -> Option<String> {
    host.bytes(path)
        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
}

fn unsaved(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> bool {
    cx.update(|_, cx| tab.read(cx).has_unsaved_changes())
}

/// 選んでいるテキストのタブのファイル（テキストのタブでない・無題なら `None`）
fn selected_path(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Option<String> {
    cx.update(|_, cx| {
        let tab = workspace.read(cx).selected_text_tab()?.read(cx);
        tab.path().map(|path| path.display().to_string())
    })
}

/// `:w` はファイルに書き、保存していない変更の印を消す。保存した版を覚え、元に戻すと印が付き、やり直すと消える
#[gpui_kit::test]
fn write_saves_the_file_and_remembers_the_saved_revision(cx: &mut TestAppContext) {
    let (host, _, tab, cx) = open_file(cx, "/w/a.txt", "one\n", text_pane_config());
    keys(cx, "x:w<enter>");
    cx.run_until_parked();
    assert_eq!(file_text(&host, "/w/a.txt").as_deref(), Some("ne\n"));
    assert!(!unsaved(&tab, cx), "{}", summary(&tab, cx));
    assert_eq!(message(&tab, cx).as_deref(), Some("Saved /w/a.txt"));
    keys(cx, "u");
    assert!(unsaved(&tab, cx), "{}", summary(&tab, cx));
    keys(cx, "<c-r>");
    assert!(!unsaved(&tab, cx), "{}", summary(&tab, cx));
}

/// アプリの保存のコマンドも、ファイルに書く
#[gpui_kit::test]
fn the_save_command_saves_the_file(cx: &mut TestAppContext) {
    let (host, _, tab, cx) = open_file(cx, "/w/a.txt", "one\n", text_pane_config());
    keys(cx, "x");
    act(cx, crate::actions::Save);
    cx.run_until_parked();
    assert_eq!(file_text(&host, "/w/a.txt").as_deref(), Some("ne\n"));
    assert!(!unsaved(&tab, cx), "{}", summary(&tab, cx));
}

/// 設定で末尾に改行を足すなら、書いたものにも本文にも足す
#[gpui_kit::test]
fn write_adds_the_final_newline_to_the_file_and_the_text(cx: &mut TestAppContext) {
    let mut config = text_pane_config();
    config.files.final_newline = zz_core::config::FinalNewline::Add;
    let (host, _, tab, cx) = open_file(cx, "/w/a.txt", "one", config);
    keys(cx, "x:w<enter>");
    cx.run_until_parked();
    assert_eq!(file_text(&host, "/w/a.txt").as_deref(), Some("ne\n"));
    assert_eq!(text(&tab, cx), "ne\n");
    assert!(!unsaved(&tab, cx), "{}", summary(&tab, cx));
}

/// 読み込んだときの改行コードのまま書く
#[gpui_kit::test]
fn write_keeps_the_line_endings_of_the_file(cx: &mut TestAppContext) {
    let (host, _, tab, cx) = open_file(cx, "/w/a.txt", "one\r\ntwo\r\n", text_pane_config());
    keys(cx, "x:w<enter>");
    cx.run_until_parked();
    assert_eq!(
        file_text(&host, "/w/a.txt").as_deref(),
        Some("ne\r\ntwo\r\n"),
        "{}",
        summary(&tab, cx)
    );
}

/// `:wq` は書いてから閉じる
#[gpui_kit::test]
fn write_quit_saves_and_closes(cx: &mut TestAppContext) {
    let (host, workspace, _, cx) = open_file(cx, "/w/a.txt", "one\n", text_pane_config());
    assert_eq!(selected_path(&workspace, cx).as_deref(), Some("/w/a.txt"));
    keys(cx, "x:wq<enter>");
    cx.run_until_parked();
    assert_eq!(file_text(&host, "/w/a.txt").as_deref(), Some("ne\n"));
    assert_eq!(selected_path(&workspace, cx), None);
}

/// `ZZ` は、保存していない変更があれば書いてから閉じる
#[gpui_kit::test]
fn exit_saves_the_changes_and_closes(cx: &mut TestAppContext) {
    let (host, workspace, _, cx) = open_file(cx, "/w/a.txt", "one\n", text_pane_config());
    assert_eq!(selected_path(&workspace, cx).as_deref(), Some("/w/a.txt"));
    keys(cx, "xZZ");
    cx.run_until_parked();
    assert_eq!(file_text(&host, "/w/a.txt").as_deref(), Some("ne\n"));
    assert_eq!(selected_path(&workspace, cx), None);
}

/// `ZZ` で変更がなくても、ファイルがほかで消えていたら、作り直さずに閉じて知らせる
#[gpui_kit::test]
fn exit_does_not_write_a_file_deleted_elsewhere(cx: &mut TestAppContext) {
    let (host, workspace, _, cx) = open_file(cx, "/w/a.txt", "one\n", text_pane_config());
    host.remove_file("/w/a.txt");
    keys(cx, "ZZ");
    cx.run_until_parked();
    assert_eq!(file_text(&host, "/w/a.txt"), None);
    assert_eq!(selected_path(&workspace, cx), None);
    let next = selected_tab(&workspace, cx);
    let gone = DocumentNotice::ClosedFileGone.message().to_string();
    assert_eq!(message(&next, cx), Some(gone));
}

/// `:w ファイル` は、このタブのファイルを変えずに、ほかのファイルに書く（保存していない変更の印は残る）
#[gpui_kit::test]
fn write_to_another_name_keeps_the_tab_on_its_file(cx: &mut TestAppContext) {
    let (host, _, tab, cx) = open_file(cx, "/w/a.txt", "one\n", text_pane_config());
    keys(cx, "x:w /w/b.txt<enter>");
    cx.run_until_parked();
    assert_eq!(file_text(&host, "/w/b.txt").as_deref(), Some("ne\n"));
    assert_eq!(file_text(&host, "/w/a.txt").as_deref(), Some("one\n"));
    let path = cx.update(|_, cx| tab.read(cx).path().map(Path::to_path_buf));
    assert_eq!(path.as_deref(), Some(Path::new("/w/a.txt")));
    assert!(unsaved(&tab, cx), "{}", summary(&tab, cx));
}

/// `:sav ファイル` は、そのファイルに書いて、このタブをそのファイルにする
#[gpui_kit::test]
fn save_as_a_name_moves_the_tab_to_the_file(cx: &mut TestAppContext) {
    let (host, _, tab, cx) = open_file(cx, "/w/a.txt", "one\n", text_pane_config());
    keys(cx, "x:sav /w/b.txt<enter>");
    cx.run_until_parked();
    assert_eq!(file_text(&host, "/w/b.txt").as_deref(), Some("ne\n"));
    let path = cx.update(|_, cx| tab.read(cx).path().map(Path::to_path_buf));
    assert_eq!(path.as_deref(), Some(Path::new("/w/b.txt")));
    assert!(!unsaved(&tab, cx), "{}", summary(&tab, cx));
}

/// ほかで書き換えられたファイルには、`!` なしでは書かずに知らせる
#[gpui_kit::test]
fn write_refuses_a_file_changed_elsewhere(cx: &mut TestAppContext) {
    let (host, _, tab, cx) = open_file(cx, "/w/a.txt", "one\n", text_pane_config());
    host.write_file("/w/a.txt", "other\n");
    keys(cx, "x:w<enter>");
    cx.run_until_parked();
    assert_eq!(file_text(&host, "/w/a.txt").as_deref(), Some("other\n"));
    assert!(unsaved(&tab, cx), "{}", summary(&tab, cx));
    keys(cx, ":w!<enter>");
    cx.run_until_parked();
    assert_eq!(file_text(&host, "/w/a.txt").as_deref(), Some("ne\n"));
}

/// 日本語入力の変換の途中の保存は、確定した文字で、確定してから書く（確定していない文字を書かない）
#[gpui_kit::test]
fn saving_while_composing_writes_after_the_commit(cx: &mut TestAppContext) {
    let (host, _, tab, cx) = open_file(cx, "/w/a.txt", "one\n", text_pane_config());
    keys(cx, "A");
    ime(&tab, cx, |tab, window, cx| {
        tab.replace_and_mark_text_in_range(None, "にほ", None, window, cx);
    });
    act(cx, crate::actions::Save);
    cx.run_until_parked();
    assert_eq!(file_text(&host, "/w/a.txt").as_deref(), Some("one\n"));
    ime(&tab, cx, |tab, window, cx| {
        tab.replace_text_in_range(None, "日本", window, cx);
    });
    cx.run_until_parked();
    assert_eq!(
        file_text(&host, "/w/a.txt").as_deref(),
        Some("one日本\n"),
        "{}",
        summary(&tab, cx)
    );
}

/// 書いている間にタブを閉じようとしたら、書けたら失うものがないので、尋ねずに書き終えるのを待ってから閉じる
#[gpui_kit::test]
fn closing_while_writing_waits_for_the_write(cx: &mut TestAppContext) {
    let (host, workspace, _, cx) = open_file(cx, "/w/a.txt", "one\n", text_pane_config());
    host.hold_lane("/w/a.txt");
    keys(cx, "x:w<enter>");
    act(cx, CloseTab);
    assert!(!cx.has_pending_prompt());
    assert_eq!(selected_path(&workspace, cx).as_deref(), Some("/w/a.txt"));
    host.release_lane("/w/a.txt");
    cx.run_until_parked();
    assert_eq!(file_text(&host, "/w/a.txt").as_deref(), Some("ne\n"));
    assert_eq!(selected_path(&workspace, cx), None);
}

/// 読み取り専用のタブは `:w` で書かずに知らせ、`:w!` なら書く
#[gpui_kit::test]
fn read_only_tabs_write_only_when_forced(cx: &mut TestAppContext) {
    let (host, _, tab, cx) = open_file(cx, "/w/a.txt", "one\n", text_pane_config());
    keys(cx, "x");
    cx.update(|window, cx| {
        tab.update(cx, |tab, cx| {
            tab.send_document(DocumentEvent::ToggleReadOnly, window, cx);
        });
    });
    keys(cx, ":w<enter>");
    cx.run_until_parked();
    assert_eq!(file_text(&host, "/w/a.txt").as_deref(), Some("one\n"));
    let blocked = DocumentNotice::SaveBlocked.message().to_string();
    assert_eq!(message(&tab, cx), Some(blocked));
    keys(cx, ":w!<enter>");
    cx.run_until_parked();
    assert_eq!(file_text(&host, "/w/a.txt").as_deref(), Some("ne\n"));
}

/// 無題のタブの保存は保存先を尋ね、選んだファイルに書いて、このタブをそのファイルにする
#[gpui_kit::test]
fn saving_an_untitled_tab_asks_where_to_save(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/other.txt", ""));
    let (workspace, cx) = open_window(
        cx,
        &host,
        Some(untitled_session("memo")),
        text_pane_config(),
    );
    let tab = selected_tab(&workspace, cx);
    act(cx, crate::actions::Save);
    cx.simulate_new_path_selection(|_| Some(std::path::PathBuf::from("/w/memo.txt")));
    cx.run_until_parked();
    assert_eq!(file_text(&host, "/w/memo.txt").as_deref(), Some("memo"));
    assert_eq!(
        selected_path(&workspace, cx).as_deref(),
        Some("/w/memo.txt")
    );
    assert!(!unsaved(&tab, cx), "{}", summary(&tab, cx));
}

/// `:wa` は、保存していない変更のあるテキストのタブも書く
#[gpui_kit::test]
fn write_all_saves_text_tabs(cx: &mut TestAppContext) {
    let (host, _, tab, cx) = open_file(cx, "/w/a.txt", "one\n", text_pane_config());
    keys(cx, "x:wa<enter>");
    cx.run_until_parked();
    assert_eq!(file_text(&host, "/w/a.txt").as_deref(), Some("ne\n"));
    assert!(!unsaved(&tab, cx), "{}", summary(&tab, cx));
}

/// Vim の知らせ（見つからない検索）を、ステータスバーに出す
#[gpui_kit::test]
fn vim_notices_are_shown(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "abc");
    keys(cx, "/zzz<enter>");
    let shown = message(&tab, cx).unwrap_or_default();
    assert!(shown.contains("zzz"), "{shown}");
}

/// `:q` でタブを閉じる（変更がなければ尋ねない）
#[gpui_kit::test]
fn colon_q_closes_the_tab(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", "one\n"));
    let (workspace, cx) = open_window(cx, &host, None, text_pane_config());
    open_path(&workspace, cx, "/w/a.txt");
    keys(cx, ":q<enter>");
    // 最後のタブを閉じたので、空の無題のタブ（設定を入れているので、これもテキストのタブ）が残る
    let tab = selected_tab(&workspace, cx);
    let path = cx.update(|_, cx| tab.read(cx).path().map(Path::to_path_buf));
    assert_eq!(path, None, "{}", summary(&tab, cx));
}

/// 下の行へ動き続けると、カーソルが見えるように本文の画面がスクロールする。`zt` でカーソルの行を上に置く（上に
/// カーソルの上下の余白を残す）
#[gpui_kit::test]
fn the_view_follows_the_cursor(cx: &mut TestAppContext) {
    let lines = (1..=200)
        .map(|n| format!("line {n}"))
        .collect::<Vec<_>>()
        .join("\n");
    let (_, tab, cx) = open_text(cx, &lines);
    let top = |cx: &mut VisualTestContext| cx.update(|_, cx| tab.read(cx).pane().read(cx).top());
    assert_eq!(top(cx).line, 0);
    keys(cx, "G");
    assert!(top(cx).line > 100, "{:?} {}", top(cx), summary(&tab, cx));
    keys(cx, "50Gzt");
    assert_eq!(top(cx).line, 49 - SCROLL_MARGIN, "{}", summary(&tab, cx));
    assert_eq!(cursor(&tab, cx), lines.find("line 50").unwrap());
}

/// `L` `H` は、本文の画面に見えている行の下端・上端から、カーソルの上下の余白の分だけ内へ動く（既定の 30 行で
/// なく、描いた画面の行）
#[gpui_kit::test]
fn h_and_l_reach_the_lines_on_screen(cx: &mut TestAppContext) {
    let lines = (1..=200)
        .map(|n| format!("line {n}"))
        .collect::<Vec<_>>()
        .join("\n");
    let (_, tab, cx) = open_text(cx, &lines);
    keys(cx, "50Gzt");
    let shown = cx.update(|_, cx| tab.read(cx).pane().read(cx).viewport().visible_lines);
    let shown = shown.map(|lines| lines.lines()).expect("drawn lines");
    let line_of = |at: usize| lines[..at].matches('\n').count();
    keys(cx, "L");
    assert_eq!(
        line_of(cursor(&tab, cx)),
        *shown.end() - SCROLL_MARGIN,
        "{}",
        summary(&tab, cx)
    );
    keys(cx, "H");
    assert_eq!(
        line_of(cursor(&tab, cx)),
        *shown.start() + SCROLL_MARGIN,
        "{}",
        summary(&tab, cx)
    );
    assert_eq!(*shown.start(), 49 - SCROLL_MARGIN);
}

/// 数を前に付けたキー（`3x`）
#[gpui_kit::test]
fn a_count_repeats_the_command(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "abcdef");
    keys(cx, "3x");
    assert_eq!(text(&tab, cx), "def", "{}", summary(&tab, cx));
}

/// テキストオブジェクト（`ciw`）で語を打ち直す
#[gpui_kit::test]
fn a_text_object_changes_a_word(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "one two three");
    keys(cx, "wciwTWO<esc>");
    assert_eq!(text(&tab, cx), "one TWO three", "{}", summary(&tab, cx));
}

/// 検索（`/` と `n`）でカーソルが次の一致へ動く
#[gpui_kit::test]
fn search_moves_to_the_next_match(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "a x b x c x");
    keys(cx, "/x<enter>");
    assert_eq!(cursor(&tab, cx), 2, "{}", summary(&tab, cx));
    keys(cx, "n");
    assert_eq!(cursor(&tab, cx), 6, "{}", summary(&tab, cx));
}

/// `dd` で消した行を `p` で下に貼る（無名レジスタ）
#[gpui_kit::test]
fn deleted_lines_are_put_from_the_register(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "one\ntwo\nthree");
    keys(cx, "ddp");
    assert_eq!(text(&tab, cx), "two\none\nthree", "{}", summary(&tab, cx));
}

/// 行単位の Visual モード（`Vjd`）で行をまとめて消す
#[gpui_kit::test]
fn visual_line_mode_deletes_whole_lines(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "one\ntwo\nthree");
    keys(cx, "Vj");
    assert_eq!(mode(&tab, cx), ModeKind::VisualLine);
    keys(cx, "d");
    assert_eq!(text(&tab, cx), "three", "{}", summary(&tab, cx));
}

/// 矩形選択（`Ctrl-V`）で選んだ行ごとの範囲を、本文の画面が全部塗る
#[gpui_kit::test]
fn a_block_selection_is_drawn_on_every_line(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "abc\ndef\nghi");
    keys(cx, "<c-v>jjl");
    assert_eq!(mode(&tab, cx), ModeKind::VisualBlock);
    let contours = cx.update(|_, cx| tab.read(cx).pane().read(cx).selection_contours());
    assert_eq!(contours, 3, "{}", summary(&tab, cx));
    keys(cx, "d");
    assert_eq!(text(&tab, cx), "c\nf\ni", "{}", summary(&tab, cx));
}

// ---- 日本語入力 ----

/// どのキーにも割り当てがなく Vim にも渡らない、文字を持つキー（Fn を押した F20 と `x`）を送り、IME の受け口へ
/// 文字が渡ったかを返す（受け口がなければ GPUI は誰にも渡さない）
fn probe_input_handler(cx: &mut VisualTestContext) -> bool {
    let delivered = cx.update(|window, cx| {
        let keystroke = gpui_kit::Keystroke {
            modifiers: gpui_kit::Modifiers {
                function: true,
                ..gpui_kit::Modifiers::default()
            },
            key: "f20".into(),
            key_char: Some("x".into()),
        };
        window.dispatch_keystroke(keystroke, cx)
    });
    cx.run_until_parked();
    delivered
}

/// IME の受け口のメソッドを呼ぶ
fn ime<R>(
    tab: &Entity<TextTab>,
    cx: &mut VisualTestContext,
    call: impl FnOnce(&mut TextTab, &mut gpui_kit::Window, &mut gpui_kit::Context<TextTab>) -> R,
) -> R {
    let result = cx.update(|window, cx| tab.update(cx, |tab, cx| call(tab, window, cx)));
    cx.run_until_parked();
    result
}

/// Normal モードでは IME の受け口を登録しない
#[gpui_kit::test]
fn normal_mode_registers_no_input_handler(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "abc");
    assert!(!probe_input_handler(cx));
    assert_eq!(text(&tab, cx), "abc");
}

/// Insert モードでは IME の受け口を登録し、渡った文字を打った文字として入れる
#[gpui_kit::test]
fn insert_mode_registers_the_input_handler(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "abc");
    keys(cx, "i");
    assert!(probe_input_handler(cx));
    assert_eq!(text(&tab, cx), "xabc", "{}", summary(&tab, cx));
}

/// 変換中の文字は下線付きで入り、確定すると打った文字になる（元に戻すと 1 回で消える）
#[gpui_kit::test]
fn composition_is_underlined_then_committed(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "abc");
    keys(cx, "A");
    ime(&tab, cx, |tab, window, cx| {
        tab.replace_and_mark_text_in_range(None, "に", None, window, cx);
        tab.replace_and_mark_text_in_range(None, "にほ", None, window, cx);
    });
    assert_eq!(text(&tab, cx), "abcにほ");
    let marked = ime(&tab, cx, |tab, window, cx| {
        tab.marked_text_range(window, cx)
    });
    assert_eq!(marked, Some(3..5));
    let underlines = cx.update(|_, cx| tab.read(cx).pane().read(cx).composition_underlines());
    assert_eq!(underlines, 1);
    ime(&tab, cx, |tab, window, cx| {
        tab.replace_text_in_range(None, "日本", window, cx);
    });
    assert_eq!(text(&tab, cx), "abc日本", "{}", summary(&tab, cx));
    let marked = ime(&tab, cx, |tab, window, cx| {
        tab.marked_text_range(window, cx)
    });
    assert_eq!(marked, None);
    let selected = ime(&tab, cx, |tab, window, cx| {
        tab.selected_text_range(false, window, cx)
    });
    assert_eq!(selected.map(|selection| selection.range), Some(5..5));
    keys(cx, "<esc>u");
    assert_eq!(text(&tab, cx), "abc", "{}", summary(&tab, cx));
}

/// IME が変換をやめると（`unmark_text`）、変換中の文字のまま確定する
#[gpui_kit::test]
fn unmarking_commits_the_composition(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "");
    keys(cx, "i");
    ime(&tab, cx, |tab, window, cx| {
        tab.replace_and_mark_text_in_range(None, "かな", None, window, cx);
        tab.unmark_text(window, cx);
    });
    assert_eq!(text(&tab, cx), "かな");
    let marked = ime(&tab, cx, |tab, window, cx| {
        tab.marked_text_range(window, cx)
    });
    assert_eq!(marked, None);
}

/// 候補の窓は、主のカーソルの四角に置く
#[gpui_kit::test]
fn the_candidate_window_sits_at_the_cursor(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "abc");
    keys(cx, "A");
    ime(&tab, cx, |tab, window, cx| {
        tab.replace_and_mark_text_in_range(None, "か", None, window, cx);
    });
    let cursor = cx.update(|_, cx| tab.read(cx).pane().read(cx).cursor_bounds());
    let bounds = ime(&tab, cx, |tab, window, cx| {
        tab.bounds_for_range(0..1, gpui_kit::Bounds::default(), window, cx)
    });
    assert!(cursor.is_some());
    assert_eq!(bounds, cursor);
}

/// Normal モードで IME の受け口のメソッドが呼ばれても、テキストは変わらない
#[gpui_kit::test]
fn input_handler_calls_in_normal_mode_change_nothing(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "abc");
    ime(&tab, cx, |tab, window, cx| {
        tab.replace_and_mark_text_in_range(None, "か", None, window, cx);
        tab.replace_text_in_range(None, "か", window, cx);
    });
    assert_eq!(text(&tab, cx), "abc");
    assert_eq!(mode(&tab, cx), ModeKind::Normal);
}

// ---- アプリの編集のコマンド ----

/// アプリの元に戻す・やり直すは、Insert モードのままでも当たる（Vim のキーに直さない）
#[gpui_kit::test]
fn the_undo_command_works_in_insert_mode(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "abc");
    keys(cx, "xA");
    act(cx, gpui_kit::base::input::Undo);
    assert_eq!(text(&tab, cx), "abc", "{}", summary(&tab, cx));
    assert_eq!(mode(&tab, cx), ModeKind::Insert);
    act(cx, gpui_kit::base::input::Redo);
    assert_eq!(text(&tab, cx), "bc", "{}", summary(&tab, cx));
}

/// 元に戻すのショートカット（アプリの修飾キーと Z）も、Insert モードで当たる
#[gpui_kit::test]
fn the_undo_shortcut_works_in_insert_mode(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "abc");
    keys(cx, "xA");
    press(cx, &primary("z"));
    assert_eq!(text(&tab, cx), "abc", "{}", summary(&tab, cx));
    assert_eq!(mode(&tab, cx), ModeKind::Insert);
}

/// Visual モードで選んだ範囲をコピーし、Vim のレジスタにも入る（`p` で貼れる）
#[gpui_kit::test]
fn copy_writes_the_visual_selection(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "abc");
    keys(cx, "vl");
    act(cx, gpui_kit::base::input::Copy);
    assert_eq!(clipboard(cx).as_deref(), Some("ab"));
    keys(cx, "<esc>$p");
    assert_eq!(text(&tab, cx), "abcab", "{}", summary(&tab, cx));
}

/// コピーのキー（macOS は Cmd-C、Linux は Ctrl-Insert）が届く
#[gpui_kit::test]
fn the_copy_key_reaches_the_text_tab(cx: &mut TestAppContext) {
    let (_, _tab, cx) = open_text(cx, "abc");
    keys(cx, "vl");
    press(cx, &clipboard_key("c"));
    assert_eq!(clipboard(cx).as_deref(), Some("ab"));
}

/// 何も選んでいなければ、コピーは何もしない
#[gpui_kit::test]
fn copy_without_a_selection_keeps_the_clipboard(cx: &mut TestAppContext) {
    let (_, _tab, cx) = open_text(cx, "abc");
    set_clipboard(cx, "kept");
    act(cx, gpui_kit::base::input::Copy);
    assert_eq!(clipboard(cx).as_deref(), Some("kept"));
}

/// 切り取りは選択を写して消し、Visual モードを抜ける。元に戻す 1 回で戻る
#[gpui_kit::test]
fn cut_removes_the_selection(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "abcd");
    keys(cx, "lvl");
    act(cx, gpui_kit::base::input::Cut);
    assert_eq!(clipboard(cx).as_deref(), Some("bc"));
    assert_eq!(text(&tab, cx), "ad", "{}", summary(&tab, cx));
    assert_eq!(mode(&tab, cx), ModeKind::Normal);
    keys(cx, "u");
    assert_eq!(text(&tab, cx), "abcd", "{}", summary(&tab, cx));
}

/// 切り取りのキー（macOS は Cmd-X、Linux は Shift-Delete）が届く
#[gpui_kit::test]
fn the_cut_key_reaches_the_text_tab(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "abcd");
    keys(cx, "vl");
    press(cx, &clipboard_key("x"));
    assert_eq!(text(&tab, cx), "cd", "{}", summary(&tab, cx));
}

/// Normal モードの貼り付けは、カーソルの文字の後ろに入れる
#[gpui_kit::test]
fn paste_in_normal_mode_goes_after_the_cursor(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "abc");
    set_clipboard(cx, "XY");
    act(cx, gpui_kit::base::input::Paste);
    assert_eq!(text(&tab, cx), "aXYbc", "{}", summary(&tab, cx));
    assert_eq!(cursor(&tab, cx), 2);
}

/// Insert モードの貼り付けは、カーソルの所に入れる（貼り付けのキーで）
#[gpui_kit::test]
fn the_paste_key_inserts_at_the_cursor_in_insert_mode(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "abc");
    set_clipboard(cx, "XY");
    keys(cx, "i");
    press(cx, &clipboard_key("v"));
    assert_eq!(text(&tab, cx), "XYabc", "{}", summary(&tab, cx));
    assert_eq!(mode(&tab, cx), ModeKind::Insert);
}

/// 全部を選ぶと、Vim は Visual モードに入る
#[gpui_kit::test]
fn select_all_enters_visual_mode(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "abc\ndef");
    act(cx, gpui_kit::base::input::SelectAll);
    assert_eq!(mode(&tab, cx), ModeKind::Visual, "{}", summary(&tab, cx));
    act(cx, gpui_kit::base::input::Copy);
    assert_eq!(clipboard(cx).as_deref(), Some("abc\ndef"));
}

// ---- 次の同じ語を選ぶ ----

/// Insert モードで、カーソルの語を選び、次の出現を足す。打つとどの選択にも入り、全部のカーソルを描く。元に戻すと
/// 選択も戻る
#[gpui_kit::test]
fn select_next_occurrence_adds_selections(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "ab x ab");
    keys(cx, "i");
    act(cx, crate::actions::SelectNextOccurrence);
    act(cx, crate::actions::SelectNextOccurrence);
    let contours = cx.update(|_, cx| tab.read(cx).pane().read(cx).selection_contours());
    assert_eq!(contours, 2, "{}", summary(&tab, cx));
    keys(cx, "Z");
    assert_eq!(text(&tab, cx), "Z x Z", "{}", summary(&tab, cx));
    let cursors = cx.update(|_, cx| tab.read(cx).pane().read(cx).drawn_cursors());
    assert_eq!(cursors.len(), 2, "{cursors:?}");
    act(cx, gpui_kit::base::input::Undo);
    assert_eq!(text(&tab, cx), "ab x ab", "{}", summary(&tab, cx));
}

/// Normal モードでは使えないと知らせる
#[gpui_kit::test]
fn select_next_occurrence_refuses_normal_mode(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "ab ab");
    act(cx, crate::actions::SelectNextOccurrence);
    assert_eq!(
        message(&tab, cx).as_deref(),
        Some("Select Next Occurrence works only in Insert mode or with Vim off")
    );
}

// ---- Vim を切ったとき ----

/// Vim を切った設定で、中身 `text` の無題のタブを開く
fn open_plain<'a>(
    cx: &'a mut TestAppContext,
    text: &str,
) -> (Entity<TextTab>, &'a mut VisualTestContext) {
    let host = Arc::new(MemoryHost::default());
    let config = AppConfig {
        keymap: KeyStyle::Plain,
        ..text_pane_config()
    };
    let (workspace, cx) = open_window(cx, &host, Some(untitled_session(text)), config);
    let tab = selected_tab(&workspace, cx);
    (tab, cx)
}

/// 文字はそのまま入る（IME の受け口が受ける）。カーソルは縦線
#[gpui_kit::test]
fn vim_off_types_characters(cx: &mut TestAppContext) {
    let (tab, cx) = open_plain(cx, "");
    keys(cx, "ijk");
    assert_eq!(text(&tab, cx), "ijk", "{}", summary(&tab, cx));
    let shapes = cx.update(|_, cx| tab.read(cx).pane().read(cx).drawn_cursors());
    assert_eq!(shapes, [(3, CursorShape::Bar)]);
}

/// 矢印・Home・End で動く
#[gpui_kit::test]
fn vim_off_moves_with_arrows(cx: &mut TestAppContext) {
    let (tab, cx) = open_plain(cx, "abc\ndef");
    keys(cx, "<right><down>");
    assert_eq!(cursor(&tab, cx), 5, "{}", summary(&tab, cx));
    keys(cx, "<end>");
    assert_eq!(cursor(&tab, cx), 7, "{}", summary(&tab, cx));
    keys(cx, "<home><left>");
    assert_eq!(cursor(&tab, cx), 3, "{}", summary(&tab, cx));
}

/// Backspace・Enter で編集する
#[gpui_kit::test]
fn vim_off_edits_with_backspace_and_enter(cx: &mut TestAppContext) {
    let (tab, cx) = open_plain(cx, "abc");
    keys(cx, "<end><bs><enter>x");
    assert_eq!(text(&tab, cx), "ab\nx", "{}", summary(&tab, cx));
}

/// Shift を押しながらの矢印で選び、Esc で外す
#[gpui_kit::test]
fn vim_off_selects_with_shift_arrows(cx: &mut TestAppContext) {
    let (tab, cx) = open_plain(cx, "abc");
    keys(cx, "<s-right><s-right>");
    assert_eq!(
        cx.update(|_, cx| tab.read(cx).selected()),
        0..2,
        "{}",
        summary(&tab, cx)
    );
    keys(cx, "<esc>");
    assert_eq!(cx.update(|_, cx| tab.read(cx).selected()), 2..2);
}

/// IME の受け口を登録し、変換して確定した文字が入る
#[gpui_kit::test]
fn vim_off_takes_composition(cx: &mut TestAppContext) {
    let (tab, cx) = open_plain(cx, "");
    assert!(probe_input_handler(cx));
    ime(&tab, cx, |tab, window, cx| {
        tab.replace_and_mark_text_in_range(None, "にほ", None, window, cx);
        tab.replace_text_in_range(None, "日本", window, cx);
    });
    assert_eq!(text(&tab, cx), "x日本", "{}", summary(&tab, cx));
}

// ---- ほかで書き換えられたファイルと読み直し ----

/// タブに戻った（ウインドウにフォーカスが戻ったときと同じ）
fn return_to(tab: &Entity<TextTab>, cx: &mut VisualTestContext) {
    cx.update(|window, cx| tab.update(cx, |tab, cx| tab.returned(window, cx)));
    cx.run_until_parked();
}

/// ほかで書き換えられたファイルは、保存していない変更がなければ、タブに戻ったときに読み直す
#[gpui_kit::test]
fn a_file_changed_elsewhere_is_reloaded_on_return(cx: &mut TestAppContext) {
    let (host, _, tab, cx) = open_file(cx, "/w/a.txt", "one\n", text_pane_config());
    host.write_file("/w/a.txt", "two\nthree\n");
    return_to(&tab, cx);
    assert_eq!(text(&tab, cx), "two\nthree\n", "{}", summary(&tab, cx));
    assert!(!unsaved(&tab, cx), "{}", summary(&tab, cx));
}

/// 保存していない変更があれば読み直さずに知らせる
#[gpui_kit::test]
fn a_file_changed_elsewhere_with_unsaved_changes_is_kept(cx: &mut TestAppContext) {
    let (host, _, tab, cx) = open_file(cx, "/w/a.txt", "one\n", text_pane_config());
    keys(cx, "x");
    host.write_file("/w/a.txt", "two\n");
    return_to(&tab, cx);
    assert_eq!(text(&tab, cx), "ne\n", "{}", summary(&tab, cx));
    let notice = DocumentNotice::ChangedOnDisk(KeyStyle::Vim)
        .message()
        .to_string();
    assert_eq!(message(&tab, cx), Some(notice));
}

/// `:e!` は保存していない変更を捨てて、ファイルを読み直す（元に戻すと、捨てた変更に戻る）
#[gpui_kit::test]
fn revert_reads_the_file_again(cx: &mut TestAppContext) {
    let (_, _, tab, cx) = open_file(cx, "/w/a.txt", "one\n", text_pane_config());
    keys(cx, "x:e!<enter>");
    cx.run_until_parked();
    assert_eq!(text(&tab, cx), "one\n", "{}", summary(&tab, cx));
    assert!(!unsaved(&tab, cx), "{}", summary(&tab, cx));
    keys(cx, "u");
    assert_eq!(text(&tab, cx), "ne\n", "{}", summary(&tab, cx));
}

/// 読んだ中身が今と同じ `:e!` のあとも、次の編集は保存していない変更になる（読み直しの結果として保存済みにしない）
#[gpui_kit::test]
fn an_edit_after_reverting_to_the_same_text_is_unsaved(cx: &mut TestAppContext) {
    let (_, _, tab, cx) = open_file(cx, "/w/a.txt", "one\n", text_pane_config());
    keys(cx, ":e!<enter>");
    cx.run_until_parked();
    assert!(!unsaved(&tab, cx), "{}", summary(&tab, cx));
    keys(cx, "x");
    assert!(unsaved(&tab, cx), "{}", summary(&tab, cx));
}

/// 読み取り専用のタブでも、`:e!` とほかで書き換えられたときの読み直しは通す（利用者の編集ではない）
#[gpui_kit::test]
fn read_only_tabs_still_read_the_file_again(cx: &mut TestAppContext) {
    let (host, _, tab, cx) = open_file(cx, "/w/a.txt", "one\n", text_pane_config());
    cx.update(|window, cx| {
        tab.update(cx, |tab, cx| {
            tab.send_document(DocumentEvent::ToggleReadOnly, window, cx);
        });
    });
    assert!(cx.update(|_, cx| tab.read(cx).is_read_only()));
    host.write_file("/w/a.txt", "two\n");
    return_to(&tab, cx);
    assert_eq!(text(&tab, cx), "two\n", "{}", summary(&tab, cx));
    host.write_file("/w/a.txt", "three\n");
    keys(cx, ":e!<enter>");
    cx.run_until_parked();
    assert_eq!(text(&tab, cx), "three\n", "{}", summary(&tab, cx));
}

// ---- パレットのファイルの操作 ----

/// パスをコピーは、テキストのタブのファイルのパスを写す
#[gpui_kit::test]
fn copy_path_copies_the_path_of_a_text_tab(cx: &mut TestAppContext) {
    let (_, _, tab, cx) = open_file(cx, "/w/a.txt", "one\n", text_pane_config());
    act(cx, crate::actions::CopyPath);
    assert_eq!(
        clipboard(cx).as_deref(),
        Some("/w/a.txt"),
        "{}",
        summary(&tab, cx)
    );
}

/// ファイルを読み直すは、保存していない変更がなければ、尋ねずに読み直す
#[gpui_kit::test]
fn reload_file_reads_the_text_tab_again(cx: &mut TestAppContext) {
    let (host, _, tab, cx) = open_file(cx, "/w/a.txt", "one\n", text_pane_config());
    host.write_file("/w/a.txt", "two\n");
    act(cx, crate::actions::ReloadFile);
    cx.run_until_parked();
    assert_eq!(text(&tab, cx), "two\n", "{}", summary(&tab, cx));
}

/// 保存していない変更があれば、読み直す前に尋ねる
#[gpui_kit::test]
fn reload_file_asks_before_dropping_unsaved_changes(cx: &mut TestAppContext) {
    let (_, _, tab, cx) = open_file(cx, "/w/a.txt", "one\n", text_pane_config());
    keys(cx, "x");
    act(cx, crate::actions::ReloadFile);
    assert!(cx.has_pending_prompt());
    cx.simulate_prompt_answer("Reopen");
    cx.run_until_parked();
    assert_eq!(text(&tab, cx), "one\n", "{}", summary(&tab, cx));
}

/// 見せ方の切り替え（パレットの行番号と同じ付帯情報の操作）は、本文の画面の見せ方を変える
#[gpui_kit::test]
fn view_toggles_change_how_the_text_tab_shows_the_text(cx: &mut TestAppContext) {
    let (_, _, tab, cx) = open_file(cx, "/w/a.txt", "one\n", text_pane_config());
    let shown = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| {
            let tab = tab.read(cx);
            super::pane_options(&tab.document, &tab.config).line_numbers
        })
    };
    let before = shown(cx);
    cx.update(|window, cx| {
        tab.update(cx, |tab, cx| {
            let flip = DocumentEvent::SetOption(
                zz_core::vim::VimOption::LineNumbers,
                zz_core::vim::Toggle::Flip,
            );
            tab.send_document(flip, window, cx);
        });
    });
    assert_ne!(shown(cx), before, "{}", summary(&tab, cx));
}

// ---- 読み取り専用（テキストを変える入口ごとに止まることは `read_only_entries`） ----

/// 読み取り専用の無題のタブを、テキストのタブで開く
fn open_read_only<'a>(
    cx: &'a mut TestAppContext,
    text: &str,
) -> (Entity<TextTab>, &'a mut VisualTestContext) {
    let host = Arc::new(MemoryHost::default());
    let mut session = untitled_session(text);
    session.tabs[0].snapshot.access = Access::ReadOnly;
    let (workspace, cx) = open_window(cx, &host, Some(session), text_pane_config());
    let tab = selected_tab(&workspace, cx);
    (tab, cx)
}

const BLOCKED: &str = "Cannot edit: the tab is read-only";

/// Insert モードに入れず、IME の受け口も登録しない
#[gpui_kit::test]
fn read_only_blocks_insert_mode_and_ime(cx: &mut TestAppContext) {
    let (tab, cx) = open_read_only(cx, "abc");
    keys(cx, "i");
    assert_eq!(mode(&tab, cx), ModeKind::Normal);
    assert!(!probe_input_handler(cx));
    ime(&tab, cx, |tab, window, cx| {
        tab.replace_text_in_range(None, "か", window, cx);
    });
    assert_eq!(text(&tab, cx), "abc");
}

/// 切り取りを止めたら、写しもしない（止めて知らせることは、入口の表 `read_only_entries` で確かめる）
#[gpui_kit::test]
fn read_only_cut_keeps_the_clipboard(cx: &mut TestAppContext) {
    let (tab, cx) = open_read_only(cx, "abc");
    set_clipboard(cx, "kept");
    keys(cx, "vl");
    act(cx, gpui_kit::base::input::Cut);
    assert_eq!(text(&tab, cx), "abc");
    assert_eq!(clipboard(cx).as_deref(), Some("kept"));
}

/// コピーと移動は通す
#[gpui_kit::test]
fn read_only_lets_copy_and_motions_through(cx: &mut TestAppContext) {
    let (tab, cx) = open_read_only(cx, "abc");
    keys(cx, "lvl");
    act(cx, gpui_kit::base::input::Copy);
    assert_eq!(clipboard(cx).as_deref(), Some("bc"));
    assert_eq!(message(&tab, cx), None);
}

// ---- マウス ----

/// テキストの位置 `offset` の、マウスで押す所（ウインドウの座標）
fn point_of(
    tab: &Entity<TextTab>,
    cx: &mut VisualTestContext,
    offset: usize,
) -> gpui_kit::Point<gpui_kit::Pixels> {
    cx.update(|_, cx| tab.read(cx).pane().read(cx).point_of(offset))
        .expect("the offset is on screen")
}

/// `offset` の所で左のボタンを `clicks` 回目として押して離す（`shift` なら Shift を押しながら）
fn click_at(
    tab: &Entity<TextTab>,
    cx: &mut VisualTestContext,
    offset: usize,
    clicks: usize,
    shift: bool,
) {
    let position = point_of(tab, cx, offset);
    let modifiers = gpui_kit::Modifiers {
        shift,
        ..gpui_kit::Modifiers::default()
    };
    cx.simulate_event(gpui_kit::MouseDownEvent {
        button: gpui_kit::MouseButton::Left,
        position,
        modifiers,
        click_count: clicks,
        first_mouse: false,
    });
    cx.simulate_event(gpui_kit::MouseUpEvent {
        button: gpui_kit::MouseButton::Left,
        position,
        modifiers,
        click_count: clicks,
    });
    cx.run_until_parked();
}

fn selected(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> std::ops::Range<usize> {
    cx.update(|_, cx| tab.read(cx).selected())
}

/// クリックした所にカーソルを置く（Normal モードのまま）
#[gpui_kit::test]
fn a_click_places_the_cursor(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "one two\nthree");
    click_at(&tab, cx, 10, 1, false);
    assert_eq!(cursor(&tab, cx), 10, "{}", summary(&tab, cx));
    assert_eq!(mode(&tab, cx), ModeKind::Normal);
}

/// Normal モードで行の終わりの後ろを押すと、行の最後の文字に置く（Vim が置ける所）
#[gpui_kit::test]
fn a_click_past_the_line_end_lands_on_the_last_character(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "abc\ndef");
    click_at(&tab, cx, 3, 1, false);
    assert_eq!(cursor(&tab, cx), 2, "{}", summary(&tab, cx));
}

/// 引くと選び、Vim は Visual モードに入る
#[gpui_kit::test]
fn dragging_selects_and_enters_visual_mode(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "abcdef");
    let from = point_of(&tab, cx, 1);
    let to = point_of(&tab, cx, 4);
    cx.simulate_mouse_down(
        from,
        gpui_kit::MouseButton::Left,
        gpui_kit::Modifiers::none(),
    );
    cx.simulate_mouse_move(to, gpui_kit::MouseButton::Left, gpui_kit::Modifiers::none());
    cx.simulate_mouse_up(to, gpui_kit::MouseButton::Left, gpui_kit::Modifiers::none());
    cx.run_until_parked();
    assert_eq!(mode(&tab, cx), ModeKind::Visual, "{}", summary(&tab, cx));
    keys(cx, "d");
    // 引いた範囲（押した字から、離した字の前まで）を消す
    assert_eq!(text(&tab, cx), "aef", "{}", summary(&tab, cx));
}

/// 2 回のクリックで語を選ぶ
#[gpui_kit::test]
fn a_double_click_selects_the_word(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "one two three");
    click_at(&tab, cx, 5, 1, false);
    click_at(&tab, cx, 5, 2, false);
    assert_eq!(mode(&tab, cx), ModeKind::Visual, "{}", summary(&tab, cx));
    act(cx, gpui_kit::base::input::Copy);
    assert_eq!(clipboard(cx).as_deref(), Some("two"));
}

/// 3 回のクリックで行を選ぶ
#[gpui_kit::test]
fn a_triple_click_selects_the_line(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "one\ntwo three\nfour");
    click_at(&tab, cx, 6, 1, false);
    click_at(&tab, cx, 6, 2, false);
    click_at(&tab, cx, 6, 3, false);
    act(cx, gpui_kit::base::input::Copy);
    assert_eq!(clipboard(cx).as_deref(), Some("two three"));
}

/// Shift を押しながらのクリックで、カーソルから広げる
#[gpui_kit::test]
fn a_shift_click_extends_from_the_cursor(cx: &mut TestAppContext) {
    let (tab, cx) = open_plain(cx, "abcdef");
    click_at(&tab, cx, 1, 1, false);
    click_at(&tab, cx, 4, 1, true);
    assert_eq!(selected(&tab, cx), 1..4, "{}", summary(&tab, cx));
}

/// Insert モードでは、クリックしても Insert モードのまま、押した所に打つ
#[gpui_kit::test]
fn a_click_in_insert_mode_keeps_typing_there(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_text(cx, "abc def");
    keys(cx, "i");
    click_at(&tab, cx, 4, 1, false);
    keys(cx, "X");
    assert_eq!(text(&tab, cx), "abc Xdef", "{}", summary(&tab, cx));
    assert_eq!(mode(&tab, cx), ModeKind::Insert);
}

/// 本文の下の外まで引くと、スクロールしながら選ぶ
#[gpui_kit::test]
fn dragging_below_the_pane_scrolls(cx: &mut TestAppContext) {
    let lines = (1..=200)
        .map(|n| format!("line {n}"))
        .collect::<Vec<_>>()
        .join("\n");
    let (_, tab, cx) = open_text(cx, &lines);
    let from = point_of(&tab, cx, 0);
    let below = gpui_kit::point(from.x, from.y + gpui_kit::px(5000.0));
    cx.simulate_mouse_down(
        from,
        gpui_kit::MouseButton::Left,
        gpui_kit::Modifiers::none(),
    );
    for _ in 0..3 {
        cx.simulate_mouse_move(
            below,
            gpui_kit::MouseButton::Left,
            gpui_kit::Modifiers::none(),
        );
        cx.run_until_parked();
    }
    cx.simulate_mouse_up(
        below,
        gpui_kit::MouseButton::Left,
        gpui_kit::Modifiers::none(),
    );
    cx.run_until_parked();
    let top = cx.update(|_, cx| tab.read(cx).pane().read(cx).top());
    assert!(top.line >= 3, "{top:?} {}", summary(&tab, cx));
    assert_eq!(mode(&tab, cx), ModeKind::Visual);
}

mod background_io;
mod base_folder;
mod blink;
mod change_mark_press;
mod change_marks;
mod clipboard_keys;
mod command_line;
mod compare;
mod control_aliases;
mod cursor;
mod diff_listing;
mod edit_history;
mod editing_keys;
mod ex_commands;
mod external_change;
mod find_bar;
mod git;
mod insert_mode;
mod languages;
mod large_text;
mod leader;
#[cfg(target_os = "linux")]
mod linux_edit_keys;
mod looks;
mod markdown_lists;
mod measure_large;
mod menu;
mod multi_cursor;
mod normal_mode_selection;
mod os_notices;
mod preview;
mod read_only_entries;
mod reopen;
mod replace_mode;
mod reveal;
mod save_target;
mod saving;
mod scrolling;
mod selection_summary;
mod settings;
mod status_bar;
mod table;
mod table_menus;
mod text_copy;
mod toggles;
mod user_shortcuts;
mod vim_search;
mod vim_settings;
