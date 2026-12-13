//! パレットに並ぶコマンドを 1 つずつパレットから実行し、使用回数が 1 になることを確かめる。
//!
//! パレットで選ぶ → Action を送る → 受け口（`on_command`）が数える、の経路を、コマンドごとに 1 度ずつ通す。
//! 受け口が付いていない・送った Action が受け口まで届かない・2 か所で数える、のどれでも 1 にならない。
//! 選ぶと Action を送らずに直に走るもの（表示の切り替え・比べる）は、パレットが数える。
//! コマンドが受け口でしたことは見ない（機能ごとの `ui_tests` が見る）。
//!
//! テストはコマンドごとの `#[test]` で、[`palette_runs!`] の呼び出しがコマンドの一覧になる。コマンドの表に
//! パレットの項目を足して、ここに足し忘れると [`every_palette_command_has_a_test_or_a_reason`] が落ちる。

use std::sync::Arc;

use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::app::usage::{UsageSection, UsageTotals};
use zz_core::command::CommandId;

use super::{act, file, input, open_with, press, selected_diff, session, without_vim};
use crate::actions::{CompareWithSaved, ToggleCommandPalette};
use crate::host::memory::{MemoryHost, USAGE_TODAY};
use crate::registry;
use crate::workspace::Workspace;

/// パレットから実行する前に整えること
#[derive(Debug, Clone, Copy)]
enum Setup {
    /// 保存済みのファイルのタブ 2 つ（1 つ目を選んでいる）。文書のタブのコマンドと、どのタブでも効くコマンド
    Files,
    /// 1 つ目のタブを書き換えて、保存されているファイルと比べた差分のタブを選んでいる。差分のタブのコマンド
    Diff,
}

/// パレットの項目の名前（`分類: すること`）
fn palette_name(id: CommandId) -> &'static str {
    let name = registry::commands()
        .into_iter()
        .find(|command| command.id == id)
        .and_then(|command| command.palette)
        .map(|item| item.name);
    assert!(name.is_some(), "{} is not in the palette", id.as_str());
    name.unwrap_or_default()
}

/// `id` の使用回数（書き戻したものと、貯める所にあるものの和。表を開くコマンドは開くときに書き戻す）
fn uses(host: &MemoryHost, cx: &mut VisualTestContext, id: CommandId) -> u64 {
    let written = host.usage().count(UsageSection::App, id.as_str());
    let tallied = cx.update(|_, cx| {
        let tally = crate::usage::tally(cx);
        let Some(taken) = tally.take() else {
            return 0;
        };
        let mut totals = UsageTotals::default();
        totals.merge(&taken.delta(), USAGE_TODAY);
        tally.put_back(taken);
        totals.count(UsageSection::App, id.as_str())
    });
    written + tallied
}

