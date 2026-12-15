//! テキストのタブの表の基本: セルの入力欄で書く、マウス、コピーと貼り付け、表とテキストの切り替え、配置、大きな
//! 表のスクロール、表の外で起きたこととのつなぎ込み。
//!
//! キーの意味（どのキーで何をするか）は `zz-core` の表のテストにある。ここでは、表の部品（セルの入力欄・セルの要素・
//! バー）とテキストのタブのつなぎ込みを確かめる。

use gpui_kit::base::input::{Copy, Cut, Paste, SelectAll};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{ClipboardItem, Entity, TestAppContext, VisualTestContext};
use zz_core::cli::Position;
use zz_core::vim::ModeKind;

use super::super::super::TextTab;
use super::super::super::testing::{open_file_alone, open_window, selected_tab, text_pane_config};
use super::super::{open_path, text};
use super::{
    TABLE, big, cell, cursor, draft, open_csv, open_table, plain, selection, shows, shows_table,
    table_mode, text_cursor,
};
use crate::actions::{DeleteColumns, InsertRowBelow, ToggleTable};
use crate::host::memory::MemoryHost;
use crate::table_pane::{TABLE_ID, column_label_id, row_number_id, sheet_parses};
use crate::test_support::{act, capture_log, clipboard, keys, primary};

// MARK: セルの入力欄で書く

/// `a` は今の値の後ろから、`i` は前から書き始める（入力欄のカーソルの位置）
#[gpui_kit::test]
fn starts_editing_from_current_value(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_table(cx, TABLE, |_| {});
    keys(cx, "a");
    assert_eq!(draft(&tab, cx).as_deref(), Some("a"));
    keys(cx, "x<esc>");
    assert_eq!(text(&tab, cx), "ax,b,c\nd,e,f\ng,h,i\nj,k,l\n");
    keys(cx, "iy<esc>");
    assert_eq!(text(&tab, cx), "yax,b,c\nd,e,f\ng,h,i\nj,k,l\n");
}

/// Enter と Tab は決めて隣のセルを書き始め、入力欄の中身を選んでいるので、打つと置き換わる
#[gpui_kit::test]
fn enter_and_tab_commit_and_continue_in_next_cell(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_table(cx, "1,2\n3,4\n", |_| {});
    keys(cx, "sx<enter>");
    assert_eq!(text(&tab, cx), "x,2\n3,4\n");
    assert_eq!(cursor(&tab, cx), (1, 0));
    assert_eq!(draft(&tab, cx).as_deref(), Some("3"), "下のセルを開く");
    keys(cx, "y<tab>");
    assert_eq!(text(&tab, cx), "x,2\ny,4\n");
    assert_eq!(cursor(&tab, cx), (1, 1));
    keys(cx, "z<s-tab>");
    assert_eq!(text(&tab, cx), "x,2\ny,z\n");
    assert_eq!(cursor(&tab, cx), (1, 0));
    keys(cx, "<esc>");
    assert_eq!(table_mode(&tab, cx), ModeKind::Normal);
    assert_eq!(text(&tab, cx), "x,2\ny,z\n");
}

/// 区切りや改行（入力欄の Shift-Enter）を含む値は、引用符で囲んで書く
#[gpui_kit::test]
fn quotes_values_with_delimiters_or_newlines(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_table(cx, "a,b\n", |_| {});
    keys(cx, "sp,q<esc>");
    assert_eq!(text(&tab, cx), "\"p,q\",b\n");
    keys(cx, "lsl1<s-enter>l2<esc>");
    assert_eq!(text(&tab, cx), "\"p,q\",\"l1\nl2\"\n");
}

/// 入力欄で続けて打った `jk` は、決めて Normal に戻る
#[gpui_kit::test]
fn typing_jk_commits_and_exits(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_table(cx, "a,b\n", |_| {});
    keys(cx, "axjk");
    assert_eq!(table_mode(&tab, cx), ModeKind::Normal);
    assert_eq!(text(&tab, cx), "ax,b\n");
}

/// TSV も表で開き、タブを含む値は引用符で囲む
#[gpui_kit::test]
fn tsv_is_also_shown_as_table(cx: &mut TestAppContext) {
    let host = std::sync::Arc::new(MemoryHost::default().with_file("/w/a.tsv", "a\tb,c\nd\te\n"));
    let (workspace, cx) = open_window(cx, &host, None, text_pane_config());
    open_path(&workspace, cx, "/w/a.tsv");
    let tab = selected_tab(&workspace, cx);
    assert!(shows_table(&tab, cx));
    keys(cx, "lsx\ty<esc>");
    assert_eq!(text(&tab, cx), "a\t\"x\ty\"\nd\te\n");
}

