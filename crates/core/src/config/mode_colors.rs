//! Vim のモード表示（ステータスバーの左下）と、キーガイドの案内（右下）と、ラベルジャンプのラベルの色。
//!
//! モード表示の地の色はモードごとに別々に、次の順で最初に見つかったものを使う:
//! 1. 設定（`config.toml` の `[vim]` の `normal_color` など）
//! 2. テーマファイル（`colors` の `vim.normal.background` など。Zed のテーマと同じ名前にした。
//!    コマンドラインの `vim.command.background` は zz だけのもの）
//! 3. 組み込みの色（[`BUILT_IN_DARK`] / [`BUILT_IN_LIGHT`]。同梱の zz Dark / zz Light と同じ）
//!
//! キーガイドの案内は、モードに合わせて変わらない 1 色。設定（`[vim]` の `key_guide_color`）、テーマファイルの
//! `status_bar.key_guide.background`、組み込みの色（[`KEY_GUIDE_DARK`] / [`KEY_GUIDE_LIGHT`]）の順。モードの色と
//! 見分けられるように、同梱の色はモードの色と同じ明るさの、色味の薄い灰色にした。
//!
//! ラベルジャンプのラベル（本文の上に重ねる 1 文字か 2 文字）は、テーマファイルの `label_jump.label.background`、組み込みの色
//! （[`LABEL_DARK`] / [`LABEL_LIGHT`]）の順。カーソル（明るい灰色や青）とも、検索の印（薄い黄色）とも見分けられるよう、
//! 濃い桃色にした。同梱のテーマは、どれもそのテーマの色から、カーソル・検索の印・選択と見分けられる色を書いている。
//!
//! 文字の色は書かせず、地の色から読みやすいものを選ぶ（[`readable_text`]）。
//! 利用者が地の色だけを変えても、文字が読めなくならないようにするため。

use super::Color;
use crate::mode::ModeKind;

/// 色を分けるモード（設定とテーマファイルを読むときに順に回す）
pub const MODES: [ModeKind; 7] = [
    ModeKind::Normal,
    ModeKind::Insert,
    ModeKind::Replace,
    ModeKind::Visual,
    ModeKind::VisualLine,
    ModeKind::VisualBlock,
    ModeKind::CommandLine,
];

/// 設定とテーマファイルでモードを表す名前（`vim.{名前}_color` と `vim.{名前}.background`）
#[must_use]
pub const fn key(mode: ModeKind) -> &'static str {
    match mode {
        ModeKind::Normal => "normal",
        ModeKind::Insert => "insert",
        ModeKind::Replace => "replace",
        ModeKind::Visual => "visual",
        ModeKind::VisualLine => "visual_line",
        ModeKind::VisualBlock => "visual_block",
        ModeKind::CommandLine => "command",
    }
}

/// モードごとの値（書かれていれば色・描く色の組など）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PerMode<T> {
    pub normal: T,
    pub insert: T,
    pub replace: T,
    pub visual: T,
    pub visual_line: T,
    pub visual_block: T,
    pub command: T,
}

impl<T: Copy> PerMode<T> {
    /// そのモードの値
    #[must_use]
    pub const fn get(&self, mode: ModeKind) -> T {
        match mode {
            ModeKind::Normal => self.normal,
            ModeKind::Insert => self.insert,
            ModeKind::Replace => self.replace,
            ModeKind::Visual => self.visual,
            ModeKind::VisualLine => self.visual_line,
            ModeKind::VisualBlock => self.visual_block,
            ModeKind::CommandLine => self.command,
        }
    }

    /// そのモードの値を書き換える口
    pub const fn get_mut(&mut self, mode: ModeKind) -> &mut T {
        match mode {
            ModeKind::Normal => &mut self.normal,
            ModeKind::Insert => &mut self.insert,
            ModeKind::Replace => &mut self.replace,
            ModeKind::Visual => &mut self.visual,
            ModeKind::VisualLine => &mut self.visual_line,
            ModeKind::VisualBlock => &mut self.visual_block,
            ModeKind::CommandLine => &mut self.command,
        }
    }

    /// モードごとに値を作り直す
    #[must_use]
    pub fn map<U>(self, mut f: impl FnMut(ModeKind, T) -> U) -> PerMode<U> {
        PerMode {
            normal: f(ModeKind::Normal, self.normal),
            insert: f(ModeKind::Insert, self.insert),
            replace: f(ModeKind::Replace, self.replace),
            visual: f(ModeKind::Visual, self.visual),
            visual_line: f(ModeKind::VisualLine, self.visual_line),
            visual_block: f(ModeKind::VisualBlock, self.visual_block),
            command: f(ModeKind::CommandLine, self.command),
        }
    }
}

