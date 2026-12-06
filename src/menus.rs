//! macOS のメニューバー。
//!
//! 項目は Action で、選ぶとフォーカスのある画面に届く（キーを押したときと同じ）。
//! Linux のデスクトップにはアプリのメニューバーがないので、同じ操作はコマンドパレットから呼ぶ。

use crate::i18n::t;
use gpui_kit::base::input::{Copy, Cut, Paste, Redo, SelectAll, Undo};
use std::path::PathBuf;

use gpui_kit::{App, Menu, MenuItem, OsAction};

use crate::actions::{
    CloseOtherTabs, CloseTab, CloseTabsToRight, CompareWithClipboard, CompareWithFile,
    CompareWithHead, CompareWithSaved, CopyPath, NewTab, NextDiffChange, NextTab, OpenFile,
    OpenRecent, OpenSettings, OpenSyntaxFolder, OpenThemesFolder, PreviousDiffChange, PreviousTab,
    Quit, ReopenClosedTab, RevealInFileManager, Save, SaveAs, SelectTheme, ToggleDiffLayout,
    ToggleDiffScope, ToggleFileFinder, TogglePalette, TogglePin, ToggleVim,
};
use crate::document_view::{
    SelectNextOccurrence, ShowAi, ShowFilter, ShowFind, ShowReplace, ToggleInvisibles,
    ToggleLineNumbers, ToggleReadOnly, ToggleTable, ToggleWrap,
};

/// メニューバーに並べる最近使ったファイルの数（多く覚えていても、メニューは長くしない。全部はファイルの検索で探せる）
const MENU_RECENT: usize = 20;

/// `recent` は最近使ったファイル（新しい順）。変わるたびに呼んでメニューを作り直す
pub fn set(cx: &mut App, recent: &[PathBuf]) {
    cx.set_menus(menus(recent));
}

