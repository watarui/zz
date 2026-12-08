//! タブバーのスタイル（`window.tab_style`）: 選んでいないタブの名前をどこまで出すか。
//!
//! ファイル名が長いとタブバーがすぐに溢れるので、選んでいないタブの名前を短くできるようにする。
//! 選んでいるタブはどのスタイルでも [`TabStyle::MAX_WIDTH`] 桁まで出す（今どれを開いているかは、いつも読める）。
//! それより長い名前は、どのスタイルでも、選んでいるタブでも切り詰める（長い名前 1 つで、ほかのタブが
//! タブバーから押し出されないように）。
//! 差分のタブの名前（`左 ↔ 右`）は、左右を別々に短くして、間の `↔` は必ず残す（何と何を比べているタブかが分かる）。

use std::borrow::Cow;
use std::fmt;

use super::ConfigEnum;
use crate::text::shorten::{display_width, shorten_middle};

/// 差分のタブの名前で、左右の名前の間に置く区切り
const PAIR_SEPARATOR: &str = " ↔ ";

/// タブの名前。切り詰めるときの単位で分けて持つ（差分のタブは左右の名前を別々に切るので、1 つの文字列にしない）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TabTitle<'a> {
    /// ファイル・無題のタブの名前
    Name(&'a str),
    /// 差分のタブ: 画面の左（上）と右（下）の名前。`左 ↔ 右` と出す
    Pair { left: &'a str, right: &'a str },
}

/// 全部の名前（切り詰めない。差分のタブは `左 ↔ 右`）
impl fmt::Display for TabTitle<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Name(name) => f.write_str(name),
            Self::Pair { left, right } => write!(f, "{left}{PAIR_SEPARATOR}{right}"),
        }
    }
}

/// タブバーのスタイル
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum TabStyle {
    /// 名前をそのまま出す（[`Self::MAX_WIDTH`] 桁まで）
    #[default]
    Full,
    /// 選んでいないタブの名前を [`Self::FLEXIBLE_WIDTH`] 桁に切り詰める
    Flexible,
    /// 選んでいないタブの名前を [`Self::MINIMAL_WIDTH`] 桁に切り詰める
    Minimal,
}

impl ConfigEnum for TabStyle {
    const CHOICES: &[(&str, Self)] = &[
        ("full", Self::Full),
        ("flexible", Self::Flexible),
        ("minimal", Self::Minimal),
    ];
}

impl TabStyle {
    /// どのタブにも出す幅の上限（半角の桁数。全角は 2 桁）。選んでいるタブと `full` のタブもここまで。
    /// タブの文字（12.5px）で 300px ほど
    pub const MAX_WIDTH: usize = 40;
    /// `flexible` で選んでいないタブに出す幅
    pub const FLEXIBLE_WIDTH: usize = 16;
    /// `minimal` で選んでいないタブに出す幅
    pub const MINIMAL_WIDTH: usize = 8;

    /// 次のスタイル（full → flexible → minimal → full と回る）
    #[must_use]
    pub const fn next(self) -> Self {
        match self {
            Self::Full => Self::Flexible,
            Self::Flexible => Self::Minimal,
            Self::Minimal => Self::Full,
        }
    }

    /// 設定ファイルに書く名前
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Full => "full",
            Self::Flexible => "flexible",
            Self::Minimal => "minimal",
        }
    }

    /// タブに出す名前。選んでいるタブ（`selected`）は [`Self::MAX_WIDTH`] 桁まで出し、ほかはスタイルの幅に
    /// 切り詰める（中ほどを `…` にして、拡張子は残す。差分のタブは左右を別々に切り、`↔` は残す）。
    /// 幅に収まる名前は写さない
    #[must_use]
    pub fn label(self, title: TabTitle<'_>, selected: bool) -> Cow<'_, str> {
        let width = match self {
            Self::Full => Self::MAX_WIDTH,
            _ if selected => Self::MAX_WIDTH,
            Self::Flexible => Self::FLEXIBLE_WIDTH,
            Self::Minimal => Self::MINIMAL_WIDTH,
        };
        match title {
            TabTitle::Name(name) => shorten_middle(name, width),
            TabTitle::Pair { left, right } => Cow::Owned(shorten_pair(left, right, width)),
        }
    }
}

