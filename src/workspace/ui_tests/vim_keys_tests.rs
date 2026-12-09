//! キーの表（モード × キー → 起きること）を、macOS と Linux の両方で固定する。
//!
//! 「操作 → Vim のキー（OS 共通）/ macOS / Linux」の表と同じものを、ここで表駆動の
//! テストにする。キーの割り当ては「アプリ（`keymap`）」「Vim（`vim_input` と Core のキーの割り当ての表）」
//! 「エディタコンポーネント」の 3 か所で決まるので、組み合わせた結果をウインドウ全体で確かめる。
//!
//! どの行も、3 つの保存済みのファイルのタブ（真ん中を選んでいる）で始める。中身を変えていないファイルなので、
//! タブを閉じても確認は出ない。
//!
//! 最後に、表表示（CSV）のタブにフォーカスがあるときの `gt` `gT` `{N}gt` `]b` `[B` `Ctrl-6` を確かめる（表のキーはテキストの
//! Vim と別の機能が受け、同じタブの頼みを出す）。

use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::app::find::BarState;
use zz_core::config::{AppConfig, KeyStyle};
use zz_core::vim::ModeKind;

use super::{
    file, last_notice, open_path, open_with, palette_open, selected, selected_document_text,
    selected_path, session, tab_ids,
};
use crate::document_view::DocumentView;
use crate::host::memory::MemoryHost;
use crate::test_support::{input, keys as keys_in, press, primary};
use crate::workspace::Workspace;

/// 真ん中（選んでいる）のタブの中身
const MIDDLE: &str = "abc def\nghi\n";

/// 行の始めのモード（Vim を使うなら、そこへ入るキー）
#[derive(Debug, Clone, Copy)]
enum Start {
    Normal,
    /// `A`（1 行目の行末）で入る
    Insert,
    /// `v`（1 行目の先頭）で入る
    Visual,
    /// Vim を使わない
    NoVim,
}