/// テーマファイルに書かれていないときの地の色（暗い配色）。同梱の zz Dark と同じ
pub const BUILT_IN_DARK: PerMode<Color> = PerMode {
    normal: Color::rgb(0xa8, 0xc1, 0xda),
    insert: Color::rgb(0xb4, 0xc4, 0xa6),
    replace: Color::rgb(0xd8, 0xb2, 0xba),
    visual: Color::rgb(0xd4, 0xb8, 0xa1),
    visual_line: Color::rgb(0xd9, 0xb4, 0xaa),
    visual_block: Color::rgb(0xd7, 0xc9, 0xaa),
    command: Color::rgb(0xd1, 0xb3, 0xca),
};

/// テーマファイルに書かれていないときの地の色（明るい配色）。同梱の zz Light と同じ
pub const BUILT_IN_LIGHT: PerMode<Color> = PerMode {
    normal: Color::rgb(0x9a, 0xb4, 0xd0),
    insert: Color::rgb(0xa5, 0xb8, 0x98),
    replace: Color::rgb(0xce, 0xa5, 0xad),
    visual: Color::rgb(0xc9, 0xab, 0x91),
    visual_line: Color::rgb(0xce, 0xa7, 0x9b),
    visual_block: Color::rgb(0xcb, 0xbd, 0x9a),
    command: Color::rgb(0xc5, 0xa6, 0xbf),
};

/// テーマファイルに書かれていないときの、キーガイドの案内の地の色（暗い配色）。同梱の zz Dark と同じ
pub const KEY_GUIDE_DARK: Color = Color::rgb(0xc3, 0xbf, 0xb7);

/// テーマファイルに書かれていないときの、キーガイドの案内の地の色（明るい配色）。同梱の zz Light と同じ
pub const KEY_GUIDE_LIGHT: Color = Color::rgb(0xb6, 0xb2, 0xab);

/// テーマファイルに書かれていないときの、ラベルジャンプのラベルの地の色（暗い配色）。同梱の zz Dark と同じ
pub const LABEL_DARK: Color = Color::rgb(0xf8, 0x5d, 0xa5);

/// テーマファイルに書かれていないときの、ラベルジャンプのラベルの地の色（明るい配色）。同梱の zz Light と同じ
pub const LABEL_LIGHT: Color = Color::rgb(0xc6, 0x2b, 0x7a);

/// モード表示・キーガイドの案内・ラベルを描く色の組
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Badge {
    pub background: Color,
    pub text: Color,
}

impl Badge {
    /// 地の色 `background`（下の地から [`MIN_SURFACE_CONTRAST`] 以上離す）と、その上で読める文字の色
    /// （[`readable_text`]）。
    ///
    /// 地の色をそのまま使わないのは、淡い色を明るいテーマのステータスバーに置くと、チップの形が溶けて
    /// どこからどこまでがモード表示なのか分からなくなるため（同梱の明るいテーマは 1.35〜1.79 だった）。
    /// 離したあとの地から文字の色を選ぶので、文字はいつも [`MIN_CONTRAST`] 以上
    #[must_use]
    pub fn on(background: Color, text: TextColors) -> Self {
        let background = background.separated_from(text.surface, MIN_SURFACE_CONTRAST);
        Self {
            background,
            text: readable_text(background, text),
        }
    }
}

/// 文字の色の候補にするテーマの色
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextColors {
    /// 下の地の色（モード表示とキーガイドの案内はステータスバー、ラベルは本文。淡い地の上にこの色で書くと、
    /// 文字を切り抜いたように見える）
    pub surface: Color,
    /// 文字色
    pub foreground: Color,
}

/// 文字が読めると見なすコントラスト比（WCAG の AA。小さい文字で 4.5:1）
pub const MIN_CONTRAST: f64 = 4.5;

/// 小さい面（チップの地・ラベルの地）が、下の地から見分けられると見なすコントラスト比（WCAG の、字でないものの 3:1）。
///
/// 広い面（タブバーの地・問いの重ね）には使わない（隣り合う広い面は、明るさが少し違えば境目が分かるので、
/// 比でなく明るさの差で見る。`crate::theme` の `tab_bar_color`・`overlay_color` を参照）
pub const MIN_SURFACE_CONTRAST: f64 = 3.0;

