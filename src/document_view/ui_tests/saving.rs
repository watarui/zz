//! ファイルの保存・開き直し・アクセス権・読み直し・保存して閉じる。
//!
//! 外界は記憶だけの `MemoryHost`。

use std::sync::Arc;

use gpui_kit::{TestAppContext, VisualTestContext};
use zz_core::app::save_method::{FailedStep, InPlaceReason, SaveMethod, WritePhase};
use zz_core::config::{AppConfig, FinalNewline};
use zz_core::encoding::{FileMode, TextEncoding};
use zz_core::vim::ModeKind;

use super::super::DocumentView;
use super::edit_history::{commit, mark};
use super::{
    count_close_requests, message, mode, open_in, open_untitled, open_with_host, plain_table, save,
    selected, shows, text, text_cursor, without_vim,
};
use crate::actions::ToggleReadOnly;
use crate::host::memory::MemoryHost;
use crate::test_support::{act, capture_log, keys, press, primary};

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
    let (host, view, cx) = open_with_host(cx, "/w/a.txt", "あ\n", |_| {});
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
    let (host, view, cx) = open_with_host(cx, "/w/a.txt", "😀\n", |_| {});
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
    use super::super::FileOp;
    let (host, view, cx) = open_with_host(cx, "/w/run.sh", "echo\n", |_| {});
    let mode = |cx: &mut VisualTestContext| view.read_with(cx, |view, _| view.file_mode);
    assert_eq!(mode(cx), Some(FileMode::from_bits(0o644)));
    let act_on_file = |op, cx: &mut VisualTestContext| {
        cx.update(|window, cx| view.update(cx, |view, cx| view.file_op(op, window, cx)));
        cx.run_until_parked();
    };
    act_on_file(FileOp::ToggleExecutable, cx);
    assert_eq!(mode(cx), Some(FileMode::from_bits(0o755)));
    act_on_file(FileOp::SetMode(FileMode::from_bits(0o600)), cx);
    assert_eq!(mode(cx), Some(FileMode::from_bits(0o600)));
    assert_eq!(
        host.file_mode(std::path::Path::new("/w/run.sh")).ok(),
        Some(FileMode::from_bits(0o600))
    );
    assert_eq!(
        message(&view, cx),
        ("Permissions set to 600 (-rw-------)".to_string(), false)
    );
}

/// アクセス権を変えられなければ（ファイルが消えていたなど）、誤りとして知らせる
#[gpui_kit::test]
fn a_permission_change_that_fails_is_reported(cx: &mut TestAppContext) {
    use super::super::FileOp;
    let (host, view, cx) = open_with_host(cx, "/w/run.sh", "echo\n", |_| {});
    host.remove_file("/w/run.sh");
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.file_op(FileOp::SetMode(FileMode::from_bits(0o755)), window, cx);
        });
    });
    cx.run_until_parked();
    let (shown, error) = message(&view, cx);
    assert!(
        error && shown.starts_with("Cannot change permissions"),
        "{shown}"
    );
}

/// 文字コードを指定して開き直す（保存していない変更がなければ確かめない）
#[gpui_kit::test]
fn reopening_with_an_encoding_reads_the_file_again(cx: &mut TestAppContext) {
    use super::super::FileOp;
    // 「あいa」の Shift_JIS（5 バイト）
    let host =
        Arc::new(MemoryHost::default().with_bytes("/w/sjis.txt", &[0x82, 0xA0, 0x82, 0xA2, b'a']));
    let (view, cx) = open_in(cx, &host, "/w/sjis.txt", |_| {});
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.file_op(FileOp::Reopen(TextEncoding::ShiftJis), window, cx);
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
            view.file_op(FileOp::Reopen(TextEncoding::Utf16Le), window, cx);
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

// MARK: 開き直したあとの「保存していない」・保存して閉じる

/// 文字コードを指定して開き直しても、中身はファイルと同じなので「保存していない」にはしない
#[gpui_kit::test]
fn reopening_with_an_encoding_leaves_the_tab_saved(cx: &mut TestAppContext) {
    use super::super::FileOp;
    let host = Arc::new(MemoryHost::default().with_bytes("/w/sjis.txt", &[0x82, 0xA0, 0x82, 0xA2]));
    let (view, cx) = open_in(cx, &host, "/w/sjis.txt", |_| {});
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.file_op(FileOp::Reopen(TextEncoding::ShiftJis), window, cx);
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
    let (_, view, cx) = open_with_host(cx, "/w/a.txt", "abc\n", |_| {});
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
    let (host, view, cx) = open_with_host(cx, "/w/a.txt", "abc\n", |_| {});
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

/// 無題のタブの `:wq` は、保存先を選んで保存し終えてから閉じる。選ぶのをやめたら閉じない
#[gpui_kit::test]
fn write_quit_on_an_untitled_tab_closes_after_the_save_dialog(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (view, cx) = open_untitled(cx, &host, "memo\n");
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

/// `:x` `ZZ` は、保存していない変更があるときだけ書いてから閉じ、なければ書かずに閉じる（Neovim と同じ）。
/// 変更して元に戻した（保存した版と同じ）なら変更はない。`:wq` は変更がなくても書く
#[gpui_kit::test]
fn exit_writes_only_when_there_are_unsaved_changes(cx: &mut TestAppContext) {
    let (host, view, cx) = open_with_host(cx, "/w/a.txt", "abc\n", |_| {});
    let closes = count_close_requests(&view, cx);
    for (count, command) in [":x<enter>", "ZZ", ":x!<enter>", "xu:x<enter>"]
        .into_iter()
        .enumerate()
    {
        keys(cx, command);
        assert_eq!(closes.get(), count + 1, "{command}");
        let (shown, _) = message(&view, cx);
        assert!(!shown.starts_with("Saved"), "{command}: {shown}");
    }
    keys(cx, ":wq<enter>");
    let (shown, _) = message(&view, cx);
    assert!(shown.starts_with("Saved"), "{shown}");
    assert_eq!(closes.get(), 5);
    keys(cx, "xZZ");
    assert_eq!(host.bytes("/w/a.txt"), Some(b"bc\n".to_vec()));
    assert_eq!(closes.get(), 6);
}

/// `:norm` とマクロの中の `ZZ` も、同じキーの中で変えたなら書いてから閉じる（Neovim と同じ。編集の知らせが
/// 届く前に決めると、変更がないとして書かずに閉じる）
#[gpui_kit::test]
fn exit_inside_normal_and_a_macro_writes_the_change(cx: &mut TestAppContext) {
    let (host, view, cx) = open_with_host(cx, "/w/a.txt", "abcd\n", |_| {});
    let closes = count_close_requests(&view, cx);
    keys(cx, ":norm xZZ<enter>");
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(&b"bcd\n"[..]));
    assert_eq!(closes.get(), 1);
    // 記録している間は 1 キーずつ。`@q` で、消すのと `ZZ` が同じキーの中で当たる
    keys(cx, "qqxZZq");
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(&b"cd\n"[..]));
    assert_eq!(closes.get(), 2);
    keys(cx, "@q");
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(&b"d\n"[..]));
    assert_eq!(closes.get(), 3);
    assert!(!view.read_with(cx, |view, _| view.has_unsaved_changes()));
}