/// Normal の Tab と Shift-Tab は隣のセルへ動く（行の終わりからは次の行の頭へ）
#[gpui_kit::test]
fn tab_moves_to_next_cell(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_table(cx, TABLE, |_| {});
    keys(cx, "<tab><tab><tab>");
    assert_eq!(cursor(&tab, cx), (1, 0), "行の終わりからは次の行の先頭");
    keys(cx, "<s-tab>");
    assert_eq!(cursor(&tab, cx), (0, 2));
    keys(cx, "<home><end>");
    assert_eq!(cursor(&tab, cx), (0, 2));
}

// MARK: マウス

#[gpui_kit::test]
fn double_click_starts_editing(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_table(cx, TABLE, |_| {});
    cx.update(|window, cx| window.double_click(cell(1, 2), cx));
    assert_eq!(cursor(&tab, cx), (1, 2));
    assert_eq!(draft(&tab, cx).as_deref(), Some("f"));
    keys(cx, "!");
    // ほかのセルを押すと確定する
    cx.update(|window, cx| window.click(cell(0, 0), cx));
    cx.run_until_parked();
    assert_eq!(text(&tab, cx), "a,b,c\nd,e,f!\ng,h,i\nj,k,l\n");
    assert_eq!(cursor(&tab, cx), (0, 0));
    assert_eq!(draft(&tab, cx), None);
    keys(cx, "x");
    assert_eq!(text(&tab, cx), ",b,c\nd,e,f!\ng,h,i\nj,k,l\n");
}

/// 書いているセルの入力欄の中を押しても、確定もほかのセルへの移動もしない
#[gpui_kit::test]
fn clicking_inside_edited_cell_keeps_editing(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_table(cx, TABLE, |_| {});
    cx.update(|window, cx| window.double_click(cell(1, 1), cx));
    assert_eq!(draft(&tab, cx).as_deref(), Some("e"));
    cx.update(|window, cx| window.click(cell(1, 1), cx));
    cx.run_until_parked();
    assert_eq!(table_mode(&tab, cx), ModeKind::Insert);
    assert_eq!(cursor(&tab, cx), (1, 1));
    keys(cx, "!<esc>");
    let text = text(&tab, cx);
    assert!(
        text == "a,b,c\nd,e!,f\ng,h,i\nj,k,l\n" || text == "a,b,c\nd,!e,f\ng,h,i\nj,k,l\n",
        "{text:?}"
    );
}

/// 短い行の足りないセルも、ダブルクリックで書ける（間を空のセルで埋める）
#[gpui_kit::test]
fn can_write_missing_cells_of_short_rows(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_table(cx, "a,b,c\nd\n", |_| {});
    cx.update(|window, cx| window.double_click(cell(1, 2), cx));
    assert_eq!(draft(&tab, cx).as_deref(), Some(""));
    keys(cx, "x<esc>");
    assert_eq!(text(&tab, cx), "a,b,c\nd,,x\n", "間を空のセルで埋める");
}

#[gpui_kit::test]
fn dragging_selects_range(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_table(cx, TABLE, |_| {});
    cx.update(|window, cx| window.drag_to(cell(0, 1), cell(2, 2), cx));
    assert_eq!(selection(&tab, cx), Some((0, 1, 2, 2)));
    assert_eq!(cursor(&tab, cx), (2, 2));
    act(cx, Copy);
    assert_eq!(clipboard(cx).as_deref(), Some("b\tc\ne\tf\nh\ti"));
}

#[gpui_kit::test]
fn clicking_row_number_or_column_label_selects_it(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_table(cx, TABLE, |_| {});
    cx.update(|window, cx| window.click(row_number_id(1), cx));
    assert_eq!(table_mode(&tab, cx), ModeKind::VisualLine);
    assert_eq!(selection(&tab, cx), Some((1, 0, 1, 2)));
    cx.update(|window, cx| window.drag_to(row_number_id(1), row_number_id(3), cx));
    assert_eq!(selection(&tab, cx), Some((1, 0, 3, 2)));
    cx.update(|window, cx| window.click(column_label_id(2), cx));
    assert_eq!(selection(&tab, cx), Some((0, 2, 3, 2)));
    act(cx, DeleteColumns);
    assert_eq!(text(&tab, cx), "a,b\nd,e\ng,h\nj,k\n");
}

