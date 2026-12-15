//! Markdown のプレビュー: 切り替え（キー・`<Leader>m`・`:set preview`・メニューの Action）、Markdown でないタブ、
//! セッションから戻したタブ、プレビューのキー（スクロール・`q`・使い捨てのタブの `q`・打っても変わらない）、
//! コピー、テキストを変えないこと、プレビューの中の検索（`/` `n` `N` と検索バー）、読み直し、開く・閉じるときに
//! 見ていた所を保つこと。
//!
//! プレビューそのもの（見出しの装い・画像・リンク・ブロックの数え方）は、文書の画面の `markdown_preview` の UI
//! テストと、Core の `app::preview` のテストが確かめる。

use std::ops::Range;
use std::sync::Arc;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::app::document::{Document, DocumentEvent, KnownDisk};
use zz_core::app::find::FindEvent;
use zz_core::app::tabs::{Pin, Tab, TabId};
use zz_core::config::{AppConfig, KeyStyle};
use zz_core::text::TextSource as _;
use zz_core::vim::{ModeKind, Toggle, VimOption};

use super::super::TextTab;
use super::super::testing::{open_alone, open_window, selected_tab, summary, text_pane_config};
use super::{message, open_file, text};
use crate::actions::{OpenFind, OpenReplace, SelectNextOccurrence, TogglePreview};
use crate::host::memory::MemoryHost;
use crate::host::{Session, SessionTab};
use crate::test_support::{act, clipboard, keys, press, primary, set_clipboard};

const PATH: &str = "/nonexistent/zz/a.md";
const NOTES: &str = "# Title\n\nSome *text*.\n";
const BOLD: &str = "# Title\n\nSome **bold** text.\n\nMore bold.\n";
const REFUSED: &str = "The preview does not change the text";

/// 表示の切り替えのショートカット（macOS は Ctrl-Cmd、Linux は Ctrl-Alt）
fn toggle_key() -> &'static str {
    if cfg!(target_os = "macos") {
        "ctrl-cmd-m"
    } else {
        "ctrl-alt-m"
    }
}

/// Markdown のファイル（中身 `text`）を、Vim のキーのテキストのタブで開く
fn open<'a>(
    cx: &'a mut TestAppContext,
    text: &str,
) -> (Arc<MemoryHost>, Entity<TextTab>, &'a mut VisualTestContext) {
    let (host, _, tab, cx) = open_file(cx, PATH, text, text_pane_config());
    (host, tab, cx)
}

/// Markdown のファイル（中身 `text`）を、Vim を使わないテキストのタブで開く
fn open_without_vim<'a>(
    cx: &'a mut TestAppContext,
    text: &str,
) -> (Entity<TextTab>, &'a mut VisualTestContext) {
    let config = AppConfig {
        keymap: KeyStyle::Plain,
        ..text_pane_config()
    };
    let (_, _, tab, cx) = open_file(cx, PATH, text, config);
    (tab, cx)
}

fn previews(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> bool {
    tab.read_with(cx, |tab, _| tab.shows_preview())
}

/// プレビューのスクロールの位置（どのブロックの何 px 下から見せているか）。描いてから読む
fn scroll_top(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> (usize, f32) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.render_frame(cx);
        let pane = tab.read(cx).preview_pane().expect("プレビューで見せている");
        let top = pane.read(cx).scroll_top(cx);
        (top.item_ix, f32::from(top.offset_in_item))
    })
}

/// 次のフレームの仕事を動かしてから描くのを、数フレーム繰り返す（プレビューを開いたときの位置へ送るのは、裏で数える
/// 行とブロックの対応が届き、一覧を配置したあと）
fn frames(cx: &mut VisualTestContext) {
    for _ in 0..4 {
        cx.update(|window, cx| {
            window.simulate_next_frame(cx);
            window.render_frame(cx);
        });
        cx.run_until_parked();
    }
}

