//! ステータスバー: モード・位置・選択の要約・打ちかけのキーと知らせ・改行コードなどを出し、
//! 右側のメニューで選んだものは付帯情報に渡す

use std::sync::Arc;
use std::time::Duration;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Entity, ScrollDelta, TestAppContext, VisualTestContext, point, px};
use zz_core::app::status_notice::Severity;
use zz_core::encoding::{LineEnding, TextEncoding};
use zz_core::vim::ModeKind;

use super::super::TextTab;
use super::super::status_bar::{NEW_FILE_ID, POSITION_ID, SUMMARY_ID};
use super::super::testing::{open_window, selected_tab, summary, vim_config};
use super::{open_file, untitled_session};
use crate::actions::ToggleReadOnly;
use crate::host::memory::MemoryHost;
use crate::status_parts::MODE_BADGE_ID;
use crate::test_support::{act, keys, render};

fn open<'a>(
    cx: &'a mut TestAppContext,
    text: &str,
) -> (Entity<TextTab>, &'a mut VisualTestContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open_window(cx, &host, Some(untitled_session(text)), vim_config());
    let tab = selected_tab(&workspace, cx);
    (tab, cx)
}

fn drawn(cx: &mut VisualTestContext, id: &'static str) -> bool {
    cx.update(|window, _| window.try_find(id).is_some())
}

fn position(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> String {
    tab.read_with(cx, TextTab::position)
}

fn selection_summary(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> Option<String> {
    tab.read_with(cx, TextTab::selection_summary)
}

fn status_line(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> String {
    tab.read_with(cx, |tab, cx| tab.status_line(cx).0)
}

/// ステータスバーを、モード表示・位置・改行コードのメニューと一緒に描く
#[gpui_kit::test]
fn the_status_bar_is_drawn(cx: &mut TestAppContext) {
    let (_tab, cx) = open(cx, "abc\n");
    assert!(drawn(cx, MODE_BADGE_ID));
    assert!(drawn(cx, POSITION_ID));
    assert!(drawn(cx, "line-ending"));
    assert!(drawn(cx, "encoding"));
    assert!(drawn(cx, "language"));
    assert!(drawn(cx, "read-only"));
    assert!(drawn(cx, "wrap"));
}

/// 位置は `行:列`（どちらも 1 始まり、列はタブを次のタブの位置まで進めて数える）
#[gpui_kit::test]
fn the_position_follows_the_cursor(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, "abc\n\tde\n");
    assert_eq!(position(&tab, cx), "1:1");
    keys(cx, "jl");
    assert_eq!(position(&tab, cx), "2:5", "{}", summary(&tab, cx));
}

/// 選んでいる間だけ選択の要約を出す
#[gpui_kit::test]
fn selecting_text_shows_the_selection_summary(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, "hello world\nsecond\n");
    assert_eq!(selection_summary(&tab, cx), None);
    assert!(!drawn(cx, SUMMARY_ID));
    keys(cx, "ve");
    assert_eq!(selection_summary(&tab, cx).as_deref(), Some("5 characters"));
    assert!(drawn(cx, SUMMARY_ID));
}

/// 描き直しても、テキストとカーソル・選択が同じなら、位置と選択の要約を数え直さない
#[gpui_kit::test]
fn redrawing_does_not_count_again(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, "hello world\n");
    keys(cx, "ve");
    let counted = |cx: &mut VisualTestContext| {
        tab.read_with(cx, |tab, _| {
            (tab.status.position.counted(), tab.status.summary.counted())
        })
    };
    let before = counted(cx);
    for _ in 0..3 {
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
    }
    assert_eq!(counted(cx), before);
    keys(cx, "l");
    let after = counted(cx);
    assert!(
        after.0 > before.0 && after.1 > before.1,
        "{after:?} {before:?}"
    );
}

