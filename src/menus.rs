//! macOS のメニューバー。
//!
//! 項目は Action で、選ぶとフォーカスのある画面に届く（キーを押したときと同じ）。
//! Linux のデスクトップにはアプリのメニューバーがないので、同じ操作はコマンドパレットから呼ぶ。
//!
//! 項目の名前と置くまとまり（[`MenuGroup`]）はコマンドの表（[`crate::registry`]）に書き、ここでは
//! メニューの骨組み（メニューの名前・まとまりの順と区切り・入れ子のメニュー・最近使ったファイル）だけを決める。

use crate::i18n::t;
use std::path::PathBuf;

use gpui_kit::{App, Menu, MenuItem};

use crate::actions::OpenRecent;
use crate::registry::{self, Command, MenuGroup};

/// メニューバーに並べる最近使ったファイルの数（多く覚えていても、メニューは長くしない。全部はファイルの検索で探せる）
const MENU_RECENT: usize = 20;

/// `recent` は最近使ったファイル（新しい順）。変わるたびに呼んでメニューを作り直す
pub fn set(cx: &mut App, recent: &[PathBuf]) {
    cx.set_menus(menus(recent));
}

/// メニューバーのメニュー（並べる順）
fn menus(recent: &[PathBuf]) -> [Menu; 5] {
    let commands = registry::commands();
    let group = |group| items(&commands, group);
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
    let open = group(MenuGroup::FileOpen)
        .into_iter()
        .chain([MenuItem::submenu(
            Menu::new(t("Open Recent")).items(recent_items),
        )])
        .collect();
    [
        Menu::new("zz").items(sections([
            group(MenuGroup::AppSettings),
            group(MenuGroup::AppQuit),
        ])),
        Menu::new(t("File")).items(sections([
            open,
            group(MenuGroup::FileSave),
            vec![MenuItem::submenu(
                Menu::new(t("Compare")).items(group(MenuGroup::FileCompare)),
            )],
            group(MenuGroup::FileReadOnly),
            group(MenuGroup::FileClose),
        ])),
        Menu::new(t("Edit")).items(sections([
            group(MenuGroup::EditUndo),
            group(MenuGroup::EditClipboard),
            group(MenuGroup::EditFind),
            group(MenuGroup::EditAi),
        ])),
        Menu::new(t("View")).items(sections([
            group(MenuGroup::ViewPickers),
            group(MenuGroup::ViewToggles),
            group(MenuGroup::ViewDiff),
        ])),
        Menu::new(t("Tab")).items(sections([
            group(MenuGroup::TabMove),
            group(MenuGroup::TabClose),
            group(MenuGroup::TabFile),
        ])),
    ]
}

/// コマンドの表のうち、メニューの `group` に置くもの（表の順）
fn items(commands: &[Command], group: MenuGroup) -> Vec<MenuItem> {
    commands
        .iter()
        .filter_map(|command| {
            let place = command.menu.as_ref().filter(|place| place.group == group)?;
            Some(MenuItem::Action {
                name: t(place.label).into(),
                action: command.action.boxed_clone(),
                os_action: place.os_action,
                checked: false,
                disabled: false,
            })
        })
        .collect()
}

/// まとまりを、間に区切りを入れて並べる
fn sections<const N: usize>(sections: [Vec<MenuItem>; N]) -> Vec<MenuItem> {
    let mut items = Vec::new();
    for section in sections {
        if !items.is_empty() {
            items.push(MenuItem::separator());
        }
        items.extend(section);
    }
    items
}

#[cfg(test)]
mod tests {
    use gpui_kit::OsAction;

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

    /// コマンドの表でメニューに置くとしたものは、どれもメニューバーに出る
    /// （まとまりを足したのに [`menus`] に並べ忘れると見つかる）
    #[test]
    fn every_command_for_the_menu_bar_is_placed() {
        let mut lines = Vec::new();
        for menu in menus(&[]) {
            outline(&menu, 0, &mut lines);
        }
        let placed = registry::commands()
            .iter()
            .filter(|command| command.menu.is_some())
            .count();
        let shown = lines
            .iter()
            .filter(|line| line.contains(" → ") && !line.contains("OpenRecent"))
            .count();
        assert_eq!(shown, placed);
    }
}
