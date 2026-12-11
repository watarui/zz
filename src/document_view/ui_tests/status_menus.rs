//! ステータスバーの右側のメニュー（アクセス権・言語・改行コード・文字コード）。
//!
//! 項目を押して選ぶ。メニューの項目の ID は、メニューの中での並び（区切りや見出しも 1 つと数える）。

use std::path::Path;
use std::sync::Arc;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Entity, ScrollDelta, TestAppContext, VisualTestContext, point, px};
use zz_core::config::AppConfig;
use zz_core::encoding::{FileMode, LineEnding, TextEncoding};

use super::super::{DocumentView, FileOp};
use super::{keys, message, open, open_in, open_untitled, save, table, text};
use crate::host::Host as _;
use crate::host::memory::MemoryHost;

/// 改行コードのメニューの並び
const LINE_ENDINGS: [LineEnding; 3] = LineEnding::ALL;

/// 文字コードのメニュー: 見出し（0）のあとに保存する文字コード、区切りと見出しのあとに開き直す文字コード
fn save_encoding_item(encoding: TextEncoding) -> usize {
    1 + index_of(&TextEncoding::ALL, encoding)
}

fn reopen_encoding_item(encoding: TextEncoding) -> usize {
    TextEncoding::ALL.len() + 3 + index_of(&TextEncoding::ALL, encoding)
}

/// アクセス権のメニュー: よく使う組み合わせのあとに区切り、そのあとに実行できるかの切り替え
fn mode_item(mode: FileMode) -> usize {
    index_of(&FileMode::PRESETS, mode)
}

const TOGGLE_EXECUTABLE_ITEM: usize = FileMode::PRESETS.len() + 1;

fn index_of<T: PartialEq + Copy>(items: &[T], item: T) -> usize {
    items
        .iter()
        .position(|candidate| *candidate == item)
        .expect("the item is in the menu")
}

/// ステータスバーの `button` を押してメニューを開き、`item` 番目の項目を押す
fn choose(cx: &mut VisualTestContext, button: &'static str, item: usize) {
    cx.update(|window, cx| window.click(button, cx));
    cx.run_until_parked();
    cx.update(|window, cx| window.within("popup-menu").click(item, cx));
    cx.run_until_parked();
}