/// 矩形選択の間は、選択の要約を出さない
#[gpui_kit::test]
fn block_selection_hides_the_selection_summary(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, "abc\ndef\n");
    keys(cx, "<c-v>jl");
    assert_eq!(selection_summary(&tab, cx), None, "{}", summary(&tab, cx));
}

/// 打ちかけのキーを、モード表示の右に出す（`:` は、パレットの入力欄に見えているので出さない）
#[gpui_kit::test]
fn pending_keys_are_shown(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, "abc\n");
    keys(cx, "2d");
    assert_eq!(status_line(&tab, cx), "2d");
    keys(cx, "<esc>:se");
    assert_eq!(status_line(&tab, cx), "");
}

/// マクロを記録している間は、そう出す
#[gpui_kit::test]
fn recording_a_macro_is_shown(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, "abc\n");
    keys(cx, "qa");
    assert_eq!(status_line(&tab, cx), "Recording @a");
}

/// 読み取り専用の切り替えを押すと、読み取り専用になる
#[gpui_kit::test]
fn clicking_the_read_only_icon_makes_the_tab_read_only(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, "abc\n");
    cx.update(|window, cx| window.click("read-only", cx));
    cx.run_until_parked();
    assert!(tab.read_with(cx, |tab, _| tab.is_read_only()));
}

/// 改行コードのメニューで選んだ改行コードを付帯情報に渡し、保存するとその改行コードで書く
#[gpui_kit::test]
fn the_line_ending_menu_chooses_how_the_file_is_saved(cx: &mut TestAppContext) {
    let (host, _, tab, cx) = open_file(cx, "/w/a.txt", "a\nb\n", vim_config());
    let crlf = LineEnding::ALL
        .iter()
        .position(|ending| *ending == LineEnding::Crlf)
        .unwrap();
    cx.update(|window, cx| window.click("line-ending", cx));
    cx.run_until_parked();
    cx.update(|window, cx| window.within("popup-menu").click(crlf, cx));
    cx.run_until_parked();
    assert!(
        tab.read_with(cx, |tab, _| tab.has_unsaved_changes()),
        "ファイルと違う形になったので、保存し直す"
    );
    act(cx, crate::actions::Save);
    cx.run_until_parked();
    assert_eq!(host.bytes("/w/a.txt"), Some(b"a\r\nb\r\n".to_vec()));
}

/// 知らせは、描いてからしばらくしたら消す（いつ消すかは Core が決める）
#[gpui_kit::test]
fn a_notice_goes_away_after_a_while(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, "abc\n");
    act(cx, ToggleReadOnly);
    render(cx);
    let switched = Some(("Switched to read-only".to_string(), Severity::Info));
    assert_eq!(notice(&tab, cx), switched);
    cx.executor().advance_clock(
        Severity::Info
            .duration()
            .saturating_sub(Duration::from_millis(1)),
    );
    cx.run_until_parked();
    assert_eq!(notice(&tab, cx), switched);
    cx.executor().advance_clock(Duration::from_millis(1));
    cx.run_until_parked();
    assert_eq!(notice(&tab, cx), None);
}

/// 誤りの知らせは、ほかの知らせより長く出す
#[gpui_kit::test]
fn an_error_notice_stays_longer(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, "abc\n");
    act(cx, ToggleReadOnly);
    keys(cx, "x");
    render(cx);
    let blocked = Some((
        "Cannot edit: the tab is read-only".to_string(),
        Severity::Error,
    ));
    assert_eq!(notice(&tab, cx), blocked);
    cx.executor().advance_clock(Severity::Info.duration());
    cx.run_until_parked();
    assert_eq!(notice(&tab, cx), blocked);
    cx.executor().advance_clock(
        Severity::Error
            .duration()
            .saturating_sub(Severity::Info.duration()),
    );
    cx.run_until_parked();
    assert_eq!(notice(&tab, cx), None);
}

