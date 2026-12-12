//! macOS のメニューバーと、Linux のアプリのメニュー。
//!
//! 項目は Action で、選ぶとフォーカスのある画面に届く（キーを押したときと同じ）。
//! Linux のデスクトップにはアプリのメニューバーがないので、同じメニューを入れ子にして、タイトルバーの左の
//! ≡ ボタンと F10 から出す（[`app_menu`]。出すのは `workspace::tab_bar`）。
//!
//! 項目の名前と置くまとまり（[`MenuGroup`]）はコマンドの表（[`crate::registry`]）に書き、ここでは
//! メニューの骨組み（メニューの名前・まとまりの順と区切り・入れ子のメニュー・最近使ったファイル）だけを決める。

use crate::i18n::t;
use std::path::PathBuf;

use gpui_kit::{App, Menu, MenuItem, SharedString};
use zz_core::i18n::{UiLanguage, translate};

use crate::actions::OpenRecent;
use crate::registry::{self, CommandRow, MenuGroup};

/// メニューバーに並べる最近使ったファイルの数（多く覚えていても、メニューは長くしない。全部はファイルの検索で探せる）
const MENU_RECENT: usize = 20;

/// `recent` は最近使ったファイル（新しい順）。変わるたびに呼んでメニューを作り直す
pub fn set(cx: &mut App, recent: &[PathBuf]) {
    cx.set_menus(menus(recent));
}

/// メニューバーのメニュー（並べる順）。Help だけは名前を訳さない（macOS は `Help` という名前のメニューにだけ、
/// 項目を名前で探す欄を付ける。zz の `.app` は macOS から見ると英語のアプリなので、訳すと欄が付かない）
fn menus(recent: &[PathBuf]) -> [Menu; 6] {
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
        Menu::new("Help").items(group(MenuGroup::Help)),
    ]
}

/// Linux のアプリのメニュー: メニューバーのメニューを、名前を項目にした入れ子のメニューにする
/// （gpui-component が描くメニュー。項目の右には、その Action のキーが出る）
pub fn app_menu(recent: &[PathBuf]) -> gpui_kit::component::native_menu::NativeMenu {
    use gpui_kit::component::native_menu::NativeMenu;
    let language = crate::i18n::language();
    menus(recent)
        .into_iter()
        .fold(NativeMenu::new(), |native, menu| {
            native.submenu(app_menu_name(menu.name, language), native_items(menu.items))
        })
}

/// アプリのメニューに出すメニューの名前。Help は macOS のメニューバーのためだけに訳さずに持っている（[`menus`]）ので、
/// ここで訳す（ほかの名前は訳してある）
fn app_menu_name(name: SharedString, language: UiLanguage) -> SharedString {
    if name.as_ref() == "Help" {
        translate(language, zz_core::text!("Help")).into()
    } else {
        name
    }
}

/// メニューの項目を、描くメニューの項目にする（入れ子もたどる。OS が管理するメニューは Linux にない）
fn native_items(items: Vec<MenuItem>) -> gpui_kit::component::native_menu::NativeMenu {
    use gpui_kit::component::native_menu::NativeMenu;
    items
        .into_iter()
        .fold(NativeMenu::new(), |native, item| match item {
            MenuItem::Separator => native.separator(),
            MenuItem::Submenu(menu) => native.submenu(menu.name, native_items(menu.items)),
            MenuItem::Action { name, action, .. } => native.menu(name, action),
            MenuItem::SystemMenu(_) => native,
        })
}

