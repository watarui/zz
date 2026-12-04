//! タブの並び（[`Tab`] のスライス）への問い合わせ。
//!
//! 状態は変えない純粋関数だけを置く。並びを変えるのは [`super::tabs::Tabs`]（状態機械）で、
//! ここは「まとめて閉じる対象はどれか」「このタブはピン留めか」のように、Shell が操作の前に知りたいことに答える。
//! どれも total function（並びにない ID を渡しても、空や既定値を返す）。

use super::tabs::{DocumentId, Pin, Tab};

/// まとめて閉じる範囲。`bool` で渡すと呼び出し側で意味が読めないので enum にする
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Others {
    /// 選んでいるタブ以外のすべて
    All,
    /// 選んでいるタブより右
    ToRight,
}

/// 並びの中の位置（0 始まり）
#[must_use]
pub fn position(tabs: &[Tab], id: DocumentId) -> Option<usize> {
    tabs.iter().position(|tab| tab.id == id)
}

/// タブがピン留めか。並びにない ID はピン留めしていない扱い
#[must_use]
pub fn pin_of(tabs: &[Tab], id: DocumentId) -> Pin {
    tabs.iter()
        .find(|tab| tab.id == id)
        .map_or(Pin::Unpinned, |tab| tab.pin)
}

/// 選んでいるタブ以外で閉じてよいタブ（ピン留めしたものは除く）。並びの順で返す。
///
/// [`Others::ToRight`] で選んでいるタブが並びにないときは、[`Others::All`] と同じ
#[must_use]
pub fn closable_others(tabs: &[Tab], selected: DocumentId, scope: Others) -> Vec<DocumentId> {
    let start = match scope {
        Others::All => 0,
        Others::ToRight => position(tabs, selected).map_or(0, |at| at + 1),
    };
    tabs.iter()
        .skip(start)
        .filter(|tab| tab.id != selected && tab.pin == Pin::Unpinned)
        .map(|tab| tab.id)
        .collect()
}

/// ピン留めしていないタブすべて（Vim の `:qa`）。並びの順で返す
#[must_use]
pub fn unpinned(tabs: &[Tab]) -> Vec<DocumentId> {
    tabs.iter()
        .filter(|tab| tab.pin == Pin::Unpinned)
        .map(|tab| tab.id)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn id(n: u128) -> DocumentId {
        DocumentId::new(n)
    }

    fn tab(n: u128, pin: Pin) -> Tab {
        Tab { id: id(n), pin }
    }

    /// ピン留めの 1、ふつうの 2・3・4
    fn sample() -> Vec<Tab> {
        vec![
            tab(1, Pin::Pinned),
            tab(2, Pin::Unpinned),
            tab(3, Pin::Unpinned),
            tab(4, Pin::Unpinned),
        ]
    }

    #[test]
    fn close_others_skips_selected_and_pinned() {
        assert_eq!(
            closable_others(&sample(), id(3), Others::All),
            [id(2), id(4)]
        );
    }

    #[test]
    fn close_to_right_takes_only_tabs_after_selected() {
        assert_eq!(
            closable_others(&sample(), id(2), Others::ToRight),
            [id(3), id(4)]
        );
        assert_eq!(closable_others(&sample(), id(4), Others::ToRight), []);
        // ピン留めしたタブを選んでいても、右のピン留めしていないタブは閉じる
        assert_eq!(
            closable_others(&sample(), id(1), Others::ToRight),
            [id(2), id(3), id(4)]
        );
    }

    #[test]
    fn unknown_selected_closes_every_unpinned_tab() {
        assert_eq!(
            closable_others(&sample(), id(9), Others::ToRight),
            [id(2), id(3), id(4)]
        );
    }

    #[test]
    fn pin_of_unknown_tab_is_unpinned() {
        assert_eq!(pin_of(&sample(), id(1)), Pin::Pinned);
        assert_eq!(pin_of(&sample(), id(2)), Pin::Unpinned);
        assert_eq!(pin_of(&sample(), id(9)), Pin::Unpinned);
    }

    #[test]
    fn unpinned_keeps_order() {
        assert_eq!(unpinned(&sample()), [id(2), id(3), id(4)]);
        assert_eq!(unpinned(&[]), []);
    }

    /// ID が重ならない並び（ピン留めは左に寄せる。`Tabs` の不変条件と同じ形）
    fn tabs() -> impl Strategy<Value = Vec<Tab>> {
        prop::collection::vec(any::<bool>(), 0..12).prop_map(|pins| {
            let mut tabs: Vec<Tab> = pins
                .into_iter()
                .zip(1u128..)
                .map(|(pinned, n)| tab(n, if pinned { Pin::Pinned } else { Pin::Unpinned }))
                .collect();
            tabs.sort_by_key(|tab| tab.pin == Pin::Unpinned);
            tabs
        })
    }

    proptest! {
        /// 閉じる対象に、選んでいるタブとピン留めしたタブは入らない。並びの順を保つ
        #[test]
        fn closable_never_contains_selected_or_pinned(tabs in tabs(), selected in 1u128..14) {
            for scope in [Others::All, Others::ToRight] {
                let ids = closable_others(&tabs, id(selected), scope);
                prop_assert!(!ids.contains(&id(selected)));
                prop_assert!(ids.iter().all(|id| pin_of(&tabs, *id) == Pin::Unpinned));
                let positions: Vec<_> = ids.iter().filter_map(|id| position(&tabs, *id)).collect();
                prop_assert_eq!(positions.len(), ids.len());
                prop_assert!(positions.windows(2).all(|pair| pair[0] < pair[1]));
            }
        }

        /// 「右を閉じる」は「ほかを閉じる」の一部で、選んでいるタブより右だけ
        #[test]
        fn to_right_is_the_tail_of_all(tabs in tabs(), selected in 1u128..14) {
            let all = closable_others(&tabs, id(selected), Others::All);
            let right = closable_others(&tabs, id(selected), Others::ToRight);
            prop_assert!(all.ends_with(&right));
            if let Some(at) = position(&tabs, id(selected)) {
                prop_assert!(right.iter().all(|id| position(&tabs, *id) > Some(at)));
            }
        }

        /// ピン留めしていないタブ = 選んでいるタブ以外の閉じる対象 + （ピン留めしていなければ）選んでいるタブ
        #[test]
        fn unpinned_is_others_plus_selected(tabs in tabs(), selected in 1u128..14) {
            let mut expected = closable_others(&tabs, id(selected), Others::All);
            if position(&tabs, id(selected)).is_some()
                && pin_of(&tabs, id(selected)) == Pin::Unpinned
            {
                expected.push(id(selected));
            }
            let mut actual = unpinned(&tabs);
            expected.sort_unstable();
            actual.sort_unstable();
            prop_assert_eq!(actual, expected);
        }
    }
}
