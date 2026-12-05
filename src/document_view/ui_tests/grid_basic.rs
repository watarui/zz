//! 表表示（CSV / TSV）の基本: キーで動かす・書く・選ぶ、マウス、コピーと貼り付け、表とテキストの切り替え、
//! 配置、大きな表のスクロール、編集できないとき、設定の切り替え、表の外で起きたこととのつなぎ込み。
//!
//! 表の状態機械そのものの仕様は `zz-core` のテストにある。ここでは画面とのつなぎ込みを確かめる。

use gpui_kit::base::input::{Copy, Cut, Paste, SelectAll};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{ClipboardItem, TestAppContext, VisualTestContext};
use zz_core::config::AppConfig;
use zz_core::vim::ModeKind;

use super::super::grid::{TABLE_ID, column_header_id, row_number_id};
use super::super::{DeleteColumns, InsertRowBelow, ToggleTable};
use super::{
    TABLE, big, cell, colored, cursor, draft, mode, open, open_restored, plain_table, selection,
    shows, table, text,
};
use crate::test_support::{act, clipboard, clipboard_key, keys, primary};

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
    // 元に戻すのはエディタコンポーネントの履歴（表の下に隠してある）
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
fn clicking_row_number_or_column_header_selects_it(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    cx.update(|window, cx| window.click(row_number_id(1), cx));
    assert_eq!(mode(&view, cx), ModeKind::VisualLine);
    assert_eq!(selection(&view, cx), Some((1, 0, 1, 2)));
    cx.update(|window, cx| window.drag_to(row_number_id(1), row_number_id(3), cx));
    assert_eq!(selection(&view, cx), Some((1, 0, 3, 2)));
    cx.update(|window, cx| window.click(column_header_id(2), cx));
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
    let (view, cx) = open(cx, "a.csv", TABLE, colored);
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
    let (view, cx) = open(cx, "a.csv", "abc,defg\nhij,klmn\n", colored);
    // 2 行目の 2 列目の 3 文字目（m）
    keys(cx, "jfm");
    act(cx, ToggleTable);
    assert_eq!(cursor(&view, cx), (1, 1));
    act(cx, ToggleTable);
    keys(cx, "x");
    assert_eq!(text(&view, cx), "abc,defg\nhij,kln\n");
}

#[gpui_kit::test]
fn toggling_large_table_keeps_same_row_visible(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "big.csv", &big(400, 3), colored);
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
    assert_eq!(mode(&view, cx), ModeKind::Command);
    keys(cx, "3<enter>");
    assert_eq!(mode(&view, cx), ModeKind::Normal);
    assert_eq!(cursor(&view, cx), (2, 0));
    // 置換もテキストの Vim のものが使える
    keys(cx, ":%s/g/z/<enter>");
    assert_eq!(text(&view, cx), "a,b,c\nd,e,f\nz,h,i\nj,k,l\n");
    keys(cx, "x");
    assert_eq!(text(&view, cx), "a,b,c\nd,e,f\n,h,i\nj,k,l\n");
}

#[gpui_kit::test]
fn norm_runs_keys_on_each_line(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "a\nb\nc\n", colored);
    keys(cx, ":%norm A;<enter>");
    assert_eq!(text(&view, cx), "a;\nb;\nc;\n");
    assert_eq!(mode(&view, cx), ModeKind::Normal);
    // 行が増えても、次はずれた先の元の行で押す
    keys(cx, ":%norm yyp<enter>");
    assert_eq!(text(&view, cx), "a;\na;\nb;\nb;\nc;\nc;\n");
    // 行が減っても同じ（元の 1〜4 行目をそれぞれ消す）
    keys(cx, ":1,4norm dd<enter>");
    assert_eq!(text(&view, cx), "c;\nc;\n");
}

#[gpui_kit::test]
fn move_and_copy_lines_with_m_and_t(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", "a\nb\nc\n", colored);
    keys(cx, ":m$<enter>");
    assert_eq!(text(&view, cx), "b\nc\na\n");
    keys(cx, ":t0<enter>");
    assert_eq!(text(&view, cx), "a\nb\nc\na\n");
}

// MARK: 配置