/// 開いているコマンドパレットに並んでいる名前（並ぶ順）
fn listed(workspace: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<String> {
    workspace.read_with(cx, |workspace, cx| {
        workspace
            .palette_view()
            .map_or_else(Vec::new, |view| view.read(cx).command_names())
    })
}

/// `setup` を整えてから、パレットを開いて `id` の名前を打ち、その行を選んで実行すると、使用回数が 1 になる
fn runs_once_from_the_palette(cx: &mut TestAppContext, id: CommandId, setup: Setup) {
    let host = Arc::new(
        MemoryHost::default()
            .with_file("/w/a.txt", "alpha\n")
            .with_file("/w/b.txt", "beta\n"),
    );
    let tabs = session(vec![file(1, "/w/a.txt"), file(2, "/w/b.txt")], 1);
    let (workspace, cx) = open_with(cx, &host, Some(tabs), without_vim());
    match setup {
        Setup::Files => {}
        Setup::Diff => {
            input(cx, "x");
            act(cx, CompareWithSaved);
            assert!(selected_diff(&workspace, cx).is_some(), "差分のタブを選ぶ");
        }
    }
    // 下ごしらえで数えたものを捨てる
    cx.update(|_, cx| {
        crate::usage::tally(cx).take();
    });
    let name = palette_name(id);
    act(cx, ToggleCommandPalette);
    input(cx, name);
    let names = listed(&workspace, cx);
    let row = names.iter().position(|listed| listed == name);
    assert!(
        row.is_some(),
        "`{name}` is not listed ({setup:?}): {names:?}"
    );
    for _ in 0..row.unwrap_or_default() {
        press(cx, "down");
    }
    press(cx, "enter");
    assert_eq!(uses(&host, cx, id), 1, "`{name}` ({setup:?})");
}

/// コマンドごとの `#[test]` を作る（`テストの名前: コマンド in 整えること;`）。並べたコマンドは [`TESTED`] にも入る
macro_rules! palette_runs {
    ($($test:ident: $id:ident in $setup:ident;)*) => {
        /// テストのあるコマンド
        const TESTED: &[CommandId] = &[$(CommandId::$id),*];

        $(
            #[gpui_kit::test]
            fn $test(cx: &mut TestAppContext) {
                runs_once_from_the_palette(cx, CommandId::$id, Setup::$setup);
            }
        )*
    };
}

palette_runs! {
    // どのタブでも効くコマンド
    new_tab: NewTab in Files;
    open_file: OpenFile in Files;
    go_to_file: GoToFile in Files;
    search_everywhere: ToggleSearchEverywhere in Files;
    select_theme: SelectTheme in Files;
    run_setup: RunSetup in Files;
    open_settings: OpenSettings in Files;
    open_log: OpenLog in Files;
    show_keys: ShowKeys in Files;
    show_usage: ShowUsage in Files;
    record_scene: RecordScene in Files;
    stop_recording: StopRecording in Files;
    install_zz_command: InstallShellCommand in Files;
    open_themes_folder: OpenThemesFolder in Files;
    open_syntax_folder: OpenSyntaxFolder in Files;
    close_tab: CloseTab in Files;
    close_other_tabs: CloseOtherTabs in Files;
    close_tabs_to_right: CloseTabsToRight in Files;
    reopen_closed_tab: ReopenClosedTab in Files;
    next_tab: NextTab in Files;
    previous_tab: PreviousTab in Files;
    toggle_pin: TogglePin in Files;
    cycle_tab_style: CycleTabStyle in Files;
    toggle_vim: ToggleVim in Files;
    // 文書のタブ
    save: Save in Files;
    save_as: SaveAs in Files;
    save_overwriting: SaveOverwriting in Files;
    reload_file: ReloadFile in Files;
    copy_path: CopyPath in Files;
    reveal_in_file_manager: RevealInFileManager in Files;
    open_find: OpenFind in Files;
    open_replace: OpenReplace in Files;
    select_next_occurrence: SelectNextOccurrence in Files;
    revert_change: RevertChange in Files;
    edit_record_field: EditRecordField in Files;
    toggle_soft_wrap: ToggleSoftWrap in Files;
    toggle_line_numbers: ToggleLineNumbers in Files;
    toggle_invisibles: ToggleInvisibles in Files;
    toggle_highlight: ToggleHighlight in Files;
    toggle_field_masking: ToggleFieldMasking in Files;
    toggle_read_only: ToggleReadOnly in Files;
    toggle_preview: TogglePreview in Files;
    // 表表示（受け口は文書のタブのいちばん外側にあり、表表示でなくても受ける）
    toggle_table: ToggleTable in Files;
    insert_row_above: InsertRowAbove in Files;
    insert_row_below: InsertRowBelow in Files;
    delete_rows: DeleteRows in Files;
    insert_column_left: InsertColumnLeft in Files;
    insert_column_right: InsertColumnRight in Files;
    delete_columns: DeleteColumns in Files;
    open_filter: OpenFilter in Files;
    filter_by_cell_value: FilterByCellValue in Files;
    clear_filter: ClearFilter in Files;
    open_sort: OpenSort in Files;
    use_this_row_as_header: UseThisRowAsHeader in Files;
    no_header_row: NoHeaderRow in Files;
    freeze_columns: FreezeColumns in Files;
    unfreeze_columns: UnfreezeColumns in Files;
    fit_column_widths: FitColumnWidths in Files;
    reset_column_widths: ResetColumnWidths in Files;
    // 比べる
    compare_with_saved: CompareWithSaved in Files;
    compare_with_head: CompareWithHead in Files;
    compare_with_clipboard: CompareWithClipboard in Files;
    compare_with_file: CompareWithFile in Files;
    // 差分のタブ
    toggle_diff_layout: ToggleDiffLayout in Diff;
    toggle_diff_scope: ToggleDiffScope in Diff;
    // 変更の間を動く（文書のタブでも差分のタブでも効く）
    next_diff_change: NextDiffChange in Files;
    previous_diff_change: PreviousDiffChange in Diff;
}

/// パレットに並ぶが、使用回数で確かめないコマンドと、そのわけ
const UNTESTED: &[(CommandId, &str)] = &[
    (
        CommandId::Undo,
        "受け口が上流の入力欄にあり、使用回数を数えない。パレットから届くことは everywhere_tests の \
         undo_and_redo_from_the_palette_* が本文で確かめる",
    ),
    (
        CommandId::Redo,
        "受け口が上流の入力欄にあり、使用回数を数えない。パレットから届くことは everywhere_tests の \
         undo_and_redo_from_the_palette_* が本文で確かめる",
    ),
];

/// コマンドの表でパレットに並ぶコマンドは、どれも 1 度だけ、テストがあるか確かめないわけがある。表にない
/// コマンド・パレットに並ばないコマンドは挙げない
#[test]
fn every_palette_command_has_a_test_or_a_reason() {
    let in_palette: Vec<CommandId> = registry::commands()
        .iter()
        .filter(|command| command.palette.is_some())
        .map(|command| command.id)
        .collect();
    let named: Vec<CommandId> = TESTED
        .iter()
        .copied()
        .chain(UNTESTED.iter().map(|&(id, _)| id))
        .collect();
    let missing: Vec<&str> = in_palette
        .iter()
        .filter(|id| !named.contains(id))
        .map(|id| id.as_str())
        .collect();
    assert!(
        missing.is_empty(),
        "add a test to `palette_runs!` (or a reason to `UNTESTED`): {missing:?}"
    );
    let stray: Vec<&str> = named
        .iter()
        .filter(|id| !in_palette.contains(id))
        .map(|id| id.as_str())
        .collect();
    assert!(stray.is_empty(), "not in the palette: {stray:?}");
    let twice: Vec<&str> = named
        .iter()
        .enumerate()
        .filter(|&(index, id)| named[..index].contains(id))
        .map(|(_, id)| id.as_str())
        .collect();
    assert!(twice.is_empty(), "named twice: {twice:?}");
}
