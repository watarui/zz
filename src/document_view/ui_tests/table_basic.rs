//! 表表示（CSV / TSV）の基本: キーで動かす・書く・選ぶ、マウス、コピーと貼り付け、表とテキストの切り替え、
//! 配置、大きな表のスクロール、編集できないとき、設定の切り替え、表の外で起きたこととのつなぎ込み。
//!
//! 表の状態機械そのものの仕様は `zz-core` のテストにある。ここでは画面とのつなぎ込みを確かめる。

use std::cell::RefCell;
use std::rc::Rc;

use gpui_kit::base::input::{Copy, Cut, Paste, SelectAll};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{ClipboardItem, Entity, TestAppContext, VisualTestContext};
use zz_core::cli::Position;
use zz_core::config::AppConfig;
use zz_core::vim::{ModeKind, TabRequest};

use super::super::table::{TABLE_ID, column_label_id, row_number_id, sheet_parses};
use super::super::{DocumentView, DocumentViewEvent};
use super::{
    TABLE, big, cell, cursor, draft, message, mode, open, open_restored, plain_table, selection,
    shows, table, text, text_cursor, text_view,
};
use crate::actions::{DeleteColumns, InsertRowBelow, ToggleTable};
use crate::test_support::{act, capture_log, clipboard, clipboard_key, keys, primary};

// MARK: キーで動かす・書く

#[gpui_kit::test]
fn edits_cell_in_table(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    assert!(view.read_with(cx, |view, _| view.shows_table()));
    keys(cx, "jl");
    assert_eq!(cursor(&view, cx), (1, 1));
    keys(cx, "s");
    assert_eq!(mode(&view, cx), ModeKind::Insert);
    assert_eq!(draft(&view, cx).as_deref(), Some(""));
    keys(cx, "xyz<esc>");
    assert_eq!(text(&view, cx), "a,b,c\nd,xyz,f\ng,h,i\nj,k,l\n");
    assert_eq!(mode(&view, cx), ModeKind::Normal);
    assert_eq!(cursor(&view, cx), (1, 1));
    assert_eq!(draft(&view, cx), None);
}

#[gpui_kit::test]
fn starts_editing_from_current_value(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    keys(cx, "a");
    assert_eq!(draft(&view, cx).as_deref(), Some("a"));
    keys(cx, "x<esc>");
    assert_eq!(text(&view, cx), "ax,b,c\nd,e,f\ng,h,i\nj,k,l\n");
    keys(cx, "iy<esc>");
    assert_eq!(text(&view, cx), "yax,b,c\nd,e,f\ng,h,i\nj,k,l\n");
}

#[gpui_kit::test]
fn enter_and_tab_commit_and_continue_in_next_cell(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", "1,2\n3,4\n", table);
    keys(cx, "sx<enter>");
    assert_eq!(text(&view, cx), "x,2\n3,4\n");
    assert_eq!(cursor(&view, cx), (1, 0));
    assert_eq!(draft(&view, cx).as_deref(), Some("3"), "下のセルを開く");
    // 中身を選んでいるので、打つと置き換わる
    keys(cx, "y<tab>");
    assert_eq!(text(&view, cx), "x,2\ny,4\n");
    assert_eq!(cursor(&view, cx), (1, 1));
    keys(cx, "z<s-tab>");
    assert_eq!(text(&view, cx), "x,2\ny,z\n");
    assert_eq!(cursor(&view, cx), (1, 0));
    keys(cx, "<esc>");
    assert_eq!(mode(&view, cx), ModeKind::Normal);
    assert_eq!(text(&view, cx), "x,2\ny,z\n");
}

#[gpui_kit::test]
fn quotes_values_with_delimiters_or_newlines(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", "a,b\n", table);
    keys(cx, "sp,q<esc>");
    assert_eq!(text(&view, cx), "\"p,q\",b\n");
    keys(cx, "lsl1<s-enter>l2<esc>");
    assert_eq!(text(&view, cx), "\"p,q\",\"l1\nl2\"\n");
}

#[gpui_kit::test]
fn typing_jk_commits_and_exits(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", "a,b\n", table);
    keys(cx, "axjk");
    assert_eq!(mode(&view, cx), ModeKind::Normal);
    assert_eq!(text(&view, cx), "ax,b\n");
}

#[gpui_kit::test]
fn delete_paste_undo_redo_rows(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    keys(cx, "jldd");
    assert_eq!(text(&view, cx), "a,b,c\ng,h,i\nj,k,l\n");
    assert_eq!(cursor(&view, cx), (1, 1));
    keys(cx, "p");
    assert_eq!(text(&view, cx), "a,b,c\ng,h,i\nd,e,f\nj,k,l\n");
    assert_eq!(cursor(&view, cx), (2, 1));
    // 元に戻すのは本文の履歴（表の下に隠してあるエディタのテキストに当てる）
    keys(cx, "gg0u");
    assert_eq!(text(&view, cx), "a,b,c\ng,h,i\nj,k,l\n");
    keys(cx, "u");
    assert_eq!(text(&view, cx), TABLE);
    assert_eq!(cursor(&view, cx).0, 1, "戻した行へ付いていく");
    keys(cx, "<c-r>");
    assert_eq!(text(&view, cx), "a,b,c\ng,h,i\nj,k,l\n");
}

