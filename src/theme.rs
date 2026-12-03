//! 配色（テーマ）を、設定と OS の外観から決めて部品に当てる。
//!
//! テーマは部品（gpui-component）のテーマファイル（JSON）の形で持つ。1 つのファイルに暗い・明るいの組が入り、
//! 画面の色と、本文の色分け（エディタの背景・行番号・構文の色）をまとめて決める。
//! - 同梱: `themes/one.json`（One Dark / One Light。Zed の既定の配色に寄せたもの）
//! - 利用者のもの: 設定フォルダの `themes/*.json`（部品のテーマファイルをそのまま置ける）
//!
//! 設定の `theme.preset` が名前（`One`・`Ayu` など）で、`<名前> Dark` / `<名前> Light` を選ぶ。

use std::rc::Rc;

use gpui_kit::component::{Theme, ThemeConfig as ThemeFile, ThemeMode, ThemeRegistry};
use gpui_kit::{App, Hsla, Window, rgb};
use zz_core::config::{Appearance, Color, ThemeConfig};

/// 同梱のテーマ
const BUNDLED: &str = include_str!("../themes/one.json");

/// 見つからないときに使う同梱のテーマの名前
const FALLBACK: &str = "One";

/// 設定に書かれていないときの選択範囲の色
const DEFAULT_SELECTION: Color = Color::rgb(0x3b, 0x82, 0xf6);

/// テーマの既定の選択色は薄くて見分けにくいので、濃いめに重ねる（文字は上に描かれるので読める）
const SELECTION_ALPHA_DARK: f32 = 0.45;
const SELECTION_ALPHA_LIGHT: f32 = 0.35;

/// テーマを読み込む。読めなかったファイルは知らせる文にして返す
pub fn load(cx: &mut App) -> Vec<String> {
    let mut problems = Vec::new();
    let registry = ThemeRegistry::global_mut(cx);
    if let Err(error) = registry.load_themes_from_str(BUNDLED) {
        problems.push(format!("同梱のテーマを読めません: {error}"));
    }
    let Some(dir) = crate::paths::themes_dir() else {
        return problems;
    };
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return problems;
    };
    let mut paths: Vec<_> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "json"))
        .collect();
    paths.sort();
    for path in paths {
        let loaded = std::fs::read_to_string(&path)
            .map_err(|error| error.to_string())
            .and_then(|text| {
                registry
                    .load_themes_from_str(&text)
                    .map_err(|error| error.to_string())
            });
        if let Err(error) = loaded {
            problems.push(format!("テーマ {} を読めません: {error}", path.display()));
        }
    }
    problems
}

/// 設定の配色を当てる。`system` なら今のウインドウの外観に合わせる
pub fn apply(config: &ThemeConfig, window: &Window, cx: &mut App) {
    let mode = match config.appearance {
        Appearance::System => ThemeMode::from(window.appearance()),
        Appearance::Light => ThemeMode::Light,
        Appearance::Dark => ThemeMode::Dark,
    };
    let file = find(ThemeRegistry::global(cx), config.preset.as_str(), mode)
        .or_else(|| find(ThemeRegistry::global(cx), FALLBACK, mode));
    let selection = selection_color(config.selection, mode);
    Theme::update(cx, |theme| {
        match &file {
            Some(file) => theme.apply_config(file),
            None => theme.mode = mode,
        }
        theme.selection = selection;
    });
}

/// `<名前> Dark` / `<名前> Light`、なければその名前そのもの（外観が合うときだけ）
fn find(registry: &ThemeRegistry, name: &str, mode: ThemeMode) -> Option<Rc<ThemeFile>> {
    let suffix = if mode.is_dark() { "Dark" } else { "Light" };
    let themes = registry.themes();
    let wanted = format!("{name} {suffix}");
    themes
        .iter()
        .find(|(key, _)| key.eq_ignore_ascii_case(&wanted))
        .or_else(|| {
            themes
                .iter()
                .find(|(key, file)| key.eq_ignore_ascii_case(name) && file.mode == mode)
        })
        .map(|(_, file)| file.clone())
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 同梱のテーマは読めて暗いのと明るいのがある() {
        let set: gpui_kit::component::ThemeSet = serde_json::from_str(BUNDLED).unwrap();
        let themes: Vec<_> = set
            .themes
            .iter()
            .map(|theme| {
                (
                    theme.name.to_string(),
                    theme.mode,
                    theme.highlight.is_some(),
                )
            })
            .collect();
        assert_eq!(
            themes,
            [
                ("One Dark".to_string(), ThemeMode::Dark, true),
                ("One Light".to_string(), ThemeMode::Light, true),
            ]
        );
    }
}