/// マクロの中の `:wq` も、同じキーの中で変えたなら保存していない変更として扱う: ほかで書き換えられていれば、
/// 書かず閉じずに知らせる（変更がないとして書かずに閉じない）
#[gpui_kit::test]
fn write_quit_inside_a_macro_sees_the_change_made_just_before(cx: &mut TestAppContext) {
    let (host, view, cx) = open_with_host(cx, "/w/a.txt", "abc\n", |_| {});
    let closes = count_close_requests(&view, cx);
    keys(cx, "qqx:wq<enter>q");
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(&b"bc\n"[..]));
    assert_eq!(closes.get(), 1);
    host.write_file("/w/a.txt", "from vim\n");
    keys(cx, "@q");
    assert_eq!(host.bytes("/w/a.txt").as_deref(), Some(&b"from vim\n"[..]));
    assert_eq!(closes.get(), 1, "書かずに閉じた");
    assert!(message(&view, cx).1);
}

/// 空の無題のタブの `:x` は、閉じても失うものがないので、保存先を尋ねずに閉じる（中身があれば尋ねる。上の `:wq`）
#[gpui_kit::test]
fn exit_on_an_empty_untitled_tab_closes_without_the_save_dialog(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (view, cx) = open_untitled(cx, &host, "");
    let closes = count_close_requests(&view, cx);
    keys(cx, ":x<enter>");
    assert!(!cx.did_prompt_for_new_path());
    assert_eq!(closes.get(), 1);
}

// MARK: 末尾の改行を足す設定（`files.final_newline`）

/// 保存のとき、末尾に改行がなければ足す設定
fn add_final_newline(config: &mut AppConfig) {
    config.files.final_newline = FinalNewline::Add;
}

/// 末尾に改行がなければ、本文にも足して書く。カーソルは動かさず、`u` で戻せる（戻すと保存していない変更になる）
#[gpui_kit::test]
fn saving_adds_a_final_newline_when_configured(cx: &mut TestAppContext) {
    let (host, view, cx) = open_with_host(cx, "/w/a.txt", "ab\ncd", add_final_newline);
    keys(cx, "l");
    save(&view, cx);
    assert_eq!(host.bytes("/w/a.txt"), Some(b"ab\ncd\n".to_vec()));
    assert_eq!(text(&view, cx), "ab\ncd\n");
    assert_eq!(text_cursor(&view, cx), 1);
    assert!(!view.read_with(cx, |view, _| view.has_unsaved_changes()));
    // 改行で終わっていれば何もしない
    save(&view, cx);
    assert_eq!(host.bytes("/w/a.txt"), Some(b"ab\ncd\n".to_vec()));
    keys(cx, "u");
    assert_eq!(text(&view, cx), "ab\ncd");
    assert!(view.read_with(cx, |view, _| view.has_unsaved_changes()));
}

/// 改行で終わっていたファイルを空にしてから入れ直したら、既定（`keep`）でも終わりの改行を戻して書く（Neovim と
/// 同じ）。Vim が行として数えている終わりの空の行にも付け、足したあとも同じ行に見える（`G` は空の行へ）。空のまま・
/// 改行で終わらなかったファイルは、そのまま書く
#[gpui_kit::test]
fn an_emptied_file_filled_again_gets_back_its_final_newline(cx: &mut TestAppContext) {
    for (file, typed, written, last_line) in [
        ("ab\n", "ggdGix<esc>", "x\n", "1:1"),
        ("ab\n", "ggdGix<enter><esc>", "x\n\n", "2:1"),
        ("ab\n", "ggdG", "", "1:1"),
        ("ab", "ggdGix<esc>", "x", "1:1"),
    ] {
        let (host, view, cx) = open_with_host(cx, "/w/a.txt", file, |_| {});
        keys(cx, typed);
        save(&view, cx);
        assert_eq!(
            host.bytes("/w/a.txt"),
            Some(written.as_bytes().to_vec()),
            "{file:?} {typed}"
        );
        assert_eq!(text(&view, cx), written, "{file:?} {typed}");
        keys(cx, "G");
        assert_eq!(
            view.read_with(cx, DocumentView::position),
            last_line,
            "{file:?} {typed}"
        );
    }
}

/// 空にした編集を元に戻したら、終わりの改行を戻さない（元に戻してから末尾の改行を消したら、改行なしで書く）。
/// やり直して空にしたあとの版に戻ったら、また戻す
#[gpui_kit::test]
fn undoing_the_emptying_stops_getting_back_the_final_newline(cx: &mut TestAppContext) {
    for (typed, written) in [
        ("xddiy<esc>uuA<right><bs><esc>", "b"),
        ("xddiy<esc>uu<c-r><c-r>", "y\n"),
        ("xggcGy<esc>u<c-r>", "y\n"),
    ] {
        let (host, view, cx) = open_with_host(cx, "/w/a.txt", "ab\n", |_| {});
        keys(cx, typed);
        save(&view, cx);
        assert_eq!(
            host.bytes("/w/a.txt"),
            Some(written.as_bytes().to_vec()),
            "{typed}"
        );
    }
}

