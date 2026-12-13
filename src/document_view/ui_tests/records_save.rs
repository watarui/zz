//! 固定長のレコードの保存の前の確かめ: 形に合わないまま書く前に尋ねる・`!` で押し切る・尋ねている間に本文が
//! 変わったら書かない。
//!
//! 外界は記憶だけの `MemoryHost`。定義は作り話で、言語の一覧に入れず `SetLanguage` でそのタブにだけ渡す。
//! ダイアログは OS のものなので、`pending_prompt` で題と説明を読み、`simulate_prompt_answer` で答える

use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::app::document::DocumentEvent;
use zz_core::syntax::{Language, LanguageDefinition, Languages};

use super::super::DocumentView;
use super::{count_close_requests, message, open_untitled, open_with_host, text};
use crate::host::memory::MemoryHost;
use crate::test_support::{LogLine, capture_log, keys};

/// 作り話の固定長のレコードの定義（幅 6。種類は 1 つ）
const DEFINITION: &str = r#"
name = "Sample Records"
extensions = ["smp"]

[records]
width = 6
encoding = "UTF-8"

[[records.kind]]
name = "Detail"
when = [{ at = 1, len = 2, is = ["02"] }]
fields = [
  { name = "Kind", at = 1, len = 2 },
  { name = "Code", at = 3, len = 4 },
]
"#;

/// どの行も 6 桁（形に合う）
const TEXT: &str = "02AB12\n02CD34\n";

/// 開くファイル
const PATH: &str = "/w/a.smp";

/// 尋ねるダイアログの題
const TITLE: &str = "Save without matching the record layout?";

/// 作り話の定義の言語（言語の一覧には入れない）
fn records(definition: &str) -> Language {
    let mut languages = Languages::builtin();
    languages.add(LanguageDefinition::parse(definition).unwrap());
    languages.by_name("Sample Records").unwrap()
}

fn set_language(view: &Entity<DocumentView>, language: Language, cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.send_document(DocumentEvent::SetLanguage(language), window, cx);
        });
    });
    cx.run_until_parked();
}

/// `TEXT` のファイルを開いて、`definition` のレコードの言語にする（Vim を使う）
fn open_records<'a>(
    cx: &'a mut TestAppContext,
    definition: &str,
) -> (
    Arc<MemoryHost>,
    Entity<DocumentView>,
    &'a mut VisualTestContext,
) {
    let (host, view, cx) = open_with_host(cx, PATH, TEXT, |_| {});
    set_language(&view, records(definition), cx);
    (host, view, cx)
}

/// ディスクの中身
fn on_disk(host: &MemoryHost, path: &str) -> Option<String> {
    host.bytes(path)
        .map(|bytes| String::from_utf8(bytes).expect("UTF-8"))
}

