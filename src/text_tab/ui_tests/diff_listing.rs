//! 差分の一覧を見せるテキストのタブ: 一覧だけの決まり（読み取り専用・ステータスバーの位置・`]c` `[c`・コピーと
//! ヤンク・行へ動く・折り返し・タブを離れる・保存と表とプレビューを止める・行の飾り）を、入口ごとに確かめる

use std::sync::Arc;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::app::change_marks::Setting;
use zz_core::app::diff::{Diff, DiffInput, LineKind, Listing, Listings};
use zz_core::app::find::BarState;
use zz_core::layout::gutter::LineNumbers;
use zz_core::layout::row_labels::{RowBackground, RowSign};
use zz_core::layout::scroll::SoftWrap;
use zz_core::pattern::Direction;
use zz_core::vim::ModeKind;

use super::super::TextTab;
use super::super::status_bar::POSITION_ID;
use super::super::testing::{summary, text_pane_config};
use crate::host::memory::MemoryHost;
use crate::test_support::{act, clipboard, clipboard_key, keys, press, render};

fn side(title: &str, text: &str) -> DiffInput {
    DiffInput {
        title: title.into(),
        text: text.into(),
    }
}

/// `old`（変更前）と `new`（変更後）の、変更箇所だけの上下の一覧
fn listing(old: &str, new: &str) -> Listing {
    let (mut diff, job) = Diff::new(side("old.txt", old), side("new.txt", new));
    assert!(diff.finish(job.run()));
    let unified = match diff.listings() {
        Some(Listings::Unified(listing)) => Some(listing),
        Some(Listings::Split { .. }) | None => None,
    };
    unified.expect("上下の一覧がある")
}

/// `old`（変更前）と `new`（変更後）の、変更箇所だけを左右に並べた左の一覧
fn left_listing(old: &str, new: &str) -> Listing {
    let (mut diff, job) = Diff::new(side("old.txt", old), side("new.txt", new));
    assert!(diff.finish(job.run()));
    diff.toggle_layout();
    let left = match diff.listings() {
        Some(Listings::Split { left, .. }) => Some(left),
        Some(Listings::Unified(_)) | None => None,
    };
    left.expect("左右の一覧がある")
}

/// 1〜30 の行のうち、2・3 行目を変え、15 行目を消し、25 行目の後ろに足した差分（変更箇所だけの一覧は、9 行目が
/// 7〜11 行目を省いた印）
fn thirty() -> (String, String) {
    let old: String = (1..=30).map(|n| n.to_string() + "\n").collect();
    let new: String = (1..=30)
        .filter(|&n| n != 15)
        .flat_map(|n| match n {
            2 | 3 => vec![format!("{n}x\n")],
            25 => vec![format!("{n}\n"), "new\n".to_string()],
            _ => vec![format!("{n}\n")],
        })
        .collect();
    (old, new)
}

/// 一覧を見せるテキストのタブを、見えないウインドウに出す（折り返すかは `wrap`）
fn open_with(
    cx: &mut TestAppContext,
    listing: Listing,
    wrap: bool,
) -> (Entity<TextTab>, &mut VisualTestContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::shortcuts::bind(cx);
        crate::theme::load(cx);
    });
    let host: Arc<dyn crate::host::Host> = Arc::new(MemoryHost::default());
    let (tab, cx) = cx.add_window_view(|window, cx| {
        TextTab::diff_listing(text_pane_config(), host, listing, wrap, window, cx)
    });
    cx.update(|window, cx| {
        window.activate_window();
        tab.update(cx, |tab, cx| tab.on_selected(window, cx));
    });
    cx.run_until_parked();
    render(cx);
    (tab, cx)
}

fn open(cx: &mut TestAppContext) -> (Entity<TextTab>, &mut VisualTestContext) {
    let (old, new) = thirty();
    open_with(cx, listing(&old, &new), true)
}

