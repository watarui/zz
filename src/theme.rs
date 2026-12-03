//! 配色（明るい / 暗い）と選択範囲の色を、設定と OS の外観から決めて部品のテーマに当てる。
//!
//! 部品の既定の配色は黒と白に近く、本文が主役になりにくいので、Zed の One Dark / One Light に寄せた色で上書きする。

use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::{App, Hsla, Window, rgb};
use zz_core::config::{Appearance, Color, ThemeConfig};

/// 部品のテーマに塗る色（`0xrrggbb`）
struct Colors {
    /// エディタの本文・選んでいるタブ
    editor: u32,
    /// タイトルバー・ステータスバー
    chrome: u32,
    /// タブバーと選んでいないタブ・浮かぶ部品（パレット・メニュー）
    surface: u32,
    /// 項目にマウスを乗せたとき
    hover: u32,
    /// 選んでいる項目
    selected: u32,
    border: u32,
    text: u32,
    muted: u32,
    /// カーソルと強調
    accent: u32,
}

const ONE_DARK: Colors = Colors {
    editor: 0x0028_2c33,
    chrome: 0x003b_414d,
    surface: 0x002f_343e,
    hover: 0x0036_3c46,
    selected: 0x0045_4a56,
    border: 0x0036_3c46,
    text: 0x00dc_e0e5,
    muted: 0x00a9_afbc,
    accent: 0x0074_ade8,
};

const ONE_LIGHT: Colors = Colors {
    editor: 0x00fa_fafa,
    chrome: 0x00dc_dcdd,
    surface: 0x00eb_ebec,
    hover: 0x00df_dfe0,
    selected: 0x00c9_c9ca,
    border: 0x00c9_c9ca,
    text: 0x0024_2529,
    muted: 0x0058_585a,
    accent: 0x005c_78e2,
};

/// 設定に書かれていないときの選択範囲の色
const DEFAULT_SELECTION: Color = Color::rgb(0x3b, 0x82, 0xf6);

/// 部品の既定の選択色は薄くて見分けにくいので、濃いめに重ねる（文字は上に描かれるので読める）
const SELECTION_ALPHA_DARK: f32 = 0.45;
const SELECTION_ALPHA_LIGHT: f32 = 0.35;

/// 設定の配色を当てる。`system` なら今のウインドウの外観に合わせる
pub fn apply(config: &ThemeConfig, window: &Window, cx: &mut App) {
    let mode = match config.appearance {
        Appearance::System => ThemeMode::from(window.appearance()),
        Appearance::Light => ThemeMode::Light,
        Appearance::Dark => ThemeMode::Dark,
    };
    // 配色を変えると色が配色の既定に戻るので、色はそのあとに別の update で塗る
    if Theme::global(cx).mode != mode {
        Theme::change(mode, None, cx);
    }
    let colors = if mode.is_dark() {
        &ONE_DARK
    } else {
        &ONE_LIGHT
    };
    let selection = selection_color(config.selection, mode);
    Theme::update(cx, |theme| paint(theme, colors, selection));
}

fn paint(theme: &mut Theme, colors: &Colors, selection: Hsla) {
    let color = |value: u32| -> Hsla { rgb(value).into() };
    theme.background = color(colors.editor);
    theme.foreground = color(colors.text);
    theme.muted_foreground = color(colors.muted);
    theme.border = color(colors.border);
    theme.input = color(colors.border);
    theme.title_bar = color(colors.chrome);
    theme.title_bar_border = color(colors.border);
    theme.status_bar = color(colors.chrome);
    theme.status_bar_border = color(colors.border);
    theme.tab_bar = color(colors.surface);
    theme.tab = color(colors.surface);
    theme.tab_active = color(colors.editor);
    theme.tab_foreground = color(colors.muted);
    theme.tab_active_foreground = color(colors.text);
    theme.popover = color(colors.surface);
    theme.popover_foreground = color(colors.text);
    theme.muted = color(colors.surface);
    theme.secondary = color(colors.surface);
    theme.secondary_hover = color(colors.hover);
    theme.secondary_active = color(colors.selected);
    theme.colors.list = color(colors.surface);
    theme.list_hover = color(colors.hover);
    theme.list_active = color(colors.selected);
    theme.accent = color(colors.hover);
    theme.accent_foreground = color(colors.text);
    theme.caret = color(colors.accent);
    theme.ring = color(colors.accent);
    theme.selection = selection;
}

fn selection_color(color: Option<Color>, mode: ThemeMode) -> Hsla {
    let alpha = if mode.is_dark() {
        SELECTION_ALPHA_DARK
    } else {
        SELECTION_ALPHA_LIGHT
    };
    let color: Hsla = rgb(color.unwrap_or(DEFAULT_SELECTION).to_u32()).into();
    color.opacity(alpha)
}
