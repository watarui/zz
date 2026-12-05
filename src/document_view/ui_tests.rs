//! 画面を出さずにウインドウを動かして確かめるテスト。
//!
//! 本物のエディタコンポーネントを見えないウインドウに描き、キーやクリックを送って、テキストや状態を確かめる
//! （状態機械そのものの仕様は `zz-core` のテストにある。ここでは画面とのつなぎ込みを確かめる）。
//!
//! このファイルには、どのテストも使う補助関数（開く・キーを打つ・知らせを読むなど）と、表表示などのテストを置く。
//! 機能ごとのテストは `ui_tests/` の下のファイルに分け、補助関数は `super::` で使う。

mod against_core;
mod base_folder;
mod clipboard_keys;
mod column_colors;
mod context_menu;
mod current_match;
mod ex_commands;
mod find_bar;
mod find_bar_tab;
mod git_menu;
mod grid_basic;
mod grid_filter;
mod grid_search_cells;
mod grid_sort_bar;
mod invisibles;
mod measure;
mod mode_badge;
mod multi_cursor;
mod read_only_entries;
mod replace_mode;
mod search_line;
mod search_marks;
mod shared_text;
mod status_menus;
mod toggles;
mod vim_macros;
mod vim_screen_rows;
mod vim_scroll;

use std::sync::Arc;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::config::AppConfig;
use zz_core::encoding::{FileMode, TextEncoding};
use zz_core::sheet::CellPos;
use zz_core::vim::ModeKind;

use crate::host::memory::MemoryHost;
use crate::test_support::{act, clipboard, keys, press, primary, summary};

use super::DocumentView;
use super::grid::cell_id;

// MARK: どのテストも使う補助関数

/// 3 列 4 行の表
const TABLE: &str = "a,b,c\nd,e,f\ng,h,i\nj,k,l\n";

/// ファイルを開いた画面を、見えないウインドウに出す
fn open<'a>(
    cx: &'a mut TestAppContext,
    name: &str,
    text: &str,
    configure: impl FnOnce(&mut AppConfig),
) -> (Entity<DocumentView>, &'a mut VisualTestContext) {
    let path = format!("/nonexistent/zz/{name}");
    let host = Arc::new(MemoryHost::default().with_file(&path, text));
    open_in(cx, &host, &path, configure)
}

/// `build` で作った画面を見えないウインドウに出し、前面にして、選んだタブにする
fn show(
    cx: &mut TestAppContext,
    config: AppConfig,
    build: impl FnOnce(
        AppConfig,
        &mut gpui_kit::Window,
        &mut gpui_kit::Context<DocumentView>,
    ) -> DocumentView,
) -> (Entity<DocumentView>, &mut VisualTestContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::keymap::bind(cx);
        crate::theme::load(cx);
    });
    let (view, cx) = cx.add_window_view(|window, cx| {
        crate::theme::apply(&config, window, cx);
        build(config, window, cx)
    });
    // 前面のウインドウにする（前面でないウインドウには、フォーカスが移った知らせが届かない）
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    cx.update(|window, cx| {
        view.update(cx, |view, cx| view.activate(window, cx));
        window.render_frame(cx);
    });
    (view, cx)
}

/// 外界（記憶だけのファイル）の `path` のファイルを開いた画面を、見えないウインドウに出す
fn open_in<'a>(
    cx: &'a mut TestAppContext,
    host: &Arc<MemoryHost>,
    path: &str,
    configure: impl FnOnce(&mut AppConfig),
) -> (Entity<DocumentView>, &'a mut VisualTestContext) {
    let mut config = AppConfig::default();
    configure(&mut config);
    let (path, loaded) = crate::host::Host::load_file(host.as_ref(), std::path::Path::new(path))
        .expect("the file is in the memory host");
    let host: Arc<dyn crate::host::Host> = host.clone();
    show(cx, config, |config, window, cx| {
        DocumentView::file(config, host, path, loaded, window, cx)
    })
}

/// セッションから戻したタブ（付帯情報・テキスト・カーソルの位置）を、見えないウインドウに出す
fn open_restored<'a>(
    cx: &'a mut TestAppContext,
    document: zz_core::app::document::Document,
    text: &str,
    cursor: usize,
) -> (Entity<DocumentView>, &'a mut VisualTestContext) {
    let host: Arc<dyn crate::host::Host> = Arc::new(MemoryHost::default());
    let text = std::sync::Arc::from(text);
    show(cx, AppConfig::default(), |config, window, cx| {
        DocumentView::restored(config, host, document, text, cursor, window, cx)
    })
}