fn text(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> String {
    tab.read_with(cx, |tab, _| tab.text())
}

fn cursor_row(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> usize {
    tab.read_with(cx, TextTab::cursor_row)
}

/// カーソルのある行の中身
fn cursor_line(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> String {
    let row = cursor_row(tab, cx);
    text(tab, cx)
        .split('\n')
        .nth(row)
        .unwrap_or_default()
        .to_string()
}

fn position(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> String {
    tab.read_with(cx, TextTab::position)
}

fn drawn(cx: &mut VisualTestContext, id: &'static str) -> bool {
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.try_find(id).is_some()
    })
}

/// 一覧は読み取り専用: テキストを変えるキーは止めて知らせ、一覧は変わらない
#[gpui_kit::test]
fn a_diff_listing_is_read_only(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx);
    let before = text(&tab, cx);
    keys(cx, "dd");
    assert!(tab.read_with(cx, |tab, _| tab.message().is_some()));
    keys(cx, "xihello<esc>");
    assert_eq!(text(&tab, cx), before, "{}", summary(&tab, cx));
    assert!(tab.read_with(cx, |tab, _| tab.is_read_only()));
}

/// ステータスバーの位置は、一覧の行が指すファイルの行（省いた印の行では出さない）。言語などのメニューは出さない
#[gpui_kit::test]
fn the_status_bar_shows_the_line_in_the_file(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx);
    assert_eq!(position(&tab, cx), "1:1");
    // 消した 2 行目は変更前の 2 行目、足した 2x は変更後の 2 行目
    keys(cx, "j");
    assert_eq!(cursor_line(&tab, cx), "2");
    assert_eq!(position(&tab, cx), "2:1");
    keys(cx, "2j");
    assert_eq!(cursor_line(&tab, cx), "2x");
    assert_eq!(position(&tab, cx), "2:1");
    keys(cx, "9G");
    assert_eq!(cursor_line(&tab, cx), "⋯ 5 lines");
    assert_eq!(position(&tab, cx), "");
    assert!(drawn(cx, POSITION_ID));
    assert!(!drawn(cx, "language"));
    assert!(!drawn(cx, "line-ending"));
}

/// `]c` `[c` は一覧の変更の始まりへ動く（最後の変更からは動かない）
#[gpui_kit::test]
fn bracket_c_jumps_between_changes(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx);
    keys(cx, "]c");
    assert_eq!(cursor_row(&tab, cx), 1);
    keys(cx, "]c");
    assert_eq!(cursor_line(&tab, cx), "15");
    keys(cx, "]c");
    assert_eq!(cursor_line(&tab, cx), "new");
    keys(cx, "]c");
    assert_eq!(cursor_line(&tab, cx), "new");
    keys(cx, "2[c");
    assert_eq!(cursor_row(&tab, cx), 1);
}

/// パレットの次の変更 / 前の変更（[`TextTab::jump_to_change`]）も、`]c` `[c` と同じ行へ動く
#[gpui_kit::test]
fn jumping_to_a_change_goes_to_the_same_rows_as_bracket_c(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx);
    let jump = |direction, cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            tab.update(cx, |tab, cx| tab.jump_to_change(direction, window, cx));
        });
    };
    jump(Direction::Forward, cx);
    assert_eq!(cursor_row(&tab, cx), 1);
    jump(Direction::Forward, cx);
    assert_eq!(cursor_line(&tab, cx), "15");
    jump(Direction::Backward, cx);
    assert_eq!(cursor_row(&tab, cx), 1);
    jump(Direction::Backward, cx);
    assert_eq!(cursor_row(&tab, cx), 1);
}

/// Vim のヤンク（行単位）は、省いた印の行を除いて写し、末尾は改行
#[gpui_kit::test]
fn yanking_leaves_out_skipped_lines(cx: &mut TestAppContext) {
    let (_tab, cx) = open(cx);
    keys(cx, "ggVGy");
    let copied = clipboard(cx).unwrap_or_default();
    assert!(!copied.contains('⋯'), "{copied}");
    assert_eq!(copied.lines().count(), 25 - 3);
    assert!(copied.ends_with("28\n"), "{copied}");
}

