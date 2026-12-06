//! コマンドの表（レジストリ）。キーの割り当て（[`crate::keymap`]）は、この表から作る。
//!
//! コマンド 1 つを 1 行に書く: 安定した ID（`分類.すること`。設定でキーを差し替えるときや、
//! 最近使った順に並べるときの名前）・送る Action・既定のキー（OS ごとの違いを含む）。
//! コマンドを足す・キーを変えるときは、この表の行だけを直す（Action の型と受け口は機能のモジュールに書く）。
//!
//! # 表の順に意味がある所
//!
//! キーは表の行の順に、行の中では書いた順に割り当てる。GPUI は同じキーで文脈の深さが同じなら、あとに
//! 割り当てたものを使う（文脈なしは、いちばん深い文脈と同じ深さに数える）。そのため、同じキーを文脈の重なる
//! 別々のコマンドに割り当てるときは、先に効かせたいほうを後ろの行に置く（一覧の上下は、Linux の Ctrl-P の
//! ファイルの検索より後ろ、macOS の Emacs 風のキーより前）。どれも `keymap` のテストが期待値で見張る。
//!
//! # 入れないもの
//!
//! - Vim のキー: Action ではなく、タブの画面が先に横取りする（`document_view::vim_input`）
//! - Ex コマンドの一覧（`:w` など）: Core の `vim::ex_catalog`。Vim の状態機械が解釈するもので、Action を送らない

use gpui_kit::Action;
use gpui_kit::base::actions::{SelectDown, SelectUp};
use gpui_kit::base::input::{
    Backspace, Copy, Cut, Delete, DeleteToEndOfLine, MoveDown, MoveLeft, MoveRight, MoveUp, Paste,
    Redo, SelectAll, Undo,
};

use crate::actions::{
    CloseOtherTabs, CloseTab, CloseTabsToRight, CompareWithClipboard, CompareWithFile,
    CompareWithHead, CompareWithSaved, CopyPath, CycleTabStyle, NewChat, NewTab, NextDiffChange,
    NextTab, OpenFile, OpenLog, OpenSettings, OpenSyntaxFolder, OpenThemesFolder,
    PreviousDiffChange, PreviousTab, Quit, ReopenClosedTab, RevealInFileManager, Save, SaveAs,
    SelectLastTab, SelectTab1, SelectTab2, SelectTab3, SelectTab4, SelectTab5, SelectTab6,
    SelectTab7, SelectTab8, SelectTheme, ToggleDiffLayout, ToggleDiffScope, ToggleFileFinder,
    TogglePalette, TogglePin, ToggleVim,
};
use crate::document_view::{
    AI_BAR_CONTEXT, COMMAND_LINE_CONTEXT, CancelCommandLine, CopyAsMarkdown, DeleteColumns,
    DeleteRows, FILTER_CONTEXT, FIND_BAR_CONTEXT, FilterByCell, FindNext, FindPrevious,
    FitColumnWidths, FocusNextFindField, FocusPreviousFindField, HideAi, HideFilter, HideFind,
    HideSort, InsertColumnLeft, InsertColumnRight, InsertRowAbove, InsertRowBelow, NoHeaderRow,
    ResetColumnWidths, SORT_CONTEXT, SelectNextOccurrence, SendChat, ShowAi, ShowFilter, ShowFind,
    ShowReplace, ShowSort, StopChat, TABLE_CONTEXT, ToggleInvisibles, ToggleLineNumbers,
    ToggleReadOnly, ToggleTable, ToggleWrap, UseRowAsHeader, UseSelectionForFind,
};

// 表を短く書くため、キーの書き方の名前をそのまま使う
use Keys::{Exact, MacOs, PerOs, Primary, PrimaryOrSuper, Toggle};

