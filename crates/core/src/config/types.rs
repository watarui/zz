//! 設定で使う検証済みの型（smart constructor で作り、フィールドは公開しない）

use std::fmt;

/// sRGB の色。`#rrggbb` を [`Color::parse`] で読んで作る。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Color {
    red: u8,
    green: u8,
    blue: u8,
}

impl Color {
    #[must_use]
    pub const fn rgb(red: u8, green: u8, blue: u8) -> Self {
        Self { red, green, blue }
    }

    /// `#rrggbb`（大文字・小文字どちらも可）を読む。それ以外は `None`。
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let hex = text.strip_prefix('#')?;
        if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let channel = |at: usize| u8::from_str_radix(hex.get(at..at + 2)?, 16).ok();
        Some(Self::rgb(channel(0)?, channel(2)?, channel(4)?))
    }

    #[must_use]
    pub const fn red(self) -> u8 {
        self.red
    }

    #[must_use]
    pub const fn green(self) -> u8 {
        self.green
    }

    #[must_use]
    pub const fn blue(self) -> u8 {
        self.blue
    }

    /// `0xrrggbb` の整数（GPUI の `rgb()` にそのまま渡せる）
    #[must_use]
    pub const fn to_u32(self) -> u32 {
        (self.red as u32) << 16 | (self.green as u32) << 8 | self.blue as u32
    }

    /// 2 色のコントラスト比（WCAG 2.x の定義。1 = 同じ明るさ、21 = 黒と白。順番は問わない）
    #[must_use]
    pub fn contrast_ratio(self, other: Self) -> f64 {
        let (a, b) = (self.relative_luminance(), other.relative_luminance());
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    /// 相対輝度（WCAG 2.x の定義。0 = 黒、1 = 白）
    fn relative_luminance(self) -> f64 {
        let linear = |channel: u8| {
            let value = f64::from(channel) / 255.0;
            if value <= 0.040_45 {
                value / 12.92
            } else {
                ((value + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * linear(self.red) + 0.7152 * linear(self.green) + 0.0722 * linear(self.blue)
    }
}

/// `#rrggbb`（小文字）で書く。[`Color::parse`] で読み戻せる。
impl fmt::Display for Color {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "#{:02x}{:02x}{:02x}", self.red, self.green, self.blue)
    }
}

/// 1 色以上の色の並び（CSV / TSV の列の色）。
///
/// 空にできないので、列番号を色の数で割った余りで引けば、どの列番号にも色がある。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Palette(Vec<Color>);

impl Palette {
    /// 空なら `None`
    #[must_use]
    pub fn new(colors: Vec<Color>) -> Option<Self> {
        (!colors.is_empty()).then_some(Self(colors))
    }

    #[must_use]
    pub fn colors(&self) -> &[Color] {
        &self.0
    }
}

/// 挿入モードからノーマルモードへ抜ける 2 文字（`jk` など）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct EscapeSequence {
    first: char,
    second: char,
}

impl EscapeSequence {
    #[must_use]
    pub const fn new(first: char, second: char) -> Self {
        Self { first, second }
    }

    /// ちょうど 2 文字なら作る
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let mut chars = text.chars();
        match (chars.next(), chars.next(), chars.next()) {
            (Some(first), Some(second), None) => Some(Self::new(first, second)),
            _ => None,
        }
    }

    #[must_use]
    pub const fn first(self) -> char {
        self.first
    }

    #[must_use]
    pub const fn second(self) -> char {
        self.second
    }
}

/// タブの幅（1 以上 16 以下の文字数）。設定の `editor.tab_width`・Vim の `:set ts` `:retab`・セッションから
/// [`TabWidth::new`] で作る。
///
/// 0 を表せないので、字下げの計算で 0 で割らないよう守らなくてよい。範囲を確かめるのも作るときの 1 か所だけ
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TabWidth(u8);

impl TabWidth {
    /// 既定の幅
    pub const DEFAULT: Self = Self(4);

    /// 1 以上 16 以下なら作る
    #[must_use]
    pub fn new(width: usize) -> Option<Self> {
        u8::try_from(width)
            .ok()
            .filter(|width| (1..=16).contains(width))
            .map(Self)
    }

    #[must_use]
    pub const fn get(self) -> usize {
        self.0 as usize
    }
}

impl Default for TabWidth {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// 本文の文字の太さ（100 以上 900 以下。CSS の `font-weight` と同じ数で、400 が標準、700 が太字）。
/// 設定の `editor.font_weight` から [`FontWeight::new`] で作る。
///
/// フォントにその太さの書体がなければ、画面は近い太さの書体を使う（太さを作り出しはしない）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FontWeight(u16);

impl FontWeight {
    /// 標準の太さ（既定）
    pub const NORMAL: Self = Self(400);

    /// 100 以上 900 以下なら作る
    #[must_use]
    pub fn new(weight: i64) -> Option<Self> {
        u16::try_from(weight)
            .ok()
            .filter(|weight| (100..=900).contains(weight))
            .map(Self)
    }

    #[must_use]
    pub const fn get(self) -> u16 {
        self.0
    }
}

impl Default for FontWeight {
    fn default() -> Self {
        Self::NORMAL
    }
}

/// 空白だけではない文字列（フォント名・プリセット名・コマンドなど）
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NonBlank(String);

impl NonBlank {
    /// 空か空白だけなら `None`
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        (!text.trim().is_empty()).then(|| Self(text.to_string()))
    }

