//! 端末の `zz --wait` の待ち（sans-IO の状態機械）。
//!
//! 動いている zz が `wait` の頼み（[`crate::cli::handoff`]）を受けて開いたら、開いたファイルのタブの ID を
//! [`WaitEvent::Started`] で渡す。タブを閉じるたびに [`WaitEvent::TabClosed`] を渡し、その待ちのタブが尽きたら
//! 返事を頼む（[`WaitEffect::Answer`]。Shell が渡し役に 1 行書く）。
//!
//! - どの待ちにも、返事はちょうど 1 回（返したら忘れる）
//! - 1 つも開けなかった頼み（タブが 0 個）は、すぐ [`WaitOutcome::Unopened`]
//! - 一部だけ開けたら、開けた分を待つ。閉じる順には依らない
//! - 同じタブを 2 つの待ちが待ってよい（そのタブを閉じれば、どちらにも効く）
//! - ウインドウを閉じた・zz を終了した（[`WaitEvent::AllClosed`]）ら、残りの全部に [`WaitOutcome::Closed`]
//! - 待ちの ID は Shell が振る（同じ ID で 2 度始めたら、あとのほうは捨てる）
//!
//! 返事は、始めた順に並べて返す（同じ入力なら同じ順）。

use crate::app::tabs::TabId;
use crate::cli::handoff::WaitOutcome;

/// 待ち 1 つの ID（渡し役 1 つ分。振るのは Shell）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct WaitId(u64);

impl WaitId {
    #[must_use]
    pub fn new(value: u64) -> Self {
        Self(value)
    }

    #[must_use]
    pub fn get(self) -> u64 {
        self.0
    }
}

/// 待ちへの入力
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WaitEvent {
    /// `wait` の頼みを開き終えた。`tabs` は開いた（開いていて選んだ）ファイルのタブ
    Started { wait: WaitId, tabs: Vec<TabId> },
    /// タブを閉じた
    TabClosed(TabId),
    /// ウインドウを閉じた・zz を終了する
    AllClosed,
}

/// 待ちからの依頼
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WaitEffect {
    /// 渡し役に返事をする（その待ちは終わり）
    Answer { wait: WaitId, outcome: WaitOutcome },
}

/// 返事を待っている頼みの並び（始めた順）
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Waits {
    /// 待ちと、まだ閉じていないタブ（同じタブは 1 度だけ）
    waiting: Vec<(WaitId, Vec<TabId>)>,
}

impl Waits {
    /// 入力を受けて、返事の依頼を返す
    pub fn handle(&mut self, event: WaitEvent) -> Vec<WaitEffect> {
        match event {
            WaitEvent::Started { wait, mut tabs } => {
                if self.waiting.iter().any(|(id, _)| *id == wait) {
                    return Vec::new();
                }
                if tabs.is_empty() {
                    return vec![answer(wait, WaitOutcome::Unopened)];
                }
                tabs.sort_unstable();
                tabs.dedup();
                self.waiting.push((wait, tabs));
                Vec::new()
            }
            WaitEvent::TabClosed(closed) => {
                let mut effects = Vec::new();
                self.waiting.retain_mut(|(wait, tabs)| {
                    tabs.retain(|&tab| tab != closed);
                    if tabs.is_empty() {
                        effects.push(answer(*wait, WaitOutcome::Closed));
                    }
                    !tabs.is_empty()
                });
                effects
            }
            WaitEvent::AllClosed => self
                .waiting
                .drain(..)
                .map(|(wait, _)| answer(wait, WaitOutcome::Closed))
                .collect(),
        }
    }

    /// 返事を待っている頼みがないか
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.waiting.is_empty()
    }
}

