//! 画面を出さずにウインドウを動かして確かめるテスト。
//!
//! 本物の部品を見えないウインドウに描き、キーやクリックを送って、テキストや状態を確かめる
//! （状態機械そのものの仕様は `zz-core` のテストにある。ここでは画面とのつなぎ込みを確かめる）。

use std::path::PathBuf;

use gpui_kit::base::input::{Copy, Cut, Paste, SelectAll};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Action, ClipboardItem, Entity, TestAppContext, VisualTestContext};
use zz_core::config::AppConfig;
use zz_core::encoding::{DecodedDocument, LineEnding, TextEncoding};
use zz_core::sheet::CellPos;
use zz_core::vim::ModeKind;

use super::grid::{TABLE_ID, cell_id, column_header_id, row_number_id};
use super::{
    DeleteColumns, DocumentView, InsertRowBelow, SortAscending, SortDescending, ToggleTable,
};

/// 3 列 4 行の表
const TABLE: &str = "a,b,c\nd,e,f\ng,h,i\nj,k,l\n";

/// ファイルを開いた画面を、見えないウインドウに出す
fn open<'a>(
    cx: &'a mut TestAppContext,
    name: &str,
    text: &str,
    configure: impl FnOnce(&mut AppConfig),
) -> (Entity<DocumentView>, &'a mut VisualTestContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::bind_keys(cx);
        crate::theme::load(cx);
    });
    let mut config = AppConfig::default();
    configure(&mut config);
    let loaded = DecodedDocument {
        text: text.to_string(),
        encoding: TextEncoding::Utf8,
        line_ending: LineEnding::Lf,
    };
    let path = PathBuf::from(format!("/nonexistent/zz/{name}"));
    let (view, cx) = cx.add_window_view(|window, cx| {
        crate::theme::apply(&config, window, cx);
        DocumentView::file(config, path, loaded, window, cx)
    });
    // 前面のウインドウにする（前面でないウインドウには、フォーカスが移った知らせが届かない）
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    cx.update(|window, cx| {
        view.update(cx, |view, cx| view.activate(window, cx));
        window.render_frame(cx);
    });
    (view, cx)
}

/// 表で開く設定
fn table(config: &mut AppConfig) {
    config.csv.table = true;
}

/// 表で開き、Vim は使わない設定
fn plain_table(config: &mut AppConfig) {
    config.csv.table = true;
    config.vim.enabled = false;
}

/// キーを順に打つ。`<esc>` `<enter>` `<s-tab>` `<c-r>` のように書いたものは 1 つのキー、ほかは文字
fn keys(cx: &mut VisualTestContext, keys: &str) {
    let mut rest = keys;
    while let Some(ch) = rest.chars().next() {
        let special = rest
            .strip_prefix('<')
            .and_then(|tail| tail.split_once('>'))
            .filter(|(name, _)| !name.is_empty());
        if let Some((name, tail)) = special {
            let key = match name {
                "esc" => "escape".to_string(),
                "bs" => "backspace".to_string(),
                "del" => "delete".to_string(),
                name => match name.split_once('-') {
                    Some(("s", key)) => format!("shift-{key}"),
                    Some(("c", key)) => format!("ctrl-{key}"),
                    _ => name.to_string(),
                },
            };
            cx.update(|window, cx| window.press(&key, cx));
            rest = tail;
        } else {
            cx.update(|window, cx| window.input(&ch.to_string(), cx));
            rest = &rest[ch.len_utf8()..];
        }
        cx.run_until_parked();
    }
}

/// アクションを送る（メニューやショートカットから来るもの）
fn act(cx: &mut VisualTestContext, action: impl Action) {
    cx.update(|window, cx| window.dispatch_action(Box::new(action), cx));
    cx.run_until_parked();
}