/// スクラッチパッドを見えないウインドウに出す
fn open_scratch<'a>(
    cx: &'a mut TestAppContext,
    host: &Arc<MemoryHost>,
    text: &str,
) -> (Entity<DocumentView>, &'a mut VisualTestContext) {
    let host: Arc<dyn crate::host::Host> = host.clone();
    let text = text.to_string();
    show(cx, AppConfig::default(), |config, window, cx| {
        DocumentView::scratch(config, host, text, window, cx)
    })
}

/// Vim を使わない設定
fn without_vim(config: &mut AppConfig) {
    config.vim.enabled = false;
}

/// ステータスバーの知らせ（文と、エラーの色か）
fn message(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> (String, bool) {
    view.read_with(cx, |view, _| {
        (
            view.messages.text().unwrap_or_default().to_string(),
            view.messages.shows_error(),
        )
    })
}

/// 本文の選択（エディタコンポーネントの選択。複数あるときは、最後に動かしたもの）
fn selected(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> std::ops::Range<usize> {
    view.read_with(cx, |view, cx| view.state.read(cx).selected_range())
}

/// 本文のカーソル（バイトオフセット）
fn text_cursor(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> usize {
    view.read_with(cx, |view, cx| view.state.read(cx).cursor())
}

/// 開いているファイル（スクラッチパッドなら `None`）
fn path(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> Option<std::path::PathBuf> {
    view.read_with(cx, |view, _| view.path().map(std::path::Path::to_path_buf))
}

fn save(view: &Entity<DocumentView>, cx: &mut VisualTestContext) {
    cx.update(|window, cx| view.update(cx, |view, cx| view.save(window, cx)));
    cx.run_until_parked();
}

/// 画面が閉じたいと知らせた回数を数える
fn count_close_requests(
    view: &Entity<DocumentView>,
    cx: &mut VisualTestContext,
) -> std::rc::Rc<std::cell::Cell<usize>> {
    let count = std::rc::Rc::new(std::cell::Cell::new(0));
    let counter = count.clone();
    cx.update(|_, cx| {
        cx.subscribe(view, move |_, event: &super::ViewEvent, _| {
            if matches!(event, super::ViewEvent::CloseRequested) {
                counter.set(counter.get() + 1);
            }
        })
        .detach();
    });
    count
}

/// 表で開く設定（既定）
fn table(config: &mut AppConfig) {
    config.csv.table = true;
}

/// 色分けしたテキストで開く設定
fn colored(config: &mut AppConfig) {
    config.csv.table = false;
}

/// 表で開き、Vim は使わない設定
fn plain_table(config: &mut AppConfig) {
    config.csv.table = true;
    config.vim.enabled = false;
}

fn text(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> String {
    view.read_with(cx, DocumentView::text).to_string()
}

fn cursor(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> (usize, usize) {
    view.read_with(cx, |view, _| view.grid_cursor()).unwrap()
}

fn selection(
    view: &Entity<DocumentView>,
    cx: &mut VisualTestContext,
) -> Option<(usize, usize, usize, usize)> {
    view.read_with(cx, |view, _| view.grid_selection())
}

fn draft(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> Option<String> {
    view.read_with(cx, DocumentView::grid_draft)
}

fn mode(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> ModeKind {
    view.read_with(cx, |view, _| view.shown_mode())
}

fn cell(row: usize, column: usize) -> gpui_kit::ElementId {
    cell_id(CellPos::new(row, column))
}

// MARK: テキスト表示（表にしないとき）は今までどおり

/// 失敗したときに読む要約に、モード・カーソルの行と列・選択・知らせ・テキストが出る
#[gpui_kit::test]
fn summary_describes_mode_cursor_and_text(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "ab\ncd\n", |_| {});
    keys(cx, "jl/zz<enter>");
    let summary = summary(&view, cx);
    assert!(
        summary.starts_with("mode=Normal cursor=4 (line 1, column 1) selection=4..4 "),
        "{summary}"
    );
    assert!(
        summary.contains("message=\"E486: Pattern not found: zz\" (error)"),
        "{summary}"
    );
    assert!(summary.ends_with("text=\"ab\\ncd\\n\""), "{summary}");
}

/// `jk` で Insert モードを抜けると、打った `j` を消し、Esc と同じくカーソルを 1 文字左（打った最後の文字）に置く
#[gpui_kit::test]
fn leaving_insert_mode_with_jk_erases_the_j(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\n", |_| {});
    keys(cx, "lixyjk");
    assert_eq!(mode(&view, cx), ModeKind::Normal);
    assert_eq!(text(&view, cx), "axybc\n");
    assert_eq!(selected(&view, cx), 2..2);
}

/// `o` で入れた字下げに何も打たずに `jk` で抜けると、`j` と字下げを消し、カーソルは空の行の頭
#[gpui_kit::test]
fn leaving_an_untouched_auto_indent_with_jk_removes_it(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "    abc\nd\n", |_| {});
    keys(cx, "ojk");
    assert_eq!(mode(&view, cx), ModeKind::Normal);
    assert_eq!(text(&view, cx), "    abc\n\nd\n");
    assert_eq!(selected(&view, cx), 8..8);
}

/// Insert モードの Enter でエディタが入れた字下げも、何も打たずに抜けたら消す
#[gpui_kit::test]
fn leaving_right_after_enter_removes_the_new_line_indent(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "    abc\n", |_| {});
    keys(cx, "A<enter>x<esc>");
    assert_eq!(text(&view, cx), "    abc\n    x\n");
    keys(cx, "A<enter><esc>");
    assert_eq!(text(&view, cx), "    abc\n    x\n\n");
}

/// 自動で入れた字下げに何も打たずに Enter を押すと、その行の字下げを消す（字下げは新しい行へ移り、
/// 空の行に空白を残さない。Vim と同じ）
#[gpui_kit::test]
fn breaking_an_untouched_auto_indent_leaves_no_blanks_on_the_empty_line(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "    abc\n", |_| {});
    keys(cx, "o<enter>x<esc>");
    assert_eq!(text(&view, cx), "    abc\n\n    x\n");
    // エディタが Enter で入れた字下げも同じ
    keys(cx, "A<enter><enter>y<esc>");
    assert_eq!(text(&view, cx), "    abc\n\n    x\n\n    y\n");
    assert_eq!(mode(&view, cx), ModeKind::Normal);
}

/// 矩形選択の `I` を `jk` で抜けても、ほかの行に同じ文字列が入り、`j` はどの行にも残らない
#[gpui_kit::test]
fn leaving_a_block_insert_with_jk_replicates_without_the_j(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "ab\ncd\nef\n", |_| {});
    keys(cx, "l<c-v>jjI-jk");
    assert_eq!(mode(&view, cx), ModeKind::Normal);
    assert_eq!(text(&view, cx), "a-b\nc-d\ne-f\n");
    assert_eq!(selected(&view, cx), 1..1);
}

// MARK: 大きな表・スクロール

/// `rows` 行 `columns` 列の表（セルは `r行-c列`）
fn big(rows: usize, columns: usize) -> String {
    (0..rows)
        .map(|row| {
            let cells: Vec<String> = (0..columns)
                .map(|column| format!("r{row}-c{column}"))
                .collect();
            cells.join(",") + "\n"
        })
        .collect()
}

/// セルが、ウインドウの中に見えているか
fn shows(cx: &mut VisualTestContext, row: usize, column: usize) -> bool {
    cx.update(|window, cx| {
        window.render_frame(cx);
        let viewport = window.viewport_size();
        window.try_find(cell(row, column)).is_some_and(|cell| {
            let bounds = cell.bounds();
            cell.visible()
                && bounds.origin.x >= gpui_kit::px(0.)
                && bounds.origin.y >= gpui_kit::px(0.)
                && bounds.origin.x + bounds.size.width <= viewport.width
                && bounds.origin.y + bounds.size.height <= viewport.height
        })
    })
}

// MARK: 表の外で起きたこと

/// `:set ts` で決めたタブの幅は付帯情報に残り、戻したタブでも Insert モードの Tab と `>>` に効く
#[gpui_kit::test]
fn restores_the_tab_width_set_for_the_tab(cx: &mut TestAppContext) {
    use zz_core::app::document::{Document, DocumentEvent};
    use zz_core::config::TabWidth;

    let mut document = Document::scratch();
    let two = TabWidth::new(2).unwrap();
    document.handle(DocumentEvent::SetTabWidth(two), &AppConfig::default());
    let (view, cx) = open_restored(cx, Document::restore(document.snapshot()), "a\nb\n", 0);
    keys(cx, ">>ji<tab><esc>");
    assert_eq!(text(&view, cx), "  a\n  b\n");
}

/// Insert モードの Tab は次の字下げの幅の倍数の列まで空白を入れる（Neovim の既定の `smarttab`）
#[gpui_kit::test]
fn insert_mode_tab_fills_up_to_the_next_tab_stop(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "ab\n", |_| {});
    keys(cx, "A<tab>x<tab>y<esc>");
    assert_eq!(text(&view, cx), "ab  x   y\n");
}

/// 字下げの中の Backspace は、1 つ前の字下げの幅の倍数の列まで消す。字下げの外では 1 文字
#[gpui_kit::test]
fn insert_mode_backspace_removes_one_indent_level(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "      ab\n", |_| {});
    keys(cx, "I<bs><esc>");
    assert_eq!(text(&view, cx), "    ab\n");
    keys(cx, "I<bs><bs>x<esc>");
    assert_eq!(text(&view, cx), "xab\n");
    keys(cx, "A<bs><esc>");
    assert_eq!(text(&view, cx), "xa\n");
}

// MARK: 絞り込み

/// 見出しと 5 行。`tokyo` で絞り込むと 1・3・5 行目が残る
const PEOPLE: &str = "name,city\nann,tokyo\nbob,osaka\ncid,tokyo\ndan,kyoto\neve,tokyo\n";

fn body(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> Vec<usize> {
    view.read_with(cx, DocumentView::grid_body_rows)
}

// MARK: カーソル

fn cursor_look(
    view: &Entity<DocumentView>,
    cx: &mut VisualTestContext,
) -> Option<(super::cursor::Look, bool)> {
    cx.update(|window, cx| view.read(cx).cursor_look(window, cx))
}

#[gpui_kit::test]
fn normal_mode_draws_own_block_cursor(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\n", |_| {});
    assert_eq!(
        cursor_look(&view, cx),
        Some((super::cursor::Look::Block, true))
    );
}

#[gpui_kit::test]
fn visual_mode_draws_block_cursor_on_the_moving_end(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abcd\nefgh\n", |_| {});
    keys(cx, "lvl");
    assert_eq!(
        cursor_look(&view, cx),
        Some((super::cursor::Look::Block, true))
    );
    let shown = |view: &Entity<DocumentView>, cx: &mut VisualTestContext| {
        view.read_with(cx, |view, cx| {
            (view.state.read(cx).selected_range(), view.shown_cursor(cx))
        })
    };
    // エディタコンポーネントの選択は `c` の後ろまで。カーソルは `c` に描く
    assert_eq!(shown(&view, cx), (1..3, 2));
    keys(cx, "o");
    assert_eq!(shown(&view, cx), (1..3, 1));
    keys(cx, "<esc>Vj");
    assert_eq!(shown(&view, cx).1, 6);
}

#[gpui_kit::test]
fn selection_rows_follow_the_laid_out_text(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abcd\nefgh\n\nij\n", |_| {});
    keys(cx, "lvjj");
    let spans = cx.update(|window, cx| {
        let view = view.read(cx);
        let state = view.state.read(cx);
        super::selection_corners::selection_spans(state, window, cx).unwrap_or_default()
    });
    // `bcd` と改行、`efgh` と改行、空の行の改行
    assert_eq!(spans.len(), 3, "{spans:?}");
    assert!(spans[0].left > spans[1].left);
    assert_eq!(spans[1].left, spans[2].left);
    assert!(spans[2].right > spans[2].left);
    assert!(spans[1].right > spans[2].right);
}

#[gpui_kit::test]
fn selection_rows_are_found_when_scrolled_past_the_first_line(cx: &mut TestAppContext) {
    let text = "line\n".repeat(300);
    let (view, cx) = open(cx, "a.txt", &text, |_| {});
    keys(cx, "Gkvk");
    let spans = cx.update(|window, cx| {
        let state = view.read(cx).state.read(cx);
        super::selection_corners::selection_spans(state, window, cx)
    });
    assert_eq!(spans.map(|spans| spans.len()), Some(2));
}

#[gpui_kit::test]
fn insert_mode_leaves_blink_to_editor_but_draws_expand(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\n", |config| {
        config.cursor.blinking = zz_core::config::CursorBlinking::Blink;
    });
    keys(cx, "i");
    assert_eq!(cursor_look(&view, cx), None);
    let (view, cx) = open(cx, "b.txt", "abc\n", |config| {
        config.cursor.blinking = zz_core::config::CursorBlinking::Expand;
    });
    keys(cx, "i");
    assert_eq!(
        cursor_look(&view, cx),
        Some((super::cursor::Look::Line, true))
    );
}