/// Vim を使わないときは、全部選んで消してから打ち直しても、改行を戻さずにテキストのまま書く（全部選んだまま打った
/// ときと同じ）
#[gpui_kit::test]
fn without_vim_an_emptied_file_is_written_as_it_is(cx: &mut TestAppContext) {
    let (host, view, cx) = open_with_host(cx, "/w/a.txt", "a\n", without_vim);
    press(cx, &primary("a"));
    press(cx, "backspace");
    assert_eq!(text(&view, cx), "");
    keys(cx, "b");
    save(&view, cx);
    assert_eq!(host.bytes("/w/a.txt"), Some(b"b".to_vec()));
}

/// 足した改行は、前の編集と別の 1 段。元に戻しても、やり直しても、カーソルは動かない（Vim を使わないときも）
#[gpui_kit::test]
fn the_added_final_newline_is_one_step_that_keeps_the_cursor(cx: &mut TestAppContext) {
    let (undo, redo) = (
        format!("<{}>", primary("z")),
        format!("<{}>", primary("shift-z")),
    );
    let vim = ["jxggl", "u", "<c-r>"];
    let plain = ["<down><delete><up><right>", &undo, &redo];
    for ([edit, undo, redo], configure) in [
        (vim, add_final_newline as fn(&mut AppConfig)),
        (plain, |config: &mut AppConfig| {
            add_final_newline(config);
            without_vim(config);
        }),
    ] {
        let (_, view, cx) = open_with_host(cx, "/w/a.txt", "ab\ncd", configure);
        let state = |cx: &mut VisualTestContext| {
            (text(&view, cx), view.read_with(cx, DocumentView::position))
        };
        keys(cx, edit);
        save(&view, cx);
        assert_eq!(state(cx), ("ab\nd\n".into(), "1:2".into()), "{edit}");
        keys(cx, undo);
        assert_eq!(state(cx), ("ab\nd".into(), "1:2".into()), "{undo}");
        keys(cx, redo);
        assert_eq!(state(cx), ("ab\nd\n".into(), "1:2".into()), "{redo}");
        keys(cx, undo);
        keys(cx, undo);
        assert_eq!(state(cx), ("ab\ncd".into(), "2:1".into()), "{undo}{undo}");
    }
}

/// 3 行以上のテキストでも、足した改行を元に戻す・やり直すときにカーソルは動かない（足した改行は行を変えないので、
/// 最後の行へ飛ばない。保存のあとでほかの行へ動いても、その所のまま。Vim を使わないときも）
#[gpui_kit::test]
fn undoing_the_added_final_newline_does_not_move_the_cursor(cx: &mut TestAppContext) {
    let (undo, redo) = (
        format!("<{}>", primary("z")),
        format!("<{}>", primary("shift-z")),
    );
    let vim = ["l", "j", "u", "<c-r>"];
    let plain = ["<right>", "<down>", &undo, &redo];
    for ([start, moved, undo, redo], configure) in [
        (vim, add_final_newline as fn(&mut AppConfig)),
        (plain, |config: &mut AppConfig| {
            add_final_newline(config);
            without_vim(config);
        }),
    ] {
        let (_, view, cx) = open_with_host(cx, "/w/a.txt", "ab\ncd\nef", configure);
        let state = |cx: &mut VisualTestContext| {
            (text(&view, cx), view.read_with(cx, DocumentView::position))
        };
        keys(cx, start);
        save(&view, cx);
        keys(cx, undo);
        assert_eq!(state(cx), ("ab\ncd\nef".into(), "1:2".into()), "{undo}");
        keys(cx, redo);
        assert_eq!(state(cx), ("ab\ncd\nef\n".into(), "1:2".into()), "{redo}");
        keys(cx, moved);
        keys(cx, undo);
        assert_eq!(
            state(cx),
            ("ab\ncd\nef".into(), "2:2".into()),
            "{moved}{undo}"
        );
        keys(cx, redo);
        assert_eq!(state(cx), ("ab\ncd\nef\n".into(), "2:2".into()), "{redo}");
    }
}

/// 行末で打っている途中に保存しても、カーソルは足した改行の前に残り、続けて打てる
#[gpui_kit::test]
fn saving_while_typing_at_the_end_keeps_the_cursor_on_the_line(cx: &mut TestAppContext) {
    let (host, view, cx) = open_with_host(cx, "/w/a.txt", "ab", add_final_newline);
    keys(cx, "Ac");
    save(&view, cx);
    assert_eq!(host.bytes("/w/a.txt"), Some(b"abc\n".to_vec()));
    keys(cx, "d<esc>");
    assert_eq!(text(&view, cx), "abcd\n");
}

/// Insert モードの途中で保存して足しても、打鍵の区切りは切らない: 回数つきの `A` の回数も、`.` で繰り返す入力も
/// 保存の前後をつないだもの。足した改行は打っている段に入り、抜けてから `u` 1 回で入力ごと戻る
#[gpui_kit::test]
fn saving_in_insert_mode_keeps_the_count_and_the_repeat(cx: &mut TestAppContext) {
    let (host, view, cx) = open_with_host(cx, "/w/a.txt", "x", add_final_newline);
    keys(cx, "3Aab");
    save(&view, cx);
    assert_eq!(host.bytes("/w/a.txt"), Some(b"xab\n".to_vec()));
    keys(cx, "c<esc>");
    assert_eq!(text(&view, cx), "xabcabcabc\n");
    keys(cx, ".");
    assert_eq!(text(&view, cx), "xabcabcabcabcabcabc\n");
    keys(cx, "uu");
    assert_eq!(text(&view, cx), "x");
}

/// 足しても選択は動かさない: Vim を使わないときの Shift+矢印の選択は、向きごと残る
#[gpui_kit::test]
fn saving_keeps_a_selection_and_its_direction(cx: &mut TestAppContext) {
    let (host, view, cx) = open_with_host(cx, "/w/a.txt", "ab\ncd", |config| {
        without_vim(config);
        add_final_newline(config);
    });
    keys(cx, "<right><right><s-left><s-left>");
    assert_eq!(selected(&view, cx), 0..2);
    save(&view, cx);
    assert_eq!(host.bytes("/w/a.txt"), Some(b"ab\ncd\n".to_vec()));
    assert_eq!(selected(&view, cx), 0..2);
    // 動く側の端は左のまま（Shift+→ で縮む）
    keys(cx, "<s-right>");
    assert_eq!(selected(&view, cx), 1..2);
}