fn line_ending(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> LineEnding {
    view.read_with(cx, |view, _| view.document.line_endings().line)
}

fn encoding(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> TextEncoding {
    view.read_with(cx, |view, _| view.document.encoding())
}

fn unsaved(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> bool {
    view.read_with(cx, |view, _| view.has_unsaved_changes())
}

fn host_with(path: &str, text: &str) -> Arc<MemoryHost> {
    Arc::new(MemoryHost::default().with_file(path, text))
}

// MARK: 改行コード・文字コード

#[gpui_kit::test]
fn the_line_ending_menu_chooses_how_the_file_is_saved(cx: &mut TestAppContext) {
    let host = host_with("/w/a.txt", "a\nb\n");
    let (view, cx) = open_in(cx, &host, "/w/a.txt", |_| {});
    choose(cx, "line-ending", index_of(&LINE_ENDINGS, LineEnding::Crlf));
    assert_eq!(line_ending(&view, cx), LineEnding::Crlf);
    assert!(
        unsaved(&view, cx),
        "ファイルと違う形になったので、保存し直す"
    );
    save(&view, cx);
    assert_eq!(host.bytes("/w/a.txt"), Some(b"a\r\nb\r\n".to_vec()));
}

#[gpui_kit::test]
fn the_encoding_menu_chooses_how_the_file_is_saved(cx: &mut TestAppContext) {
    let host = host_with("/w/a.txt", "あ\n");
    let (view, cx) = open_in(cx, &host, "/w/a.txt", |_| {});
    choose(cx, "encoding", save_encoding_item(TextEncoding::ShiftJis));
    assert_eq!(encoding(&view, cx), TextEncoding::ShiftJis);
    assert!(unsaved(&view, cx));
    assert_eq!(text(&view, cx), "あ\n", "中身は変えない");
    save(&view, cx);
    assert_eq!(host.bytes("/w/a.txt"), Some(vec![0x82, 0xA0, b'\n']));
}

/// 文字コードの項目のツールチップ（「保存する文字コード」と、記録があればその下の 1 行）。描いたボタンの説明
/// （マウスを載せると出る文）として読む
fn encoding_tooltip(cx: &mut VisualTestContext) -> Option<String> {
    cx.update(|window, _| window.find("encoding").description().map(str::to_string))
}

/// 読んだときの符号の記録があれば、文字コードの項目のツールチップに 1 行足す（開いたときは何も知らせないので、
/// 効いているかはここで分かる）。行の数は読んだときのバイト列で書く行、字の数はこのファイルの符号で書く字
#[gpui_kit::test]
fn the_encoding_tooltip_tells_how_many_lines_are_written_as_read(cx: &mut TestAppContext) {
    // 「≒」は 13 区（8790）と JIS X 0208（81E0）の両方で出てくるので、符号の表に入らない（その行はバイト列で
    // 持つ）。「髙」は NEC 選定（EEE0）だけなので、表に入る（標準は FBFC）
    let bytes = [
        0x87, 0x90, 0xEE, 0xE0,
        b'\n', // ≒髙（表では元どおりにならないので、バイト列で持つ）
        0x81, 0xE0, b'\n', // ≒（標準の符号なので、持たない）
        b'a', b'\n', 0x87, 0x90, b'b', b'\n', // ≒b（バイト列で持つ）
    ];
    let host = Arc::new(MemoryHost::default().with_bytes("/w/a.txt", &bytes));
    let (view, cx) = open_in(cx, &host, "/w/a.txt", |_| {});
    assert_eq!(encoding(&view, cx), TextEncoding::ShiftJis);
    assert_eq!(text(&view, cx), "≒髙\n≒\na\n≒b\n");
    assert_eq!(
        encoding_tooltip(cx).as_deref(),
        Some("Encoding for saving\nWritten as read: 2 lines, 1 characters")
    );
}

/// ふつうのファイル（記録がない）のツールチップは、今までどおりの 1 行
#[gpui_kit::test]
fn the_encoding_tooltip_of_a_plain_file_is_unchanged(cx: &mut TestAppContext) {
    let host = host_with("/w/a.txt", "あ\n");
    let (_view, cx) = open_in(cx, &host, "/w/a.txt", |_| {});
    assert_eq!(encoding_tooltip(cx).as_deref(), Some("Encoding for saving"));
}

/// ステータスバーの改行コードのボタンの文字
fn line_ending_button(cx: &mut VisualTestContext) -> Option<String> {
    cx.update(|window, _| window.find("line-ending").label().map(str::to_string))
}

/// 改行コードの混在の記録があるときのメニュー: 先頭に今の状態、そのあとに LF / CRLF / CR
fn mixed_line_ending_item(line_ending: LineEnding) -> usize {
    1 + index_of(&LINE_ENDINGS, line_ending)
}

/// Excel / スプレッドシート型の CSV（行は CRLF・セルの中は LF）。セルの中の改行がなくても同じ。
/// 表でセルを編集して保存すると、行は CRLF・セルの中は LF で書き、ほかの改行は変わらない
#[gpui_kit::test]
fn an_excel_style_csv_keeps_crlf_rows_and_lf_in_cells(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/plain.csv", "a,b\r\nc,d\r\n")
            .with_file("/w/cells.csv", "a,\"p\nq\"\r\nc,d\r\n"),
    );
    let (view, cx) = open_in(cx, &host, "/w/plain.csv", table);
    assert_eq!(line_ending_button(cx).as_deref(), Some("CRLF / LF"));
    keys(cx, "lsx1<s-enter>x2<esc>");
    assert_eq!(text(&view, cx), "a,\"x1\nx2\"\nc,d\n");
    save(&view, cx);
    assert_eq!(
        host.bytes("/w/plain.csv"),
        Some(b"a,\"x1\nx2\"\r\nc,d\r\n".to_vec())
    );

    let (view, cx) = open_in(cx, &host, "/w/cells.csv", table);
    assert_eq!(line_ending_button(cx).as_deref(), Some("CRLF / LF"));
    keys(cx, "jsz<s-enter>w<esc>");
    assert_eq!(text(&view, cx), "a,\"p\nq\"\n\"z\nw\",d\n");
    save(&view, cx);
    assert_eq!(
        host.bytes("/w/cells.csv"),
        Some(b"a,\"p\nq\"\r\n\"z\nw\",d\r\n".to_vec())
    );
}

/// 改行コードがばらばらのファイル: 足した行だけ既定（多いほう）で書き、ほかの行は元のまま
#[gpui_kit::test]
fn a_mixed_file_keeps_each_line_ending_and_adds_the_majority(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_bytes("/w/a.txt", b"a\r\nb\nc\r\n"));
    let (view, cx) = open_in(cx, &host, "/w/a.txt", |_| {});
    assert_eq!(line_ending_button(cx).as_deref(), Some("CRLF (mixed)"));
    keys(cx, "oX<esc>");
    assert_eq!(text(&view, cx), "a\nX\nb\nc\n");
    save(&view, cx);
    assert_eq!(host.bytes("/w/a.txt"), Some(b"a\r\nX\r\nb\nc\r\n".to_vec()));
    // 保存した内容が次の元になる（まだ混在している）
    assert_eq!(line_ending_button(cx).as_deref(), Some("CRLF (mixed)"));
}

/// 混在したファイルでメニューから CRLF を選んで保存すると、すべて CRLF になる
#[gpui_kit::test]
fn choosing_crlf_for_a_mixed_file_makes_every_line_crlf(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_bytes("/w/a.txt", b"a\r\nb\nc\r\n"));
    let (view, cx) = open_in(cx, &host, "/w/a.txt", |_| {});
    choose(cx, "line-ending", mixed_line_ending_item(LineEnding::Crlf));
    assert_eq!(line_ending_button(cx).as_deref(), Some("CRLF"));
    assert!(unsaved(&view, cx));
    save(&view, cx);
    assert_eq!(host.bytes("/w/a.txt"), Some(b"a\r\nb\r\nc\r\n".to_vec()));
}

