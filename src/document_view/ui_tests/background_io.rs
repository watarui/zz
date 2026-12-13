//! ファイルを読み直す（`:e!`・文字コードを指定して開き直す）・保存するのを、裏のスレッドでする。読んでいる間・
//! 書いている間の画面（ステータスバーの読み込み中・保存中）と、その間に来た操作を確かめる。
//!
//! 外界は記憶だけの [`MemoryHost`]。ファイルのレーンを [`MemoryHost::hold_lane`] で止めておき（保存は書き始めた
//! ところで止まる）、離すまでの間に操作を挟む。終了とウインドウを閉じるときに書き終えるまで
//! 待つのは `workspace` の `background_io_tests`。

use std::sync::Arc;

use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::app::document::FileWork;
use zz_core::config::FinalNewline;
use zz_core::encoding::TextEncoding;

use super::super::DocumentView;
use super::super::status_menus::FileOp;
use super::{count_close_requests, keys, message, open_in, save, text, text_cursor};
use crate::host::JobKind;
use crate::host::memory::MemoryHost;

/// 読んでいる間に編集・保存しようとしたときの知らせ
const LOADING: &str = "The file is still loading";

/// 書いている間に名前を付けて保存しようとしたときの知らせ
const SAVING: &str = "The file is still being saved";

/// `:wq` で、書いている間に打ったので閉じなかったときの知らせ
const NOT_CLOSED: &str = "Not closed: the text changed while saving";

/// 止めたときの知らせ（Vim を使っているとき）
const CHANGED_ELSEWHERE: &str =
    "This file was changed elsewhere after it was opened. To overwrite: :w!, to reload: :e!";

/// `abc` の `/w/a.txt` を開いた画面
fn opened(
    cx: &mut TestAppContext,
) -> (
    Arc<MemoryHost>,
    Entity<DocumentView>,
    &mut VisualTestContext,
) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", "abc\n"));
    let (view, cx) = open_in(cx, &host, "/w/a.txt", |_| {});
    (host, view, cx)
}