// MARK: マウスで本文を押す

#[gpui_kit::test]
fn normal_mode_click_past_eol_draws_cursor_on_last_char(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\ndef\n", |_| {});
    let bounds = view.read_with(cx, |view, cx| view.state.read(cx).input_bounds());
    let past_end = gpui_kit::point(
        bounds.right() - gpui_kit::px(4.),
        bounds.top() + gpui_kit::px(4.),
    );
    let none = gpui_kit::Modifiers::none();
    cx.simulate_mouse_down(past_end, gpui_kit::MouseButton::Left, none);
    cx.run_until_parked();
    // エディタコンポーネントは行末（改行の上）に置くが、描くのは Vim が戻す先の `c`
    let placed_and_shown = |view: &Entity<DocumentView>, cx: &mut VisualTestContext| {
        view.read_with(cx, |view, cx| {
            (view.state.read(cx).cursor(), view.shown_cursor(cx))
        })
    };
    assert_eq!(placed_and_shown(&view, cx), (3, 2));

    cx.simulate_mouse_up(past_end, gpui_kit::MouseButton::Left, none);
    cx.run_until_parked();
    assert_eq!(placed_and_shown(&view, cx), (2, 2));
}

// MARK: ファイルの保存・開き直し・アクセス権（外界は記憶だけの MemoryHost）