/// 押すキー
#[derive(Debug, Clone, Copy)]
enum Keys {
    /// OS に依存しない書き方（`test_support::keys`。`<c-w>` は macOS でも Linux でも Ctrl-W）
    Plain(&'static str),
    /// アプリのショートカットの修飾キー（macOS は Cmd、Linux は Ctrl）を付けた 1 つのキー
    Primary(&'static str),
}

/// 起きること
#[derive(Debug, Clone, PartialEq, Eq)]
enum Outcome {
    /// タブ・本文・モード・カーソルの行・検索バーがそのまま
    Nothing,
    /// 選んでいるタブを閉じた
    ClosedTab,
    /// この番号（1 始まり）のタブを選んだ
    SelectedTab(u128),
    /// 本文がこうなり、このモードにいる
    Text(&'static str, ModeKind),
    /// このモードになった（本文はそのまま）
    Mode(ModeKind),
    /// カーソルがこの行（0 始まり）へ動いた（本文とモードはそのまま。Vim の画面送り）
    Line(usize),
    /// 検索バーを開いた（モードはそのまま）
    FindBar,
}

/// 表の 1 行
struct Row {
    start: Start,
    keys: Keys,
    macos: Outcome,
    linux: Outcome,
}

/// この OS で起きること
fn expected(row: &Row) -> &Outcome {
    if cfg!(target_os = "macos") {
        &row.macos
    } else {
        &row.linux
    }
}

/// 今の様子（比べるもの）
#[derive(Debug, Clone, PartialEq, Eq)]
struct Observed {
    tabs: Vec<u128>,
    selected: u128,
    text: Option<String>,
    mode: Option<ModeKind>,
    line: Option<usize>,
    find: Option<BarState>,
    /// コマンドパレット（`Ctrl-P` のファイル・コマンドの一覧など）が開いている。どの行のキーも開かない
    palette: bool,
    /// ファイルを選ぶダイアログ（Linux の Ctrl-O の「ファイルを開く」など）か、確かめるダイアログを出している。
    /// どの行のキーも出さない
    dialog: bool,
}

fn selected_view(
    workspace: &Entity<Workspace>,
    cx: &mut VisualTestContext,
) -> Option<Entity<DocumentView>> {
    workspace.read_with(cx, |workspace, _| workspace.selected_document().cloned())
}

fn observe(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Observed {
    let view = selected_view(workspace, cx);
    let (mode, line, find) = view.map_or((None, None, None), |view| {
        view.read_with(cx, |view, cx| {
            let state = view.editor().read(cx);
            let cursor = state.cursor();
            let line = state.text().to_string()[..cursor].matches('\n').count();
            (
                Some(view.vim_mode()),
                Some(line),
                Some(view.find_bar_state()),
            )
        })
    });
    Observed {
        tabs: tab_ids(workspace, cx),
        selected: selected(workspace, cx),
        text: selected_document_text(workspace, cx),
        mode,
        line,
        find,
        palette: palette_open(workspace, cx),
        dialog: cx.did_prompt_for_paths() || cx.has_pending_prompt(),
    }
}

/// 押す前の様子に、表の「起きること」を当てた様子
fn predicted(before: &Observed, outcome: &Outcome) -> Observed {
    let mut after = before.clone();
    match outcome {
        Outcome::Nothing => {}
        Outcome::ClosedTab => {
            // 真ん中を閉じたら右のタブを選ぶ（中身は読み直さずに比べない）
            after.tabs.retain(|id| *id != before.selected);
            after.selected = 3;
            after.text = Some("three\n".to_string());
            after.mode = Some(ModeKind::Normal);
            after.line = Some(0);
        }
        Outcome::SelectedTab(id) => {
            after.selected = *id;
            after.text = Some(if *id == 1 { "one\n" } else { "three\n" }.to_string());
            after.mode = Some(ModeKind::Normal);
            after.line = Some(0);
        }
        Outcome::Text(text, mode) => {
            after.text = Some((*text).to_string());
            after.mode = Some(*mode);
            after.line = None;
        }
        Outcome::Mode(mode) => after.mode = Some(*mode),
        Outcome::Line(line) => after.line = Some(*line),
        Outcome::FindBar => after.find = Some(BarState::Open),
    }
    after
}

fn check(cx: &mut TestAppContext, row: &Row) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/one.txt", "one\n")
            .with_file("/w/middle.txt", MIDDLE)
            .with_file("/w/three.txt", "three\n"),
    );
    let config = AppConfig {
        keymap: if matches!(row.start, Start::NoVim) {
            KeyStyle::Plain
        } else {
            KeyStyle::Vim
        },
        ..AppConfig::default()
    };
    let tabs = vec![
        file(1, "/w/one.txt"),
        file(2, "/w/middle.txt"),
        file(3, "/w/three.txt"),
    ];
    let (workspace, cx) = open_with(cx, &host, Some(session(tabs, 2)), config);
    match row.start {
        Start::Normal | Start::NoVim => {}
        Start::Insert => keys_in(cx, "A"),
        Start::Visual => keys_in(cx, "v"),
    }
    let before = observe(&workspace, cx);
    match row.keys {
        Keys::Plain(keys) => keys_in(cx, keys),
        Keys::Primary(key) => press(cx, &primary(key)),
    }
    let mut after = observe(&workspace, cx);
    let mut want = predicted(&before, expected(row));
    // 本文が変わる行は、カーソルの行を比べない
    if want.line.is_none() {
        after.line = None;
    }
    if matches!(expected(row), Outcome::ClosedTab | Outcome::SelectedTab(_)) {
        want.find = after.find;
    }
    assert_eq!(
        after,
        want,
        "{:?} {:?}: expected {:?}",
        row.start,
        row.keys,
        expected(row)
    );
}

/// 表の行ごとにテストを作る（名前, 始めのモード, キー, macOS, Linux）
macro_rules! key_table {
    ($($name:ident: $start:ident, $keys:expr, $macos:expr, $linux:expr;)*) => {
        $(
            #[gpui_kit::test]
            fn $name(cx: &mut TestAppContext) {
                check(
                    cx,
                    &Row {
                        start: Start::$start,
                        keys: $keys,
                        macos: $macos,
                        linux: $linux,
                    },
                );
            }
        )*
    };
}

use Keys::{Plain, Primary};
use ModeKind::{Insert, Normal};
use Outcome::{ClosedTab, FindBar, Line, Mode, Nothing, SelectedTab, Text};

key_table! {
    // ---- タブ: Vim は `gt` `gT` `{N}gt`。閉じるは Cmd-W（Linux は Ctrl-W）。Insert の Ctrl-W は単語を消す ----
    normal_gt_selects_the_next_tab: Normal, Plain("gt"), SelectedTab(3), SelectedTab(3);
    normal_capital_gt_selects_the_previous_tab: Normal, Plain("gT"), SelectedTab(1), SelectedTab(1);
    normal_count_gt_selects_that_tab: Normal, Plain("1gt"), SelectedTab(1), SelectedTab(1);
    normal_count_capital_gt_goes_back_that_many_tabs: Normal, Plain("2gT"), SelectedTab(3), SelectedTab(3);
    // `]b` `[b` は回数分だけ隣へ（端で反対へ回る）、`]B` `[B` は最後 / 最初のタブ（回数があればその番号）
    normal_bracket_b_selects_the_next_tab: Normal, Plain("]b"), SelectedTab(3), SelectedTab(3);
    normal_bracket_b_backward_selects_the_previous_tab: Normal, Plain("[b"), SelectedTab(1), SelectedTab(1);
    normal_count_bracket_b_goes_that_many_tabs_on: Normal, Plain("2]b"), SelectedTab(1), SelectedTab(1);
    normal_bracket_capital_b_selects_the_last_tab: Normal, Plain("]B"), SelectedTab(3), SelectedTab(3);
    normal_bracket_capital_b_backward_selects_the_first_tab: Normal, Plain("[B"), SelectedTab(1), SelectedTab(1);
    normal_count_bracket_capital_b_selects_that_tab: Normal, Plain("3[B"), SelectedTab(3), SelectedTab(3);
    // `Ctrl-6`（`Ctrl-^`）は前にいたタブ（`gT` で 1 へ移ってから真ん中へ戻る）。Linux でも 6 番目のタブを選ぶ
    // ショートカットより先に Vim が受ける
    normal_ctrl_6_goes_back_to_the_tab_you_came_from: Normal, Plain("gT<c-6>"), Nothing, Nothing;
    normal_ctrl_6_without_a_tab_to_go_back_to_does_nothing: Normal, Plain("<c-6>"), Nothing, Nothing;
    normal_primary_w_closes_the_tab: Normal, Primary("w"), ClosedTab, ClosedTab;
    normal_ctrl_w_closes_the_tab_only_on_linux: Normal, Plain("<c-w>"), Nothing, ClosedTab;
    visual_ctrl_w_closes_the_tab_only_on_linux: Visual, Plain("<c-w>"), Nothing, ClosedTab;
    insert_primary_w_closes_the_tab_only_on_macos: Insert, Primary("w"), ClosedTab, Text("abc \nghi\n", Insert);
    no_vim_primary_w_closes_the_tab: NoVim, Primary("w"), ClosedTab, ClosedTab;
    // Visual の `gt` `gT` `{N}gt` も、選択をやめてからタブを移る（Neovim と同じ。離れたタブの様子は
    // `visual_gt_ends_the_selection_and_gv_selects_it_again`）
    visual_gt_selects_the_next_tab: Visual, Plain("jgt"), SelectedTab(3), SelectedTab(3);
    visual_capital_gt_selects_the_previous_tab: Visual, Plain("jgT"), SelectedTab(1), SelectedTab(1);
    visual_count_gt_selects_that_tab: Visual, Plain("j1gt"), SelectedTab(1), SelectedTab(1);

    // ---- Insert の Ctrl-W（単語）・Ctrl-U（行頭まで）・Ctrl-R（レジスタ）・Ctrl-T Ctrl-D（字下げ）は、どちらの OS でも Vim ----
    insert_ctrl_t_indents_the_line: Insert, Plain("<c-t>"), Text("    abc def\nghi\n", Insert), Text("    abc def\nghi\n", Insert);
    insert_ctrl_d_outdents_the_line: Normal, Plain(">>A<c-d>"), Text("abc def\nghi\n", Insert), Text("abc def\nghi\n", Insert);
    insert_ctrl_w_deletes_the_word_before_the_cursor: Insert, Plain("<c-w>"), Text("abc \nghi\n", Insert), Text("abc \nghi\n", Insert);
    insert_ctrl_u_deletes_to_the_start_of_the_line: Insert, Plain("<c-u>"), Text("\nghi\n", Insert), Text("\nghi\n", Insert);
    insert_ctrl_r_inserts_a_register: Normal, Plain("yiwA<c-r>\""), Text("abc defabc\nghi\n", Insert), Text("abc defabc\nghi\n", Insert);
    // Insert の Ctrl-O は Normal のコマンドを 1 つ打って戻る（Linux でもファイルを開かない）
    insert_ctrl_o_runs_one_normal_command: Insert, Plain("<c-o>0x"), Text("xabc def\nghi\n", Insert), Text("xabc def\nghi\n", Insert);
    insert_escape_leaves_insert: Insert, Plain("<esc>"), Mode(Normal), Mode(Normal);
    insert_ctrl_bracket_leaves_insert: Insert, Plain("<c-[>"), Mode(Normal), Mode(Normal);
    insert_ctrl_c_leaves_insert: Insert, Plain("<c-c>"), Mode(Normal), Mode(Normal);

    // ---- ジャンプリスト: Normal の `Ctrl-O` で戻り `Ctrl-I` で進む（Linux でもファイルを開かない）。今のタブの中だけで、
    // タブは移らない。Tab は `Ctrl-I` と別のキーで何もしない。Visual の `Ctrl-O` は何もしない ----
    normal_ctrl_o_goes_back_in_the_jump_list: Normal, Plain("G<c-o>"), Nothing, Nothing;
    normal_ctrl_i_goes_forward_again: Normal, Plain("G<c-o><c-i>"), Line(1), Line(1);
    normal_ctrl_o_stays_in_the_tab: Normal, Plain("Ggt<c-o>"), SelectedTab(3), SelectedTab(3);
    normal_ctrl_o_does_not_go_back_to_another_tab: Normal, Plain("gTGgt<c-o>"), Nothing, Nothing;
    normal_tab_is_not_ctrl_i: Normal, Plain("G<c-o><tab>"), Nothing, Nothing;
    visual_ctrl_o_does_nothing: Normal, Plain("Gggv<c-o>"), Mode(ModeKind::Visual), Mode(ModeKind::Visual);
    normal_d_ctrl_o_drops_the_operator: Normal, Plain("Gggd<c-o>"), Nothing, Nothing;

    // ---- 検索: Vim は `/`（`g/` は何もしない）。検索バーの Cmd-F は macOS だけ（Linux の Ctrl-F は Vim の 1 画面下へ） ----
    normal_g_slash_does_nothing: Normal, Plain("g/"), Nothing, Nothing;
    normal_primary_f_opens_the_find_bar_only_on_macos: Normal, Primary("f"), FindBar, Line(1);
    normal_ctrl_f_scrolls_a_page: Normal, Plain("<c-f>"), Line(1), Line(1);
    no_vim_primary_f_opens_the_find_bar: NoVim, Primary("f"), FindBar, FindBar;
    visual_g_slash_does_nothing: Visual, Plain("g/"), Nothing, Nothing;

    // ---- 編集・元に戻す: Vim は `u` `Ctrl-R`、OS は Cmd-Z / Cmd-Shift-Z（Linux は Ctrl） ----
    normal_x_deletes_a_character: Normal, Plain("x"), Text("bc def\nghi\n", Normal), Text("bc def\nghi\n", Normal);
    normal_u_undoes: Normal, Plain("xu"), Nothing, Nothing;
    normal_ctrl_r_redoes: Normal, Plain("xu<c-r>"), Text("bc def\nghi\n", Normal), Text("bc def\nghi\n", Normal);
    normal_bracket_space_adds_a_blank_line_below: Normal, Plain("] "), Text("abc def\n\nghi\n", Normal), Text("abc def\n\nghi\n", Normal);

    // ---- 数を足す `Ctrl-A` は、Normal・Visual ではどちらの OS でも Vim（Linux の「すべて選択」は右クリックのメニューから） ----
    normal_ctrl_a_adds_to_a_number: Normal, Plain("I1<esc><c-a>"), Text("2abc def\nghi\n", Normal), Text("2abc def\nghi\n", Normal);
    visual_ctrl_a_adds_to_the_selected_number: Normal, Plain("I1<esc>v<c-a>"), Text("2abc def\nghi\n", Normal), Text("2abc def\nghi\n", Normal);

    // ---- レジスタ: `"` の前置き ----
    normal_named_register_yanks_and_puts: Normal, Plain("\"ayyj\"ap"), Text("abc def\nghi\nabc def\n", Normal), Text("abc def\nghi\nabc def\n", Normal);
    normal_black_hole_register_keeps_the_unnamed_register: Normal, Plain("yyj\"_ddP"), Text("abc def\nabc def\n", Normal), Text("abc def\nabc def\n", Normal);

    // ---- オペレータのあとの `v` `V` `Ctrl-V`（範囲の形を決める）は、どちらの OS でも Vim ----
    normal_d_v_j_deletes_by_characters: Normal, Plain("ldvj"), Text("ahi\n", Normal), Text("ahi\n", Normal);
    normal_d_ctrl_v_j_deletes_a_block: Normal, Plain("d<c-v>j"), Text("bc def\nhi\n", Normal), Text("bc def\nhi\n", Normal);

    // ---- 回数付きのテキストオブジェクト（`d2aw` `2di(` `d2ip`）は、どちらの OS でも Vim ----
    normal_d_2aw_deletes_two_words: Normal, Plain("d2aw"), Text("\nghi\n", Normal), Text("\nghi\n", Normal);

    // ---- Visual の `$` は改行の位置まで（`v$d` で次の行とつながる） ----
    visual_dollar_then_d_joins_the_next_line: Visual, Plain("$d"), Text("ghi\n", Normal), Text("ghi\n", Normal);
}

/// Visual の `gt` は、選択をやめてから次のタブへ移る。離れたタブは Normal モードで、カーソルは動かしていた側の端。
/// `gT` で戻って `gv` を打つと、同じ範囲を選び直す（Neovim と同じ）
#[gpui_kit::test]
fn visual_gt_ends_the_selection_and_gv_selects_it_again(cx: &mut TestAppContext) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/one.txt", "one\n")
            .with_file("/w/middle.txt", MIDDLE)
            .with_file("/w/three.txt", "three\n"),
    );
    let config = AppConfig {
        keymap: KeyStyle::Vim,
        ..AppConfig::default()
    };
    let tabs = vec![
        file(1, "/w/one.txt"),
        file(2, "/w/middle.txt"),
        file(3, "/w/three.txt"),
    ];
    let (workspace, cx) = open_with(cx, &host, Some(session(tabs, 2)), config);
    let middle = selected_view(&workspace, cx).expect("the middle tab is selected");
    let mode_and_selection = |cx: &mut VisualTestContext| {
        middle.read_with(cx, |view, cx| {
            (view.vim_mode(), view.editor().read(cx).selected_range())
        })
    };
    // 1 行目の `b` から 2 行目の `h` まで選ぶ（`abc def\nghi\n`）
    keys_in(cx, "lvj");
    assert_eq!(mode_and_selection(cx), (ModeKind::Visual, 1..10));
    keys_in(cx, "gt");
    assert_eq!(selected(&workspace, cx), 3);
    assert_eq!(mode_and_selection(cx), (ModeKind::Normal, 9..9));
    keys_in(cx, "gT");
    assert_eq!(selected(&workspace, cx), 2);
    assert_eq!(mode_and_selection(cx), (ModeKind::Normal, 9..9));
    keys_in(cx, "gv");
    assert_eq!(mode_and_selection(cx), (ModeKind::Visual, 1..10));
}