/// アプリのコピーも、省いた印の行と最後の改行がない印を除いて写す
#[gpui_kit::test]
fn copying_leaves_out_markers(cx: &mut TestAppContext) {
    let (_tab, cx) = open_with(cx, listing("a\nb\n", "a\nb"), true);
    keys(cx, "ggVG");
    press(cx, &clipboard_key("c"));
    assert_eq!(clipboard(cx).as_deref(), Some("a\nb\nb"));
}

/// 行へ動く（[`TextTab::go_to_row`]）と、その行の頭にカーソルを置く。一覧の外は最後の行
#[gpui_kit::test]
fn going_to_a_row_places_the_cursor_at_its_start(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx);
    let go = |row, cx: &mut VisualTestContext| {
        cx.update(|window, cx| tab.update(cx, |tab, cx| tab.go_to_row(row, window, cx)));
    };
    go(4, cx);
    assert_eq!(cursor_row(&tab, cx), 4);
    assert!(tab.read_with(cx, |tab, _| tab.text_cursor() > 0));
    go(10_000, cx);
    let last = text(&tab, cx).split('\n').count() - 1;
    assert_eq!(cursor_row(&tab, cx), last);
}

/// 一覧の行の情報（[`TextTab::listing_lines`]）は、一覧の行ごとに 1 つ
#[gpui_kit::test]
fn listing_lines_follow_the_rows(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx);
    let lines = tab.read_with(cx, |tab, _| tab.listing_lines());
    let lines = lines.expect("一覧の行の情報がある");
    assert_eq!(lines.len(), text(&tab, cx).split('\n').count());
    assert_eq!(lines[1].kind, LineKind::Removed);
}

/// 折り返しは作るときに決め、あとで切り替えられる（本文の画面の見せ方も変わる）
#[gpui_kit::test]
fn soft_wrap_is_chosen_at_creation_and_can_be_switched(cx: &mut TestAppContext) {
    let (old, new) = thirty();
    let (tab, cx) = open_with(cx, listing(&old, &new), false);
    let wrapping = |cx: &mut VisualTestContext| {
        tab.read_with(cx, |tab, cx| {
            (
                tab.soft_wraps(),
                tab.pane()
                    .read(cx)
                    .drawn_screen()
                    .map(|screen| screen.soft_wrap),
            )
        })
    };
    assert_eq!(wrapping(cx), (false, Some(SoftWrap::Off)));
    cx.update(|window, cx| tab.update(cx, |tab, cx| tab.set_soft_wrap(true, window, cx)));
    render(cx);
    assert_eq!(wrapping(cx), (true, Some(SoftWrap::On)));
}

/// タブを離れたら、Visual モードを抜ける
#[gpui_kit::test]
fn leaving_the_tab_ends_visual_mode(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx);
    keys(cx, "vj");
    assert_eq!(tab.read_with(cx, |tab, _| tab.mode()), ModeKind::Visual);
    cx.update(|window, cx| tab.update(cx, |tab, cx| tab.on_left(window, cx)));
    assert_eq!(tab.read_with(cx, |tab, _| tab.mode()), ModeKind::Normal);
}

/// 一覧には `:` のパレットを出す所がないので、`:` で打つ文字は一覧の Vim が持ち、ステータスバーに出す
#[gpui_kit::test]
fn the_command_line_is_typed_in_the_listing_and_shown_in_the_status_bar(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx);
    keys(cx, ":se");
    assert_eq!(
        tab.read_with(cx, |tab, _| tab.message()).as_deref(),
        Some(":se")
    );
    keys(cx, "<esc>");
    assert_eq!(tab.read_with(cx, |tab, _| tab.message()), None);
    assert_eq!(tab.read_with(cx, |tab, _| tab.mode()), ModeKind::Normal);
}