/// 地の色 `background` の上に書く文字の色。
///
/// テーマの 2 色（下の地の色と文字色）のうち、コントラスト比の高いほうを使う（同じなら地の色）。
/// それでも [`MIN_CONTRAST`] に届かなければ（文字色が中くらいの明るさのテーマなど）、黒と白のうち高いほうにする。
/// 黒と白のどちらかは、どの色に対しても 4.58:1 以上あるので、結果はいつも [`MIN_CONTRAST`] を満たす
#[must_use]
pub fn readable_text(background: Color, theme: TextColors) -> Color {
    let best = |a: Color, b: Color| {
        if background.contrast_ratio(b) > background.contrast_ratio(a) {
            b
        } else {
            a
        }
    };
    let themed = best(theme.surface, theme.foreground);
    if background.contrast_ratio(themed) >= MIN_CONTRAST {
        themed
    } else {
        best(Color::rgb(0, 0, 0), Color::rgb(0xff, 0xff, 0xff))
    }
}

/// モードごとの描く色を決める（地の色は設定 → テーマファイル → 組み込みの順。文字の色は [`readable_text`]）
#[must_use]
pub fn badges(
    config: &PerMode<Option<Color>>,
    theme: &PerMode<Option<Color>>,
    built_in: &PerMode<Color>,
    text: TextColors,
) -> PerMode<Badge> {
    built_in.map(|mode, built_in| {
        Badge::on(
            config.get(mode).or(theme.get(mode)).unwrap_or(built_in),
            text,
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    const DARK_TEXT: TextColors = TextColors {
        surface: Color::rgb(0x1c, 0x1c, 0x1c),
        foreground: Color::rgb(0xd2, 0xce, 0xc6),
    };

    fn hex(text: &str) -> Color {
        Color::parse(text).unwrap()
    }

    #[test]
    fn every_mode_has_its_own_slot_and_name() {
        let names = PerMode::<()>::default().map(|mode, ()| key(mode));
        assert_eq!(
            MODES.map(|mode| names.get(mode)),
            [
                "normal",
                "insert",
                "replace",
                "visual",
                "visual_line",
                "visual_block",
                "command"
            ]
        );
        let mut slots = PerMode::<u8>::default();
        for (index, mode) in (1..).zip(MODES) {
            *slots.get_mut(mode) = index;
        }
        assert_eq!(MODES.map(|mode| slots.get(mode)), [1, 2, 3, 4, 5, 6, 7]);
    }

    #[test]
    fn background_comes_from_config_then_theme_then_built_in() {
        // どれも暗いステータスバーから 3:1 以上離れている色にして、出どころだけを見る
        let config = PerMode {
            normal: Some(hex("#aaaaaa")),
            ..PerMode::default()
        };
        let theme = PerMode {
            normal: Some(hex("#bbbbbb")),
            insert: Some(hex("#cccccc")),
            ..PerMode::default()
        };
        let badges = badges(&config, &theme, &BUILT_IN_DARK, DARK_TEXT);
        assert_eq!(badges.normal.background, hex("#aaaaaa"));
        assert_eq!(badges.insert.background, hex("#cccccc"));
        // V-LINE は VISUAL に引きずられず、自分の組み込みの色
        assert_eq!(badges.visual.background, BUILT_IN_DARK.visual);
        assert_eq!(badges.visual_line.background, BUILT_IN_DARK.visual_line);
    }

    /// チップの地は、下の地から見分けられるまで離す（淡い色を明るいステータスバーに置くと溶けるため）。
    /// 離したあとの地から文字の色を選ぶので、文字はいつも読める
    #[test]
    fn a_badge_is_separated_from_the_status_bar() {
        const LIGHT_TEXT: TextColors = TextColors {
            surface: Color::rgb(0xfa, 0xfa, 0xfa),
            foreground: Color::rgb(0x38, 0x3a, 0x42),
        };
        // 明るいテーマの組み込みの色は、そのままだと明るいステータスバーに溶ける（1.37）
        let pale = BUILT_IN_LIGHT.normal;
        assert!(pale.contrast_ratio(LIGHT_TEXT.surface) < MIN_SURFACE_CONTRAST);
        let badge = Badge::on(pale, LIGHT_TEXT);
        assert!(
            badge.background.contrast_ratio(LIGHT_TEXT.surface) >= MIN_SURFACE_CONTRAST,
            "{}",
            badge.background
        );
        assert!(
            badge.background.contrast_ratio(badge.text) >= MIN_CONTRAST,
            "{} / {}",
            badge.background,
            badge.text
        );
        // 青みは残る（青がいちばん強く、赤がいちばん弱い）
        let background = badge.background;
        assert!(
            background.blue() > background.green() && background.green() > background.red(),
            "{background}"
        );
        // 暗いテーマの組み込みの色は、暗いステータスバーから十分離れているのでそのまま
        assert_eq!(
            Badge::on(BUILT_IN_DARK.normal, DARK_TEXT).background,
            BUILT_IN_DARK.normal
        );
    }

    #[test]
    fn text_is_the_surface_on_pale_badges_and_the_foreground_on_deep_ones() {
        // 淡い地には、ステータスバーの地の色（暗い）で書く
        assert_eq!(
            readable_text(BUILT_IN_DARK.normal, DARK_TEXT),
            DARK_TEXT.surface
        );
        // 濃い地には、文字色（明るい）で書く
        assert_eq!(
            readable_text(hex("#2b4a7a"), DARK_TEXT),
            DARK_TEXT.foreground
        );
    }

    #[test]
    fn text_falls_back_to_black_or_white_when_the_theme_colors_are_too_close() {
        // 明るいステータスバーと、中くらいの明るさの文字色（Ayu Light に近い）
        let theme = TextColors {
            surface: hex("#ececed"),
            foreground: hex("#5c6166"),
        };
        assert_eq!(readable_text(hex("#8bc8de"), theme), Color::rgb(0, 0, 0));
        assert_eq!(
            readable_text(hex("#5c6166"), theme),
            hex("#ececed"),
            "テーマの色で足りればテーマの色"
        );
    }

    #[test]
    fn built_in_colors_are_readable_on_their_own_theme() {
        let light = TextColors {
            surface: hex("#e9e6e0"),
            foreground: hex("#1c1c1c"),
        };
        for (colors, key_guide, text) in [
            (BUILT_IN_DARK, KEY_GUIDE_DARK, DARK_TEXT),
            (BUILT_IN_LIGHT, KEY_GUIDE_LIGHT, light),
        ] {
            let backgrounds = MODES.map(|mode| colors.get(mode));
            for background in backgrounds.into_iter().chain([key_guide]) {
                let chosen = readable_text(background, text);
                assert!(
                    background.contrast_ratio(chosen) >= MIN_CONTRAST,
                    "{background} / {chosen}"
                );
                assert!(chosen == text.surface || chosen == text.foreground);
            }
            // キーガイドの案内は、どのモードの色とも違う
            assert!(!backgrounds.contains(&key_guide), "{key_guide}");
        }
    }

    /// ラベルの組み込みの色は、zz Dark / zz Light の本文の上でテーマの色の文字が読め、カーソル（灰色や黒）と
    /// 見分けられるはっきりした色（赤・緑・青の差が大きい）
    #[test]
    fn built_in_label_colors_are_vivid_and_readable_on_the_text() {
        let dark = TextColors {
            surface: hex("#141414"),
            foreground: hex("#d2cec6"),
        };
        let light = TextColors {
            surface: hex("#f3f1ec"),
            foreground: hex("#1c1c1c"),
        };
        for (label, text) in [(LABEL_DARK, dark), (LABEL_LIGHT, light)] {
            let chosen = readable_text(label, text);
            assert!(label.contrast_ratio(chosen) >= MIN_CONTRAST, "{label}");
            assert!(chosen == text.surface || chosen == text.foreground);
            let channels = [label.red(), label.green(), label.blue()];
            let spread = channels.iter().max().unwrap() - channels.iter().min().unwrap();
            assert!(spread >= 0x80, "{label}");
        }
        // 暗い配色の本文には暗い文字、明るい配色の本文には明るい文字で書く（どちらも本文の地の色）
        assert_eq!(readable_text(LABEL_DARK, dark), dark.surface);
        assert_eq!(readable_text(LABEL_LIGHT, light), light.surface);
    }

    fn color() -> impl Strategy<Value = Color> {
        any::<(u8, u8, u8)>().prop_map(|(r, g, b)| Color::rgb(r, g, b))
    }

    proptest! {
        /// どんな地の色とテーマでも、文字は AA を満たす（黒と白のどちらかは、どの色にも 4.58:1 以上）。
        /// テーマの色で足りるなら、黒や白でなくテーマの色を使う
        #[test]
        fn text_is_always_readable_and_prefers_the_theme(
            background in color(),
            surface in color(),
            foreground in color(),
        ) {
            let chosen = readable_text(background, TextColors { surface, foreground });
            prop_assert!(background.contrast_ratio(chosen) >= MIN_CONTRAST);
            let themed_is_enough = [surface, foreground]
                .iter()
                .any(|&color| background.contrast_ratio(color) >= MIN_CONTRAST);
            if themed_is_enough {
                prop_assert!(chosen == surface || chosen == foreground);
            } else {
                prop_assert!(chosen == Color::rgb(0, 0, 0) || chosen == Color::rgb(0xff, 0xff, 0xff));
            }
        }
    }
}
