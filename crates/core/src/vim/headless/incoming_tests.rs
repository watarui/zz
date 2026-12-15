//! 画面のないエディタの、外から届く行を当てる入口（`:r` の差し込み・`:{範囲}!` の置き換え）

use proptest::prelude::*;

use super::{Editing, HeadlessEditor, IncomingLines, Received};
use crate::config::KeyStyle;
use crate::text::{RopeText, Selections, TextSource as _};
use crate::transform::command_output::TEXT_CHANGED_WHILE_WAITING;
use crate::vim::harness::Harness;
use crate::vim::{InsertSource, Settings, VimEffect};

/// 打ったキーで Vim が頼んだ `:r`（`InsertLines`）か `:{範囲}!`（`FilterThroughExternal`）から、頼みを作る
fn requested(vim: &mut Harness, keys: &str) -> IncomingLines {
    vim.others.clear();
    vim.keys(keys);
    let incoming = vim.others.iter().find_map(|effect| match effect {
        VimEffect::InsertLines {
            at, newline_before, ..
        } => Some(vim.incoming_insertion(*at, *newline_before)),
        VimEffect::FilterThroughExternal { range, .. } => Some(vim.incoming_filter(range.clone())),
        _ => None,
    });
    assert!(
        incoming.is_some(),
        "`{keys}` は外から届く行を頼まない: {:?}",
        vim.others
    );
    incoming.expect("外から届く行の頼み")
}

/// 当てたか（当てなかった依頼は捨てる）
fn applied(received: &Received) -> bool {
    matches!(received, Received::Applied(_))
}

// MARK: `:r`

/// 届いた中身を、カーソルの行の下に行として差し込み、カーソルは差し込んだ最初の行の頭へ
#[test]
fn read_lines_go_below_the_cursor_line() {
    let mut vim = Harness::new("|one\ntwo\n");
    let incoming = requested(&mut vim, ":r x<CR>");
    assert_eq!(incoming.input(), "");
    assert!(applied(&vim.receive_lines(incoming, "a\nb\n")));
    assert_eq!(vim.marked(), "one\n|a\nb\ntwo\n");
}

/// 改行で終わらない最後の行の下には、前に改行を足して差し込む（中身の末尾の改行 1 つは行の区切り）
#[test]
fn read_lines_after_a_last_line_without_a_newline_start_with_one() {
    let mut vim = Harness::new("one\n|two");
    let incoming = requested(&mut vim, ":r x<CR>");
    assert!(applied(&vim.receive_lines(incoming, "a\n")));
    assert_eq!(vim.marked(), "one\ntwo\n|a");
}

/// `:r` は元に戻す 1 回分で、戻すとテキストは頼んだときと同じ
#[test]
fn read_lines_are_one_undo_step() {
    let mut vim = Harness::new("|one\ntwo\n");
    let incoming = requested(&mut vim, ":r x<CR>");
    assert!(applied(&vim.receive_lines(incoming, "a\nb\n")));
    vim.keys("u");
    assert_eq!(vim.text().whole(), "one\ntwo\n");
    vim.keys("<C-r>");
    assert_eq!(vim.text().whole(), "one\na\nb\ntwo\n");
}

/// 待っている間に差し込む所より前を書き換えたら、差し込まない（行の途中に入れない）
#[test]
fn read_lines_are_not_inserted_when_the_text_above_changed() {
    let mut vim = Harness::new("|one\ntwo\n");
    let incoming = requested(&mut vim, ":r !date<CR>");
    vim.keys("x");
    assert!(matches!(
        vim.receive_lines(incoming, "today\n"),
        Received::Stale
    ));
    assert_eq!(vim.text().whole(), "ne\ntwo\n");
}

/// 差し込む所より後ろを書き換えただけなら、そのまま差し込む
#[test]
fn read_lines_are_inserted_when_only_the_text_below_changed() {
    let mut vim = Harness::new("|one\ntwo\n");
    let incoming = requested(&mut vim, ":r !date<CR>");
    vim.keys("jx");
    assert!(applied(&vim.receive_lines(incoming, "today\n")));
    assert_eq!(vim.text().whole(), "one\ntoday\nwo\n");
}