/// 右クリックはそのセルへ動く。選んでいる範囲の中なら、範囲はそのまま
#[gpui_kit::test]
fn right_click_moves_to_cell(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_table(cx, TABLE, |_| {});
    cx.update(|window, cx| window.right_click(cell(2, 1), cx));
    assert_eq!(cursor(&tab, cx), (2, 1));
    keys(cx, "<esc>gg0vjl");
    cx.update(|window, cx| window.right_click(cell(1, 1), cx));
    assert_eq!(selection(&tab, cx), Some((0, 0, 1, 1)));
}

// MARK: クリップボード・メニュー

#[gpui_kit::test]
fn copy_cut_and_paste(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_table(cx, TABLE, |_| {});
    keys(cx, "vl");
    act(cx, Cut);
    assert_eq!(clipboard(cx).as_deref(), Some("a\tb"));
    assert_eq!(text(&tab, cx), ",,c\nd,e,f\ng,h,i\nj,k,l\n");
    keys(cx, "jj");
    act(cx, Paste);
    assert_eq!(text(&tab, cx), ",,c\nd,e,f\na,b,i\nj,k,l\n");
    // ほかのアプリでコピーした、タブ区切りの複数行
    cx.write_to_clipboard(ClipboardItem::new_string("1\t2\n3\t4\n".to_string()));
    keys(cx, "ggl");
    act(cx, Paste);
    assert_eq!(text(&tab, cx), ",1,2\nd,3,4\na,b,i\nj,k,l\n");
    act(cx, SelectAll);
    assert_eq!(selection(&tab, cx), Some((0, 0, 3, 2)));
}

/// セルを書いている間のコピーは、入力欄の中身を写す（表のセルのコピーにはならない）
#[gpui_kit::test]
fn copy_while_editing_copies_from_input(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_table(cx, TABLE, |_| {});
    keys(cx, "a");
    cx.update(|window, cx| {
        window.press(&primary("a"), cx);
        window.press(&primary("c"), cx);
    });
    assert_eq!(clipboard(cx).as_deref(), Some("a"));
    assert_eq!(selection(&tab, cx), None);
    assert_eq!(draft(&tab, cx).as_deref(), Some("a"));
}

/// 数万文字のセルを貼っても、表の Event → Effect の行（`table.handled`。trace）は、Event（貼った文字列）と反応
/// （置き換えの依頼）のそれぞれが上限で切れ、貼った長さに比例して伸びない
#[gpui_kit::test]
fn the_handled_line_of_a_long_paste_is_cut_at_the_limit(cx: &mut TestAppContext) {
    use crate::logger::{CUT, SHAPE_LIMIT};

    let (_, tab, cx) = open_table(cx, TABLE, |_| {});
    let long = "0123456789".repeat(5000);
    cx.write_to_clipboard(ClipboardItem::new_string(long.clone()));
    let lines = capture_log(|| act(cx, Paste));
    assert_eq!(text(&tab, cx), format!("{long},b,c\nd,e,f\ng,h,i\nj,k,l\n"));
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
    let (_, tab, cx) = open_table(cx, "a,b\nc,d\n", |_| {});
    act(cx, InsertRowBelow);
    assert_eq!(text(&tab, cx), "a,b\n,\nc,d\n");
    assert_eq!(cursor(&tab, cx), (1, 0));
}

// MARK: 表とテキストの切り替え・検索

/// 表を出して、何も変えずにしまうだけなら、索引は出したときの 1 回しか作らない（しまうときは、その索引で
/// テキストのカーソルの位置を決める）
#[gpui_kit::test]
fn closing_an_unchanged_table_does_not_index_again(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_csv(cx, TABLE, |_| {});
    let before = sheet_parses();
    keys(cx, "jll");
    act(cx, ToggleTable);
    keys(cx, "j");
    act(cx, ToggleTable);
    assert!(!shows_table(&tab, cx));
    assert_eq!(sheet_parses() - before, 1);
    // 表で動いた先のセルの頭から続ける
    keys(cx, "x");
    assert_eq!(text(&tab, cx), "a,b,c\nd,e,f\ng,,i\nj,k,l\n");
}

