//! 不可視文字の代わりに描く記号
//!
//! 設計: 文字を不可視文字の種類（sum type の [`Invisible`]）に分ける total function [`Invisible::classify`] と、
//! 種類から記号への total function [`Invisible::symbol`] に分け、設定で描くかどうかは [`Invisible::is_enabled`] で決める。
//! 「どの種類か」と「描くか」が別の関心ごとなので、関数も分けた。

use crate::config::InvisiblesConfig;

/// 改行の記号
pub(crate) const NEWLINE: char = '↩';
/// タブの記号
pub(crate) const TAB: char = '→';
/// 半角スペースの記号
pub(crate) const SPACE: char = '·';
/// 全角スペースの記号
pub(crate) const FULL_WIDTH_SPACE: char = '□';

/// 不可視文字の種類
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Invisible {
    Newline,
    Tab,
    Space,
    /// 全角スペース（U+3000）
    FullWidthSpace,
    /// タブ・改行以外の C0 制御文字と DEL（`is_control` が真の文字だけを持つ）
    Control(char),
}

/// タブ・改行以外の C0 制御文字と DEL
#[must_use]
pub(crate) fn is_control(ch: char) -> bool {
    (ch < ' ' && ch != '\t' && ch != '\n') || ch == '\u{7F}'
}

impl Invisible {
    /// 文字を不可視文字の種類に分ける。不可視文字でなければ `None`。
    #[must_use]
    pub fn classify(ch: char) -> Option<Self> {
        match ch {
            '\n' => Some(Self::Newline),
            '\t' => Some(Self::Tab),
            ' ' => Some(Self::Space),
            '\u{3000}' => Some(Self::FullWidthSpace),
            _ if is_control(ch) => Some(Self::Control(ch)),
            _ => None,
        }
    }

    /// 代わりに描く記号。制御文字は Unicode の Control Pictures（`␀` `␛` `␡` など）にする。
    #[must_use]
    pub fn symbol(self) -> char {
        match self {
            Self::Newline => NEWLINE,
            Self::Tab => TAB,
            Self::Space => SPACE,
            Self::FullWidthSpace => FULL_WIDTH_SPACE,
            Self::Control('\u{7F}') => '\u{2421}',
            // C0 制御文字 U+0000〜U+001F は U+2400〜U+241F に対応する
            Self::Control(ch) => char::from_u32(0x2400 + u32::from(ch)).unwrap_or('\u{FFFD}'),
        }
    }

    /// 設定でこの種類を描くか。全体の ON / OFF（`show`）は見ない（画面側で見る）。
    #[must_use]
    pub fn is_enabled(self, config: &InvisiblesConfig) -> bool {
        match self {
            Self::Newline => config.newline,
            Self::Tab => config.tab,
            Self::Space => config.space,
            Self::FullWidthSpace => config.full_width_space,
            Self::Control(_) => config.control,
        }
    }
}

/// 文字に対応する記号。描かない文字なら `None`。
#[cfg(test)]
#[must_use]
pub(crate) fn symbol(ch: char, config: &InvisiblesConfig) -> Option<char> {
    Invisible::classify(ch)
        .filter(|invisible| invisible.is_enabled(config))
        .map(Invisible::symbol)
}

/// テキストの中の、描く不可視文字の範囲（UTF-8 のバイトオフセット）と種類を前から順に返す。
///
/// 記号を重ねて描けない画面（枠や色で示す）のために、記号ではなく範囲を返す。
pub fn ranges<'a>(
    text: &'a str,
    config: &'a InvisiblesConfig,
) -> impl Iterator<Item = (std::ops::Range<usize>, Invisible)> + 'a {
    text.char_indices().filter_map(|(offset, ch)| {
        Invisible::classify(ch)
            .filter(|invisible| invisible.is_enabled(config))
            .map(|invisible| (offset..offset + ch.len_utf8(), invisible))
    })
}

/// 半角スペースかタブ
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Blank {
    Space,
    Tab,
}

impl Blank {
    /// この種類の文字
    #[must_use]
    pub const fn char(self) -> char {
        match self {
            Self::Space => ' ',
            Self::Tab => '\t',
        }
    }
}

/// 半角スペースとタブのうち、記号を描くもの。全体の ON / OFF（`show`）は見ない（画面側で見る）。
///
/// 画面は両方をまとめてしか描けないエディタコンポーネントを使うので、両方か片方だけかを分けて答える
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Blanks {
    Neither,
    Both,
    Only(Blank),
}