/// Insert モードで打っている途中に届いても、打った分とも、そのあとで打つ分とも別の段。カーソルは打っている所のまま
/// （差し込んだ最初の行へ動かさない）
#[test]
fn read_lines_arriving_while_typing_are_an_undo_step_of_their_own() {
    let mut vim = Harness::new("|one\ntwo\n");
    let incoming = requested(&mut vim, ":r !date<CR>");
    vim.keys("jAabc");
    assert!(applied(&vim.receive_lines(incoming, "today\n")));
    assert_eq!(vim.text().whole(), "one\ntoday\ntwoabc\n");
    vim.keys("x<Esc>");
    assert_eq!(vim.text().whole(), "one\ntoday\ntwoabcx\n");
    vim.keys("u");
    assert_eq!(vim.text().whole(), "one\ntoday\ntwoabc\n");
    vim.keys("u");
    assert_eq!(vim.text().whole(), "one\ntwoabc\n");
    vim.keys("u");
    assert_eq!(vim.text().whole(), "one\ntwo\n");
}

/// 日本語入力で変換している途中に届いたら当てない（変換中の文字は、まだ履歴に入っていない）。変換はそのまま
/// 続けられる
#[test]
fn read_lines_are_not_inserted_while_composing() {
    let mut vim = Harness::new("|abc\ndef\n");
    let incoming = requested(&mut vim, ":r !date<CR>");
    vim.keys("GA");
    vim.compose("ね");
    assert!(matches!(
        vim.receive_lines(incoming, "X\n"),
        Received::Stale
    ));
    assert_eq!(vim.text().whole(), "abc\ndefね\n");
    assert!(vim.composition().is_some());
}

/// テキストを変える操作を止めていたら当てない（待っている間に読み取り専用にした）
#[test]
fn read_lines_are_not_inserted_while_editing_is_blocked() {
    let mut vim = Harness::new("|one\n");
    let incoming = requested(&mut vim, ":r !date<CR>");
    vim.set_editing(Editing::Blocked);
    assert!(matches!(
        vim.receive_lines(incoming, "today\n"),
        Received::Blocked
    ));
    assert_eq!(vim.text().whole(), "one\n");
}

/// ファイルの名前と外部コマンドのどちらから読んでも、頼みは同じ（読むのは呼ぶ側）
#[test]
fn read_requests_name_what_to_read() {
    let mut vim = Harness::new("|one\n");
    vim.keys(":r memo.txt<CR>:r !date<CR>");
    let sources: Vec<&InsertSource> = vim
        .others
        .iter()
        .filter_map(|effect| match effect {
            VimEffect::InsertLines { source, .. } => Some(source),
            _ => None,
        })
        .collect();
    assert_eq!(
        sources,
        [
            &InsertSource::File("memo.txt".into()),
            &InsertSource::External("date".into())
        ]
    );
}

// MARK: `:{範囲}!`

/// 範囲の行を、届いた出力で置き換える。標準入力に渡すのは範囲の行。カーソルは置き換えた範囲の頭
#[test]
fn filtered_lines_replace_the_range() {
    let mut vim = Harness::new("z\n|b\na\nc\n");
    let incoming = requested(&mut vim, ":2,3!sort<CR>");
    assert_eq!(incoming.input(), "b\na\n");
    assert!(applied(&vim.receive_lines(incoming, "a\nb\n")));
    assert_eq!(vim.marked(), "z\n|a\nb\nc\n");
}

/// 出力の末尾に改行がなくても、次の行とつながらない
#[test]
fn filter_output_without_a_final_newline_keeps_the_next_line_apart() {
    let mut vim = Harness::new("|b\na\nc\n");
    let incoming = requested(&mut vim, ":1,2!head -1<CR>");
    assert!(applied(&vim.receive_lines(incoming, "b")));
    assert_eq!(vim.text().whole(), "b\nc\n");
}

/// 入力と同じ中身を返したフィルタも、やり直せる段を捨てる（Neovim は何も変えなくても段を作り、やり直せる段を
/// 捨てる。zz は段を作らない）
#[test]
fn filter_that_changes_nothing_drops_the_steps_to_redo() {
    let mut vim = Harness::new("|ba\nc\n");
    vim.keys("xu");
    let incoming = requested(&mut vim, ":%!cat<CR>");
    assert!(applied(&vim.receive_lines(incoming, "ba\nc\n")));
    assert_eq!(vim.redo_steps(), 0);
    vim.keys("<C-r>");
    assert_eq!(vim.text().whole(), "ba\nc\n");
}

