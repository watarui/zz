//! 外から届く行を当てる入口（`:r` の差し込み・`:{範囲}!` の置き換え）

use proptest::prelude::*;

use super::tests::{editor, keys, marked, plain, requests, text};
use super::{Editing, Editor, Received};
use crate::next::ex::AppRequest;
use crate::next::incoming::IncomingLines;
use crate::next::step::Effect;
use crate::next::text::VimText;
use crate::text::{Selections, floor_char_boundary};

/// 打ったキーで Vim が頼んだ `:r` か `:{範囲}!` から、頼みを作る
fn requested(vim: &mut Editor, keys: &str) -> IncomingLines {
    let asked = requests(vim, keys);
    let incoming = asked.iter().find_map(|effect| match effect {
        Effect::App(
            AppRequest::InsertLines { incoming, .. } | AppRequest::Filter { incoming, .. },
        ) => Some(incoming.clone()),
        _ => None,
    });
    assert!(
        incoming.is_some(),
        "`{keys}` は外から届く行を頼まない: {asked:?}"
    );
    incoming.expect("外から届く行の頼み")
}

// MARK: `:r`

/// 届いた中身を、カーソルの行の下に行として差し込み、カーソルは差し込んだ最初の行の頭へ
#[test]
fn read_lines_go_below_the_cursor_line() {
    let mut vim = editor("|one\ntwo\n");
    let incoming = requested(&mut vim, ":r x<CR>");
    assert_eq!(incoming.input(), "");
    assert!(matches!(
        vim.receive_lines(incoming, "a\nb\n"),
        Received::Applied
    ));
    assert_eq!(marked(&vim), "one\n|a\nb\ntwo\n");
}

/// 改行で終わらない最後の行の下には、前に改行を足して差し込む（中身の末尾の改行 1 つは行の区切り）
#[test]
fn read_lines_after_a_last_line_without_a_newline_start_with_one() {
    let mut vim = editor("one\n|two");
    let incoming = requested(&mut vim, ":r x<CR>");
    assert!(matches!(
        vim.receive_lines(incoming, "a\n"),
        Received::Applied
    ));
    assert_eq!(marked(&vim), "one\ntwo\n|a");
}

/// `:r` は元に戻す 1 回分で、戻すとテキストは頼んだときと同じ
#[test]
fn read_lines_are_one_undo_step() {
    let mut vim = editor("|one\ntwo\n");
    let incoming = requested(&mut vim, ":r x<CR>");
    assert!(matches!(
        vim.receive_lines(incoming, "a\nb\n"),
        Received::Applied
    ));
    keys(&mut vim, "u");
    assert_eq!(text(&vim), "one\ntwo\n");
    keys(&mut vim, "<C-r>");
    assert_eq!(text(&vim), "one\na\nb\ntwo\n");
}

/// 待っている間に差し込む所より前を書き換えたら、差し込まない（行の途中に入れない）
#[test]
fn read_lines_are_not_inserted_when_the_text_above_changed() {
    let mut vim = editor("|one\ntwo\n");
    let incoming = requested(&mut vim, ":r !date<CR>");
    keys(&mut vim, "x");
    assert!(matches!(
        vim.receive_lines(incoming, "today\n"),
        Received::Stale
    ));
    assert_eq!(text(&vim), "ne\ntwo\n");
}

/// 差し込む所より後ろを書き換えただけなら、そのまま差し込む
#[test]
fn read_lines_are_inserted_when_only_the_text_below_changed() {
    let mut vim = editor("|one\ntwo\n");
    let incoming = requested(&mut vim, ":r !date<CR>");
    keys(&mut vim, "jx");
    assert!(matches!(
        vim.receive_lines(incoming, "today\n"),
        Received::Applied
    ));
    assert_eq!(text(&vim), "one\ntoday\nwo\n");
}

/// マクロの中の `:r` は、頼んだときの行に当てる。残りのキーが前の行を消していたら、差し込まない
#[test]
fn read_lines_asked_in_a_macro_are_not_inserted_after_its_keys_changed_the_text() {
    let mut vim = editor("|1\n2\n3\n");
    keys(&mut vim, "qa:2r x<CR>ggddq");
    let incoming = requested(&mut vim, "@a");
    assert!(matches!(
        vim.receive_lines(incoming, "x\n"),
        Received::Stale
    ));
    assert_eq!(text(&vim), "3\n");
}

