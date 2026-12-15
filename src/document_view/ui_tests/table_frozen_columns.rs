//! 表の左の列の固定: 「ここまでの列を固定」（左の列からカーソルの列まで）と「列の固定をやめる」
//! （パレットと右クリックメニューのアクション）。
//!
//! 固定した列は、行番号の列の右に並べたまま横にスクロールしない。カーソルが固定した列に入っても横には
//! スクロールしない。固定する列の幅の合計が表の幅より広ければ、固定せずに知らせる。テキストは変えないので、
//! 読み取り専用のタブでも使え、保存の印も付かない。固定した列の数はタブごとに覚え、セッションから戻しても残る。
//!
//! 右クリックメニューは OS のもので、画面を出さないテストでは開けない。選んだ項目のアクションはフォーカスの
//! ある所へ送られるので、同じアクションを送って確かめる。

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Entity, Pixels, TestAppContext, VisualTestContext};
use zz_core::config::AppConfig;

use super::super::DocumentView;
use super::{big, cell, cursor, message, open, open_restored, shows, table, text};
use crate::actions::{FreezeColumns, OpenFind, ToggleReadOnly, UnfreezeColumns};
use crate::table_pane::{TableOwner as _, TablePane};
use crate::test_support::{act, keys, render};

/// 固定する列の数（付帯情報）と、表が固定して描いている列の数
fn frozen(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> (usize, usize) {
    view.read_with(cx, |view, cx| {
        (
            view.document.frozen_columns(),
            view.table()
                .map_or(0, |pane| pane.read(cx).drawn_frozen_columns(cx)),
        )
    })
}

/// セルの左の端（描いていなければ `None`）
fn left(cx: &mut VisualTestContext, row: usize, column: usize) -> Option<Pixels> {
    cx.update(|window, cx| {
        window.render_frame(cx);
        window
            .try_find(cell(row, column))
            .map(|cell| cell.bounds().origin.x)
    })
}

fn unsaved(view: &Entity<DocumentView>, cx: &mut VisualTestContext) -> bool {
    view.read_with(cx, |view, _| view.has_unsaved_changes())
}

#[gpui_kit::test]
fn frozen_columns_stay_in_place_while_the_others_scroll(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "big.csv", &big(30, 40), table);
    let original = text(&view, cx);
    keys(cx, "jl");
    act(cx, FreezeColumns);
    assert_eq!(frozen(&view, cx), (2, 2), "A 列と、カーソルのある B 列まで");
    assert_eq!(message(&view, cx).0, "");
    let before = (left(cx, 1, 0), left(cx, 1, 1));
    // 行の終わりへ: 右へスクロールしても、固定した 2 列は同じ所に見えている
    keys(cx, "$");
    assert_eq!(cursor(&view, cx), (1, 39));
    assert!(shows(cx, 1, 39));
    assert!(shows(cx, 1, 0) && shows(cx, 1, 1));
    assert_eq!((left(cx, 1, 0), left(cx, 1, 1)), before);
    assert!(
        !shows(cx, 1, 2),
        "固定した列のすぐ右の列はスクロールして隠れた"
    );
    // 固定した列へ戻っても、横にはスクロールしない（いつも見えている）
    keys(cx, "0");
    assert_eq!(cursor(&view, cx), (1, 0));
    assert!(shows(cx, 1, 39));
    // テキストは変えていない
    assert_eq!(text(&view, cx), original);
    assert!(!unsaved(&view, cx));
}

#[gpui_kit::test]
fn freezing_columns_wider_than_the_table_is_refused_with_a_notice(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "big.csv", &big(5, 40), table);
    keys(cx, "$");
    act(cx, FreezeColumns);
    assert_eq!(frozen(&view, cx), (0, 0));
    assert_eq!(
        message(&view, cx),
        (
            "Cannot freeze: the columns up to here are wider than the table".to_string(),
            true
        )
    );
}

#[gpui_kit::test]
fn unfreezing_lets_every_column_scroll_again_even_on_a_read_only_tab(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "big.csv", &big(30, 40), table);
    act(cx, ToggleReadOnly);
    keys(cx, "jl");
    act(cx, FreezeColumns);
    assert_eq!(
        frozen(&view, cx),
        (2, 2),
        "読み取り専用のタブでも固定できる"
    );
    assert_eq!(message(&view, cx).0, "");
    keys(cx, "$");
    act(cx, UnfreezeColumns);
    assert_eq!(frozen(&view, cx), (0, 0));
    // カーソルは見えたまま、左の列はスクロールして隠れる
    assert!(shows(cx, 1, 39));
    assert!(!shows(cx, 1, 0));
    // もう一度送っても同じ（冪等）
    act(cx, UnfreezeColumns);
    assert_eq!(frozen(&view, cx), (0, 0));
    assert!(!unsaved(&view, cx));
}

/// 検索の一致は、スクロールしても見えている固定した列のセルにも塗る（求めるのは見えている所の前後 1 画面分
/// なので、それより遠くまで右へスクロールした広い表で確かめる）
#[gpui_kit::test]
fn search_colors_frozen_cells_while_scrolled(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "big.csv", &big(30, 120), table);
    act(cx, FreezeColumns);
    keys(cx, "$");
    act(cx, OpenFind);
    keys(cx, "r5-c0");
    render(cx);
    let (_, columns) = super::read_table(&view, cx, TablePane::visible).unwrap_or_default();
    assert!(columns.start > 2 * columns.len(), "{columns:?}");
    let cells = super::read_table(&view, cx, TablePane::found_cells).unwrap_or_default();
    assert!(
        cells
            .iter()
            .any(|&(row, column, _)| (row, column) == (5, 0)),
        "{cells:?}"
    );
}

/// 表にして `count` 列を固定していたタブの付帯情報
fn frozen_table(count: usize) -> zz_core::app::document::Snapshot {
    use zz_core::app::document::{Document, DocumentEvent};
    use zz_core::vim::{Toggle, VimOption};

    let config = AppConfig::default();
    let mut document = Document::untitled();
    let csv = crate::languages::current().by_name("CSV").unwrap();
    document.handle(DocumentEvent::SetLanguage(csv), &config);
    document.handle(
        DocumentEvent::SetOption(VimOption::Table, Toggle::On),
        &config,
    );
    document.handle(DocumentEvent::FreezeColumns(count), &config);
    document.snapshot()
}

/// セッションから戻したタブでも固定したまま
#[gpui_kit::test]
fn restored_tabs_keep_their_frozen_columns(cx: &mut TestAppContext) {
    let (view, cx) = open_restored(cx, frozen_table(1), &big(30, 40), 0);
    assert_eq!(frozen(&view, cx), (1, 1));
    keys(cx, "$");
    assert!(shows(cx, 0, 0));
}

/// 表の列より多い数なら、表の列までを固定して描く（覚えている数は変えない）
#[gpui_kit::test]
fn frozen_columns_beyond_the_table_freeze_every_column(cx: &mut TestAppContext) {
    let (view, cx) = open_restored(cx, frozen_table(9), "a,b\nc,d\n", 0);
    assert_eq!(frozen(&view, cx), (9, 2));
    assert!(shows(cx, 1, 1));
}
