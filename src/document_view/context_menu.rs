//! 本文の右クリックメニュー。

use gpui_kit::base::input::{Copy, Cut, Paste, Redo, SelectAll, Undo};
use gpui_kit::component::native_menu::NativeMenu;
use gpui_kit::{App, Window};

use super::{ShowAi, ShowFind, ShowReplace};
use crate::i18n::t;
use crate::workspace::TogglePalette;

/// 本文を右クリックしたときのメニュー。項目は Action で、フォーカスのあるエディタに届く
/// （ノーマルモードでも、キーを押したときと同じく [`DocumentView`](super::DocumentView) が受けてエディタコンポーネントへ渡す）
pub(super) fn context_menu(
    read_only: bool,
) -> impl Fn(NativeMenu, &mut Window, &mut App) -> NativeMenu + 'static {
    move |menu, _, _| {
        menu.menu_with_disabled(t("Undo"), read_only, Box::new(Undo))
            .menu_with_disabled(t("Redo"), read_only, Box::new(Redo))
            .separator()
            .menu_with_disabled(t("Cut"), read_only, Box::new(Cut))
            .menu(t("Copy"), Box::new(Copy))
            .menu_with_disabled(t("Paste"), read_only, Box::new(Paste))
            .menu(t("Select All"), Box::new(SelectAll))
            .separator()
            .menu(t("Find"), Box::new(ShowFind))
            .menu_with_disabled(t("Replace"), read_only, Box::new(ShowReplace))
            .menu_with_disabled(t("Ask AI"), read_only, Box::new(ShowAi))
            .separator()
            .menu(t("Command Palette…"), Box::new(TogglePalette))
    }
}