/// 消す前に次の知らせを出したら、前の知らせのタイマーでは消さない（次の知らせを、その知らせの時間だけ出す）
#[gpui_kit::test]
fn a_newer_notice_is_not_cleared_by_the_older_timer(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, "abc\n");
    act(cx, ToggleReadOnly);
    render(cx);
    cx.executor().advance_clock(Severity::Info.duration() / 2);
    act(cx, ToggleReadOnly);
    render(cx);
    let editable = Some(("Switched to editable".to_string(), Severity::Info));
    assert_eq!(notice(&tab, cx), editable);
    cx.executor().advance_clock(Severity::Info.duration() / 2);
    cx.run_until_parked();
    assert_eq!(notice(&tab, cx), editable);
    cx.executor().advance_clock(Severity::Info.duration() / 2);
    cx.run_until_parked();
    assert_eq!(notice(&tab, cx), None);
}

fn notice(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> Option<(String, Severity)> {
    tab.read_with(cx, |tab, _| tab.message_text())
}

/// 無題のタブは新しいファイルではないので、新しいファイルの印を出さない
#[gpui_kit::test]
fn an_untitled_tab_has_no_new_file_mark(cx: &mut TestAppContext) {
    let (_tab, cx) = open(cx, "abc\n");
    assert!(!drawn(cx, NEW_FILE_ID));
}

/// 新しいファイルとして開いたタブ（`:e` のない名前）は、保存するまで新しいファイルの印を出す（名前の打ち間違いに
/// 気づくため）。保存したら、親のフォルダを作ってファイルを書き、出さなくなる
#[gpui_kit::test]
fn a_new_file_shows_its_mark_until_it_is_saved(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open_window(cx, &host, None, vim_config());
    keys(cx, ":e /w/sub/new.txt<enter>");
    cx.run_until_parked();
    let tab = selected_tab(&workspace, cx);
    render(cx);
    assert!(drawn(cx, NEW_FILE_ID), "{}", summary(&tab, cx));
    assert!(!tab.read_with(cx, |tab, _| tab.has_unsaved_changes()));
    act(cx, crate::actions::Save);
    cx.run_until_parked();
    assert_eq!(host.bytes("/w/sub/new.txt"), Some(Vec::new()));
    assert_eq!(host.created_folders(), [std::path::PathBuf::from("/w/sub")]);
    render(cx);
    assert!(!drawn(cx, NEW_FILE_ID));
}

// MARK: 右側のメニュー

/// ステータスバーの `button` を押してメニューを開き、`item` 番目の項目を押す（項目の ID は、メニューの中での並び。
/// 区切りや見出しも 1 つと数える）
fn choose(cx: &mut VisualTestContext, button: &'static str, item: usize) {
    cx.update(|window, cx| window.click(button, cx));
    cx.run_until_parked();
    cx.update(|window, cx| window.within("popup-menu").click(item, cx));
    cx.run_until_parked();
}

fn index_of<T: PartialEq + Copy>(items: &[T], item: T) -> usize {
    items
        .iter()
        .position(|candidate| *candidate == item)
        .expect("the item is in the menu")
}

/// ファイル `path` を外界 `host` から開く
fn open_in<'a>(
    cx: &'a mut TestAppContext,
    host: &Arc<MemoryHost>,
    path: &str,
) -> (Entity<TextTab>, &'a mut VisualTestContext) {
    let (workspace, cx) = open_window(cx, host, None, vim_config());
    super::open_path(&workspace, cx, path);
    let tab = selected_tab(&workspace, cx);
    (tab, cx)
}