impl Blanks {
    #[must_use]
    pub const fn of(config: &InvisiblesConfig) -> Self {
        match (config.space, config.tab) {
            (true, true) => Self::Both,
            (true, false) => Self::Only(Blank::Space),
            (false, true) => Self::Only(Blank::Tab),
            (false, false) => Self::Neither,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn symbol_of(ch: char) -> Option<char> {
        symbol(ch, &InvisiblesConfig::default())
    }

    #[test]
    fn symbol_per_kind() {
        assert_eq!(symbol_of('\n'), Some('↩'));
        assert_eq!(symbol_of('\t'), Some('→'));
        assert_eq!(symbol_of(' '), Some('·'));
        assert_eq!(symbol_of('\u{3000}'), Some('□'));
        assert_eq!(symbol_of('\u{0}'), Some('␀'));
        assert_eq!(symbol_of('\u{1B}'), Some('␛'));
        assert_eq!(symbol_of('\u{7F}'), Some('␡'));
        assert_eq!(symbol_of('\r'), Some('␍'));
        assert_eq!(symbol_of('a'), None);
        assert_eq!(symbol_of('あ'), None);
    }

    #[test]
    fn disabled_kinds_are_not_drawn() {
        let config = InvisiblesConfig {
            newline: false,
            tab: false,
            space: false,
            full_width_space: false,
            control: false,
            ..InvisiblesConfig::default()
        };
        for ch in ['\n', '\t', ' ', '\u{3000}', '\u{1}', '\u{7F}'] {
            assert_eq!(symbol(ch, &config), None, "{ch:?}");
        }
    }

    #[test]
    fn detects_control_characters() {
        assert!(is_control('\u{0}'));
        assert!(is_control('\r'));
        assert!(!is_control('\t'));
        assert!(!is_control('\n'));
        assert!(!is_control(' '));
        assert!(is_control('\u{7F}'));
    }

    // ここから下は zz で足したテスト

    #[test]
    fn symbol_ranges_in_text() {
        let config = InvisiblesConfig {
            space: false,
            ..InvisiblesConfig::default()
        };
        assert_eq!(
            ranges("a\u{3000}b \u{1}\n", &config).collect::<Vec<_>>(),
            [
                (1..4, Invisible::FullWidthSpace),
                (6..7, Invisible::Control('\u{1}')),
                (7..8, Invisible::Newline),
            ]
        );
    }

    #[test]
    fn spaces_and_tabs_are_drawn_together_or_one_of_them() {
        let blanks = |space, tab| {
            Blanks::of(&InvisiblesConfig {
                tab,
                space,
                ..InvisiblesConfig::default()
            })
        };
        assert_eq!(blanks(true, true), Blanks::Both);
        assert_eq!(blanks(true, false), Blanks::Only(Blank::Space));
        assert_eq!(blanks(false, true), Blanks::Only(Blank::Tab));
        assert_eq!(blanks(false, false), Blanks::Neither);
        // 片方だけのとき、その種類は描く種類と一致する
        for blank in [Blank::Space, Blank::Tab] {
            let config = InvisiblesConfig {
                tab: blank == Blank::Tab,
                space: blank == Blank::Space,
                ..InvisiblesConfig::default()
            };
            let kind = Invisible::classify(blank.char());
            assert!(
                kind.is_some_and(|kind| kind.is_enabled(&config)),
                "{blank:?}"
            );
        }
    }

    proptest::proptest! {
        /// 範囲は文字境界にあり、重ならず昇順で、記号の位置と一致する
        #[test]
        fn ranges_match_symbol_offsets(text in "[a ã\t\n\u{3000}\u{1}\u{7f}]{0,20}") {
            let config = InvisiblesConfig::default();
            let ranges: Vec<_> = ranges(&text, &config).collect();
            let offsets: Vec<_> = text
                .char_indices()
                .filter(|&(_, ch)| symbol(ch, &config).is_some())
                .map(|(offset, _)| offset)
                .collect();
            proptest::prop_assert_eq!(
                ranges.iter().map(|(range, _)| range.start).collect::<Vec<_>>(),
                offsets
            );
            for pair in ranges.windows(2) {
                proptest::prop_assert!(pair[0].0.end <= pair[1].0.start);
            }
            for (range, _) in &ranges {
                proptest::prop_assert!(text.is_char_boundary(range.start));
                proptest::prop_assert!(text.is_char_boundary(range.end));
            }
        }

        /// 制御文字はすべて Control Pictures（U+2400〜U+2421）の記号になる
        #[test]
        fn control_symbols_are_control_pictures(ch in proptest::char::range('\u{0}', '\u{7F}')) {
            if let Some(Invisible::Control(control)) = Invisible::classify(ch) {
                proptest::prop_assert!(is_control(control));
                let pictures = '\u{2400}'..='\u{2421}';
                proptest::prop_assert!(pictures.contains(&Invisible::Control(control).symbol()));
            }
        }

        /// 分けた種類と記号の有無は一致する（すべて有効なら、不可視文字のときだけ記号がある）
        #[test]
        fn symbol_only_for_invisibles(ch in proptest::char::any()) {
            proptest::prop_assert_eq!(
                symbol(ch, &InvisiblesConfig::default()).is_some(),
                Invisible::classify(ch).is_some()
            );
        }
    }
}
