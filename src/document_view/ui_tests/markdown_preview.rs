//! Markdown のプレビュー: 切り替え（キー・`<Leader>m`・`:set preview`・メニューの Action）、Markdown でないタブ、
//! プレビューのキー（スクロール・`q`・打っても変わらない）、コピー、キーの一覧のような使い捨てのタブ、
//! 開く・閉じるときに見ていた所を保つこと、プレビューの中の検索（`/` `n` `N` と検索バー）。
//!
//! キーの意味（どのキーでどれだけ動くか）は `zz_core::app::preview` のテスト。プレビューのキーガイド（`?`・F1・
//! `g` の待ち）は `key_guide` の UI テスト。

use std::sync::Arc;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    Entity, Pixels, Point, ScrollDelta, ScrollEvent, TestAppContext, VisualTestContext, point, px,
};
use zz_core::app::document::{DocumentEvent, LanguageChoice};
use zz_core::app::preview::blocks::MAX_COUNTED_BYTES;
use zz_core::vim::{Toggle, VimOption};

use super::super::DocumentView;
use super::{count_close_requests, message, open, open_in, show, text, without_vim};
use crate::actions::{FindNext, OpenFind, OpenReplace, TogglePreview};
use crate::host::memory::MemoryHost;
use crate::test_support::{
    LogLine, act, capture_log, clipboard, keys, press, primary, set_clipboard,
};
use zz_core::text::TextSource as _;

const NOTES: &str = "# Title\n\nSome *text*.\n";

/// 表示の切り替えのショートカット（macOS は Ctrl-Cmd、Linux は Ctrl-Alt）
fn toggle_key() -> &'static str {
    if cfg!(target_os = "macos") {
        "ctrl-cmd-m"
    } else {
        "ctrl-alt-m"
    }
}

fn previews(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> bool {
    view.read_with(cx, |view, _| view.shows_preview())
}

/// プレビューのスクロールの位置（どのブロックの何 px 下から見せているか）。描いてから読む
fn scroll_top(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> (usize, f32) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.render_frame(cx);
        let super::super::Body::Preview(pane) = &view.read(cx).body else {
            unreachable!("プレビューで見せていない");
        };
        let top = pane.read(cx).scroll_top(cx);
        (top.item_ix, f32::from(top.offset_in_item))
    })
}

/// プレビューが覚えている埋め込みの画像の数。描いてから読む
fn remembered_images(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> usize {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.refresh();
        window.render_frame(cx);
        let super::super::Body::Preview(pane) = &view.read(cx).body else {
            unreachable!("プレビューで見せていない");
        };
        pane.read(cx).remembered_images()
    })
}

/// 長い Markdown（段落が `count` 個）
fn long_notes(count: usize) -> String {
    (0..count)
        .map(|n| ["Paragraph ", &n.to_string(), ".\n\n"].concat())
        .collect()
}

#[gpui_kit::test]
fn the_toggle_key_switches_a_markdown_tab_to_the_preview_and_back(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.md", NOTES, |_| {});
    assert!(!previews(&view, cx));
    press(cx, toggle_key());
    assert!(previews(&view, cx));
    press(cx, toggle_key());
    assert!(!previews(&view, cx));
    // メニュー・パレットの Action も同じ
    act(cx, TogglePreview);
    assert!(previews(&view, cx));
}

/// プレビューの見出しは、どの段もエディタの見出しと同じ色付けのキー（`title`）の色で、少なくとも太字で描く。H1・H2 は下に線（本文の色・
/// 上流の既定のセミボールドのままにしない）。`title` がなければ本文の色
#[gpui_kit::test]
fn headings_take_the_title_color_and_bold(cx: &mut TestAppContext) {
    use gpui_kit::component::ActiveTheme as _;
    let (_view, cx) = open(cx, "a.md", NOTES, |_| {});
    cx.update(|_, cx| {
        let style = super::super::preview::preview_style(cx);
        let theme = cx.theme();
        let title = theme.highlight_theme.style.syntax.style("title");
        let color = title
            .and_then(|title| title.color)
            .unwrap_or(theme.foreground);
        let weight =
            super::super::preview::heading_weight(title.and_then(|title| title.font_weight));
        for level in 1..=6 {
            let heading = style.heading(level);
            assert_eq!(heading.text.color, Some(color), "H{level}");
            assert_eq!(heading.text.font_weight, Some(weight), "H{level}");
            // H1・H2 だけ、下にテーマの枠の色の線
            let underlined = heading.border_widths.bottom.is_some();
            assert_eq!(underlined, level <= 2, "H{level}");
            if underlined {
                assert_eq!(heading.border_color, Some(theme.border), "H{level}");
            }
        }
        assert_eq!(style.foreground(), theme.foreground);
    });
}

