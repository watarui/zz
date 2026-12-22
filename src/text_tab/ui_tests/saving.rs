//! テキストのタブの保存の段取り: 書けなかったとき・保存する文字コード・閉じる保存（`:wq` `:x` `ZZ`）・末尾の改行を
//! 足す設定・日本語入力の変換の途中の保存。
//!
//! 書くバイト列と末尾の改行を足すかは付帯情報が決め（`zz-core` の `Document` のテスト）、足したあとのカーソルと
//! 元に戻す段は Core のエディタが決める（`Editor` のテスト）。ここでは、テキストのタブがそれらをつないで、
//! 書いて・知らせて・閉じるかを確かめる。外界は記憶だけの `MemoryHost`。

use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::base::input::{Paste, SelectAll};
use gpui_kit::{Entity, EntityInputHandler as _, TestAppContext, VisualTestContext};
use zz_core::app::document::DocumentEvent;
use zz_core::app::save_method::{InPlaceReason, SaveMethod};
use zz_core::app::status_notice::Severity;
use zz_core::app::tabs::TabId;
use zz_core::config::{AppConfig, FinalNewline, KeyStyle};
use zz_core::encoding::TextEncoding;
use zz_core::vim::ModeKind;
use zz_core::vim::Overwrite;

use super::super::TextTab;
use super::super::testing::{open_window, selected_tab, summary, vim_config};
use super::{file_text, ime, message, mode, open_path, text, unsaved, untitled_session};
use crate::host::Session;
use crate::host::memory::MemoryHost;
use crate::test_support::{act, keys, press, primary, set_clipboard};
use crate::workspace::Workspace;

/// 外界 `host` の `path` を、設定 `config` のテキストのタブで開く
fn open_in<'a>(
    cx: &'a mut TestAppContext,
    host: &Arc<MemoryHost>,
    path: &str,
    config: AppConfig,
) -> (
    Entity<Workspace>,
    Entity<TextTab>,
    &'a mut VisualTestContext,
) {
    let (workspace, cx) = open_window(cx, host, None, config);
    open_path(&workspace, cx, path);
    let tab = selected_tab(&workspace, cx);
    (workspace, tab, cx)
}

/// 中身 `text` の `/w/a.txt` を、設定 `config` のテキストのタブで開く
fn open_a<'a>(
    cx: &'a mut TestAppContext,
    text: &str,
    config: AppConfig,
) -> (
    Arc<MemoryHost>,
    Entity<Workspace>,
    Entity<TextTab>,
    &'a mut VisualTestContext,
) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", text));
    let (workspace, tab, cx) = open_in(cx, &host, "/w/a.txt", config);
    (host, workspace, tab, cx)
}

/// 書けない `/w/locked.txt`（中身 `text`）を、設定 `config` のテキストのタブで開く
fn open_locked<'a>(
    cx: &'a mut TestAppContext,
    text: &str,
    config: AppConfig,
) -> (
    Arc<MemoryHost>,
    Entity<Workspace>,
    Entity<TextTab>,
    &'a mut VisualTestContext,
) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/locked.txt", text)
            .with_unwritable("/w/locked.txt"),
    );
    let (workspace, tab, cx) = open_in(cx, &host, "/w/locked.txt", config);
    (host, workspace, tab, cx)
}

/// 中身 `text` の無題のタブ（選んでいる）と、空の無題のタブのセッション（1 つ目を閉じてもウインドウが残る）
fn untitled_and_another(text: &str) -> Session {
    let mut session = untitled_session(text);
    let mut other = session.tabs[0].clone();
    other.tab.id = TabId::new(2);
    other.text = Some("".into());
    session.tabs.push(other);
    session
}

/// 保存のアクション（Cmd-S・メニュー・パレットと同じ）
fn save(cx: &mut VisualTestContext) {
    act(cx, crate::actions::Save);
    cx.run_until_parked();
}

/// タブ `tab` を閉じたか（ウインドウが選んでいるテキストのタブが、ほかのタブになった）
fn closed(
    workspace: &Entity<Workspace>,
    tab: &Entity<TextTab>,
    cx: &mut VisualTestContext,
) -> bool {
    cx.update(|_, cx| {
        workspace
            .read(cx)
            .selected_text_tab()
            .is_none_or(|selected| selected.entity_id() != tab.entity_id())
    })
}

