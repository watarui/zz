//! 画面の機能ごとの状態機械（sans-IO）。
//!
//! どの状態機械も `handle(&mut self, 入力, …) -> Vec<XxxEffect>` の形で、IO をせずに状態を変え、
//! してほしいことを `XxxEffect` のデータで返す（effects as data）。Shell が `XxxEffect` を解釈して実行する。

pub mod change_marks;
pub mod clipboard_expiry;
pub mod closed;
pub mod deferred_load;
pub mod diff;
pub mod document;
pub mod double_shift;
pub mod ex_palette;
pub mod field_edit;
pub mod find;
pub mod fuzzy;
pub mod go_to_file;
pub mod guide;
pub mod key_ledger;
pub mod open_queue;
pub mod os_notice;
pub mod preview;
pub mod recent_commands;
pub mod recent_files;
pub mod records;
pub mod ruler;
pub mod save_method;
pub mod screen;
pub mod search_everywhere;
pub mod selection_summary;
pub mod setup;
pub mod state_file;
pub mod status_notice;
pub mod tab_names;
pub mod tab_queries;
pub mod table;
pub mod tabs;
pub mod usage;
pub mod waits;
