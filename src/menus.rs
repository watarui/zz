//! macOS のメニューバー。
//!
//! 項目は Action で、選ぶとフォーカスのある画面に届く（キーを押したときと同じ）。
//! Linux のデスクトップにはアプリのメニューバーがないので、同じ操作はコマンドパレットから呼ぶ。

use gpui_kit::base::input::{Copy, Cut, Paste, Redo, SelectAll, Undo};
use std::path::PathBuf;

use gpui_kit::{App, Menu, MenuItem, OsAction};

use crate::diff_view::{ToggleDiffLayout, ToggleDiffScope};
use crate::document_view::{
    SelectNextOccurrence, ShowAi, ShowFilter, ShowFind, ShowReplace, ToggleInvisibles,
    ToggleLineNumbers, ToggleReadOnly, ToggleTable, ToggleWrap,
};
use crate::workspace::{
    CloseOtherTabs, CloseTab, CloseTabsToRight, CompareWithClipboard, CompareWithFile,
    CompareWithHead, CompareWithSaved, CopyPath, NewTab, NextTab, OpenFile, OpenRecent,
    OpenSettings, PreviousTab, Quit, RevealInFileManager, Save, SaveAs, SelectTheme,
    ToggleFileFinder, TogglePalette, TogglePin, ToggleVim,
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
            MenuItem::action("設定…", OpenSettings),
            MenuItem::separator(),
            MenuItem::action("zz を終了", Quit),
        ]),
        Menu::new("ファイル").items([
            MenuItem::action("新しいタブ", NewTab),
            MenuItem::action("開く…", OpenFile),
            MenuItem::submenu(Menu::new("最近使ったファイル").items(recent_items)),
            MenuItem::separator(),
            MenuItem::action("保存", Save),
            MenuItem::action("名前を付けて保存…", SaveAs),
            MenuItem::separator(),
            MenuItem::submenu(Menu::new("比較").items([
                MenuItem::action("保存されているファイルと", CompareWithSaved),
                MenuItem::action("最後のコミット（HEAD）と", CompareWithHead),
                MenuItem::action("クリップボードと", CompareWithClipboard),
                MenuItem::action("ファイルを選んで…", CompareWithFile),
            ])),
            MenuItem::separator(),
            MenuItem::action("読み取り専用を切り替え", ToggleReadOnly),
            MenuItem::separator(),
            MenuItem::action("タブを閉じる", CloseTab),
        ]),
        Menu::new("編集").items([
            MenuItem::os_action("取り消す", Undo, OsAction::Undo),
            MenuItem::os_action("やり直す", Redo, OsAction::Redo),
            MenuItem::separator(),
            MenuItem::os_action("カット", Cut, OsAction::Cut),
            MenuItem::os_action("コピー", Copy, OsAction::Copy),
            MenuItem::os_action("ペースト", Paste, OsAction::Paste),
            MenuItem::os_action("すべてを選択", SelectAll, OsAction::SelectAll),
            MenuItem::action("次の同じ語を選ぶ", SelectNextOccurrence),
            MenuItem::separator(),
            MenuItem::action("検索", ShowFind),
            MenuItem::action("置換", ShowReplace),
            MenuItem::separator(),
            MenuItem::action("AI に頼む", ShowAi),
        ]),
        Menu::new("表示").items([
            MenuItem::action("コマンドパレット", TogglePalette),
            MenuItem::action("ファイルを検索", ToggleFileFinder),
            MenuItem::action("テーマを選ぶ…", SelectTheme),
            MenuItem::separator(),
            MenuItem::action("Vim を切り替え", ToggleVim),
            MenuItem::action("折り返しを切り替え", ToggleWrap),
            MenuItem::action("行番号を切り替え", ToggleLineNumbers),
            MenuItem::action("不可視文字を切り替え", ToggleInvisibles),
            MenuItem::action(
                "表 / 色分けしたテキストを切り替え（CSV / TSV）",
                ToggleTable,
            ),
            MenuItem::action("表の絞り込み", ShowFilter),
            MenuItem::separator(),
            MenuItem::action("差分: 上下 / 左右", ToggleDiffLayout),
            MenuItem::action("差分: 変更箇所だけ / 全行", ToggleDiffScope),
        ]),
        Menu::new("タブ").items([
            MenuItem::action("次のタブ", NextTab),
            MenuItem::action("前のタブ", PreviousTab),
            MenuItem::action("ピン留めを切り替え", TogglePin),
            MenuItem::separator(),
            MenuItem::action("ほかのタブを閉じる", CloseOtherTabs),
            MenuItem::action("右のタブを閉じる", CloseTabsToRight),
            MenuItem::separator(),
            MenuItem::action("パスをコピー", CopyPath),
            MenuItem::action("Finder で表示", RevealInFileManager),
        ]),
    ]);
}