#[gpui_kit::test]
fn select_range_and_clear(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    keys(cx, "vjl");
    assert_eq!(mode(&view, cx), ModeKind::Visual);
    assert_eq!(selection(&view, cx), Some((0, 0, 1, 1)));
    keys(cx, "d");
    assert_eq!(text(&view, cx), ",,c\n,,f\ng,h,i\nj,k,l\n");
    assert_eq!(selection(&view, cx), None);
    keys(cx, "jjVjd");
    assert_eq!(text(&view, cx), ",,c\n,,f\n");
}

#[gpui_kit::test]
fn add_row_and_start_editing(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", "a,b\nc,d\n", table);
    keys(cx, "lo");
    assert_eq!(text(&view, cx), "a,b\n,\nc,d\n");
    assert_eq!(cursor(&view, cx), (1, 0));
    assert_eq!(draft(&view, cx).as_deref(), Some(""));
    keys(cx, "x<tab>y<esc>");
    assert_eq!(text(&view, cx), "a,b\nx,y\nc,d\n");
}

#[gpui_kit::test]
fn select_with_arrows_and_shift(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    keys(cx, "<down><right>");
    assert_eq!(cursor(&view, cx), (1, 1));
    keys(cx, "<s-right><s-down>");
    assert_eq!(selection(&view, cx), Some((1, 1, 2, 2)));
    keys(cx, "<esc>");
    assert_eq!(selection(&view, cx), None);
}

// MARK: Vim を使わないとき

#[gpui_kit::test]
fn without_vim_typing_starts_editing(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, plain_table);
    keys(cx, "<down>x");
    assert_eq!(draft(&view, cx).as_deref(), Some("x"), "中身を置き換える");
    keys(cx, "y<enter>");
    assert_eq!(text(&view, cx), "a,b,c\nxy,e,f\ng,h,i\nj,k,l\n");
    assert_eq!(cursor(&view, cx), (2, 0));
    assert_eq!(draft(&view, cx), None, "続けては書かない");
    // Esc は書いたものを捨てる
    keys(cx, "zzz<esc>");
    assert_eq!(text(&view, cx), "a,b,c\nxy,e,f\ng,h,i\nj,k,l\n");
    // Enter は今の値から書き始める
    keys(cx, "<enter>!<tab>");
    assert_eq!(text(&view, cx), "a,b,c\nxy,e,f\ng!,h,i\nj,k,l\n");
    assert_eq!(cursor(&view, cx), (2, 1));
    keys(cx, "<del>");
    assert_eq!(text(&view, cx), "a,b,c\nxy,e,f\ng!,,i\nj,k,l\n");
}

// MARK: マウス

#[gpui_kit::test]
fn clicking_cell_moves_there(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    cx.update(|window, cx| window.click(cell(2, 1), cx));
    assert_eq!(cursor(&view, cx), (2, 1));
    // 押したあともキーが効く（フォーカスが表にある）
    keys(cx, "x");
    assert_eq!(text(&view, cx), "a,b,c\nd,e,f\ng,,i\nj,k,l\n");
}

#[gpui_kit::test]
fn double_click_starts_editing(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    cx.update(|window, cx| window.double_click(cell(1, 2), cx));
    assert_eq!(cursor(&view, cx), (1, 2));
    assert_eq!(draft(&view, cx).as_deref(), Some("f"));
    keys(cx, "!");
    // ほかのセルを押すと確定する
    cx.update(|window, cx| window.click(cell(0, 0), cx));
    cx.run_until_parked();
    assert_eq!(text(&view, cx), "a,b,c\nd,e,f!\ng,h,i\nj,k,l\n");
    assert_eq!(cursor(&view, cx), (0, 0));
    assert_eq!(draft(&view, cx), None);
    keys(cx, "x");
    assert_eq!(text(&view, cx), ",b,c\nd,e,f!\ng,h,i\nj,k,l\n");
}

#[gpui_kit::test]
fn dragging_selects_range(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    cx.update(|window, cx| window.drag_to(cell(0, 1), cell(2, 2), cx));
    assert_eq!(selection(&view, cx), Some((0, 1, 2, 2)));
    assert_eq!(cursor(&view, cx), (2, 2));
    act(cx, Copy);
    assert_eq!(clipboard(cx).as_deref(), Some("b\tc\ne\tf\nh\ti"));
}

