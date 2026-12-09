//! 表の右クリックメニューと、メニュー・コマンドパレット・ショートカットからの操作（[`TableOp`]）を表に当てる所
//! （並べ替え・行と列の挿入と削除・Markdown の表としてのコピー・見出しの行・絞り込み・並べ替えバー・列の幅）。

use gpui_kit::component::native_menu::NativeMenu;
use gpui_kit::{App, Pixels, Point, Window};
use zz_core::app::document::Access;
use zz_core::app::table::{Notice, Selection, TableEvent};
use zz_core::sheet::CellPos;
use zz_core::sheet::edit::{Order, Sort, SortBy};

use super::{
    Outcome, SortAToZ, SortAscending, SortDescending, SortLargestFirst, SortLongestFirst,
    SortNewestFirst, SortOldestFirst, SortShortestFirst, SortSmallestFirst, SortZToA, TableOp,
    TablePane, TablePaneEffect,
};
use crate::document_view::menu_parts::{Entry, native, sections};
use crate::i18n::t;
use crate::registry::{self, TableMenuGroup, TableMenuState};

/// 並べ替えの項目 1 つ（画面に出す名前・コマンドパレットで探すための英語の名前・アクション）。
/// 画面に出す名前は英語で持ち、出す所で `t(...)` に通す
pub type SortItem = (&'static str, &'static str, Box<dyn gpui_kit::Action>);

/// 並べ替えの項目（メニューとコマンドパレットに、この順で並べる）。`None` は区切り
pub fn sort_items() -> Vec<Option<SortItem>> {
    use {Order::Ascending as Up, Order::Descending as Down};
    fn item(by: SortBy, order: Order, action: Box<dyn gpui_kit::Action>) -> SortItem {
        let label = Sort::new(by, order).label();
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
fn sort_entries(read_only: bool) -> Vec<Entry> {
    sort_items()
        .into_iter()
        .map(|item| match item {
            Some((label, _, action)) => Entry::Item {
                label: t(label),
                action,
                disabled: read_only,
            },
            None => Entry::Separator,
        })
        .collect()
}

/// 右クリックしたときの表の様子（メニューの項目の見せ方を決める）
#[derive(Debug, Clone, Copy)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "互いに関わらない 5 つの様子で、それぞれが別の項目を選べなくする"
)]
pub(in crate::document_view) struct MenuContext {
    pub(in crate::document_view) read_only: bool,
    /// 絞り込んでいるか
    pub(in crate::document_view) filtering: bool,
    /// カーソルの行が見出しの行か
    pub(in crate::document_view) on_header_row: bool,
    pub(in crate::document_view) has_header_row: bool,
    /// 列を固定しているか
    pub(in crate::document_view) has_frozen_columns: bool,
}

impl MenuContext {
    /// 表に `state` と書いた項目を選べなくするか（もうそうなっている項目は選べなくして、今の扱いが分かるようにする）
    fn disables(self, state: TableMenuState) -> bool {
        match state {
            TableMenuState::Plain => false,
            TableMenuState::DisabledWhenReadOnly => self.read_only,
            TableMenuState::DisabledWithoutFilter => !self.filtering,
            TableMenuState::DisabledOnHeaderRow => self.on_header_row,
            TableMenuState::DisabledWithoutHeaderRow => !self.has_header_row,
            TableMenuState::DisabledWithoutFrozenColumns => !self.has_frozen_columns,
        }
    }
}

/// 右クリックメニューに出す項目の範囲（右クリックした所に何があるかで決まる）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::document_view) enum MenuScope {
    /// セル・行番号・列の名前: すべての項目
    Cell,
    /// 行はあるがセルのない所（最後の列より右）: 行に当てる項目と、セルによらない項目
    Row,
    /// 行もない所（最後の行より下・左上の角など）: セルによらない項目だけ
    Outside,
}

impl MenuScope {
    /// `group` の項目が当たるもの（セル・行・表）。右クリックした所にそれがなければ出さない
    fn of(group: TableMenuGroup) -> Self {
        match group {
            TableMenuGroup::Copy
            | TableMenuGroup::CopyAs
            | TableMenuGroup::Paste
            | TableMenuGroup::Columns
            | TableMenuGroup::FilterByCell
            | TableMenuGroup::FreezeColumns => Self::Cell,
            TableMenuGroup::Rows | TableMenuGroup::HeaderRow => Self::Row,
            TableMenuGroup::Sort
            | TableMenuGroup::Filter
            | TableMenuGroup::NoHeaderRow
            | TableMenuGroup::UnfreezeColumns
            | TableMenuGroup::View
            | TableMenuGroup::Palette => Self::Outside,
        }
    }