/// 足しても、次の同じ語を選んで足した選択（複数のカーソル）は残る。続けて次の出現を足せ、打つとまとめて書き換える
#[gpui_kit::test]
fn saving_keeps_the_added_occurrences(cx: &mut TestAppContext) {
    let (host, view, cx) = open_with_host(cx, "/w/a.txt", "foo bar foo baz foo", |config| {
        without_vim(config);
        add_final_newline(config);
    });
    press(cx, &primary("d"));
    press(cx, &primary("d"));
    save(&view, cx);
    assert_eq!(
        host.bytes("/w/a.txt"),
        Some(b"foo bar foo baz foo\n".to_vec())
    );
    press(cx, &primary("d"));
    keys(cx, "X");
    assert_eq!(text(&view, cx), "X bar X baz X\n");
}

/// 足しても、選択の一覧はそのまま残る（主の選択・ほかの選択と、それぞれの向き）
#[gpui_kit::test]
fn saving_keeps_every_selection_and_its_direction(cx: &mut TestAppContext) {
    let (_, view, cx) = open_with_host(cx, "/w/a.txt", "aa bb cc dd", |config| {
        without_vim(config);
        add_final_newline(config);
    });
    let list = vec![(3..5, true), (0..2, false), (9..11, true)];
    view.update(cx, |view, cx| {
        view.editor
            .update(cx, |state, cx| state.set_selections(list.clone(), cx));
    });
    save(&view, cx);
    assert_eq!(text(&view, cx), "aa bb cc dd\n");
    assert_eq!(
        view.read_with(cx, |view, cx| view.editor.read(cx).selections()),
        list
    );
}

/// 足しても Vim の Visual モードの選択は動かさない（Vim の外で選択が変わったと取り違えない）。矩形選択も
#[gpui_kit::test]
fn saving_keeps_the_visual_selection(cx: &mut TestAppContext) {
    let (_, view, cx) = open_with_host(cx, "/w/a.txt", "ab\ncd", add_final_newline);
    keys(cx, "vl");
    save(&view, cx);
    assert_eq!(text(&view, cx), "ab\ncd\n");
    assert_eq!(
        (mode(&view, cx), selected(&view, cx)),
        (ModeKind::Visual, 0..2)
    );
    keys(cx, "d");
    assert_eq!(text(&view, cx), "\ncd\n");

    let (_, view, cx) = open_with_host(cx, "/w/b.txt", "ab\ncd", add_final_newline);
    keys(cx, "<c-v>jl");
    save(&view, cx);
    assert_eq!(mode(&view, cx), ModeKind::VisualBlock);
    keys(cx, "d");
    assert_eq!(text(&view, cx), "\n\n");
}

/// 書けなかったら足さない（本文は変えず、変更のなかったタブは変更なしのまま）
#[gpui_kit::test]
fn a_failed_save_does_not_add_a_final_newline(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/locked.txt", "ab")
            .with_unwritable("/w/locked.txt"),
    );
    let (view, cx) = open_in(cx, &host, "/w/locked.txt", add_final_newline);
    save(&view, cx);
    assert!(message(&view, cx).1);
    assert_eq!(text(&view, cx), "ab");
    assert!(!view.read_with(cx, |view, _| view.has_unsaved_changes()));
    assert_eq!(host.bytes("/w/locked.txt"), Some(b"ab".to_vec()));
}

/// 読み取り専用で止めた保存では本文を変えない。`:w!` で押し切って書くときも足さない（利用者の編集を止めている）
#[gpui_kit::test]
fn a_read_only_tab_does_not_get_a_final_newline(cx: &mut TestAppContext) {
    let (host, view, cx) = open_with_host(cx, "/w/a.txt", "ab", add_final_newline);
    act(cx, ToggleReadOnly);
    save(&view, cx);
    assert!(message(&view, cx).1);
    assert_eq!(text(&view, cx), "ab");
    assert!(!view.read_with(cx, |view, _| view.has_unsaved_changes()));
    keys(cx, ":w!<enter>");
    assert!(message(&view, cx).0.starts_with("Saved"));
    assert_eq!(host.bytes("/w/a.txt"), Some(b"ab".to_vec()));
    assert_eq!(text(&view, cx), "ab");
}

/// 既定（`keep`）では足さない
#[gpui_kit::test]
fn saving_keeps_the_missing_final_newline_by_default(cx: &mut TestAppContext) {
    let (host, view, cx) = open_with_host(cx, "/w/a.txt", "ab", |_| {});
    keys(cx, "x");
    save(&view, cx);
    assert_eq!(host.bytes("/w/a.txt"), Some(b"b".to_vec()));
    assert_eq!(text(&view, cx), "b");
}

/// 空のファイルは空のまま書く（Vim と同じ）
#[gpui_kit::test]
fn an_empty_file_stays_empty(cx: &mut TestAppContext) {
    let (host, view, cx) = open_with_host(cx, "/w/a.txt", "", add_final_newline);
    save(&view, cx);
    assert_eq!(host.bytes("/w/a.txt"), Some(Vec::new()));
    assert_eq!(text(&view, cx), "");
}

/// CRLF のファイルには CRLF を足す（Vim と同じ）
#[gpui_kit::test]
fn a_crlf_file_gets_a_crlf_at_the_end(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_bytes("/w/a.txt", b"ab\r\ncd"));
    let (view, cx) = open_in(cx, &host, "/w/a.txt", add_final_newline);
    save(&view, cx);
    assert_eq!(host.bytes("/w/a.txt"), Some(b"ab\r\ncd\r\n".to_vec()));
}

/// 表で見ている CSV も、テキストの末尾に足す（末尾の改行の後ろは行にしないので、表の行は増えない）
#[gpui_kit::test]
fn a_csv_shown_as_a_table_gets_a_final_newline(cx: &mut TestAppContext) {
    let (host, view, cx) = open_with_host(cx, "/w/a.csv", "a,b\nc,d", |config| {
        plain_table(config);
        add_final_newline(config);
    });
    save(&view, cx);
    assert_eq!(host.bytes("/w/a.csv"), Some(b"a,b\nc,d\n".to_vec()));
    assert!(shows(cx, 1, 0));
    assert!(!shows(cx, 2, 0));
}