/// 裏のスレッドでしている読み書き
fn file_work(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> Option<FileWork> {
    view.read_with(cx, |view, _| view.document.file_work())
}

/// ステータスバーに読み込み中・保存中の印を描いたか（描いてから見る）
fn shows_file_work(cx: &mut VisualTestContext) -> bool {
    crate::test_support::render(cx);
    cx.update(|window, _| {
        gpui_kit::test::TestWindowExt::try_find(window, super::super::status_bar::FILE_WORK_ID)
            .is_some()
    })
}

fn unsaved(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> bool {
    view.read_with(cx, |view, _| view.has_unsaved_changes())
}

fn bytes(host: &MemoryHost, path: &str) -> String {
    String::from_utf8(host.bytes(path).unwrap_or_default()).unwrap_or_default()
}

/// 止めていた `/w/a.txt` のレーンを離し、預かっていた読み込み（とディスクの印）を実行して渡す
fn release_reads(host: &MemoryHost, cx: &mut VisualTestContext) {
    host.release_lane("/w/a.txt");
    cx.run_until_parked();
}

/// 止めている `/w/a.txt` のレーンで、次の保存を書き終えて結果を渡す（前に並んでいるタブに戻ったときの印を取る仕事も
/// 実行する。レーンは止めたまま。書き終えた保存の数を返す）
fn release_writes(host: &MemoryHost, cx: &mut VisualTestContext) -> usize {
    let released = usize::from(host.release_save("/w/a.txt"));
    cx.run_until_parked();
    released
}

/// タブに戻った（ほかで書き換えられたかを確かめる）
fn return_to(view: &Entity<DocumentView>, cx: &mut VisualTestContext) {
    cx.update(|window, cx| view.update(cx, |view, cx| view.returned(window, cx)));
    cx.run_until_parked();
}

// MARK: 読み直す（`:e!`・文字コードを指定して開き直す）

/// `:e!` は裏で読み、読んでいる間はステータスバーに読み込み中と出して、テキストを変える編集と保存を止める
/// （止めたと知らせる）。読み終えたら置き換え、印を消して、編集を通す
#[gpui_kit::test]
fn revert_reads_in_the_background_and_blocks_edits_until_read(cx: &mut TestAppContext) {
    let (host, view, cx) = opened(cx);
    host.write_file("/w/a.txt", "from vim\n");
    host.hold_lane("/w/a.txt");
    keys(cx, ":e!<enter>");
    assert_eq!(file_work(&view, cx), Some(FileWork::Reading));
    assert!(shows_file_work(cx));
    assert_eq!(text(&view, cx), "abc\n");

    keys(cx, "x");
    assert_eq!(text(&view, cx), "abc\n");
    assert_eq!(message(&view, cx), (LOADING.to_string(), true));
    keys(cx, ":w!<enter>");
    assert_eq!(bytes(&host, "/w/a.txt"), "from vim\n");
    assert_eq!(message(&view, cx), (LOADING.to_string(), true));

    release_reads(&host, cx);
    assert_eq!(text(&view, cx), "from vim\n");
    assert_eq!(file_work(&view, cx), None);
    assert!(!shows_file_work(cx));
    assert_eq!(message(&view, cx).0, "Reopened with UTF-8");
    keys(cx, "x");
    assert_eq!(text(&view, cx), "rom vim\n");
}

/// 文字コードを指定して開き直すのも、裏で読む（読んでいる間は読み込み中）
#[gpui_kit::test]
fn reopening_with_an_encoding_reads_in_the_background(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_bytes("/w/a.txt", b"\x82\xa0\n"));
    let (view, cx) = open_in(cx, &host, "/w/a.txt", |_| {});
    host.hold_lane("/w/a.txt");
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.file_op(FileOp::Reopen(TextEncoding::ShiftJis), window, cx);
        });
    });
    cx.run_until_parked();
    assert_eq!(file_work(&view, cx), Some(FileWork::Reading));
    release_reads(&host, cx);
    assert_eq!(text(&view, cx), "あ\n");
    assert_eq!(file_work(&view, cx), None);
}

/// 読んでいる間にもう 1 度頼んだら、あとの読み込みを当てる（先の読み込みは、届いても捨てる。同じファイルの
/// 読み込みは I/O ワーカーが頼んだ順に実行するので、先に届くのは先の読み込み）
#[gpui_kit::test]
fn reverting_again_while_reading_applies_the_later_reading(cx: &mut TestAppContext) {
    let (host, view, cx) = opened(cx);
    host.write_file("/w/a.txt", "first\n");
    host.hold_lane("/w/a.txt");
    keys(cx, ":e!<enter>");
    keys(cx, ":e!<enter>");
    assert_eq!(host.queued("/w/a.txt"), [JobKind::Read, JobKind::Read]);
    assert!(host.release_next("/w/a.txt"));
    cx.run_until_parked();
    assert_eq!(text(&view, cx), "abc\n");
    assert_eq!(file_work(&view, cx), Some(FileWork::Reading));
    host.write_file("/w/a.txt", "second\n");
    release_reads(&host, cx);
    assert_eq!(text(&view, cx), "second\n");
    assert_eq!(file_work(&view, cx), None);
    assert!(!unsaved(&view, cx));
}

/// 読めなかったら知らせて、編集を通すのに戻る
#[gpui_kit::test]
fn a_failed_reading_lets_edits_through_again(cx: &mut TestAppContext) {
    let (host, view, cx) = opened(cx);
    host.remove_file("/w/a.txt");
    host.hold_lane("/w/a.txt");
    keys(cx, ":e!<enter>");
    assert_eq!(file_work(&view, cx), Some(FileWork::Reading));
    release_reads(&host, cx);
    assert_eq!(file_work(&view, cx), None);
    let (notice, error) = message(&view, cx);
    assert!(notice.starts_with("Cannot reopen: "), "{notice}");
    assert!(error);
    keys(cx, "x");
    assert_eq!(text(&view, cx), "bc\n");
}