#[gpui_kit::test]
fn clicking_row_number_or_column_label_selects_it(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    cx.update(|window, cx| window.click(row_number_id(1), cx));
    assert_eq!(mode(&view, cx), ModeKind::VisualLine);
    assert_eq!(selection(&view, cx), Some((1, 0, 1, 2)));
    cx.update(|window, cx| window.drag_to(row_number_id(1), row_number_id(3), cx));
    assert_eq!(selection(&view, cx), Some((1, 0, 3, 2)));
    cx.update(|window, cx| window.click(column_label_id(2), cx));
    assert_eq!(selection(&view, cx), Some((0, 2, 3, 2)));
    act(cx, DeleteColumns);
    assert_eq!(text(&view, cx), "a,b\nd,e\ng,h\nj,k\n");
}

// MARK: クリップボード・メニュー

#[gpui_kit::test]
fn copy_cut_and_paste(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    keys(cx, "vl");
    act(cx, Cut);
    assert_eq!(clipboard(cx).as_deref(), Some("a\tb"));
    assert_eq!(text(&view, cx), ",,c\nd,e,f\ng,h,i\nj,k,l\n");
    keys(cx, "jj");
    act(cx, Paste);
    assert_eq!(text(&view, cx), ",,c\nd,e,f\na,b,i\nj,k,l\n");
    // ほかのアプリでコピーした、タブ区切りの複数行
    cx.write_to_clipboard(ClipboardItem::new_string("1\t2\n3\t4\n".to_string()));
    keys(cx, "ggl");
    act(cx, Paste);
    assert_eq!(text(&view, cx), ",1,2\nd,3,4\na,b,i\nj,k,l\n");
    act(cx, SelectAll);
    assert_eq!(selection(&view, cx), Some((0, 0, 3, 2)));
}

/// 数万文字のセルを貼っても、表の Event → Effect の行（`table.handled`。trace）は、Event（貼った文字列）と反応
/// （置き換えの依頼）のそれぞれが上限で切れ、貼った長さに比例して伸びない
#[gpui_kit::test]
fn the_handled_line_of_a_long_paste_is_cut_at_the_limit(cx: &mut TestAppContext) {
    use crate::logger::{CUT, SHAPE_LIMIT};

    let (view, cx) = open(cx, "a.csv", TABLE, table);
    let long = "0123456789".repeat(5000);
    cx.write_to_clipboard(ClipboardItem::new_string(long.clone()));
    let lines = capture_log(|| act(cx, Paste));
    assert_eq!(
        text(&view, cx),
        format!("{long},b,c\nd,e,f\ng,h,i\nj,k,l\n")
    );
    let pasted: Vec<&str> = lines
        .iter()
        .filter(|line| line.text.starts_with("table.handled Paste("))
        .map(|line| line.text.as_str())
        .collect();
    assert_eq!(pasted.len(), 1, "{lines:#?}");
    let (event, reaction) = pasted[0]
        .strip_prefix("table.handled ")
        .and_then(|shown| shown.split_once(" -> "))
        .expect("Event と反応の形");
    assert!(event.ends_with(CUT), "Event が切れていない: {event}");
    assert!(
        event.len() - CUT.len() <= SHAPE_LIMIT,
        "{} バイト",
        event.len()
    );
    assert!(reaction.ends_with(CUT), "反応が切れていない: {reaction}");
    // 反応の前のモードとカーソルの分だけ足したもの
    assert!(
        reaction.len() <= SHAPE_LIMIT + CUT.len() + 64,
        "{} バイト",
        reaction.len()
    );
}

#[gpui_kit::test]
fn add_row_from_menu(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", "a,b\nc,d\n", table);
    act(cx, InsertRowBelow);
    assert_eq!(text(&view, cx), "a,b\n,\nc,d\n");
    assert_eq!(cursor(&view, cx), (1, 0));
}

// MARK: 表とテキストの切り替え・検索・コマンドライン

#[gpui_kit::test]
fn toggle_between_table_and_text(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, text_view);
    assert!(!view.read_with(cx, |view, _| view.shows_table()));
    // テキストで 2 行目の 2 列目へ動いてから、表にする
    keys(cx, "jll");
    act(cx, ToggleTable);
    assert!(view.read_with(cx, |view, _| view.shows_table()));
    assert_eq!(cursor(&view, cx), (1, 1), "テキストのカーソルがあったセル");
    keys(cx, "jsxyz<esc>");
    assert_eq!(text(&view, cx), "a,b,c\nd,e,f\ng,xyz,i\nj,k,l\n");
    // テキストに戻すと、表のカーソルがあったセルの先頭から続けられる
    act(cx, ToggleTable);
    assert!(!view.read_with(cx, |view, _| view.shows_table()));
    keys(cx, "x");
    assert_eq!(text(&view, cx), "a,b,c\nd,e,f\ng,yz,i\nj,k,l\n");
}

#[gpui_kit::test]
fn toggling_keeps_position_within_cell(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", "abc,defg\nhij,klmn\n", text_view);
    // 2 行目の 2 列目の 3 文字目（m）
    keys(cx, "jfm");
    act(cx, ToggleTable);
    assert_eq!(cursor(&view, cx), (1, 1));
    act(cx, ToggleTable);
    keys(cx, "x");
    assert_eq!(text(&view, cx), "abc,defg\nhij,kln\n");
}