/// `/` `?` は、ほかのテキストのタブと同じく検索バーで打つ（`:` と違い、ステータスバーには出さない）。打つたびに
/// 一致へ動き、Enter で一致へ動いてバーを閉じ、`n` `N` が同じパターンで続ける
#[gpui_kit::test]
fn slash_searches_in_the_find_bar_and_n_continues(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx);
    let bar = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            let tab = tab.read(cx);
            let (typed, focused) = tab.find().pattern_field(window, cx);
            (tab.find().machine().state(), typed, focused)
        })
    };
    keys(cx, "/x");
    assert_eq!(bar(cx), (BarState::Open, "x".to_string(), true));
    assert_eq!(tab.read_with(cx, |tab, _| tab.message()), None);
    assert_eq!(cursor_line(&tab, cx), "2x", "{}", summary(&tab, cx));
    keys(cx, "<enter>");
    assert_eq!(bar(cx), (BarState::Hidden, "x".to_string(), false));
    assert_eq!(tab.read_with(cx, |tab, _| tab.mode()), ModeKind::Normal);
    assert_eq!(cursor_line(&tab, cx), "2x");
    keys(cx, "n");
    assert_eq!(cursor_line(&tab, cx), "3x", "{}", summary(&tab, cx));
    keys(cx, "N");
    assert_eq!(cursor_line(&tab, cx), "2x");
    keys(cx, "G?2x<enter>");
    assert_eq!(cursor_line(&tab, cx), "2x", "{}", summary(&tab, cx));
}

/// `:w` は書かずに知らせる（保存先も尋ねない）
#[gpui_kit::test]
fn writing_is_refused(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx);
    keys(cx, ":w<enter>");
    let message = tab.read_with(cx, |tab, _| tab.message());
    assert_eq!(
        message.as_deref(),
        Some("Cannot save: the tab is read-only")
    );
    assert!(!cx.did_prompt_for_new_path());
}

/// `:w ファイル` も書かずに知らせる
#[gpui_kit::test]
fn writing_a_copy_is_refused(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx);
    keys(cx, ":w copy.txt<enter>");
    let message = tab.read_with(cx, |tab, _| tab.message());
    assert_eq!(
        message.as_deref(),
        Some("Cannot save: the tab is read-only")
    );
}

/// 保存のショートカット（アプリの保存）も、保存先を尋ねずに知らせる
#[gpui_kit::test]
fn the_save_command_is_refused(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx);
    cx.update(|window, cx| tab.update(cx, |tab, cx| tab.save(window, cx)));
    let message = tab.read_with(cx, |tab, _| tab.message());
    assert_eq!(
        message.as_deref(),
        Some("Cannot save: the tab is read-only")
    );
    assert!(!cx.did_prompt_for_new_path());
}

/// 名前を付けて保存も、保存先を尋ねずに知らせる
#[gpui_kit::test]
fn saving_as_is_refused(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx);
    cx.update(|window, cx| tab.update(cx, |tab, cx| tab.save_as(window, cx)));
    let message = tab.read_with(cx, |tab, _| tab.message());
    assert_eq!(
        message.as_deref(),
        Some("Cannot save: the tab is read-only")
    );
    assert!(!cx.did_prompt_for_new_path());
}

/// `:wq` は、失うものがないので書かずに閉じる
#[gpui_kit::test]
fn write_and_quit_closes_without_writing(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx);
    let closed = std::rc::Rc::new(std::cell::Cell::new(false));
    let _subscription = cx.update(|_, cx| {
        let closed = closed.clone();
        cx.subscribe(&tab, move |_, event: &super::super::TextTabEvent, _| {
            if matches!(event, super::super::TextTabEvent::CloseRequested) {
                closed.set(true);
            }
        })
    });
    keys(cx, ":wq<enter>");
    assert!(closed.get(), "{}", summary(&tab, cx));
    assert!(!cx.did_prompt_for_new_path());
}