fn answer(wait: WaitId, outcome: WaitOutcome) -> WaitEffect {
    WaitEffect::Answer { wait, outcome }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use proptest::prelude::*;

    use super::*;

    fn tab(id: u128) -> TabId {
        TabId::new(id)
    }

    fn wait(id: u64) -> WaitId {
        WaitId::new(id)
    }

    fn started(id: u64, tabs: &[u128]) -> WaitEvent {
        WaitEvent::Started {
            wait: wait(id),
            tabs: tabs.iter().copied().map(tab).collect(),
        }
    }

    fn closed(id: u64) -> WaitEffect {
        answer(wait(id), WaitOutcome::Closed)
    }

    #[test]
    fn a_wait_is_answered_when_its_last_tab_is_closed() {
        let mut waits = Waits::default();
        assert_eq!(waits.handle(started(1, &[3, 4])), []);
        assert_eq!(waits.handle(WaitEvent::TabClosed(tab(4))), []);
        // 待っていないタブ
        assert_eq!(waits.handle(WaitEvent::TabClosed(tab(9))), []);
        assert_eq!(waits.handle(WaitEvent::TabClosed(tab(3))), [closed(1)]);
        assert!(waits.is_empty());
        // 返したら忘れる
        assert_eq!(waits.handle(WaitEvent::TabClosed(tab(3))), []);
        assert_eq!(waits.handle(WaitEvent::AllClosed), []);
    }

    #[test]
    fn a_wait_without_tabs_is_answered_unopened_at_once() {
        let mut waits = Waits::default();
        assert_eq!(
            waits.handle(started(1, &[])),
            [answer(wait(1), WaitOutcome::Unopened)]
        );
        assert!(waits.is_empty());
    }

    #[test]
    fn two_waits_may_wait_for_the_same_tab() {
        let mut waits = Waits::default();
        waits.handle(started(1, &[3]));
        waits.handle(started(2, &[3, 5, 3]));
        assert_eq!(waits.handle(WaitEvent::TabClosed(tab(3))), [closed(1)]);
        assert_eq!(waits.handle(WaitEvent::TabClosed(tab(5))), [closed(2)]);
    }

    #[test]
    fn closing_everything_answers_every_wait_in_the_order_they_started() {
        let mut waits = Waits::default();
        waits.handle(started(7, &[1]));
        waits.handle(started(2, &[2, 3]));
        assert_eq!(waits.handle(WaitEvent::AllClosed), [closed(7), closed(2)]);
        assert!(waits.is_empty());
    }

    #[test]
    fn starting_the_same_wait_twice_keeps_the_first() {
        let mut waits = Waits::default();
        waits.handle(started(1, &[3]));
        assert_eq!(waits.handle(started(1, &[])), []);
        assert_eq!(waits.handle(started(1, &[4])), []);
        assert_eq!(waits.handle(WaitEvent::TabClosed(tab(4))), []);
        assert_eq!(waits.handle(WaitEvent::TabClosed(tab(3))), [closed(1)]);
    }

    /// 試す入力の 1 歩。待ちの ID は、試すほうが始めた順に振る（同じ ID で 2 度始めない。Shell と同じ）
    #[derive(Debug, Clone)]
    enum Step {
        Start(Vec<u128>),
        Close(u128),
        CloseAll,
    }

    fn step() -> impl Strategy<Value = Step> {
        prop_oneof![
            4 => proptest::collection::vec(0..8u128, 0..4).prop_map(Step::Start),
            6 => (0..8u128).prop_map(Step::Close),
            1 => Just(Step::CloseAll),
        ]
    }

    proptest! {
        /// どの待ちにも返事はちょうど 1 回（最後に全部を閉じたあと、待ちは残らない）。タブ 0 個で始めた待ちは、
        /// 始めたその場で `Unopened`。ほかは `Closed`
        #[test]
        fn every_wait_is_answered_exactly_once(steps in proptest::collection::vec(step(), 0..24)) {
            let mut waits = Waits::default();
            let mut started_waits: Vec<(WaitId, bool)> = Vec::new();
            let mut answers: BTreeMap<WaitId, Vec<WaitOutcome>> = BTreeMap::new();
            for step in steps.into_iter().chain([Step::CloseAll]) {
                let event = match step {
                    Step::Start(tabs) => {
                        let id = wait(started_waits.len() as u64);
                        started_waits.push((id, tabs.is_empty()));
                        started(id.get(), &tabs)
                    }
                    Step::Close(id) => WaitEvent::TabClosed(tab(id)),
                    Step::CloseAll => WaitEvent::AllClosed,
                };
                let unopened_now = match &event {
                    WaitEvent::Started { wait, tabs } if tabs.is_empty() => Some(*wait),
                    _ => None,
                };
                let effects = waits.handle(event);
                if let Some(wait) = unopened_now {
                    prop_assert_eq!(&effects, &vec![answer(wait, WaitOutcome::Unopened)]);
                }
                for WaitEffect::Answer { wait, outcome } in effects {
                    answers.entry(wait).or_default().push(outcome);
                }
            }
            prop_assert!(waits.is_empty());
            prop_assert_eq!(answers.len(), started_waits.len());
            for (id, empty) in started_waits {
                let expected = if empty { WaitOutcome::Unopened } else { WaitOutcome::Closed };
                prop_assert_eq!(answers.get(&id), Some(&vec![expected]));
            }
        }

        /// 閉じる順に依らない: 待っているタブを、どの順で閉じても `Closed` が 1 回（最後のタブを閉じたとき）
        #[test]
        fn the_order_of_closing_does_not_matter(
            (tabs, closing) in proptest::collection::btree_set(0..8u128, 1..6)
                .prop_map(|tabs| tabs.into_iter().collect::<Vec<_>>())
                .prop_flat_map(|tabs| (Just(tabs.clone()), Just(tabs).prop_shuffle())),
        ) {
            let mut waits = Waits::default();
            waits.handle(started(1, &tabs));
            let mut effects = Vec::new();
            for id in closing {
                prop_assert!(effects.is_empty());
                effects.extend(waits.handle(WaitEvent::TabClosed(tab(id))));
            }
            prop_assert_eq!(effects, vec![closed(1)]);
            prop_assert!(waits.is_empty());
        }
    }
}