/// `左 ↔ 右` を幅 `max` 以下にする。区切りを除いた幅を左右で半分ずつ分け、片方が半分に収まるなら、
/// 余った分をもう片方に回す。それぞれは [`shorten_middle`] で切る（拡張子は残る）。
///
/// 左右とも `…` だけにしても区切りと合わせて 5 桁は要るので、`max` が 5 より小さいときは 5 桁になる
fn shorten_pair(left: &str, right: &str, max: usize) -> String {
    let (left_width, right_width) = (display_width(left), display_width(right));
    let separator = display_width(PAIR_SEPARATOR);
    if left_width + separator + right_width <= max {
        return format!("{left}{PAIR_SEPARATOR}{right}");
    }
    let budget = max.saturating_sub(separator);
    let half = budget / 2;
    let (left_max, right_max) = if right_width <= half {
        (budget - right_width, right_width)
    } else if left_width <= budget - half {
        (left_width, budget - left_width)
    } else {
        (budget - half, half)
    };
    format!(
        "{}{PAIR_SEPARATOR}{}",
        shorten_middle(left, left_max),
        shorten_middle(right, right_max)
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    const LONG: &str = "very-long-file-name.rs";

    fn name(name: &str) -> TabTitle<'_> {
        TabTitle::Name(name)
    }

    fn pair<'a>(left: &'a str, right: &'a str) -> TabTitle<'a> {
        TabTitle::Pair { left, right }
    }

    /// タブバーに収まらないほど長い名前（[`TabStyle::MAX_WIDTH`] 桁を超える）
    const TOO_LONG: &str = "quarterly-sales-report-2026-q4-draft-for-the-board-review-v3.md";

    #[test]
    fn full_shows_the_whole_name() {
        assert_eq!(TabStyle::Full.label(name(LONG), false), LONG);
        assert_eq!(TabStyle::Full.label(name(LONG), true), LONG);
    }

    /// どのスタイルでも、選んでいるタブでも、上限を超える名前は上限の幅に切り詰める（拡張子は残す）
    #[test]
    fn every_tab_stops_at_the_max_width() {
        let shortened = "quarterly-sales-repo…-board-review-v3.md";
        assert_eq!(display_width(shortened), TabStyle::MAX_WIDTH);
        for style in [TabStyle::Full, TabStyle::Flexible, TabStyle::Minimal] {
            assert_eq!(style.label(name(TOO_LONG), true), shortened, "{style:?}");
        }
        assert_eq!(TabStyle::Full.label(name(TOO_LONG), false), shortened);
    }

    #[test]
    fn other_styles_shorten_only_the_tabs_that_are_not_selected() {
        assert_eq!(
            TabStyle::Flexible.label(name(LONG), false),
            "very-lon…name.rs"
        );
        assert_eq!(TabStyle::Minimal.label(name(LONG), false), "very….rs");
        assert_eq!(TabStyle::Flexible.label(name(LONG), true), LONG);
        assert_eq!(TabStyle::Minimal.label(name(LONG), true), LONG);
        // 短い名前はどのスタイルでも変わらない
        assert_eq!(TabStyle::Minimal.label(name("main.rs"), false), "main.rs");
    }

    /// 差分のタブは左右を別々に切り詰め、間の `↔` は残す。選んでいるタブと full では上限の幅まで出す
    #[test]
    fn diff_tabs_shorten_each_side_and_keep_the_arrow() {
        let saved = pair("very-long-file-name.rs (saved)", LONG);
        let whole = "very-long-file-name.rs (saved) ↔ very-long-file-name.rs";
        assert_eq!(saved.to_string(), whole);
        let within_max = "very-long…s (saved) ↔ very-long…-name.rs";
        assert_eq!(display_width(within_max), TabStyle::MAX_WIDTH);
        assert_eq!(TabStyle::Full.label(saved, false), within_max);
        assert_eq!(TabStyle::Flexible.label(saved, true), within_max);
        let fits = pair("a.txt", LONG);
        assert_eq!(
            TabStyle::Full.label(fits, false),
            "a.txt ↔ very-long-file-name.rs"
        );
        assert_eq!(TabStyle::Flexible.label(saved, false), "ver…ed) ↔ ve….rs");
        assert_eq!(TabStyle::Minimal.label(saved, false), "v…) ↔ v…");
        // 片方が短ければ、余った幅はもう片方に回す
        assert_eq!(
            TabStyle::Flexible.label(pair("a.txt", LONG), false),
            "a.txt ↔ very….rs"
        );
        // どちらも半分に収まらなければ半分ずつ（左が 1 桁多い）
        assert_eq!(
            TabStyle::Flexible.label(pair(LONG, "Clipboard"), false),
            "ver….rs ↔ Cli…rd"
        );
        // 収まるならそのまま
        assert_eq!(TabStyle::Minimal.label(pair("a", "b"), false), "a ↔ b");
    }

    /// 名前に出てきそうな文字（半角・全角・記号・結合文字・絵文字）。`↔` と `…` は含めない
    fn side() -> impl Strategy<Value = String> {
        proptest::collection::vec(
            prop_oneof![
                "[a-zA-Z0-9]",
                "[-_. ()]",
                "[ぁ-んァ-ヶ一-龠]",
                Just("e\u{301}".to_string()),
                Just("👨‍👩‍👧".to_string()),
            ],
            0..40,
        )
        .prop_map(|parts| parts.concat())
    }

    /// 切り詰めた片側（`shown`）は、元の名前（`original`）そのままか、元の先頭と末尾を `…` でつないだもの
    fn keeps_both_ends(shown: &str, original: &str) -> bool {
        shown == original
            || shown
                .split_once('…')
                .is_some_and(|(head, tail)| original.starts_with(head) && original.ends_with(tail))
    }

    proptest! {
        /// 結果には必ず `↔` が 1 つ入り、幅は上限を超えない（左右とも `…` だけの 5 桁より狭くはしない）
        #[test]
        fn a_pair_keeps_the_arrow_within_the_limit(left in side(), right in side(), max in 0usize..48) {
            let shown = shorten_pair(&left, &right, max);
            prop_assert_eq!(shown.matches('↔').count(), 1, "{:?}", shown);
            prop_assert!(shown.contains(PAIR_SEPARATOR), "{shown:?}");
            prop_assert!(display_width(&shown) <= max.max(5), "{shown:?}");
        }

        /// 収まるなら全部の名前のまま。収まらなくても、左右はそれぞれ元の名前の先頭と末尾を残す
        #[test]
        fn each_side_is_shortened_on_its_own(left in side(), right in side(), max in 0usize..48) {
            let shown = shorten_pair(&left, &right, max);
            let whole = pair(&left, &right).to_string();
            if display_width(&whole) <= max {
                prop_assert_eq!(&shown, &whole);
            }
            let (shown_left, shown_right) = shown.split_once(PAIR_SEPARATOR).unwrap();
            prop_assert!(keeps_both_ends(shown_left, &left), "{shown:?}");
            prop_assert!(keeps_both_ends(shown_right, &right), "{shown:?}");
        }

        /// 幅を半分ずつ分け、半分に収まる側はそのまま残す（余った幅はもう片方が使う）
        #[test]
        fn a_side_that_fits_in_its_half_stays(left in side(), right in side(), max in 5usize..48) {
            let shown = shorten_pair(&left, &right, max);
            let (shown_left, shown_right) = shown.split_once(PAIR_SEPARATOR).unwrap();
            let budget = max - display_width(PAIR_SEPARATOR);
            if display_width(&right) <= budget / 2 {
                prop_assert_eq!(shown_right, right.as_str());
            }
            if display_width(&left) <= budget - budget / 2 {
                prop_assert_eq!(shown_left, left.as_str());
            }
        }
    }

    proptest! {
        /// どのスタイルでも、選んでいてもいなくても、名前は上限の幅を超えない
        #[test]
        fn no_tab_is_wider_than_the_max(title in side(), selected in any::<bool>()) {
            for style in [TabStyle::Full, TabStyle::Flexible, TabStyle::Minimal] {
                let shown = style.label(name(&title), selected);
                prop_assert!(display_width(&shown) <= TabStyle::MAX_WIDTH, "{style:?} {shown:?}");
            }
        }
    }

    #[test]
    fn next_goes_around_all_styles() {
        let mut style = TabStyle::default();
        let mut seen = Vec::new();
        for _ in 0..TabStyle::CHOICES.len() {
            seen.push(style);
            style = style.next();
        }
        assert_eq!(
            seen,
            [TabStyle::Full, TabStyle::Flexible, TabStyle::Minimal]
        );
        assert_eq!(style, TabStyle::Full);
    }

    /// 知らせに出す名前は、設定ファイルに書く名前と同じ
    #[test]
    fn names_match_the_config_choices() {
        for (name, style) in TabStyle::CHOICES {
            assert_eq!(style.name(), *name);
        }
    }
}