// MARK: 変えていない行は、読んだときのバイト列のまま書く（E1）

/// Shift_JIS で「同じ字を 2 通りで書ける」符号がある行は、**別の行を直して保存しても**読んだときの
/// バイト列のまま書く。元に戻して保存すれば、ファイルは読んだときとそのまま同じになる
#[gpui_kit::test]
fn saving_keeps_the_original_bytes_of_the_lines_that_did_not_change(cx: &mut TestAppContext) {
    // 1 行目は 13 区の「≒」（8790）。Core が書くのは標準の 81E0 なので、記録がなければ書き換わる
    let original = vec![0x87, 0x90, b'\n', b'a', b'b', b'c', b'\n'];
    let host = Arc::new(MemoryHost::default().with_bytes("/w/a.txt", &original));
    let (view, cx) = open_in(cx, &host, "/w/a.txt", |_| {});
    assert_eq!(
        view.read_with(cx, |view, _| view.document.encoding()),
        TextEncoding::ShiftJis
    );
    assert_eq!(text(&view, cx), "≒\nabc\n");
    // 2 行目の頭の 1 字を消す（1 行目は触らない）
    keys(cx, "jx");
    save(&view, cx);
    assert_eq!(
        host.bytes("/w/a.txt"),
        Some(vec![0x87, 0x90, b'\n', b'b', b'c', b'\n']),
        "直していない 1 行目は 8790 のまま"
    );
    // 元に戻して保存すると、読んだときのファイルとそのまま同じ
    keys(cx, "u");
    save(&view, cx);
    assert_eq!(host.bytes("/w/a.txt"), Some(original));
}

/// 読んだときのバイト列のまま書いた行があれば、その数だけをログに残す（字・符号・行の番号・ファイルの名前は
/// 出さない）。記録のないふつうのファイルの保存では、この行は出ない
#[gpui_kit::test]
fn keeping_the_original_bytes_is_logged_with_counts_only(cx: &mut TestAppContext) {
    // 1 行目は 13 区の「≒」（8790）と JIS X 0208 の「≒」（81E0）と、NEC 選定の「髙」（EEE0）。「≒」は 2 つの
    // 符号で出ているので符号の表に入らず、この行はバイト列で持つ
    let bytes = [0x87, 0x90, 0x81, 0xE0, 0xEE, 0xE0, b'\n', b'a', b'b', b'\n'];
    let host = Arc::new(MemoryHost::default().with_bytes("/w/a.txt", &bytes));
    let (view, cx) = open_in(cx, &host, "/w/a.txt", |_| {});
    assert_eq!(text(&view, cx), "≒≒髙\nab\n");
    // 2 行目を直して保存（1 行目は読んだときのバイト列のまま書く）
    keys(cx, "jx");
    let lines = capture_log(|| save(&view, cx));
    let kept: Vec<&str> = lines
        .iter()
        .map(|line| line.text.as_str())
        .filter(|text| text.starts_with("file.kept_bytes"))
        .collect();
    assert_eq!(kept, ["file.kept_bytes lines=1 standardized=0"]);
    assert_eq!(
        host.bytes("/w/a.txt").map(|written| written[..7].to_vec()),
        Some(bytes[..7].to_vec())
    );
    for secret in ["8790", "a.txt", "≒"] {
        for line in &kept {
            assert!(!line.contains(secret), "{secret}: {line}");
        }
    }
}

/// 読んだときは 2 つの符号で出ていた字を、書き換えた行で標準の符号で書いたら、その数を保存の知らせに添える
/// （利用者が直していないバイトが変わるのはここだけ）。ログにも同じ数が出る
#[gpui_kit::test]
fn saving_tells_how_many_characters_were_written_in_the_standard_code(cx: &mut TestAppContext) {
    // 「≒」は JIS X 0208（81E0。1 行目）と 13 区（8790。2 行目）の両方で出てくるので、符号の表に入らず、
    // 書き換えた行では標準の 81E0 で書く。1 行目は外字（F040）があるので、標準の符号では書けず、バイト列で持つ
    let bytes = [0x81, 0xE0, 0xF0, 0x40, b'\n', 0x87, 0x90, b'\n'];
    let host = Arc::new(MemoryHost::default().with_bytes("/w/a.txt", &bytes));
    let (view, cx) = open_in(cx, &host, "/w/a.txt", |_| {});
    assert_eq!(text(&view, cx), "≒\u{e000}\n≒\n");
    // 2 行目に字を足す（「≒」が 8790 から標準の 81E0 になる。1 行目は、符号の表の外字でそのまま書ける）
    keys(cx, "jAy");
    press(cx, "escape");
    let lines = capture_log(|| save(&view, cx));
    assert_eq!(
        host.bytes("/w/a.txt"),
        Some(vec![0x81, 0xE0, 0xF0, 0x40, b'\n', 0x81, 0xE0, b'y', b'\n'])
    );
    assert_eq!(
        message(&view, cx).0,
        "Saved /w/a.txt (1 characters written in the standard code)"
    );
    let kept: Vec<&str> = lines
        .iter()
        .map(|line| line.text.as_str())
        .filter(|text| text.starts_with("file.kept_bytes"))
        .collect();
    // 1 行目は符号の表で書けるので、バイト列で持つ行は 0（それでも、書き換えた字の数は残る）
    assert_eq!(kept, ["file.kept_bytes lines=0 standardized=1"]);
}

/// 記録のないふつうのファイルの保存では、ログの行も知らせの数も出ない
#[gpui_kit::test]
fn saving_a_plain_file_logs_no_kept_bytes(cx: &mut TestAppContext) {
    let (_, view, cx) = open_with_host(cx, "/w/a.txt", "ab\n", |_| {});
    keys(cx, "x");
    let lines = capture_log(|| save(&view, cx));
    assert!(
        !lines
            .iter()
            .any(|line| line.text.starts_with("file.kept_bytes")),
        "{lines:?}"
    );
    assert_eq!(message(&view, cx).0, "Saved /w/a.txt");
}