/// Cmd-Z（Linux は Ctrl-Z）は、Vim の Normal モードでもエディタの元に戻す
#[gpui_kit::test]
fn primary_z_undoes_in_normal_mode(cx: &mut TestAppContext) {
    let host = Arc::new(MemoryHost::default().with_file("/w/middle.txt", MIDDLE));
    let config = AppConfig {
        keymap: KeyStyle::Vim,
        ..AppConfig::default()
    };
    let (workspace, cx) = open_with(
        cx,
        &host,
        Some(session(vec![file(2, "/w/middle.txt")], 2)),
        config,
    );
    keys_in(cx, "x");
    press(cx, &primary("z"));
    assert_eq!(
        selected_document_text(&workspace, cx).as_deref(),
        Some(MIDDLE)
    );
}

// ---- 表表示（CSV）のタブでも、`gt` `gT` `{N}gt` `]b` `[B` `Ctrl-6` でタブを移る（表のキーはテキストの Vim と別の機能が受ける） ----

/// 表で開く CSV の中身
const TABLE: &str = "a,b,c\nd,e,f\ng,h,i\n";

/// テキストのタブ `a` `b` `c` `d`（`c` を選んでいる）のあとに CSV を表で開き、表のカーソルを 2 行目の 2 列目に動かす。
/// タブの並びは `a` `b` `c` 表 `d`（表は 4 番目。次・前・2 番目がどれも違うタブになる）。表の画面を返す
fn open_table_among_tabs(
    cx: &mut TestAppContext,
) -> (
    Entity<Workspace>,
    Entity<DocumentView>,
    &mut VisualTestContext,
) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", "a\n")
            .with_file("/w/b.txt", "b\n")
            .with_file("/w/c.txt", "c\n")
            .with_file("/w/d.txt", "d\n")
            .with_file("/w/t.csv", TABLE),
    );
    let tabs = vec![
        file(1, "/w/a.txt"),
        file(2, "/w/b.txt"),
        file(3, "/w/c.txt"),
        file(4, "/w/d.txt"),
    ];
    let config = AppConfig {
        keymap: KeyStyle::Vim,
        ..AppConfig::default()
    };
    let (workspace, cx) = open_with(cx, &host, Some(session(tabs, 3)), config);
    open_path(&workspace, cx, "/w/t.csv");
    let table = selected_view(&workspace, cx).expect("the table tab is selected");
    assert_eq!(tab_ids(&workspace, cx), [1, 2, 3, 5, 4]);
    // キーが表に届いている（表のカーソルが動く）
    keys_in(cx, "jl");
    assert_eq!(table_cursor(&table, cx), "table=1:1");
    (workspace, table, cx)
}

