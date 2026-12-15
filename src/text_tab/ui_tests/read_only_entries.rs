//! 読み取り専用のテキストのタブでは、テキストを変えるどの入口からもテキストが変わらない（入口ごとのテスト）。
//!
//! 入口ごとに同じ操作を 2 回する。編集できるタブでは変わること（操作そのものが効いていて、確かめる意味が
//! あること）と、読み取り専用にしたタブでは変わらず、止めたことを知らせることを確かめる。
//! 待っている間に読み取り専用にした外部コマンドの結果も、当てずに止める。
//!
//! 入口は `read_only_entries!` に並べる。**この呼び出しが入口の一覧そのもの**で、入口を 1 つ足せば
//! テストが 1 本増える。OS で違うキーの入口は、`#[cfg]` を付けて並べる。

use std::sync::Arc;

use gpui_kit::base::input::{Cut, Paste, Undo};
use gpui_kit::{TestAppContext, VisualTestContext};
use zz_core::app::change_marks::{COMPUTE_DELAY, RowHalf};
use zz_core::app::status_notice::Severity;
use zz_core::config::{AppConfig, KeyStyle};

use super::super::testing::{open_window, selected_tab, summary, text_pane_config};
use super::{open_path, text};
use crate::actions::{
    DeleteRows, InsertRowBelow, OpenSort, RevertChange, RevertChangeHere, ToggleReadOnly,
};
use crate::find_bar::{PATTERN_ID, REPLACEMENT_ID};
use crate::host::memory::MemoryHost;
use crate::table_pane::SortAscending;
use crate::test_support::{
    act, click, clipboard_key, input, keys, press, primary, render, set_clipboard,
};

/// 止めたときの知らせ
const BLOCKED: &str = "Cannot edit: the tab is read-only";

/// 入口 1 つ分（`read_only_entries!` が入口ごとのテストにする。名前はテストの名前）
struct Entry {
    /// 開くファイルの名前（`.csv` なら表で開く設定と合わせる）と中身
    file: &'static str,
    text: &'static str,
    configure: fn(&mut AppConfig),
    /// 読み取り専用にする前にすること（元に戻す編集をしておく・外部コマンドを頼んでおく）
    before: fn(&MemoryHost, &mut VisualTestContext),
    /// 読み取り専用にしたあとですること
    after: fn(&MemoryHost, &mut VisualTestContext),
    /// 止めたことを知らせるか（日本語入力で確定した文字は、読み取り専用の間は受け口を登録しないので届かない）
    notifies: bool,
}

fn nothing(_: &MemoryHost, _: &mut VisualTestContext) {}

fn with_vim(_: &mut AppConfig) {}

fn without_vim(config: &mut AppConfig) {
    config.keymap = KeyStyle::Plain;
}

/// 表で開く設定
fn table(config: &mut AppConfig) {
    config.csv.table = true;
}

/// 表で開き、Vim は使わない設定
fn plain_table(config: &mut AppConfig) {
    config.csv.table = true;
    config.keymap = KeyStyle::Plain;
}

/// 置換で検索バーを開いて検索語と置換文字列を打ち、`button` を押す
fn replace_with_bar(cx: &mut VisualTestContext, button: &'static str) {
    let replace = if cfg!(target_os = "macos") {
        "cmd-alt-f"
    } else {
        "ctrl-h"
    };
    // 欄を押してから打つ（どちらの欄にフォーカスがあるかに頼らない）
    press(cx, replace);
    click(cx, PATTERN_ID);
    keys(cx, "cat");
    click(cx, REPLACEMENT_ID);
    keys(cx, "dog");
    click(cx, button);
}

/// 0 番目の外部コマンドを `output` で終わらせる。読み取り専用で動かさなかったなら何もしない
fn finish_first(host: &MemoryHost, cx: &mut VisualTestContext, output: &str) {
    let _ = host.finish_command(0, Ok(output.to_string()));
    cx.run_until_parked();
}

/// 前の語を消す編集のキー（macOS は Option-Backspace、Linux は Ctrl-Backspace）
fn erase_word(cx: &mut VisualTestContext) {
    let key = if cfg!(target_os = "macos") {
        "alt-backspace"
    } else {
        "ctrl-backspace"
    };
    press(cx, key);
}