fn text(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> String {
    view.read_with(cx, DocumentView::text)
}

fn cursor(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> (usize, usize) {
    view.read_with(cx, |view, _| view.grid_cursor()).unwrap()
}

fn selection(
    view: &Entity<DocumentView>,
    cx: &mut VisualTestContext,
) -> Option<(usize, usize, usize, usize)> {
    view.read_with(cx, |view, _| view.grid_selection())
}

fn draft(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> Option<String> {
    view.read_with(cx, DocumentView::grid_draft)
}

fn mode(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> ModeKind {
    view.read_with(cx, |view, _| view.shown_mode())
}

fn clipboard(cx: &mut VisualTestContext) -> Option<String> {
    cx.read_from_clipboard().and_then(|item| item.text())
}

fn cell(row: usize, column: usize) -> gpui_kit::ElementId {
    cell_id(CellPos::new(row, column))
}

// MARK: キーで動かす・書く

#[gpui_kit::test]
fn 表でセルを書き換える(cx: &mut TestAppContext) {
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
fn 今の値から書き始める(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    keys(cx, "a");
    assert_eq!(draft(&view, cx).as_deref(), Some("a"));
    keys(cx, "x<esc>");
    assert_eq!(text(&view, cx), "ax,b,c\nd,e,f\ng,h,i\nj,k,l\n");
    keys(cx, "iy<esc>");
    assert_eq!(text(&view, cx), "yax,b,c\nd,e,f\ng,h,i\nj,k,l\n");
}

#[gpui_kit::test]
fn enterとtabで確定して次のセルを続けて書く(cx: &mut TestAppContext) {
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
fn 区切りや改行を含む値はクォートして入れる(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", "a,b\n", table);
    keys(cx, "sp,q<esc>");
    assert_eq!(text(&view, cx), "\"p,q\",b\n");
    keys(cx, "lsl1<s-enter>l2<esc>");
    assert_eq!(text(&view, cx), "\"p,q\",\"l1\nl2\"\n");
}

#[gpui_kit::test]
fn jkを続けて打つと確定して抜ける(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", "a,b\n", table);
    keys(cx, "axjk");
    assert_eq!(mode(&view, cx), ModeKind::Normal);
    assert_eq!(text(&view, cx), "ax,b\n");
}

#[gpui_kit::test]
fn 行を消して貼り_元に戻してやり直す(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    keys(cx, "jldd");
    assert_eq!(text(&view, cx), "a,b,c\ng,h,i\nj,k,l\n");
    assert_eq!(cursor(&view, cx), (1, 1));
    keys(cx, "p");
    assert_eq!(text(&view, cx), "a,b,c\ng,h,i\nd,e,f\nj,k,l\n");
    assert_eq!(cursor(&view, cx), (2, 1));
    // 元に戻すのはエディタ部品の履歴（表の下に隠してある）
    keys(cx, "gg0u");
    assert_eq!(text(&view, cx), "a,b,c\ng,h,i\nj,k,l\n");
    keys(cx, "u");
    assert_eq!(text(&view, cx), TABLE);
    assert_eq!(cursor(&view, cx).0, 1, "戻した行へ付いていく");
    keys(cx, "<c-r>");
    assert_eq!(text(&view, cx), "a,b,c\ng,h,i\nj,k,l\n");
}

#[gpui_kit::test]
fn 範囲を選んで空にする(cx: &mut TestAppContext) {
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
fn 行を足して書き始める(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", "a,b\nc,d\n", table);
    keys(cx, "lo");
    assert_eq!(text(&view, cx), "a,b\n,\nc,d\n");
    assert_eq!(cursor(&view, cx), (1, 0));
    assert_eq!(draft(&view, cx).as_deref(), Some(""));
    keys(cx, "x<tab>y<esc>");
    assert_eq!(text(&view, cx), "a,b\nx,y\nc,d\n");
}

#[gpui_kit::test]
fn 矢印とshiftで選ぶ(cx: &mut TestAppContext) {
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
fn vimを使わないときは打った文字で書き始める(cx: &mut TestAppContext) {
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
fn セルを押すとそこへ動く(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    cx.update(|window, cx| window.click(cell(2, 1), cx));
    assert_eq!(cursor(&view, cx), (2, 1));
    // 押したあともキーが効く（フォーカスが表にある）
    keys(cx, "x");
    assert_eq!(text(&view, cx), "a,b,c\nd,e,f\ng,,i\nj,k,l\n");
}

#[gpui_kit::test]
fn ダブルクリックで書き始める(cx: &mut TestAppContext) {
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
fn 押したまま動かすと範囲を選ぶ(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    cx.update(|window, cx| window.drag_to(cell(0, 1), cell(2, 2), cx));
    assert_eq!(selection(&view, cx), Some((0, 1, 2, 2)));
    assert_eq!(cursor(&view, cx), (2, 2));
    act(cx, Copy);
    assert_eq!(clipboard(cx).as_deref(), Some("b\tc\ne\tf\nh\ti"));
}

#[gpui_kit::test]
fn 行番号と列の見出しを押すと行と列を選ぶ(cx: &mut TestAppContext) {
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
fn コピーとカットとペースト(cx: &mut TestAppContext) {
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
fn メニューから行を足す(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", "a,b\nc,d\n", table);
    act(cx, InsertRowBelow);
    assert_eq!(text(&view, cx), "a,b\n,\nc,d\n");
    assert_eq!(cursor(&view, cx), (1, 0));
}

// MARK: 表とテキストの切り替え・検索・コマンドライン

#[gpui_kit::test]
fn 表とテキストを切り替える(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, |_| {});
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
fn 表にできるのはcsvとtsvだけ(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.txt", TABLE, table);
    assert!(!view.read_with(cx, |view, _| view.shows_table()));
    act(cx, ToggleTable);
    assert!(!view.read_with(cx, |view, _| view.shows_table()));
}

#[gpui_kit::test]
fn tsvも表にする(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.tsv", "a\tb,c\nd\te\n", table);
    keys(cx, "lsx\ty<esc>");
    assert_eq!(text(&view, cx), "a\t\"x\ty\"\nd\te\n");
}

#[gpui_kit::test]
fn 検索で見つかったセルへ動く(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    keys(cx, "/h");
    assert_eq!(cursor(&view, cx), (2, 1), "打つたびに探す");
    keys(cx, "<esc>");
    // 検索バーを閉じたら、表にフォーカスが戻ってキーが効く
    keys(cx, "x");
    assert_eq!(text(&view, cx), "a,b,c\nd,e,f\ng,,i\nj,k,l\n");
}

#[gpui_kit::test]
fn コマンドラインで行へ動く(cx: &mut TestAppContext) {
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

// MARK: 配置

#[gpui_kit::test]
fn セルが並んで見えている(cx: &mut TestAppContext) {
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
fn テキスト表示ではvimで書ける(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", "a,b\n", |_| {});
    keys(cx, "ix<esc>");
    assert_eq!(text(&view, cx), "xa,b\n");
    assert_eq!(mode(&view, cx), ModeKind::Normal);
}

// MARK: 大きな表・スクロール

/// `rows` 行 `columns` 列の表（セルは `r行-c列`）
fn big(rows: usize, columns: usize) -> String {
    (0..rows)
        .map(|row| {
            let cells: Vec<String> = (0..columns)
                .map(|column| format!("r{row}-c{column}"))
                .collect();
            cells.join(",") + "\n"
        })
        .collect()
}

/// セルが、ウインドウの中に見えているか
fn shows(cx: &mut VisualTestContext, row: usize, column: usize) -> bool {
    cx.update(|window, cx| {
        window.render_frame(cx);
        let viewport = window.viewport_size();
        window.try_find(cell(row, column)).is_some_and(|cell| {
            let bounds = cell.bounds();
            cell.visible()
                && bounds.origin.x >= gpui_kit::px(0.)
                && bounds.origin.y >= gpui_kit::px(0.)
                && bounds.origin.x + bounds.size.width <= viewport.width
                && bounds.origin.y + bounds.size.height <= viewport.height
        })
    })
}

#[gpui_kit::test]
fn カーソルが見える位置までスクロールする(cx: &mut TestAppContext) {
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
fn 大きな表でも書き換えられる(cx: &mut TestAppContext) {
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
fn 読み取り専用では書き換えない(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    act(cx, super::ToggleReadOnly);
    keys(cx, "sddx");
    assert_eq!(text(&view, cx), TABLE);
    assert_eq!(draft(&view, cx), None);
    // 動く・選ぶ・コピーはできる
    keys(cx, "jvl");
    act(cx, Copy);
    assert_eq!(clipboard(cx).as_deref(), Some("d\te"));
}

#[gpui_kit::test]
fn vimのonとoffに付いていく(cx: &mut TestAppContext) {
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
fn 設定で表をやめるとテキストに戻る(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    assert!(view.read_with(cx, |view, _| view.shows_table()));
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.set_config(AppConfig::default(), window, cx);
        });
    });
    assert!(!view.read_with(cx, |view, _| view.shows_table()));
    keys(cx, "x");
    assert_eq!(text(&view, cx), ",b,c\nd,e,f\ng,h,i\nj,k,l\n");
}

// MARK: ショートカット・右クリック

#[gpui_kit::test]
fn 表でもコピーや元に戻すのショートカットが効く(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    keys(cx, "vl");
    cx.update(|window, cx| window.press("cmd-c", cx));
    assert_eq!(clipboard(cx).as_deref(), Some("a\tb"));
    keys(cx, "<esc>0jj");
    cx.update(|window, cx| window.press("cmd-v", cx));
    cx.run_until_parked();
    assert_eq!(text(&view, cx), "a,b,c\nd,e,f\na,b,i\nj,k,l\n");
    cx.update(|window, cx| window.press("cmd-z", cx));
    cx.run_until_parked();
    assert_eq!(text(&view, cx), TABLE);
    cx.update(|window, cx| window.press("cmd-shift-z", cx));
    cx.run_until_parked();
    assert_eq!(text(&view, cx), "a,b,c\nd,e,f\na,b,i\nj,k,l\n");
    cx.update(|window, cx| window.press("cmd-a", cx));
    assert_eq!(selection(&view, cx), Some((0, 0, 3, 2)));
    cx.update(|window, cx| window.press("cmd-x", cx));
    cx.run_until_parked();
    assert_eq!(text(&view, cx), ",,\n,,\n,,\n,,\n");
}

#[gpui_kit::test]
fn 書いている途中のコピーは入力欄のもの(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    keys(cx, "a");
    // 入力欄の中身をすべて選んでコピーする（表のセルのコピーにはならない）
    cx.update(|window, cx| {
        window.press("cmd-a", cx);
        window.press("cmd-c", cx);
    });
    assert_eq!(clipboard(cx).as_deref(), Some("a"));
    assert_eq!(selection(&view, cx), None);
    assert_eq!(draft(&view, cx).as_deref(), Some("a"));
}

#[gpui_kit::test]
fn 右クリックするとそのセルへ動く(cx: &mut TestAppContext) {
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
fn 検索バーを開いている間も表は書きかけを確定して待つ(
    cx: &mut TestAppContext,
) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    keys(cx, "sx");
    // 書いている途中に検索バーを開くと、入力欄からフォーカスが外れて確定する
    cx.update(|window, cx| window.press("cmd-f", cx));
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
fn 表は本文の場所いっぱいに出てステータスバーを隠さない(
    cx: &mut TestAppContext,
) {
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
fn setでも表とテキストを切り替えられる(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, |_| {});
    keys(cx, ":set table<enter>");
    assert!(view.read_with(cx, |view, _| view.shows_table()));
    keys(cx, "j:set notable<enter>");
    assert!(!view.read_with(cx, |view, _| view.shows_table()));
    // テキストに戻ると、表のカーソルがあった行から続けられる
    keys(cx, "x");
    assert_eq!(text(&view, cx), "a,b,c\n,e,f\ng,h,i\nj,k,l\n");
}

#[gpui_kit::test]
fn 保存しておいた表表示とカーソルを戻す(cx: &mut TestAppContext) {
    use zz_core::app::document::{Document, DocumentEvent};
    use zz_core::syntax::SyntaxLanguage;
    use zz_core::vim::{Toggle, VimOption};

    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::bind_keys(cx);
        crate::theme::load(cx);
    });
    let config = AppConfig::default();
    // 表にしていたタブの付帯情報
    let mut document = Document::scratch();
    document.handle(DocumentEvent::SetLanguage(SyntaxLanguage::Csv), &config);
    document.handle(
        DocumentEvent::SetOption(VimOption::Table, Toggle::On),
        &config,
    );
    let document = Document::restore(document.snapshot());
    let (view, cx) = cx.add_window_view(|window, cx| {
        crate::theme::apply(&config, window, cx);
        // 3 行目の 2 列目（h）にカーソルがあった
        DocumentView::restored(config, document, TABLE.to_string(), 14, window, cx)
    });
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    cx.update(|window, cx| {
        view.update(cx, |view, cx| view.activate(window, cx));
        window.render_frame(cx);
    });
    assert!(view.read_with(cx, |view, _| view.shows_table()));
    assert_eq!(cursor(&view, cx), (2, 1));
    keys(cx, "x");
    assert_eq!(text(&view, cx), "a,b,c\nd,e,f\ng,,i\nj,k,l\n");
}

#[gpui_kit::test]
fn カーソルの列で並べ替える(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", "name,n\nb,10\na,9\nc,100\n", table);
    keys(cx, "jl");
    act(cx, SortAscending);
    assert_eq!(
        text(&view, cx),
        "name,n\na,9\nb,10\nc,100\n",
        "見出しの行は動かさない"
    );
    act(cx, SortDescending);
    assert_eq!(text(&view, cx), "name,n\nc,100\nb,10\na,9\n");
    keys(cx, "u");
    assert_eq!(text(&view, cx), "name,n\na,9\nb,10\nc,100\n");
}

#[gpui_kit::test]
fn 書いているセルの中を押しても書き続けられる(cx: &mut TestAppContext) {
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
fn tabで次のセルへ動く(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", TABLE, table);
    keys(cx, "<tab><tab><tab>");
    assert_eq!(cursor(&view, cx), (1, 0), "行の終わりからは次の行の先頭");
    keys(cx, "<s-tab>");
    assert_eq!(cursor(&view, cx), (0, 2));
    keys(cx, "<home><end>");
    assert_eq!(cursor(&view, cx), (0, 2));
}

#[gpui_kit::test]
fn 短い行のないセルにも書ける(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "a.csv", "a,b,c\nd\n", table);
    cx.update(|window, cx| window.double_click(cell(1, 2), cx));
    assert_eq!(draft(&view, cx).as_deref(), Some(""));
    keys(cx, "x<esc>");
    assert_eq!(text(&view, cx), "a,b,c\nd,,x\n", "間を空のセルで埋める");
}

#[gpui_kit::test]
fn 検索を続けると次のセルへ動く(cx: &mut TestAppContext) {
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
fn 見出しの行が見えなくなったら列名を見出しに出す(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "big.csv", &big(400, 6), table);
    let name = |view: &Entity<DocumentView>, cx: &mut VisualTestContext, column: usize| {
        cx.update(|window, cx| {
            window.render_frame(cx);
        });
        view.read_with(cx, |view, cx| view.grid_header_name(column, cx))
    };
    assert_eq!(name(&view, cx, 0), None, "1 行目が見えている間は番号だけ");
    keys(cx, "G");
    assert_eq!(name(&view, cx, 0).as_deref(), Some("r0-c0"));
    assert_eq!(name(&view, cx, 5).as_deref(), Some("r0-c5"));
    // 見出しの行を書き換えると、見出しも変わる
    keys(cx, ":1<enter>sid<esc>G");
    assert_eq!(name(&view, cx, 0).as_deref(), Some("id"));
    keys(cx, "gg");
    assert_eq!(name(&view, cx, 0), None);
}
