//! 表の右クリックメニューと、メニュー・コマンドパレットから呼ぶアクション（並べ替え・行と列の挿入と削除・
//! Markdown の表としてのコピー・見出しの行）。

use gpui_kit::base::input::{Copy, Cut, Paste};
use gpui_kit::component::native_menu::NativeMenu;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{Context, Div, InteractiveElement as _, Pixels, Point, Window};
use zz_core::app::document::{Access, DocumentEvent};
use zz_core::app::grid::{Action as GridAction, Event as GridEvent, Selection, Shape};
use zz_core::sheet::CellPos;
use zz_core::sheet::edit::{Order, Sort, SortBy};
use zz_core::vim::{Toggle, VimOption};

use super::{
    CopyAsMarkdown, DeleteColumns, DeleteRows, DocumentView, FilterByCell, GridPane, HideFilter,
    InsertColumnLeft, InsertColumnRight, InsertRowAbove, InsertRowBelow, NoHeaderRow, ShowFilter,
    ShowSort, SortAToZ, SortAscending, SortDescending, SortLargestFirst, SortLongestFirst,
    SortNewestFirst, SortOldestFirst, SortShortestFirst, SortSmallestFirst, SortZToA, ToggleTable,
    UseRowAsHeader,
};
use crate::document_view::messages::Severity;
use crate::i18n::t;

/// 並べ替えの項目 1 つ（画面に出す名前・コマンドパレットで探すための英語の名前・アクション）。
/// 画面に出す名前は英語で持ち、出す所で `t(...)` に通す
pub type SortItem = (&'static str, &'static str, Box<dyn gpui_kit::Action>);

/// 並べ方の名前（英語。出す所で訳す）。メニュー・コマンドパレット・並べ替えたあとの知らせが、ここの言葉を使う
pub fn sort_label(sort: Sort) -> &'static str {
    use {Order::Ascending as Up, Order::Descending as Down};
    match (sort.by, sort.order) {
        (SortBy::Auto, Up) => zz_core::text!("Ascending"),
        (SortBy::Auto, Down) => zz_core::text!("Descending"),
        (SortBy::Text, Up) => zz_core::text!("A to Z"),
        (SortBy::Text, Down) => zz_core::text!("Z to A"),
        (SortBy::Number, Up) => zz_core::text!("Smallest First"),
        (SortBy::Number, Down) => zz_core::text!("Largest First"),
        (SortBy::Date, Up) => zz_core::text!("Oldest First"),
        (SortBy::Date, Down) => zz_core::text!("Newest First"),
        (SortBy::Length, Up) => zz_core::text!("Shortest First"),
        (SortBy::Length, Down) => zz_core::text!("Longest First"),
    }
}

/// 並べ替えの項目（メニューとコマンドパレットに、この順で並べる）。`None` は区切り
pub fn sort_items() -> Vec<Option<SortItem>> {
    use {Order::Ascending as Up, Order::Descending as Down};
    fn item(by: SortBy, order: Order, action: Box<dyn gpui_kit::Action>) -> SortItem {
        let label = sort_label(Sort::new(by, order));
        (label, label, action)
    }
    vec![
        Some(item(SortBy::Auto, Up, Box::new(SortAscending))),
        Some(item(SortBy::Auto, Down, Box::new(SortDescending))),
        None,
        Some(item(SortBy::Text, Up, Box::new(SortAToZ))),
        Some(item(SortBy::Text, Down, Box::new(SortZToA))),
        Some(item(SortBy::Number, Up, Box::new(SortSmallestFirst))),
        Some(item(SortBy::Number, Down, Box::new(SortLargestFirst))),
        Some(item(SortBy::Date, Up, Box::new(SortOldestFirst))),
        Some(item(SortBy::Date, Down, Box::new(SortNewestFirst))),
        Some(item(SortBy::Length, Up, Box::new(SortShortestFirst))),
        Some(item(SortBy::Length, Down, Box::new(SortLongestFirst))),
    ]
}