fn unsaved(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> bool {
    view.read_with(cx, |view, _| view.has_unsaved_changes())
}

/// 尋ねているダイアログの説明（題を確かめる）
fn asked(cx: &mut VisualTestContext) -> String {
    let (title, detail) = cx.pending_prompt().expect("asks before saving");
    assert_eq!(title, TITLE);
    detail
}

/// 尋ねているダイアログに `button` で答える
fn answer(cx: &mut VisualTestContext, button: &str) {
    cx.simulate_prompt_answer(button);
    cx.run_until_parked();
}

/// 長さの違う行があれば `:w` の前に尋ねる。数と最初の行を出す。「キャンセル」なら書かず、保存していない変更の
/// まま。もう一度 `:w` して「保存する」なら書く
#[gpui_kit::test]
fn a_line_of_the_wrong_length_is_asked_about_before_saving(cx: &mut TestAppContext) {
    let (host, view, cx) = open_records(cx, DEFINITION);
    keys(cx, "jx:w<enter>");
    assert_eq!(
        asked(cx),
        "Lines that are not 6 long: 1\nThe first one is line 2"
    );
    answer(cx, "Cancel");
    assert_eq!(on_disk(&host, PATH).as_deref(), Some(TEXT));
    assert!(unsaved(&view, cx));
    keys(cx, ":w<enter>");
    asked(cx);
    answer(cx, "Save Anyway");
    assert_eq!(on_disk(&host, PATH).as_deref(), Some("02AB12\n2CD34\n"));
    assert!(!unsaved(&view, cx));
    assert!(message(&view, cx).0.starts_with("Saved"));
}

/// ログの `records.save` で始まる行
fn records_lines(lines: &[LogLine]) -> Vec<&str> {
    lines
        .iter()
        .map(|line| line.text.as_str())
        .filter(|text| text.starts_with("records.save"))
        .collect()
}

/// 形に合っていれば尋ねない（長さを変えない `r` のあと）。合っていても、測るのにかかった時間はログに残す
#[gpui_kit::test]
fn records_that_match_are_saved_without_asking(cx: &mut TestAppContext) {
    let (host, _view, cx) = open_records(cx, DEFINITION);
    keys(cx, "rX");
    let lines = capture_log(|| keys(cx, ":w<enter>"));
    assert!(!cx.has_pending_prompt());
    assert_eq!(on_disk(&host, PATH).as_deref(), Some("X2AB12\n02CD34\n"));
    let records = records_lines(&lines);
    assert_eq!(records.len(), 1, "{records:?}");
    assert!(
        records[0].starts_with("records.save_checked ms="),
        "{}",
        records[0]
    );
}

/// 保存していない変更がなければ、形に合わない行があっても尋ねずに書く（開いたときから合わないファイルを、直さずに
/// 書き戻すだけ。`ZZ` も尋ねずに閉じる）。直して元に戻し、保存した版に戻ったときも、変更はないので尋ねない。
/// 1 字でも直したままなら尋ねる
#[gpui_kit::test]
fn unchanged_tabs_are_saved_without_asking_even_after_undoing_back_to_the_saved_version(
    cx: &mut TestAppContext,
) {
    let (host, view, cx) = open_with_host(cx, PATH, "02AB1\n02CD34\n", |_| {});
    set_language(&view, records(DEFINITION), cx);
    let closes = count_close_requests(&view, cx);
    let lines = capture_log(|| keys(cx, ":w<enter>"));
    assert!(!cx.has_pending_prompt());
    assert!(message(&view, cx).0.starts_with("Saved"));
    assert_eq!(
        records_lines(&lines),
        ["records.save_unchecked reason=no_changes"]
    );
    keys(cx, "jxu:w<enter>");
    assert!(!cx.has_pending_prompt(), "保存した版に戻った");
    keys(cx, "x:w<enter>");
    asked(cx);
    answer(cx, "Cancel");
    assert!(unsaved(&view, cx));
    keys(cx, "uZZ");
    assert!(!cx.has_pending_prompt());
    assert_eq!(closes.get(), 1);
    assert_eq!(on_disk(&host, PATH).as_deref(), Some("02AB1\n02CD34\n"));
}

/// `:w!` は尋ねずに書く（押し切るので、全行を測らない）
#[gpui_kit::test]
fn a_forced_write_does_not_ask(cx: &mut TestAppContext) {
    let (host, _view, cx) = open_records(cx, DEFINITION);
    keys(cx, "x");
    let lines = capture_log(|| keys(cx, ":w!<enter>"));
    assert!(!cx.has_pending_prompt());
    assert_eq!(on_disk(&host, PATH).as_deref(), Some("2AB12\n02CD34\n"));
    assert_eq!(records_lines(&lines), Vec::<&str>::new());
}

/// `:wq` で「キャンセル」ならタブは残り、「保存する」なら書いて閉じる
#[gpui_kit::test]
fn write_quit_closes_only_after_saving_anyway(cx: &mut TestAppContext) {
    let (host, view, cx) = open_records(cx, DEFINITION);
    let closes = count_close_requests(&view, cx);
    keys(cx, "x:wq<enter>");
    answer(cx, "Cancel");
    assert_eq!(closes.get(), 0);
    assert_eq!(on_disk(&host, PATH).as_deref(), Some(TEXT));
    keys(cx, ":wq<enter>");
    answer(cx, "Save Anyway");
    assert_eq!(closes.get(), 1);
    assert_eq!(on_disk(&host, PATH).as_deref(), Some("2AB12\n02CD34\n"));
}

/// 文書の文字コードと改行が定義と違えば、行の長さが合っていても尋ねる（定義の名前を添える。長さを変えない `r` で
/// 直したあと）
#[gpui_kit::test]
fn an_encoding_and_line_endings_unlike_the_layout_are_asked_about(cx: &mut TestAppContext) {
    let definition = DEFINITION.replace(
        "encoding = \"UTF-8\"",
        "encoding = \"Shift_JIS\"\nline_ending = \"CRLF\"",
    );
    let (host, _view, cx) = open_records(cx, &definition);
    keys(cx, "rX:w<enter>");
    assert_eq!(
        asked(cx),
        "The encoding is UTF-8, but the layout expects Shift_JIS\nThe line endings are not all CRLF"
    );
    answer(cx, "Save Anyway");
    assert_eq!(on_disk(&host, PATH).as_deref(), Some("X2AB12\n02CD34\n"));
}

/// 尋ねている間に本文が変わったら、「保存する」と答えても書かずに知らせる（確かめた中身が古い）
#[gpui_kit::test]
fn a_change_while_asking_drops_the_save(cx: &mut TestAppContext) {
    let (host, view, cx) = open_records(cx, DEFINITION);
    keys(cx, "x:w<enter>");
    asked(cx);
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.rewrite_text(|text| text.replacen("CD", "XY", 1), window, cx);
        });
    });
    cx.run_until_parked();
    answer(cx, "Save Anyway");
    assert_eq!(on_disk(&host, PATH).as_deref(), Some(TEXT));
    assert_eq!(text(&view, cx), "2AB12\n02XY34\n");
    assert_eq!(
        message(&view, cx),
        ("Not saved: the text changed while asking".to_string(), true)
    );
}