/// 表を出して、何も変えずにしまうだけなら、索引は出したときの 1 回しか作らない（しまうときは、その索引で
/// テキストのカーソルの位置を決める）
#[gpui_kit::test]
fn closing_an_unchanged_table_does_not_index_again(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, text_view);
    let before = sheet_parses();
    keys(cx, "jll");
    act(cx, ToggleTable);
    keys(cx, "j");
    act(cx, ToggleTable);
    assert!(!view.read_with(cx, |view, _| view.shows_table()));
    assert_eq!(sheet_parses() - before, 1);
    // 表で動いた先のセルの頭から続ける
    keys(cx, "x");
    assert_eq!(text(&view, cx), "a,b,c\nd,e,f\ng,,i\nj,k,l\n");
}

/// 書きかけのセルがあるまましまうと、確定したテキストでカーソルの位置を決める（出したときの索引は使わない）
#[gpui_kit::test]
fn closing_while_writing_a_cell_places_the_cursor_in_the_written_text(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", "abc,defg\nhij,klmn\n", text_view);
    // 2 行目の 2 列目の 3 文字目（m）から表にして、そのセルを短く書きかけたまま戻す
    keys(cx, "jfm");
    act(cx, ToggleTable);
    keys(cx, "sx");
    act(cx, ToggleTable);
    assert_eq!(text(&view, cx), "abc,defg\nhij,x\n");
    // セルが短くなったので、セルの終わりにいる
    keys(cx, "x");
    assert_eq!(text(&view, cx), "abc,defg\nhij,\n");
}

#[gpui_kit::test]
fn toggling_large_table_keeps_same_row_visible(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "big.csv", &big(400, 3), text_view);
    keys(cx, "300G");
    act(cx, ToggleTable);
    assert_eq!(cursor(&view, cx), (299, 0));
    assert!(shows(cx, 299, 0), "表でもその行が見える");
    keys(cx, "j");
    act(cx, ToggleTable);
    keys(cx, "x");
    assert!(
        text(&view, cx).contains("\n300-c0,"),
        "表で動いた行から続ける"
    );
}

#[gpui_kit::test]
fn only_csv_and_tsv_can_be_tables(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", TABLE, table);
    assert!(!view.read_with(cx, |view, _| view.shows_table()));
    act(cx, ToggleTable);
    assert!(!view.read_with(cx, |view, _| view.shows_table()));
}

#[gpui_kit::test]
fn tsv_is_also_shown_as_table(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.tsv", "a\tb,c\nd\te\n", table);
    keys(cx, "lsx\ty<esc>");
    assert_eq!(text(&view, cx), "a\t\"x\ty\"\nd\te\n");
}

#[gpui_kit::test]
fn search_moves_to_matching_cell(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    keys(cx, "/h");
    assert_eq!(cursor(&view, cx), (2, 1), "打つたびに探す");
    keys(cx, "<esc>");
    // 検索バーを閉じたら、表にフォーカスが戻ってキーが効く
    keys(cx, "x");
    assert_eq!(text(&view, cx), "a,b,c\nd,e,f\ng,,i\nj,k,l\n");
}

#[gpui_kit::test]
fn command_line_moves_to_row(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    keys(cx, ":");
    assert_eq!(mode(&view, cx), ModeKind::CommandLine);
    keys(cx, "3<enter>");
    assert_eq!(mode(&view, cx), ModeKind::Normal);
    assert_eq!(cursor(&view, cx), (2, 0));
    // 置換もテキストの Vim のものが使える
    keys(cx, ":%s/g/z/<enter>");
    assert_eq!(text(&view, cx), "a,b,c\nd,e,f\nz,h,i\nj,k,l\n");
    keys(cx, "x");
    assert_eq!(text(&view, cx), "a,b,c\nd,e,f\n,h,i\nj,k,l\n");
}

/// `gt` `gT`（回数つきも）は、テキストの Vim と同じくタブの並びに頼む（タブを切り替えるのは画面の外の
/// タブの並び。同じ頼みでテキストの `gt` が切り替わることは、ウインドウのテストが確かめている）。表はそのまま
#[gpui_kit::test]
fn gt_and_capital_gt_ask_for_the_next_and_previous_tab(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    let asked = Rc::new(RefCell::new(Vec::new()));
    let recorded = asked.clone();
    cx.update(|_, cx| {
        cx.subscribe(&view, move |_, event: &DocumentViewEvent, _| {
            if let DocumentViewEvent::Tabs(request) = event {
                recorded.borrow_mut().push(request.clone());
            }
        })
        .detach();
    });
    keys(cx, "jl");
    keys(cx, "gt");
    assert_eq!(asked.take(), [TabRequest::Next]);
    keys(cx, "gT");
    assert_eq!(asked.take(), [TabRequest::Previous]);
    keys(cx, "3gt");
    assert_eq!(asked.take(), [TabRequest::Go(2)]);
    keys(cx, "2gT");
    assert_eq!(asked.take(), [TabRequest::Previous, TabRequest::Previous]);
    assert_eq!(cursor(&view, cx), (1, 1));
    assert_eq!(text(&view, cx), TABLE);
    assert_eq!(mode(&view, cx), ModeKind::Normal);
}

