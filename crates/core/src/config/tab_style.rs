//! タブバーのスタイル（`window.tab_style`）: 選んでいないタブの名前をどこまで出すか。
//!
//! ファイル名が長いとタブバーがすぐに溢れるので、選んでいないタブの名前を短くできるようにする。
//! 選んでいるタブはどのスタイルでも名前を全部出す（今どれを開いているかは、いつも読める）。

use std::borrow::Cow;

use super::ConfigEnum;
use crate::text::shorten::shorten_middle;

/// タブバーのスタイル
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum TabStyle {
    /// 名前をそのまま出す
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
    /// `flexible` で選んでいないタブに出す幅（半角の桁数。全角は 2 桁）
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

    /// タブに出す名前。選んでいるタブ（`selected`）は全部出し、ほかはスタイルの幅に切り詰める
    /// （中ほどを `…` にして、拡張子は残す）
    #[must_use]
    pub fn label(self, title: &str, selected: bool) -> Cow<'_, str> {
        let width = match self {
            Self::Full => return Cow::Borrowed(title),
            _ if selected => return Cow::Borrowed(title),
            Self::Flexible => Self::FLEXIBLE_WIDTH,
            Self::Minimal => Self::MINIMAL_WIDTH,
        };
        shorten_middle(title, width)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LONG: &str = "very-long-file-name.rs";

    #[test]
    fn full_shows_the_whole_name() {
        assert_eq!(TabStyle::Full.label(LONG, false), LONG);
        assert_eq!(TabStyle::Full.label(LONG, true), LONG);
    }

    #[test]
    fn other_styles_shorten_only_the_tabs_that_are_not_selected() {
        assert_eq!(TabStyle::Flexible.label(LONG, false), "very-lon…name.rs");
        assert_eq!(TabStyle::Minimal.label(LONG, false), "very….rs");
        assert_eq!(TabStyle::Flexible.label(LONG, true), LONG);
        assert_eq!(TabStyle::Minimal.label(LONG, true), LONG);
        // 短い名前はどのスタイルでも変わらない
        assert_eq!(TabStyle::Minimal.label("main.rs", false), "main.rs");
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