fn text(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> String {
    tab.read_with(cx, |tab, _| tab.text())
}

fn unsaved(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> bool {
    tab.read_with(cx, |tab, _| tab.has_unsaved_changes())
}

/// ステータスバーの改行コードのボタンの文字
fn line_ending_button(cx: &mut VisualTestContext) -> Option<String> {
    render(cx);
    cx.update(|window, _| window.find("line-ending").label().map(str::to_string))
}

/// 文字コードのメニューで選んだ文字コードを付帯情報に渡し、保存するとその文字コードで書く（中身は変えない）
#[gpui_kit::test]
fn the_encoding_menu_chooses_how_the_file_is_saved(cx: &mut TestAppContext) {
    let (host, _, tab, cx) = open_file(cx, "/w/a.txt", "あ\n", vim_config());
    // 見出し（0）のあとに保存する文字コード
    choose(
        cx,
        "encoding",
        1 + index_of(&TextEncoding::ALL, TextEncoding::ShiftJis),
    );
    assert!(unsaved(&tab, cx), "{}", summary(&tab, cx));
    assert_eq!(text(&tab, cx), "あ\n", "中身は変えない");
    act(cx, crate::actions::Save);
    cx.run_until_parked();
    assert_eq!(host.bytes("/w/a.txt"), Some(vec![0x82, 0xA0, b'\n']));
}

/// 文字コードの項目のツールチップは、保存する文字コードだと言う 1 行
#[gpui_kit::test]
fn the_encoding_tooltip_says_it_is_the_encoding_for_saving(cx: &mut TestAppContext) {
    let (_, _, _tab, cx) = open_file(cx, "/w/a.txt", "あ\n", vim_config());
    render(cx);
    let tooltip = cx.update(|window, _| window.find("encoding").description().map(str::to_string));
    assert_eq!(tooltip.as_deref(), Some("Encoding for saving"));
}

/// Excel / スプレッドシート型の CSV（行は CRLF・セルの中は LF）は、ボタンにそう出す。表でセルを編集して保存すると、
/// 行は CRLF・セルの中は LF で書き、ほかの改行は変わらない
#[gpui_kit::test]
fn an_excel_style_csv_keeps_crlf_rows_and_lf_in_cells(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/cells.csv", "a,\"p\nq\"\r\nc,d\r\n"));
    let (tab, cx) = open_in(cx, &host, "/w/cells.csv");
    assert_eq!(line_ending_button(cx).as_deref(), Some("CRLF / LF"));
    keys(cx, "jsz<s-enter>w<esc>");
    assert_eq!(
        text(&tab, cx),
        "a,\"p\nq\"\n\"z\nw\",d\n",
        "{}",
        summary(&tab, cx)
    );
    act(cx, crate::actions::Save);
    cx.run_until_parked();
    assert_eq!(
        host.bytes("/w/cells.csv"),
        Some(b"a,\"p\nq\"\r\n\"z\nw\",d\r\n".to_vec())
    );
}

/// 改行コードがばらばらのファイルは、ボタンにそう出す。足した行だけ既定（多いほう）で書き、ほかの行は元のまま
#[gpui_kit::test]
fn a_mixed_file_keeps_each_line_ending_and_adds_the_majority(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_bytes("/w/a.txt", b"a\r\nb\nc\r\n"));
    let (tab, cx) = open_in(cx, &host, "/w/a.txt");
    assert_eq!(line_ending_button(cx).as_deref(), Some("CRLF (mixed)"));
    keys(cx, "oX<esc>");
    assert_eq!(text(&tab, cx), "a\nX\nb\nc\n");
    act(cx, crate::actions::Save);
    cx.run_until_parked();
    assert_eq!(host.bytes("/w/a.txt"), Some(b"a\r\nX\r\nb\nc\r\n".to_vec()));
    // 保存した内容が次の元になる（まだ混在している）
    assert_eq!(line_ending_button(cx).as_deref(), Some("CRLF (mixed)"));
}

/// 混在したファイルでメニューから CRLF を選んで保存すると、すべて CRLF になる（メニューの先頭は今の状態）
#[gpui_kit::test]
fn choosing_crlf_for_a_mixed_file_makes_every_line_crlf(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_bytes("/w/a.txt", b"a\r\nb\nc\r\n"));
    let (tab, cx) = open_in(cx, &host, "/w/a.txt");
    choose(
        cx,
        "line-ending",
        1 + index_of(&LineEnding::ALL, LineEnding::Crlf),
    );
    assert_eq!(line_ending_button(cx).as_deref(), Some("CRLF"));
    assert!(unsaved(&tab, cx));
    act(cx, crate::actions::Save);
    cx.run_until_parked();
    assert_eq!(host.bytes("/w/a.txt"), Some(b"a\r\nb\r\nc\r\n".to_vec()));
}