/// Markdown でないタブでは、切り替えずに知らせる（メニューとパレットには出しているので）
#[gpui_kit::test]
fn a_tab_that_is_not_markdown_only_tells(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", NOTES, |_| {});
    act(cx, TogglePreview);
    assert!(!previews(&view, cx));
    assert_eq!(
        message(&view, cx),
        ("Only Markdown files can be previewed".to_string(), true)
    );
    keys(cx, ":set preview<enter>");
    assert!(!previews(&view, cx));
    assert_eq!(
        message(&view, cx),
        ("Only Markdown files can be previewed".to_string(), true)
    );
}

#[gpui_kit::test]
fn leader_m_and_set_preview_switch_and_q_goes_back_to_the_text(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.md", NOTES, |_| {});
    keys(cx, "<space>m");
    assert!(previews(&view, cx));
    // プレビューの中でも `<Leader>` はテキストと同じ
    keys(cx, "<space>m");
    assert!(!previews(&view, cx));
    keys(cx, "<space>m");
    assert!(previews(&view, cx));
    keys(cx, "q");
    assert!(!previews(&view, cx));
    keys(cx, ":set preview<enter>");
    assert!(previews(&view, cx));
    // プレビューの中でも `:` でコマンドラインを開ける
    keys(cx, ":set nopreview<enter>");
    assert!(!previews(&view, cx));
}

/// プレビューでは打ってもテキストは変わらない（Vim のキーも、Vim を使わないときの文字も）
#[gpui_kit::test]
fn typing_in_the_preview_does_not_change_the_text(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.md", NOTES, |_| {});
    press(cx, toggle_key());
    keys(cx, "ddixyz<esc>x");
    assert_eq!(text(&view, cx), NOTES);
    assert!(previews(&view, cx));
    let (view, cx) = open(cx, "a.md", NOTES, without_vim);
    press(cx, toggle_key());
    keys(cx, "abc<enter><backspace>");
    assert_eq!(text(&view, cx), NOTES);
    // Vim を使わないときも、`q` で戻る
    keys(cx, "q");
    assert!(!previews(&view, cx));
}