/// 開いたときの改行コード（CRLF）で書き戻す
#[gpui_kit::test]
fn saving_writes_back_with_the_original_line_ending(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_bytes("/w/a.txt", b"ab\r\ncd\r\n"));
    let (view, cx) = open_in(cx, &host, "/w/a.txt", |_| {});
    keys(cx, "x");
    assert!(view.read_with(cx, |view, _| view.has_unsaved_changes()));
    save(&view, cx);
    assert_eq!(host.bytes("/w/a.txt"), Some(b"b\r\ncd\r\n".to_vec()));
    assert!(!view.read_with(cx, |view, _| view.has_unsaved_changes()));
    let (text, error) = message(&view, cx);
    assert!(text.starts_with("Saved"), "{text}");
    assert!(!error);
}

/// 保存する文字コードを変えると、その文字コードで書く
#[gpui_kit::test]
fn saving_after_changing_the_encoding_converts_the_text(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", "あ\n"));
    let (view, cx) = open_in(cx, &host, "/w/a.txt", |_| {});
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.send_document(
                zz_core::app::document::DocumentEvent::SetEncoding(TextEncoding::ShiftJis),
                window,
                cx,
            );
        });
    });
    save(&view, cx);
    assert_eq!(host.bytes("/w/a.txt"), Some(vec![0x82, 0xA0, b'\n']));
}