/// 字下げを深くする編集のキー（macOS は Cmd-]、Linux は Ctrl-]）
fn indent(cx: &mut VisualTestContext) {
    let key = if cfg!(target_os = "macos") {
        "cmd-]"
    } else {
        "ctrl-]"
    };
    press(cx, key);
}

/// 1 行目を変え（`x`）、変更箇所の印を計算し終えるまで待って描く
fn edit_and_wait_for_marks(cx: &mut VisualTestContext) {
    keys(cx, "x");
    cx.executor().advance_clock(COMPUTE_DELAY);
    cx.run_until_parked();
    render(cx);
}

/// 入口ごとのテストを作る。**この呼び出しが入口の一覧そのもの**で、入口を 1 つ足せばテストが 1 本増える
/// （[`Entry`] の配列は持たない。表とテストの一覧が食い違う余地をなくすため）。テストの名前がその入口の名前
macro_rules! read_only_entries {
    ($($(#[$note:meta])* $name:ident { $($field:ident: $value:expr),* $(,)? })*) => {
        $(
            $(#[$note])*
            #[gpui_kit::test]
            fn $name(cx: &mut TestAppContext) {
                check(cx, &Entry { $($field: $value),* });
            }
        )*
    };
}

read_only_entries! {
    // Vim（Normal モードのキー・Ex コマンド・Insert モード・元に戻す）
    read_only_blocks_vim_x {
        file: "a.txt",
        text: "cat cat\n",
        configure: with_vim,
        before: nothing,
        after: |_, cx| keys(cx, "x"),
        notifies: true,
    }
    read_only_blocks_vim_yyp {
        file: "a.txt",
        text: "cat cat\n",
        configure: with_vim,
        before: nothing,
        after: |_, cx| keys(cx, "yyp"),
        notifies: true,
    }
    read_only_blocks_vim_insert {
        file: "a.txt",
        text: "cat cat\n",
        configure: with_vim,
        before: nothing,
        // 読み取り専用なら `i` で Insert モードに入らないので、`x` も Normal モードの `x` になって止まる
        after: |_, cx| keys(cx, "ix"),
        notifies: true,
    }
    read_only_blocks_vim_replace_mode {
        file: "a.txt",
        text: "cat cat\n",
        configure: with_vim,
        before: nothing,
        // 読み取り専用なら `R` で置換モードに入らないので、`x` も Normal モードの `x` になって止まる
        after: |_, cx| keys(cx, "Rx"),
        notifies: true,
    }
    read_only_blocks_vim_typing_after_entering_insert_mode {
        file: "a.txt",
        text: "cat cat\n",
        configure: with_vim,
        before: |_, cx| keys(cx, "i"),
        after: |_, cx| keys(cx, "xyz"),
        notifies: true,
    }
    read_only_blocks_vim_delete_in_insert_mode {
        file: "a.txt",
        text: "cat cat\n",
        configure: with_vim,
        before: |_, cx| keys(cx, "i"),
        after: |_, cx| keys(cx, "<del>"),
        notifies: true,
    }
    read_only_blocks_vim_u {
        file: "a.txt",
        text: "cat cat\n",
        configure: with_vim,
        before: |_, cx| keys(cx, "x"),
        after: |_, cx| keys(cx, "u"),
        notifies: true,
    }
    read_only_blocks_the_substitute_command {
        file: "a.txt",
        text: "cat cat\n",
        configure: with_vim,
        before: nothing,
        after: |_, cx| keys(cx, ":s/cat/dog/g<enter>"),
        notifies: true,
    }
    read_only_blocks_the_norm_command {
        file: "a.txt",
        text: "cat cat\n",
        configure: with_vim,
        before: nothing,
        after: |_, cx| keys(cx, ":%norm Ax<enter>"),
        notifies: true,
    }
    // 検索バーで打つ Vim の `/` を、オペレータのあとで確定する（`d/t` + Enter）
    read_only_blocks_an_operator_before_a_search_in_the_bar {
        file: "a.txt",
        text: "cat cat\n",
        configure: with_vim,
        before: nothing,
        after: |_, cx| keys(cx, "d/t<enter>"),
        notifies: true,
    }
    // 検索バーの置換
    read_only_blocks_find_bar_replace {
        file: "a.txt",
        text: "cat cat\n",
        configure: with_vim,
        before: nothing,
        after: |_, cx| replace_with_bar(cx, "replace"),
        notifies: true,
    }
    read_only_blocks_find_bar_replace_all {
        file: "a.txt",
        text: "cat cat\n",
        configure: with_vim,
        before: nothing,
        after: |_, cx| replace_with_bar(cx, "replace-all"),
        notifies: true,
    }
    // 表（CSV / TSV の表表示）: キー・メニュー・貼り付け・元に戻す・並べ替え
    read_only_blocks_table_x {
        file: "a.csv",
        text: "a,b\nc,d\n",
        configure: table,
        before: nothing,
        after: |_, cx| keys(cx, "x"),
        notifies: true,
    }
    read_only_blocks_table_dd {
        file: "a.csv",
        text: "a,b\nc,d\n",
        configure: table,
        before: nothing,
        after: |_, cx| keys(cx, "dd"),
        notifies: true,
    }
    read_only_blocks_the_table_cell_editor {
        file: "a.csv",
        text: "a,b\nc,d\n",
        configure: table,
        before: nothing,
        after: |_, cx| keys(cx, "ixyz<enter>"),
        notifies: true,
    }
    read_only_blocks_rewriting_a_table_cell {
        file: "a.csv",
        text: "a,b\nc,d\n",
        configure: table,
        before: nothing,
        after: |_, cx| keys(cx, "sxyz<enter>"),
        notifies: true,
    }
    read_only_blocks_table_insert_row_from_the_menu {
        file: "a.csv",
        text: "a,b\nc,d\n",
        configure: table,
        before: nothing,
        after: |_, cx| act(cx, InsertRowBelow),
        notifies: true,
    }
    read_only_blocks_table_delete_rows_from_the_menu {
        file: "a.csv",
        text: "a,b\nc,d\n",
        configure: plain_table,
        before: nothing,
        after: |_, cx| act(cx, DeleteRows),
        notifies: true,
    }
    read_only_blocks_table_paste {
        file: "a.csv",
        text: "a,b\nc,d\n",
        configure: table,
        before: |_, cx| set_clipboard(cx, "Z"),
        after: |_, cx| act(cx, Paste),
        notifies: true,
    }
    read_only_blocks_table_u {
        file: "a.csv",
        text: "a,b\nc,d\n",
        configure: table,
        before: |_, cx| keys(cx, "x"),
        after: |_, cx| keys(cx, "u"),
        notifies: true,
    }
    read_only_blocks_table_sorting_from_the_menu {
        file: "a.csv",
        text: "n\nb\na\n",
        configure: table,
        before: nothing,
        after: |_, cx| act(cx, SortAscending),
        notifies: true,
    }
    // 並べ替えバーを開いて鍵を入れたあとで読み取り専用にして、Enter で並べ替える
    // （読み取り専用のタブではバーそのものを開けない。それは `table` で確かめる）
    read_only_blocks_the_table_sort_bar {
        file: "a.csv",
        text: "n\nb\na\n",
        configure: table,
        before: |_, cx| {
            act(cx, OpenSort);
            keys(cx, "A");
        },
        after: |_, cx| keys(cx, "<enter>"),
        notifies: true,
    }
    // `:r` と `:{範囲}!`（外部コマンドを動かす前に止める）
    read_only_blocks_reading_a_file_in {
        file: "a.txt",
        text: "cat cat\n",
        configure: with_vim,
        before: nothing,
        after: |_, cx| keys(cx, ":r other.txt<enter>"),
        notifies: true,
    }
    read_only_blocks_reading_a_command_output_in {
        file: "a.txt",
        text: "cat cat\n",
        configure: with_vim,
        before: nothing,
        after: |host, cx| {
            keys(cx, ":r !date<enter>");
            finish_first(host, cx, "today\n");
        },
        notifies: true,
    }
    read_only_blocks_filtering_a_range_through_a_command {
        file: "a.txt",
        text: "cat cat\n",
        configure: with_vim,
        before: nothing,
        after: |host, cx| {
            keys(cx, ":%!tr a-z A-Z<enter>");
            finish_first(host, cx, "CAT CAT\n");
        },
        notifies: true,
    }
    // 外部コマンドを待っている間に読み取り専用にした: 結果を当てない
    read_only_blocks_a_command_output_that_arrives_later {
        file: "a.txt",
        text: "cat cat\n",
        configure: with_vim,
        before: |_, cx| keys(cx, ":r !date<enter>"),
        after: |host, cx| finish_first(host, cx, "today\n"),
        notifies: true,
    }
    read_only_blocks_a_filtered_range_that_arrives_later {
        file: "a.txt",
        text: "cat cat\n",
        configure: with_vim,
        before: |_, cx| keys(cx, ":%!tr a-z A-Z<enter>"),
        after: |host, cx| finish_first(host, cx, "CAT CAT\n"),
        notifies: true,
    }
    // 貼り付け・切り取り・元に戻す（メニューとショートカット）
    read_only_blocks_paste_from_the_menu {
        file: "a.txt",
        text: "cat cat\n",
        configure: with_vim,
        before: |_, cx| set_clipboard(cx, "Z"),
        after: |_, cx| act(cx, Paste),
        notifies: true,
    }
    read_only_blocks_cut_from_the_menu {
        file: "a.txt",
        text: "cat cat\n",
        configure: with_vim,
        before: |_, cx| keys(cx, "vl"),
        after: |_, cx| act(cx, Cut),
        notifies: true,
    }
    read_only_blocks_the_undo_shortcut_in_normal_mode {
        file: "a.txt",
        text: "cat cat\n",
        configure: with_vim,
        before: |_, cx| keys(cx, "x"),
        after: |_, cx| press(cx, &primary("z")),
        notifies: true,
    }
    read_only_blocks_undo_from_the_menu {
        file: "a.txt",
        text: "cat cat\n",
        configure: with_vim,
        before: |_, cx| keys(cx, "x"),
        after: |_, cx| act(cx, Undo),
        notifies: true,
    }
    read_only_blocks_the_paste_shortcut_without_vim {
        file: "a.txt",
        text: "cat cat\n",
        configure: without_vim,
        before: |_, cx| set_clipboard(cx, "Z"),
        after: |_, cx| press(cx, &clipboard_key("v")),
        notifies: true,
    }
    read_only_blocks_paste_from_the_menu_without_vim {
        file: "a.txt",
        text: "cat cat\n",
        configure: without_vim,
        before: |_, cx| set_clipboard(cx, "Z"),
        after: |_, cx| act(cx, Paste),
        notifies: true,
    }
    read_only_blocks_the_cut_shortcut_without_vim {
        file: "a.txt",
        text: "cat cat\n",
        configure: without_vim,
        before: |_, cx| keys(cx, "<s-right>"),
        after: |_, cx| press(cx, &clipboard_key("x")),
        notifies: true,
    }
    read_only_blocks_the_undo_shortcut_without_vim {
        file: "a.txt",
        text: "cat cat\n",
        configure: without_vim,
        before: |_, cx| keys(cx, "x"),
        after: |_, cx| press(cx, &primary("z")),
        notifies: true,
    }
    // Linux の、Vim を切っている本文の切り取り・貼り付け・やり直すのキー
    #[cfg(target_os = "linux")]
    read_only_blocks_ctrl_x_without_vim {
        file: "a.txt",
        text: "cat cat\n",
        configure: without_vim,
        before: |_, cx| keys(cx, "<s-right>"),
        after: |_, cx| press(cx, "ctrl-x"),
        notifies: true,
    }
    #[cfg(target_os = "linux")]
    read_only_blocks_ctrl_v_without_vim {
        file: "a.txt",
        text: "cat cat\n",
        configure: without_vim,
        before: |_, cx| set_clipboard(cx, "Z"),
        after: |_, cx| press(cx, "ctrl-v"),
        notifies: true,
    }
    // Linux の Vim の Insert モードの貼り付けのキー
    #[cfg(target_os = "linux")]
    read_only_blocks_ctrl_v_in_insert_mode {
        file: "a.txt",
        text: "cat cat\n",
        configure: with_vim,
        before: |_, cx| {
            set_clipboard(cx, "Z");
            keys(cx, "i");
        },
        after: |_, cx| press(cx, "ctrl-v"),
        notifies: true,
    }
    #[cfg(target_os = "linux")]
    read_only_blocks_ctrl_y_without_vim {
        file: "a.txt",
        text: "cat cat\n",
        configure: without_vim,
        before: |_, cx| {
            keys(cx, "x");
            press(cx, "ctrl-z");
        },
        after: |_, cx| press(cx, "ctrl-y"),
        notifies: true,
    }
    read_only_blocks_typing_without_vim {
        file: "a.txt",
        text: "cat cat\n",
        configure: without_vim,
        before: nothing,
        after: |_, cx| keys(cx, "xyz"),
        notifies: true,
    }
    read_only_blocks_enter_without_vim {
        file: "a.txt",
        text: "cat cat\n",
        configure: without_vim,
        before: nothing,
        after: |_, cx| keys(cx, "<enter>"),
        notifies: true,
    }
    read_only_blocks_tab_without_vim {
        file: "a.txt",
        text: "cat cat\n",
        configure: without_vim,
        before: nothing,
        after: |_, cx| keys(cx, "<tab>"),
        notifies: true,
    }
    read_only_blocks_backspace_without_vim {
        file: "a.txt",
        text: "cat cat\n",
        configure: without_vim,
        before: |_, cx| keys(cx, "<right>"),
        after: |_, cx| keys(cx, "<bs>"),
        notifies: true,
    }
    read_only_blocks_delete_without_vim {
        file: "a.txt",
        text: "cat cat\n",
        configure: without_vim,
        before: nothing,
        after: |_, cx| keys(cx, "<del>"),
        notifies: true,
    }
    // OS の編集のキー（語ごと・行頭まで消す・改行・字下げ。Vim を切っているときと Vim の Insert モード）
    read_only_blocks_erasing_a_word_without_vim {
        file: "a.txt",
        text: "cat cat\n",
        configure: without_vim,
        before: |_, cx| keys(cx, "<end>"),
        after: |_, cx| erase_word(cx),
        notifies: true,
    }
    read_only_blocks_erasing_a_word_in_insert_mode {
        file: "a.txt",
        text: "cat cat\n",
        configure: with_vim,
        before: |_, cx| keys(cx, "A"),
        after: |_, cx| erase_word(cx),
        notifies: true,
    }
    #[cfg(target_os = "macos")]
    read_only_blocks_erasing_to_the_line_start_without_vim {
        file: "a.txt",
        text: "cat cat\n",
        configure: without_vim,
        before: |_, cx| keys(cx, "<end>"),
        after: |_, cx| press(cx, "cmd-backspace"),
        notifies: true,
    }
    #[cfg(target_os = "macos")]
    read_only_blocks_erasing_to_the_line_end_without_vim {
        file: "a.txt",
        text: "cat cat\n",
        configure: without_vim,
        before: nothing,
        after: |_, cx| press(cx, "ctrl-k"),
        notifies: true,
    }
    read_only_blocks_shift_enter_without_vim {
        file: "a.txt",
        text: "cat cat\n",
        configure: without_vim,
        before: nothing,
        after: |_, cx| press(cx, "shift-enter"),
        notifies: true,
    }
    read_only_blocks_indenting_without_vim {
        file: "a.txt",
        text: "cat cat\n",
        configure: without_vim,
        before: nothing,
        after: |_, cx| indent(cx),
        notifies: true,
    }
    read_only_blocks_outdenting_in_insert_mode {
        file: "a.txt",
        text: "        cat\n",
        configure: with_vim,
        before: |_, cx| keys(cx, "A"),
        after: |_, cx| keys(cx, "<s-tab>"),
        notifies: true,
    }
    // Markdown のリストの項目を続ける・字下げを変える（Vim の Insert モードと、Vim を使わないとき）
    read_only_blocks_markdown_list_enter_in_insert_mode {
        file: "a.md",
        text: "- cat\n",
        configure: with_vim,
        before: |_, cx| keys(cx, "A"),
        after: |_, cx| keys(cx, "<enter>"),
        notifies: true,
    }
    read_only_blocks_markdown_list_tab_in_insert_mode {
        file: "a.md",
        text: "- cat\n",
        configure: with_vim,
        before: |_, cx| keys(cx, "A"),
        after: |_, cx| keys(cx, "<tab>"),
        notifies: true,
    }
    read_only_blocks_markdown_list_enter_without_vim {
        file: "a.md",
        text: "- cat\n",
        configure: without_vim,
        before: |_, cx| keys(cx, "<end>"),
        after: |_, cx| keys(cx, "<enter>"),
        notifies: true,
    }
    read_only_blocks_markdown_list_shift_tab_without_vim {
        file: "a.md",
        text: "    - cat\n",
        configure: without_vim,
        before: nothing,
        after: |_, cx| keys(cx, "<s-tab>"),
        notifies: true,
    }
    // 変更箇所の印の変更を戻す（パレットのコマンドと、印の右クリックメニューの項目。保存済みと比べた印を計算し終えて
    // から）
    read_only_blocks_revert_this_change {
        file: "a.txt",
        text: "cat cat\n",
        configure: with_vim,
        before: |_, cx| edit_and_wait_for_marks(cx),
        after: |_, cx| act(cx, RevertChange),
        notifies: true,
    }
    read_only_blocks_revert_change_here {
        file: "a.txt",
        text: "cat cat\n",
        configure: with_vim,
        before: |_, cx| edit_and_wait_for_marks(cx),
        after: |_, cx| {
            let here = RevertChangeHere {
                row: 0,
                half: RowHalf::Upper,
            };
            act(cx, here);
        },
        notifies: true,
    }
    read_only_blocks_committed_ime_text_without_vim {
        file: "a.txt",
        text: "cat cat\n",
        configure: without_vim,
        before: nothing,
        after: |_, cx| input(cx, "ねこ"),
        // 読み取り専用の間は日本語入力の受け口を登録しないので、確定した文字はこのタブに届かない
        notifies: false,
    }
}

/// 読み取り専用にするか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Access {
    Editable,
    ReadOnly,
}

/// 入口 1 つを動かした結果
struct Outcome {
    /// 読み取り専用にする直前のテキスト
    before: String,
    /// 操作のあとのテキスト
    after: String,
    /// 操作のあとのステータスバーの知らせ（文と重さ）
    message: Option<(String, Severity)>,
    /// 落ちたときに出す、操作のあとの状態の要約
    summary: String,
}

/// 入口 1 つを、新しく開いたテキストのタブで動かす
fn run(cx: &mut TestAppContext, entry: &Entry, access: Access) -> Outcome {
    let path = format!("/w/{}", entry.file);
    let host = Arc::new(
        MemoryHost::default()
            .with_file(&path, entry.text)
            .with_file("/w/other.txt", "inserted\n"),
    );
    let mut config = text_pane_config();
    (entry.configure)(&mut config);
    let (workspace, cx) = open_window(cx, &host, None, config);
    open_path(&workspace, cx, &path);
    let tab = selected_tab(&workspace, cx);
    (entry.before)(&host, cx);
    let before = text(&tab, cx);
    if access == Access::ReadOnly {
        act(cx, ToggleReadOnly);
    }
    (entry.after)(&host, cx);
    Outcome {
        before,
        after: text(&tab, cx),
        message: cx.update(|_, cx| tab.read(cx).message_text()),
        summary: summary(&tab, cx),
    }
}

/// 入口 1 つを確かめる（`read_only_entries!` が入口ごとに呼ぶ）。どの入口が落ちたかはテストの名前で分かる
fn check(cx: &mut TestAppContext, entry: &Entry) {
    let editable = run(cx, entry, Access::Editable);
    assert_ne!(
        editable.before, editable.after,
        "編集できるタブでは変わる（変わらなければ、この入口を確かめられていない）\n{}",
        editable.summary
    );
    let read_only = run(cx, entry, Access::ReadOnly);
    assert_eq!(
        read_only.before, read_only.after,
        "読み取り専用のタブでは変わらない\n{}",
        read_only.summary
    );
    if entry.notifies {
        assert_eq!(
            read_only.message,
            Some((BLOCKED.to_string(), Severity::Error)),
            "止めたことを知らせる\n{}",
            read_only.summary
        );
    }
}

// MARK: 入口の表の外のテスト

/// 読み取り専用のタブで断ったメニューの元に戻すは、上下に動くときに保つ列を消さない
#[gpui_kit::test]
fn refused_menu_undo_keeps_the_column_for_moving_up_and_down(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/a.txt", "abcdef\nab\nabcdef\n"));
    let (workspace, cx) = open_window(cx, &host, None, text_pane_config());
    open_path(&workspace, cx, "/w/a.txt");
    let tab = selected_tab(&workspace, cx);
    keys(cx, "x0llllj");
    act(cx, ToggleReadOnly);
    act(cx, Undo);
    assert_eq!(text(&tab, cx), "bcdef\nab\nabcdef\n");
    keys(cx, "j");
    let cursor = tab.read_with(cx, |tab, _| tab.text_cursor());
    assert_eq!(cursor, 13, "{}", summary(&tab, cx));
}