/// メニューで選んだあとも、キーは本文（Vim）に届く
#[gpui_kit::test]
fn keys_reach_the_text_again_after_choosing_from_a_menu(cx: &mut TestAppContext) {
    let (_, _, tab, cx) = open_file(cx, "/w/a.txt", "abc\n", vim_config());
    choose(
        cx,
        "line-ending",
        index_of(&LineEnding::ALL, LineEnding::Crlf),
    );
    keys(cx, "x");
    assert_eq!(text(&tab, cx), "bc\n", "{}", summary(&tab, cx));
}

/// 言語のメニューを開き、`label` の項目を見える所まで巻いてから押す。言語のメニューは長いのでスクロールでき、
/// 開くと選んでいる項目が上の端に来る（それより上の項目や、下のほうの項目は、巻かないと押せない）
fn choose_language(cx: &mut VisualTestContext, label: &str) {
    cx.update(|window, cx| window.click("language", cx));
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.render_frame(cx);
        let middle = window.find("popup-menu").bounds().center();
        let item = window.within("popup-menu").find_by_label(label);
        let delta = point(px(0.), middle.y - item.bounds().center().y);
        window.scroll("popup-menu", ScrollDelta::Pixels(delta), cx);
        let id = item.path().last().cloned().expect("a menu item has an id");
        window.within("popup-menu").click(id, cx);
    });
    cx.run_until_parked();
}

/// CSV は、表で見せるもの（CSV）と色分けしたテキストで見せるもの（CSV (Text View)）を言語のメニューで選ぶ
#[gpui_kit::test]
fn the_language_menu_switches_a_csv_between_table_and_text_view(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.csv", "a,b\nc,d\n"));
    let (tab, cx) = open_in(cx, &host, "/w/a.csv");
    assert!(tab.read_with(cx, |tab, _| tab.shows_table()));
    choose_language(cx, "CSV (Text View)");
    assert!(!tab.read_with(cx, |tab, _| tab.shows_table()));
    choose_language(cx, "CSV");
    assert!(tab.read_with(cx, |tab, _| tab.shows_table()));
}

/// 言語のメニューで表とテキストを替えたあとも、キーは今見せているほうに届く（メニューは、開く前にフォーカスの
/// あった所へフォーカスを戻す）
#[gpui_kit::test]
fn keys_reach_the_shown_body_after_the_language_menu_switches_it(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.csv", "a,b\nc,d\n"));
    let (tab, cx) = open_in(cx, &host, "/w/a.csv");
    choose_language(cx, "CSV (Text View)");
    keys(cx, "x");
    assert_eq!(text(&tab, cx), ",b\nc,d\n", "{}", summary(&tab, cx));
    choose_language(cx, "CSV");
    assert_eq!(position(&tab, cx), "A1");
    keys(cx, "jl");
    assert_eq!(position(&tab, cx), "B2");
    assert_eq!(text(&tab, cx), ",b\nc,d\n");
}

/// ほかの言語を選ぶと、その言語として色を付け直す（中身は変えない）
#[gpui_kit::test]
fn the_language_menu_changes_the_language_of_the_tab(cx: &mut TestAppContext) {
    let (_, _, tab, cx) = open_file(cx, "/w/notes.txt", "{\"a\": 1}\n", vim_config());
    choose_language(cx, "JSON");
    assert_eq!(tab.read_with(cx, |tab, _| tab.language_name()), "JSON");
    assert_eq!(text(&tab, cx), "{\"a\": 1}\n");
}

// MARK: 位置とモード表示

