//! アプリのコマンドの識別子: パレット・メニュー・キーの台帳・最近使ったコマンドが同じ型で指す、GPUI に依らない名前。
//!
//! 変種 1 つがコマンドの表（Shell の `registry`）の 1 行に当たる。何を送るか・どのキーか・どこに出すかは表が持ち、
//! ここは名前だけを持つ。
//!
//! 文字列の ID（`分類.すること`。`file.save`）は、ファイルに書く・読むとき（最近使ったコマンド）と、
//! キーの台帳に出すときだけに使う（[`CommandId::as_str`] と [`CommandId::parse`]）。中では型で持つ。
//! 後方互換は持たないので、ID は変えてよい（変えたら、設定のひな形・`[keys.leader]` の既定・台帳も合わせる）。
//! 変種の名前は、ID から読める名前にする。

/// 変種と ID の対応を 1 か所に書き、型・[`CommandId::ALL`]・[`CommandId::as_str`]・[`CommandId::parse`] を作る
/// （変種を足すと 4 つが揃って増えるので、`ALL` に入れ忘れることがない）
macro_rules! command_ids {
    ($($variant:ident => $id:literal,)*) => {
        /// アプリのコマンド 1 つ（コマンドの表の 1 行）
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub enum CommandId {
            $($variant,)*
        }

        impl CommandId {
            /// すべてのコマンド（書いた順）
            pub const ALL: &[Self] = &[$(Self::$variant,)*];

            /// 安定した ID（`分類.すること`）。ファイルに書く名前と、キーの台帳に出す名前
            #[must_use]
            pub const fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $id,)*
                }
            }

            /// ID を読む。知らない ID は `None`
            #[must_use]
            pub fn parse(id: &str) -> Option<Self> {
                match id {
                    $($id => Some(Self::$variant),)*
                    _ => None,
                }
            }
        }
    };
}