/// マクロの中の `:{範囲}!` は、残りのキーがテキストを変えていても、頼んだときの行を渡す
#[test]
fn a_filter_asked_in_a_macro_takes_the_lines_at_that_time() {
    let mut vim = editor("|1\n2\n3\n4\n5\n");
    keys(&mut vim, "qa:3!x<CR>ggddq");
    let incoming = requested(&mut vim, "@a");
    assert_eq!(incoming.input(), "4\n");
    assert!(matches!(
        vim.receive_lines(incoming, "x\n"),
        Received::Stale
    ));
    assert_eq!(text(&vim), "3\n4\n5\n");
}

/// Insert モードで打っている途中に届いても、打った分とも、そのあとで打つ分とも別の段。カーソルは打っている所のまま
/// （差し込んだ最初の行へ動かさない）
#[test]
fn read_lines_arriving_while_typing_are_an_undo_step_of_their_own() {
    let mut vim = editor("|one\ntwo\n");
    let incoming = requested(&mut vim, ":r !date<CR>");
    keys(&mut vim, "jAabc");
    assert!(matches!(
        vim.receive_lines(incoming, "today\n"),
        Received::Applied
    ));
    assert_eq!(text(&vim), "one\ntoday\ntwoabc\n");
    keys(&mut vim, "x<Esc>");
    assert_eq!(text(&vim), "one\ntoday\ntwoabcx\n");
    keys(&mut vim, "u");
    assert_eq!(text(&vim), "one\ntoday\ntwoabc\n");
    keys(&mut vim, "u");
    assert_eq!(text(&vim), "one\ntwoabc\n");
    keys(&mut vim, "u");
    assert_eq!(text(&vim), "one\ntwo\n");
}

/// 日本語入力で変換している途中に届いたら当てない（変換中の文字は、まだ履歴に入っていない）。変換はそのまま
/// 続けられる
#[test]
fn read_lines_are_not_inserted_while_composing() {
    let mut vim = editor("|abc\ndef\n");
    let incoming = requested(&mut vim, ":r !date<CR>");
    keys(&mut vim, "GA");
    vim.compose("ね");
    assert!(matches!(
        vim.receive_lines(incoming, "X\n"),
        Received::Stale
    ));
    assert_eq!(text(&vim), "abc\ndefね\n");
    assert!(vim.composition().is_some());
}

/// テキストを変える操作を止めていたら当てない（待っている間に読み取り専用にした）
#[test]
fn read_lines_are_not_inserted_while_editing_is_blocked() {
    let mut vim = editor("|one\n");
    let incoming = requested(&mut vim, ":r !date<CR>");
    vim.set_editing(Editing::Blocked);
    assert!(matches!(
        vim.receive_lines(incoming, "today\n"),
        Received::Blocked
    ));
    assert_eq!(text(&vim), "one\n");
}

// MARK: `:{範囲}!`

/// 範囲の行を、届いた出力で置き換える。標準入力に渡すのは範囲の行。カーソルは置き換えた範囲の頭
#[test]
fn filtered_lines_replace_the_range() {
    let mut vim = editor("z\n|b\na\nc\n");
    let incoming = requested(&mut vim, ":2,3!sort<CR>");
    assert_eq!(incoming.input(), "b\na\n");
    assert!(matches!(
        vim.receive_lines(incoming, "a\nb\n"),
        Received::Applied
    ));
    assert_eq!(marked(&vim), "z\n|a\nb\nc\n");
}

/// 出力の末尾に改行がなくても、次の行とつながらない
#[test]
fn filter_output_without_a_final_newline_keeps_the_next_line_apart() {
    let mut vim = editor("|b\na\nc\n");
    let incoming = requested(&mut vim, ":1,2!head -1<CR>");
    assert!(matches!(
        vim.receive_lines(incoming, "b"),
        Received::Applied
    ));
    assert_eq!(text(&vim), "b\nc\n");
}

/// 入力と同じ中身を返したフィルタも、やり直せる段を捨てる（Neovim は何も変えなくても段を作り、やり直せる段を
/// 捨てる。zz は段を作らない）
#[test]
fn filter_that_changes_nothing_drops_the_steps_to_redo() {
    let mut vim = editor("|ba\nc\n");
    keys(&mut vim, "xu");
    let incoming = requested(&mut vim, ":%!cat<CR>");
    assert!(matches!(
        vim.receive_lines(incoming, "ba\nc\n"),
        Received::Applied
    ));
    assert_eq!(vim.redo_steps(), 0);
    keys(&mut vim, "<C-r>");
    assert_eq!(text(&vim), "ba\nc\n");
}