/// 直した行は、このファイルの符号で書く（符号の表。1 つの符号でしか出ていない字は、その符号のまま）
#[gpui_kit::test]
fn saving_writes_the_file_s_own_codes_for_the_line_that_changed(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_bytes("/w/a.txt", &[0x87, 0x90, b'\n']));
    let (view, cx) = open_in(cx, &host, "/w/a.txt", |_| {});
    assert_eq!(text(&view, cx), "≒\n");
    // 1 行目に字を足す（字の並びが変わるので、持っているバイト列は当たらない）
    keys(cx, "Aa");
    press(cx, "escape");
    save(&view, cx);
    assert_eq!(
        host.bytes("/w/a.txt"),
        Some(vec![0x87, 0x90, b'a', b'\n']),
        "このファイルでは「≒」は 8790 だけなので、直した行も 8790"
    );
    assert_eq!(
        message(&view, cx).0,
        "Saved /w/a.txt",
        "標準の符号に書き換えた字はないので、数は添えない"
    );
}

/// 改行コードの混在と、変わる符号の両方があるファイル: どちらの記録も当たるので、直した行だけが変わる
#[gpui_kit::test]
fn saving_keeps_both_the_line_endings_and_the_bytes_that_did_not_change(cx: &mut TestAppContext) {
    // 1 行目は 8790 + CRLF、2 行目は LF、3 行目は CRLF
    let original = vec![
        0x87, 0x90, b'\r', b'\n', b'a', b'b', b'c', b'\n', b'd', b'e', b'f', b'\r', b'\n',
    ];
    let host = Arc::new(MemoryHost::default().with_bytes("/w/a.txt", &original));
    let (view, cx) = open_in(cx, &host, "/w/a.txt", |_| {});
    assert_eq!(text(&view, cx), "≒\nabc\ndef\n");
    // 3 行目を直して保存 → 1・2 行目はバイト列も改行コードもそのまま
    keys(cx, "jjx");
    save(&view, cx);
    assert_eq!(
        host.bytes("/w/a.txt"),
        Some(vec![
            0x87, 0x90, b'\r', b'\n', b'a', b'b', b'c', b'\n', b'e', b'f', b'\r', b'\n',
        ])
    );
    // 元に戻して保存すると、読んだときのファイルとそのまま同じ
    keys(cx, "u");
    save(&view, cx);
    assert_eq!(host.bytes("/w/a.txt"), Some(original));
}

// MARK: 新しいファイル（ない名前を開いたタブ）

/// 新しいファイルとして開いたタブ（`path` にファイルはない）を、見えないウインドウに出す
fn open_new_file<'a>(
    cx: &'a mut TestAppContext,
    host: &Arc<MemoryHost>,
    path: &str,
) -> (gpui_kit::Entity<DocumentView>, &'a mut VisualTestContext) {
    let host: Arc<dyn crate::host::Host> = host.clone();
    let path = std::path::PathBuf::from(path);
    super::show(cx, AppConfig::default(), |config, window, cx| {
        DocumentView::file(
            config,
            host,
            path,
            zz_core::encoding::DecodedFile::empty(),
            zz_core::app::document::KnownDisk::Absent,
            window,
            cx,
        )
    })
}

/// 新しいファイルのタブは、保存するまでステータスバーに「新しいファイル」と出す（名前の打ち間違いに気づくため）。
/// 保存したら、親のフォルダを作ってファイルを書き、出さなくなる
#[gpui_kit::test]
fn a_new_file_says_so_in_the_status_bar_until_it_is_saved(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (view, cx) = open_new_file(cx, &host, "/w/sub/new.txt");
    let shows_new_file = |cx: &mut VisualTestContext| {
        crate::test_support::render(cx);
        cx.update(|window, _| {
            gpui_kit::test::TestWindowExt::try_find(window, super::super::status_bar::NEW_FILE_ID)
                .is_some()
        })
    };
    assert!(shows_new_file(cx));
    assert!(!view.read_with(cx, |view, _| view.has_unsaved_changes()));
    save(&view, cx);
    assert_eq!(host.bytes("/w/sub/new.txt"), Some(Vec::new()));
    assert_eq!(host.created_folders(), [std::path::PathBuf::from("/w/sub")]);
    assert!(!shows_new_file(cx));
}

// MARK: 名前を替える保存と、その場で書く保存（書き方は Core の `save_method` が決める）

/// ふつうのファイルは名前を替えて保存する（ファイルの番号が新しくなる）
#[gpui_kit::test]
fn a_plain_file_is_saved_by_renaming(cx: &mut TestAppContext) {
    let (host, view, cx) = open_with_host(cx, "/w/a.txt", "abc\n", |_| {});
    let before = host.inode("/w/a.txt");
    keys(cx, "x");
    save(&view, cx);
    assert_eq!(host.bytes("/w/a.txt"), Some(b"bc\n".to_vec()));
    assert_eq!(host.save_methods(), [SaveMethod::Rename]);
    assert_ne!(host.inode("/w/a.txt"), before);
    assert!(message(&view, cx).0.starts_with("Saved"));
}

/// ハードリンクのあるファイルはその場で書く（ファイルの番号は変わらない）
#[gpui_kit::test]
fn a_file_with_hard_links_is_saved_in_place(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", "abc\n")
            .with_hard_link("/w/a.txt"),
    );
    let (view, cx) = open_in(cx, &host, "/w/a.txt", |_| {});
    let before = host.inode("/w/a.txt");
    keys(cx, "x");
    save(&view, cx);
    assert_eq!(host.bytes("/w/a.txt"), Some(b"bc\n".to_vec()));
    assert_eq!(
        host.save_methods(),
        [SaveMethod::InPlace(InPlaceReason::HardLinks)]
    );
    assert_eq!(host.inode("/w/a.txt"), before);
}

/// 持ち主がほかの人のファイルは、一時ファイルに持ち主を当てられないので、その場で書く
#[gpui_kit::test]
fn a_file_owned_by_someone_else_is_saved_in_place(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", "abc\n")
            .with_other_owner("/w/a.txt"),
    );
    let (view, cx) = open_in(cx, &host, "/w/a.txt", |_| {});
    keys(cx, "x");
    save(&view, cx);
    assert_eq!(host.bytes("/w/a.txt"), Some(b"bc\n".to_vec()));
    assert_eq!(
        host.save_methods(),
        [SaveMethod::InPlace(InPlaceReason::OwnerNotKept)]
    );
}

