//! 画面の機能ごとの状態機械（sans-IO）。
//!
//! どの状態機械も `handle(&mut self, 入力, …) -> Vec<Command>` の形で、IO をせずに状態を変え、
//! してほしいことを `Command` のデータで返す（effects as data）。Shell が `Command` を解釈して実行する。

pub mod ai;
pub mod ai_chat;
pub mod closed;
pub mod diff;
pub mod document;
pub mod ex_palette;
pub mod find;
pub mod finder;
pub mod grid;
pub mod key_ledger;
pub mod recent;
pub mod recent_commands;
pub mod status_message;
pub mod tab_names;
pub mod tab_queries;
pub mod tabs;