/// 知らせがエラーか
fn error_shown(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> bool {
    cx.update(|_, cx| {
        tab.read(cx)
            .message_text()
            .is_some_and(|(_, severity)| severity == Severity::Error)
    })
}

/// ステータスバーの位置（`行:列`）
fn position(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> String {
    tab.read_with(cx, TextTab::position)
}

/// 保存のとき、末尾に改行がなければ足す設定（Vim のキー）
fn adding_final_newline() -> AppConfig {
    let mut config = vim_config();
    config.files.final_newline = FinalNewline::Add;
    config
}

/// Vim を使わない設定
fn without_vim(mut config: AppConfig) -> AppConfig {
    config.keymap = KeyStyle::Plain;
    config
}

// MARK: 書けなかったとき・文字コード

// ---- マクロの中の保存 ----

/// マクロの中の `:w` は、流した時点の本文を書く。あとのキーで変えた分は、保存していない変更として残る
#[gpui_kit::test]
fn a_write_in_a_macro_saves_the_text_of_that_moment(cx: &mut TestAppContext) {
    let (host, _workspace, tab, cx) = open_a(cx, "one\ntwo\nthree\n", vim_config());
    keys(cx, "qq:w<enter>ddq");
    cx.run_until_parked();
    keys(cx, "@q");
    cx.run_until_parked();
    assert_eq!(text(&tab, cx), "three\n");
    assert_eq!(
        file_text(&host, "/w/a.txt").as_deref(),
        Some("two\nthree\n")
    );
    assert!(unsaved(&tab, cx));
}

/// マクロの中の `:w` のあとの編集を元に戻すと、保存済みに戻る（書いた版と同じテキストになるため）
#[gpui_kit::test]
fn undoing_the_edit_after_a_write_in_a_macro_leaves_nothing_unsaved(cx: &mut TestAppContext) {
    let (_host, _workspace, tab, cx) = open_a(cx, "one\ntwo\nthree\n", vim_config());
    keys(cx, "qq:w<enter>ddq");
    cx.run_until_parked();
    keys(cx, "@q");
    cx.run_until_parked();
    keys(cx, "u");
    cx.run_until_parked();
    assert_eq!(text(&tab, cx), "two\nthree\n");
    assert!(!unsaved(&tab, cx));
}

/// マクロの中の 2 つ目の `:w` は、1 つ目を書いている間に頼まれても、2 つ目を流した時点の本文を書く
#[gpui_kit::test]
fn a_second_write_in_a_macro_saves_the_text_of_its_own_moment(cx: &mut TestAppContext) {
    let (host, _workspace, tab, cx) = open_a(cx, "1\n2\n3\n4\n5\n", vim_config());
    keys(cx, "qq:w<enter>dd:w<enter>ddq");
    cx.run_until_parked();
    keys(cx, "@q");
    cx.run_until_parked();
    assert_eq!(text(&tab, cx), "5\n");
    assert_eq!(file_text(&host, "/w/a.txt").as_deref(), Some("4\n5\n"));
    assert!(unsaved(&tab, cx));
}

/// マクロの中の `:w ファイル` も、流した時点の本文を書く
#[gpui_kit::test]
fn a_copy_written_in_a_macro_has_the_text_of_that_moment(cx: &mut TestAppContext) {
    let (host, _workspace, tab, cx) = open_a(cx, "one\ntwo\nthree\n", vim_config());
    keys(cx, "qq:w! /w/copy.txt<enter>ddq");
    cx.run_until_parked();
    keys(cx, "@q");
    cx.run_until_parked();
    assert_eq!(text(&tab, cx), "three\n");
    assert_eq!(
        file_text(&host, "/w/copy.txt").as_deref(),
        Some("two\nthree\n")
    );
}

/// マクロの中の `:sav ファイル` も、流した時点の本文を書く。あとのキーで変えた分は、保存していない変更として残る
#[gpui_kit::test]
fn a_save_as_in_a_macro_saves_the_text_of_that_moment(cx: &mut TestAppContext) {
    let (host, _workspace, tab, cx) = open_a(cx, "one\ntwo\nthree\n", vim_config());
    keys(cx, "qq:sav! /w/b.txt<enter>ddq");
    cx.run_until_parked();
    keys(cx, "@q");
    cx.run_until_parked();
    assert_eq!(text(&tab, cx), "three\n");
    assert_eq!(
        file_text(&host, "/w/b.txt").as_deref(),
        Some("two\nthree\n")
    );
    assert!(unsaved(&tab, cx));
}

/// 書けなければ、変更は保存していないまま残り、エラーとして知らせる
#[gpui_kit::test]
fn failed_save_keeps_the_changes_and_reports_an_error(cx: &mut TestAppContext) {
    let (host, _, tab, cx) = open_locked(cx, "abc\n", vim_config());
    keys(cx, "x");
    save(cx);
    assert_eq!(file_text(&host, "/w/locked.txt").as_deref(), Some("abc\n"));
    assert!(unsaved(&tab, cx), "{}", summary(&tab, cx));
    let shown = message(&tab, cx).unwrap_or_default();
    assert!(shown.starts_with("Cannot save"), "{shown}");
    assert!(error_shown(&tab, cx));
}

/// 保存する文字コードを変えると、その文字コードで書く
#[gpui_kit::test]
fn saving_after_changing_the_encoding_converts_the_text(cx: &mut TestAppContext) {
    let (host, _, tab, cx) = open_a(cx, "あ\n", vim_config());
    cx.update(|window, cx| {
        tab.update(cx, |tab, cx| {
            tab.send_document(
                DocumentEvent::SetEncoding(TextEncoding::ShiftJis),
                window,
                cx,
            );
        });
    });
    save(cx);
    assert_eq!(host.bytes("/w/a.txt"), Some(vec![0x82, 0xA0, b'\n']));
}

/// 読めても書けない字（`Shift_JIS` の外字 F040）があれば、どの行を直しても保存を断る。ファイルは変えず、変更は
/// 保存していないまま残り、書けない字をエラーとして知らせる
#[gpui_kit::test]
fn a_character_that_cannot_be_written_back_refuses_the_save(cx: &mut TestAppContext) {
    let original = [0xF0, 0x40, b'\n', b'a', b'b', b'c', b'\n'];
    let host = Arc::new(MemoryHost::default().with_bytes("/w/a.txt", &original));
    let (_, tab, cx) = open_in(cx, &host, "/w/a.txt", vim_config());
    assert_eq!(text(&tab, cx), "\u{e000}\nabc\n");
    // 2 行目の頭の 1 字を消す（外字の行は触らない）
    keys(cx, "jx");
    save(cx);
    assert_eq!(host.bytes("/w/a.txt"), Some(original.to_vec()));
    assert!(unsaved(&tab, cx), "{}", summary(&tab, cx));
    assert!(error_shown(&tab, cx));
    assert_eq!(
        message(&tab, cx).as_deref(),
        Some("Cannot save: \"\u{e000}\" cannot be represented in Shift_JIS")
    );
}

/// 書き方は外界が決める（名前を替えるか、その場で書くか）: 持ち主がほかの人のファイルと、一時フォルダの直下のファイル
/// （`crontab -e` のように開いたまま待つプログラムのため）はその場で書き、一時フォルダの下の深い所は名前を替える
#[gpui_kit::test]
fn files_that_cannot_be_renamed_into_place_are_saved_in_place(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", "abc\n")
            .with_other_owner("/w/a.txt")
            .with_file("/tmp/crontab.abc", "abc\n")
            .with_file("/tmp/repo/a.txt", "abc\n")
            .with_temporary_folder("/tmp"),
    );
    let (workspace, _, cx) = open_in(cx, &host, "/w/a.txt", vim_config());
    keys(cx, "x");
    save(cx);
    for path in ["/tmp/crontab.abc", "/tmp/repo/a.txt"] {
        open_path(&workspace, cx, path);
        keys(cx, "x");
        save(cx);
    }
    assert_eq!(
        host.save_methods(),
        [
            SaveMethod::InPlace(InPlaceReason::OwnerNotKept),
            SaveMethod::InPlace(InPlaceReason::TemporaryFolder),
            SaveMethod::Rename
        ]
    );
    for path in ["/w/a.txt", "/tmp/crontab.abc", "/tmp/repo/a.txt"] {
        assert_eq!(file_text(&host, path).as_deref(), Some("bc\n"), "{path}");
    }
}

// MARK: 閉じる保存（`:wq` `:x` `ZZ`）

/// 書けないファイルの `:wq` は、保存できないので閉じない。`:x` も閉じない
#[gpui_kit::test]
fn write_quit_keeps_the_tab_when_saving_fails(cx: &mut TestAppContext) {
    let (host, workspace, tab, cx) = open_locked(cx, "abc\n", vim_config());
    keys(cx, "x:wq<enter>");
    cx.run_until_parked();
    assert_eq!(file_text(&host, "/w/locked.txt").as_deref(), Some("abc\n"));
    assert!(!closed(&workspace, &tab, cx));
    assert!(error_shown(&tab, cx));
    keys(cx, ":x<enter>");
    cx.run_until_parked();
    assert!(!closed(&workspace, &tab, cx));
}

/// 無題のタブの `:wq` は、保存先を選んで保存し終えてから閉じる。選ぶのをやめたら閉じない
#[gpui_kit::test]
fn write_quit_on_an_untitled_tab_closes_after_the_save_dialog(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open_window(
        cx,
        &host,
        Some(untitled_and_another("memo\n")),
        vim_config(),
    );
    let tab = selected_tab(&workspace, cx);
    // やめる
    keys(cx, ":wq<enter>");
    cx.run_until_parked();
    assert!(cx.did_prompt_for_new_path());
    assert!(!closed(&workspace, &tab, cx), "保存先を選ぶ前には閉じない");
    cx.simulate_new_path_selection(|_| None);
    cx.run_until_parked();
    assert!(!closed(&workspace, &tab, cx));
    // 選ぶ
    keys(cx, ":x<enter>");
    cx.run_until_parked();
    cx.simulate_new_path_selection(|_| Some(PathBuf::from("/w/memo.txt")));
    cx.run_until_parked();
    assert_eq!(host.bytes("/w/memo.txt"), Some(b"memo\n".to_vec()));
    assert!(closed(&workspace, &tab, cx));
}

/// 空の無題のタブの `:x` は、閉じても失うものがないので、保存先を尋ねずに閉じる
#[gpui_kit::test]
fn exit_on_an_empty_untitled_tab_closes_without_the_save_dialog(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open_window(cx, &host, Some(untitled_and_another("")), vim_config());
    let tab = selected_tab(&workspace, cx);
    keys(cx, ":x<enter>");
    cx.run_until_parked();
    assert!(!cx.did_prompt_for_new_path());
    assert!(closed(&workspace, &tab, cx));
}

/// `:x` `ZZ` は、保存していない変更があるときだけ書いてから閉じ、なければ書かずに閉じる（Neovim と同じ）。
/// 変更して元に戻した（保存した版と同じ）なら変更はない。`:wq` は変更がなくても書く
#[gpui_kit::test]
fn exit_writes_only_when_there_are_unsaved_changes(cx: &mut TestAppContext) {
    let (host, workspace, _, cx) = open_a(cx, "abc\n", vim_config());
    for command in [":x<enter>", "ZZ", ":x!<enter>", "xu:x<enter>"] {
        open_path(&workspace, cx, "/w/a.txt");
        let tab = selected_tab(&workspace, cx);
        keys(cx, command);
        cx.run_until_parked();
        assert!(closed(&workspace, &tab, cx), "{command}");
        assert_eq!(host.save_methods(), [], "{command}");
    }
    open_path(&workspace, cx, "/w/a.txt");
    let tab = selected_tab(&workspace, cx);
    keys(cx, ":wq<enter>");
    cx.run_until_parked();
    assert!(closed(&workspace, &tab, cx));
    assert_eq!(host.save_methods().len(), 1);
    open_path(&workspace, cx, "/w/a.txt");
    let tab = selected_tab(&workspace, cx);
    keys(cx, "xZZ");
    cx.run_until_parked();
    assert_eq!(file_text(&host, "/w/a.txt").as_deref(), Some("bc\n"));
    assert!(closed(&workspace, &tab, cx));
}

/// `:norm` の中の `ZZ` も、同じキーの中で変えたなら書いてから閉じる（Neovim と同じ）
#[gpui_kit::test]
fn exit_inside_normal_writes_the_change(cx: &mut TestAppContext) {
    let (host, workspace, tab, cx) = open_a(cx, "abcd\n", vim_config());
    keys(cx, ":norm xZZ<enter>");
    cx.run_until_parked();
    assert_eq!(file_text(&host, "/w/a.txt").as_deref(), Some("bcd\n"));
    assert!(closed(&workspace, &tab, cx));
}

// MARK: 末尾の改行を足す設定（`files.final_newline`）

/// 末尾に改行がなければ、本文にも足して書く。カーソルは動かさず、`u` で戻せる（戻すと保存していない変更になる）
#[gpui_kit::test]
fn saving_adds_a_final_newline_that_undo_takes_back(cx: &mut TestAppContext) {
    let (host, _, tab, cx) = open_a(cx, "ab\ncd", adding_final_newline());
    keys(cx, "l");
    save(cx);
    assert_eq!(file_text(&host, "/w/a.txt").as_deref(), Some("ab\ncd\n"));
    assert_eq!(text(&tab, cx), "ab\ncd\n");
    assert_eq!(position(&tab, cx), "1:2");
    assert!(!unsaved(&tab, cx), "{}", summary(&tab, cx));
    keys(cx, "u");
    assert_eq!(text(&tab, cx), "ab\ncd");
    assert!(unsaved(&tab, cx), "{}", summary(&tab, cx));
}

/// 改行で終わっていたファイルを空にしてから入れ直したら、既定（`keep`）でも終わりの改行を戻して書く（Neovim と
/// 同じ）。最後に打った Enter は終わりの改行になる（その後ろの空の行は行に数えない）。空のまま・
/// 改行で終わらなかったファイルは、そのまま書く
#[gpui_kit::test]
fn an_emptied_file_filled_again_gets_back_its_final_newline(cx: &mut TestAppContext) {
    for (file, typed, written, last_line) in [
        ("ab\n", "ggdGix<esc>", "x\n", "1:1"),
        ("ab\n", "ggdGix<enter><esc>", "x\n", "1:1"),
        ("ab\n", "ggdG", "", "1:1"),
        ("ab", "ggdGix<esc>", "x", "1:1"),
    ] {
        let (host, _, tab, cx) = open_a(cx, file, vim_config());
        keys(cx, typed);
        save(cx);
        assert_eq!(
            file_text(&host, "/w/a.txt").as_deref(),
            Some(written),
            "{file:?} {typed}"
        );
        assert_eq!(text(&tab, cx), written, "{file:?} {typed}");
        keys(cx, "G");
        assert_eq!(position(&tab, cx), last_line, "{file:?} {typed}");
    }
}

/// 空にした編集を元に戻したら、終わりの改行を戻さない（元に戻してから、改行で終わらない `b` を全部に貼り替えたら、
/// 改行なしで書く）
#[gpui_kit::test]
fn undoing_the_emptying_stops_getting_back_the_final_newline(cx: &mut TestAppContext) {
    let (host, _, tab, cx) = open_a(cx, "ab\n", vim_config());
    keys(cx, "xddiy<esc>uu");
    assert_eq!(text(&tab, cx), "b\n");
    act(cx, SelectAll);
    set_clipboard(cx, "b");
    act(cx, Paste);
    save(cx);
    assert_eq!(file_text(&host, "/w/a.txt").as_deref(), Some("b"));
}

/// やり直して空にしたあとの版に戻ったら、終わりの改行をまた戻す
#[gpui_kit::test]
fn redoing_the_emptying_gets_back_the_final_newline_again(cx: &mut TestAppContext) {
    for typed in ["xddiy<esc>uu<c-r><c-r>", "xggcGy<esc>u<c-r>"] {
        let (host, _, _, cx) = open_a(cx, "ab\n", vim_config());
        keys(cx, typed);
        save(cx);
        assert_eq!(
            file_text(&host, "/w/a.txt").as_deref(),
            Some("y\n"),
            "{typed}"
        );
    }
}

/// Vim を使わないときは、全部選んで消してから打ち直しても、改行を戻さずにテキストのまま書く（全部選んだまま打った
/// ときと同じ）
#[gpui_kit::test]
fn without_vim_an_emptied_file_is_written_as_it_is(cx: &mut TestAppContext) {
    let (host, _, tab, cx) = open_a(cx, "a\n", without_vim(vim_config()));
    // macOS の Cmd-A はメニューから届き、テストの画面にはメニューがないので、全部選ぶ操作を直接送る
    act(cx, SelectAll);
    press(cx, "backspace");
    assert_eq!(text(&tab, cx), "", "{}", summary(&tab, cx));
    keys(cx, "b");
    save(cx);
    assert_eq!(file_text(&host, "/w/a.txt").as_deref(), Some("b"));
}

/// 足した改行は、前の編集と別の 1 段。足してもカーソルは動かない。元に戻す・やり直すのカーソルは、Vim なら
/// 変えた所の頭（終わりの空の行は行に数えないので、最後の行）、Vim を使わなければ（アプリのショートカット）動かない
#[gpui_kit::test]
fn the_added_final_newline_is_one_step(cx: &mut TestAppContext) {
    let (undo, redo) = (
        format!("<{}>", primary("z")),
        format!("<{}>", primary("shift-z")),
    );
    let vim = ["jxggl", "u", "<c-r>", "2:1"];
    let plain = ["<down><delete><up><right>", &undo, &redo, "1:2"];
    for ([edit, undo, redo, back], config) in [
        (vim, adding_final_newline()),
        (plain, without_vim(adding_final_newline())),
    ] {
        let (_, _, tab, cx) = open_a(cx, "ab\ncd", config);
        let state = |cx: &mut VisualTestContext| (text(&tab, cx), position(&tab, cx));
        keys(cx, edit);
        save(cx);
        assert_eq!(state(cx), ("ab\nd\n".into(), "1:2".into()), "{edit}");
        keys(cx, undo);
        assert_eq!(state(cx), ("ab\nd".into(), back.into()), "{undo}");
        keys(cx, redo);
        assert_eq!(state(cx), ("ab\nd\n".into(), back.into()), "{redo}");
        keys(cx, undo);
        keys(cx, undo);
        assert_eq!(state(cx), ("ab\ncd".into(), "2:1".into()), "{undo}{undo}");
    }
}

/// Insert モードの途中で保存のアクションで足しても、打鍵の区切りは切らない: 回数つきの `A` の回数も、`.` で
/// 繰り返す入力も保存の前後をつないだもの。抜けてから `u` 1 回で入力ごと戻る
#[gpui_kit::test]
fn saving_in_insert_mode_keeps_the_count_and_the_repeat(cx: &mut TestAppContext) {
    let (host, _, tab, cx) = open_a(cx, "x", adding_final_newline());
    keys(cx, "3Aab");
    save(cx);
    assert_eq!(file_text(&host, "/w/a.txt").as_deref(), Some("xab\n"));
    assert_eq!(mode(&tab, cx), ModeKind::Insert);
    keys(cx, "c<esc>");
    assert_eq!(text(&tab, cx), "xabcabcabc\n");
    keys(cx, ".");
    assert_eq!(text(&tab, cx), "xabcabcabcabcabcabc\n");
    keys(cx, "uu");
    assert_eq!(text(&tab, cx), "x");
}

/// 足しても Vim の Visual モードの選択は動かさない。矩形選択も
#[gpui_kit::test]
fn saving_keeps_the_visual_selection(cx: &mut TestAppContext) {
    let (_, _, tab, cx) = open_a(cx, "ab\ncd", adding_final_newline());
    keys(cx, "vl");
    save(cx);
    assert_eq!(text(&tab, cx), "ab\ncd\n");
    assert_eq!(mode(&tab, cx), ModeKind::Visual);
    keys(cx, "d");
    assert_eq!(text(&tab, cx), "\ncd\n", "{}", summary(&tab, cx));

    let (_, _, tab, cx) = open_a(cx, "ab\ncd", adding_final_newline());
    keys(cx, "<c-v>jl");
    save(cx);
    assert_eq!(mode(&tab, cx), ModeKind::VisualBlock);
    keys(cx, "d");
    assert_eq!(text(&tab, cx), "\n\n", "{}", summary(&tab, cx));
}

/// 書けなかったら足さない（本文は変えず、変更のなかったタブは変更なしのまま）
#[gpui_kit::test]
fn a_failed_save_does_not_add_a_final_newline(cx: &mut TestAppContext) {
    let (host, _, tab, cx) = open_locked(cx, "ab", adding_final_newline());
    save(cx);
    assert!(error_shown(&tab, cx));
    assert_eq!(text(&tab, cx), "ab");
    assert!(!unsaved(&tab, cx), "{}", summary(&tab, cx));
    assert_eq!(file_text(&host, "/w/locked.txt").as_deref(), Some("ab"));
}

/// 読み取り専用で止めた保存では本文を変えない。`:w!` で押し切って書くときも足さない（利用者の編集を止めている）
#[gpui_kit::test]
fn a_read_only_tab_does_not_get_a_final_newline(cx: &mut TestAppContext) {
    let (host, _, tab, cx) = open_a(cx, "ab", adding_final_newline());
    act(cx, crate::actions::ToggleReadOnly);
    save(cx);
    assert!(error_shown(&tab, cx));
    assert_eq!(text(&tab, cx), "ab");
    assert!(!unsaved(&tab, cx), "{}", summary(&tab, cx));
    keys(cx, ":w!<enter>");
    cx.run_until_parked();
    let shown = message(&tab, cx).unwrap_or_default();
    assert!(shown.starts_with("Saved"), "{shown}");
    assert_eq!(file_text(&host, "/w/a.txt").as_deref(), Some("ab"));
    assert_eq!(text(&tab, cx), "ab");
}

// MARK: 日本語入力で変換している途中の保存

/// `ab`（末尾の改行なし）の `/w/a.txt` を末尾に改行を足す設定で開き、2 行目の頭で `ね` を変換している途中にする
fn composing_on_a_new_line(
    cx: &mut TestAppContext,
) -> (
    Arc<MemoryHost>,
    Entity<Workspace>,
    Entity<TextTab>,
    &mut VisualTestContext,
) {
    let (host, workspace, tab, cx) = open_a(cx, "ab", adding_final_newline());
    keys(cx, "A<enter>");
    ime(&tab, cx, |tab, window, cx| {
        tab.replace_and_mark_text_in_range(None, "ね", None, window, cx);
    });
    (host, workspace, tab, cx)
}

/// 変換している途中は `path` を書かず（中身は `before` のまま）、`猫` に確定してから、確定した文字で書く（足す改行も
/// 確定した文字の後ろ）
fn written_once_committed(
    host: &MemoryHost,
    tab: &Entity<TextTab>,
    cx: &mut VisualTestContext,
    path: &str,
    before: Option<&str>,
) {
    assert_eq!(text(tab, cx), "ab\nね", "{}", summary(tab, cx));
    assert_eq!(
        file_text(host, path).as_deref(),
        before,
        "確定する前に書いた"
    );
    ime(tab, cx, |tab, window, cx| {
        tab.replace_text_in_range(None, "猫", window, cx);
    });
    assert_eq!(file_text(host, path).as_deref(), Some("ab\n猫\n"));
}

/// 待っている保存は、変換を取り消したら、変換中の文字を除いたテキストで書く
#[gpui_kit::test]
fn a_save_waiting_for_the_composition_writes_once_it_is_cancelled(cx: &mut TestAppContext) {
    let (host, _, tab, cx) = composing_on_a_new_line(cx);
    save(cx);
    assert_eq!(file_text(&host, "/w/a.txt").as_deref(), Some("ab"));
    ime(&tab, cx, |tab, window, cx| {
        tab.replace_and_mark_text_in_range(None, "", None, window, cx);
        tab.unmark_text(window, cx);
    });
    assert_eq!(file_text(&host, "/w/a.txt").as_deref(), Some("ab\n"));
    assert_eq!(text(&tab, cx), "ab\n");
}

/// `:wq`（の段取り）も、確定してから書いて閉じる（確定していない文字を書いて閉じない）
#[gpui_kit::test]
fn write_quit_while_composing_writes_and_closes_once_committed(cx: &mut TestAppContext) {
    let (host, workspace, tab, cx) = composing_on_a_new_line(cx);
    cx.update(|window, cx| {
        tab.update(cx, |tab, cx| {
            tab.save_then(
                zz_core::app::document::AfterSave::Close,
                Overwrite::Unforced,
                None,
                window,
                cx,
            );
        });
    });
    cx.run_until_parked();
    assert!(!closed(&workspace, &tab, cx), "確定する前に閉じた");
    written_once_committed(&host, &tab, cx, "/w/a.txt", Some("ab"));
    assert!(closed(&workspace, &tab, cx));
}

/// `:w 名前`（ほかのファイルに写す）も、確定してから写す
#[gpui_kit::test]
fn writing_a_copy_while_composing_writes_once_committed(cx: &mut TestAppContext) {
    let (host, _, tab, cx) = composing_on_a_new_line(cx);
    cx.update(|window, cx| {
        tab.update(cx, |tab, cx| {
            tab.write_copy_named("b.txt", Overwrite::Unforced, None, window, cx);
        });
    });
    cx.run_until_parked();
    written_once_committed(&host, &tab, cx, "/w/b.txt", None);
}

/// `:sav 名前` も、確定してから書く
#[gpui_kit::test]
fn save_as_name_while_composing_writes_once_committed(cx: &mut TestAppContext) {
    let (host, _, tab, cx) = composing_on_a_new_line(cx);
    cx.update(|window, cx| {
        tab.update(cx, |tab, cx| {
            tab.save_as_name("b.txt", Overwrite::Unforced, None, window, cx);
        });
    });
    cx.run_until_parked();
    written_once_committed(&host, &tab, cx, "/w/b.txt", None);
}

/// 名前を付けて保存（ダイアログ）も、確定してから書く
#[gpui_kit::test]
fn save_as_while_composing_writes_once_committed(cx: &mut TestAppContext) {
    let (host, _, tab, cx) = composing_on_a_new_line(cx);
    cx.update(|window, cx| tab.update(cx, |tab, cx| tab.save_as(window, cx)));
    // ダイアログは、基準のフォルダが届いてから出る
    cx.run_until_parked();
    cx.simulate_new_path_selection(|_| Some(PathBuf::from("/w/b.txt")));
    cx.run_until_parked();
    written_once_committed(&host, &tab, cx, "/w/b.txt", None);
}

/// パレットの「保存（ほかの変更を上書き）」も、確定してから書く
#[gpui_kit::test]
fn saving_overwriting_while_composing_writes_once_committed(cx: &mut TestAppContext) {
    let (host, _, tab, cx) = composing_on_a_new_line(cx);
    cx.update(|window, cx| tab.update(cx, |tab, cx| tab.save_overwriting(window, cx)));
    cx.run_until_parked();
    written_once_committed(&host, &tab, cx, "/w/a.txt", Some("ab"));
}

/// 無題のタブの保存（保存先を尋ねる）も、確定してから書く
#[gpui_kit::test]
fn saving_an_untitled_tab_while_composing_writes_once_committed(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default());
    let (workspace, cx) = open_window(cx, &host, Some(untitled_and_another("ab\n")), vim_config());
    let tab = selected_tab(&workspace, cx);
    keys(cx, "o");
    ime(&tab, cx, |tab, window, cx| {
        tab.replace_and_mark_text_in_range(None, "ね", None, window, cx);
    });
    save(cx);
    cx.simulate_new_path_selection(|_| Some(PathBuf::from("/w/b.txt")));
    cx.run_until_parked();
    assert_eq!(text(&tab, cx), "ab\nね\n");
    assert_eq!(file_text(&host, "/w/b.txt"), None, "確定する前に書いた");
    ime(&tab, cx, |tab, window, cx| {
        tab.replace_text_in_range(None, "猫", window, cx);
    });
    assert_eq!(file_text(&host, "/w/b.txt").as_deref(), Some("ab\n猫\n"));
}