/// メニューで選んだあとも、キーは本文（Vim）に届く
#[gpui_kit::test]
fn keys_reach_the_text_again_after_choosing_from_a_menu(cx: &mut TestAppContext) {
    let host = host_with("/w/a.txt", "abc\n");
    let (view, cx) = open_in(cx, &host, "/w/a.txt", |_| {});
    choose(cx, "line-ending", index_of(&LINE_ENDINGS, LineEnding::Crlf));
    keys(cx, "x");
    assert_eq!(text(&view, cx), "bc\n");
}

#[gpui_kit::test]
fn reopening_with_an_encoding_from_the_menu_reads_the_file_again(cx: &mut TestAppContext) {
    // 「あい」の EUC-JP。Shift_JIS としても読める（半角カナの記号になる）
    let host = Arc::new(MemoryHost::default().with_bytes("/w/a.txt", &[0xA4, 0xA2, 0xA4, 0xA4]));
    let (view, cx) = open_in(cx, &host, "/w/a.txt", |_| {});
    choose(cx, "encoding", reopen_encoding_item(TextEncoding::ShiftJis));
    assert_eq!(text(&view, cx), "\u{FF64}\u{FF62}\u{FF64}\u{FF64}");
    assert_eq!(encoding(&view, cx), TextEncoding::ShiftJis);
    choose(cx, "encoding", reopen_encoding_item(TextEncoding::EucJp));
    assert_eq!(text(&view, cx), "あい");
    assert_eq!(encoding(&view, cx), TextEncoding::EucJp);
    assert_eq!(
        message(&view, cx),
        ("Reopened with EUC-JP".to_string(), false)
    );
    assert!(!unsaved(&view, cx));
}