/// 書けなければ、変更は保存していないまま残り、エラーとして知らせる
#[gpui_kit::test]
fn failed_save_keeps_the_changes_and_reports_an_error(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/locked.txt", "abc\n")
            .with_unwritable("/w/locked.txt"),
    );
    let (view, cx) = open_in(cx, &host, "/w/locked.txt", |_| {});
    keys(cx, "x");
    save(&view, cx);
    assert_eq!(host.bytes("/w/locked.txt"), Some(b"abc\n".to_vec()));
    assert!(view.read_with(cx, |view, _| view.has_unsaved_changes()));
    let (text, error) = message(&view, cx);
    assert!(text.starts_with("Cannot save"), "{text}");
    assert!(error);
}

/// 表せない文字があれば保存しない（`Shift_JIS` に絵文字）
#[gpui_kit::test]
fn unrepresentable_characters_are_not_saved(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", "😀\n"));
    let (view, cx) = open_in(cx, &host, "/w/a.txt", |_| {});
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.send_document(
                zz_core::app::document::DocumentEvent::SetEncoding(TextEncoding::ShiftJis),
                window,
                cx,
            );
        });
    });
    save(&view, cx);
    assert_eq!(host.bytes("/w/a.txt"), Some("😀\n".as_bytes().to_vec()));
    assert!(message(&view, cx).1);
}