/// 尋ねている間にほかのアプリがファイルを書き換えたら、「保存する」と答えても上書きせず、ほかで書き換えられたと
/// 知らせる（書く直前の印でもう 1 度決める）。`:wq` も閉じず、保存していない変更のまま
#[gpui_kit::test]
fn a_file_changed_elsewhere_while_asking_is_not_overwritten(cx: &mut TestAppContext) {
    let (host, view, cx) = open_records(cx, DEFINITION);
    let closes = count_close_requests(&view, cx);
    keys(cx, "x:wq<enter>");
    asked(cx);
    host.write_file(PATH, "from vim\n");
    answer(cx, "Save Anyway");
    assert_eq!(on_disk(&host, PATH).as_deref(), Some("from vim\n"));
    assert_eq!(closes.get(), 0);
    assert!(unsaved(&view, cx));
    assert_eq!(
        message(&view, cx),
        (
            "This file was changed elsewhere after it was opened. To overwrite: :w!, to reload: :e!"
                .to_string(),
            true
        )
    );
}

/// 尋ねる前に、ほかで書き換えられていないかを調べる仕事で確かめる。書き換えられていれば尋ねずに止めて知らせる
/// （書かないと決まっているファイルについて尋ねない）。調べる仕事が届くまでは尋ねない
#[gpui_kit::test]
fn a_file_changed_elsewhere_before_asking_is_not_asked_about(cx: &mut TestAppContext) {
    let (host, view, cx) = open_records(cx, DEFINITION);
    host.write_file(PATH, "from vim\n");
    host.hold_lane(PATH);
    keys(cx, "x:w<enter>");
    assert!(!cx.has_pending_prompt());
    host.release_lane(PATH);
    cx.run_until_parked();
    assert!(!cx.has_pending_prompt(), "{:?}", cx.pending_prompt());
    assert_eq!(on_disk(&host, PATH).as_deref(), Some("from vim\n"));
    assert!(unsaved(&view, cx));
    assert_eq!(
        message(&view, cx),
        (
            "This file was changed elsewhere after it was opened. To overwrite: :w!, to reload: :e!"
                .to_string(),
            true
        )
    );
}

/// 保存先を選ぶ保存（無題のタブ）と `:sav` も、書く前に尋ねる（直したあと。中身を渡して作った無題のタブは、
/// 渡した中身を保存した版とみなすので、直さなければ尋ねない）
#[gpui_kit::test]
fn saving_to_a_new_path_asks_too(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (view, cx) = open_untitled(cx, &host, "02AB1\n");
    set_language(&view, records(DEFINITION), cx);
    keys(cx, "rX:w<enter>");
    cx.simulate_new_path_selection(|_| Some(PathBuf::from("/w/new.smp")));
    cx.run_until_parked();
    asked(cx);
    answer(cx, "Cancel");
    assert_eq!(on_disk(&host, "/w/new.smp"), None);
    keys(cx, ":sav /w/other.smp<enter>");
    asked(cx);
    answer(cx, "Save Anyway");
    assert_eq!(on_disk(&host, "/w/other.smp").as_deref(), Some("X2AB1\n"));
}

/// 機微なタブでも、尋ねる文は数と行の番号だけ（項目・種類の名前、値、ファイルの名前を出さない）。ログも決まった語と
/// 数・真偽だけ
#[gpui_kit::test]
fn a_sensitive_tab_is_asked_about_without_names_or_values(cx: &mut TestAppContext) {
    let sensitive = DEFINITION.replace(
        "extensions = [\"smp\"]",
        "extensions = [\"smp\"]\nsensitive = true",
    );
    let (host, view, cx) = open_records(cx, &sensitive);
    assert!(view.read_with(cx, |view, _| view.is_sensitive()));
    keys(cx, "jx");
    let mut detail = String::new();
    let lines = capture_log(|| {
        keys(cx, ":w<enter>");
        detail = asked(cx);
        answer(cx, "Save Anyway");
    });
    assert_eq!(on_disk(&host, PATH).as_deref(), Some("02AB12\n2CD34\n"));
    let records: Vec<&str> = lines
        .iter()
        .map(|line| line.text.as_str())
        .filter(|text| text.starts_with("records.save"))
        .collect();
    for secret in ["Detail", "Kind", "Code", "CD34", "a.smp"] {
        assert!(!detail.contains(secret), "{secret}: {detail}");
        for line in &records {
            assert!(!line.contains(secret), "{secret}: {line}");
        }
    }
    assert_eq!(records.len(), 2, "{records:?}");
    assert!(
        records[0].starts_with(
            "records.save_asked wrong_length=1 unencodable=0 encoding=false line_ending=false ms="
        ),
        "{}",
        records[0]
    );
    assert_eq!(records[1], "records.save_answered save=true");
}
