//! IME の変換（[`HeadlessEditor::compose`](crate::vim::HeadlessEditor::compose)・`commit`・`cancel_composition`）。
//! 変換中の文字は Vim にも履歴にも伝えず、確定した文字は Vim から見て打った文字になる

use super::Harness;
use crate::key::Millis;
use crate::text::TextSource as _;
use crate::vim::{Event, ModeKind};

/// 時計を進めて、変換中の文字を `text` で確定する（当てなかった依頼はない）
fn commit(vim: &mut Harness, text: &str) {
    vim.now += 10;
    let at = Millis(vim.now);
    let requests = vim.commit(text, at);
    assert!(requests.is_empty(), "{requests:?}");
}

/// `text` で `typed` のキーを打ったときのテキスト（カーソルは `|`）と、元に戻せる段の数
fn typed(text: &str, typed: &str) -> (String, usize) {
    let mut vim = Harness::new(text);
    vim.keys(typed);
    (vim.marked(), vim.undo_steps())
}

/// Insert モードで変換して確定すると、確定した文字列を打ったのと同じテキスト・同じ段の数になる
#[test]
fn committing_in_insert_mode_equals_typing_the_text() {
    let mut vim = Harness::new("a|b");
    vim.keys("i");
    vim.compose("あ");
    vim.compose("あい");
    commit(&mut vim, "愛");
    vim.keys("<Esc>");
    assert_eq!((vim.marked(), vim.undo_steps()), typed("a|b", "i愛<Esc>"));
    assert_eq!(vim.marked(), "a|愛b");
    assert_eq!(vim.undo_steps(), 1);
}

/// 確定した文字は、`.` で繰り返される
#[test]
fn committed_text_is_repeated_by_dot() {
    let mut vim = Harness::new("|ab");
    vim.keys("i");
    vim.compose("あ");
    commit(&mut vim, "亜");
    vim.keys("<Esc>.");
    assert_eq!(vim.marked(), "|亜亜ab");
    assert_eq!(vim.marked(), typed("|ab", "i亜<Esc>.").0);
}

/// 置換モードの変換中の文字は挿入として見せ、確定すると上書きする（Backspace で上書きした文字が戻る）
#[test]
fn committing_in_replace_mode_overwrites() {
    let mut vim = Harness::new("|abcd");
    vim.keys("R");
    vim.compose("あ");
    assert_eq!(vim.text().whole(), "あabcd");
    commit(&mut vim, "亜");
    assert_eq!(vim.marked(), "亜|bcd");
    vim.keys("<BS>");
    assert_eq!(vim.marked(), "|abcd");
    vim.keys("<Esc>");
    assert_eq!(vim.mode(), ModeKind::Normal);
}

/// 取り消すと、テキスト・選択・履歴・Vim の状態が変換の前と同じ（抜けて `.` を押すと、変換の前に打った分だけを
/// 繰り返す）
#[test]
fn cancelling_restores_the_text_the_selection_the_history_and_vim() {
    let mut vim = Harness::new("a|b");
    vim.keys("ix");
    let before = (
        vim.marked(),
        vim.buffer().selections().clone(),
        vim.undo_steps(),
        vim.mode(),
    );
    vim.compose("あ");
    vim.compose("あい");
    vim.cancel_composition();
    assert!(vim.composition().is_none());
    let after = (
        vim.marked(),
        vim.buffer().selections().clone(),
        vim.undo_steps(),
        vim.mode(),
    );
    assert_eq!(after, before);
    vim.keys("<Esc>.");
    assert_eq!((vim.marked(), vim.undo_steps()), typed("a|b", "ix<Esc>."));
}

/// Normal モードは変換を受けない（何も変えない）
#[test]
fn normal_mode_does_not_accept_a_composition() {
    let mut vim = Harness::new("a|b");
    assert!(!vim.accepts_composition());
    let generation = vim.buffer().generation();
    vim.compose("あ");
    assert!(vim.composition().is_none());
    commit(&mut vim, "亜");
    assert_eq!(vim.marked(), "a|b");
    assert_eq!(vim.buffer().generation(), generation);
    assert_eq!(vim.undo_steps(), 0);
}