    /// 既定値などの定数から作る。空白だけの定数は渡さない（渡したら `"?"` になる）。
    #[must_use]
    pub fn from_static(text: &'static str) -> Self {
        Self::parse(text).unwrap_or_else(|| Self("?".to_string()))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for NonBlank {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn parses_color_string() {
        assert_eq!(Color::parse("#00ffAA"), Some(Color::rgb(0, 0xff, 0xaa)));
        assert_eq!(Color::parse("00ffaa"), None);
        assert_eq!(Color::parse("#fff"), None);
        assert_eq!(Color::parse("#+12345"), None);
        assert_eq!(Color::parse("#ff0080"), Some(Color::rgb(255, 0, 128)));
        assert_eq!(Color::rgb(0x12, 0x34, 0x56).to_u32(), 0x0012_3456);
        let color = Color::rgb(0x12, 0x34, 0x56);
        assert_eq!(
            (color.red(), color.green(), color.blue()),
            (0x12, 0x34, 0x56)
        );
    }

    #[test]
    fn palette_is_non_empty() {
        assert_eq!(Palette::new(Vec::new()), None);
        let red = Color::rgb(255, 0, 0);
        let blue = Color::rgb(0, 0, 255);
        let palette = Palette::new(vec![red, blue]).unwrap();
        assert_eq!(palette.colors(), [red, blue]);
    }

    #[test]
    fn escape_sequence_is_two_chars() {
        assert_eq!(
            EscapeSequence::parse("jk"),
            Some(EscapeSequence::new('j', 'k'))
        );
        assert_eq!(
            EscapeSequence::parse("っj"),
            Some(EscapeSequence::new('っ', 'j'))
        );
        assert_eq!(EscapeSequence::parse("j"), None);
        assert_eq!(EscapeSequence::parse("jkl"), None);
    }

    #[test]
    fn tab_width_is_between_1_and_16() {
        assert_eq!(TabWidth::new(0), None);
        assert_eq!(TabWidth::new(1).map(TabWidth::get), Some(1));
        assert_eq!(TabWidth::new(16).map(TabWidth::get), Some(16));
        assert_eq!(TabWidth::new(17), None);
        assert_eq!(TabWidth::new(256 + 4), None, "u8 に切り詰めて 4 にしない");
        assert_eq!(TabWidth::default().get(), 4);
    }

    #[test]
    fn font_weight_is_between_100_and_900() {
        assert_eq!(FontWeight::default(), FontWeight::NORMAL);
        assert_eq!(FontWeight::NORMAL.get(), 400);
        assert_eq!(FontWeight::new(99), None);
        assert_eq!(FontWeight::new(100).map(FontWeight::get), Some(100));
        assert_eq!(FontWeight::new(450).map(FontWeight::get), Some(450));
        assert_eq!(FontWeight::new(900).map(FontWeight::get), Some(900));
        assert_eq!(FontWeight::new(901), None);
        assert_eq!(FontWeight::new(-400), None);
        assert_eq!(
            FontWeight::new(65_536 + 400),
            None,
            "u16 に切り詰めて 400 にしない"
        );
    }

    #[test]
    fn whitespace_only_string_is_rejected() {
        assert_eq!(NonBlank::parse(" \t"), None);
        assert_eq!(
            NonBlank::parse(" a ").map(|s| s.to_string()),
            Some(" a ".to_string())
        );
    }

    #[test]
    fn contrast_ratio_follows_wcag() {
        let black = Color::rgb(0, 0, 0);
        let white = Color::rgb(0xff, 0xff, 0xff);
        assert!((black.contrast_ratio(white) - 21.0).abs() < 1e-9);
        assert!((white.contrast_ratio(white) - 1.0).abs() < 1e-9);
        // WCAG の例でよく使われる組（#777777 は白に対して 4.48 で、AA の 4.5 に届かない）
        let gray = Color::rgb(0x77, 0x77, 0x77);
        assert!((gray.contrast_ratio(white) - 4.48).abs() < 0.01);
    }

    proptest! {
        /// 書き出した色は読み戻すと同じ色になる
        #[test]
        fn color_round_trips_through_string(red: u8, green: u8, blue: u8) {
            let color = Color::rgb(red, green, blue);
            prop_assert_eq!(Color::parse(&color.to_string()), Some(color));
        }

        /// コントラスト比は順番によらず、1 から 21 の間
        #[test]
        fn contrast_ratio_is_symmetric_and_bounded(a: (u8, u8, u8), b: (u8, u8, u8)) {
            let (a, b) = (Color::rgb(a.0, a.1, a.2), Color::rgb(b.0, b.1, b.2));
            let ratio = a.contrast_ratio(b);
            prop_assert!((ratio - b.contrast_ratio(a)).abs() < 1e-12);
            prop_assert!((1.0..=21.0 + 1e-9).contains(&ratio));
        }
    }

    /// 暗い色（チャンネルが 0.04045 以下）の輝度は、値を 12.92 で割ったもの（WCAG の定義の直線の部分）
    #[test]
    fn contrast_ratio_of_very_dark_colors_uses_the_linear_part() {
        let black = Color::rgb(0, 0, 0);
        let dark = Color::rgb(10, 10, 10);
        let expected = (10.0 / 255.0 / 12.92 + 0.05) / 0.05;
        assert!((dark.contrast_ratio(black) - expected).abs() < 1e-9);
        assert!((expected - 1.0607).abs() < 1e-4);
    }
}