/// 列のタブの位置は、そのタブのタブの幅で決まる（`:set ts` で変えたら数え直す）。テキストを変えても数え直す
#[gpui_kit::test]
fn the_column_follows_the_tab_width_and_edits(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, "ab\tc\n");
    keys(cx, ":set ts=4<enter>$");
    assert_eq!(position(&tab, cx), "1:5", "{}", summary(&tab, cx));
    keys(cx, ":set ts=8<enter>");
    assert_eq!(position(&tab, cx), "1:9", "{}", summary(&tab, cx));
    // タブ文字を消すと、行末の列が前へずれる
    keys(cx, "hx$");
    assert_eq!(position(&tab, cx), "1:3", "{}", summary(&tab, cx));
}

/// 選んでいる間も、ブロックカーソルを描いている文字の位置を出す（選択の端（カーソルの文字の後ろ）ではない。
/// Neovim のルーラーと同じ数）
#[gpui_kit::test]
fn selecting_shows_the_cursor_position(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, "hello world\nsecond\n");
    keys(cx, "wve");
    assert_eq!(position(&tab, cx), "1:11");
    // 短い行へ移ると、Visual モードでは行の最後の文字の後ろ（改行の上）に止まる
    keys(cx, "j");
    assert_eq!(position(&tab, cx), "2:7");
    keys(cx, "<esc>");
    assert_eq!(position(&tab, cx), "2:6");
}

/// Vim を使わないときは、選択の動く側の端（文字の間のカーソル）の位置
#[gpui_kit::test]
fn selecting_without_vim_shows_the_caret_position(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let mut config = vim_config();
    config.keymap = zz_core::config::KeyStyle::Plain;
    let (workspace, cx) = open_window(cx, &host, Some(untitled_session("hello world\n")), config);
    let tab = selected_tab(&workspace, cx);
    cx.update(|window, cx| {
        window.press("shift-right", cx);
        window.press("shift-right", cx);
    });
    assert_eq!(position(&tab, cx), "1:3", "{}", summary(&tab, cx));
}

/// Vim の `ga` `g8` は、カーソルの文字の番号・UTF-8 のバイトをステータスバーの知らせに出す（エラーの色にしない）
#[gpui_kit::test]
fn ga_and_g8_show_the_character_under_the_cursor(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, "a€\n");
    keys(cx, "lga");
    assert_eq!(
        notice(&tab, cx),
        Some((
            "<€> 8364, Hex 20ac, Octal 20254".to_string(),
            Severity::Info
        ))
    );
    keys(cx, "g8");
    assert_eq!(
        notice(&tab, cx),
        Some(("e2 82 ac".to_string(), Severity::Info))
    );
}

/// モード表示は Vim の今のモード（色はモードごとにテーマが決める）
#[gpui_kit::test]
fn the_badge_follows_each_vim_mode(cx: &mut TestAppContext) {
    let (tab, cx) = open(cx, "one two\nthree\n");
    for (typed, expected) in [
        ("", ModeKind::Normal),
        ("i", ModeKind::Insert),
        ("<esc>R", ModeKind::Replace),
        ("<esc>v", ModeKind::Visual),
        ("<esc>V", ModeKind::VisualLine),
        ("<esc><c-v>", ModeKind::VisualBlock),
        ("<esc>:", ModeKind::CommandLine),
    ] {
        keys(cx, typed);
        assert_eq!(
            tab.read_with(cx, TextTab::badge_mode),
            Some(expected),
            "{typed}"
        );
    }
}

/// Vim を使わないときは、モード表示に色を付けない（モードを持たない）
#[gpui_kit::test]
fn the_badge_has_no_mode_when_vim_is_off(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let mut config = vim_config();
    config.keymap = zz_core::config::KeyStyle::Plain;
    let (workspace, cx) = open_window(cx, &host, Some(untitled_session("one\n")), config);
    let tab = selected_tab(&workspace, cx);
    assert_eq!(tab.read_with(cx, TextTab::badge_mode), None);
    render(cx);
    assert!(drawn(cx, MODE_BADGE_ID));
}