/// 表のカーソル（`summary` の `table=行:列`。表表示でなければ `table=-`）
fn table_cursor(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> String {
    let summary = view.read_with(cx, DocumentView::summary);
    summary
        .split_whitespace()
        .find(|word| word.starts_with("table="))
        .unwrap_or_default()
        .to_string()
}

/// 表にフォーカスがあるときに `keys` を打つと `path` のタブに移り、表はそのまま残る
fn table_keys_select(cx: &mut TestAppContext, keys: &str, path: &str) {
    let (workspace, table, cx) = open_table_among_tabs(cx);
    keys_in(cx, keys);
    assert_eq!(
        selected_path(&workspace, cx),
        Some(PathBuf::from(path)),
        "{keys}"
    );
    assert_eq!(tab_ids(&workspace, cx), [1, 2, 3, 5, 4], "{keys}");
    assert_eq!(table_cursor(&table, cx), "table=1:1", "{keys}");
    assert_eq!(
        table.read_with(cx, |view, cx| view.text(cx).to_string()),
        TABLE
    );
}

#[gpui_kit::test]
fn table_gt_selects_the_next_tab(cx: &mut TestAppContext) {
    table_keys_select(cx, "gt", "/w/d.txt");
}

#[gpui_kit::test]
fn table_capital_gt_selects_the_previous_tab(cx: &mut TestAppContext) {
    table_keys_select(cx, "gT", "/w/c.txt");
}

#[gpui_kit::test]
fn table_count_gt_selects_that_tab(cx: &mut TestAppContext) {
    table_keys_select(cx, "2gt", "/w/b.txt");
}

#[gpui_kit::test]
fn table_bracket_b_selects_the_next_tab(cx: &mut TestAppContext) {
    table_keys_select(cx, "]b", "/w/d.txt");
}

#[gpui_kit::test]
fn table_bracket_capital_b_backward_selects_the_first_tab(cx: &mut TestAppContext) {
    table_keys_select(cx, "[B", "/w/a.txt");
}

/// 表を開く前に選んでいた `c` へ戻る
#[gpui_kit::test]
fn table_ctrl_6_goes_back_to_the_tab_you_came_from(cx: &mut TestAppContext) {
    table_keys_select(cx, "<c-6>", "/w/c.txt");
}

/// 表のモード（`summary` の `mode=`）
fn table_mode(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> String {
    let summary = view.read_with(cx, DocumentView::summary);
    summary
        .split_whitespace()
        .find(|word| word.starts_with("mode="))
        .unwrap_or_default()
        .to_string()
}

/// 表で `vj` と選んでから `keys` を打つと、選択をやめて `path` のタブに移る（テキストと同じ）。離れた表は
/// Normal モードで、カーソルは動かした先のセル
fn table_visual_keys_select(cx: &mut TestAppContext, keys: &str, path: &str) {
    let (workspace, table, cx) = open_table_among_tabs(cx);
    keys_in(cx, "vj");
    assert_eq!(table_mode(&table, cx), "mode=Visual", "{keys}");
    keys_in(cx, keys);
    assert_eq!(
        selected_path(&workspace, cx),
        Some(PathBuf::from(path)),
        "{keys}"
    );
    assert_eq!(table_mode(&table, cx), "mode=Normal", "{keys}");
    assert_eq!(table_cursor(&table, cx), "table=2:1", "{keys}");
}

#[gpui_kit::test]
fn table_visual_gt_selects_the_next_tab(cx: &mut TestAppContext) {
    table_visual_keys_select(cx, "gt", "/w/d.txt");
}

#[gpui_kit::test]
fn table_visual_capital_gt_selects_the_previous_tab(cx: &mut TestAppContext) {
    table_visual_keys_select(cx, "gT", "/w/c.txt");
}

#[gpui_kit::test]
fn table_visual_count_gt_selects_that_tab(cx: &mut TestAppContext) {
    table_visual_keys_select(cx, "2gt", "/w/b.txt");
}

/// 表から `:` で打った Ex コマンドも、タブの並びに届く（`:tabstyle`）
#[gpui_kit::test]
fn tabstyle_typed_in_the_table_changes_the_tab_bar(cx: &mut TestAppContext) {
    let (workspace, _table, cx) = open_table_among_tabs(cx);
    keys_in(cx, ":");
    input(cx, "tabstyle minimal");
    press(cx, "enter");
    assert_eq!(
        last_notice(&workspace, cx).as_deref(),
        Some("Tab bar style: minimal")
    );
}

/// 表から `:` のパレットで打った大文字のセルの名前（`:C3`）は、表がそのセルへ動く。小文字の `:b2` は今までどおり
/// Vim のコマンド（2 番目のタブへ）
#[gpui_kit::test]
fn cell_name_typed_in_the_table_goes_to_the_cell_and_lowercase_stays_a_vim_command(
    cx: &mut TestAppContext,
) {
    let (workspace, table, cx) = open_table_among_tabs(cx);
    keys_in(cx, ":");
    input(cx, "C3");
    press(cx, "enter");
    assert!(!palette_open(&workspace, cx));
    assert_eq!(table_cursor(&table, cx), "table=2:2");
    assert_eq!(
        selected_path(&workspace, cx),
        Some(PathBuf::from("/w/t.csv"))
    );
    keys_in(cx, ":");
    input(cx, "b2");
    press(cx, "enter");
    assert_eq!(
        selected_path(&workspace, cx),
        Some(PathBuf::from("/w/b.txt"))
    );
}