/// 表ではマクロを記録できない: `qa` は知らせるだけで、`a` でセルを書き始めない（`qa:C3<CR>q` で A1 を書き換えない）
#[gpui_kit::test]
fn q_says_macros_cannot_be_recorded_and_does_not_edit_the_cell(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    keys(cx, "qa");
    assert_eq!(draft(&view, cx), None);
    assert_eq!(mode(&view, cx), ModeKind::Normal);
    assert_eq!(
        message(&view, cx),
        ("Macros cannot be recorded in the table".to_string(), true)
    );
    keys(cx, ":C3<enter>q");
    assert_eq!(text(&view, cx), TABLE);
    assert_eq!(cursor(&view, cx), (2, 2));
    assert_eq!(mode(&view, cx), ModeKind::Normal);
}

/// 表ではマクロを再生できない: `@a` は知らせるだけで、`a` でセルを書き始めない（続けて打った `x` はセルに入らず、
/// 表のキーとして効く（セルを消す））
#[gpui_kit::test]
fn at_says_macros_cannot_be_played_and_does_not_edit_the_cell(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    keys(cx, "@a");
    assert_eq!(draft(&view, cx), None);
    assert_eq!(mode(&view, cx), ModeKind::Normal);
    assert_eq!(
        message(&view, cx),
        ("Macros cannot be played in the table".to_string(), true)
    );
    keys(cx, "x");
    assert_eq!(draft(&view, cx), None);
    assert_eq!(text(&view, cx).lines().next(), Some(",b,c"));
}

/// 次の 1 文字を待つキー（ここでは `r`）のあとの文字は捨てる: `ra` の `a` でセルを書き始めず、続けて打った `x` は
/// 表のキーとして効く（セルを消す）
#[gpui_kit::test]
fn r_drops_the_next_key_and_does_not_edit_the_cell(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    keys(cx, "ra");
    assert_eq!(draft(&view, cx), None);
    assert_eq!(mode(&view, cx), ModeKind::Normal);
    assert_eq!(text(&view, cx), TABLE);
    assert_eq!(cursor(&view, cx), (0, 0));
    keys(cx, "x");
    assert_eq!(draft(&view, cx), None);
    assert_eq!(text(&view, cx).lines().next(), Some(",b,c"));
}

// MARK: 配置

#[gpui_kit::test]
fn cells_are_laid_out_in_rows_and_columns(cx: &mut TestAppContext) {
    let (_view, cx) = open(cx, "a.csv", TABLE, table);
    cx.update(|window, cx| {
        window.render_frame(cx);
        let first = window.find(cell(0, 0));
        let right = window.find(cell(0, 1));
        let below = window.find(cell(1, 0));
        let number = window.find(row_number_id(0));
        let header = window.find(column_label_id(0));
        assert!(first.visible() && right.visible() && below.visible());
        let (first, right, below) = (first.bounds(), right.bounds(), below.bounds());
        assert!(first.size.width > gpui_kit::px(20.), "{first:?}");
        assert!(first.size.height > gpui_kit::px(16.), "{first:?}");
        assert_eq!(right.origin.y, first.origin.y);
        assert!(right.origin.x >= first.origin.x + first.size.width);
        assert_eq!(below.origin.x, first.origin.x);
        assert!(below.origin.y >= first.origin.y + first.size.height);
        // 行番号はセルの左、列の名前はセルの上
        assert!(number.bounds().origin.x < first.origin.x);
        assert_eq!(number.bounds().origin.y, first.origin.y);
        assert!(header.bounds().origin.y < first.origin.y);
        assert_eq!(header.bounds().origin.x, first.origin.x);
    });
}

// MARK: テキスト表示（表にしないとき）は今までどおり

#[gpui_kit::test]
fn text_view_is_editable_with_vim(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", "a,b\n", text_view);
    keys(cx, "ix<esc>");
    assert_eq!(text(&view, cx), "xa,b\n");
    assert_eq!(mode(&view, cx), ModeKind::Normal);
}

// MARK: 大きな表・スクロール

