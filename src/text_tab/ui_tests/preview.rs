//! Markdown のプレビュー: 切り替え（キー・`<Leader>m`・`:set preview`・メニューの Action・言語）、Markdown でない
//! タブ、セッションから戻したタブ、見出しの装い、プレビューのキー（スクロール・ホイール・`q`・使い捨てのタブの `q`・
//! 打っても変わらない）、ログ、コピー、テキストを変えないこと、プレビューの中の検索（`/` `n` `N` と検索バー）、
//! 読み直し、開く・閉じるときに見ていた所を保つこと、行とブロックの対応を裏で数えること。
//!
//! キーの意味（どのキーでどれだけ動くか）とブロックの数え方は、Core の `app::preview` のテストが確かめる。

use std::ops::Range;
use std::sync::Arc;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    Entity, Pixels, Point, ScrollDelta, ScrollEvent, TestAppContext, VisualTestContext, point, px,
};
use zz_core::app::document::{Document, DocumentEvent, KnownDisk, LanguageChoice};
use zz_core::app::find::FindEvent;
use zz_core::app::preview::blocks::{BlockLines, MAX_COUNTED_BYTES};
use zz_core::app::tabs::{Pin, Tab, TabId};
use zz_core::config::{AppConfig, KeyStyle};
use zz_core::next::ModeKind;
use zz_core::next::{Toggle, VimOption};
use zz_core::text::TextSource as _;

use super::super::TextTab;
use super::super::testing::{open_alone, open_window, selected_tab, summary, vim_config};
use super::{message, mode, open_file, text};
use crate::actions::{
    FindNext, OpenFind, OpenReplace, SelectNextOccurrence, TogglePreview, ToggleReadOnly,
};
use crate::host::memory::MemoryHost;
use crate::host::{Session, SessionTab};
use crate::test_support::{
    LogLine, act, capture_log, clipboard, keys, press, primary, set_clipboard,
};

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
    let (host, _, tab, cx) = open_file(cx, PATH, text, vim_config());
    (host, tab, cx)
}