#[gpui_kit::test]
fn keys_scroll_the_preview(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.md", &long_notes(200), |_| {});
    press(cx, toggle_key());
    assert_eq!(scroll_top(&view, cx), (0, 0.));
    keys(cx, "G");
    let bottom = scroll_top(&view, cx);
    assert!(bottom.0 > 100, "{bottom:?}");
    keys(cx, "gg");
    assert_eq!(scroll_top(&view, cx), (0, 0.));
    keys(cx, "j");
    let line = scroll_top(&view, cx);
    assert!(line > (0, 0.), "{line:?}");
    // Space は `<Leader>` なので送らない（Esc で打ちかけをやめる）
    keys(cx, "<space><escape>");
    assert_eq!(scroll_top(&view, cx), line);
    keys(cx, "<pagedown>");
    let page = scroll_top(&view, cx);
    assert!(page.0 > line.0 + 3, "{line:?} {page:?}");
    keys(cx, "k");
    assert!(scroll_top(&view, cx) < page);
}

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
    let (view, cx) = open(cx, "a.md", &long_notes(50), |_| {});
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
    assert!(!previews(&view, cx));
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
    let (view, cx) = open(cx, "a.md", NOTES, |_| {});
    let opened = capture_log(|| {
        press(cx, toggle_key());
        cx.run_until_parked();
    });
    assert_eq!(counted_blocks(&view, cx), Some(2));
    assert_eq!(
        preview_milestones(&opened),
        [
            format!("preview.opened bytes={}", NOTES.len()),
            "preview.blocks_counted blocks=2".to_string()
        ]
    );
    let toggled = capture_log(|| keys(cx, "<space>m"));
    assert!(!previews(&view, cx));
    assert_eq!(preview_milestones(&toggled), ["preview.closed by=toggle"]);
    keys(cx, ":set preview<enter>");
    let set = capture_log(|| keys(cx, ":set nopreview<enter>"));
    assert_eq!(preview_milestones(&set), ["preview.closed by=toggle"]);
    press(cx, toggle_key());
    let left = capture_log(|| keys(cx, "q"));
    assert!(!previews(&view, cx));
    assert_eq!(preview_milestones(&left), ["preview.closed by=key"]);
    // 閉じていれば、閉じない切り替え（`:set nopreview` をもう 1 度）は書かない
    let again = capture_log(|| keys(cx, ":set nopreview<enter>"));
    assert_eq!(preview_milestones(&again), Vec::<String>::new());
    press(cx, toggle_key());
    let switched = capture_log(|| choose(&view, cx, "Rust"));
    assert!(!previews(&view, cx));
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
        cx.update(|cx| super::super::preview::open_link("https://example.com/secret", cx));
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
        cx.update(|cx| super::super::preview::open_link("mailto:someone@example.com", cx));
    });
    assert_eq!(
        preview_milestones(&mail),
        ["preview.link_opened scheme=mailto"]
    );
    let ignored = capture_log(|| {
        cx.update(|cx| super::super::preview::open_link("secret/other.md", cx));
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

/// 窓の `position` でホイールを下へ 3 行回したあとのスクロールの位置（先頭から回す）
fn wheel_down_at(
    view: &Entity<DocumentView>,
    cx: &mut VisualTestContext,
    position: Point<Pixels>,
) -> (usize, f32) {
    keys(cx, "gg");
    assert_eq!(scroll_top(view, cx), (0, 0.));
    cx.simulate_event(ScrollEvent {
        position,
        delta: ScrollDelta::Lines(point(0., -3.)),
        ..Default::default()
    });
    scroll_top(view, cx)
}

/// 左右と上の余白の上でホイールを回しても、本文の上と同じだけ流れる（余白は流れる一覧の外にある。文字が大きくても）
#[gpui_kit::test]
fn the_wheel_over_the_margins_scrolls_like_over_the_text(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.md", &long_notes(200), |_| {});
    press(cx, toggle_key());
    // 本文の上のホイールの 1 段は、ウインドウの行の高さ（文字の大きさで変わる）だけ流れる。余白でも同じ量にする
    // （行の高さを既定の 20 px から変えて確かめる）
    let line_height = cx.update(|window, _| {
        window.set_rem_size(px(30.));
        window.line_height()
    });
    let size = cx.update(|window, _| window.viewport_size());
    let middle = size.height / 2.;
    let over_text = wheel_down_at(&view, cx, point(size.width / 2., middle));
    assert!(over_text > (0, 0.), "{over_text:?}");
    for margin in [
        point(px(10.), middle),
        point(size.width - px(40.), middle),
        point(size.width / 2., px(4.)),
    ] {
        assert_eq!(
            wheel_down_at(&view, cx, margin),
            over_text,
            "{margin:?} {line_height:?}"
        );
    }
}

/// コピーとすべてを選ぶは、プレビューの文字に当たる（下に隠したエディタのテキストには当たらない）
#[gpui_kit::test]
fn copy_takes_the_previewed_text(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.md", NOTES, |_| {});
    press(cx, toggle_key());
    scroll_top(&view, cx);
    press(cx, &primary("a"));
    press(cx, &primary("c"));
    let copied = clipboard(cx).unwrap_or_default();
    assert!(copied.contains("Title"), "{copied:?}");
    assert!(!copied.contains('#'), "{copied:?}");
}

/// キーの一覧のような使い捨てのタブを、プレビューで出す
fn open_disposable(cx: &mut TestAppContext) -> (Entity<DocumentView>, &mut VisualTestContext) {
    let host: Arc<dyn crate::host::Host> = Arc::new(MemoryHost::default());
    show(
        cx,
        zz_core::config::AppConfig::default(),
        |config, window, cx| {
            let markdown = crate::languages::current().by_name("Markdown").unwrap();
            let mut view =
                DocumentView::disposable(config, host, NOTES.to_string(), markdown, window, cx);
            view.send_document(
                DocumentEvent::SetOption(VimOption::Preview, Toggle::On),
                window,
                cx,
            );
            view
        },
    )
}

/// 使い捨てのタブ（キーの一覧）の `q` は、タブを閉じる
#[gpui_kit::test]
fn q_closes_a_disposable_tab(cx: &mut TestAppContext) {
    let (view, cx) = open_disposable(cx);
    assert!(previews(&view, cx));
    let closes = count_close_requests(&view, cx);
    keys(cx, "q");
    assert_eq!(closes.get(), 1);
}

/// 言語のメニューで `name` の言語にする（CSV は表で見せる）
fn choose(view: &Entity<DocumentView>, cx: &mut VisualTestContext, name: &str) {
    let language = crate::languages::current().by_name(name).unwrap();
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            let choice = LanguageChoice::of(&language, true);
            view.send_document(DocumentEvent::Choose(choice), window, cx);
        });
    });
    cx.run_until_parked();
}

/// プレビューのまま言語を CSV（表）にして Markdown に戻すと、またプレビューで見せる
#[gpui_kit::test]
fn switching_the_language_to_csv_and_back_shows_the_preview_again(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.md", "a,b\nc,d\n", |_| {});
    press(cx, toggle_key());
    choose(&view, cx, "CSV");
    assert!(!previews(&view, cx));
    assert!(view.read_with(cx, |view, _| view.shows_table()));
    choose(&view, cx, "Markdown");
    assert!(view.read_with(cx, |view, _| !view.shows_table()));
    assert!(previews(&view, cx));
}

