//! Vim のテスト
//!
//! [`Harness`]（画面のないエディタを、テストの書き方で包んだもの）が依頼を当て、テキストとカーソルで振る舞いを
//! 確かめる。カーソル位置はテキスト中の `|` で表す（`|` 自体はテキストに含めない）。

mod against_nvim;
mod auto_indent;
mod block;
mod context_mark;
mod control_aliases;
mod edges;
mod engine;
mod ex_more;
mod extra;
mod hlsearch;
mod insert_copy;
mod insert_erase;
mod insert_moves;
mod insert_one_command;
mod jump_list;
mod label_jump;
mod leader;
mod ledger_requests;
mod lists;
mod more_commands;
mod mutation_gaps;
mod neovim_defaults;
mod neovim_gaps;
mod nvim_findings;
mod parity;
mod placed_cursors;
mod populate;
mod registers;
mod replace_mode;
mod requested;
mod screen;
mod screen_rows;
mod sentence;
mod small_gaps;
mod status;
mod substitute_case;
mod trailing_line;
mod undo_cursor;
mod usage;
mod visual_end;

pub use super::harness::Harness;

#[test]
fn harness_basics() {
    let mut vim = Harness::new("a|bc");
    vim.keys("x");
    assert_eq!(vim.marked(), "a|c");
    vim.keys("u");
    assert_eq!(vim.marked(), "a|bc");
    vim.control('r');
    assert_eq!(vim.marked(), "a|c");
}
