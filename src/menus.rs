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
    CompareWithHead, CompareWithSaved, CopyPath, NewTab, NextTab, OpenFile, OpenRecent,
    OpenSettings, OpenSyntaxFolder, OpenThemesFolder, PreviousTab, Quit, ReopenClosedTab,
    RevealInFileManager, Save, SaveAs, SelectTheme, ToggleFileFinder, TogglePalette, TogglePin,
    ToggleVim,
};
use crate::diff_view::{NextDiffChange, PreviousDiffChange, ToggleDiffLayout, ToggleDiffScope};
use crate::document_view::{
    SelectNextOccurrence, ShowAi, ShowFilter, ShowFind, ShowReplace, ToggleInvisibles,
    ToggleLineNumbers, ToggleReadOnly, ToggleTable, ToggleWrap,
};

/// `recent` は最近使ったファイル（新しい順）。変わるたびに呼んでメニューを作り直す
/// メニューバーに並べる最近使ったファイルの数（多く覚えていても、メニューは長くしない。全部はファイルの検索で探せる）
const MENU_RECENT: usize = 20;

pub fn set(cx: &mut App, recent: &[PathBuf]) {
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
    cx.set_menus([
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
    ]);
}