/// コマンドの表のうち、メニューの `group` に置くもの（表の順）
fn items(commands: &[CommandRow], group: MenuGroup) -> Vec<MenuItem> {
    commands
        .iter()
        .filter_map(|command| {
            let place = command.menu.as_ref().filter(|place| place.group == group)?;
            Some(MenuItem::Action {
                name: t(command.menu_label()?).into(),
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
    use std::collections::BTreeSet;

    use gpui_kit::{Action, OsAction};

    use super::*;

    /// `menu` と、その中の入れ子のメニュー（たどる順）
    fn with_submenus<'a>(menu: &'a Menu, found: &mut Vec<&'a Menu>) {
        found.push(menu);
        for item in &menu.items {
            if let MenuItem::Submenu(submenu) = item {
                with_submenus(submenu, found);
            }
        }
    }

    /// メニューバーの、入れ子を含むすべてのメニュー
    fn every_menu(menus: &[Menu]) -> Vec<&Menu> {
        let mut found = Vec::new();
        for menu in menus {
            with_submenus(menu, &mut found);
        }
        found
    }

    /// コマンドの表でメニューに置くとしたものは、どれもメニューバーにちょうど 1 回出る
    /// （まとまりを足したのに [`menus`] に並べ忘れる・2 回並べると見つかる）
    #[test]
    fn every_command_for_the_menu_bar_is_placed_once() {
        let menus = menus(&[]);
        let mut shown: Vec<&str> = every_menu(&menus)
            .into_iter()
            .flat_map(|menu| &menu.items)
            .filter_map(|item| match item {
                MenuItem::Action { action, .. } => Some(action.name()),
                _ => None,
            })
            .collect();
        let mut placed: Vec<&str> = registry::commands()
            .iter()
            .filter(|command| command.menu.is_some())
            .map(|command| command.action.name())
            .collect();
        shown.sort_unstable();
        placed.sort_unstable();
        assert_eq!(shown, placed);
    }

    /// どのメニューも、区切りは項目の間だけ（先頭・末尾に出ず、続けて出ない。まとまりが空になると見つかる）で、
    /// 同じ名前の項目が 2 つない
    #[test]
    fn separators_only_between_items_and_names_are_distinct() {
        let menus = menus(&[PathBuf::from("/work/memo.txt")]);
        for menu in every_menu(&menus) {
            let separators: Vec<bool> = menu
                .items
                .iter()
                .map(|item| matches!(item, MenuItem::Separator))
                .collect();
            assert!(
                separators.first() != Some(&true)
                    && separators.last() != Some(&true)
                    && !separators.windows(2).any(|pair| pair[0] && pair[1]),
                "{}",
                menu.name
            );
            let names: Vec<String> = menu
                .items
                .iter()
                .filter_map(|item| match item {
                    MenuItem::Action { name, .. } => Some(name.to_string()),
                    MenuItem::Submenu(submenu) => Some(submenu.name.to_string()),
                    _ => None,
                })
                .collect();
            let distinct: BTreeSet<&String> = names.iter().collect();
            assert_eq!(distinct.len(), names.len(), "{}: {names:?}", menu.name);
        }
    }

    /// Linux のアプリのメニューでは Help も訳す（ほかの名前はそのまま）
    #[test]
    fn the_app_menu_translates_help_too() {
        let names: Vec<SharedString> = menus(&[])
            .into_iter()
            .map(|menu| app_menu_name(menu.name, UiLanguage::Ja))
            .collect();
        assert_eq!(names.last().map(AsRef::as_ref), Some("ヘルプ"));
        assert_eq!(
            app_menu_name(SharedString::from("zz"), UiLanguage::Ja).as_ref(),
            "zz"
        );
        assert_eq!(
            app_menu_name(SharedString::from("Help"), UiLanguage::En).as_ref(),
            "Help"
        );
    }

    /// 最後のメニューは訳さない名前の Help で、キーガイド・キーの一覧の順に並ぶ
    #[test]
    fn the_help_menu_lists_the_key_guide_and_the_keys() {
        use crate::actions::{ShowKeys, ToggleKeyGuide};
        let menus = menus(&[]);
        let help = menus.last().expect("メニュー");
        assert_eq!(help.name.as_ref(), "Help");
        let actions: Vec<&str> = help
            .items
            .iter()
            .filter_map(|item| match item {
                MenuItem::Action { action, .. } => Some(action.name()),
                _ => None,
            })
            .collect();
        assert_eq!(actions, [ToggleKeyGuide.name(), ShowKeys.name()]);
    }

    /// 最近使ったファイルは Open Recent に、渡した順（新しい順）に [`MENU_RECENT`] 個まで並ぶ
    #[test]
    fn recent_files_go_under_open_recent() {
        let recent: Vec<PathBuf> = (0..=MENU_RECENT)
            .map(|n| PathBuf::from(format!("/work/{n}.txt")))
            .collect();
        let menus = menus(&recent);
        let listed: Vec<&PathBuf> = every_menu(&menus)
            .into_iter()
            .filter(|menu| menu.name.as_ref() == t("Open Recent"))
            .flat_map(|menu| &menu.items)
            .filter_map(|item| match item {
                MenuItem::Action { action, .. } => action.as_any().downcast_ref::<OpenRecent>(),
                _ => None,
            })
            .map(|open| &open.path)
            .collect();
        let expected: Vec<&PathBuf> = recent.iter().take(MENU_RECENT).collect();
        assert_eq!(listed, expected);
    }

    /// macOS の標準の編集の操作は、どれもメニューにちょうど 1 つあり、同じ操作の Action を送る
    /// （文字入力の欄では OS の操作として、ほかではこの Action として働く。食い違うと欄の中と外で別のことをする）
    #[test]
    fn each_os_edit_action_is_placed_once_with_the_same_action() {
        use gpui_kit::base::input::{Copy, Cut, Paste, Redo, SelectAll, Undo};
        let menus = menus(&[]);
        let items: Vec<&MenuItem> = every_menu(&menus)
            .into_iter()
            .flat_map(|menu| &menu.items)
            .collect();
        let expected: [(OsAction, &dyn Action); 6] = [
            (OsAction::Undo, &Undo),
            (OsAction::Redo, &Redo),
            (OsAction::Cut, &Cut),
            (OsAction::Copy, &Copy),
            (OsAction::Paste, &Paste),
            (OsAction::SelectAll, &SelectAll),
        ];
        for (os, action) in expected {
            let placed: Vec<&str> = items
                .iter()
                .filter_map(|item| match item {
                    MenuItem::Action {
                        action,
                        os_action: Some(placed),
                        ..
                    } if *placed == os => Some(action.name()),
                    _ => None,
                })
                .collect();
            assert_eq!(placed, [action.name()]);
        }
    }
}