/// Visual モードは変換を受けない
#[test]
fn visual_mode_does_not_accept_a_composition() {
    let mut vim = Harness::new("a|b");
    vim.keys("v");
    assert!(!vim.accepts_composition());
}

/// Insert モードは変換を受ける
#[test]
fn insert_mode_accepts_a_composition() {
    let mut vim = Harness::new("a|b");
    vim.keys("i");
    assert!(vim.accepts_composition());
}

/// 置換モードは変換を受ける
#[test]
fn replace_mode_accepts_a_composition() {
    let mut vim = Harness::new("a|b");
    vim.keys("R");
    assert!(vim.accepts_composition());
}

/// 変換中に `<Esc>` を押すと、今の変換中の文字で確定してから Normal モードに戻る（確定した文字は `.` で繰り返す）
#[test]
fn escape_during_a_composition_commits_and_returns_to_normal() {
    let mut vim = Harness::new("a|b");
    vim.keys("i");
    vim.compose("あ");
    vim.keys("<Esc>");
    assert_eq!(vim.mode(), ModeKind::Normal);
    assert!(vim.composition().is_none());
    assert_eq!((vim.marked(), vim.undo_steps()), typed("a|b", "iあ<Esc>"));
    vim.keys(".");
    assert_eq!(vim.marked(), typed("a|b", "iあ<Esc>.").0);
}

/// 変換中に変換と関係のないキーを押すと、今の変換中の文字で確定してから、そのキーを打つ
#[test]
fn a_key_during_a_composition_commits_first() {
    let mut vim = Harness::new("a|b");
    vim.keys("i");
    vim.compose("あ");
    vim.keys("x");
    assert!(vim.composition().is_none());
    assert_eq!(vim.marked(), "aあx|b");
    vim.keys("<Esc>");
    assert_eq!((vim.marked(), vim.undo_steps()), typed("a|b", "iあx<Esc>"));
}

/// 変換中に Vim の外から知らせが来ても、今の変換中の文字で先に確定する
#[test]
fn an_event_during_a_composition_commits_first() {
    let mut vim = Harness::new("a|b");
    vim.keys("i");
    vim.compose("あ");
    vim.handle(Event::SelectionChanged);
    assert!(vim.composition().is_none());
    assert_eq!(vim.marked(), "aあ|b");
}

/// 選択が複数あれば、変換中の文字は選択ごとに入り、確定した文字も選択ごとに入る（元に戻すと 1 段で戻る）
#[test]
fn composing_with_several_selections_commits_at_each() {
    let mut vim = Harness::new("|ab cd");
    vim.keys("i");
    vim.select_ranges(&[1..1, 4..4]);
    vim.compose("あ");
    assert_eq!(vim.text().whole(), "aあb cあd");
    commit(&mut vim, "亜");
    assert_eq!(vim.text().whole(), "a亜b c亜d");
    assert_eq!(vim.block_selections(), [4..4, 10..10]);
    vim.keys("<Esc>u");
    assert_eq!(vim.text().whole(), "ab cd");
}

/// 1 文字ずつ確定した文字も、打った文字と同じく脱出シーケンス（`jk`）になる（IME の受け口を通して打つとき）
#[test]
fn an_escape_sequence_committed_one_by_one_leaves_insert_mode() {
    let mut vim = Harness::new("a|b");
    vim.keys("i");
    commit(&mut vim, "j");
    commit(&mut vim, "k");
    assert_eq!(vim.mode(), ModeKind::Normal);
    assert_eq!((vim.marked(), vim.undo_steps()), typed("a|b", "ijk"));
}

/// 確定した文字列の途中で脱出シーケンスが打たれて Insert モードを抜けたら、残りの文字は打たない（Normal モードの
/// コマンドにしない）
#[test]
fn committed_text_after_an_escape_sequence_is_not_typed() {
    let mut vim = Harness::new("a|b");
    vim.keys("i");
    commit(&mut vim, "jkx");
    assert_eq!(vim.mode(), ModeKind::Normal);
    assert_eq!(vim.marked(), typed("a|b", "ijk").0);
}
