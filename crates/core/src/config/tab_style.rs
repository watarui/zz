//! タブバーのスタイル（`window.tab_style`）: 選んでいないタブの名前をどこまで出すか。
//!
//! ファイル名が長いとタブバーがすぐに溢れるので、選んでいないタブの名前を短くできるようにする。
//! 選んでいるタブはどのスタイルでも [`TabStyle::MAX_WIDTH`] 桁まで出す（今どれを開いているかは、いつも読める）。
//! それより長い名前は、どのスタイルでも、選んでいるタブでも切り詰める（長い名前 1 つで、ほかのタブが
//! タブバーから押し出されないように）。
//! 差分のタブの名前（`左 ↔ 右`）は、左右を別々に短くして、間の `↔` は必ず残す（何と何を比べているタブかが分かる）。
//! 片側の名前に添えた版の目印（` (saved)` など）は、名前だけを切って残す。
//! 無題のタブの名前（本文の最初の行）は、拡張子を探さずに末尾を切る。

use std::borrow::Cow;
use std::fmt;

use super::ConfigEnum;
use crate::text::shorten::{display_width, shorten_end, shorten_middle};

/// 差分のタブの名前で、左右の名前の間に置く区切り
const PAIR_SEPARATOR: &str = " ↔ ";

/// タブの名前。切り詰めるときの単位で分けて持つ（差分のタブは左右の名前を別々に切るので、1 つの文字列にしない）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TabTitle<'a> {
    /// ファイルの名前（と、空の無題のタブの「Untitled」）。真ん中を切り、拡張子は残す
    Name(&'a str),
    /// 無題のタブの最初の空でない行（切り詰めていないもの）。末尾を切る
    Line(&'a str),
    /// 差分のタブ: 画面の左（上）と右（下）の名前。`左 ↔ 右` と出す
    Pair {
        left: &'a SideTitle,
        right: &'a SideTitle,
    },
}

/// 全部の名前（切り詰めない。差分のタブは `左 ↔ 右`）
impl fmt::Display for TabTitle<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Name(text) | Self::Line(text) => f.write_str(text),
            Self::Pair { left, right } => write!(f, "{left}{PAIR_SEPARATOR}{right}"),
        }
    }
}

/// 差分の片側の名前: ファイル・タブの名前と、その後ろに添える版の目印（` (saved)`・` (HEAD)`。なければ空）。
///
/// タブバーで切り詰めるときは名前だけを切り、目印は残す（名前と目印を 1 つの文字列にすると、真ん中で切ったときに
/// 名前の拡張子が消える）。目印も入らないほど狭いときだけ、目印ごと切る
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SideTitle {
    name: String,
    version: String,
}

impl SideTitle {
    /// 版の目印を添えた名前（`version` は画面の言語に訳したもの）
    #[must_use]
    pub fn versioned(name: impl Into<String>, version: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            version: version.into(),
        }
    }

    /// 版の目印を除いた名前
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// 幅 `max` 以下にする（名前だけを [`shorten_middle`] で切り、目印は残す。目印も入らなければ全体を切る）
    fn shortened(&self, max: usize) -> String {
        let version = display_width(&self.version);
        if display_width(&self.name) + version <= max {
            return self.to_string();
        }
        if version < max {
            return format!(
                "{}{}",
                shorten_middle(&self.name, max - version),
                self.version
            );
        }
        shorten_middle(&self.to_string(), max).into_owned()
    }
}

/// 目印のない名前
impl From<String> for SideTitle {
    fn from(name: String) -> Self {
        Self {
            name,
            version: String::new(),
        }
    }
}

/// 目印のない名前
impl From<&str> for SideTitle {
    fn from(name: &str) -> Self {
        Self::from(name.to_string())
    }
}