/// メニューバーのメニュー（並べる順）
fn menus(recent: &[PathBuf]) -> [Menu; 5] {
    let recent_items: Vec<MenuItem> = recent
        .iter()
        .take(MENU_RECENT)
        .map(|path| {
            MenuItem::action(
                crate::paths::abbreviate_home(path),
                OpenRecent { path: path.clone() },
            )
        })
        .collect();
    [
        Menu::new("zz").items([
            MenuItem::action(t("Settings…"), OpenSettings),
            MenuItem::action(t("Open Themes Folder"), OpenThemesFolder),
            MenuItem::action(t("Open Syntax Folder"), OpenSyntaxFolder),
            MenuItem::separator(),
            MenuItem::action(t("Quit zz"), Quit),
        ]),
        Menu::new(t("File")).items([
            MenuItem::action(t("New Tab"), NewTab),
            MenuItem::action(t("Open…"), OpenFile),
            MenuItem::submenu(Menu::new(t("Open Recent")).items(recent_items)),
            MenuItem::separator(),
            MenuItem::action(t("Save"), Save),
            MenuItem::action(t("Save As…"), SaveAs),
            MenuItem::separator(),
            MenuItem::submenu(Menu::new(t("Compare")).items([
                MenuItem::action(t("With Saved File"), CompareWithSaved),
                MenuItem::action(t("With Last Commit (HEAD)"), CompareWithHead),
                MenuItem::action(t("With Clipboard"), CompareWithClipboard),
                MenuItem::action(t("With File…"), CompareWithFile),
            ])),
            MenuItem::separator(),
            MenuItem::action(t("Toggle Read-Only"), ToggleReadOnly),
            MenuItem::separator(),
            MenuItem::action(t("Close Tab"), CloseTab),
            MenuItem::action(t("Reopen Closed Tab"), ReopenClosedTab),
        ]),
        Menu::new(t("Edit")).items([
            MenuItem::os_action(t("Undo"), Undo, OsAction::Undo),
            MenuItem::os_action(t("Redo"), Redo, OsAction::Redo),
            MenuItem::separator(),
            MenuItem::os_action(t("Cut"), Cut, OsAction::Cut),
            MenuItem::os_action(t("Copy"), Copy, OsAction::Copy),
            MenuItem::os_action(t("Paste"), Paste, OsAction::Paste),
            MenuItem::os_action(t("Select All"), SelectAll, OsAction::SelectAll),
            MenuItem::action(t("Select Next Occurrence"), SelectNextOccurrence),
            MenuItem::separator(),
            MenuItem::action(t("Find"), ShowFind),
            MenuItem::action(t("Replace"), ShowReplace),
            MenuItem::separator(),
            MenuItem::action(t("Ask AI"), ShowAi),
        ]),
        Menu::new(t("View")).items([
            MenuItem::action(t("Command Palette"), TogglePalette),
            MenuItem::action(t("Find File"), ToggleFileFinder),
            MenuItem::action(t("Select Theme…"), SelectTheme),
            MenuItem::separator(),
            MenuItem::action(t("Toggle Vim"), ToggleVim),
            MenuItem::action(t("Toggle Soft Wrap"), ToggleWrap),
            MenuItem::action(t("Toggle Line Numbers"), ToggleLineNumbers),
            MenuItem::action(t("Toggle Invisibles"), ToggleInvisibles),
            MenuItem::action(t("Toggle Table / Colored Text (CSV / TSV)"), ToggleTable),
            MenuItem::action(t("Filter Table"), ShowFilter),
            MenuItem::separator(),
            MenuItem::action(t("Diff: Unified / Split"), ToggleDiffLayout),
            MenuItem::action(t("Diff: Changes Only / All Lines"), ToggleDiffScope),
            MenuItem::action(t("Diff: Next Change"), NextDiffChange),
            MenuItem::action(t("Diff: Previous Change"), PreviousDiffChange),
        ]),
        Menu::new(t("Tab")).items([
            MenuItem::action(t("Next Tab"), NextTab),
            MenuItem::action(t("Previous Tab"), PreviousTab),
            MenuItem::action(t("Toggle Pin"), TogglePin),
            MenuItem::separator(),
            MenuItem::action(t("Close Other Tabs"), CloseOtherTabs),
            MenuItem::action(t("Close Tabs to the Right"), CloseTabsToRight),
            MenuItem::separator(),
            MenuItem::action(t("Copy Path"), CopyPath),
            MenuItem::action(t("Reveal in Finder"), RevealInFileManager),
        ]),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn os_action(action: OsAction) -> &'static str {
        match action {
            OsAction::Cut => "Cut",
            OsAction::Copy => "Copy",
            OsAction::Paste => "Paste",
            OsAction::SelectAll => "SelectAll",
            OsAction::Undo => "Undo",
            OsAction::Redo => "Redo",
        }
    }

    /// メニューを、字下げした行にする（`名前 → Action`。区切りは `---`、入れ子のメニューは `名前 ▸`）
    fn outline(menu: &Menu, depth: usize, lines: &mut Vec<String>) {
        let indent = "  ".repeat(depth);
        for item in &menu.items {
            match item {
                MenuItem::Separator => lines.push(format!("{indent}---")),
                MenuItem::Submenu(menu) => {
                    lines.push(format!("{indent}{} ▸", menu.name));
                    outline(menu, depth + 1, lines);
                }
                MenuItem::SystemMenu(menu) => lines.push(format!("{indent}{} (system)", menu.name)),
                MenuItem::Action {
                    name,
                    action,
                    os_action: os,
                    checked,
                    disabled,
                } => {
                    let os = os.map_or(String::new(), |os| format!(" [os: {}]", os_action(os)));
                    let checked = if *checked { " [checked]" } else { "" };
                    let disabled = if *disabled { " [disabled]" } else { "" };
                    let action = action.name();
                    lines.push(format!("{indent}{name} → {action}{os}{checked}{disabled}"));
                }
            }
        }
    }

    /// メニューバーの構成（メニュー・項目の名前と Action・区切り・入れ子）を固定する。
    /// 最近使ったファイルは、渡した分だけ「Open Recent」に並ぶ
    #[test]
    fn menu_bar_layout() {
        let mut lines = Vec::new();
        for menu in menus(&[PathBuf::from("/work/memo.txt")]) {
            lines.push(format!("{}", menu.name));
            outline(&menu, 1, &mut lines);
        }
        assert_eq!(
            lines,
            [
                "zz",
                "  Settings… → zz::OpenSettings",
                "  Open Themes Folder → zz::OpenThemesFolder",
                "  Open Syntax Folder → zz::OpenSyntaxFolder",
                "  ---",
                "  Quit zz → zz::Quit",
                "File",
                "  New Tab → zz::NewTab",
                "  Open… → zz::OpenFile",
                "  Open Recent ▸",
                "    /work/memo.txt → zz::OpenRecent",
                "  ---",
                "  Save → zz::Save",
                "  Save As… → zz::SaveAs",
                "  ---",
                "  Compare ▸",
                "    With Saved File → zz::CompareWithSaved",
                "    With Last Commit (HEAD) → zz::CompareWithHead",
                "    With Clipboard → zz::CompareWithClipboard",
                "    With File… → zz::CompareWithFile",
                "  ---",
                "  Toggle Read-Only → zz::ToggleReadOnly",
                "  ---",
                "  Close Tab → zz::CloseTab",
                "  Reopen Closed Tab → zz::ReopenClosedTab",
                "Edit",
                "  Undo → input::Undo [os: Undo]",
                "  Redo → input::Redo [os: Redo]",
                "  ---",
                "  Cut → input::Cut [os: Cut]",
                "  Copy → input::Copy [os: Copy]",
                "  Paste → input::Paste [os: Paste]",
                "  Select All → input::SelectAll [os: SelectAll]",
                "  Select Next Occurrence → zz::SelectNextOccurrence",
                "  ---",
                "  Find → zz::ShowFind",
                "  Replace → zz::ShowReplace",
                "  ---",
                "  Ask AI → zz::ShowAi",
                "View",
                "  Command Palette → zz::TogglePalette",
                "  Find File → zz::ToggleFileFinder",
                "  Select Theme… → zz::SelectTheme",
                "  ---",
                "  Toggle Vim → zz::ToggleVim",
                "  Toggle Soft Wrap → zz::ToggleWrap",
                "  Toggle Line Numbers → zz::ToggleLineNumbers",
                "  Toggle Invisibles → zz::ToggleInvisibles",
                "  Toggle Table / Colored Text (CSV / TSV) → zz::ToggleTable",
                "  Filter Table → zz::ShowFilter",
                "  ---",
                "  Diff: Unified / Split → zz::ToggleDiffLayout",
                "  Diff: Changes Only / All Lines → zz::ToggleDiffScope",
                "  Diff: Next Change → zz::NextDiffChange",
                "  Diff: Previous Change → zz::PreviousDiffChange",
                "Tab",
                "  Next Tab → zz::NextTab",
                "  Previous Tab → zz::PreviousTab",
                "  Toggle Pin → zz::TogglePin",
                "  ---",
                "  Close Other Tabs → zz::CloseOtherTabs",
                "  Close Tabs to the Right → zz::CloseTabsToRight",
                "  ---",
                "  Copy Path → zz::CopyPath",
                "  Reveal in Finder → zz::RevealInFileManager",
            ]
        );
    }
}