/// 読んでいる間もカーソルは動かせ、読み終えたときのカーソルの行と列を保つ
#[gpui_kit::test]
fn the_cursor_moved_while_reading_is_kept(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", "abc\ndef\n"));
    let (view, cx) = open_in(cx, &host, "/w/a.txt", |_| {});
    host.write_file("/w/a.txt", "xyz\nuvw\n");
    host.hold_lane("/w/a.txt");
    keys(cx, ":e!<enter>");
    keys(cx, "jl");
    release_reads(&host, cx);
    assert_eq!(text(&view, cx), "xyz\nuvw\n");
    assert_eq!(text_cursor(&view, cx), 5);
}

/// 読んでいる間にタブに戻っても、ほかで書き換えられたかを確かめない（読み終えたものを当てる）
#[gpui_kit::test]
fn returning_while_reading_does_not_read_again(cx: &mut TestAppContext) {
    let (host, view, cx) = opened(cx);
    host.write_file("/w/a.txt", "from vim\n");
    host.hold_lane("/w/a.txt");
    keys(cx, ":e!<enter>");
    let loads = host.loads(std::path::Path::new("/w/a.txt"));
    return_to(&view, cx);
    assert_eq!(host.queued("/w/a.txt"), [JobKind::Read]);
    release_reads(&host, cx);
    assert_eq!(host.loads(std::path::Path::new("/w/a.txt")), loads + 1);
    assert_eq!(text(&view, cx), "from vim\n");
}

// MARK: 保存する

/// 保存は裏で書き、書いている間はステータスバーに保存中と出す。保存済みにするのは書き終えてから
#[gpui_kit::test]
fn saving_writes_in_the_background_and_is_saved_once_written(cx: &mut TestAppContext) {
    let (host, view, cx) = opened(cx);
    keys(cx, "x");
    host.hold_lane("/w/a.txt");
    keys(cx, ":w<enter>");
    assert_eq!(file_work(&view, cx), Some(FileWork::Writing));
    assert!(shows_file_work(cx));
    assert_eq!(bytes(&host, "/w/a.txt"), "abc\n");
    assert!(unsaved(&view, cx));

    assert_eq!(release_writes(&host, cx), 1);
    assert_eq!(bytes(&host, "/w/a.txt"), "bc\n");
    assert!(!unsaved(&view, cx));
    assert_eq!(file_work(&view, cx), None);
    assert!(!shows_file_work(cx));
    assert_eq!(message(&view, cx).0, "Saved /w/a.txt");
}

/// 保存のショートカット・メニュー（Vim を通らない道）も同じく裏で書く
#[gpui_kit::test]
fn the_save_action_writes_in_the_background(cx: &mut TestAppContext) {
    let (host, view, cx) = opened(cx);
    keys(cx, "x");
    host.hold_lane("/w/a.txt");
    save(&view, cx);
    assert_eq!(file_work(&view, cx), Some(FileWork::Writing));
    assert_eq!(release_writes(&host, cx), 1);
    assert!(!unsaved(&view, cx));
}

/// 書いている間も打てる。書き終えても、その編集は保存していない変更のまま（書いたのは打つ前のテキスト）
#[gpui_kit::test]
fn typing_while_writing_stays_unsaved(cx: &mut TestAppContext) {
    let (host, view, cx) = opened(cx);
    host.hold_lane("/w/a.txt");
    keys(cx, "x:w<enter>x");
    assert_eq!(text(&view, cx), "c\n");
    assert_eq!(release_writes(&host, cx), 1);
    assert_eq!(bytes(&host, "/w/a.txt"), "bc\n");
    assert!(unsaved(&view, cx));
    // 元に戻して書いた版に戻れば、保存していない変更はない
    keys(cx, "u");
    assert_eq!(text(&view, cx), "bc\n");
    assert!(!unsaved(&view, cx));
}