#[gpui_kit::test]
fn scrolls_to_keep_cursor_visible(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "big.csv", &big(400, 60), table);
    assert!(shows(cx, 0, 0));
    assert!(!shows(cx, 399, 0), "見えている行だけを描く");
    keys(cx, "G");
    assert_eq!(cursor(&view, cx), (399, 0));
    assert!(shows(cx, 399, 0), "最後の行まで下へ");
    keys(cx, "$");
    assert_eq!(cursor(&view, cx), (399, 59));
    assert!(shows(cx, 399, 59), "最後の列まで右へ");
    keys(cx, "gg0");
    assert!(shows(cx, 0, 0), "先頭へ戻る");
    // 1 行ずつ下へ動いても、カーソルのセルは見えたまま
    keys(cx, "20j");
    keys(cx, &"j".repeat(30));
    assert_eq!(cursor(&view, cx), (50, 0));
    assert!(shows(cx, 50, 0));
    // ページ単位でも
    keys(cx, "<c-f><c-f><c-d>");
    let (row, _) = cursor(&view, cx);
    assert!(row > 50);
    assert!(shows(cx, row, 0));
}

#[gpui_kit::test]
fn large_table_is_editable(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "big.csv", &big(400, 60), table);
    keys(cx, "G$sx<esc>");
    let text = text(&view, cx);
    assert!(
        text.ends_with("r399-c58,x\n"),
        "{:?}",
        &text[text.len() - 30..]
    );
    assert_eq!(text.lines().count(), 400);
}

// MARK: 編集できないとき・設定の切り替え

#[gpui_kit::test]
fn read_only_does_not_edit(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    act(cx, crate::actions::ToggleReadOnly);
    keys(cx, "sddx");
    assert_eq!(text(&view, cx), TABLE);
    assert_eq!(draft(&view, cx), None);
    // 動く・選ぶ・コピーはできる
    keys(cx, "jvl");
    act(cx, Copy);
    assert_eq!(clipboard(cx).as_deref(), Some("d\te"));
}

#[gpui_kit::test]
fn follows_vim_on_and_off(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    keys(cx, "j");
    assert_eq!(cursor(&view, cx), (1, 0));
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            let mut config = AppConfig::default();
            plain_table(&mut config);
            view.set_config(config, window, cx);
        });
    });
    // Vim を使わないときは、j は文字
    keys(cx, "j<enter>");
    assert_eq!(text(&view, cx), "a,b,c\nj,e,f\ng,h,i\nj,k,l\n");
}

#[gpui_kit::test]
fn disabling_table_in_config_returns_to_text(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    assert!(view.read_with(cx, |view, _| view.shows_table()));
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            let mut config = AppConfig::default();
            text_view(&mut config);
            view.set_config(config, window, cx);
        });
    });
    assert!(!view.read_with(cx, |view, _| view.shows_table()));
    keys(cx, "x");
    assert_eq!(text(&view, cx), ",b,c\nd,e,f\ng,h,i\nj,k,l\n");
}

// MARK: ショートカット・右クリック

#[gpui_kit::test]
fn copy_and_undo_shortcuts_work_in_table(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    keys(cx, "vl");
    cx.update(|window, cx| window.press(&clipboard_key("c"), cx));
    assert_eq!(clipboard(cx).as_deref(), Some("a\tb"));
    keys(cx, "<esc>0jj");
    cx.update(|window, cx| window.press(&clipboard_key("v"), cx));
    cx.run_until_parked();
    assert_eq!(text(&view, cx), "a,b,c\nd,e,f\na,b,i\nj,k,l\n");
    cx.update(|window, cx| window.press(&primary("z"), cx));
    cx.run_until_parked();
    assert_eq!(text(&view, cx), TABLE);
    cx.update(|window, cx| window.press(&primary("shift-z"), cx));
    cx.run_until_parked();
    assert_eq!(text(&view, cx), "a,b,c\nd,e,f\na,b,i\nj,k,l\n");
    cx.update(|window, cx| window.press(&primary("a"), cx));
    assert_eq!(selection(&view, cx), Some((0, 0, 3, 2)));
    cx.update(|window, cx| window.press(&clipboard_key("x"), cx));
    cx.run_until_parked();
    assert_eq!(text(&view, cx), ",,\n,,\n,,\n,,\n");
}

#[gpui_kit::test]
fn copy_while_editing_copies_from_input(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    keys(cx, "a");
    // 入力欄の中身をすべて選んでコピーする（表のセルのコピーにはならない）
    cx.update(|window, cx| {
        window.press(&primary("a"), cx);
        window.press(&primary("c"), cx);
    });
    assert_eq!(clipboard(cx).as_deref(), Some("a"));
    assert_eq!(selection(&view, cx), None);
    assert_eq!(draft(&view, cx).as_deref(), Some("a"));
}

#[gpui_kit::test]
fn right_click_moves_to_cell(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    cx.update(|window, cx| window.right_click(cell(2, 1), cx));
    assert_eq!(cursor(&view, cx), (2, 1));
    // 選んでいる範囲の中なら、範囲はそのまま
    keys(cx, "<esc>gg0vjl");
    cx.update(|window, cx| window.right_click(cell(1, 1), cx));
    assert_eq!(selection(&view, cx), Some((0, 0, 1, 1)));
}

// MARK: 表の外で起きたこと