/// プレビューの間は、キーのほかの道（元に戻す・Ex コマンド・置換）でもテキストを変えない
#[gpui_kit::test]
fn the_text_does_not_change_while_previewing(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.md", NOTES, |_| {});
    keys(cx, "x");
    let edited = text(&view, cx);
    assert_ne!(edited, NOTES);
    press(cx, toggle_key());
    act(cx, gpui_kit::base::input::Undo);
    assert_eq!(text(&view, cx), edited);
    keys(cx, ":s/Title/Name/<enter>");
    assert_eq!(text(&view, cx), edited);
    // 置換のバーは開くが、置き換えは断る
    act(cx, OpenReplace);
    assert!(view.read_with(cx, |view, _| view.find.is_open()));
    keys(cx, "itle");
    keys(cx, "<tab>Name<enter>");
    assert_eq!(text(&view, cx), edited);
    assert_eq!(
        message(&view, cx),
        ("The preview does not change the text".to_string(), true)
    );
    crate::test_support::click(cx, "replace-all");
    assert_eq!(text(&view, cx), edited);
    assert!(previews(&view, cx));
}

/// プレビューの間の Vim の編集は、読み取り専用のタブと同じく、操作の前に Vim ごと戻して止める: テキストだけでなく、
/// レジスタ（クリップボード）も変えず、外部コマンドも動かさない
#[gpui_kit::test]
fn vim_edits_in_the_preview_touch_neither_registers_nor_external_commands(cx: &mut TestAppContext) {
    let path = "/nonexistent/zz/a.md";
    let host = Arc::new(MemoryHost::default().with_file(path, NOTES));
    let (view, cx) = open_in(cx, &host, path, |_| {});
    press(cx, toggle_key());
    set_clipboard(cx, "keep");
    keys(cx, ":%d<enter>");
    assert_eq!(text(&view, cx), NOTES);
    assert_eq!(clipboard(cx).as_deref(), Some("keep"));
    assert_eq!(
        message(&view, cx),
        ("The preview does not change the text".to_string(), true)
    );
    // `:normal` は止めた編集で打つのをやめ、続くキー（`ye` のヤンク）を打たない
    keys(cx, ":norm Ayes<enter>");
    assert_eq!(text(&view, cx), NOTES);
    assert_eq!(clipboard(cx).as_deref(), Some("keep"));
    keys(cx, ":r !date<enter>");
    keys(cx, ":%!sort<enter>");
    assert_eq!(host.commands(), Vec::<String>::new());
    assert_eq!(text(&view, cx), NOTES);
    // 止めたあとも、プレビューのキーが効く（コマンドラインに取り残されない）
    assert!(previews(&view, cx));
    keys(cx, "q");
    assert!(!previews(&view, cx));
}