    /// `needs`（項目が当たるもの）がこの範囲にあるか
    fn has(self, needs: Self) -> bool {
        match self {
            Self::Cell => true,
            Self::Row => needs != Self::Cell,
            Self::Outside => needs == Self::Outside,
        }
    }
}

/// 表の右クリックメニューの並び: まとまりの順に、間に区切りを入れ、まとまりの中はコマンドの表の順。
/// 並べ替えの区画の頭に「この列で並べ替え」（値の一覧から作る入れ子のメニュー）を置く。
/// `scope` にないもの（セルのない所ではセル・列に当てる項目）は出さず、空になったまとまりは区切りごと除く
pub(in crate::document_view) fn table_menu(clicked: MenuContext, scope: MenuScope) -> Vec<Entry> {
    let commands = registry::commands();
    let group = |group| -> Vec<Entry> {
        if !scope.has(MenuScope::of(group)) {
            return Vec::new();
        }
        commands
            .iter()
            .filter_map(|command| {
                let place = command
                    .table_menu
                    .as_ref()
                    .filter(|place| place.group == group)?;
                Some(Entry::Item {
                    label: t(place.label),
                    action: command.action.boxed_clone(),
                    disabled: clicked.disables(place.state),
                })
            })
            .collect()
    };
    let joined = |groups: &[TableMenuGroup]| -> Vec<Entry> {
        groups.iter().flat_map(|&each| group(each)).collect()
    };
    let sort_by_column = (scope == MenuScope::Cell).then(|| Entry::Submenu {
        label: t("Sort by This Column"),
        entries: sort_entries(clicked.read_only),
    });
    sections([
        joined(&[
            TableMenuGroup::Copy,
            TableMenuGroup::CopyAs,
            TableMenuGroup::Paste,
        ]),
        group(TableMenuGroup::Rows),
        group(TableMenuGroup::Columns),
        sort_by_column
            .into_iter()
            .chain(group(TableMenuGroup::Sort))
            .collect(),
        joined(&[TableMenuGroup::FilterByCell, TableMenuGroup::Filter]),
        joined(&[TableMenuGroup::HeaderRow, TableMenuGroup::NoHeaderRow]),
        joined(&[
            TableMenuGroup::FreezeColumns,
            TableMenuGroup::UnfreezeColumns,
        ]),
        group(TableMenuGroup::View),
        group(TableMenuGroup::Palette),
    ])
}

/// 右クリックした場所
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum MenuTarget {
    Cell(CellPos),
    Row(usize),
    Column(usize),
    /// 行の、最後の列より右（セルのない所。固定した見出しの行でも）
    RowEnd(usize),
    /// 行のない所（最後の行より下・左上の角・列の名前の段の、最後の列より右）
    Table,
}

impl MenuTarget {
    /// 選んでいる範囲の中を右クリックしたか（中なら、選択はそのままにしてメニューを出す）。
    /// 行番号・行のセルのない所・列の名前は、選択の色で塗るときと同じく、行ごと・列ごとに選んでいるときと、
    /// すべてを選んでいるときだけ中とみなす（[`Selection::includes_row_number`]）
    fn is_inside(self, selection: Option<Selection>) -> bool {
        selection.is_some_and(|selection| match self {
            Self::Cell(pos) => selection.rect.contains(pos),
            Self::Row(row) | Self::RowEnd(row) => selection.includes_row_number(row),
            Self::Column(column) => selection.includes_column_label(column),
            Self::Table => true,
        })
    }

    /// 選んでいる範囲の外を右クリックしたときに、その場所を選ぶための出来事（行のない所では選び直さない）
    fn press(self) -> Option<TableEvent<'static>> {
        match self {
            Self::Cell(pos) => Some(TableEvent::Pressed { pos, extend: false }),
            Self::Row(row) | Self::RowEnd(row) => {
                Some(TableEvent::RowPressed { row, extend: false })
            }
            Self::Column(column) => Some(TableEvent::ColumnPressed {
                column,
                extend: false,
            }),
            Self::Table => None,
        }
    }

    /// 右クリックメニューに出す項目の範囲
    fn scope(self) -> MenuScope {
        match self {
            Self::Cell(_) | Self::Row(_) | Self::Column(_) => MenuScope::Cell,
            Self::RowEnd(_) => MenuScope::Row,
            Self::Table => MenuScope::Outside,
        }
    }
}