/// 書いている間にもう 1 度保存したら、預かって、書き終えてからはじめから保存する（そのときのテキストを書く）。
/// 何度頼んでも、預かるのは 1 つ
#[gpui_kit::test]
fn saving_again_while_writing_saves_once_written(cx: &mut TestAppContext) {
    let (host, view, cx) = opened(cx);
    host.hold_lane("/w/a.txt");
    keys(cx, "x:w<enter>x:w<enter>:w<enter>");
    assert_eq!(release_writes(&host, cx), 1);
    assert_eq!(bytes(&host, "/w/a.txt"), "bc\n");
    assert_eq!(file_work(&view, cx), Some(FileWork::Writing));
    assert_eq!(release_writes(&host, cx), 1);
    assert_eq!(bytes(&host, "/w/a.txt"), "c\n");
    assert!(!unsaved(&view, cx));
    assert_eq!(release_writes(&host, cx), 0);
}

/// `:wq` は書き終えてから閉じる
#[gpui_kit::test]
fn write_quit_closes_once_written(cx: &mut TestAppContext) {
    let (host, view, cx) = opened(cx);
    let closes = count_close_requests(&view, cx);
    host.hold_lane("/w/a.txt");
    keys(cx, "x:wq<enter>");
    assert_eq!(closes.get(), 0);
    assert_eq!(release_writes(&host, cx), 1);
    assert_eq!(bytes(&host, "/w/a.txt"), "bc\n");
    assert_eq!(closes.get(), 1);
}

/// `:wq` で書いている間に打ったら、書き終えても閉じずに知らせる（打った文字を失わない）
#[gpui_kit::test]
fn write_quit_stays_open_when_typed_while_writing(cx: &mut TestAppContext) {
    let (host, view, cx) = opened(cx);
    let closes = count_close_requests(&view, cx);
    host.hold_lane("/w/a.txt");
    keys(cx, "x:wq<enter>x");
    assert_eq!(release_writes(&host, cx), 1);
    assert_eq!(closes.get(), 0);
    assert_eq!(message(&view, cx), (NOT_CLOSED.to_string(), true));
    assert_eq!(text(&view, cx), "c\n");
    assert!(unsaved(&view, cx));
}

/// 書いている間に `:wq` を頼んだら、書き終えてから `:wq` をはじめからする（書いて閉じる）
#[gpui_kit::test]
fn write_quit_while_writing_writes_and_closes_afterwards(cx: &mut TestAppContext) {
    let (host, view, cx) = opened(cx);
    let closes = count_close_requests(&view, cx);
    host.hold_lane("/w/a.txt");
    keys(cx, "x:w<enter>x:wq<enter>");
    assert_eq!(release_writes(&host, cx), 1);
    assert_eq!(closes.get(), 0);
    assert_eq!(release_writes(&host, cx), 1);
    assert_eq!(bytes(&host, "/w/a.txt"), "c\n");
    assert_eq!(closes.get(), 1);
}

/// 書けなかったら知らせて、保存していない変更のまま。保存中の印は消え、次の保存もまた書こうとする
#[gpui_kit::test]
fn a_failed_write_says_so_and_stays_unsaved(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", "abc\n")
            .with_unwritable("/w/a.txt"),
    );
    let (view, cx) = open_in(cx, &host, "/w/a.txt", |_| {});
    host.hold_lane("/w/a.txt");
    keys(cx, "x:w<enter>");
    assert_eq!(release_writes(&host, cx), 1);
    let (notice, error) = message(&view, cx);
    assert!(notice.starts_with("Cannot save: "), "{notice}");
    assert!(error);
    assert_eq!(file_work(&view, cx), None);
    assert!(unsaved(&view, cx));
    keys(cx, ":w<enter>");
    assert_eq!(release_writes(&host, cx), 1);
}