/// 検索バーの一致の数と今の一致の番号
fn count(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> (usize, Option<usize>) {
    view.read_with(cx, |view, _| {
        let machine = view.find.machine();
        (machine.matches().len(), machine.current())
    })
}

/// プレビューの今の一致の、描いた文字
fn found_text(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> Option<String> {
    cx.update(|_, cx| {
        let super::super::Body::Preview(pane) = &view.read(cx).body else {
            unreachable!("プレビューで見せていない");
        };
        pane.read(cx).found_text(cx)
    })
}

const BOLD: &str = "# Title\n\nSome **bold** text.\n\nMore bold.\n";

/// プレビューの `/` は検索バーを開き、描いた文字（`**bold**` は `bold`）を探す
#[gpui_kit::test]
fn slash_opens_the_find_bar_and_finds_the_rendered_text(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.md", BOLD, |_| {});
    press(cx, toggle_key());
    keys(cx, "/");
    assert!(view.read_with(cx, |view, _| view.find.is_open()));
    assert!(previews(&view, cx));
    keys(cx, "bold");
    assert_eq!(count(&view, cx), (2, Some(0)));
    assert_eq!(found_text(&view, cx).as_deref(), Some("bold"));
    // 描いていない印は見つからない
    keys(cx, "<bs><bs><bs><bs>**bold");
    assert_eq!(count(&view, cx), (0, None));
    assert_eq!(text(&view, cx), BOLD);
}

/// 検索のアクション（メニュー・Cmd-F）も、使い捨てのタブ（キーの一覧）でも、プレビューの中を探す。Enter・次を検索・
/// `n` `N` で一致をめぐり、下に隠したエディタの選択は動かさない
#[gpui_kit::test]
fn enter_find_next_and_n_go_through_the_matches(cx: &mut TestAppContext) {
    let (view, cx) = open_disposable(cx);
    let before = super::selected(&view, cx);
    act(cx, OpenFind);
    keys(cx, "t");
    let (total, _) = count(&view, cx);
    assert!(total >= 3, "{total}");
    keys(cx, "<enter>");
    assert_eq!(count(&view, cx), (total, Some(1)));
    // 検索のアクションで開いたバーは、Enter のあとも開いたまま
    assert!(view.read_with(cx, |view, _| view.find.is_open()));
    act(cx, FindNext);
    assert_eq!(count(&view, cx), (total, Some(2)));
    // Esc でバーを閉じても、`n` `N` で動ける
    keys(cx, "<esc>");
    assert!(!view.read_with(cx, |view, _| view.find.is_open()));
    keys(cx, "N");
    assert_eq!(count(&view, cx), (total, Some(1)));
    // 大文字小文字は区別しない（バーの既定）
    let found = found_text(&view, cx).unwrap_or_default();
    assert!(found.eq_ignore_ascii_case("t"), "{found}");
    keys(cx, "n");
    assert_eq!(count(&view, cx), (total, Some(2)));
    assert_eq!(super::selected(&view, cx), before);
    assert!(previews(&view, cx));
}

/// 一致へ動くと、プレビューをその一致まで送る
#[gpui_kit::test]
fn moving_to_a_match_scrolls_the_preview(cx: &mut TestAppContext) {
    let notes = long_notes(200) + "The needle.\n";
    let (view, cx) = open(cx, "a.md", &notes, |_| {});
    press(cx, toggle_key());
    frames(cx);
    assert_eq!(scroll_top(&view, cx).0, 0);
    keys(cx, "/needle<enter>");
    frames(cx);
    let (top, _) = scroll_top(&view, cx);
    assert!(top > 150, "{top}");
    assert_eq!(found_text(&view, cx).as_deref(), Some("needle"));
}

/// 大きいテキスト（上流が裏で読む）でも、読み終えたら描いた文字で探し直す
#[gpui_kit::test]
fn a_large_text_is_searched_once_it_is_read(cx: &mut TestAppContext) {
    let notes = long_notes(1000);
    assert!(notes.len() > 8 * 1024);
    let (view, cx) = open(cx, "a.md", &notes, without_vim);
    act(cx, OpenFind);
    keys(cx, "Paragraph");
    press(cx, toggle_key());
    frames(cx);
    assert_eq!(count(&view, cx).0, 1000);
}

/// `BOLD`（一致が 2 つ）をプレビューで開き（`select_all` なら、すべてを選んでから）、`/bold` と打ってから Enter
/// （一致へ移ってバーを閉じる）・`n`・`n`・`N` と打つ。打つたびの一致の数と今の一致の番号
fn go_through_bold(
    cx: &mut TestAppContext,
    select_all: bool,
) -> (Vec<(usize, Option<usize>)>, Option<String>) {
    let (view, cx) = open(cx, "a.md", BOLD, |_| {});
    press(cx, toggle_key());
    scroll_top(&view, cx);
    if select_all {
        press(cx, &primary("a"));
    }
    let counts = ["/bold", "<enter>", "n", "n", "N"]
        .into_iter()
        .map(|typed| {
            keys(cx, typed);
            count(&view, cx)
        })
        .collect();
    (counts, found_text(&view, cx))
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
/// 止まらない）。一致を選んだら、プレビューの選択は消す（エディタで一致を選ぶと、前の選択が一致に替わるのと同じ）
#[gpui_kit::test]
fn enter_and_n_go_through_the_matches_after_selecting_all(cx: &mut TestAppContext) {
    let (counts, found) = go_through_bold(cx, true);
    assert_eq!(counts, THROUGH_BOLD);
    assert_eq!(found.as_deref(), Some("bold"));
}

/// プレビューの `/` で開いたバーは、検索欄の Enter で一致へ移ってから閉じ、フォーカスをプレビューに戻す（Vim の
/// `/` の流儀）。続けて打つ `n` `N` は検索語に入らず、一致を送る
#[gpui_kit::test]
fn enter_after_slash_closes_the_bar_and_n_moves_on(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.md", BOLD, |_| {});
    press(cx, toggle_key());
    scroll_top(&view, cx);
    keys(cx, "/bold<enter>");
    assert!(!view.read_with(cx, |view, _| view.find.is_open()));
    assert_eq!(count(&view, cx), (2, Some(1)));
    keys(cx, "n");
    assert_eq!(
        view.read_with(cx, |view, _| view.find.pattern().to_string()),
        "bold"
    );
    assert_eq!(count(&view, cx), (2, Some(0)));
    keys(cx, "N");
    assert_eq!(count(&view, cx), (2, Some(1)));
    assert!(previews(&view, cx));
}

/// プレビューでも、`<Leader>/` で開いたバーは検索欄の Enter のあとも開いたまま（検索バーの流儀）。Enter を続けて
/// 押せば一致を送る
#[gpui_kit::test]
fn enter_after_leader_slash_keeps_the_bar_open(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.md", BOLD, |_| {});
    press(cx, toggle_key());
    scroll_top(&view, cx);
    keys(cx, "<space>/bold<enter>");
    assert!(view.read_with(cx, |view, _| view.find.is_open()));
    assert_eq!(count(&view, cx), (2, Some(1)));
    keys(cx, "<enter>");
    assert!(view.read_with(cx, |view, _| view.find.is_open()));
    assert_eq!(count(&view, cx), (2, Some(0)));
}

/// 一致を選んだら、プレビューの中で選んでいた文字の選択は消える（選んでいる所が一致に替わる）
#[gpui_kit::test]
fn choosing_a_match_clears_the_selection_in_the_preview(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.md", BOLD, |_| {});
    press(cx, toggle_key());
    scroll_top(&view, cx);
    press(cx, &primary("a"));
    assert_ne!(preview_selection(&view, cx), "");
    keys(cx, "/bold");
    assert_eq!(preview_selection(&view, cx), "");
}

/// プレビューの中で選んでいる文字
fn preview_selection(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> String {
    cx.update(|_, cx| {
        let super::super::Body::Preview(pane) = &view.read(cx).body else {
            unreachable!("プレビューで見せていない");
        };
        pane.read(cx).selected_text(cx)
    })
}

/// `n` は、まだ何も探していなければ検索バーを開く
#[gpui_kit::test]
fn n_without_a_pattern_opens_the_find_bar(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.md", BOLD, |_| {});
    press(cx, toggle_key());
    keys(cx, "n");
    assert!(view.read_with(cx, |view, _| view.find.is_open()));
}

/// プレビューのまま読み直す（`:e!`）と、テキストもプレビューも新しくなり、読んだ埋め込みの画像は捨てる
#[gpui_kit::test]
fn reloading_in_the_preview_shows_the_new_text(cx: &mut TestAppContext) {
    let path = "/nonexistent/zz/b.md";
    let old = "# Old\n\n![dot](data:image/png;base64,iVBORw0KGgo=)\n";
    let host = Arc::new(MemoryHost::default().with_file(path, old));
    let (view, cx) = open_in(cx, &host, path, |_| {});
    press(cx, toggle_key());
    assert_eq!(remembered_images(&view, cx), 1);
    host.write_file(path, "# New\n");
    keys(cx, ":e!<enter>");
    assert_eq!(text(&view, cx), "# New\n");
    assert!(previews(&view, cx));
    assert_eq!(remembered_images(&view, cx), 0);
    press(cx, &primary("a"));
    press(cx, &primary("c"));
    assert_eq!(clipboard(cx).as_deref(), Some("New"));
}

/// 「次の同じ語を選ぶ」も、プレビューでは隠したエディタの選択を動かさず、テキストに戻る道を知らせる
/// （Vim なしでも、Vim の Normal でも同じ知らせ）
#[gpui_kit::test]
fn select_next_occurrence_in_the_preview_only_tells(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.md", "word word\n", without_vim);
    press(cx, toggle_key());
    let before = super::selected(&view, cx);
    act(cx, crate::actions::SelectNextOccurrence);
    assert_eq!(super::selected(&view, cx), before);
    assert_eq!(
        message(&view, cx).0,
        "Find works in the text: press q to leave the preview"
    );
}

/// プレビューにしても開いていた検索バーは閉じず、描いた文字で探し直す。テキストに戻ると、テキストで探し直す
#[gpui_kit::test]
fn the_find_bar_stays_open_across_the_preview(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.md", "**a** **a**\n", without_vim);
    act(cx, OpenFind);
    keys(cx, "**a");
    assert_eq!(count(&view, cx).0, 2);
    press(cx, toggle_key());
    assert!(previews(&view, cx));
    assert!(view.read_with(cx, |view, _| view.find.is_open()));
    assert_eq!(count(&view, cx).0, 0);
    press(cx, toggle_key());
    assert!(!previews(&view, cx));
    assert_eq!(count(&view, cx).0, 2);
}

/// プレビューでの貼り付け・切り取りは、テキストを変えず、元に戻すや `:s` と同じく知らせる
#[gpui_kit::test]
fn pasting_in_the_preview_does_not_change_the_text(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.md", NOTES, |_| {});
    press(cx, toggle_key());
    set_clipboard(cx, "pasted");
    act(cx, gpui_kit::base::input::Paste);
    assert_eq!(
        message(&view, cx),
        ("The preview does not change the text".to_string(), true)
    );
    press(cx, &crate::test_support::clipboard_key("v"));
    assert_eq!(text(&view, cx), NOTES);
    keys(cx, "<esc>");
    act(cx, gpui_kit::base::input::Cut);
    assert_eq!(
        message(&view, cx),
        ("The preview does not change the text".to_string(), true)
    );
    assert_eq!(text(&view, cx), NOTES);
    assert_eq!(clipboard(cx).as_deref(), Some("pasted"));
}

/// コードブロックの色付けは、描き直しても同じものを使い（`TextView` が塗った色を覚えておけるように）、配色が
/// 変わったら作り直す
#[gpui_kit::test]
fn the_code_highlighter_is_kept_until_the_theme_changes(cx: &mut TestAppContext) {
    use zz_core::config::{AppConfig, Appearance};
    let (view, cx) = open(cx, "a.md", "```rust\nfn main() {}\n```\n", |_| {});
    press(cx, toggle_key());
    let made = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.refresh();
            window.render_frame(cx);
            let super::super::Body::Preview(pane) = &view.read(cx).body else {
                unreachable!("プレビューで見せていない");
            };
            pane.read(cx).made_code_highlighter()
        })
        .expect("描いたのにコードブロックの色付けがない")
    };
    let apply = |appearance, cx: &mut VisualTestContext| {
        let mut config = AppConfig::default();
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

/// 次のフレームの仕事を動かしてから描くのを、数フレーム繰り返す（プレビューを開いたときの位置へ送るのは、裏で数える
/// 行とブロックの対応が届き、一覧を配置したあと。対応は実行器を進めると届く。`settle_frames` は使わない: 遠くへ
/// スクロールすると、上流のスクロールバーの表示などのアニメーションが数秒のあいだ毎フレーム描き直しを頼む。テストの
/// 時計は進まないので終わらない。実物では数秒で止まる）
fn frames(cx: &mut VisualTestContext) {
    for _ in 0..4 {
        cx.update(|window, cx| {
            window.simulate_next_frame(cx);
            window.render_frame(cx);
        });
        cx.run_until_parked();
    }
}

/// カーソルの行（0 始まり）
fn cursor_line(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> usize {
    view.read_with(cx, |view, cx| {
        let state = view.editor.read(cx);
        crate::rope_text::RopeText(state.text()).line_of(state.cursor())
    })
}

/// プレビューのブロック `ix` の頭が、見えている所の上からどれだけ下にあるかと、一覧の項目の数。送り終えるまで描いて
/// から読む
fn item_top(
    view: &Entity<DocumentView>,
    cx: &mut VisualTestContext,
    ix: usize,
) -> (Option<f32>, usize) {
    frames(cx);
    cx.update(|_, cx| {
        let super::super::Body::Preview(pane) = &view.read(cx).body else {
            unreachable!("プレビューで見せていない");
        };
        let (top, count) = pane.read(cx).item_top(ix, cx);
        (top.map(f32::from), count)
    })
}

/// エディタでカーソルの行が見えている高さ（本文の枠の上から）
fn cursor_height(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> f32 {
    frames(cx);
    view.read_with(cx, |view, cx| {
        f32::from(view.cursor_line_and_height(cx).1.expect("描いた"))
    })
}

/// 開くとき、カーソルの行のブロックを、エディタでその行が見えていた高さくらいに見せる
#[gpui_kit::test]
fn opening_shows_the_cursor_block_at_the_height_the_line_was_seen(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.md", &long_notes(200), |_| {});
    // 101 行目（`Paragraph 50.`）を画面の真ん中あたりに
    keys(cx, "101Gzz");
    let height = cursor_height(&view, cx);
    assert!(height > 100., "{height}");
    press(cx, toggle_key());
    let (top, count) = item_top(&view, cx, 50);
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
    let (view, cx) = open(cx, "a.md", &notes, |_| {});
    keys(cx, "1501Gzt");
    let height = cursor_height(&view, cx);
    press(cx, toggle_key());
    let (top, count) = item_top(&view, cx, 750);
    assert_eq!(count, 1000);
    let top = top.expect("ブロックが見えている");
    let line_height = cx.update(|window, _| f32::from(window.line_height()));
    assert!((top - height).abs() <= line_height, "{top} {height}");
}

/// 閉じるとき、プレビューを末尾まで送っていたら最後の行に、先頭なら先頭の行にカーソルを置く（Vim のカーソルも）
#[gpui_kit::test]
fn closing_at_the_bottom_or_the_top_moves_the_cursor_there(cx: &mut TestAppContext) {
    let notes = long_notes(200);
    let last = notes.lines().count() - 1;
    let (view, cx) = open(cx, "a.md", &notes, |_| {});
    keys(cx, "gg");
    press(cx, toggle_key());
    frames(cx);
    keys(cx, "G");
    frames(cx);
    keys(cx, "q");
    assert!(!previews(&view, cx));
    assert_eq!(cursor_line(&view, cx), last);
    // エディタもその行を見せる
    crate::test_support::room_at(&view, cx, |view, cx| view.editor().read(cx).cursor());
    // Vim も同じ行にいる
    keys(cx, "k");
    assert_eq!(cursor_line(&view, cx), last - 1);
    keys(cx, "<space>m");
    frames(cx);
    keys(cx, "gg");
    frames(cx);
    // `:set nopreview` で閉じても同じ
    keys(cx, ":set nopreview<enter>");
    assert!(!previews(&view, cx));
    assert_eq!(cursor_line(&view, cx), 0);
}

/// 途中まで送って閉じると、見えている所の上端のブロックの行にカーソルを置き、エディタに見せる
#[gpui_kit::test]
fn closing_in_the_middle_moves_the_cursor_to_the_top_block(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.md", &long_notes(200), without_vim);
    press(cx, toggle_key());
    frames(cx);
    keys(cx, "<pagedown><pagedown><pagedown><pagedown>");
    let (block, _) = scroll_top(&view, cx);
    assert!(block > 10, "{block}");
    keys(cx, "q");
    let line = cursor_line(&view, cx);
    // `Paragraph n.` は 2n 行目、その下の空行は 2n + 1 行目
    assert!(
        (2 * block..=2 * block + 1).contains(&line),
        "{block} {line}"
    );
    crate::test_support::room_at(&view, cx, |view, cx| view.editor().read(cx).cursor());
}

/// 開いて動かさずに閉じたら、カーソルは動かさない
#[gpui_kit::test]
fn toggling_without_scrolling_keeps_the_cursor(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.md", &long_notes(200), |_| {});
    keys(cx, "151G4l");
    let before = super::text_cursor(&view, cx);
    press(cx, toggle_key());
    frames(cx);
    press(cx, toggle_key());
    assert_eq!(super::text_cursor(&view, cx), before);
}

/// 行とブロックの対応が取れない（ブロックがない）ときも、開いて動かさずに閉じたら、カーソルは動かさない
#[gpui_kit::test]
fn toggling_without_scrolling_keeps_the_cursor_without_blocks(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.md", "\n\n\n\n\n", |_| {});
    keys(cx, "3G");
    let before = super::text_cursor(&view, cx);
    press(cx, toggle_key());
    frames(cx);
    press(cx, toggle_key());
    assert_eq!(super::text_cursor(&view, cx), before);
}

/// プレビューが数え終えた、行と対応を取ったブロックの数（数えている途中・数えないなら `None`）。実行器を進めずに読む
fn counted_blocks(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> Option<usize> {
    cx.update(|_, cx| {
        let super::super::Body::Preview(pane) = &view.read(cx).body else {
            unreachable!("プレビューで見せていない");
        };
        pane.read(cx).counted_blocks()
    })
}

/// 開くとき、行とブロックの対応は画面のスレッドで数えず、裏で数える（解析は大きさの 2 乗で、大きい Markdown で
/// 画面を止める）。開いた直後はまだ数え終わっておらず、裏の仕事が済んで届いてから、開いたときの位置へ送る
#[gpui_kit::test]
fn opening_counts_the_blocks_in_the_background(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.md", &long_notes(200), |_| {});
    keys(cx, "101Gzz");
    let height = cursor_height(&view, cx);
    // 実行器を進めずに開く（テストの実行器は、進めるまで裏の仕事を動かさない）
    cx.update(|window, cx| window.press(toggle_key(), cx));
    assert!(previews(&view, cx));
    assert_eq!(counted_blocks(&view, cx), None);
    let (top, count) = item_top(&view, cx, 50);
    assert_eq!((count, counted_blocks(&view, cx)), (200, Some(200)));
    let top = top.expect("ブロックが見えている");
    let line_height = cx.update(|window, _| f32::from(window.line_height()));
    assert!((top - height).abs() <= line_height, "{top} {height}");
}

/// 読み直したテキストをプレビューに入れ直すときも、対応は画面のスレッドで数えず、裏で数え直す
#[gpui_kit::test]
fn reloading_counts_the_blocks_in_the_background(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.md", &long_notes(200), |_| {});
    press(cx, toggle_key());
    frames(cx);
    assert_eq!(counted_blocks(&view, cx), Some(200));
    // 読み直しは、裏で読んだ中身をこの道で当てる（実行器を進めずに当てる）
    let reloaded = "# New\n\nParagraph.\n";
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            let change = super::super::editor::TextChange::Reload { text: reloaded };
            let _verdict = view.change_text(change, window, cx);
        });
    });
    assert_eq!(text(&view, cx), reloaded);
    assert_eq!(counted_blocks(&view, cx), None);
    cx.run_until_parked();
    assert_eq!(counted_blocks(&view, cx), Some(2));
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
    let (view, cx) = open(cx, "a.md", &notes, |_| {});
    keys(cx, "1001G4l");
    let before = super::text_cursor(&view, cx);
    press(cx, toggle_key());
    frames(cx);
    assert_eq!(counted_blocks(&view, cx), None);
    keys(cx, "<pagedown><pagedown>");
    frames(cx);
    assert!(scroll_top(&view, cx) > (0, 0.));
    keys(cx, "q");
    assert!(!previews(&view, cx));
    assert_eq!(super::text_cursor(&view, cx), before);
}

/// プレビューのブロックの数は、Core が数えるブロックの数と合う（見出し・リスト・コード・表・引用・数式・HTML・定義）
#[gpui_kit::test]
fn the_preview_blocks_match_the_blocks_counted_in_core(cx: &mut TestAppContext) {
    let notes = "# Title\n\nSome *text*\nmore.\n\n- a\n- b\n\n  nested\n\n1. one\n\n```rust\nfn x() {}\n```\n\n\
                 | a | b |\n| - | - |\n| 1 | 2 |\n\n> quote\n> more\n\n$$\nx^2\n$$\n\n<div>\nhtml\n</div>\n\n\
                 [ref]: https://example.com\n\n---\n\n    code\n\nend [ref]\n";
    let (view, cx) = open(cx, "a.md", notes, |_| {});
    press(cx, toggle_key());
    let (_, count) = item_top(&view, cx, 0);
    assert_eq!(
        count,
        zz_core::app::preview::blocks::BlockLines::of(notes).len()
    );
}