// 並びはコマンドの表と同じ。キーの優先などに効く行の順は表が決め、ここの順は `ALL` の並びと大小にだけ効く
command_ids! {
    // アプリとタブ
    Quit => "zz.quit",
    NewTab => "workspace.new_tab",
    OpenFile => "workspace.open_file",
    ToggleCommandPalette => "palette.commands",
    GoToFile => "palette.go_to_file",
    ToggleSearchEverywhere => "palette.search_everywhere",
    SelectTheme => "palette.select_theme",
    RunSetup => "zz.setup",
    OpenSettings => "zz.open_settings",
    OpenLog => "zz.open_log",
    ShowKeys => "zz.show_keys",
    ShowUsage => "zz.show_usage",
    RecordScene => "zz.record_scene",
    StopRecording => "zz.stop_recording",
    InstallShellCommand => "zz.install_shell_command",
    ToggleKeyGuide => "key_guide.toggle",
    OpenAppMenu => "zz.open_menu",
    OpenThemesFolder => "zz.open_themes_folder",
    OpenSyntaxFolder => "zz.open_syntax_folder",
    CloseTab => "tab.close",
    CloseOtherTabs => "tab.close_others",
    CloseTabsToRight => "tab.close_to_the_right",
    ReopenClosedTab => "tab.reopen_closed",
    NextTab => "tab.next",
    PreviousTab => "tab.previous",
    SelectTab1 => "tab.select_1",
    SelectTab2 => "tab.select_2",
    SelectTab3 => "tab.select_3",
    SelectTab4 => "tab.select_4",
    SelectTab5 => "tab.select_5",
    SelectTab6 => "tab.select_6",
    SelectTab7 => "tab.select_7",
    SelectTab8 => "tab.select_8",
    SelectLastTab => "tab.select_last",
    TogglePin => "tab.toggle_pin",
    CycleTabStyle => "tab_bar.cycle_style",
    ToggleVim => "vim.toggle",
    // ファイル
    Save => "file.save",
    SaveAs => "file.save_as",
    SaveOverwriting => "file.save_overwriting",
    ReloadFile => "file.reload",
    CopyPath => "file.copy_path",
    RevealInFileManager => "file.reveal_in_file_manager",
    // 検索
    OpenFind => "find.open",
    OpenReplace => "find.open_replace",
    FindNext => "find.next",
    FindPrevious => "find.previous",
    UseSelectionForFind => "find.use_selection",
    FocusNextFindField => "find.focus_next_field",
    FocusPreviousFindField => "find.focus_previous_field",
    CloseFind => "find.close",
    // 編集
    Undo => "edit.undo",
    Redo => "edit.redo",
    Cut => "edit.cut",
    Copy => "edit.copy",
    Paste => "edit.paste",
    SelectAll => "edit.select_all",
    SelectNextOccurrence => "edit.select_next_occurrence",
    FormatJson => "edit.format_json",
    CompactJson => "edit.compact_json",
    RevertChange => "edit.revert_change",
    // 固定長のレコードの項目の入力欄
    EditRecordField => "records.edit_field",
    CancelRecordFieldEdit => "records.cancel_field_edit",
    // 表示の切り替え
    ToggleSoftWrap => "edit.toggle_soft_wrap",
    ToggleLineNumbers => "edit.toggle_line_numbers",
    ToggleInvisibles => "edit.toggle_invisibles",
    ToggleHighlight => "edit.toggle_highlight",
    ToggleFieldMasking => "edit.toggle_field_masking",
    ToggleReadOnly => "edit.toggle_read_only",
    // Markdown のプレビュー
    TogglePreview => "markdown.toggle_preview",
    // 表（CSV / TSV）
    ToggleTable => "table.toggle",
    InsertRowAbove => "table.insert_row_above",
    InsertRowBelow => "table.insert_row_below",
    DeleteRows => "table.delete_rows",
    InsertColumnLeft => "table.insert_column_left",
    InsertColumnRight => "table.insert_column_right",
    DeleteColumns => "table.delete_columns",
    OpenFilter => "table.open_filter",
    FilterByCellValue => "table.filter_by_cell_value",
    ClearFilter => "table.clear_filter",
    OpenSort => "table.open_sort",
    CloseSort => "table.close_sort",
    CopyAsMarkdown => "table.copy_as_markdown",
    UseThisRowAsHeader => "table.use_this_row_as_header",
    NoHeaderRow => "table.no_header_row",
    FreezeColumns => "table.freeze_columns",
    UnfreezeColumns => "table.unfreeze_columns",
    FitColumnWidths => "table.fit_column_widths",
    ResetColumnWidths => "table.reset_column_widths",
    // 比べる
    CompareWithSaved => "diff.compare_with_saved",
    CompareWithHead => "diff.compare_with_head",
    CompareWithClipboard => "diff.compare_with_clipboard",
    CompareWithFile => "diff.compare_with_file",
    // 差分のタブ
    ToggleDiffLayout => "diff.toggle_layout",
    ToggleDiffScope => "diff.toggle_scope",
    NextDiffChange => "diff.next_change",
    PreviousDiffChange => "diff.previous_change",
    // Vim のコマンドライン
    CancelCommandLine => "command_line.cancel",
    // 一覧と入力欄のキー
    ListSelectDown => "list.select_down",
    ListSelectUp => "list.select_up",
    InputDeleteToEndOfLine => "input.delete_to_end_of_line",
    InputDelete => "input.delete",
    InputBackspace => "input.backspace",
    InputMoveRight => "input.move_right",
    InputMoveLeft => "input.move_left",
    InputMoveDown => "input.move_down",
    InputMoveUp => "input.move_up",
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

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

    #[test]
    fn well_formed_ids_are_category_dot_action() {
        assert!(is_well_formed("tab_bar.cycle_style"));
        assert!(is_well_formed("tab.select_1"));
        assert!(!is_well_formed("tab-bar.cycle"));
        assert!(!is_well_formed("tab.bar.cycle"));
        assert!(!is_well_formed("Tab.next"));
        assert!(!is_well_formed(".next"));
    }

    /// ID は `分類.すること` の形で、重ならない
    #[test]
    fn ids_are_unique_and_well_formed() {
        let mut seen = BTreeSet::new();
        let mut problems = Vec::new();
        for &command in CommandId::ALL {
            let id = command.as_str();
            if !is_well_formed(id) {
                problems.push(format!("ID の形: {id}"));
            }
            if !seen.insert(id) {
                problems.push(format!("ID が重なる: {id}"));
            }
        }
        assert_eq!(problems, Vec::<String>::new());
    }

    /// `ALL` は変種をちょうど 1 回ずつ持つ（変種の番号が 0 から順に並ぶ）
    #[test]
    fn all_lists_every_variant_once() {
        let unique: BTreeSet<CommandId> = CommandId::ALL.iter().copied().collect();
        assert_eq!(unique.len(), CommandId::ALL.len());
        for (index, &command) in CommandId::ALL.iter().enumerate() {
            assert_eq!(command as usize, index, "{command:?}");
        }
    }

    /// 書いた ID を読むと元に戻る
    #[test]
    fn parse_reads_back_every_id() {
        for &command in CommandId::ALL {
            assert_eq!(CommandId::parse(command.as_str()), Some(command));
        }
    }

    /// 知らない ID・形の違う ID は読まない
    #[test]
    fn parse_rejects_unknown_ids() {
        for id in [
            "",
            "file",
            "file.",
            "File.save",
            "file.save ",
            "tab.no_such_command",
        ] {
            assert_eq!(CommandId::parse(id), None, "{id:?}");
        }
        assert_eq!(CommandId::parse("file.save"), Some(CommandId::Save));
    }
}