/// プレビューの切り替えは、プレビューを出さない
#[gpui_kit::test]
fn the_preview_is_not_shown(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx);
    act(cx, crate::actions::TogglePreview);
    keys(cx, ":set preview<enter>");
    assert!(!tab.read_with(cx, |tab, _| tab.shows_preview()));
    assert!(!tab.read_with(cx, |tab, _| tab.shows_table()));
}

/// 本文の画面は、行番号の代わりに行の飾りの欄を出し、変更箇所の印は出さない
#[gpui_kit::test]
fn the_pane_draws_row_labels_instead_of_line_numbers(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx);
    let options = tab.read_with(cx, |tab, _| tab.pane_options());
    assert!(
        matches!(options.line_numbers, LineNumbers::Labeled(_)),
        "{:?}",
        options.line_numbers
    );
    assert_eq!(options.change_marks, Setting::Off);
    let labels = tab.read_with(cx, |tab, cx| tab.pane().read(cx).drawn_labels());
    let second = labels.get(1).and_then(|(_, _, label)| *label);
    assert_eq!(
        second.map(|label| (label.old, label.new, label.sign, label.background)),
        Some((Some(2), None, RowSign::Minus, RowBackground::Removed))
    );
    // 設定を読み直しても、行の飾りの欄のまま
    cx.update(|window, cx| {
        tab.update(cx, |tab, cx| tab.set_config(text_pane_config(), window, cx));
    });
    let options = tab.read_with(cx, |tab, _| tab.pane_options());
    assert!(matches!(options.line_numbers, LineNumbers::Labeled(_)));
}

/// 一覧の最後の行は、改行で終わるテキストの後ろの空の行（右にだけある印の場所を空けた、左の空き行）でも描く
/// （左右の行がそろうように）
#[gpui_kit::test]
fn the_last_row_is_drawn_even_after_the_final_newline(cx: &mut TestAppContext) {
    let (tab, cx) = open_with(cx, left_listing("a\nb\n", "a\nb"), false);
    assert_eq!(text(&tab, cx), "a\nb\n", "{}", summary(&tab, cx));
    let labels = tab.read_with(cx, |tab, cx| tab.pane().read(cx).drawn_labels());
    let last = labels
        .last()
        .map(|(line, _, label)| (*line, label.map(|label| label.background)));
    assert_eq!(last, Some((2, Some(RowBackground::Filler))), "{labels:?}");
}

/// ステータスバーを外側に任せると、自分では描かない
#[gpui_kit::test]
fn a_delegated_status_bar_is_not_drawn(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx);
    assert!(drawn(cx, POSITION_ID));
    tab.update(cx, TextTab::place_in_split);
    assert!(!drawn(cx, POSITION_ID));
}

/// いちばん上の行を決めてスクロールできる（左右に並べた一覧をそろえる）
#[gpui_kit::test]
fn scrolling_to_a_line_moves_the_top(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx);
    tab.update(cx, |tab, cx| tab.scroll_to_line(5, cx));
    render(cx);
    assert_eq!(tab.read_with(cx, TextTab::top_line), 5);
}

/// 差分の一覧でも、検索バーの一致を溝に描く（変更箇所のマークはない）
#[gpui_kit::test]
fn the_ruler_draws_the_matches_of_the_find_bar(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx);
    act(cx, crate::actions::OpenFind);
    keys(cx, "x");
    render(cx);
    let (matches, changes) = cx.update(|_, cx| {
        let pane = tab.read(cx).pane().read(cx);
        (pane.ruler_match_count(), pane.ruler_changes())
    });
    assert_ne!(matches, 0, "{}", summary(&tab, cx));
    assert_eq!(changes, Vec::new());
}