/// 表で開いたファイルの行と桁へ跳ぶ（端末の `zz a.csv:2:99`）と、表のカーソルはそのセルへ移り、エディタのカーソルは
/// Normal モードの Vim が置ける所に直る。行の長さを超える桁は行の終わり（改行の前）に丸まり、表の側がそれを行の
/// 最後の文字へ直す（表を見せている間は Vim に知らせない）
#[gpui_kit::test]
fn going_to_a_position_in_the_table_puts_the_editor_cursor_where_vim_would(
    cx: &mut TestAppContext,
) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    go_to(&view, cx, 2, 99);
    // 2 行目の "d,e,f" は 6 から始まり、改行は 11、最後の文字 f は 10
    assert_eq!(text_cursor(&view, cx), 10);
    assert_eq!(cursor(&view, cx), (1, 2));
    // Vim を使わないときは、行の終わりに置ける
    let (view, cx) = open(cx, "a.csv", TABLE, plain_table);
    go_to(&view, cx, 2, 99);
    assert_eq!(text_cursor(&view, cx), 11);
    assert_eq!(cursor(&view, cx), (1, 2));
}

/// 行の終わりの空のセルでは、Vim の置ける所（前の区切り）へ丸めるとセルの外へ出るので、行の終わりに置いたままにする。
/// 表のカーソルは、そのセルから動かない
#[gpui_kit::test]
fn an_empty_last_cell_keeps_the_editor_cursor_at_the_line_end(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", "a,b,\nc,d,e\n", table);
    keys(cx, "ll");
    assert_eq!(cursor(&view, cx), (0, 2));
    assert_eq!(text_cursor(&view, cx), 4);
    go_to(&view, cx, 1, 99);
    assert_eq!(cursor(&view, cx), (0, 2));
    assert_eq!(text_cursor(&view, cx), 4);
}

/// 行と桁（1 始まり）へ跳ぶ（端末の `zz 名前:行:桁`）
fn go_to(view: &Entity<DocumentView>, cx: &mut VisualTestContext, line: usize, column: usize) {
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.go_to_position(Position { line, column }, window, cx);
        });
    });
    cx.run_until_parked();
}

#[gpui_kit::test]
fn table_commits_pending_edit_while_search_bar_open(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    keys(cx, "sx");
    // 書いている途中に検索バーを開くと、入力欄からフォーカスが外れて確定する
    cx.update(|window, cx| window.press(&primary("f"), cx));
    cx.run_until_parked();
    assert_eq!(text(&view, cx), "x,b,c\nd,e,f\ng,h,i\nj,k,l\n");
    assert_eq!(draft(&view, cx), None);
    // 検索バーに打った文字は、表には届かない
    keys(cx, "k");
    assert_eq!(text(&view, cx), "x,b,c\nd,e,f\ng,h,i\nj,k,l\n");
    assert_eq!(cursor(&view, cx), (3, 1), "見つかったセルへ");
    keys(cx, "<esc>");
    keys(cx, "x");
    assert_eq!(text(&view, cx), "x,b,c\nd,e,f\ng,h,i\nj,,l\n");
}

#[gpui_kit::test]
fn table_fills_body_without_hiding_status_bar(cx: &mut TestAppContext) {
    let (_view, cx) = open(cx, "big.csv", &big(400, 60), table);
    cx.update(|window, cx| {
        window.render_frame(cx);
        let viewport = window.viewport_size();
        let table = window.find(TABLE_ID).bounds();
        assert_eq!(table.origin.x, gpui_kit::px(0.));
        assert_eq!(table.origin.y, gpui_kit::px(0.), "タブバーのすぐ下から");
        assert_eq!(table.size.width, viewport.width);
        // 下にステータスバー（高さ 28）が残る
        assert_eq!(
            table.origin.y + table.size.height,
            viewport.height - gpui_kit::px(28.)
        );
        // 行番号の列・見出し・セルが、表の中に収まっている
        let first = window.find(cell(0, 0)).bounds();
        let number = window.find(row_number_id(0)).bounds();
        let header = window.find(column_label_id(0)).bounds();
        assert_eq!(number.origin.x, table.origin.x);
        assert_eq!(number.origin.x + number.size.width, first.origin.x);
        assert_eq!(
            header.size.width, first.size.width,
            "見出しとセルの幅がそろう"
        );
        assert_eq!(header.origin.y, table.origin.y);
        assert!(header.size.height >= gpui_kit::px(20.));
        assert!(first.origin.y >= header.origin.y + header.size.height);
    });
}

#[gpui_kit::test]
fn set_toggles_table_and_text(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, text_view);
    keys(cx, ":set table<enter>");
    assert!(view.read_with(cx, |view, _| view.shows_table()));
    keys(cx, "j:set notable<enter>");
    assert!(!view.read_with(cx, |view, _| view.shows_table()));
    // テキストに戻ると、表のカーソルがあった行から続けられる
    keys(cx, "x");
    assert_eq!(text(&view, cx), "a,b,c\n,e,f\ng,h,i\nj,k,l\n");
}