#[gpui_kit::test]
fn permissions_are_changed_through_the_file_menu(cx: &mut TestAppContext) {
    use super::FileAction;
    let host = Arc::new(MemoryHost::default().with_file("/w/run.sh", "echo\n"));
    let (view, cx) = open_in(cx, &host, "/w/run.sh", |_| {});
    let mode = |cx: &mut VisualTestContext| view.read_with(cx, |view, _| view.file_mode);
    assert_eq!(mode(cx), Some(FileMode::from_bits(0o644)));
    let act_on_file = |action, cx: &mut VisualTestContext| {
        cx.update(|window, cx| view.update(cx, |view, cx| view.file_action(action, window, cx)));
        cx.run_until_parked();
    };
    act_on_file(FileAction::ToggleExecutable, cx);
    assert_eq!(mode(cx), Some(FileMode::from_bits(0o755)));
    act_on_file(FileAction::SetMode(FileMode::from_bits(0o600)), cx);
    assert_eq!(mode(cx), Some(FileMode::from_bits(0o600)));
    assert_eq!(
        crate::host::Host::file_mode(host.as_ref(), std::path::Path::new("/w/run.sh")).ok(),
        Some(FileMode::from_bits(0o600))
    );
}

/// 文字コードを指定して開き直す（保存していない変更がなければ確かめない）
#[gpui_kit::test]
fn reopening_with_an_encoding_reads_the_file_again(cx: &mut TestAppContext) {
    use super::FileAction;
    // 「あいa」の Shift_JIS（5 バイト）
    let host =
        Arc::new(MemoryHost::default().with_bytes("/w/sjis.txt", &[0x82, 0xA0, 0x82, 0xA2, b'a']));
    let (view, cx) = open_in(cx, &host, "/w/sjis.txt", |_| {});
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.file_action(FileAction::Reopen(TextEncoding::ShiftJis), window, cx);
        });
    });
    cx.run_until_parked();
    assert!(!cx.has_pending_prompt());
    assert_eq!(text(&view, cx), "あいa");
    assert_eq!(
        view.read_with(cx, |view, _| view.document.encoding()),
        TextEncoding::ShiftJis
    );
    // UTF-16 としては読めない（奇数のバイト数）ので、知らせて元のまま
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.file_action(FileAction::Reopen(TextEncoding::Utf16Le), window, cx);
        });
    });
    cx.run_until_parked();
    assert!(!cx.has_pending_prompt());
    assert_eq!(text(&view, cx), "あいa");
    assert!(message(&view, cx).1);
}

/// `:r ファイル` は、今のファイルのフォルダから読んで次の行に差し込む
#[gpui_kit::test]
fn read_command_inserts_a_file_below_the_cursor(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", "one\ntwo\n")
            .with_file("/w/other.txt", "inserted\n"),
    );
    let (view, cx) = open_in(cx, &host, "/w/a.txt", |_| {});
    keys(cx, ":r other.txt<enter>");
    assert_eq!(text(&view, cx), "one\ninserted\ntwo\n");
    keys(cx, ":r missing.txt<enter>");
    assert_eq!(text(&view, cx), "one\ninserted\ntwo\n");
    assert!(message(&view, cx).1);
}

// MARK: 元に戻す / やり直す

/// Vim の `u` で元に戻すと、カーソルは変わり始めた所へ動く（エディタコンポーネントは動かさない）
#[gpui_kit::test]
fn undo_moves_the_cursor_to_the_change(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "one\nxyz\nthree\n", |_| {});
    keys(cx, "jdd");
    assert_eq!(text(&view, cx), "one\nthree\n");
    keys(cx, "gg");
    assert_eq!(text_cursor(&view, cx), 0);
    keys(cx, "u");
    assert_eq!(text(&view, cx), "one\nxyz\nthree\n");
    assert_eq!(text_cursor(&view, cx), 4, "消した行の頭");
    assert_eq!(mode(&view, cx), ModeKind::Normal);
}

