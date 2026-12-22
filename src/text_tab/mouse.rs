//! マウス: 本文の画面が伝えた操作（[`PaneEvent`]）を、Core に置かせる選択に直す。クリックはカーソル、2 回・3 回の
//! クリックは語・行（Core の [`ClickUnit`]）、引くと単位ごとに広げ、Shift を押しながらのクリックは今の選択の
//! 動かない側の端から広げる。右のボタンは、本文の右クリックメニューを出す。行番号の左の帯の変更箇所の印を押したら、
//! その変更の差分を開いてもらい、右クリックしたら印のメニューを出す（[`super::change_marks`]）。検索バーで Vim の
//! `/` `?` を打っている間に本文を押したら、その検索を取り消してから押した所に置く。

use std::ops::Range;

use gpui_kit::component::native_menu::NativeMenu;
use gpui_kit::{Context, Entity, Window};
use zz_core::app::find::FindEvent;
use zz_core::layout::click::ClickUnit;
use zz_core::text::{Selection, Selections};

use super::TextTab;
use crate::menu_parts::native;
use crate::text_pane::{PaneEvent, TextPane};

/// 左のボタンを押したまま引いているか
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Pressed {
    Released,
    /// 押した所の単位と、その範囲（引くと、この範囲から単位ごとに広げる）
    Held {
        unit: ClickUnit,
        first: Range<usize>,
    },
}

impl TextTab {
    /// 本文の画面が伝えたマウスの操作（変更箇所の印の比べる相手を読む頼みは、git の読み口 [`super::git`] に回す）
    pub(super) fn pane_event(
        &mut self,
        _: &Entity<TextPane>,
        event: &PaneEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match *event {
            PaneEvent::Pressed { at, clicks, extend } => {
                // 検索バーで打っている `/` `?` は取り消してから、押した所に置く（本文のキーが、見えないコマンドライン
                // に入らないように）
                if self.find.types_vim_search() {
                    self.send_find(FindEvent::Hide, window, cx);
                }
                let unit = ClickUnit::of(clicks);
                let (first, selection) = if extend {
                    let anchor = self.editor.buffer().selections().primary().anchor();
                    (anchor..anchor, Selection::new(anchor, at))
                } else {
                    let first = unit.range_at(self.editor.text(), at);
                    let selection = Selection::new(first.start, first.end);
                    (first, selection)
                };
                self.text_screen.pressed = Pressed::Held { unit, first };
                self.select(&Selections::single(selection), window, cx);
            }
            PaneEvent::Dragged { at } => {
                let Pressed::Held { unit, first } = &self.text_screen.pressed else {
                    return;
                };
                let selection = unit.dragged(self.editor.text(), first, at);
                self.select(&Selections::single(selection), window, cx);
            }
            // 本文の右クリックメニュー（読み取り専用のタブでは、テキストを変える項目を選べない）
            PaneEvent::ContextMenu { position } => {
                let entries = crate::body_menu::entries(self.is_read_only());
                native(NativeMenu::new(), entries).show(position, window, cx);
            }
            PaneEvent::MarkPressed { press } => Self::open_change_diff(press, cx),
            PaneEvent::MarkMenu { press, position } => {
                self.show_mark_menu(press, position, window, cx);
            }
            PaneEvent::Scrolled => {}
            PaneEvent::ReadHead { ticket } => self.read_head(ticket, window, cx),
            PaneEvent::ReadSaved { ticket } => self.read_saved(ticket, window, cx),
        }
    }
}