impl TablePane {
    /// メニュー・コマンドパレット・ショートカットからの操作を当てて、タブの画面に頼むことを返す
    pub(super) fn run(&mut self, op: TableOp, window: &mut Window, cx: &mut App) -> Outcome {
        match op {
            TableOp::OpenFilter => {
                self.open_filter(window, cx);
                Outcome::default()
            }
            TableOp::ClearFilter => self.clear_filter(window, cx),
            TableOp::FilterByCellValue => self.filter_by_cell(window, cx),
            TableOp::OpenSort => self.open_sort(window, cx),
            TableOp::CloseSort => self.close_sort(cx),
            // テキストを変えないので、読み取り専用のタブでも使える
            TableOp::CopyAsMarkdown => self.handled(TableEvent::CopyMarkdown, window, cx),
            TableOp::UseThisRowAsHeader => {
                let row = self.table.cursor().row;
                self.set_header_row(Some(row), window, cx)
            }
            TableOp::NoHeaderRow => self.set_header_row(None, window, cx),
            TableOp::FreezeColumns => self.freeze_columns(cx),
            TableOp::UnfreezeColumns => self.set_frozen_columns(0, cx),
            TableOp::FitColumnWidths => {
                self.fit_column_widths(cx);
                Outcome::default()
            }
            TableOp::ResetColumnWidths => {
                self.reset_column_widths(cx);
                Outcome::default()
            }
            TableOp::Do(action) => self.handled(TableEvent::Do(action), window, cx),
            TableOp::Clip(clip) => self.clip(clip, window, cx),
        }
    }

    /// 見出しの行を決める（`None` は見出しなし）。テキストは変えないので、読み取り専用のタブでも使える。
    /// 固定する行と、並べ替えで動かさない行が変わる（絞り込みや並べ替えの列は、見出しでなく表の上の英字で指す）
    fn set_header_row(&mut self, row: Option<usize>, window: &mut Window, cx: &mut App) -> Outcome {
        // 付帯情報に入れるのはタブの画面（先に当てる）。表の写しはここで入れ直す（見せる行も決め直す。
        // 固定した行は絞り込んでも見せる）
        let mut outcome = Outcome::from(TablePaneEffect::SetHeaderRow(row));
        self.set_document(self.access, row, self.frozen_columns, cx);
        // そのあとで、カーソルを見える行に合わせる
        outcome.extend(self.handled(TableEvent::Filtered, window, cx));
        outcome
    }

    /// 左の列からカーソルの列までを固定する。テキストは変えないので、読み取り専用のタブでも使える。
    /// 固定する列（と行番号の列）の幅の合計が表の幅より広ければ、固定せずに知らせる（スクロールする所が残らない）。
    /// 固定したあとでウインドウを狭めたり列を広げたりしたときは、そのままにする
    fn freeze_columns(&mut self, cx: &mut App) -> Outcome {
        let count = self.table.cursor().column + 1;
        let width = self.data_table.read(cx).delegate().frozen_width(count);
        let table = self.area.get().size.width;
        if width >= table {
            log::debug!(
                "table.freeze_refused columns={count} width={} table_width={}",
                crate::logger::value(width),
                crate::logger::value(table)
            );
            return Outcome::from(TablePaneEffect::Notify(Notice::FrozenColumnsTooWide));
        }
        self.set_frozen_columns(count, cx)
    }

    /// 左から固定する列の数を変える（0 は固定しない）。付帯情報に入れるのはタブの画面、表の写しはここで入れ直す
    fn set_frozen_columns(&mut self, count: usize, cx: &mut App) -> Outcome {
        log::debug!("table.frozen columns={count}");
        self.set_document(self.access, self.header_row, count, cx);
        // 横にスクロールする所は、固定した列のすぐ右の列から見せる（前に右へスクロールしていた分のまま、
        // 間の列が隠れないように）。カーソルがスクロールする所にあれば、そのあとで見える所まで動かす
        self.data_table
            .update(cx, |data_table, cx| data_table.scroll_to_col(count + 1, cx));
        self.reveal_cursor(false, true, cx);
        Outcome::from(TablePaneEffect::FreezeColumns(count))
    }