/// 一時フォルダの直下のファイルはその場で書き（`crontab -e` のように開いたまま待つプログラムのため）、下の深い所は
/// 名前を替える
#[gpui_kit::test]
fn only_a_file_right_under_a_temporary_folder_is_saved_in_place(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/tmp/crontab.abc", "abc\n")
            .with_file("/tmp/repo/a.txt", "abc\n")
            .with_temporary_folder("/tmp"),
    );
    let (top, cx) = open_in(cx, &host, "/tmp/crontab.abc", |_| {});
    keys(cx, "x");
    save(&top, cx);
    let (deep, cx) = open_in(cx, &host, "/tmp/repo/a.txt", |_| {});
    keys(cx, "x");
    save(&deep, cx);
    assert_eq!(
        host.save_methods(),
        [
            SaveMethod::InPlace(InPlaceReason::TemporaryFolder),
            SaveMethod::Rename
        ]
    );
}

/// シンボリックリンクへの保存は、リンク先を名前を替えて保存する（リンクは残り、リンク先の番号が新しくなる）
#[gpui_kit::test]
fn a_symlink_is_saved_by_renaming_its_target(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/real.txt", "abc\n")
            .with_symlink("/w/link.txt", "/w/real.txt"),
    );
    let (view, cx) = open_in(cx, &host, "/w/link.txt", |_| {});
    let before = host.inode("/w/real.txt");
    keys(cx, "x");
    save(&view, cx);
    assert_eq!(host.bytes("/w/real.txt"), Some(b"bc\n".to_vec()));
    assert_eq!(host.save_methods(), [SaveMethod::Rename]);
    assert_ne!(host.inode("/w/real.txt"), before);
}

/// 名前を替えるのを断られたら（権限など）、その場で書き直し、保存は成功する
#[gpui_kit::test]
fn a_refused_rename_is_saved_in_place(cx: &mut TestAppContext) {
    let (host, view, cx) = open_with_host(cx, "/w/a.txt", "abc\n", |_| {});
    host.fail_next_save(
        "/w/a.txt",
        FailedStep::Rename,
        std::io::ErrorKind::PermissionDenied,
    );
    let before = host.inode("/w/a.txt");
    keys(cx, "x");
    save(&view, cx);
    assert_eq!(host.bytes("/w/a.txt"), Some(b"bc\n".to_vec()));
    assert_eq!(
        host.save_methods(),
        [SaveMethod::InPlace(InPlaceReason::RenameFailed)]
    );
    assert_eq!(host.inode("/w/a.txt"), before);
    assert!(!view.read_with(cx, |view, _| view.has_unsaved_changes()));
    assert!(message(&view, cx).0.starts_with("Saved"));
}

/// 書いている間（待たせている保存）は、決めた書き方の状態を見せる: 名前を替える保存は、同じフォルダの保存の一時
/// ファイルのパスを添え、その場で書く保存は、その場で書いている
#[gpui_kit::test]
fn a_held_save_shows_how_it_writes(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", "abc\n")
            .with_file("/w/b.txt", "abc\n")
            .with_hard_link("/w/b.txt"),
    );
    let (renamed, cx) = open_in(cx, &host, "/w/a.txt", |_| {});
    host.hold_lane("/w/a.txt");
    keys(cx, "x");
    save(&renamed, cx);
    let (in_place, cx) = open_in(cx, &host, "/w/b.txt", |_| {});
    host.hold_lane("/w/b.txt");
    keys(cx, "x");
    save(&in_place, cx);
    let phases = host.held_write_phases();
    assert_eq!(phases.len(), 2, "{phases:?}");
    let WritePhase::ViaTemporary(temporary) = &phases[0] else {
        unreachable!("not via a temporary: {phases:?}");
    };
    assert_eq!(temporary.parent(), Some(std::path::Path::new("/w")));
    assert!(
        zz_core::app::save_method::parse_temporary_name(temporary.file_name().unwrap_or_default())
            .is_some(),
        "{temporary:?}"
    );
    assert_eq!(phases[1], WritePhase::InPlace);
    assert_eq!(
        host.release_lane("/w/a.txt") + host.release_lane("/w/b.txt"),
        2
    );
    cx.run_until_parked();
    assert_eq!(host.bytes("/w/a.txt"), Some(b"bc\n".to_vec()));
    assert_eq!(host.bytes("/w/b.txt"), Some(b"bc\n".to_vec()));
}

// MARK: 日本語入力で変換している途中の保存

/// 変換が終わったかを見直すまで時計を進める
fn after_composition_poll(cx: &mut VisualTestContext) {
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(200));
    cx.run_until_parked();
}

/// 変換を取り消す（確定せずに変換中の文字を消す。日本語入力で Esc を押した）
fn cancel_composition(view: &gpui_kit::Entity<DocumentView>, cx: &mut VisualTestContext) {
    use gpui_kit::EntityInputHandler as _;
    let state = view.read_with(cx, |view, _| view.editor.clone());
    cx.update(|window, cx| {
        state.update(cx, |state, cx| {
            state.replace_and_mark_text_in_range(None, "", None, window, cx);
            state.unmark_text(window, cx);
        });
    });
    cx.run_until_parked();
}

/// `ab`（末尾の改行なし、末尾に改行を足す設定）の `/w/a.txt` を開く
fn ab_without_a_final_newline(
    cx: &mut TestAppContext,
) -> (
    Arc<MemoryHost>,
    gpui_kit::Entity<DocumentView>,
    &mut VisualTestContext,
) {
    open_with_host(cx, "/w/a.txt", "ab", add_final_newline)
}

/// 変換している途中（2 行目の頭で `ね`）は `path` を書かず（中身は `before` のまま）、`猫` に確定してから、確定した
/// 文字で書く（足す改行も確定した文字の後ろ）
fn written_once_committed(
    host: &MemoryHost,
    view: &gpui_kit::Entity<DocumentView>,
    cx: &mut VisualTestContext,
    path: &str,
    before: Option<&str>,
) {
    after_composition_poll(cx);
    assert_eq!(text(view, cx), "ab\nね", "変換が終わったことにした");
    assert_eq!(
        host.bytes(path),
        before.map(|before| before.as_bytes().to_vec()),
        "確定する前に書いた"
    );
    commit(view, cx, "猫");
    after_composition_poll(cx);
    assert_eq!(host.bytes(path), Some("ab\n猫\n".as_bytes().to_vec()));
}