/// 右クリックメニューの「この列で並べ替え」の中身
fn sort_menu(read_only: bool) -> NativeMenu {
    sort_items()
        .into_iter()
        .fold(NativeMenu::new(), |menu, item| match item {
            Some((label, _, action)) => menu.menu_with_disabled(t(label), read_only, action),
            None => menu.separator(),
        })
}

/// 右クリックした場所
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum MenuTarget {
    Cell(CellPos),
    Row(usize),
    Column(usize),
}

impl MenuTarget {
    /// 選んでいる範囲の中を右クリックしたか（中なら、選択はそのままにしてメニューを出す）。
    /// 行番号・列の見出しは、行ごと・列ごとに選んでいるときだけ中とみなす
    fn is_inside(self, selection: Option<Selection>) -> bool {
        selection.is_some_and(|selection| {
            let Selection { rect, shape } = selection;
            match self {
                Self::Cell(pos) => rect.contains(pos),
                Self::Row(row) => shape == Shape::Rows && rect.rows().contains(&row),
                Self::Column(column) => shape == Shape::Columns && rect.columns().contains(&column),
            }
        })
    }

    /// 選んでいる範囲の外を右クリックしたときに、その場所を選ぶための出来事
    fn press(self) -> GridEvent<'static> {
        match self {
            Self::Cell(pos) => GridEvent::Pressed { pos, extend: false },
            Self::Row(row) => GridEvent::RowPressed { row, extend: false },
            Self::Column(column) => GridEvent::ColumnPressed {
                column,
                extend: false,
            },
        }
    }
}

impl GridPane {
    /// 表の右クリックメニュー。項目は Action で、フォーカスのあるタブの画面に届く
    /// （`read_only` は読み取り専用のタブか、`header` は付帯情報の見出しの行）
    fn context_menu(&self, read_only: bool, header: Option<usize>) -> NativeMenu {
        let unfiltered = !self.filter.is_filtering();
        let cursor_row = self.grid.cursor().row;
        NativeMenu::new()
            .menu_with_disabled(t("Cut"), read_only, Box::new(Cut))
            .menu(t("Copy"), Box::new(Copy))
            .menu(t("Copy as Markdown"), Box::new(CopyAsMarkdown))
            .menu_with_disabled(t("Paste"), read_only, Box::new(Paste))
            .separator()
            .menu_with_disabled(t("Insert Row Above"), read_only, Box::new(InsertRowAbove))
            .menu_with_disabled(t("Insert Row Below"), read_only, Box::new(InsertRowBelow))
            .menu_with_disabled(t("Delete Rows"), read_only, Box::new(DeleteRows))
            .separator()
            .menu_with_disabled(
                t("Insert Column Left"),
                read_only,
                Box::new(InsertColumnLeft),
            )
            .menu_with_disabled(
                t("Insert Column Right"),
                read_only,
                Box::new(InsertColumnRight),
            )
            .menu_with_disabled(t("Delete Columns"), read_only, Box::new(DeleteColumns))
            .separator()
            .submenu(t("Sort by This Column"), sort_menu(read_only))
            .menu_with_disabled(t("Sort…"), read_only, Box::new(ShowSort))
            .separator()
            .menu(t("Filter by This Cell's Value"), Box::new(FilterByCell))
            .menu(t("Filter…"), Box::new(ShowFilter))
            .menu_with_disabled(t("Clear Filter"), unfiltered, Box::new(HideFilter))
            .separator()
            // もうそうなっている項目は押せなくして、今の扱いが分かるようにする
            .menu_with_disabled(
                t("Use This Row as Header"),
                header == Some(cursor_row),
                Box::new(UseRowAsHeader),
            )
            .menu_with_disabled(t("No Header Row"), header.is_none(), Box::new(NoHeaderRow))
            .separator()
            .menu(t("Show as Colored Text"), Box::new(ToggleTable))
    }
}

impl DocumentView {
    /// 表表示でしか使えない操作を、テキスト表示で呼んだ
    pub(super) fn notify_table_only(&mut self, cx: &mut Context<Self>) {
        self.notify_message(t("Only available in the table view"), Severity::Error);
        cx.notify();
    }

