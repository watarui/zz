//! 配色（明るい / 暗い）と選択範囲の色を、設定と OS の外観から決めて部品のテーマに当てる。

use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::{App, Hsla, Window, rgb};
use zz_core::config::{Appearance, Color, ThemeConfig};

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
    // 配色を変えると選択色も配色の既定に戻るので、選択色はそのあとに別の update で塗る
    if Theme::global(cx).mode != mode {
        Theme::change(mode, None, cx);
    }
    let selection = selection_color(config.selection, mode);
    if Theme::global(cx).selection != selection {
        Theme::update(cx, |theme| theme.selection = selection);
    }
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