/// 全部の名前（名前のあとに目印）
impl fmt::Display for SideTitle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}{}", self.name, self.version)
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
    /// 切り詰める（ファイルの名前は中ほどを `…` にして、拡張子は残す。無題のタブの最初の行は末尾を切る。
    /// 差分のタブは左右を別々に切り、`↔` は残す）。幅に収まる名前は写さない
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
            TabTitle::Line(line) => shorten_end(line, width),
            TabTitle::Pair { left, right } => Cow::Owned(shorten_pair(left, right, width)),
        }
    }
}

/// `左 ↔ 右` を幅 `max` 以下にする。区切りを除いた幅を左右で半分ずつ分け、片方が半分に収まるなら、
/// 余った分をもう片方に回す。それぞれは [`SideTitle::shortened`] で切る（拡張子と版の目印は残る）。
///
/// 左右とも `…` だけにしても区切りと合わせて 5 桁は要るので、`max` が 5 より小さいときは 5 桁になる
fn shorten_pair(left: &SideTitle, right: &SideTitle, max: usize) -> String {
    let (left_width, right_width) = (
        display_width(&left.to_string()),
        display_width(&right.to_string()),
    );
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
        left.shortened(left_max),
        right.shortened(right_max)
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

    fn pair<'a>(left: &'a SideTitle, right: &'a SideTitle) -> TabTitle<'a> {
        TabTitle::Pair { left, right }
    }

    fn plain(name: &str) -> SideTitle {
        SideTitle::from(name)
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
        let (long, other) = (plain(LONG), plain(LONG));
        let both = pair(&long, &other);
        assert_eq!(
            both.to_string(),
            "very-long-file-name.rs ↔ very-long-file-name.rs"
        );
        let within_max = "very-long…e-name.rs ↔ very-long…-name.rs";
        assert_eq!(display_width(within_max), TabStyle::MAX_WIDTH);
        assert_eq!(TabStyle::Full.label(both, false), within_max);
        assert_eq!(TabStyle::Flexible.label(both, true), within_max);
        let (a, clipboard) = (plain("a.txt"), plain("Clipboard"));
        assert_eq!(
            TabStyle::Full.label(pair(&a, &long), false),
            "a.txt ↔ very-long-file-name.rs"
        );
        assert_eq!(TabStyle::Flexible.label(both, false), "ver….rs ↔ ve….rs");
        assert_eq!(TabStyle::Minimal.label(both, false), "v…s ↔ v…");
        // 片方が短ければ、余った幅はもう片方に回す
        assert_eq!(
            TabStyle::Flexible.label(pair(&a, &long), false),
            "a.txt ↔ very….rs"
        );
        // どちらも半分に収まらなければ半分ずつ（左が 1 桁多い）
        assert_eq!(
            TabStyle::Flexible.label(pair(&long, &clipboard), false),
            "ver….rs ↔ Cli…rd"
        );
        // 収まるならそのまま
        let (one, two) = (plain("a"), plain("b"));
        assert_eq!(TabStyle::Minimal.label(pair(&one, &two), false), "a ↔ b");
    }

    /// 版の目印（` (saved)`）を添えた側は、名前だけを切って目印を残す（拡張子も残る）。目印も入らないほど
    /// 狭いときだけ、目印ごと切る
    #[test]
    fn diff_tabs_keep_the_version_after_the_name() {
        let saved = SideTitle::versioned(LONG, " (saved)");
        let long = plain(LONG);
        let title = pair(&saved, &long);
        assert_eq!(
            title.to_string(),
            "very-long-file-name.rs (saved) ↔ very-long-file-name.rs"
        );
        let within_max = "very-…me.rs (saved) ↔ very-long…-name.rs";
        assert_eq!(display_width(within_max), TabStyle::MAX_WIDTH);
        assert_eq!(TabStyle::Full.label(title, false), within_max);
        assert_eq!(TabStyle::Flexible.label(title, true), within_max);
        assert_eq!(TabStyle::Flexible.label(title, false), "ver…ed) ↔ ve….rs");
        assert_eq!(TabStyle::Minimal.label(title, false), "v…) ↔ v…");
        // 訳した目印（全角）も残す
        let japanese = SideTitle::versioned(LONG, "（保存済み）");
        assert_eq!(
            TabStyle::Full.label(pair(&japanese, &long), false),
            "ver….rs（保存済み） ↔ very-long…-name.rs"
        );
        assert_eq!(saved.name(), LONG);
    }

    /// 無題のタブの最初の行は、拡張子を探さずに末尾を切る（ファイルの名前は真ん中を切る）
    #[test]
    fn untitled_lines_are_cut_at_the_end() {
        let line = "Release note for the board meeting v1.2.md";
        assert_eq!(
            TabStyle::Full.label(TabTitle::Line(line), false),
            "Release note for the board meeting v1.2…"
        );
        assert_eq!(
            TabStyle::Flexible.label(TabTitle::Line(line), false),
            "Release note fo…"
        );
        assert_eq!(
            TabStyle::Flexible.label(TabTitle::Name(line), false),
            "Release …v1.2.md"
        );
        assert_eq!(
            TabStyle::Minimal.label(TabTitle::Line("memo"), false),
            "memo"
        );
        assert_eq!(TabTitle::Line(line).to_string(), line);
    }

    /// 名前に出てきそうな文字（半角・全角・記号・結合文字・絵文字）。`↔` と `…` は含めない
    fn text() -> impl Strategy<Value = String> {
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

    /// 差分の片側の名前（版の目印はないか、英語か日本語の目印）
    fn side() -> impl Strategy<Value = SideTitle> {
        (
            text(),
            prop_oneof![Just(""), Just(" (saved)"), Just("（HEAD）")],
        )
            .prop_map(|(name, version)| SideTitle::versioned(name, version))
    }

    /// 切り詰めた片側（`shown`）は、元の名前（`original`）そのままか、元の先頭と末尾を `…` でつないだもの
    fn keeps_both_ends(shown: &str, original: &SideTitle) -> bool {
        let original = original.to_string();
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

        /// 版の目印は、名前に 1 桁（`…`）を残せる幅があれば、切らずに残す
        #[test]
        fn the_version_stays_when_there_is_room(name in text(), max in 0usize..48) {
            let side = SideTitle::versioned(name, " (saved)");
            let shown = side.shortened(max);
            prop_assert!(display_width(&shown) <= max.max(1), "{shown:?}");
            if max > display_width(" (saved)") {
                prop_assert!(shown.ends_with(" (saved)"), "{shown:?}");
            }
        }

        /// 幅を半分ずつ分け、半分に収まる側はそのまま残す（余った幅はもう片方が使う）
        #[test]
        fn a_side_that_fits_in_its_half_stays(left in side(), right in side(), max in 5usize..48) {
            let shown = shorten_pair(&left, &right, max);
            let (shown_left, shown_right) = shown.split_once(PAIR_SEPARATOR).unwrap();
            let budget = max - display_width(PAIR_SEPARATOR);
            let (left, right) = (left.to_string(), right.to_string());
            if display_width(&right) <= budget / 2 {
                prop_assert_eq!(shown_right, right.as_str());
            }
            if display_width(&left) <= budget - budget / 2 {
                prop_assert_eq!(shown_left, left.as_str());
            }
        }
    }

    proptest! {
        /// どのスタイルでも、選んでいてもいなくても、名前は上限の幅を超えない（ファイルの名前も無題のタブの行も）
        #[test]
        fn no_tab_is_wider_than_the_max(title in text(), selected in any::<bool>()) {
            for style in [TabStyle::Full, TabStyle::Flexible, TabStyle::Minimal] {
                for title in [name(&title), TabTitle::Line(&title)] {
                    let shown = style.label(title, selected);
                    prop_assert!(display_width(&shown) <= TabStyle::MAX_WIDTH, "{style:?} {shown:?}");
                }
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