/// UTF-8 の BOM のあり・なしはファイルに従う: BOM のないファイルを「UTF-8 with BOM」で開き直すと UTF-8 で、知らせも
/// 読んだ結果の文字コードで出す
#[gpui_kit::test]
fn reopening_tells_the_encoding_it_read_with(cx: &mut TestAppContext) {
    let host = host_with("/w/a.txt", "abc\n");
    let (view, cx) = open_in(cx, &host, "/w/a.txt", |_| {});
    choose(cx, "encoding", reopen_encoding_item(TextEncoding::Utf8Bom));
    assert_eq!(encoding(&view, cx), TextEncoding::Utf8);
    assert_eq!(
        message(&view, cx),
        ("Reopened with UTF-8".to_string(), false)
    );
}

/// その文字コードとして読めないファイルは開き直さず、今のテキストと文字コードのまま
#[gpui_kit::test]
fn reopening_with_an_encoding_that_cannot_read_the_file_keeps_the_text(cx: &mut TestAppContext) {
    // 「あい」の Shift_JIS。EUC-JP としては読めない
    let host = Arc::new(MemoryHost::default().with_bytes("/w/a.txt", &[0x82, 0xA0, 0x82, 0xA2]));
    let (view, cx) = open_in(cx, &host, "/w/a.txt", |_| {});
    choose(cx, "encoding", reopen_encoding_item(TextEncoding::EucJp));
    let (shown, error) = message(&view, cx);
    assert!(error && shown.starts_with("Cannot reopen"), "{shown}");
    assert_eq!(text(&view, cx), "あい");
    assert_eq!(encoding(&view, cx), TextEncoding::ShiftJis);
}

/// 保存していない変更があれば、開き直す前に確かめる。やめれば変更は残る
#[gpui_kit::test]
fn reopening_with_unsaved_changes_asks_first(cx: &mut TestAppContext) {
    let host = host_with("/w/a.txt", "abc\n");
    let (view, cx) = open_in(cx, &host, "/w/a.txt", |_| {});
    keys(cx, "x");
    choose(cx, "encoding", reopen_encoding_item(TextEncoding::ShiftJis));
    assert!(cx.has_pending_prompt());
    cx.simulate_prompt_answer("Cancel");
    cx.run_until_parked();
    assert_eq!(text(&view, cx), "bc\n");
    assert_eq!(encoding(&view, cx), TextEncoding::Utf8);
    choose(cx, "encoding", reopen_encoding_item(TextEncoding::ShiftJis));
    cx.simulate_prompt_answer("Reopen");
    cx.run_until_parked();
    assert_eq!(text(&view, cx), "abc\n");
    assert_eq!(encoding(&view, cx), TextEncoding::ShiftJis);
    assert!(!unsaved(&view, cx));
}

#[gpui_kit::test]
fn reopening_a_removed_file_keeps_the_text_and_reports_why(cx: &mut TestAppContext) {
    let host = host_with("/w/a.txt", "abc\n");
    let (view, cx) = open_in(cx, &host, "/w/a.txt", |_| {});
    host.remove_file("/w/a.txt");
    choose(cx, "encoding", reopen_encoding_item(TextEncoding::ShiftJis));
    let (shown, error) = message(&view, cx);
    assert!(error && shown.starts_with("Cannot reopen"), "{shown}");
    assert_eq!(text(&view, cx), "abc\n");
    assert_eq!(encoding(&view, cx), TextEncoding::Utf8);
}

/// 無題のタブは開き直すファイルがないので、文字コードのメニューは保存するものだけ
#[gpui_kit::test]
fn the_encoding_menu_of_an_untitled_tab_has_no_reopen_items(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (_view, cx) = open_untitled(cx, &host, "memo\n");
    cx.update(|window, cx| window.click("encoding", cx));
    cx.run_until_parked();
    cx.update(|window, _| {
        let menu = window.within("popup-menu");
        assert!(
            menu.try_find(save_encoding_item(TextEncoding::EucJp))
                .is_some()
        );
        assert!(
            menu.try_find(reopen_encoding_item(TextEncoding::Utf8))
                .is_none()
        );
    });
}

// MARK: アクセス権