/// 止めていれば、入力と同じ出力でも、ほかの出力のときと同じく何もしない（やり直せる段を捨てず、カーソルも動かさない）
#[test]
fn filter_that_changes_nothing_while_editing_is_blocked_keeps_the_steps_to_redo() {
    let mut vim = editor("|c\nba\n");
    keys(&mut vim, "jxu");
    let incoming = requested(&mut vim, ":1!cat<CR>");
    let cursor = vim.shown_cursor();
    vim.set_editing(Editing::Blocked);
    assert!(matches!(
        vim.receive_lines(incoming, "c\n"),
        Received::Blocked
    ));
    assert_eq!(vim.shown_cursor(), cursor);
    assert_eq!(vim.redo_steps(), 1);
}

/// 待っている間にその行を書き換えたら、出力は当てない（書いたものを消さない）
#[test]
fn filter_is_not_applied_when_the_lines_changed_while_waiting() {
    let mut vim = editor("|b\na\n");
    let incoming = requested(&mut vim, ":%!sort<CR>");
    keys(&mut vim, "x");
    assert!(matches!(
        vim.receive_lines(incoming, "a\nb\n"),
        Received::Stale
    ));
    assert_eq!(text(&vim), "\na\n");
}

/// Insert モードで打っている途中に出力が届いても、出力は打った分とも、そのあとで打つ分とも別の段。カーソルは
/// 打っている所のまま（出力の頭へ動かさない）
#[test]
fn filter_output_arriving_while_typing_is_an_undo_step_of_its_own() {
    let mut vim = editor("|b\nz\n");
    let incoming = requested(&mut vim, ":1!sort<CR>");
    keys(&mut vim, "jAabc");
    assert!(matches!(
        vim.receive_lines(incoming, "a\n"),
        Received::Applied
    ));
    assert_eq!(text(&vim), "a\nzabc\n");
    keys(&mut vim, "x<Esc>");
    assert_eq!(text(&vim), "a\nzabcx\n");
    keys(&mut vim, "u");
    assert_eq!(text(&vim), "a\nzabc\n");
    keys(&mut vim, "u");
    assert_eq!(text(&vim), "b\nzabc\n");
    keys(&mut vim, "u");
    assert_eq!(text(&vim), "b\nz\n");
}

/// 変換している途中に届いた出力も当てない
#[test]
fn filter_output_is_not_applied_while_composing() {
    let mut vim = editor("|b\na\nc\n");
    let incoming = requested(&mut vim, ":1,2!sort<CR>");
    keys(&mut vim, "GA");
    vim.compose("ね");
    assert!(matches!(
        vim.receive_lines(incoming, "a\nb\n"),
        Received::Stale
    ));
    assert_eq!(text(&vim), "b\na\ncね\n");
}

// MARK: 法則

proptest! {
    /// Vim を切っているとき、差し込んでから元に戻すと、テキストも選択の一覧も頼む前と同じ。やり直すと差し込んだあと
    /// と同じ
    #[test]
    fn inserting_then_undoing_restores_the_text_and_the_selections(
        text in "[ab\nあ]{0,12}",
        line in 0usize..6,
        content in "[xy\n]{0,6}",
        cursor in 0usize..20,
    ) {
        let mut editor = plain(&text);
        let cursor = floor_char_boundary(editor.text(), cursor.min(text.len()));
        editor.select(&Selections::cursor(cursor));
        let before = editor.buffer().selections().clone();
        let incoming = IncomingLines::insertion(&VimText::new(editor.text()), line);
        prop_assert!(matches!(editor.receive_lines(incoming, &content), Received::Applied));
        let inserted = self::text(&editor);
        editor.undo_outside_vim();
        prop_assert_eq!(self::text(&editor), text.clone());
        prop_assert_eq!(editor.buffer().selections(), &before);
        editor.redo_outside_vim();
        prop_assert_eq!(self::text(&editor), inserted);
    }

    /// Vim で動かしているときも、フィルタの出力で置き換えてから元に戻すと、テキストは頼む前と同じ
    #[test]
    fn filtering_then_undoing_restores_the_text(
        lines in prop::collection::vec("[ab]{0,3}", 1..5),
        first in 0usize..5,
        count in 1usize..5,
        output in "[xy\n]{0,6}",
    ) {
        let text = lines.join("\n") + "\n";
        let mut vim = editor(&format!("|{text}"));
        let last = lines.len();
        let first = first.min(last - 1) + 1;
        let end = (first + count - 1).min(last);
        let incoming = requested(&mut vim, &format!(":{first},{end}!sort<CR>"));
        prop_assert!(matches!(vim.receive_lines(incoming, &output), Received::Applied));
        keys(&mut vim, "u");
        prop_assert_eq!(self::text(&vim), text);
    }
}