#[gpui_kit::test]
fn restores_saved_table_view_and_cursor(cx: &mut TestAppContext) {
    use zz_core::app::document::{Document, DocumentEvent};
    use zz_core::vim::{Toggle, VimOption};

    let config = AppConfig::default();
    // 表にしていたタブの付帯情報
    let mut document = Document::untitled();
    let csv = crate::languages::current().by_name("CSV").unwrap();
    document.handle(DocumentEvent::SetLanguage(csv), &config);
    document.handle(
        DocumentEvent::SetOption(VimOption::Table, Toggle::On),
        &config,
    );
    // 3 行目の 2 列目（h）にカーソルがあった
    let (view, cx) = open_restored(cx, document.snapshot(), TABLE, 14);
    assert!(view.read_with(cx, |view, _| view.shows_table()));
    assert_eq!(cursor(&view, cx), (2, 1));
    keys(cx, "x");
    assert_eq!(text(&view, cx), "a,b,c\nd,e,f\ng,,i\nj,k,l\n");
}

#[gpui_kit::test]
fn clicking_inside_edited_cell_keeps_editing(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    cx.update(|window, cx| window.double_click(cell(1, 1), cx));
    assert_eq!(draft(&view, cx).as_deref(), Some("e"));
    // 入力欄の中を押す（カーソルを動かすだけ。確定も、ほかのセルへの移動もしない）
    cx.update(|window, cx| window.click(cell(1, 1), cx));
    cx.run_until_parked();
    assert_eq!(mode(&view, cx), ModeKind::Insert);
    assert_eq!(cursor(&view, cx), (1, 1));
    keys(cx, "!<esc>");
    let text = text(&view, cx);
    assert!(
        text == "a,b,c\nd,e!,f\ng,h,i\nj,k,l\n" || text == "a,b,c\nd,!e,f\ng,h,i\nj,k,l\n",
        "{text:?}"
    );
}

#[gpui_kit::test]
fn tab_moves_to_next_cell(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    keys(cx, "<tab><tab><tab>");
    assert_eq!(cursor(&view, cx), (1, 0), "行の終わりからは次の行の先頭");
    keys(cx, "<s-tab>");
    assert_eq!(cursor(&view, cx), (0, 2));
    keys(cx, "<home><end>");
    assert_eq!(cursor(&view, cx), (0, 2));
}

#[gpui_kit::test]
fn can_write_missing_cells_of_short_rows(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", "a,b,c\nd\n", table);
    cx.update(|window, cx| window.double_click(cell(1, 2), cx));
    assert_eq!(draft(&view, cx).as_deref(), Some(""));
    keys(cx, "x<esc>");
    assert_eq!(text(&view, cx), "a,b,c\nd,,x\n", "間を空のセルで埋める");
}

#[gpui_kit::test]
fn repeated_search_moves_to_next_cell(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", "ab,b\nc,ab\nab,d\n", table);
    keys(cx, "/ab");
    let first = cursor(&view, cx);
    keys(cx, "<enter>");
    let second = cursor(&view, cx);
    keys(cx, "<enter>");
    let third = cursor(&view, cx);
    let mut found = vec![first, second, third];
    found.sort_unstable();
    assert_eq!(found, [(0, 0), (1, 1), (2, 0)], "見つかったセルを順に回る");
    // 検索バーを閉じて、n で次へ
    keys(cx, "<esc>n");
    assert_ne!(cursor(&view, cx), third);
}

#[gpui_kit::test]
fn csv_opens_as_table_by_default(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, |_| {});
    assert!(view.read_with(cx, |view, _| view.shows_table()));
}

#[gpui_kit::test]
fn language_menu_chooses_table_or_highlighted_text(cx: &mut TestAppContext) {
    use zz_core::app::document::{DocumentEvent, LanguageChoice};

    let (view, cx) = open(cx, "a.csv", TABLE, table);
    let choose = |cx: &mut VisualTestContext, language: &str, table| {
        let language = crate::languages::current().by_name(language).unwrap();
        let choice = LanguageChoice::of(&language, table);
        cx.update(|window, cx| {
            view.update(cx, |view, cx| {
                view.send_document(DocumentEvent::Choose(choice), window, cx);
            });
        });
        cx.run_until_parked();
    };
    // CSV (Text View)
    choose(cx, "CSV", false);
    assert!(!view.read_with(cx, |view, _| view.shows_table()));
    keys(cx, "x");
    assert_eq!(text(&view, cx), ",b,c\nd,e,f\ng,h,i\nj,k,l\n");
    // CSV
    choose(cx, "CSV", true);
    assert!(view.read_with(cx, |view, _| view.shows_table()));
    // TSV にすると、タブで区切った表になる
    choose(cx, "TSV", true);
    assert!(view.read_with(cx, |view, _| view.shows_table()));
    keys(cx, "ggsx<esc>");
    assert_eq!(text(&view, cx), "x\nd,e,f\ng,h,i\nj,k,l\n");
}