/// ステータスバーにアクセス権を出す設定
fn show_permissions(config: &mut AppConfig) {
    config.window.status_bar_permissions = true;
}

/// アクセス権は、設定で出すと決めたときだけステータスバーに出す（既定は出さない）
#[gpui_kit::test]
fn the_permission_menu_is_shown_only_when_turned_on(cx: &mut TestAppContext) {
    let host = host_with("/w/run.sh", "echo\n");
    let (_view, cx) = open_in(cx, &host, "/w/run.sh", |_| {});
    cx.update(|window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("file-mode").is_none());
        assert!(window.try_find("encoding").is_some());
    });
    let host = host_with("/w/run.sh", "echo\n");
    let (_view, cx) = open_in(cx, &host, "/w/run.sh", show_permissions);
    cx.update(|window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("file-mode").is_some());
    });
}

#[gpui_kit::test]
fn the_permission_menu_sets_the_chosen_mode(cx: &mut TestAppContext) {
    let host = host_with("/w/run.sh", "echo\n");
    let (view, cx) = open_in(cx, &host, "/w/run.sh", show_permissions);
    choose(cx, "file-mode", mode_item(FileMode::from_bits(0o600)));
    assert_eq!(
        host.file_mode(Path::new("/w/run.sh")).ok(),
        Some(FileMode::from_bits(0o600))
    );
    assert_eq!(
        message(&view, cx),
        ("Permissions set to 600 (-rw-------)".to_string(), false)
    );
    choose(cx, "file-mode", TOGGLE_EXECUTABLE_ITEM);
    assert_eq!(
        host.file_mode(Path::new("/w/run.sh")).ok(),
        Some(FileMode::from_bits(0o700))
    );
}

#[gpui_kit::test]
fn a_permission_change_that_fails_is_reported(cx: &mut TestAppContext) {
    let host = host_with("/w/run.sh", "echo\n");
    let (view, cx) = open_in(cx, &host, "/w/run.sh", show_permissions);
    host.remove_file("/w/run.sh");
    choose(cx, "file-mode", mode_item(FileMode::from_bits(0o755)));
    let (shown, error) = message(&view, cx);
    assert!(
        error && shown.starts_with("Cannot change permissions"),
        "{shown}"
    );
}

#[gpui_kit::test]
fn an_untitled_tab_has_no_permission_menu(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (_view, cx) = open_untitled(cx, &host, "memo\n");
    cx.update(|window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("file-mode").is_none());
        assert!(window.try_find("encoding").is_some());
    });
}

/// コマンドパレットからファイルの操作を選んでも、無題のタブには当てるファイルがない
#[gpui_kit::test]
fn file_ops_on_an_untitled_tab_say_it_has_not_been_saved(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (view, cx) = open_untitled(cx, &host, "memo\n");
    for op in [
        FileOp::ToggleExecutable,
        FileOp::SetMode(FileMode::from_bits(0o600)),
        FileOp::Reopen(TextEncoding::ShiftJis),
    ] {
        cx.update(|window, cx| view.update(cx, |view, cx| view.file_op(op, window, cx)));
        assert_eq!(
            message(&view, cx),
            ("The file has not been saved".to_string(), true)
        );
    }
}

// MARK: 言語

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
    let (view, cx) = open(cx, "a.csv", "a,b\nc,d\n", table);
    choose_language(cx, "CSV (Text View)");
    assert!(!view.read_with(cx, |view, _| view.shows_table()));
    choose_language(cx, "CSV");
    assert!(view.read_with(cx, |view, _| view.shows_table()));
}

/// ほかの言語を選ぶと、その言語として色を付け直す（中身は変えない）
#[gpui_kit::test]
fn the_language_menu_changes_the_language_of_the_tab(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "notes.txt", "{\"a\": 1}\n", |_| {});
    choose_language(cx, "JSON");
    let language = view.read_with(cx, |view, _| view.document.language().name().to_string());
    assert_eq!(language, "JSON");
    assert_eq!(text(&view, cx), "{\"a\": 1}\n");
}