    /// 右クリックした: 選んでいる範囲の外なら、その場所（セル・行・列）を選んでから、
    /// 表の右クリックメニュー（[`Self::context_menu`]）を出してもらう
    pub(super) fn right_clicked(
        &mut self,
        target: MenuTarget,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) -> Outcome {
        // 受けたので、セルのない所のメニューは出さない
        self.right_press = None;
        let mut outcome = Outcome::default();
        if let Some(press) = target
            .press()
            .filter(|_| !target.is_inside(self.table.selection(&self.data.sheet)))
        {
            outcome.extend(self.handled(press, window, cx));
        }
        outcome.push(TablePaneEffect::Refocus);
        outcome.push(TablePaneEffect::ContextMenu(position, target.scope()));
        outcome
    }

    /// 表の右クリックメニュー（`scope` は出す項目の範囲）。項目は Action で、フォーカスのあるタブの画面に届く
    /// （押せるかどうかは、付帯情報の写し（読み取り専用か・見出しの行）と絞り込みで決める）
    pub(super) fn context_menu(&self, scope: MenuScope) -> NativeMenu {
        native(NativeMenu::new(), table_menu(self.clicked(), scope))
    }

    /// 右クリックしたときの表の様子
    fn clicked(&self) -> MenuContext {
        MenuContext {
            read_only: self.access == Access::ReadOnly,
            filtering: self.filter.is_filtering(),
            on_header_row: self.header_row == Some(self.table.cursor().row),
            has_header_row: self.header_row.is_some(),
            has_frozen_columns: self.frozen_columns() > 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document_view::menu_parts::tests::shown_actions;
    use zz_core::app::table::Shape;
    use zz_core::sheet::Rect;

    /// 右クリックしたときの表の様子の 32 通り（読み取り専用・絞り込み・見出しの行の上・見出しの行の有無・
    /// 列の固定の有無）
    fn every_clicked() -> Vec<MenuContext> {
        (0..32)
            .map(|bits: u8| MenuContext {
                read_only: bits & 1 != 0,
                filtering: bits & 2 != 0,
                on_header_row: bits & 4 != 0,
                has_header_row: bits & 8 != 0,
                has_frozen_columns: bits & 16 != 0,
            })
            .collect()
    }

    /// 項目を選べるかは、表に書いた見せ方と右クリックしたときの表の様子で決まる
    #[test]
    fn disabled_items_follow_the_clicked_table() {
        let states = [
            TableMenuState::Plain,
            TableMenuState::DisabledWhenReadOnly,
            TableMenuState::DisabledWithoutFilter,
            TableMenuState::DisabledOnHeaderRow,
            TableMenuState::DisabledWithoutHeaderRow,
            TableMenuState::DisabledWithoutFrozenColumns,
        ];
        let clicked =
            |read_only, filtering, on_header_row, has_header_row, has_frozen_columns| MenuContext {
                read_only,
                filtering,
                on_header_row,
                has_header_row,
                has_frozen_columns,
            };
        let disables = |clicked: MenuContext| states.map(|state| clicked.disables(state));
        // 書き換えられて、絞り込んでいて、列を固定していて、見出しの行のほかを右クリックした: どれも選べる
        assert_eq!(
            disables(clicked(false, true, false, true, true)),
            [false; 6]
        );
        assert_eq!(
            disables(clicked(true, true, false, true, true)),
            [false, true, false, false, false, false]
        );
        assert_eq!(
            disables(clicked(false, false, false, true, true)),
            [false, false, true, false, false, false]
        );
        assert_eq!(
            disables(clicked(false, true, true, true, true)),
            [false, false, false, true, false, false]
        );
        assert_eq!(
            disables(clicked(false, true, false, false, true)),
            [false, false, false, false, true, false]
        );
        assert_eq!(
            disables(clicked(false, true, false, true, false)),
            [false, false, false, false, false, true]
        );
    }

    /// コマンドの表で表のセルのメニューに置くとしたものは、どの様子でもちょうど 1 回出る。区切りは項目の間だけで、
    /// 同じ名前の項目が 2 つない（まとまりを足したのに [`table_menu`] に並べ忘れると見つかる）
    #[test]
    fn every_command_for_the_table_menu_is_placed_once_between_separators() {
        let mut placed: Vec<&str> = registry::commands()
            .iter()
            .filter(|command| command.table_menu.is_some())
            .map(|command| command.action.name())
            .collect();
        placed.sort_unstable();
        for clicked in every_clicked() {
            assert_eq!(
                shown_actions(&table_menu(clicked, MenuScope::Cell)),
                placed,
                "{clicked:?}"
            );
        }
    }

    /// セルのない所のメニューは、そこにあるものに当たる項目だけを、区切りを余らせずに並べる。行のセルのない所
    /// （最後の列より右）は行に当てる項目とセルによらない項目、行もない所はセルによらない項目だけ
    /// （セルの値・セルの選択・列に当てる項目（ここまでの列を固定も）と「この列で並べ替え」は出さない）
    #[test]
    fn menus_without_a_cell_show_only_what_applies_there() {
        use crate::actions::{
            ClearFilter, DeleteRows, InsertRowAbove, InsertRowBelow, NoHeaderRow, OpenFilter,
            OpenSort, ToggleCommandPalette, ToggleTable, UnfreezeColumns, UseThisRowAsHeader,
        };
        let names = |actions: &[&dyn gpui_kit::Action]| -> Vec<&'static str> {
            let mut names: Vec<&str> = actions.iter().map(|action| action.name()).collect();
            names.sort_unstable();
            names
        };
        let table: [&dyn gpui_kit::Action; 7] = [
            &OpenSort,
            &OpenFilter,
            &ClearFilter,
            &NoHeaderRow,
            &UnfreezeColumns,
            &ToggleTable,
            &ToggleCommandPalette,
        ];
        let row: Vec<&dyn gpui_kit::Action> = [
            &InsertRowAbove as &dyn gpui_kit::Action,
            &InsertRowBelow,
            &DeleteRows,
            &UseThisRowAsHeader,
        ]
        .into_iter()
        .chain(table)
        .collect();
        for clicked in every_clicked() {
            for (scope, expected) in [
                (MenuScope::Row, names(&row)),
                (MenuScope::Outside, names(&table)),
            ] {
                let entries = table_menu(clicked, scope);
                assert_eq!(shown_actions(&entries), expected, "{scope:?} {clicked:?}");
                assert!(
                    !entries
                        .iter()
                        .any(|entry| matches!(entry, Entry::Submenu { .. })),
                    "{scope:?}"
                );
            }
        }
    }

    /// 「この列で並べ替え」の中身は並べ替えの項目（[`sort_items`]）と同じ並びで、読み取り専用のタブでは選べない
    #[test]
    fn the_sort_submenu_lists_every_sort_item() {
        for clicked in every_clicked() {
            // 項目は Action の名前と選べないか、区切りは `None`
            let expected: Vec<Option<(&str, bool)>> = sort_items()
                .into_iter()
                .map(|item| item.map(|(_, _, action)| (action.name(), clicked.read_only)))
                .collect();
            // 入れ子の中の入れ子は名前で出す（Action の名前と違うので、食い違いとして見える）
            let submenus: Vec<Vec<Option<(&str, bool)>>> = table_menu(clicked, MenuScope::Cell)
                .iter()
                .filter_map(|entry| match entry {
                    Entry::Submenu { entries, .. } => Some(
                        entries
                            .iter()
                            .map(|entry| match entry {
                                Entry::Item {
                                    action, disabled, ..
                                } => Some((action.name(), *disabled)),
                                Entry::Submenu { label, .. } => Some((*label, false)),
                                Entry::Separator => None,
                            })
                            .collect(),
                    ),
                    _ => None,
                })
                .collect();
            assert_eq!(submenus, [expected], "{clicked:?}");
        }
    }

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
    fn column_label_is_inside_only_when_columns_are_selected() {
        let columns = Some(selection(Shape::Columns, (0, 1), (3, 2)));
        assert!(MenuTarget::Column(1).is_inside(columns));
        assert!(!MenuTarget::Column(0).is_inside(columns));
        let rows = Some(selection(Shape::Rows, (0, 1), (3, 2)));
        assert!(!MenuTarget::Column(1).is_inside(rows));
    }

    /// すべてを選んでいるときは、行番号・行の右・列の名前も選択の中（選択の色で塗っているので、選び直さない）
    #[test]
    fn everything_is_inside_when_all_is_selected() {
        let all = Some(selection(Shape::All, (0, 0), (3, 2)));
        for target in [
            MenuTarget::Row(2),
            MenuTarget::RowEnd(0),
            MenuTarget::Column(1),
            MenuTarget::Cell(CellPos::new(3, 2)),
        ] {
            assert!(target.is_inside(all), "{target:?}");
        }
    }
}