/// 書きかけのセルがあるまましまうと、確定したテキストでカーソルの位置を決める（出したときの索引は使わない）
#[gpui_kit::test]
fn closing_while_writing_a_cell_places_the_cursor_in_the_written_text(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_csv(cx, "abc,defg\nhij,klmn\n", |_| {});
    // 2 行目の 2 列目の 3 文字目（m）から表にして、そのセルを短く書きかけたまま戻す
    keys(cx, "jfm");
    act(cx, ToggleTable);
    keys(cx, "sx");
    act(cx, ToggleTable);
    assert_eq!(text(&tab, cx), "abc,defg\nhij,x\n");
    // セルが短くなったので、セルの終わりにいる
    keys(cx, "x");
    assert_eq!(text(&tab, cx), "abc,defg\nhij,\n");
}

#[gpui_kit::test]
fn toggling_large_table_keeps_same_row_visible(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_csv(cx, &big(400, 3), |_| {});
    keys(cx, "300G");
    act(cx, ToggleTable);
    assert_eq!(cursor(&tab, cx), (299, 0));
    assert!(shows(cx, 299, 0), "表でもその行が見える");
    keys(cx, "j");
    act(cx, ToggleTable);
    keys(cx, "x");
    assert!(
        text(&tab, cx).contains("\n300-c0,"),
        "表で動いた行から続ける"
    );
}

/// `:set table` と `:set notable` で、表とテキストを切り替える
#[gpui_kit::test]
fn set_toggles_table_and_text(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_csv(cx, TABLE, |_| {});
    keys(cx, ":set table<enter>");
    assert!(shows_table(&tab, cx));
    keys(cx, "j:set notable<enter>");
    assert!(!shows_table(&tab, cx));
    // テキストに戻ると、表のカーソルがあった行から続けられる
    keys(cx, "x");
    assert_eq!(text(&tab, cx), "a,b,c\n,e,f\ng,h,i\nj,k,l\n");
}

/// 検索バーの Enter で一致のセルを順に回り、バーを閉じたあとは `n` で次へ
#[gpui_kit::test]
fn repeated_search_moves_to_next_cell(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_table(cx, "ab,b\nc,ab\nab,d\n", |_| {});
    keys(cx, "/ab");
    let first = cursor(&tab, cx);
    keys(cx, "<enter>");
    let second = cursor(&tab, cx);
    keys(cx, "<enter>");
    let third = cursor(&tab, cx);
    let mut found = vec![first, second, third];
    found.sort_unstable();
    assert_eq!(found, [(0, 0), (1, 1), (2, 0)], "見つかったセルを順に回る");
    keys(cx, "<esc>n");
    assert_ne!(cursor(&tab, cx), third);
}

/// セルを書いている途中に検索バーを開くと、入力欄からフォーカスが外れて確定する。バーに打った文字は表に届かない
#[gpui_kit::test]
fn table_commits_pending_edit_while_search_bar_open(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_table(cx, TABLE, |_| {});
    keys(cx, "sx");
    cx.update(|window, cx| window.press(&primary("f"), cx));
    cx.run_until_parked();
    assert_eq!(text(&tab, cx), "x,b,c\nd,e,f\ng,h,i\nj,k,l\n");
    assert_eq!(draft(&tab, cx), None);
    keys(cx, "k");
    assert_eq!(text(&tab, cx), "x,b,c\nd,e,f\ng,h,i\nj,k,l\n");
    assert_eq!(cursor(&tab, cx), (3, 1), "見つかったセルへ");
    keys(cx, "<esc>");
    keys(cx, "x");
    assert_eq!(text(&tab, cx), "x,b,c\nd,e,f\ng,h,i\nj,,l\n");
}

// MARK: 配置・大きな表