/// `x` を元に戻す・やり直すと、どちらもその文字の位置へ動く
#[gpui_kit::test]
fn undo_and_redo_follow_a_character_change(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "abc\ndef\n", |_| {});
    keys(cx, "jlx");
    assert_eq!(text(&view, cx), "abc\ndf\n");
    keys(cx, "gg");
    keys(cx, "u");
    assert_eq!(text_cursor(&view, cx), 5);
    keys(cx, "gg<c-r>");
    assert_eq!(text(&view, cx), "abc\ndf\n");
    assert_eq!(text_cursor(&view, cx), 5);
}

// MARK: 開き直したあとの「保存していない」・読み取り専用・保存して閉じる・列の色

/// 文字コードを指定して開き直しても、中身はファイルと同じなので「保存していない」にはしない
#[gpui_kit::test]
fn reopening_with_an_encoding_leaves_the_tab_saved(cx: &mut TestAppContext) {
    use super::FileAction;
    let host = Arc::new(MemoryHost::default().with_bytes("/w/sjis.txt", &[0x82, 0xA0, 0x82, 0xA2]));
    let (view, cx) = open_in(cx, &host, "/w/sjis.txt", |_| {});
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.file_action(FileAction::Reopen(TextEncoding::ShiftJis), window, cx);
        });
    });
    cx.run_until_parked();
    assert_eq!(text(&view, cx), "あい");
    assert!(!view.read_with(cx, |view, _| view.has_unsaved_changes()));
    // そのあとの編集は「保存していない」にする
    keys(cx, "x");
    assert!(view.read_with(cx, |view, _| view.has_unsaved_changes()));
}

/// `:e!` で変更を捨てて読み直すと、「保存していない」ではなくなる
#[gpui_kit::test]
fn revert_discards_changes_and_leaves_the_tab_saved(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", "abc\n"));
    let (view, cx) = open_in(cx, &host, "/w/a.txt", |_| {});
    keys(cx, "x");
    assert!(view.read_with(cx, |view, _| view.has_unsaved_changes()));
    keys(cx, ":e!<enter>");
    assert_eq!(text(&view, cx), "abc\n");
    assert!(!view.read_with(cx, |view, _| view.has_unsaved_changes()));
    keys(cx, "x");
    assert!(view.read_with(cx, |view, _| view.has_unsaved_changes()));
}

/// 保存先のあるファイルの `:wq` は、保存して閉じる
#[gpui_kit::test]
fn write_quit_saves_and_closes_a_file(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", "abc\n"));
    let (view, cx) = open_in(cx, &host, "/w/a.txt", |_| {});
    let closes = count_close_requests(&view, cx);
    keys(cx, "x:wq<enter>");
    assert_eq!(host.bytes("/w/a.txt"), Some(b"bc\n".to_vec()));
    assert_eq!(closes.get(), 1);
}

/// 書けないファイルの `:wq` は、保存できないので閉じない
#[gpui_kit::test]
fn write_quit_keeps_the_tab_when_saving_fails(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/locked.txt", "abc\n")
            .with_unwritable("/w/locked.txt"),
    );
    let (view, cx) = open_in(cx, &host, "/w/locked.txt", |_| {});
    let closes = count_close_requests(&view, cx);
    keys(cx, "x:wq<enter>");
    assert_eq!(host.bytes("/w/locked.txt"), Some(b"abc\n".to_vec()));
    assert_eq!(closes.get(), 0);
    assert!(message(&view, cx).1);
    keys(cx, ":x<enter>");
    assert_eq!(closes.get(), 0);
}