/// 描くカーソルの行（0 始まり）
fn cursor_line(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> usize {
    tab.read_with(cx, |tab, _| {
        let text = zz_core::text::RopeText::new(&tab.text());
        text.line_of(tab.text_cursor())
    })
}

/// 検索バーの一致の数と今の一致の番号
fn count(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> (usize, Option<usize>) {
    tab.read_with(cx, |tab, _| {
        let machine = tab.find().machine();
        (machine.matches().len(), machine.current())
    })
}

/// プレビューの今の一致の、描いた文字
fn found_text(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> Option<String> {
    cx.update(|_, cx| {
        let pane = tab.read(cx).preview_pane().expect("プレビューで見せている");
        pane.read(cx).found_text(cx)
    })
}

/// 長い Markdown（段落が `count` 個）
fn long_notes(count: usize) -> String {
    (0..count)
        .map(|n| ["Paragraph ", &n.to_string(), ".\n\n"].concat())
        .collect()
}

// ---- 切り替え ----

#[gpui_kit::test]
fn the_toggle_key_switches_a_markdown_tab_to_the_preview_and_back(cx: &mut TestAppContext) {
    let (_, tab, cx) = open(cx, NOTES);
    assert!(!previews(&tab, cx));
    press(cx, toggle_key());
    assert!(previews(&tab, cx), "{}", summary(&tab, cx));
    press(cx, toggle_key());
    assert!(!previews(&tab, cx));
}

/// メニュー・パレットの Action
#[gpui_kit::test]
fn the_toggle_action_switches_to_the_preview(cx: &mut TestAppContext) {
    let (_, tab, cx) = open(cx, NOTES);
    act(cx, TogglePreview);
    assert!(previews(&tab, cx), "{}", summary(&tab, cx));
    act(cx, TogglePreview);
    assert!(!previews(&tab, cx));
}

/// `<Leader>m` はプレビューの中でもテキストと同じ
#[gpui_kit::test]
fn leader_m_switches_to_the_preview_and_back(cx: &mut TestAppContext) {
    let (_, tab, cx) = open(cx, NOTES);
    keys(cx, "<space>m");
    assert!(previews(&tab, cx), "{}", summary(&tab, cx));
    keys(cx, "<space>m");
    assert!(!previews(&tab, cx));
}

/// `:set preview` で開き、プレビューの中で `:` を打って `:set nopreview` で戻る
#[gpui_kit::test]
fn set_preview_switches_and_the_command_line_works_in_the_preview(cx: &mut TestAppContext) {
    let (_, tab, cx) = open(cx, NOTES);
    keys(cx, ":set preview<enter>");
    assert!(previews(&tab, cx), "{}", summary(&tab, cx));
    keys(cx, ":set nopreview<enter>");
    assert!(!previews(&tab, cx), "{}", summary(&tab, cx));
}

#[gpui_kit::test]
fn q_goes_back_to_the_text(cx: &mut TestAppContext) {
    let (_, tab, cx) = open(cx, NOTES);
    press(cx, toggle_key());
    keys(cx, "q");
    assert!(!previews(&tab, cx));
}

/// 使い捨てのタブ（キーの一覧）は、プレビューの `q` でテキストに戻らず、閉じるよう頼む
#[gpui_kit::test]
fn q_closes_a_disposable_tab_in_the_preview(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let config = text_pane_config();
    let markdown = crate::languages::current()
        .by_name("Markdown")
        .unwrap_or_default();
    let mut opened = super::super::Opened::disposable(NOTES, markdown);
    let _ = opened.document.handle(
        DocumentEvent::SetOption(VimOption::Preview, Toggle::On),
        &config,
    );
    let (tab, cx) = open_alone(cx, &host, opened, config);
    assert!(previews(&tab, cx), "{}", summary(&tab, cx));
    assert!(tab.read_with(cx, |tab, _| tab.is_disposable()));
    let closed = std::rc::Rc::new(std::cell::Cell::new(false));
    let _subscription = cx.update(|_, cx| {
        let closed = closed.clone();
        cx.subscribe(&tab, move |_, event: &super::super::TextTabEvent, _| {
            if matches!(event, super::super::TextTabEvent::CloseRequested) {
                closed.set(true);
            }
        })
    });
    keys(cx, "q");
    assert!(closed.get(), "{}", summary(&tab, cx));
    assert!(previews(&tab, cx), "テキストには戻らない");
}

/// Markdown でないタブでは、切り替えずに知らせる（メニューとパレットには出しているので）
#[gpui_kit::test]
fn a_tab_that_is_not_markdown_only_tells(cx: &mut TestAppContext) {
    let (_, _, tab, cx) = open_file(cx, "/w/a.txt", NOTES, text_pane_config());
    act(cx, TogglePreview);
    assert!(!previews(&tab, cx));
    assert_eq!(
        message(&tab, cx).as_deref(),
        Some("Only Markdown files can be previewed")
    );
}

/// `:set preview` も、Markdown でないタブでは知らせるだけ
#[gpui_kit::test]
fn set_preview_in_a_tab_that_is_not_markdown_only_tells(cx: &mut TestAppContext) {
    let (_, _, tab, cx) = open_file(cx, "/w/a.txt", NOTES, text_pane_config());
    keys(cx, ":set preview<enter>");
    assert!(!previews(&tab, cx));
    assert_eq!(
        message(&tab, cx).as_deref(),
        Some("Only Markdown files can be previewed")
    );
}

/// プレビューで見せていたタブを残したセッションは、テキストのタブのプレビューで戻る
#[gpui_kit::test]
fn a_tab_kept_in_the_preview_comes_back_in_a_text_tab_in_the_preview(cx: &mut TestAppContext) {
    let path = std::path::PathBuf::from(PATH);
    let decoded = zz_core::encoding::decode(NOTES.as_bytes()).unwrap();
    let language = crate::languages::detect(&path, NOTES);
    let config = text_pane_config();
    let mut document = Document::from_file(path, &decoded, language, KnownDisk::Unknown);
    let _ = document.handle(
        DocumentEvent::SetOption(VimOption::Preview, Toggle::On),
        &config,
    );
    let session = Session {
        tabs: vec![SessionTab {
            tab: Tab {
                id: TabId::new(1),
                pin: Pin::Unpinned,
            },
            snapshot: document.snapshot(),
            text: None,
            cursor: 0,
            top_line: 0,
        }],
        selected: Some(TabId::new(1)),
        save_temporaries: Vec::new(),
    };
    let host = Arc::new(MemoryHost::default().with_file(PATH, NOTES));
    let (workspace, cx) = open_window(cx, &host, Some(session), config);
    let tab = selected_tab(&workspace, cx);
    assert!(previews(&tab, cx), "{}", summary(&tab, cx));
    assert_eq!(text(&tab, cx), NOTES);
}

// ---- プレビューのキー ----

/// プレビューでは、打ってもテキストは変わらない
#[gpui_kit::test]
fn typing_in_the_preview_does_not_change_the_text(cx: &mut TestAppContext) {
    let (_, tab, cx) = open(cx, NOTES);
    press(cx, toggle_key());
    keys(cx, "ddixyz<esc>x");
    assert_eq!(text(&tab, cx), NOTES);
    assert!(previews(&tab, cx));
}

/// Vim を使わないときも、打った文字でテキストは変わらず、`q` で戻る
#[gpui_kit::test]
fn typing_without_vim_in_the_preview_does_not_change_the_text(cx: &mut TestAppContext) {
    let (tab, cx) = open_without_vim(cx, NOTES);
    press(cx, toggle_key());
    keys(cx, "abc<enter><backspace>");
    assert_eq!(text(&tab, cx), NOTES);
    keys(cx, "q");
    assert!(!previews(&tab, cx));
}

#[gpui_kit::test]
fn keys_scroll_the_preview(cx: &mut TestAppContext) {
    let (_, tab, cx) = open(cx, &long_notes(200));
    press(cx, toggle_key());
    assert_eq!(scroll_top(&tab, cx), (0, 0.));
    keys(cx, "G");
    let bottom = scroll_top(&tab, cx);
    assert!(bottom.0 > 100, "{bottom:?}");
    keys(cx, "gg");
    assert_eq!(scroll_top(&tab, cx), (0, 0.));
    keys(cx, "j");
    let line = scroll_top(&tab, cx);
    assert!(line > (0, 0.), "{line:?}");
    keys(cx, "<pagedown>");
    let page = scroll_top(&tab, cx);
    assert!(page.0 > line.0 + 3, "{line:?} {page:?}");
}

// ---- コピーとテキストを変えないこと ----

/// コピーとすべてを選ぶは、プレビューの文字に当たる（下に隠した本文には当たらない）
#[gpui_kit::test]
fn copy_takes_the_previewed_text(cx: &mut TestAppContext) {
    let (_, tab, cx) = open(cx, NOTES);
    press(cx, toggle_key());
    scroll_top(&tab, cx);
    press(cx, &primary("a"));
    press(cx, &primary("c"));
    let copied = clipboard(cx).unwrap_or_default();
    assert!(copied.contains("Title"), "{copied:?}");
    assert!(!copied.contains('#'), "{copied:?}");
}

/// 貼り付けはテキストを変えず、知らせる（クリップボードも変えない）
#[gpui_kit::test]
fn pasting_in_the_preview_does_not_change_the_text(cx: &mut TestAppContext) {
    let (_, tab, cx) = open(cx, NOTES);
    press(cx, toggle_key());
    set_clipboard(cx, "pasted");
    act(cx, gpui_kit::base::input::Paste);
    assert_eq!(message(&tab, cx).as_deref(), Some(REFUSED));
    assert_eq!(text(&tab, cx), NOTES);
}

/// 切り取りはテキストを変えず、知らせる（クリップボードも変えない）
#[gpui_kit::test]
fn cutting_in_the_preview_does_not_change_the_text(cx: &mut TestAppContext) {
    let (_, tab, cx) = open(cx, NOTES);
    press(cx, toggle_key());
    set_clipboard(cx, "kept");
    act(cx, gpui_kit::base::input::Cut);
    assert_eq!(message(&tab, cx).as_deref(), Some(REFUSED));
    assert_eq!(text(&tab, cx), NOTES);
    assert_eq!(clipboard(cx).as_deref(), Some("kept"));
}

/// 元に戻すは、プレビューの間はテキストを変えない
#[gpui_kit::test]
fn undo_in_the_preview_does_not_change_the_text(cx: &mut TestAppContext) {
    let (_, tab, cx) = open(cx, NOTES);
    keys(cx, "x");
    let edited = text(&tab, cx);
    assert_ne!(edited, NOTES);
    press(cx, toggle_key());
    act(cx, gpui_kit::base::input::Undo);
    assert_eq!(text(&tab, cx), edited);
    assert_eq!(message(&tab, cx).as_deref(), Some(REFUSED));
}

/// Ex コマンドの編集（`:s`・`:%d`）も止め、レジスタ（クリップボード）も変えない
#[gpui_kit::test]
fn ex_edits_in_the_preview_change_neither_the_text_nor_the_registers(cx: &mut TestAppContext) {
    let (_, tab, cx) = open(cx, NOTES);
    press(cx, toggle_key());
    set_clipboard(cx, "keep");
    keys(cx, ":s/Title/Name/<enter>");
    assert_eq!(text(&tab, cx), NOTES);
    keys(cx, ":%d<enter>");
    assert_eq!(text(&tab, cx), NOTES);
    assert_eq!(clipboard(cx).as_deref(), Some("keep"));
    assert_eq!(message(&tab, cx).as_deref(), Some(REFUSED));
    // 止めたあとも、プレビューのキーが効く（コマンドラインに取り残されない）
    assert!(previews(&tab, cx));
    keys(cx, "q");
    assert!(!previews(&tab, cx));
}

/// 「次の同じ語を選ぶ」は、隠した本文の選択を動かさず、テキストに戻る道を知らせる
#[gpui_kit::test]
fn select_next_occurrence_in_the_preview_only_tells(cx: &mut TestAppContext) {
    let (tab, cx) = open_without_vim(cx, "word word\n");
    press(cx, toggle_key());
    let before = tab.read_with(cx, |tab, _| tab.selected());
    act(cx, SelectNextOccurrence);
    assert_eq!(tab.read_with(cx, |tab, _| tab.selected()), before);
    assert_eq!(
        message(&tab, cx).as_deref(),
        Some("Find works in the text: press q to leave the preview")
    );
}

// ---- 検索 ----

/// プレビューの `/` は検索バーを開き、描いた文字（`**bold**` は `bold`）を探す
#[gpui_kit::test]
fn slash_opens_the_find_bar_and_finds_the_rendered_text(cx: &mut TestAppContext) {
    let (_, tab, cx) = open(cx, BOLD);
    press(cx, toggle_key());
    keys(cx, "/");
    assert!(tab.read_with(cx, |tab, _| tab.find().is_open()));
    assert!(previews(&tab, cx));
    keys(cx, "bold");
    assert_eq!(count(&tab, cx), (2, Some(0)));
    assert_eq!(found_text(&tab, cx).as_deref(), Some("bold"));
    // 描いていない印は見つからない
    keys(cx, "<bs><bs><bs><bs>**bold");
    assert_eq!(count(&tab, cx), (0, None));
    assert_eq!(text(&tab, cx), BOLD);
}

/// `/` で開いたバーは、検索欄の Enter で一致へ移ってから閉じ、フォーカスを本文に戻す（Vim の `/` の流儀）。続けて
/// 打つ `n` `N` は検索語に入らず、一致を送る
#[gpui_kit::test]
fn enter_after_slash_closes_the_bar_and_n_moves_on(cx: &mut TestAppContext) {
    let (_, tab, cx) = open(cx, BOLD);
    press(cx, toggle_key());
    scroll_top(&tab, cx);
    keys(cx, "/bold<enter>");
    assert!(!tab.read_with(cx, |tab, _| tab.find().is_open()));
    assert_eq!(count(&tab, cx), (2, Some(1)));
    keys(cx, "n");
    assert_eq!(
        tab.read_with(cx, |tab, _| tab.find().pattern().to_string()),
        "bold"
    );
    assert_eq!(count(&tab, cx), (2, Some(0)));
    keys(cx, "N");
    assert_eq!(count(&tab, cx), (2, Some(1)));
    assert!(previews(&tab, cx));
}

/// 置換のバーは開くが、置き換えは断って知らせる
#[gpui_kit::test]
fn replacing_in_the_preview_is_refused(cx: &mut TestAppContext) {
    let (_, tab, cx) = open(cx, NOTES);
    press(cx, toggle_key());
    act(cx, OpenReplace);
    assert!(tab.read_with(cx, |tab, _| tab.find().is_open()));
    keys(cx, "Title");
    keys(cx, "<tab>Name<enter>");
    assert_eq!(text(&tab, cx), NOTES);
    assert_eq!(message(&tab, cx).as_deref(), Some(REFUSED));
    crate::test_support::click(cx, "replace-all");
    assert_eq!(text(&tab, cx), NOTES);
}

/// 検索バーで Vim の `/` を打っている途中にプレビューにしたら（メニュー・パレット・ショートカット）、Vim の検索を
/// 取り消して、ふつうの検索バーとして描いた文字を探す: Vim は `/` を打つ前の所の Normal モードに戻る。バーの Enter
/// は描いた文字の一致を選んで開いたまま。Esc でバーを閉じたら、ステータスバーにコマンドラインは出ず、プレビューの
/// キーが効く
#[gpui_kit::test]
fn switching_to_the_preview_while_typing_a_search_cancels_the_search(cx: &mut TestAppContext) {
    let (_, tab, cx) = open(cx, BOLD);
    keys(cx, "/bold");
    assert_eq!(
        tab.read_with(cx, |tab, _| tab.mode()),
        ModeKind::CommandLine
    );
    assert_ne!(tab.read_with(cx, |tab, _| tab.text_cursor()), 0);
    act(cx, TogglePreview);
    assert!(previews(&tab, cx), "{}", summary(&tab, cx));
    assert!(!tab.read_with(cx, |tab, _| tab.find().types_vim_search()));
    assert_eq!(
        tab.read_with(cx, |tab, _| (tab.mode(), tab.text_cursor())),
        (ModeKind::Normal, 0),
        "{}",
        summary(&tab, cx)
    );
    keys(cx, "<enter>");
    assert!(tab.read_with(cx, |tab, _| tab.find().is_open()));
    assert_eq!(found_text(&tab, cx).as_deref(), Some("bold"));
    keys(cx, "<esc>");
    assert!(!tab.read_with(cx, |tab, _| tab.find().is_open()));
    let status = tab.read_with(cx, |tab, cx| tab.status_line(cx).0);
    assert_eq!(status, "");
    keys(cx, "q");
    assert!(!previews(&tab, cx), "{}", summary(&tab, cx));
    assert_eq!(text(&tab, cx), BOLD);
}

/// プレビューにしても開いていた検索バーは閉じず、描いた文字で探し直す。テキストに戻ると、テキストで探し直す
#[gpui_kit::test]
fn the_find_bar_stays_open_across_the_preview(cx: &mut TestAppContext) {
    let (tab, cx) = open_without_vim(cx, "**a** **a**\n");
    act(cx, OpenFind);
    keys(cx, "**a");
    assert_eq!(count(&tab, cx).0, 2);
    press(cx, toggle_key());
    assert!(previews(&tab, cx));
    assert!(tab.read_with(cx, |tab, _| tab.find().is_open()));
    assert_eq!(count(&tab, cx).0, 0);
    press(cx, toggle_key());
    assert!(!previews(&tab, cx));
    assert_eq!(count(&tab, cx).0, 2);
}

/// ルーラーに渡した一致のマークの範囲
fn ruler(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> Vec<Range<usize>> {
    cx.run_until_parked();
    cx.update(|_, cx| tab.read(cx).pane().read(cx).ruler_matches().to_vec())
}

/// プレビューで探した一致（描いた文字の位置）は、テキストのルーラーに出さない。プレビューでバーを閉じたら、
/// テキストのルーラーのマークも消す
#[gpui_kit::test]
fn the_preview_matches_stay_off_the_ruler(cx: &mut TestAppContext) {
    let (_, tab, cx) = open(cx, "# Title\n\nSome *text* text.\n");
    act(cx, OpenFind);
    keys(cx, "text");
    let in_text = tab.read_with(cx, |tab, _| tab.find().machine().matches().to_vec());
    assert_eq!(ruler(&tab, cx), in_text);
    act(cx, TogglePreview);
    cx.run_until_parked();
    assert!(previews(&tab, cx), "{}", summary(&tab, cx));
    let in_preview = tab.read_with(cx, |tab, _| tab.find().machine().matches().to_vec());
    assert_ne!(in_preview, in_text);
    assert_eq!(ruler(&tab, cx), in_text);
    tab.update_in(cx, |tab, window, cx| {
        tab.send_find(FindEvent::Hide, window, cx);
    });
    assert_eq!(ruler(&tab, cx), Vec::<Range<usize>>::new());
}

// ---- 読み直し ----

/// プレビューのまま読み直す（`:e!`）と、テキストもプレビューも新しくなる
#[gpui_kit::test]
fn reloading_in_the_preview_shows_the_new_text(cx: &mut TestAppContext) {
    let (host, tab, cx) = open(cx, "# Old\n");
    press(cx, toggle_key());
    host.write_file(PATH, "# New\n");
    keys(cx, ":e!<enter>");
    assert_eq!(text(&tab, cx), "# New\n");
    assert!(previews(&tab, cx));
    press(cx, &primary("a"));
    press(cx, &primary("c"));
    assert_eq!(clipboard(cx).as_deref(), Some("New"));
}

// ---- 見ていた所を保つ ----

/// 閉じるとき、プレビューを末尾まで送っていたら最後の行に、先頭なら先頭の行にカーソルを置く（Vim のカーソルも）
#[gpui_kit::test]
fn closing_at_the_bottom_or_the_top_moves_the_cursor_there(cx: &mut TestAppContext) {
    let notes = long_notes(200);
    let last = notes.lines().count() - 1;
    let (_, tab, cx) = open(cx, &notes);
    press(cx, toggle_key());
    frames(cx);
    keys(cx, "G");
    frames(cx);
    keys(cx, "q");
    assert!(!previews(&tab, cx));
    assert_eq!(cursor_line(&tab, cx), last, "{}", summary(&tab, cx));
    // Vim も同じ行にいる
    keys(cx, "k");
    assert_eq!(cursor_line(&tab, cx), last - 1);
    keys(cx, "<space>m");
    frames(cx);
    keys(cx, "gg");
    frames(cx);
    // `:set nopreview` で閉じても同じ
    keys(cx, ":set nopreview<enter>");
    assert!(!previews(&tab, cx));
    assert_eq!(cursor_line(&tab, cx), 0);
}

/// 途中まで送って閉じると、見えている所の上端のブロックの行にカーソルを置く
#[gpui_kit::test]
fn closing_in_the_middle_moves_the_cursor_to_the_top_block(cx: &mut TestAppContext) {
    let (tab, cx) = open_without_vim(cx, &long_notes(200));
    press(cx, toggle_key());
    frames(cx);
    keys(cx, "<pagedown><pagedown><pagedown><pagedown>");
    let (block, _) = scroll_top(&tab, cx);
    assert!(block > 10, "{block}");
    keys(cx, "q");
    let line = cursor_line(&tab, cx);
    // `Paragraph n.` は 2n 行目、その下の空行は 2n + 1 行目
    assert!(
        (2 * block..=2 * block + 1).contains(&line),
        "{block} {line}"
    );
}

/// 開いて動かさずに閉じたら、カーソルは動かさない
#[gpui_kit::test]
fn toggling_without_scrolling_keeps_the_cursor(cx: &mut TestAppContext) {
    let (_, tab, cx) = open(cx, &long_notes(200));
    keys(cx, "151G4l");
    let before = tab.read_with(cx, |tab, _| tab.text_cursor());
    press(cx, toggle_key());
    frames(cx);
    press(cx, toggle_key());
    assert_eq!(tab.read_with(cx, |tab, _| tab.text_cursor()), before);
}