/// 保存（Cmd-S・メニュー・パレット）を変換の途中に頼んだら、確定するまで待ち、確定した文字で書く（変換中の文字は
/// テキストに入っているが確定していない。書くと確定していない文字がファイルに入り、末尾に足す改行が変換中の文字と
/// 入れ替わって、あとで確定した文字が改行の後ろに入る）
#[gpui_kit::test]
fn saving_while_composing_writes_once_committed(cx: &mut TestAppContext) {
    let (host, view, cx) = ab_without_a_final_newline(cx);
    keys(cx, "A<enter>");
    mark(&view, cx, "ね");
    save(&view, cx);
    written_once_committed(&host, &view, cx, "/w/a.txt", Some("ab"));
    assert_eq!(text(&view, cx), "ab\n猫\n");
    assert!(!view.read_with(cx, |view, _| view.has_unsaved_changes()));
}

/// 待っている保存は、変換を取り消したら、変換中の文字を除いたテキストで書く
#[gpui_kit::test]
fn a_save_waiting_for_the_composition_writes_once_it_is_cancelled(cx: &mut TestAppContext) {
    let (host, view, cx) = ab_without_a_final_newline(cx);
    keys(cx, "A<enter>");
    mark(&view, cx, "ね");
    save(&view, cx);
    after_composition_poll(cx);
    assert_eq!(host.bytes("/w/a.txt"), Some(b"ab".to_vec()));
    cancel_composition(&view, cx);
    after_composition_poll(cx);
    assert_eq!(host.bytes("/w/a.txt"), Some(b"ab\n".to_vec()));
    assert_eq!(text(&view, cx), "ab\n");
}

/// `:w`（Insert モードの `Ctrl-O` で開いたコマンドラインで打ち、そのあいだ本文の変換が残っていた）も、確定して
/// から書く
#[gpui_kit::test]
fn write_command_while_composing_writes_once_committed(cx: &mut TestAppContext) {
    let (host, view, cx) = ab_without_a_final_newline(cx);
    keys(cx, "A<enter><c-o>:");
    mark(&view, cx, "ね");
    keys(cx, "w<enter>");
    written_once_committed(&host, &view, cx, "/w/a.txt", Some("ab"));
}

/// `:wq` も、確定してから書いて閉じる（確定していない文字を書いて閉じない）
#[gpui_kit::test]
fn write_quit_while_composing_writes_and_closes_once_committed(cx: &mut TestAppContext) {
    let (host, view, cx) = ab_without_a_final_newline(cx);
    let closes = count_close_requests(&view, cx);
    keys(cx, "A<enter><c-o>:");
    mark(&view, cx, "ね");
    keys(cx, "wq<enter>");
    after_composition_poll(cx);
    assert_eq!(closes.get(), 0, "確定する前に閉じた");
    written_once_committed(&host, &view, cx, "/w/a.txt", Some("ab"));
    assert_eq!(closes.get(), 1);
}

/// `:w 名前`（ほかのファイルに写す）も、確定してから写す
#[gpui_kit::test]
fn writing_a_copy_while_composing_writes_once_committed(cx: &mut TestAppContext) {
    let (host, view, cx) = ab_without_a_final_newline(cx);
    keys(cx, "A<enter><c-o>:");
    mark(&view, cx, "ね");
    keys(cx, "w b.txt<enter>");
    written_once_committed(&host, &view, cx, "/w/b.txt", None);
}

/// `:sav 名前` も、確定してから書く
#[gpui_kit::test]
fn save_as_name_while_composing_writes_once_committed(cx: &mut TestAppContext) {
    let (host, view, cx) = ab_without_a_final_newline(cx);
    keys(cx, "A<enter><c-o>:");
    mark(&view, cx, "ね");
    keys(cx, "sav b.txt<enter>");
    written_once_committed(&host, &view, cx, "/w/b.txt", None);
}

/// 名前を付けて保存（ダイアログ）も、確定してから書く
#[gpui_kit::test]
fn save_as_while_composing_writes_once_committed(cx: &mut TestAppContext) {
    let (host, view, cx) = ab_without_a_final_newline(cx);
    keys(cx, "A<enter>");
    mark(&view, cx, "ね");
    cx.update(|window, cx| view.update(cx, |view, cx| view.save_as(window, cx)));
    // ダイアログは、基準のフォルダが届いてから出る
    cx.run_until_parked();
    cx.simulate_new_path_selection(|_| Some(std::path::PathBuf::from("/w/b.txt")));
    cx.run_until_parked();
    written_once_committed(&host, &view, cx, "/w/b.txt", None);
}

/// パレットの「保存（ほかの変更を上書き）」も、確定してから書く
#[gpui_kit::test]
fn saving_overwriting_while_composing_writes_once_committed(cx: &mut TestAppContext) {
    let (host, view, cx) = ab_without_a_final_newline(cx);
    keys(cx, "A<enter>");
    mark(&view, cx, "ね");
    cx.update(|window, cx| view.update(cx, |view, cx| view.save_overwriting(window, cx)));
    cx.run_until_parked();
    written_once_committed(&host, &view, cx, "/w/a.txt", Some("ab"));
}

/// 無題のタブの保存（保存先を尋ねる）も、確定してから書く
#[gpui_kit::test]
fn saving_an_untitled_tab_while_composing_writes_once_committed(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (view, cx) = open_untitled(cx, &host, "ab\n");
    keys(cx, "o");
    mark(&view, cx, "ね");
    save(&view, cx);
    cx.simulate_new_path_selection(|_| Some(std::path::PathBuf::from("/w/b.txt")));
    cx.run_until_parked();
    after_composition_poll(cx);
    assert_eq!(text(&view, cx), "ab\nね\n");
    assert_eq!(host.bytes("/w/b.txt"), None, "確定する前に書いた");
    commit(&view, cx, "猫");
    after_composition_poll(cx);
    assert_eq!(host.bytes("/w/b.txt"), Some("ab\n猫\n".as_bytes().to_vec()));
}