/// スクラッチパッドの `:wq` は、保存先を選んで保存し終えてから閉じる。選ぶのをやめたら閉じない
#[gpui_kit::test]
fn write_quit_on_scratch_closes_after_the_save_dialog(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (view, cx) = open_scratch(cx, &host, "memo\n");
    let closes = count_close_requests(&view, cx);
    // やめる
    keys(cx, ":wq<enter>");
    assert!(cx.did_prompt_for_new_path());
    assert_eq!(closes.get(), 0, "保存先を選ぶ前には閉じない");
    cx.simulate_new_path_selection(|_| None);
    cx.run_until_parked();
    assert_eq!(closes.get(), 0);
    // 選ぶ
    keys(cx, ":x<enter>");
    cx.simulate_new_path_selection(|_| Some(std::path::PathBuf::from("/w/memo.txt")));
    cx.run_until_parked();
    assert_eq!(host.bytes("/w/memo.txt"), Some(b"memo\n".to_vec()));
    assert_eq!(closes.get(), 1);
}

// MARK: AI（コマンドは記憶だけの外界が受け、結果はテストが渡す）

/// AI のバーの今の段階
fn ai_stage(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> zz_core::app::ai::Stage {
    view.read_with(cx, |view, _| view.ai.stage().clone())
}

/// AI のバーを開いて指示を打ち、Enter で頼む
fn ask_ai(cx: &mut VisualTestContext, instruction: &str) {
    act(cx, super::ShowAi);
    cx.update(|window, cx| window.input(instruction, cx));
    cx.run_until_parked();
    cx.update(|window, cx| window.press("enter", cx));
    cx.run_until_parked();
}

/// 書き換えの返事は確認に出し、Cmd-Enter（Linux は Ctrl-Enter）で当てる
#[gpui_kit::test]
fn ai_rewrite_is_reviewed_then_applied(cx: &mut TestAppContext) {
    use zz_core::app::ai::Stage;
    let host = Arc::new(MemoryHost::default().with_file("/w/data.csv", "a,1\nb,2\n"));
    let (view, cx) = open_in(cx, &host, "/w/data.csv", colored);
    ask_ai(cx, "uppercase");
    let commands = host.commands();
    assert_eq!(commands.len(), 1, "{commands:?}");
    assert!(commands[0].starts_with("claude -p"), "{commands:?}");
    let prompt = host.command_input(0).unwrap_or_default();
    assert!(
        prompt.contains("uppercase") && prompt.contains("a,1"),
        "{prompt}"
    );
    assert!(matches!(ai_stage(&view, cx), Stage::Running { .. }));
    assert!(host.finish_command(0, Ok("<edit>\nA,1\nB,2\n</edit>".to_string())));
    cx.run_until_parked();
    assert!(matches!(ai_stage(&view, cx), Stage::Reviewing { .. }));
    // 当てるまではテキストは変わらない
    assert_eq!(text(&view, cx), "a,1\nb,2\n");
    cx.update(|window, cx| window.press(&primary("enter"), cx));
    cx.run_until_parked();
    assert_eq!(text(&view, cx), "A,1\nB,2\n");
}

/// 質問の答えはバーに出し、テキストは変えない
#[gpui_kit::test]
fn ai_answer_does_not_change_the_text(cx: &mut TestAppContext) {
    use zz_core::app::ai::Stage;
    let host = Arc::new(MemoryHost::default().with_file("/w/data.csv", "a,1\nb,2\n"));
    let (view, cx) = open_in(cx, &host, "/w/data.csv", colored);
    ask_ai(cx, "how many rows?");
    assert!(host.finish_command(0, Ok("<answer>\n2 rows\n</answer>".to_string())));
    cx.run_until_parked();
    assert!(matches!(ai_stage(&view, cx), Stage::Answered(answer) if answer.contains("2 rows")));
    assert_eq!(text(&view, cx), "a,1\nb,2\n");
}

/// 待っている間にバーを閉じると取り消す（コマンドは止まり、あとから結果が来ても当たらない）
#[gpui_kit::test]
fn hiding_the_ai_bar_cancels_the_running_command(cx: &mut TestAppContext) {
    use zz_core::app::ai::Stage;
    let host = Arc::new(MemoryHost::default().with_file("/w/data.csv", "a,1\n"));
    let (view, cx) = open_in(cx, &host, "/w/data.csv", colored);
    ask_ai(cx, "uppercase");
    act(cx, super::HideAi);
    assert_eq!(ai_stage(&view, cx), Stage::Hidden);
    assert!(!host.finish_command(0, Ok("<edit>\nA,1\n</edit>".to_string())));
    cx.run_until_parked();
    assert_eq!(text(&view, cx), "a,1\n");
}