/// 書いている間にタブに戻っても、ほかで書き換えられたかを確かめない（自分の書き込みで印が変わっていく）。
/// 書き終えたあとは、書いたものと比べる
#[gpui_kit::test]
fn returning_while_writing_does_not_check_the_disk(cx: &mut TestAppContext) {
    let (host, view, cx) = opened(cx);
    host.hold_lane("/w/a.txt");
    keys(cx, "x:w<enter>");
    host.write_file("/w/a.txt", "from vim\n");
    return_to(&view, cx);
    assert_ne!(message(&view, cx).0, CHANGED_ELSEWHERE);
    assert_eq!(release_writes(&host, cx), 1);
    assert_eq!(bytes(&host, "/w/a.txt"), "bc\n");
    // タブに戻ったときの印を取る仕事のあとに、保存が並ぶ
    return_to(&view, cx);
    keys(cx, "x:w<enter>");
    assert_eq!(host.release_lane("/w/a.txt"), 2);
    cx.run_until_parked();
    assert_eq!(bytes(&host, "/w/a.txt"), "c\n");
}

/// 書いている間の名前を付けて保存（`:sav`）は、書き終えるまで止めて知らせる
#[gpui_kit::test]
fn save_as_while_writing_is_refused(cx: &mut TestAppContext) {
    let (host, view, cx) = opened(cx);
    host.hold_lane("/w/a.txt");
    keys(cx, "x:w<enter>:sav /w/b.txt<enter>");
    assert_eq!(message(&view, cx), (SAVING.to_string(), true));
    assert_eq!(release_writes(&host, cx), 1);
    assert_eq!(host.bytes("/w/b.txt"), None);
}

/// `:w ファイル` も裏で書く（このタブは保存済みにしない・保存中とも出さない）
#[gpui_kit::test]
fn writing_a_copy_writes_in_the_background(cx: &mut TestAppContext) {
    let (host, view, cx) = opened(cx);
    host.hold_lane("/w/b.txt");
    keys(cx, "x:w /w/b.txt<enter>");
    assert_eq!(file_work(&view, cx), None);
    assert_eq!(host.bytes("/w/b.txt"), None);
    assert_eq!(host.release_lane("/w/b.txt"), 1);
    cx.run_until_parked();
    assert_eq!(bytes(&host, "/w/b.txt"), "bc\n");
    assert_eq!(message(&view, cx).0, "Saved /w/b.txt");
    assert!(unsaved(&view, cx));
}

/// 末尾に改行を足す設定で、書いている間に打たなければ、書き終えてから本文にも足す（保存済み）。打っていたら
/// 本文には足さない（打った所の後ろを変えない）
#[gpui_kit::test]
fn the_final_newline_is_added_to_the_text_only_when_not_typed_while_writing(
    cx: &mut TestAppContext,
) {
    for typed in [false, true] {
        let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", "abc"));
        let (view, cx) = open_in(cx, &host, "/w/a.txt", |config| {
            config.files.final_newline = FinalNewline::Add;
        });
        host.hold_lane("/w/a.txt");
        keys(cx, "x:w<enter>");
        if typed {
            keys(cx, "x");
        }
        assert_eq!(release_writes(&host, cx), 1);
        assert_eq!(bytes(&host, "/w/a.txt"), "bc\n");
        if typed {
            assert_eq!(text(&view, cx), "c");
            assert!(unsaved(&view, cx));
        } else {
            assert_eq!(text(&view, cx), "bc\n");
            assert!(!unsaved(&view, cx));
        }
    }
}

/// 書いている間の `:e!` は、読み直さずに知らせる（書き終えてから頼む）。書き終えたら保存済み
#[gpui_kit::test]
fn revert_while_writing_is_refused(cx: &mut TestAppContext) {
    let (host, view, cx) = opened(cx);
    host.hold_lane("/w/a.txt");
    keys(cx, "x:w<enter>:e!<enter>");
    assert_eq!(message(&view, cx), (SAVING.to_string(), true));
    assert_eq!(file_work(&view, cx), Some(FileWork::Writing));
    assert_eq!(release_writes(&host, cx), 1);
    assert_eq!(file_work(&view, cx), None);
    assert!(!unsaved(&view, cx));
    host.release_lane("/w/a.txt");
    keys(cx, ":e!<enter>");
    assert_eq!(text(&view, cx), "bc\n");
    assert_eq!(message(&view, cx).0, "Reopened with UTF-8");
}
