//! 1 つのウインドウのタブの並び（選択・並べ替え・ピン留め・閉じる）の状態機械。
//!
//! 不変条件（フィールドを公開せず、操作の中で保つ）:
//! - タブは 1 つ以上ある。最後のタブを閉じたら、ウインドウを閉じるよう [`TabsCommand::CloseWindow`] を返す。
//! - 選んでいるタブは並びの中にある（番号で持たず ID で持つ）。
//! - ピン留めしたタブは左端に寄っている（ピン留めしたタブの後ろにピン留めしていないタブだけが並ぶ）。
//! - 前に選んでいたタブ（`Ctrl-^` で戻る先）は、あれば並びの中にあり、選んでいるタブと違う。
//!
//! 閉じる前の確認（未保存の変更があるか）はドキュメントの情報が要るので、
//! Shell が [`super::document::Document::close_check`] で確かめてから [`TabsEvent::Close`] を送る。

/// ドキュメント（タブ）の ID。作るのは Shell（乱数は Core で扱わない）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct DocumentId(u128);

impl DocumentId {
    #[must_use]
    pub fn new(value: u128) -> Self {
        Self(value)
    }

    #[must_use]
    pub fn get(self) -> u128 {
        self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pin {
    Pinned,
    Unpinned,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tab {
    pub id: DocumentId,
    pub pin: Pin,
}

/// 閉じ方
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloseMode {
    /// `Cmd-W` や閉じるボタン。ピン留めしたタブは閉じない
    Normal,
    /// ピン留めしていても閉じる（メニューから明示したとき）
    Force,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TabsEvent {
    /// 新しいタブを選んでいるタブの右（ピン留めしたタブより右）に開く
    Open(DocumentId),
    Select(DocumentId),
    /// `Cmd-1`〜`Cmd-8` はその番号（0 始まりで渡す）、`Cmd-9` は [`TabsEvent::SelectLast`]
    SelectIndex(usize),
    SelectLast,
    /// 前に選んでいたタブ（Vim の `Ctrl-^`）。閉じていたら・まだなければ何もしない
    SelectAlternate,
    /// 右（左）隣のタブ。端では反対の端へ
    SelectNext,
    SelectPrevious,
    /// ドラッグでの並べ替え。ピン留めしたタブとしていないタブの境は越えない
    Move {
        id: DocumentId,
        to: usize,
    },
    TogglePin(DocumentId),
    Close(DocumentId, CloseMode),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TabsCommand {
    /// このタブのドキュメントを見せる
    Show(DocumentId),
    /// このドキュメントを片付ける（タブを閉じた）
    Discard(DocumentId),
    /// 最後のタブを閉じたので、ウインドウを閉じる
    CloseWindow,
    /// ピン留めしたタブは閉じない
    PinnedNotClosed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tabs {
    /// 左からのタブの並び
    order: Vec<Tab>,
    selected: DocumentId,
    /// 前に選んでいたタブ（[`TabsEvent::SelectAlternate`]）。閉じたら忘れる
    alternate: Option<DocumentId>,
}

impl Tabs {
    /// タブ 1 つで始める
    #[must_use]
    pub fn new(first: DocumentId) -> Self {
        Self {
            order: vec![Tab {
                id: first,
                pin: Pin::Unpinned,
            }],
            selected: first,
            alternate: None,
        }
    }

    /// 保存しておいた並びから戻す（smart constructor）。空なら `None`。
    /// 同じ ID は最初のものだけ残し、ピン留めしたタブを左に寄せ、選んでいたタブがなければ先頭を選ぶ
    #[must_use]
    pub fn restore(tabs: &[Tab], selected: Option<DocumentId>) -> Option<Self> {
        let mut unique: Vec<Tab> = Vec::with_capacity(tabs.len());
        for tab in tabs {
            if !unique.iter().any(|kept| kept.id == tab.id) {
                unique.push(*tab);
            }
        }
        // 安定ソートなので、ピン留めの中・外の順は保つ
        unique.sort_by_key(|tab| tab.pin == Pin::Unpinned);
        let first = unique.first()?.id;
        let selected = selected
            .filter(|id| unique.iter().any(|tab| tab.id == *id))
            .unwrap_or(first);
        Some(Self {
            order: unique,
            selected,
            alternate: None,
        })
    }

    #[must_use]
    pub fn tabs(&self) -> &[Tab] {
        &self.order
    }

    #[must_use]
    pub fn selected(&self) -> DocumentId {
        self.selected
    }

    /// 選んでいるタブに近い順（選んでいるタブ・左へ・右へ）に探した、`keep` を満たす最初のタブ。
    ///
    /// セッションに残さないタブ（差分ビューア）を選んで終了したとき、次の起動で選ぶタブを決めるのに使う
    #[must_use]
    pub fn nearest_selected(&self, keep: impl Fn(DocumentId) -> bool) -> Option<DocumentId> {
        let at = self.index_of(self.selected)?;
        let (left, right) = self.order.split_at(at + 1);
        left.iter()
            .rev()
            .chain(right)
            .map(|tab| tab.id)
            .find(|&id| keep(id))
    }

    fn index_of(&self, id: DocumentId) -> Option<usize> {
        self.order.iter().position(|tab| tab.id == id)
    }

    fn pinned_count(&self) -> usize {
        self.order.partition_point(|tab| tab.pin == Pin::Pinned)
    }

    fn select(&mut self, id: DocumentId) -> Vec<TabsCommand> {
        if self.index_of(id).is_none() || id == self.selected {
            return Vec::new();
        }
        self.alternate = Some(self.selected);
        self.selected = id;
        vec![TabsCommand::Show(id)]
    }

    fn select_at(&mut self, index: usize) -> Vec<TabsCommand> {
        match self.order.get(index) {
            Some(tab) => self.select(tab.id),
            None => Vec::new(),
        }
    }

    pub fn handle(&mut self, event: TabsEvent) -> Vec<TabsCommand> {
        match event {
            TabsEvent::Open(id) => {
                if self.index_of(id).is_some() {
                    return self.select(id);
                }
                let after = self.index_of(self.selected).map_or(0, |index| index + 1);
                let at = after.max(self.pinned_count()).min(self.order.len());
                self.order.insert(
                    at,
                    Tab {
                        id,
                        pin: Pin::Unpinned,
                    },
                );
                self.select(id)
            }
            TabsEvent::Select(id) => self.select(id),
            TabsEvent::SelectIndex(index) => self.select_at(index),
            TabsEvent::SelectLast => self.select_at(self.order.len() - 1),
            TabsEvent::SelectAlternate => match self.alternate {
                Some(id) => self.select(id),
                None => Vec::new(),
            },
            TabsEvent::SelectNext | TabsEvent::SelectPrevious => {
                let len = self.order.len();
                let current = self.index_of(self.selected).unwrap_or(0);
                let next = if event == TabsEvent::SelectNext {
                    (current + 1) % len
                } else {
                    (current + len - 1) % len
                };
                self.select_at(next)
            }
            TabsEvent::Move { id, to } => {
                let Some(from) = self.index_of(id) else {
                    return Vec::new();
                };
                let tab = self.order.remove(from);
                let pinned = self.pinned_count();
                // ピン留めの中なら左側、外なら右側に収める
                let to = match tab.pin {
                    Pin::Pinned => to.min(pinned),
                    Pin::Unpinned => to.clamp(pinned, self.order.len()),
                };
                self.order.insert(to, tab);
                Vec::new()
            }
            TabsEvent::TogglePin(id) => {
                let Some(from) = self.index_of(id) else {
                    return Vec::new();
                };
                let mut tab = self.order.remove(from);
                let pinned = self.pinned_count();
                // ピン留めしたらピン留めの列の右端へ、外したらピン留めの列のすぐ右へ
                tab.pin = match tab.pin {
                    Pin::Pinned => Pin::Unpinned,
                    Pin::Unpinned => Pin::Pinned,
                };
                self.order.insert(pinned, tab);
                Vec::new()
            }
            TabsEvent::Close(id, mode) => self.close(id, mode),
        }
    }

    fn close(&mut self, id: DocumentId, mode: CloseMode) -> Vec<TabsCommand> {
        let Some(index) = self.index_of(id) else {
            return Vec::new();
        };
        if mode == CloseMode::Normal && self.order[index].pin == Pin::Pinned {
            return vec![TabsCommand::PinnedNotClosed];
        }
        if self.order.len() == 1 {
            // タブを空にはしない（不変条件）。ウインドウごと閉じてもらう
            return vec![TabsCommand::Discard(id), TabsCommand::CloseWindow];
        }
        self.order.remove(index);
        let mut commands = vec![TabsCommand::Discard(id)];
        if id == self.selected {
            // 右隣、なければ左隣を選ぶ（前に選んでいたタブは、選び直したタブでなければそのまま）
            let next = self.order[index.min(self.order.len() - 1)].id;
            self.selected = next;
            commands.push(TabsCommand::Show(next));
        }
        if self
            .alternate
            .is_some_and(|alternate| alternate == id || alternate == self.selected)
        {
            self.alternate = None;
        }
        commands
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn id(n: u128) -> DocumentId {
        DocumentId::new(n)
    }

    /// 1 から `count` までのタブを開き、1 を選んだ並び
    fn tabs(count: u128) -> Tabs {
        let mut tabs = Tabs::new(id(1));
        for n in 2..=count {
            tabs.handle(TabsEvent::Open(id(n)));
        }
        tabs.handle(TabsEvent::Select(id(1)));
        tabs
    }

    fn order(tabs: &Tabs) -> Vec<u128> {
        tabs.tabs().iter().map(|tab| tab.id.get()).collect()
    }

    #[test]
    fn nearest_selected_looks_at_the_selected_tab_then_left_then_right() {
        let mut tabs = tabs(4);
        tabs.handle(TabsEvent::Select(id(3)));
        assert_eq!(tabs.nearest_selected(|_| true), Some(id(3)));
        assert_eq!(tabs.nearest_selected(|tab| tab != id(3)), Some(id(2)));
        assert_eq!(tabs.nearest_selected(|tab| tab == id(4)), Some(id(4)));
        assert_eq!(tabs.nearest_selected(|_| false), None);
    }

    #[test]
    fn new_tab_opens_right_of_selected() {
        let mut tabs = tabs(3);
        assert_eq!(
            tabs.handle(TabsEvent::Open(id(9))),
            [TabsCommand::Show(id(9))]
        );
        assert_eq!(order(&tabs), [1, 9, 2, 3]);
        assert_eq!(tabs.selected(), id(9));
        // 開いているものはそれを選ぶだけ
        assert_eq!(
            tabs.handle(TabsEvent::Open(id(3))),
            [TabsCommand::Show(id(3))]
        );
        assert_eq!(order(&tabs), [1, 9, 2, 3]);
    }

    #[test]
    fn select_by_index() {
        let mut tabs = tabs(4);
        assert_eq!(
            tabs.handle(TabsEvent::SelectIndex(2)),
            [TabsCommand::Show(id(3))]
        );
        assert_eq!(tabs.handle(TabsEvent::SelectIndex(8)), []);
        assert_eq!(
            tabs.handle(TabsEvent::SelectLast),
            [TabsCommand::Show(id(4))]
        );
        // 端では反対の端へ
        assert_eq!(
            tabs.handle(TabsEvent::SelectNext),
            [TabsCommand::Show(id(1))]
        );
        assert_eq!(
            tabs.handle(TabsEvent::SelectPrevious),
            [TabsCommand::Show(id(4))]
        );
    }

    #[test]
    fn closing_selects_right_neighbor_or_left_if_last() {
        let mut tabs = tabs(3);
        tabs.handle(TabsEvent::Select(id(2)));
        assert_eq!(
            tabs.handle(TabsEvent::Close(id(2), CloseMode::Normal)),
            [TabsCommand::Discard(id(2)), TabsCommand::Show(id(3))]
        );
        assert_eq!(
            tabs.handle(TabsEvent::Close(id(3), CloseMode::Normal)),
            [TabsCommand::Discard(id(3)), TabsCommand::Show(id(1))]
        );
        // 選んでいないタブを閉じても選択は変わらない
        let mut other = self::tabs(2);
        assert_eq!(
            other.handle(TabsEvent::Close(id(2), CloseMode::Normal)),
            [TabsCommand::Discard(id(2))]
        );
        assert_eq!(other.selected(), id(1));
    }

    #[test]
    fn closing_last_tab_closes_window() {
        let mut tabs = tabs(1);
        assert_eq!(
            tabs.handle(TabsEvent::Close(id(1), CloseMode::Normal)),
            [TabsCommand::Discard(id(1)), TabsCommand::CloseWindow]
        );
        assert_eq!(tabs.tabs().len(), 1, "並びは空にしない");
    }

    #[test]
    fn pinned_tabs_move_left_and_resist_normal_close() {
        let mut tabs = tabs(3);
        tabs.handle(TabsEvent::TogglePin(id(3)));
        assert_eq!(order(&tabs), [3, 1, 2]);
        assert_eq!(tabs.tabs()[0].pin, Pin::Pinned);
        assert_eq!(
            tabs.handle(TabsEvent::Close(id(3), CloseMode::Normal)),
            [TabsCommand::PinnedNotClosed]
        );
        // 新しいタブはピン留めより右に開く
        tabs.handle(TabsEvent::Select(id(3)));
        tabs.handle(TabsEvent::Open(id(4)));
        assert_eq!(order(&tabs), [3, 4, 1, 2]);
        // 外すとピン留めの列のすぐ右へ
        tabs.handle(TabsEvent::TogglePin(id(2)));
        assert_eq!(order(&tabs), [3, 2, 4, 1]);
        tabs.handle(TabsEvent::TogglePin(id(3)));
        assert_eq!(order(&tabs), [2, 3, 4, 1]);
        assert_eq!(
            tabs.handle(TabsEvent::Close(id(2), CloseMode::Force)),
            [TabsCommand::Discard(id(2))]
        );
    }

    #[test]
    fn reorder_stays_within_pin_boundary() {
        let mut tabs = tabs(4);
        tabs.handle(TabsEvent::TogglePin(id(1)));
        tabs.handle(TabsEvent::Move { id: id(4), to: 0 });
        assert_eq!(order(&tabs), [1, 4, 2, 3]);
        tabs.handle(TabsEvent::Move { id: id(1), to: 3 });
        assert_eq!(order(&tabs), [1, 4, 2, 3]);
        tabs.handle(TabsEvent::Move { id: id(4), to: 99 });
        assert_eq!(order(&tabs), [1, 2, 3, 4]);
    }

    #[test]
    fn restore_from_saved_order() {
        let tab = |n, pin| Tab { id: id(n), pin };
        let restored = Tabs::restore(
            &[
                tab(1, Pin::Unpinned),
                tab(2, Pin::Pinned),
                tab(1, Pin::Pinned),
                tab(3, Pin::Unpinned),
            ],
            Some(id(9)),
        )
        .unwrap();
        assert_eq!(order(&restored), [2, 1, 3]);
        assert_eq!(restored.selected(), id(2));
        assert_eq!(Tabs::restore(&[], None), None);
    }

    /// `Ctrl-^`: 前に選んでいたタブへ行き来する。まだないとき・そのタブを閉じたあとは何もしない
    #[test]
    fn select_alternate_goes_back_to_the_tab_selected_before() {
        let mut tabs = tabs(3);
        // `tabs` は 3 を開いてから 1 を選んでいる
        assert_eq!(
            tabs.handle(TabsEvent::SelectAlternate),
            [TabsCommand::Show(id(3))]
        );
        assert_eq!(
            tabs.handle(TabsEvent::SelectAlternate),
            [TabsCommand::Show(id(1))]
        );
        tabs.handle(TabsEvent::SelectNext);
        assert_eq!(
            tabs.handle(TabsEvent::SelectAlternate),
            [TabsCommand::Show(id(1))]
        );
        // 前に選んでいたタブ（2）を閉じたら忘れる
        tabs.handle(TabsEvent::Close(id(2), CloseMode::Normal));
        assert_eq!(tabs.handle(TabsEvent::SelectAlternate), []);
        assert_eq!(tabs.selected(), id(1));
        // 選んでいるタブを閉じて隣を選んでも、前に選んでいたタブはそのまま
        tabs.handle(TabsEvent::Open(id(4)));
        assert_eq!(order(&tabs), [1, 4, 3]);
        tabs.handle(TabsEvent::Close(id(4), CloseMode::Normal));
        assert_eq!(tabs.selected(), id(3));
        assert_eq!(
            tabs.handle(TabsEvent::SelectAlternate),
            [TabsCommand::Show(id(1))]
        );
        assert_eq!(Tabs::new(id(1)).handle(TabsEvent::SelectAlternate), []);
    }

    fn event() -> impl Strategy<Value = TabsEvent> {
        let id = (1u128..6).prop_map(DocumentId::new);
        let mode = prop_oneof![Just(CloseMode::Normal), Just(CloseMode::Force)];
        prop_oneof![
            id.clone().prop_map(TabsEvent::Open),
            id.clone().prop_map(TabsEvent::Select),
            (0usize..8).prop_map(TabsEvent::SelectIndex),
            Just(TabsEvent::SelectLast),
            Just(TabsEvent::SelectNext),
            Just(TabsEvent::SelectPrevious),
            Just(TabsEvent::SelectAlternate),
            (id.clone(), 0usize..8).prop_map(|(id, to)| TabsEvent::Move { id, to }),
            id.clone().prop_map(TabsEvent::TogglePin),
            (id, mode).prop_map(|(id, mode)| TabsEvent::Close(id, mode)),
        ]
    }

    proptest! {
        /// どんな操作のあとも、タブは 1 つ以上・ID は重ならない・選択は並びの中・ピン留めは左端・
        /// 前に選んでいたタブは並びの中で、選んでいるタブと違う
        #[test]
        fn keeps_invariants(events in prop::collection::vec(event(), 0..40)) {
            let mut tabs = Tabs::new(id(1));
            for event in events {
                tabs.handle(event);
                let ids = order(&tabs);
                prop_assert!(!ids.is_empty());
                let mut unique = ids.clone();
                unique.sort_unstable();
                unique.dedup();
                prop_assert_eq!(unique.len(), ids.len());
                prop_assert!(ids.contains(&tabs.selected().get()));
                let pinned = tabs.pinned_count();
                prop_assert!(tabs.tabs()[pinned..].iter().all(|tab| tab.pin == Pin::Unpinned));
                if let Some(alternate) = tabs.alternate {
                    prop_assert!(ids.contains(&alternate.get()));
                    prop_assert_ne!(alternate, tabs.selected());
                }
            }
        }
    }
}
