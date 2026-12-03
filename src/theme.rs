//! 配色（テーマ）を、設定と OS の外観から決めて部品に当てる。
//!
//! テーマは部品（gpui-component）のテーマファイル（JSON）の形で持つ。1 つのファイルに暗い・明るいの組が入り、
//! 画面の色と、本文の色分け（エディタの背景・行番号・構文の色）をまとめて決める。
//! - 同梱: `themes/one.json`（One Dark / One Light。Zed の既定の配色に寄せたもの）
//! - 利用者のもの: 設定フォルダの `themes/*.json`（部品のテーマファイルをそのまま置ける）
//!
//! 設定の `theme.preset` が名前（`One`・`Ayu` など）で、`<名前> Dark` / `<名前> Light` を選ぶ。

use std::borrow::Cow;
use std::rc::Rc;
use std::sync::{Arc, OnceLock};

use crate::debug_log::debug_log;
use gpui_kit::base::input::CursorBlink;
use gpui_kit::component::{Theme, ThemeConfig as ThemeFile, ThemeMode, ThemeRegistry};
use gpui_kit::{App, Hsla, SharedString, Window, font, px, rgb};
use zz_core::config::{AppConfig, Appearance, Color};

/// 同梱のテーマ
const BUNDLED: &str = include_str!("../themes/one.json");

/// 見つからないときに使う同梱のテーマの名前
const FALLBACK: &str = "One";

/// 設定にフォント名がないときの等幅フォント（最初に決めて覚えておく）。
/// macOS では SF Mono、使えなければ部品の既定（Menlo など）
static DEFAULT_FONT: OnceLock<SharedString> = OnceLock::new();

/// macOS に入っている SF Mono。ふつうのフォントとしては登録されていないので、ファイルを読み込んで使う
const SF_MONO_FILES: [&str; 2] = [
    "/System/Library/Fonts/SFNSMono.ttf",
    "/System/Library/Fonts/SFNSMonoItalic.ttf",
];
const SF_MONO_FAMILY: &str = ".SF NS Mono";

/// SF Mono を読み込めて、その名前で引けたら名前を返す（macOS 以外や、読めないときは `None`）
fn system_mono_font(cx: &App) -> Option<SharedString> {
    if !cfg!(target_os = "macos") {
        return None;
    }
    let fonts: Vec<Cow<'static, [u8]>> = SF_MONO_FILES
        .iter()
        .filter_map(|path| std::fs::read(path).ok())
        .map(Cow::Owned)
        .collect();
    if fonts.is_empty() {
        return None;
    }
    let text_system = cx.text_system();
    text_system.add_fonts(fonts).ok()?;
    // 引けなかったときは別のフォントに置き換わるので、その名前のまま引けたかを確かめる
    let id = text_system.resolve_font(&font(SF_MONO_FAMILY));
    text_system
        .get_font_for_id(id)
        .is_some_and(|found| found.family == SF_MONO_FAMILY)
        .then(|| SharedString::new_static(SF_MONO_FAMILY))
}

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
///
/// テーマを当てたあと、設定で上書きするもの（本文の背景・文字色・今いる行の色、フォント、カーソル）を重ねる
pub fn apply(config: &AppConfig, window: &Window, cx: &mut App) {
    let mode = match config.theme.appearance {
        Appearance::System => ThemeMode::from(window.appearance()),
        Appearance::Light => ThemeMode::Light,
        Appearance::Dark => ThemeMode::Dark,
    };
    let file = find(
        ThemeRegistry::global(cx),
        config.theme.preset.as_str(),
        mode,
    )
    .or_else(|| find(ThemeRegistry::global(cx), FALLBACK, mode));
    let default_font = DEFAULT_FONT
        .get_or_init(|| {
            let chosen =
                system_mono_font(cx).unwrap_or_else(|| Theme::global(cx).mono_font_family.clone());
            debug_log!("default mono font: {chosen}");
            chosen
        })
        .clone();
    Theme::update(cx, |theme| {
        match &file {
            Some(file) => theme.apply_config(file),
            None => theme.mode = mode,
        }
        overlay(theme, config, default_font);
    });
}

/// 設定の値をテーマの上に重ねる
fn overlay(theme: &mut Theme, config: &AppConfig, default_font: SharedString) {
    let color = |color: Color| -> Hsla { rgb(color.to_u32()).into() };
    theme.selection = selection_color(config.theme.selection, theme.mode);

    let editor = &config.editor;
    theme.mono_font_family = editor
        .font_family
        .as_ref()
        .map_or(default_font, |name| SharedString::from(name.to_string()));
    // 設定の検証で 0 より大きく 200 以下に収まっているので f32 で足りる
    #[expect(clippy::cast_possible_truncation, reason = "文字の大きさは小さい数")]
    let font_size = editor.font_size as f32;
    theme.mono_font_size = px(font_size);

    if let Some(caret) = config.cursor.color {
        theme.caret = color(caret);
    }
    theme.cursor_blink = if config.cursor.blink {
        CursorBlink::default()
    } else {
        CursorBlink::steady()
    };

    // 本文の色は色分けのテーマが持つ。共有されているので、写しを作って書き換える
    let style = &mut Arc::make_mut(&mut theme.highlight_theme).style;
    if let Some(background) = config.theme.background {
        style.editor_background = Some(color(background));
    }
    if let Some(foreground) = config.theme.foreground {
        style.editor_foreground = Some(color(foreground));
    }
    if !editor.highlight_current_line {
        style.editor_active_line = Some(gpui_kit::transparent_black());
    } else if let Some(current_line) = config.theme.current_line {
        style.editor_active_line = Some(color(current_line));
    }
    if let Some(invisible) = config.invisibles.color {
        style.editor_invisible = Some(color(invisible));
    }
    let editor_background = style.editor_background;
    let line_number = style.editor_line_number;
    if let Some(background) = config.theme.background {
        theme.background = color(background);
    }
    if let Some(foreground) = config.theme.foreground {
        theme.foreground = color(foreground);
    }

    // 表（CSV / TSV の表表示）: 地は本文と同じ色、見出しと行番号はタブバーの色にして沈ませる。
    // マス目の線は薄くし、行にマウスを載せても色は変えない
    theme.table = editor_background.unwrap_or(theme.background);
    theme.table_head = theme.tab_bar;
    theme.table_head_foreground = line_number.unwrap_or(theme.muted_foreground);
    theme.table_row_border = theme.border.opacity(0.6);
    theme.table_hover = gpui_kit::transparent_black();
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