/// 止めていれば、入力と同じ出力でも、ほかの出力のときと同じく何もしない（やり直せる段を捨てず、カーソルも動かさない）
#[test]
fn filter_that_changes_nothing_while_editing_is_blocked_keeps_the_steps_to_redo() {
    let mut vim = Harness::new("|c\nba\n");
    vim.keys("jxu");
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
    let mut vim = Harness::new("|b\na\n");
    let incoming = requested(&mut vim, ":%!sort<CR>");
    vim.keys("x");
    assert!(matches!(
        vim.receive_lines(incoming, "a\nb\n"),
        Received::Stale
    ));
    assert_eq!(vim.text().whole(), "\na\n");
}

/// Insert モードで打っている途中に出力が届いても、出力は打った分とも、そのあとで打つ分とも別の段。カーソルは
/// 打っている所のまま（出力の頭へ動かさない）
#[test]
fn filter_output_arriving_while_typing_is_an_undo_step_of_its_own() {
    let mut vim = Harness::new("|b\nz\n");
    let incoming = requested(&mut vim, ":1!sort<CR>");
    vim.keys("jAabc");
    assert!(applied(&vim.receive_lines(incoming, "a\n")));
    assert_eq!(vim.text().whole(), "a\nzabc\n");
    vim.keys("x<Esc>");
    assert_eq!(vim.text().whole(), "a\nzabcx\n");
    vim.keys("u");
    assert_eq!(vim.text().whole(), "a\nzabc\n");
    vim.keys("u");
    assert_eq!(vim.text().whole(), "b\nzabc\n");
    vim.keys("u");
    assert_eq!(vim.text().whole(), "b\nz\n");
}

/// 変換している途中に届いた出力も当てない
#[test]
fn filter_output_is_not_applied_while_composing() {
    let mut vim = Harness::new("|b\na\nc\n");
    let incoming = requested(&mut vim, ":1,2!sort<CR>");
    vim.keys("GA");
    vim.compose("ね");
    assert!(matches!(
        vim.receive_lines(incoming, "a\nb\n"),
        Received::Stale
    ));
    assert_eq!(vim.text().whole(), "b\na\ncね\n");
}

/// 当てなかったときの知らせは英語の 1 文
#[test]
fn the_notice_for_a_stale_result_is_one_sentence() {
    assert!(TEXT_CHANGED_WHILE_WAITING.starts_with("The text changed while waiting"));
}

// MARK: 法則

/// `text` の `line` 行目の頭（行の数を越えたらテキストの終わり）と、そこが改行で終わらない最後の行の後ろか
fn line_boundary(text: &str, line: usize) -> (usize, bool) {
    let rope = RopeText::new(text);
    if line < rope.line_count() {
        (rope.line_start(line), false)
    } else {
        (rope.len(), !text.is_empty() && !text.ends_with('\n'))
    }
}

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
        let mut editor = HeadlessEditor::new(RopeText::new(&text), 0, Settings::default());
        editor.set_key_style(KeyStyle::Plain);
        let cursor = crate::text::floor_char_boundary(editor.text(), cursor.min(text.len()));
        let _ = editor.select(&Selections::cursor(cursor));
        let before = editor.buffer().selections().clone();
        let (at, newline_before) = line_boundary(&text, line);
        let incoming = editor.incoming_insertion(at, newline_before);
        prop_assert!(matches!(editor.receive_lines(incoming, &content), Received::Applied(_)));
        let inserted = editor.text().rope().to_string();
        let _ = editor.undo_outside_vim();
        prop_assert_eq!(editor.text().rope().to_string(), text.clone());
        prop_assert_eq!(editor.buffer().selections(), &before);
        let _ = editor.redo_outside_vim();
        prop_assert_eq!(editor.text().rope().to_string(), inserted);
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
        let mut vim = Harness::new(&format!("|{text}"));
        let last = lines.len();
        let first = first.min(last - 1) + 1;
        let end = (first + count - 1).min(last);
        let incoming = requested(&mut vim, &format!(":{first},{end}!sort<CR>"));
        prop_assert!(matches!(vim.receive_lines(incoming, &output), Received::Applied(_)));
        vim.keys("u");
        prop_assert_eq!(vim.text().whole(), text);
    }
}