#[gpui_kit::test]
fn cells_are_laid_out_in_grid(cx: &mut TestAppContext) {
    let (_view, cx) = open(cx, "a.csv", TABLE, table);
    cx.update(|window, cx| {
        window.render_frame(cx);
        let first = window.find(cell(0, 0));
        let right = window.find(cell(0, 1));
        let below = window.find(cell(1, 0));
        let number = window.find(row_number_id(0));
        let header = window.find(column_header_id(0));
        assert!(first.visible() && right.visible() && below.visible());
        let (first, right, below) = (first.bounds(), right.bounds(), below.bounds());
        assert!(first.size.width > gpui_kit::px(20.), "{first:?}");
        assert!(first.size.height > gpui_kit::px(16.), "{first:?}");
        assert_eq!(right.origin.y, first.origin.y);
        assert!(right.origin.x >= first.origin.x + first.size.width);
        assert_eq!(below.origin.x, first.origin.x);
        assert!(below.origin.y >= first.origin.y + first.size.height);
        // 行番号はセルの左、列の見出しはセルの上
        assert!(number.bounds().origin.x < first.origin.x);
        assert_eq!(number.bounds().origin.y, first.origin.y);
        assert!(header.bounds().origin.y < first.origin.y);
        assert_eq!(header.bounds().origin.x, first.origin.x);
    });
}

// MARK: テキスト表示（表にしないとき）は今までどおり

#[gpui_kit::test]
fn text_view_is_editable_with_vim(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", "a,b\n", colored);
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
    act(cx, super::super::ToggleReadOnly);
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
            colored(&mut config);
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
        let header = window.find(column_header_id(0)).bounds();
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
    let (view, cx) = open(cx, "a.csv", TABLE, colored);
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
    let mut document = Document::scratch();
    let csv = crate::languages::current().by_name("CSV").unwrap();
    document.handle(DocumentEvent::SetLanguage(csv), &config);
    document.handle(
        DocumentEvent::SetOption(VimOption::Table, Toggle::On),
        &config,
    );
    // 3 行目の 2 列目（h）にカーソルがあった
    let (view, cx) = open_restored(cx, Document::restore(document.snapshot()), TABLE, 14);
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
    // CSV (Color)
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

/// 定義ファイルのルールで色を付ける言語（Config）でも、描けて、編集できる
#[gpui_kit::test]
fn rule_highlighted_language_renders_and_edits(cx: &mut TestAppContext) {
    use zz_core::app::document::{DocumentEvent, LanguageChoice};

    let (view, cx) = open(cx, "my.conf", "# c\nport = 1\n", |_| {});
    assert_eq!(
        view.read_with(cx, |view, _| view.document.language().name().to_string()),
        "Config"
    );
    keys(cx, "x");
    cx.run_until_parked();
    assert_eq!(text(&view, cx), " c\nport = 1\n");
    // 言語のメニューでルールの言語に切り替えても同じ
    let (view, cx) = open(cx, "a.txt", "# c\nport = 1\n", |_| {});
    let config = crate::languages::current().by_name("Config").unwrap();
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            let choice = LanguageChoice::of(&config, false);
            view.send_document(DocumentEvent::Choose(choice), window, cx);
        });
    });
    cx.run_until_parked();
    keys(cx, "jx");
    cx.run_until_parked();
    assert_eq!(text(&view, cx), "# c\nort = 1\n");
}

/// 定義ファイルを読み直して設定を当てると、開いているタブは同じ名前の新しい定義で色を付け直す
#[gpui_kit::test]
fn reloaded_definition_replaces_the_open_tab_language(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, ".env", "A=1\n", |_| {});
    let before = view.read_with(cx, |view, _| view.highlighted.clone());
    assert_eq!(before.name(), "Env");
    // 読み直した（中身は組み込みと同じでも、別の読み込みで作った定義になる）
    crate::languages::install(zz_core::syntax::Languages::builtin());
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.set_config(AppConfig::default(), window, cx);
        });
    });
    cx.run_until_parked();
    let (document, highlighted) = view.read_with(cx, |view, _| {
        (view.document.language().clone(), view.highlighted.clone())
    });
    assert!(!highlighted.same_definition(&before));
    assert!(highlighted.same_definition(&document));
    assert_eq!(highlighted.name(), "Env");
    // 編集もできる
    keys(cx, "x");
    assert_eq!(text(&view, cx), "=1\n");
}

// MARK: 設定の読み直し

/// 入力欄の案内（プレースホルダ）は、設定を読み直したときに今の言語で入れ直す
#[gpui_kit::test]
fn placeholders_are_set_again_when_the_config_is_reloaded(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    let placeholders =
        |cx: &mut VisualTestContext| view.read_with(cx, super::super::DocumentView::placeholders);
    let fresh = placeholders(cx);
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.overwrite_placeholders(window, cx);
        });
    });
    assert!(
        placeholders(cx)
            .iter()
            .all(|placeholder| placeholder == "stale")
    );
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            let mut config = AppConfig::default();
            table(&mut config);
            view.set_config(config, window, cx);
        });
    });
    assert_eq!(placeholders(cx), fresh);
}
