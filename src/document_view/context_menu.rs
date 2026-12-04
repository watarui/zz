//! 本文の右クリックメニュー。

use gpui_kit::base::input::{Copy, Cut, Paste, Redo, SelectAll, Undo};
use gpui_kit::component::native_menu::NativeMenu;
use gpui_kit::{Action, App, Window};

use super::{ShowAi, ShowFind, ShowReplace};
use crate::i18n::t;
use crate::workspace::TogglePalette;

/// 本文を右クリックしたときのメニュー。項目は Action で、フォーカスのあるエディタに届く
/// （ノーマルモードでも、キーを押したときと同じく [`DocumentView`](super::DocumentView) が受けてエディタコンポーネントへ渡す）。
/// 読み取り専用のタブでは、テキストを変える項目を選べなくする
pub(super) fn context_menu(
    read_only: bool,
) -> impl Fn(NativeMenu, &mut Window, &mut App) -> NativeMenu + 'static {
    move |menu, _, _| {
        entries().into_iter().fold(menu, |menu, entry| match entry {
            Entry::Item {
                label,
                action,
                kind,
            } => menu.menu_with_disabled(label, read_only && kind == Kind::Edits, action),
            Entry::Separator => menu.separator(),
        })
    }
}

/// メニューの項目。メニュー（`NativeMenu`）は中を読めないので、並びをデータにしてテストで確かめる
enum Entry {
    Item {
        label: &'static str,
        action: Box<dyn Action>,
        kind: Kind,
    },
    Separator,
}

/// 項目がテキストを変えるか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// テキストを変える（読み取り専用のタブでは選べない）
    Edits,
    /// テキストを変えない
    Reads,
}

/// メニューの並び
fn entries() -> Vec<Entry> {
    use Kind::{Edits, Reads};
    let item = |label: &'static str, action: Box<dyn Action>, kind: Kind| Entry::Item {
        label,
        action,
        kind,
    };
    vec![
        item(t("Undo"), Box::new(Undo), Edits),
        item(t("Redo"), Box::new(Redo), Edits),
        Entry::Separator,
        item(t("Cut"), Box::new(Cut), Edits),
        item(t("Copy"), Box::new(Copy), Reads),
        item(t("Paste"), Box::new(Paste), Edits),
        item(t("Select All"), Box::new(SelectAll), Reads),
        Entry::Separator,
        item(t("Find"), Box::new(ShowFind), Reads),
        item(t("Replace"), Box::new(ShowReplace), Edits),
        item(t("Ask AI"), Box::new(ShowAi), Edits),
        Entry::Separator,
        item(t("Command Palette…"), Box::new(TogglePalette), Reads),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn labels(kind: Kind) -> Vec<&'static str> {
        entries()
            .into_iter()
            .filter_map(|entry| match entry {
                Entry::Item {
                    label, kind: of, ..
                } if of == kind => Some(label),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_read_only_tab_can_still_copy_select_find_and_open_the_palette() {
        assert_eq!(
            labels(Kind::Reads),
            ["Copy", "Select All", "Find", "Command Palette…"]
        );
    }

    #[test]
    fn items_that_change_the_text_are_disabled_in_a_read_only_tab() {
        assert_eq!(
            labels(Kind::Edits),
            ["Undo", "Redo", "Cut", "Paste", "Replace", "Ask AI"]
        );
    }
}