    /// 右クリックした: 選んでいる範囲の外なら、その場所（セル・行・列）を選んでから、
    /// 表の右クリックメニュー（[`GridPane::context_menu`]）を出す
    pub(super) fn grid_context_menu(
        &mut self,
        target: MenuTarget,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(pane) = self.body.table() else {
            return;
        };
        if !target.is_inside(pane.grid.selection(&pane.data.sheet)) {
            self.table_event(target.press(), window, cx);
        }
        self.sync_focus(window, cx);
        let read_only = self.document.access() == Access::ReadOnly;
        let header = self.document.csv_header_line();
        // 選ぶ（`grid_event`）だけでは表は閉じないので、ここでも表表示のまま
        let Some(pane) = self.body.table() else {
            return;
        };
        pane.context_menu(read_only, header)
            .show(position, window, cx);
    }

    /// 表で見せるか、テキストで見せるかを切り替える
    fn toggle_table(&mut self, _: &ToggleTable, window: &mut Window, cx: &mut Context<Self>) {
        if self.document.language().delimiter().is_none() {
            self.notify_message(t("Only CSV / TSV can be shown as a table"), Severity::Error);
            cx.notify();
            return;
        }
        self.send_document(
            DocumentEvent::SetOption(VimOption::Table, Toggle::Flip),
            window,
            cx,
        );
    }

    /// 行・列の挿入と削除（メニューとコマンドパレットから）
    fn grid_do(&mut self, action: GridAction, window: &mut Window, cx: &mut Context<Self>) {
        if self.body.table().is_none() {
            self.notify_table_only(cx);
            return;
        }
        self.table_event(GridEvent::Do(action), window, cx);
    }

    /// 選んでいる範囲（1 セルだけなら表のすべて）を、Markdown の表としてコピーする。
    /// テキストを変えないので、読み取り専用のタブでも使える
    fn copy_as_markdown(
        &mut self,
        _: &CopyAsMarkdown,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.body.table().is_none() {
            self.notify_table_only(cx);
            return;
        }
        self.table_event(GridEvent::CopyMarkdown, window, cx);
    }

    /// 見出しの行を決める（`None` は見出しなし）。テキストは変えないので、読み取り専用のタブでも使える。
    /// 固定する行と、並べ替えで動かさない行・絞り込みや並べ替えで列を名前で指すときの名前が変わる
    fn set_header_row(&mut self, line: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        if self.body.table().is_none() {
            self.notify_table_only(cx);
            return;
        }
        // 付帯情報を変えると、表の写しも入れ直す（`sync_table`。見せる行も決め直す。固定した行は絞り込んでも見せる）。
        // そのあとで、カーソルを見える行に合わせる
        self.send_document(DocumentEvent::SetCsvHeaderLine(line), window, cx);
        self.table_event(GridEvent::Filtered, window, cx);
    }

    /// カーソルのある行を見出しの行にする
    fn use_row_as_header(
        &mut self,
        _: &UseRowAsHeader,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let row = self.body.table().map_or(0, |pane| pane.grid.cursor().row);
        self.set_header_row(Some(row), window, cx);
    }

    /// 表のアクションを受ける（画面のいちばん外側の要素に付ける）
    pub(in crate::document_view) fn with_grid_actions(element: Div, cx: &mut Context<Self>) -> Div {
        element
            .on_action(cx.listener(Self::toggle_table))
            .on_action(cx.listener(Self::show_filter))
            .on_action(cx.listener(Self::hide_filter))
            .on_action(cx.listener(Self::filter_by_cell))
            .on_action(cx.listener(Self::show_sort))
            .on_action(cx.listener(Self::hide_sort))
            .on_action(cx.listener(Self::copy_as_markdown))
            .on_action(cx.listener(Self::use_row_as_header))
            .on_action(cx.listener(Self::fit_column_widths))
            .on_action(cx.listener(Self::reset_column_widths))
            .on_action(cx.listener(|this, _: &NoHeaderRow, window, cx| {
                this.set_header_row(None, window, cx);
            }))
            .on_action(cx.listener(|this, _: &InsertRowAbove, window, cx| {
                this.grid_do(GridAction::InsertRowAbove, window, cx);
            }))
            .on_action(cx.listener(|this, _: &InsertRowBelow, window, cx| {
                this.grid_do(GridAction::InsertRowBelow, window, cx);
            }))
            .on_action(cx.listener(|this, _: &DeleteRows, window, cx| {
                this.grid_do(GridAction::DeleteRows, window, cx);
            }))
            .on_action(cx.listener(|this, _: &InsertColumnLeft, window, cx| {
                this.grid_do(GridAction::InsertColumnLeft, window, cx);
            }))
            .on_action(cx.listener(|this, _: &InsertColumnRight, window, cx| {
                this.grid_do(GridAction::InsertColumnRight, window, cx);
            }))
            .on_action(cx.listener(|this, _: &DeleteColumns, window, cx| {
                this.grid_do(GridAction::DeleteColumns, window, cx);
            }))
            .map(|element| Self::with_sort_actions(element, cx))
    }

