//! 名前で当たる固定長のレコードの定義に文字コードがあれば、ファイルを判別せずにその文字コードで開く。
//!
//! 外界は記憶だけの `MemoryHost`。定義は作り話で、ほかに当たらない拡張子にして言語の一覧に足す
//! （`languages::keep_for_tests`）。文字コードは、ステータスバーの文字コードのボタンの文字で読む

use std::sync::Arc;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::syntax::LanguageDefinition;

use super::{input, open, open_path, open_with, press, selected_document_text, with_vim};
use crate::host::memory::MemoryHost;
use crate::workspace::Workspace;

/// 作り話の固定長のレコードの定義（文字コードは `Shift_JIS`・幅 6）
const DEFINITION: &str = r#"
name = "Sample Shift_JIS Records"
extensions = ["zzsjisrec"]

[records]
width = 6
encoding = "Shift_JIS"

[[records.kind]]
name = "Detail"
when = [{ at = 1, len = 2, is = ["02"] }]
fields = [
  { name = "Kind", at = 1, len = 2 },
  { name = "Code", at = 3, len = 4 },
]
"#;

/// 定義に当たるファイル
const PATH: &str = "/w/a.zzsjisrec";

/// 定義を言語の一覧に足す
fn keep_definition() {
    crate::languages::keep_for_tests(
        LanguageDefinition::parse(DEFINITION).expect("the definition is valid"),
    );
}

/// ステータスバーの文字コードのボタンの文字
fn encoding_button(cx: &mut VisualTestContext) -> Option<String> {
    cx.update(|window, _| window.find("encoding").label().map(str::to_string))
}

/// `bytes` のファイルを `PATH` に置いて開く
fn open_records_file<'a>(
    cx: &'a mut TestAppContext,
    bytes: &[u8],
) -> (Entity<Workspace>, &'a mut VisualTestContext) {
    keep_definition();
    let host = Arc::new(MemoryHost::default().with_bytes(PATH, bytes));
    let (workspace, cx) = open(cx, &host, None);
    open_path(&workspace, cx, PATH);
    (workspace, cx)
}

/// ASCII だけのファイルは、判別すると UTF-8 になるが、定義の `Shift_JIS` で開く（保存の問いで「文字コードが違う」と
/// 尋ねない）
#[gpui_kit::test]
fn an_ascii_file_named_by_a_records_definition_opens_in_its_encoding(cx: &mut TestAppContext) {
    let (workspace, cx) = open_records_file(cx, b"02AB12\n02CD34\n");
    assert_eq!(encoding_button(cx).as_deref(), Some("Shift_JIS"));
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("02AB12\n02CD34\n")
    );
}

/// 判別すると EUC-JP の「あい」になるバイト列も、定義の `Shift_JIS` として読む（半角カナの記号になる）
#[gpui_kit::test]
fn the_definition_encoding_is_used_instead_of_the_detected_one(cx: &mut TestAppContext) {
    let (workspace, cx) = open_records_file(cx, b"\xa4\xa2\xa4\xa4\n");
    assert_eq!(encoding_button(cx).as_deref(), Some("Shift_JIS"));
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("､｢､､\n")
    );
}

/// 定義の文字コードとして読めないファイル（UTF-8 の「あ」）は、判別して開く
#[gpui_kit::test]
fn a_file_unreadable_in_the_definition_encoding_opens_as_detected(cx: &mut TestAppContext) {
    let (workspace, cx) = open_records_file(cx, "02あ\n".as_bytes());
    assert_eq!(encoding_button(cx).as_deref(), Some("UTF-8"));
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some("02あ\n")
    );
}

/// 定義に当たる名前の新しいファイル（`:e`）も、定義の文字コードで開く
#[gpui_kit::test]
fn a_new_file_named_by_a_records_definition_takes_its_encoding(cx: &mut TestAppContext) {
    keep_definition();
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open_with(cx, &host, None, with_vim());
    press(cx, ":");
    input(cx, "e /w/new.zzsjisrec");
    press(cx, "enter");
    assert_eq!(selected_document_text(&workspace, cx).as_deref(), Some(""));
    assert_eq!(encoding_button(cx).as_deref(), Some("Shift_JIS"));
}