/// キーの書き方（OS に依らない）。その OS のキーにするのは `keymap`。
///
/// ショートカットは macOS では Cmd、Linux では Ctrl を基本にする（[`Keys::Primary`]）。Linux で Cmd キーを
/// Ctrl 系に割り当て直して使う環境のため、Super でも受け（[`Keys::PrimaryOrSuper`]）、コピー / ペースト / カットは
/// `Ctrl-Insert` / `Shift-Insert` / `Shift-Delete` でも受ける。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Keys {
    /// どの OS でもこのキー
    Exact(&'static str),
    /// macOS では Cmd、Linux では Ctrl を付ける
    Primary(&'static str),
    /// [`Keys::Primary`] に加えて、Linux では Super（Cmd キー）でも受ける
    /// （Cmd を Ctrl 系に変換する設定でも、変換しないキーは Super のまま届くため）
    PrimaryOrSuper(&'static str),
    /// 表示の切り替えに使う修飾キー（macOS は Ctrl-Cmd、Linux は Ctrl-Alt）を付ける
    Toggle(&'static str),
    /// macOS と Linux で違うキー
    PerOs {
        macos: &'static str,
        linux: &'static str,
    },
    /// macOS だけで受けるキー
    MacOs(&'static str),
}

/// 既定のキー 1 つ
pub struct Binding {
    /// 割り当てる文脈（`None` は文脈なし）。この順に割り当てる
    pub contexts: &'static [Option<&'static str>],
    pub keys: Keys,
}

/// コマンド 1 つ（表の 1 行）
pub struct Command {
    /// 安定した ID（`分類.すること`）。表の中で重ならない
    pub id: &'static str,
    /// 実行するときに送る Action
    pub action: Box<dyn Action>,
    /// 既定のキー（割り当てる順）
    pub keys: Vec<Binding>,
}

/// コマンドを作る（キーなどは続けて足す）
fn command(id: &'static str, action: impl Action) -> Command {
    Command {
        id,
        action: Box::new(action),
        keys: Vec::new(),
    }
}

impl Command {
    /// 文脈なしで受けるキーを足す
    fn key(self, keys: Keys) -> Self {
        self.key_in(GLOBAL, keys)
    }

    /// `contexts` で受けるキーを足す
    fn key_in(mut self, contexts: &'static [Option<&'static str>], keys: Keys) -> Self {
        self.keys.push(Binding { contexts, keys });
        self
    }
}

// MARK: キーの文脈

/// エディタコンポーネントの文字入力の文脈
const INPUT: Option<&str> = Some("Input");

/// 文脈なし（どこにフォーカスがあっても）
const GLOBAL: &[Option<&str>] = &[None];

/// 文脈なしと、エディタコンポーネントの入力欄の中。入力欄が同じキーを持つとき（検索など）も、こちらを先に受ける
/// （同じ深さならあとに割り当てたものが効く）
const GLOBAL_AND_INPUT: &[Option<&str>] = &[None, INPUT];

/// エディタコンポーネントの入力欄の中だけ
const INPUT_ONLY: &[Option<&str>] = &[INPUT];

/// 一覧（コマンドパレット・ファイルの検索・テーマ・メニュー）。入力欄にフォーカスがあっても届くよう、
/// その中の文脈にも割り当てる
const LISTS: &[Option<&str>] = &[
    Some("Command"),
    Some("Command > Input"),
    Some("List"),
    Some("List > Input"),
    Some("PopupMenu"),
];

/// 検索・置換バーの入力欄（エディタコンポーネントが入力欄に割り当てる Tab と、ウインドウの Tab より先に受ける）
const FIND_FIELDS: &[Option<&str>] = &[Some("FindBar > Input")];

const FIND_BAR: &[Option<&str>] = &[Some(FIND_BAR_CONTEXT)];
const AI_BAR: &[Option<&str>] = &[Some(AI_BAR_CONTEXT)];
const COMMAND_LINE: &[Option<&str>] = &[Some(COMMAND_LINE_CONTEXT)];
const TABLE: &[Option<&str>] = &[Some(TABLE_CONTEXT)];
const FILTER: &[Option<&str>] = &[Some(FILTER_CONTEXT)];
const SORT: &[Option<&str>] = &[Some(SORT_CONTEXT)];

// MARK: 表

/// コマンドの表（キーを割り当てる順）
#[expect(
    clippy::too_many_lines,
    reason = "表は 1 か所に並べて読む（コマンドごとに 1 行）"
)]
pub fn commands() -> Vec<Command> {
    vec![
        // MARK: アプリとタブ
        command("zz.quit", Quit).key(PrimaryOrSuper("q")),
        command("workspace.new_tab", NewTab).key(PrimaryOrSuper("t")),
        command("ai.new_chat", NewChat),
        command("workspace.open_file", OpenFile).key(PrimaryOrSuper("o")),
        command("command_palette.toggle", TogglePalette).key(PrimaryOrSuper("shift-p")),
        command("file_finder.toggle", ToggleFileFinder).key(PrimaryOrSuper("p")),
        command("theme_selector.toggle", SelectTheme),
        command("zz.open_settings", OpenSettings).key(PrimaryOrSuper(",")),
        command("zz.open_log", OpenLog),
        command("zz.open_themes_folder", OpenThemesFolder),
        command("zz.open_syntax_folder", OpenSyntaxFolder),
        command("tab.close", CloseTab).key(PrimaryOrSuper("w")),
        command("tab.close_others", CloseOtherTabs),
        command("tab.close_to_the_right", CloseTabsToRight),
        command("tab.reopen_closed", ReopenClosedTab).key(PrimaryOrSuper("shift-t")),
        command("tab.next", NextTab)
            .key(PrimaryOrSuper("shift-]"))
            .key(Exact("ctrl-tab")),
        command("tab.previous", PreviousTab)
            .key(PrimaryOrSuper("shift-["))
            .key(Exact("ctrl-shift-tab")),
        command("tab.select_1", SelectTab1).key(PrimaryOrSuper("1")),
        command("tab.select_2", SelectTab2).key(PrimaryOrSuper("2")),
        command("tab.select_3", SelectTab3).key(PrimaryOrSuper("3")),
        command("tab.select_4", SelectTab4).key(PrimaryOrSuper("4")),
        command("tab.select_5", SelectTab5).key(PrimaryOrSuper("5")),
        command("tab.select_6", SelectTab6).key(PrimaryOrSuper("6")),
        command("tab.select_7", SelectTab7).key(PrimaryOrSuper("7")),
        command("tab.select_8", SelectTab8).key(PrimaryOrSuper("8")),
        command("tab.select_last", SelectLastTab).key(PrimaryOrSuper("9")),
        // Cmd-K（Linux は Ctrl-K）は AI に使うので、ピン留めは同じ前置きの 2 打鍵にしない
        // （前置きが重なると、Cmd-K だけのときに次のキーを待って遅れる）
        command("tab.toggle_pin", TogglePin).key(PrimaryOrSuper("alt-p")),
        command("tab_bar.cycle_style", CycleTabStyle),
        command("vim.toggle", ToggleVim).key(Toggle("v")),
        // MARK: ファイル
        command("workspace.save", Save).key(PrimaryOrSuper("s")),
        command("workspace.save_as", SaveAs).key(PrimaryOrSuper("shift-s")),
        command("file.copy_path", CopyPath),
        command("file.reveal_in_file_manager", RevealInFileManager).key(PrimaryOrSuper("alt-r")),
        // MARK: 検索（エディタコンポーネントにも検索があるので、入力欄の中でもこちらを先に受ける）
        command("search.find", ShowFind).key_in(GLOBAL_AND_INPUT, PrimaryOrSuper("f")),
        // 置換バー（macOS は Cmd-Option-F、Linux は Ctrl-H）
        command("search.replace", ShowReplace).key_in(
            GLOBAL_AND_INPUT,
            PerOs {
                macos: "cmd-alt-f",
                linux: "ctrl-h",
            },
        ),
        command("search.find_next", FindNext).key_in(GLOBAL_AND_INPUT, PrimaryOrSuper("g")),
        command("search.find_previous", FindPrevious)
            .key_in(GLOBAL_AND_INPUT, PrimaryOrSuper("shift-g")),
        command("search.use_selection_for_find", UseSelectionForFind)
            .key_in(GLOBAL_AND_INPUT, PrimaryOrSuper("e")),
        // 検索・置換バーの入力欄で、検索の欄と置換の欄の間をめぐる（置換の欄がなければ何もしない）
        command("search.focus_next_field", FocusNextFindField).key_in(FIND_FIELDS, Exact("tab")),
        command("search.focus_previous_field", FocusPreviousFindField)
            .key_in(FIND_FIELDS, Exact("shift-tab")),
        command("search.close", HideFind).key_in(FIND_BAR, Exact("escape")),
        // MARK: 編集（エディタコンポーネントの Action）
        // 表表示（CSV / TSV）では、セルを書いているとき以外はエディタコンポーネントにフォーカスがないので、
        // エディタコンポーネントのショートカットが効かない。メニューバーのない環境でも使えるよう表でも受ける
        command("edit.undo", Undo).key_in(TABLE, Primary("z")),
        command("edit.redo", Redo).key_in(TABLE, Primary("shift-z")),
        // コピー・貼り付け・カット。macOS の Cmd-C / X / V も、エディタコンポーネントは自分の文脈（`Input`）に
        // しか割り当てないので文脈なしにも割り当てる（Vim は Cmd 付きのキーを取らない。Linux の Ctrl-C などは
        // Vim のキーなので割り当てない）。macOS のメニューバーは文脈なしの最初のキーを出すので、Cmd を先にする。
        // Ctrl-Insert などは、エディタにフォーカスがないとき（Vim の Normal・Visual など）にも届くよう文脈なしにも
        command("edit.cut", Cut)
            .key(MacOs("cmd-x"))
            .key_in(GLOBAL_AND_INPUT, Exact("shift-delete"))
            .key_in(TABLE, Primary("x")),
        command("edit.copy", Copy)
            .key(MacOs("cmd-c"))
            .key_in(GLOBAL_AND_INPUT, Exact("ctrl-insert"))
            .key_in(TABLE, Primary("c")),
        command("edit.paste", Paste)
            .key(MacOs("cmd-v"))
            .key_in(GLOBAL_AND_INPUT, Exact("shift-insert"))
            .key_in(TABLE, Primary("v")),
        command("edit.select_all", SelectAll).key_in(TABLE, Primary("a")),
        command("editor.select_next_occurrence", SelectNextOccurrence)
            .key_in(GLOBAL_AND_INPUT, PrimaryOrSuper("d")),
        // MARK: AI
        command("ai.ask", ShowAi).key_in(GLOBAL_AND_INPUT, PrimaryOrSuper("k")),
        command("ai.close", HideAi).key_in(AI_BAR, Exact("escape")),
        command("ai.send_chat", SendChat),
        command("ai.stop_chat", StopChat),
        // MARK: 表示の切り替え
        command("editor.toggle_soft_wrap", ToggleWrap).key(Toggle("w")),
        command("editor.toggle_line_numbers", ToggleLineNumbers).key(Toggle("l")),
        command("editor.toggle_invisibles", ToggleInvisibles).key(Toggle("i")),
        command("editor.toggle_read_only", ToggleReadOnly),
        // MARK: 表（CSV / TSV）
        command("table.toggle", ToggleTable).key(Toggle("t")),
        command("table.insert_row_above", InsertRowAbove),
        command("table.insert_row_below", InsertRowBelow),
        command("table.delete_rows", DeleteRows),
        command("table.insert_column_left", InsertColumnLeft),
        command("table.insert_column_right", InsertColumnRight),
        command("table.delete_columns", DeleteColumns),
        // 絞り込み（Cmd-Shift-F。Linux は Ctrl-Shift-F）
        command("table.filter_rows", ShowFilter)
            .key_in(GLOBAL_AND_INPUT, PrimaryOrSuper("shift-f")),
        command("table.filter_by_cell_value", FilterByCell),
        command("table.clear_filter", HideFilter).key_in(FILTER, Exact("escape")),
        command("table.sort", ShowSort),
        command("table.close_sort", HideSort).key_in(SORT, Exact("escape")),
        command("table.copy_as_markdown", CopyAsMarkdown),
        command("table.use_this_row_as_header", UseRowAsHeader),
        command("table.no_header_row", NoHeaderRow),
        command("table.fit_column_widths", FitColumnWidths),
        command("table.reset_column_widths", ResetColumnWidths),
        // MARK: 比べる
        command("diff.compare_with_saved", CompareWithSaved),
        command("git.compare_with_head", CompareWithHead),
        command("diff.compare_with_clipboard", CompareWithClipboard),
        command("diff.compare_with_file", CompareWithFile),
        // MARK: 差分のタブ
        command("diff.toggle_layout", ToggleDiffLayout),
        command("diff.toggle_scope", ToggleDiffScope),
        command("diff.next_change", NextDiffChange),
        command("diff.previous_change", PreviousDiffChange),
        // MARK: Vim のコマンドライン
        command("command_line.cancel", CancelCommandLine)
            .key_in(COMMAND_LINE, Exact("escape"))
            .key_in(COMMAND_LINE, Exact("ctrl-[")),
        // MARK: 一覧と入力欄のキー
        // 一覧で Ctrl-N / Ctrl-P で上下に選ぶ。Linux の Ctrl-P（ファイルの検索）より後ろに置き、一覧の中ではこちらを効かせる
        command("list.select_down", SelectDown).key_in(LISTS, Exact("ctrl-n")),
        command("list.select_up", SelectUp).key_in(LISTS, Exact("ctrl-p")),
        // macOS の文字入力で使える Emacs 風のキー（エディタコンポーネントが持つ Ctrl-A / Ctrl-E のほか）。
        // Linux の Ctrl は Cmd の代わりのショートカットに使うので割り当てない
        command("input.delete_to_end_of_line", DeleteToEndOfLine)
            .key_in(INPUT_ONLY, MacOs("ctrl-k")),
        command("input.delete", Delete).key_in(INPUT_ONLY, MacOs("ctrl-d")),
        command("input.backspace", Backspace).key_in(INPUT_ONLY, MacOs("ctrl-h")),
        command("input.move_right", MoveRight).key_in(INPUT_ONLY, MacOs("ctrl-f")),
        command("input.move_left", MoveLeft).key_in(INPUT_ONLY, MacOs("ctrl-b")),
        command("input.move_down", MoveDown).key_in(INPUT_ONLY, MacOs("ctrl-n")),
        command("input.move_up", MoveUp).key_in(INPUT_ONLY, MacOs("ctrl-p")),
    ]
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};

    use super::*;

    /// `分類.すること`（小文字の英数字と `_`）
    fn is_well_formed(id: &str) -> bool {
        let parts: Vec<&str> = id.split('.').collect();
        parts.len() == 2
            && parts.iter().all(|part| {
                !part.is_empty()
                    && part
                        .chars()
                        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
            })
    }

    /// ID は `分類.すること` の形で、表の中で重ならない
    #[test]
    fn ids_are_unique_and_well_formed() {
        let mut seen = BTreeSet::new();
        let mut problems = Vec::new();
        for command in commands() {
            if !is_well_formed(command.id) {
                problems.push(format!("ID の形: {}", command.id));
            }
            if !seen.insert(command.id) {
                problems.push(format!("ID が重なる: {}", command.id));
            }
        }
        assert_eq!(problems, Vec::<String>::new());
    }

    #[test]
    fn well_formed_ids_are_category_dot_action() {
        assert!(is_well_formed("tab_bar.cycle_style"));
        assert!(is_well_formed("tab.select_1"));
        assert!(!is_well_formed("tab-bar.cycle"));
        assert!(!is_well_formed("tab.bar.cycle"));
        assert!(!is_well_formed("Tab.next"));
        assert!(!is_well_formed(".next"));
    }

    /// 同じ Action を 2 つのコマンドに書かない（Action からコマンドが 1 つに決まる）
    #[test]
    fn each_action_belongs_to_one_command() {
        let mut seen = BTreeMap::new();
        let mut problems = Vec::new();
        for command in commands() {
            let action = command.action.name();
            if let Some(previous) = seen.insert(action, command.id) {
                problems.push(format!("{action}: {previous} / {}", command.id));
            }
        }
        assert_eq!(problems, Vec::<String>::new());
    }
}