    /// 並べ替えのアクションを受ける
    fn with_sort_actions(element: Div, cx: &mut Context<Self>) -> Div {
        use {Order::Ascending as Up, Order::Descending as Down};
        fn on<A: gpui_kit::Action>(
            element: Div,
            sort: Sort,
            cx: &mut Context<DocumentView>,
        ) -> Div {
            element.on_action(cx.listener(move |this, _: &A, window, cx| {
                this.grid_do(GridAction::Sort(sort), window, cx);
            }))
        }
        let element = on::<SortAscending>(element, Sort::new(SortBy::Auto, Up), cx);
        let element = on::<SortDescending>(element, Sort::new(SortBy::Auto, Down), cx);
        let element = on::<SortAToZ>(element, Sort::new(SortBy::Text, Up), cx);
        let element = on::<SortZToA>(element, Sort::new(SortBy::Text, Down), cx);
        let element = on::<SortSmallestFirst>(element, Sort::new(SortBy::Number, Up), cx);
        let element = on::<SortLargestFirst>(element, Sort::new(SortBy::Number, Down), cx);
        let element = on::<SortOldestFirst>(element, Sort::new(SortBy::Date, Up), cx);
        let element = on::<SortNewestFirst>(element, Sort::new(SortBy::Date, Down), cx);
        let element = on::<SortShortestFirst>(element, Sort::new(SortBy::Length, Up), cx);
        on::<SortLongestFirst>(element, Sort::new(SortBy::Length, Down), cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zz_core::sheet::Rect;

    fn selection(shape: Shape, a: (usize, usize), b: (usize, usize)) -> Selection {
        let rect = Rect::new(CellPos::new(a.0, a.1), CellPos::new(b.0, b.1));
        Selection { rect, shape }
    }

    #[test]
    fn nothing_is_inside_without_selection() {
        assert!(!MenuTarget::Cell(CellPos::new(0, 0)).is_inside(None));
        assert!(!MenuTarget::Row(0).is_inside(None));
    }

    #[test]
    fn cell_is_inside_selected_rect() {
        let cells = Some(selection(Shape::Cells, (1, 1), (2, 3)));
        assert!(MenuTarget::Cell(CellPos::new(2, 2)).is_inside(cells));
        assert!(!MenuTarget::Cell(CellPos::new(0, 2)).is_inside(cells));
    }

    #[test]
    fn row_number_is_inside_only_when_rows_are_selected() {
        let rows = Some(selection(Shape::Rows, (1, 0), (2, 3)));
        assert!(MenuTarget::Row(2).is_inside(rows));
        assert!(!MenuTarget::Row(3).is_inside(rows));
        // セルの矩形がその行にかかっていても、行番号の右クリックでは行を選び直す
        let cells = Some(selection(Shape::Cells, (1, 0), (2, 3)));
        assert!(!MenuTarget::Row(2).is_inside(cells));
    }

    #[test]
    fn column_header_is_inside_only_when_columns_are_selected() {
        let columns = Some(selection(Shape::Columns, (0, 1), (3, 2)));
        assert!(MenuTarget::Column(1).is_inside(columns));
        assert!(!MenuTarget::Column(0).is_inside(columns));
        let rows = Some(selection(Shape::Rows, (0, 1), (3, 2)));
        assert!(!MenuTarget::Column(1).is_inside(rows));
    }
}