#[gpui_kit::test]
fn cells_are_laid_out_in_rows_and_columns(cx: &mut TestAppContext) {
    let (_, _tab, cx) = open_table(cx, TABLE, |_| {});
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

/// 表は本文の場所を埋め、下のステータスバーを隠さない（タブの並びを持たないウインドウで確かめる）
#[gpui_kit::test]
fn table_fills_body_without_hiding_status_bar(cx: &mut TestAppContext) {
    let host = std::sync::Arc::new(MemoryHost::default().with_file("/w/big.csv", &big(400, 60)));
    let (_tab, cx) = open_file_alone(cx, &host, "/w/big.csv", text_pane_config());
    cx.update(|window, cx| {
        window.render_frame(cx);
        let viewport = window.viewport_size();
        let table = window.find(TABLE_ID).bounds();
        assert_eq!(table.origin.x, gpui_kit::px(0.));
        assert_eq!(table.origin.y, gpui_kit::px(0.));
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
fn scrolls_to_keep_cursor_visible(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_table(cx, &big(400, 60), |_| {});
    assert!(shows(cx, 0, 0));
    assert!(!shows(cx, 399, 0), "見えている行だけを描く");
    keys(cx, "G");
    assert_eq!(cursor(&tab, cx), (399, 0));
    assert!(shows(cx, 399, 0), "最後の行まで下へ");
    keys(cx, "$");
    assert_eq!(cursor(&tab, cx), (399, 59));
    assert!(shows(cx, 399, 59), "最後の列まで右へ");
    keys(cx, "gg0");
    assert!(shows(cx, 0, 0), "先頭へ戻る");
    // 1 行ずつ下へ動いても、カーソルのセルは見えたまま
    keys(cx, "20j");
    keys(cx, &"j".repeat(30));
    assert_eq!(cursor(&tab, cx), (50, 0));
    assert!(shows(cx, 50, 0));
    // ページ単位でも
    keys(cx, "<c-f><c-f><c-d>");
    let (row, _) = cursor(&tab, cx);
    assert!(row > 50);
    assert!(shows(cx, row, 0));
}

#[gpui_kit::test]
fn large_table_is_editable(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_table(cx, &big(400, 60), |_| {});
    keys(cx, "G$sx<esc>");
    let text = text(&tab, cx);
    assert!(
        text.ends_with("r399-c58,x\n"),
        "{:?}",
        &text[text.len() - 30..]
    );
    assert_eq!(text.lines().count(), 400);
}

// MARK: 表の外で起きたこと

/// 表で開いたファイルの行と桁へ跳ぶ（端末の `zz a.csv:2:99`）と、表のカーソルはそのセルへ移り、テキストのカーソルは
/// Normal モードの Vim が置ける所に直る。行の長さを超える桁は行の終わり（改行の前）に丸まり、表の側がそれを行の
/// 最後の文字へ直す
#[gpui_kit::test]
fn going_to_a_position_in_the_table_puts_the_text_cursor_where_vim_would(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_table(cx, TABLE, |_| {});
    go_to(&tab, cx, 2, 99);
    // 2 行目の "d,e,f" は 6 から始まり、改行は 11、最後の文字 f は 10
    assert_eq!(text_cursor(&tab, cx), 10);
    assert_eq!(cursor(&tab, cx), (1, 2));
}

/// Vim を使わないときは、行の終わりに置ける
#[gpui_kit::test]
fn going_to_a_position_in_the_table_without_vim_keeps_the_line_end(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_table(cx, TABLE, plain);
    go_to(&tab, cx, 2, 99);
    assert_eq!(text_cursor(&tab, cx), 11);
    assert_eq!(cursor(&tab, cx), (1, 2));
}

/// 行の終わりの空のセルを行の終わり（`ファイル:1:99`）で指すと、表のカーソルはそのセルから動かない。テキストの
/// カーソルは、Normal モードの Vim が置ける所（行の最後の文字。ここでは前の区切り）に直る
#[gpui_kit::test]
fn an_empty_last_cell_stays_when_pointed_at_the_line_end(cx: &mut TestAppContext) {
    let (_, tab, cx) = open_table(cx, "a,b,\nc,d,e\n", |_| {});
    keys(cx, "ll");
    assert_eq!(cursor(&tab, cx), (0, 2));
    assert_eq!(text_cursor(&tab, cx), 3);
    go_to(&tab, cx, 1, 99);
    assert_eq!(cursor(&tab, cx), (0, 2));
    assert_eq!(text_cursor(&tab, cx), 3);
}

/// 行と桁（1 始まり）へ跳ぶ（端末の `zz 名前:行:桁`）
fn go_to(tab: &Entity<TextTab>, cx: &mut VisualTestContext, line: usize, column: usize) {
    cx.update(|window, cx| {
        tab.update(cx, |tab, cx| {
            tab.go_to_position(Position { line, column }, window, cx);
        });
    });
    cx.run_until_parked();
}