/// Markdown のファイル（中身 `text`）を、Vim を使わないテキストのタブで開く
fn open_without_vim<'a>(
    cx: &'a mut TestAppContext,
    text: &str,
) -> (Entity<TextTab>, &'a mut VisualTestContext) {
    let config = AppConfig {
        keymap: KeyStyle::Plain,
        ..vim_config()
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

/// 見せているプレビューを読む
fn read_preview<R>(
    tab: &Entity<TextTab>,
    cx: &mut VisualTestContext,
    read: impl FnOnce(&crate::preview_pane::PreviewPane, &gpui_kit::App) -> R,
) -> R {
    cx.update(|_, cx| {
        let pane = tab.read(cx).preview_pane().expect("プレビューで見せている");
        read(pane.read(cx), cx)
    })
}

/// プレビューが数え終えた、行と対応を取ったブロックの数（数えている途中・数えないなら `None`）。実行器を進めずに読む
fn counted_blocks(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> Option<usize> {
    read_preview(tab, cx, |pane, _| pane.counted_blocks())
}

/// プレビューが覚えている埋め込みの画像の数。描いてから読む
fn remembered_images(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> usize {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.refresh();
        window.render_frame(cx);
    });
    read_preview(tab, cx, |pane, _| pane.remembered_images())
}

/// プレビューの中で選んでいる文字
fn preview_selection(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> String {
    read_preview(tab, cx, crate::preview_pane::PreviewPane::selected_text)
}

/// プレビューのブロック `ix` の頭が、見えている所の上からどれだけ下にあるかと、一覧の項目の数。送り終えるまで描いて
/// から読む
fn item_top(tab: &Entity<TextTab>, cx: &mut VisualTestContext, ix: usize) -> (Option<f32>, usize) {
    frames(cx);
    read_preview(tab, cx, |pane, cx| {
        let (top, count) = pane.item_top(ix, cx);
        (top.map(f32::from), count)
    })
}

/// 本文の画面でカーソルの行が見えている高さ（本文の上から）
fn cursor_height(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> f32 {
    frames(cx);
    cx.update(|_, cx| {
        f32::from(
            tab.read(cx)
                .pane()
                .read(cx)
                .cursor_top()
                .expect("カーソルを描いた"),
        )
    })
}

/// 使い捨てのタブ（キーの一覧。中身 `text`）を、プレビューで出す（ウインドウにはタブだけを出す）
fn open_disposable<'a>(
    cx: &'a mut TestAppContext,
    text: &str,
) -> (Entity<TextTab>, &'a mut VisualTestContext) {
    let host = Arc::new(MemoryHost::default());
    let config = vim_config();
    let markdown = crate::languages::current()
        .by_name("Markdown")
        .unwrap_or_default();
    let mut opened = super::super::Opened::disposable(text, markdown);
    let _ = opened.document.handle(
        DocumentEvent::SetOption(VimOption::Preview, Toggle::On),
        &config,
    );
    open_alone(cx, &host, opened, config)
}

/// 言語のメニューで `name` の言語にする（CSV は表で見せる）
fn choose(tab: &Entity<TextTab>, cx: &mut VisualTestContext, name: &str) {
    let language = crate::languages::current()
        .by_name(name)
        .unwrap_or_default();
    let choice = LanguageChoice::of(&language, true);
    cx.update(|window, cx| {
        tab.update(cx, |tab, cx| {
            tab.send_document(DocumentEvent::Choose(choice), window, cx);
        });
    });
    cx.run_until_parked();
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
    let (tab, cx) = open_disposable(cx, NOTES);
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
    let (_, _, tab, cx) = open_file(cx, "/w/a.txt", NOTES, vim_config());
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
    let (_, _, tab, cx) = open_file(cx, "/w/a.txt", NOTES, vim_config());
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
    let config = vim_config();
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

/// プレビューのまま言語を CSV（表）にして Markdown に戻すと、またプレビューで見せる
#[gpui_kit::test]
fn switching_the_language_to_csv_and_back_shows_the_preview_again(cx: &mut TestAppContext) {
    let (_, tab, cx) = open(cx, "a,b\nc,d\n");
    press(cx, toggle_key());
    choose(&tab, cx, "CSV");
    assert!(!previews(&tab, cx));
    assert!(tab.read_with(cx, |tab, _| tab.shows_table()));
    choose(&tab, cx, "Markdown");
    assert!(tab.read_with(cx, |tab, _| !tab.shows_table()));
    assert!(previews(&tab, cx), "{}", summary(&tab, cx));
}

// ---- 装い ----

/// プレビューの見出しは、どの段もエディタの見出しと同じ色付けのキー（`title`）の色で、少なくとも太字で描く。H1・H2
/// は下に線（テーマの枠の色）。`title` がなければ本文の色
#[gpui_kit::test]
fn headings_take_the_title_color_and_bold(cx: &mut TestAppContext) {
    use gpui_kit::component::ActiveTheme as _;
    let (_, _, cx) = open(cx, NOTES);
    cx.update(|_, cx| {
        let style = crate::preview_pane::preview_style(cx);
        let theme = cx.theme();
        let title = theme.highlight_theme.style.syntax.style("title");
        let color = title
            .and_then(|title| title.color)
            .unwrap_or(theme.foreground);
        let weight = crate::preview_pane::heading_weight(title.and_then(|title| title.font_weight));
        for level in 1..=6 {
            let heading = style.heading(level);
            assert_eq!(heading.text.color, Some(color), "H{level}");
            assert_eq!(heading.text.font_weight, Some(weight), "H{level}");
            let underlined = heading.border_widths.bottom.is_some();
            assert_eq!(underlined, level <= 2, "H{level}");
            if underlined {
                assert_eq!(heading.border_color, Some(theme.border), "H{level}");
            }
        }
        assert_eq!(style.foreground(), theme.foreground);
    });
}

/// コードブロックの色付けは、描き直しても同じものを使い（`TextView` が塗った色を覚えておけるように）、配色が
/// 変わったら作り直す
#[gpui_kit::test]
fn the_code_highlighter_is_kept_until_the_theme_changes(cx: &mut TestAppContext) {
    use zz_core::config::Appearance;
    let (_, tab, cx) = open(cx, "```rust\nfn main() {}\n```\n");
    press(cx, toggle_key());
    let made = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.refresh();
            window.render_frame(cx);
        });
        read_preview(&tab, cx, |pane, _| pane.made_code_highlighter())
            .expect("描いたのにコードブロックの色付けがない")
    };
    let apply = |appearance, cx: &mut VisualTestContext| {
        let mut config = vim_config();
        config.theme.appearance = appearance;
        cx.update(|window, cx| crate::theme::apply(&config, window, cx));
    };
    apply(Appearance::Light, cx);
    let light = made(cx);
    assert!(Arc::ptr_eq(&light, &made(cx)));
    apply(Appearance::Dark, cx);
    let dark = made(cx);
    assert!(!Arc::ptr_eq(&light, &dark));
    assert!(Arc::ptr_eq(&dark, &made(cx)));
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
    // Space は `<Leader>` なので送らない（Esc で打ちかけをやめる）
    keys(cx, "<space><escape>");
    assert_eq!(scroll_top(&tab, cx), line);
    keys(cx, "<pagedown>");
    let page = scroll_top(&tab, cx);
    assert!(page.0 > line.0 + 3, "{line:?} {page:?}");
    keys(cx, "k");
    assert!(scroll_top(&tab, cx) < page);
}

/// 窓の `position` でホイールを下へ 3 行回したあとのスクロールの位置（先頭から回す）
fn wheel_down_at(
    tab: &Entity<TextTab>,
    cx: &mut VisualTestContext,
    position: Point<Pixels>,
) -> (usize, f32) {
    keys(cx, "gg");
    assert_eq!(scroll_top(tab, cx), (0, 0.));
    cx.simulate_event(ScrollEvent {
        position,
        delta: ScrollDelta::Lines(point(0., -3.)),
        ..Default::default()
    });
    scroll_top(tab, cx)
}

/// 左右と上の余白の上でホイールを回しても、本文の上と同じだけ流れる（余白は流れる一覧の外にある。文字が大きくても）
#[gpui_kit::test]
fn the_wheel_over_the_margins_scrolls_like_over_the_text(cx: &mut TestAppContext) {
    // ウインドウにタブだけを出す（窓の上端がプレビューの上端）
    let (tab, cx) = open_disposable(cx, &long_notes(200));
    // 本文の上のホイールの 1 段は、ウインドウの行の高さ（文字の大きさで変わる）だけ流れる。余白でも同じ量にする
    // （行の高さを既定の 20 px から変えて確かめる）
    let line_height = cx.update(|window, _| {
        window.set_rem_size(px(30.));
        window.line_height()
    });
    let size = cx.update(|window, _| window.viewport_size());
    let middle = size.height / 2.;
    let over_text = wheel_down_at(&tab, cx, point(size.width / 2., middle));
    assert!(over_text > (0, 0.), "{over_text:?}");
    for margin in [
        point(px(10.), middle),
        point(size.width - px(40.), middle),
        point(size.width / 2., px(4.)),
    ] {
        assert_eq!(
            wheel_down_at(&tab, cx, margin),
            over_text,
            "{margin:?} {line_height:?}"
        );
    }
}

// ---- ログ ----

/// プレビューのキーの Event → Effect の行（`preview.handled`）: 打ったキーは trace の行にだけ書く。読み進めるキー
/// （スクロール）は debug に書かず、ほかの依頼（`q` でテキストに戻る）は、キーを書かずに依頼だけを debug に書く
#[gpui_kit::test]
fn preview_keys_are_logged_at_debug_only_without_the_key(cx: &mut TestAppContext) {
    let handled = |lines: &[LogLine], level: log::Level| -> Vec<String> {
        lines
            .iter()
            .filter(|line| line.level == level && line.text.starts_with("preview.handled "))
            .map(|line| line.text.clone())
            .collect()
    };
    let (_, tab, cx) = open(cx, &long_notes(50));
    press(cx, toggle_key());
    let scrolled = capture_log(|| keys(cx, "j"));
    assert_eq!(handled(&scrolled, log::Level::Debug), Vec::<String>::new());
    let trace = handled(&scrolled, log::Level::Trace);
    assert!(
        matches!(trace.as_slice(), [text] if text.contains("Char('j')")
            && text.ends_with("-> Handled([Scroll(Down(Line))])")),
        "{scrolled:#?}"
    );
    let left = capture_log(|| keys(cx, "q"));
    assert!(!previews(&tab, cx));
    assert_eq!(
        handled(&left, log::Level::Debug),
        ["preview.handled key -> [Leave]"]
    );
    let trace = handled(&left, log::Level::Trace);
    assert!(
        matches!(trace.as_slice(), [text] if text.contains("Char('q')")
            && text.ends_with("-> Handled([Leave])")),
        "{left:#?}"
    );
}

/// 捕まえた行のうち、debug の `preview.` の節目の行（開いた・数えた・閉じた・リンク）
fn preview_milestones(lines: &[LogLine]) -> Vec<String> {
    lines
        .iter()
        .filter(|line| {
            line.level == log::Level::Debug
                && line.text.starts_with("preview.")
                && !line.text.starts_with("preview.handled ")
        })
        .map(|line| line.text.clone())
        .collect()
}

/// プレビューの節目の行（debug）: 開いた（テキストの大きさ）・ブロックを数え終えた（数）・閉じた（閉じた操作:
/// 切り替え・プレビューのキー・言語が変わった）。本文は書かない
#[gpui_kit::test]
fn opening_counting_and_closing_the_preview_are_logged(cx: &mut TestAppContext) {
    let (_, tab, cx) = open(cx, NOTES);
    let opened = capture_log(|| {
        press(cx, toggle_key());
        cx.run_until_parked();
    });
    assert_eq!(counted_blocks(&tab, cx), Some(2));
    assert_eq!(
        preview_milestones(&opened),
        [
            format!("preview.opened bytes={}", NOTES.len()),
            "preview.blocks_counted blocks=2".to_string()
        ]
    );
    let toggled = capture_log(|| keys(cx, "<space>m"));
    assert!(!previews(&tab, cx));
    assert_eq!(preview_milestones(&toggled), ["preview.closed by=toggle"]);
    keys(cx, ":set preview<enter>");
    let set = capture_log(|| keys(cx, ":set nopreview<enter>"));
    assert_eq!(preview_milestones(&set), ["preview.closed by=toggle"]);
    press(cx, toggle_key());
    let left = capture_log(|| keys(cx, "q"));
    assert!(!previews(&tab, cx));
    assert_eq!(preview_milestones(&left), ["preview.closed by=key"]);
    // 閉じていれば、閉じない切り替え（`:set nopreview` をもう 1 度）は書かない
    let again = capture_log(|| keys(cx, ":set nopreview<enter>"));
    assert_eq!(preview_milestones(&again), Vec::<String>::new());
    press(cx, toggle_key());
    let switched = capture_log(|| choose(&tab, cx, "Rust"));
    assert!(!previews(&tab, cx));
    assert_eq!(
        preview_milestones(&switched),
        ["preview.closed by=language"]
    );
}

/// リンクを押したときの行: 開いたリンクは scheme の名前だけ、開かないリンクは `scheme=other` だけを書き、
/// リンクの先は書かない
#[gpui_kit::test]
fn clicking_a_link_logs_only_its_scheme(cx: &mut TestAppContext) {
    let opened = capture_log(|| {
        cx.update(|cx| crate::preview_pane::open_link("https://example.com/secret", cx));
    });
    assert_eq!(
        cx.opened_url().as_deref(),
        Some("https://example.com/secret")
    );
    assert_eq!(
        preview_milestones(&opened),
        ["preview.link_opened scheme=https"]
    );
    let mail = capture_log(|| {
        cx.update(|cx| crate::preview_pane::open_link("mailto:someone@example.com", cx));
    });
    assert_eq!(
        preview_milestones(&mail),
        ["preview.link_opened scheme=mailto"]
    );
    let ignored = capture_log(|| {
        cx.update(|cx| crate::preview_pane::open_link("secret/other.md", cx));
    });
    assert_eq!(
        cx.opened_url().as_deref(),
        Some("mailto:someone@example.com")
    );
    assert_eq!(
        preview_milestones(&ignored),
        ["preview.link_ignored scheme=other"]
    );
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

/// `:normal` は止めた編集で打つのをやめ、続くキー（`ye` のヤンク）を打たない。外部コマンドを通す編集（`:r !`・
/// `:%!`）は、外部コマンドを動かさない
#[gpui_kit::test]
fn normal_and_external_commands_in_the_preview_change_nothing(cx: &mut TestAppContext) {
    let (host, tab, cx) = open(cx, NOTES);
    press(cx, toggle_key());
    set_clipboard(cx, "keep");
    keys(cx, ":norm Ayes<enter>");
    assert_eq!(text(&tab, cx), NOTES);
    assert_eq!(clipboard(cx).as_deref(), Some("keep"));
    keys(cx, ":r !date<enter>");
    keys(cx, ":%!sort<enter>");
    assert_eq!(host.commands(), Vec::<String>::new());
    assert_eq!(text(&tab, cx), NOTES);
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

/// 検索のアクション（メニュー・Cmd-F）も、使い捨てのタブ（キーの一覧）でも、プレビューの中を探す。Enter・次を検索・
/// `n` `N` で一致をめぐり、下に隠した本文の選択は動かさない
#[gpui_kit::test]
fn enter_find_next_and_n_go_through_the_matches(cx: &mut TestAppContext) {
    let (tab, cx) = open_disposable(cx, NOTES);
    let before = tab.read_with(cx, |tab, _| tab.selected());
    act(cx, OpenFind);
    keys(cx, "t");
    let (total, _) = count(&tab, cx);
    assert!(total >= 3, "{total}");
    keys(cx, "<enter>");
    assert_eq!(count(&tab, cx), (total, Some(1)));
    // 検索のアクションで開いたバーは、Enter のあとも開いたまま
    assert!(tab.read_with(cx, |tab, _| tab.find().is_open()));
    act(cx, FindNext);
    assert_eq!(count(&tab, cx), (total, Some(2)));
    // Esc でバーを閉じても、`n` `N` で動ける
    keys(cx, "<esc>");
    assert!(!tab.read_with(cx, |tab, _| tab.find().is_open()));
    keys(cx, "N");
    assert_eq!(count(&tab, cx), (total, Some(1)));
    // 大文字小文字は区別しない（バーの既定）
    let found = found_text(&tab, cx).unwrap_or_default();
    assert!(found.eq_ignore_ascii_case("t"), "{found}");
    keys(cx, "n");
    assert_eq!(count(&tab, cx), (total, Some(2)));
    assert_eq!(tab.read_with(cx, |tab, _| tab.selected()), before);
    assert!(previews(&tab, cx));
}

/// 一致へ動くと、プレビューをその一致まで送る
#[gpui_kit::test]
fn moving_to_a_match_scrolls_the_preview(cx: &mut TestAppContext) {
    let notes = long_notes(200) + "The needle.\n";
    let (_, tab, cx) = open(cx, &notes);
    press(cx, toggle_key());
    frames(cx);
    assert_eq!(scroll_top(&tab, cx).0, 0);
    keys(cx, "/needle<enter>");
    frames(cx);
    let (top, _) = scroll_top(&tab, cx);
    assert!(top > 150, "{top}");
    assert_eq!(found_text(&tab, cx).as_deref(), Some("needle"));
}

/// 大きいテキスト（上流が裏で読む）でも、読み終えたら描いた文字で探し直す
#[gpui_kit::test]
fn a_large_text_is_searched_once_it_is_read(cx: &mut TestAppContext) {
    let notes = long_notes(1000);
    assert!(notes.len() > 8 * 1024);
    let (tab, cx) = open_without_vim(cx, &notes);
    act(cx, OpenFind);
    keys(cx, "Paragraph");
    press(cx, toggle_key());
    frames(cx);
    assert_eq!(count(&tab, cx).0, 1000);
}

/// `BOLD`（一致が 2 つ）をプレビューで開き（`select_all` なら、すべてを選んでから）、`/bold` と打ってから Enter
/// （一致へ移ってバーを閉じる）・`n`・`n`・`N` と打つ。打つたびの一致の数と今の一致の番号
fn go_through_bold(
    cx: &mut TestAppContext,
    select_all: bool,
) -> (Vec<(usize, Option<usize>)>, Option<String>) {
    let (_, tab, cx) = open(cx, BOLD);
    press(cx, toggle_key());
    scroll_top(&tab, cx);
    if select_all {
        press(cx, &primary("a"));
    }
    let counts = ["/bold", "<enter>", "n", "n", "N"]
        .into_iter()
        .map(|typed| {
            keys(cx, typed);
            count(&tab, cx)
        })
        .collect();
    (counts, found_text(&tab, cx))
}

/// 打つたびの一致の数と番号: 打つと 1 つ目、Enter で 2 つ目（バーは閉じる）、`n` `n` `N` でめぐる
const THROUGH_BOLD: [(usize, Option<usize>); 5] = [
    (2, Some(0)),
    (2, Some(1)),
    (2, Some(0)),
    (2, Some(1)),
    (2, Some(0)),
];

/// 何も選ばずに探すと、Enter・`n` `N` で一致をめぐる（すべてを選んでから探すときの対照）
#[gpui_kit::test]
fn enter_and_n_go_through_the_matches_without_a_selection(cx: &mut TestAppContext) {
    let (counts, found) = go_through_bold(cx, false);
    assert_eq!(counts, THROUGH_BOLD);
    assert_eq!(found.as_deref(), Some("bold"));
}

/// すべてを選んでから探しても、Enter・`n` `N` は今の一致から次の一致へ進む（選んだ所から探し直して、同じ一致に
/// 止まらない）
#[gpui_kit::test]
fn enter_and_n_go_through_the_matches_after_selecting_all(cx: &mut TestAppContext) {
    let (counts, found) = go_through_bold(cx, true);
    assert_eq!(counts, THROUGH_BOLD);
    assert_eq!(found.as_deref(), Some("bold"));
}

/// プレビューでも、`<Leader>/` で開いたバーは検索欄の Enter のあとも開いたまま（検索バーの流儀）。Enter を続けて
/// 押せば一致を送る
#[gpui_kit::test]
fn enter_after_leader_slash_keeps_the_bar_open(cx: &mut TestAppContext) {
    let (_, tab, cx) = open(cx, BOLD);
    press(cx, toggle_key());
    scroll_top(&tab, cx);
    keys(cx, "<space>/bold<enter>");
    assert!(tab.read_with(cx, |tab, _| tab.find().is_open()));
    assert_eq!(count(&tab, cx), (2, Some(1)));
    keys(cx, "<enter>");
    assert!(tab.read_with(cx, |tab, _| tab.find().is_open()));
    assert_eq!(count(&tab, cx), (2, Some(0)));
}

/// 一致を選んだら、プレビューの中で選んでいた文字の選択は消える（選んでいる所が一致に替わる）
#[gpui_kit::test]
fn choosing_a_match_clears_the_selection_in_the_preview(cx: &mut TestAppContext) {
    let (_, tab, cx) = open(cx, BOLD);
    press(cx, toggle_key());
    scroll_top(&tab, cx);
    press(cx, &primary("a"));
    assert_ne!(preview_selection(&tab, cx), "");
    keys(cx, "/bold");
    assert_eq!(preview_selection(&tab, cx), "");
}

/// `n` は、まだ何も探していなければ検索バーを開く
#[gpui_kit::test]
fn n_without_a_pattern_opens_the_find_bar(cx: &mut TestAppContext) {
    let (_, tab, cx) = open(cx, BOLD);
    press(cx, toggle_key());
    keys(cx, "n");
    assert!(tab.read_with(cx, |tab, _| tab.find().is_open()));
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

/// プレビューのまま読み直す（`:e!`）と、テキストもプレビューも新しくなり、読んだ埋め込みの画像は捨てる
#[gpui_kit::test]
fn reloading_in_the_preview_shows_the_new_text(cx: &mut TestAppContext) {
    let (host, tab, cx) = open(cx, "# Old\n\n![dot](data:image/png;base64,iVBORw0KGgo=)\n");
    press(cx, toggle_key());
    assert_eq!(remembered_images(&tab, cx), 1);
    host.write_file(PATH, "# New\n");
    keys(cx, ":e!<enter>");
    assert_eq!(text(&tab, cx), "# New\n");
    assert!(previews(&tab, cx));
    // 読んだ埋め込みの画像は捨て、行とブロックの対応は数え直す
    assert_eq!(remembered_images(&tab, cx), 0);
    assert_eq!(counted_blocks(&tab, cx), Some(1));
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
    // 本文の画面もその行を見せる
    crate::test_support::render(cx);
    let rows = cx.update(|_, cx| tab.read(cx).pane().read(cx).shown_rows());
    assert!(
        rows.iter().any(|row| row.number == Some(last + 1)),
        "{}",
        summary(&tab, cx)
    );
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

/// 行とブロックの対応が取れない（ブロックがない）ときも、開いて動かさずに閉じたら、カーソルは動かさない
#[gpui_kit::test]
fn toggling_without_scrolling_keeps_the_cursor_without_blocks(cx: &mut TestAppContext) {
    let (_, tab, cx) = open(cx, "\n\n\n\n\n");
    keys(cx, "3G");
    let before = tab.read_with(cx, |tab, _| tab.text_cursor());
    press(cx, toggle_key());
    frames(cx);
    press(cx, toggle_key());
    assert_eq!(tab.read_with(cx, |tab, _| tab.text_cursor()), before);
}

/// 開くとき、カーソルの行のブロックを、本文の画面でその行が見えていた高さくらいに見せる
#[gpui_kit::test]
fn opening_shows_the_cursor_block_at_the_height_the_line_was_seen(cx: &mut TestAppContext) {
    let (_, tab, cx) = open(cx, &long_notes(200));
    // 101 行目（`Paragraph 50.`）を画面の真ん中あたりに
    keys(cx, "101Gzz");
    let height = cursor_height(&tab, cx);
    assert!(height > 100., "{height}");
    press(cx, toggle_key());
    let (top, count) = item_top(&tab, cx, 50);
    assert_eq!(count, 200);
    let top = top.expect("ブロックが見えている");
    let line_height = cx.update(|window, _| f32::from(window.line_height()));
    assert!((top - height).abs() <= line_height, "{top} {height}");
}

/// 大きいテキスト（上流が裏で読む）でも、読み終えてから同じ所に見せる
#[gpui_kit::test]
fn opening_a_large_text_waits_until_it_is_read(cx: &mut TestAppContext) {
    let notes = long_notes(1000);
    assert!(notes.len() > 8 * 1024);
    let (_, tab, cx) = open(cx, &notes);
    keys(cx, "1501Gzt");
    let height = cursor_height(&tab, cx);
    press(cx, toggle_key());
    let (top, count) = item_top(&tab, cx, 750);
    assert_eq!(count, 1000);
    let top = top.expect("ブロックが見えている");
    let line_height = cx.update(|window, _| f32::from(window.line_height()));
    assert!((top - height).abs() <= line_height, "{top} {height}");
}

// ---- 行とブロックの対応を裏で数える ----

/// 開くとき、行とブロックの対応は画面のスレッドで数えず、裏で数える（解析は大きさの 2 乗で、大きい Markdown で
/// 画面を止める）。開いた直後はまだ数え終わっておらず、裏の仕事が済んで届いてから、開いたときの位置へ送る
#[gpui_kit::test]
fn opening_counts_the_blocks_in_the_background(cx: &mut TestAppContext) {
    let (_, tab, cx) = open(cx, &long_notes(200));
    keys(cx, "101Gzz");
    let height = cursor_height(&tab, cx);
    // 実行器を進めずに開く（テストの実行器は、進めるまで裏の仕事を動かさない）
    cx.update(|window, cx| window.press(toggle_key(), cx));
    assert!(previews(&tab, cx));
    assert_eq!(counted_blocks(&tab, cx), None);
    let (top, count) = item_top(&tab, cx, 50);
    assert_eq!((count, counted_blocks(&tab, cx)), (200, Some(200)));
    let top = top.expect("ブロックが見えている");
    let line_height = cx.update(|window, _| f32::from(window.line_height()));
    assert!((top - height).abs() <= line_height, "{top} {height}");
}

/// テキストが変わってプレビューに入れ直すときも、対応は画面のスレッドで数えず、裏で数え直す
#[gpui_kit::test]
fn a_changed_text_is_counted_again_in_the_background(cx: &mut TestAppContext) {
    let (_, tab, cx) = open(cx, &long_notes(200));
    press(cx, toggle_key());
    frames(cx);
    assert_eq!(counted_blocks(&tab, cx), Some(200));
    // 実行器を進めずに入れ直す
    cx.update(|_, cx| tab.update(cx, |tab, cx| tab.preview_text_changed(cx)));
    assert_eq!(counted_blocks(&tab, cx), None);
    cx.run_until_parked();
    assert_eq!(counted_blocks(&tab, cx), Some(200));
}

/// 大きいテキスト（[`MAX_COUNTED_BYTES`] を超える）では、行とブロックの対応を数えない。対応が分からないので、
/// プレビューを動かして閉じても、カーソルは動かさない
#[gpui_kit::test]
fn a_large_text_is_previewed_without_counting_the_blocks(cx: &mut TestAppContext) {
    // 1 つの字下げのコードブロック（ブロックが少ないので、上流の解析は大きさの 2 乗にならない）
    let mut notes = String::new();
    while notes.len() <= MAX_COUNTED_BYTES {
        notes.push_str("    code line\n");
    }
    let (_, tab, cx) = open(cx, &notes);
    keys(cx, "1001G4l");
    let before = tab.read_with(cx, |tab, _| tab.text_cursor());
    press(cx, toggle_key());
    frames(cx);
    assert_eq!(counted_blocks(&tab, cx), None);
    keys(cx, "<pagedown><pagedown>");
    frames(cx);
    assert!(scroll_top(&tab, cx) > (0, 0.));
    keys(cx, "q");
    assert!(!previews(&tab, cx));
    assert_eq!(tab.read_with(cx, |tab, _| tab.text_cursor()), before);
}

/// プレビューのブロックの数は、Core が数えるブロックの数と合う（見出し・リスト・コード・表・引用・数式・HTML・定義）
#[gpui_kit::test]
fn the_preview_blocks_match_the_blocks_counted_in_core(cx: &mut TestAppContext) {
    let notes = "# Title\n\nSome *text*\nmore.\n\n- a\n- b\n\n  nested\n\n1. one\n\n```rust\nfn x() {}\n```\n\n\
                 | a | b |\n| - | - |\n| 1 | 2 |\n\n> quote\n> more\n\n$$\nx^2\n$$\n\n<div>\nhtml\n</div>\n\n\
                 [ref]: https://example.com\n\n---\n\n    code\n\nend [ref]\n";
    let (_, tab, cx) = open(cx, notes);
    press(cx, toggle_key());
    let (_, count) = item_top(&tab, cx, 0);
    assert_eq!(count, BlockLines::of(notes).len());
}

// MARK: 打っている途中で開く

/// 読み取り専用にしたタブなら、プレビューを開いて打つモードを抜けても、`o` が入れた字下げを消さない
#[gpui_kit::test]
fn opening_the_preview_of_a_read_only_tab_keeps_its_text(cx: &mut TestAppContext) {
    let (_, tab, cx) = open(cx, "  a\n");
    keys(cx, "o");
    assert_eq!(text(&tab, cx), "  a\n  \n");
    act(cx, ToggleReadOnly);
    act(cx, TogglePreview);
    assert!(previews(&tab, cx));
    assert_eq!(text(&tab, cx), "  a\n  \n");
    act(cx, TogglePreview);
    assert_eq!(mode(&tab, cx), ModeKind::Normal);
}

/// 書けるタブなら、プレビューを開いて打つモードを抜けるときに、Esc と同じく `o` が入れた字下げを消す
#[gpui_kit::test]
fn opening_the_preview_drops_an_untouched_indent(cx: &mut TestAppContext) {
    let (_, tab, cx) = open(cx, "  a\n");
    keys(cx, "o");
    act(cx, TogglePreview);
    assert_eq!(text(&tab, cx), "  a\n\n");
}
