//! 配色（テーマ）を、設定と OS の外観から決めてコンポーネントに当てる。
//!
//! テーマは gpui-component のテーマファイル（JSON）の形で持つ。1 つのファイルに暗い・明るいの組が入り、
//! 画面の色と、本文の色分け（エディタの背景・行番号・構文の色）をまとめて決める。
//! - 同梱: `themes/one.json`（One Dark / One Light。Zed の既定の配色に寄せたもの）、
//!   `themes/ayu.json`（Ayu Dark / Ayu Mirage / Ayu Light。gpui-component のテーマに Mirage を足したもの）、
//!   `themes/tokyonight.json`（Tokyo Night / Storm / Moon / Day。gpui-component のテーマに Day を足したもの）
//! - 利用者のもの: 設定フォルダの `themes/*.json`（gpui-component のテーマファイルをそのまま置ける）
//!
//! 設定の `theme.preset` がテーマの名前（`Ayu Mirage` など）なら、OS の外観にかかわらずそれを使う。
//! 組の名前（`One`・`Ayu` など）なら、外観に合わせて `<名前> Dark` / `<名前> Light` を選ぶ。

use std::borrow::Cow;
use std::rc::Rc;
use std::sync::{Arc, OnceLock};

use crate::debug_log::debug_log;
use gpui_kit::base::input::CursorBlink;
use gpui_kit::component::{Theme, ThemeConfig as ThemeFile, ThemeMode, ThemeRegistry};
use gpui_kit::{App, Hsla, SharedString, Window, font, px, rgb};
use zz_core::config::{AppConfig, Appearance, Color, CursorBlinking, FontChoice, FontFamilies};

/// 同梱のテーマ
const BUNDLED: [&str; 3] = [
    include_str!("../themes/one.json"),
    include_str!("../themes/ayu.json"),
    include_str!("../themes/tokyonight.json"),
];

/// 見つからないときに使う同梱のテーマの名前
const FALLBACK: &str = "One";

/// 設定にフォント名がないときの等幅フォント（最初に決めて覚えておく）。
/// macOS では SF Mono、使えなければ gpui-component の既定（Menlo など）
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
    for bundled in BUNDLED {
        if let Err(error) = registry.load_themes_from_str(bundled) {
            problems.push(format!("同梱のテーマを読めません: {error}"));
        }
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
    let font_family = config
        .editor
        .font_family
        .as_ref()
        .map_or(default_font.clone(), |families| {
            choose_font(families, default_font, cx)
        });
    Theme::update(cx, |theme| {
        match &file {
            Some(file) => theme.apply_config(file),
            None => theme.mode = mode,
        }
        overlay(theme, config, font_family);
    });
}

/// 設定のフォントの候補から、入っている最初のものを選ぶ（なければ既定の等幅フォント）。
/// 入っていない名前を渡すと GPUI は文字を並べるときに落ちるので、必ず入っているものにする
fn choose_font(families: &FontFamilies, default_font: SharedString, cx: &App) -> SharedString {
    let sf_mono_loaded = default_font.as_ref() == SF_MONO_FAMILY;
    let chosen = match families.choose(installed_fonts(sf_mono_loaded, cx)) {
        // ファイルから読み込んだ SF Mono は `.SF NS Mono` という名前で引く
        FontChoice::Installed(SF_MONO_ALIAS) if sf_mono_loaded => default_font,
        FontChoice::Installed(name) => SharedString::from(name.to_string()),
        FontChoice::Default => default_font,
    };
    debug_log!("font_family {families} -> {chosen}");
    chosen
}

/// 設定に書く SF Mono の名前
const SF_MONO_ALIAS: &str = "SF Mono";

/// 入っているフォントの名前（一度だけ調べる。macOS では 100 ミリ秒ほどかかる）。
/// SF Mono をファイルから読み込めていて、フォントとしては入っていなければ `SF Mono` も入っていることにする
fn installed_fonts(sf_mono_loaded: bool, cx: &App) -> &'static [String] {
    static NAMES: OnceLock<Vec<String>> = OnceLock::new();
    NAMES.get_or_init(|| {
        let mut names = cx.text_system().all_font_names();
        if sf_mono_loaded && !names.iter().any(|name| name == SF_MONO_ALIAS) {
            names.push(SF_MONO_ALIAS.to_string());
        }
        names
    })
}

/// 設定の値をテーマの上に重ねる
fn overlay(theme: &mut Theme, config: &AppConfig, font_family: SharedString) {
    let color = |color: Color| -> Hsla { rgb(color.to_u32()).into() };
    theme.selection = selection_color(config.theme.selection, theme.mode);

    let editor = &config.editor;
    theme.mono_font_family = font_family;
    // 設定の検証で 0 より大きく 200 以下に収まっているので f32 で足りる
    #[expect(clippy::cast_possible_truncation, reason = "文字の大きさは小さい数")]
    let font_size = editor.font_size as f32;
    theme.mono_font_size = px(font_size);

    if let Some(caret) = config.cursor.color {
        theme.caret = color(caret);
    }
    // エディタコンポーネントが描くカーソル（入力欄・Insert モードの `blink`）の点滅。`smooth` などはエディタコンポーネントにないので、
    // 本文は自分で描き、ほかの入力欄は普通に点滅させる
    theme.cursor_blink = if config.cursor.blinking == CursorBlinking::Solid {
        CursorBlink::steady()
    } else {
        CursorBlink::default()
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

    // タブ: 選んでいるタブは本文と同じ色にしてつなげ、ほかのタブ（タブバー）は本文から一段離す。
    // テーマのままだと差がほとんどなく、どれを選んでいるか分かりにくい
    let body = editor_background.unwrap_or(theme.background);
    theme.tab_active = body;
    theme.tab_bar = tab_bar_color(body, theme.tab_bar, theme.mode);
    theme.title_bar = theme.tab_bar;

    // 表（CSV / TSV の表表示）: 地は本文と同じ色、見出しと行番号はタブバーの色にして沈ませる。
    // マス目の線は薄くし、行にマウスを載せても色は変えない
    theme.table = editor_background.unwrap_or(theme.background);
    theme.table_head = theme.tab_bar;
    theme.table_head_foreground = line_number.unwrap_or(theme.muted_foreground);
    theme.table_row_border = theme.border.opacity(0.6);
    theme.table_hover = gpui_kit::transparent_black();
}

/// その名前のテーマ（外観は問わない）、なければ `<名前> Dark` / `<名前> Light`
fn find(registry: &ThemeRegistry, name: &str, mode: ThemeMode) -> Option<Rc<ThemeFile>> {
    let suffix = if mode.is_dark() { "Dark" } else { "Light" };
    let themes = registry.themes();
    let wanted = format!("{name} {suffix}");
    themes
        .iter()
        .find(|(key, _)| key.eq_ignore_ascii_case(name))
        .or_else(|| {
            themes
                .iter()
                .find(|(key, _)| key.eq_ignore_ascii_case(&wanted))
        })
        .map(|(_, file)| file.clone())
}

/// 選べるテーマの名前（暗いもの、明るいものの順に、それぞれ名前順）
pub fn names(cx: &App) -> Vec<SharedString> {
    let mut themes: Vec<(bool, SharedString)> = ThemeRegistry::global(cx)
        .themes()
        .iter()
        // gpui-component の既定のテーマ（Default Light など）は出さない
        .filter(|(_, file)| !file.is_default)
        .map(|(name, file)| (!file.mode.is_dark(), name.clone()))
        .collect();
    themes.sort();
    themes.into_iter().map(|(_, name)| name).collect()
}

/// 今当たっているテーマの名前
pub fn current(cx: &App) -> SharedString {
    Theme::global(cx).theme_name().clone()
}

/// タブバーの地が本文の地から、明るさでこれだけは離れるようにする
const TAB_BAR_CONTRAST_DARK: f32 = 0.06;
const TAB_BAR_CONTRAST_LIGHT: f32 = 0.07;

/// 選んでいないタブ（タブバー）の地。テーマの色が本文に近すぎるときだけ、明るさをずらす。
///
/// ずらす向きはテーマに合わせる（本文より明るいタブバーなら明るく）。同じ色なら、
/// 暗いテーマでも明るいテーマでも暗くする（明るいテーマで白より明るくはできないため）
fn tab_bar_color(body: Hsla, bar: Hsla, mode: ThemeMode) -> Hsla {
    let contrast = if mode.is_dark() {
        TAB_BAR_CONTRAST_DARK
    } else {
        TAB_BAR_CONTRAST_LIGHT
    };
    let diff = bar.l - body.l;
    if diff.abs() >= contrast {
        return bar;
    }
    let lighter = diff > 0. && body.l + contrast <= 1.;
    let l = if lighter {
        body.l + contrast
    } else {
        (body.l - contrast).max(0.)
    };
    Hsla { l, a: 1., ..body }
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

    fn hsl(l: f32) -> Hsla {
        Hsla {
            h: 0.6,
            s: 0.2,
            l,
            a: 1.,
        }
    }

    #[test]
    fn shifts_tab_bar_lightness_only_when_too_close_to_body() {
        // 十分に離れていればテーマのまま
        assert_eq!(tab_bar_color(hsl(0.2), hsl(0.3), ThemeMode::Dark), hsl(0.3));
        // 明るいほうに少しだけ離れていれば、同じ向きに離す
        let bar = tab_bar_color(hsl(0.2), hsl(0.22), ThemeMode::Dark);
        assert!((bar.l - 0.26).abs() < 1e-6);
        // 同じ色なら暗くする
        let bar = tab_bar_color(hsl(0.2), hsl(0.2), ThemeMode::Dark);
        assert!((bar.l - 0.14).abs() < 1e-6);
        let bar = tab_bar_color(hsl(0.98), hsl(0.98), ThemeMode::Light);
        assert!((bar.l - 0.91).abs() < 1e-6);
        // 白に近い本文で明るくできなければ暗くする
        let bar = tab_bar_color(hsl(0.99), hsl(1.0), ThemeMode::Light);
        assert!((bar.l - 0.92).abs() < 1e-6);
    }

    #[test]
    fn bundled_themes_load_with_dark_and_light() {
        let themes: Vec<_> = BUNDLED
            .iter()
            .flat_map(|text| {
                let set: gpui_kit::component::ThemeSet = serde_json::from_str(text).unwrap();
                set.themes
            })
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
                ("Ayu Dark".to_string(), ThemeMode::Dark, true),
                ("Ayu Mirage".to_string(), ThemeMode::Dark, true),
                ("Ayu Light".to_string(), ThemeMode::Light, true),
                ("Tokyo Night".to_string(), ThemeMode::Dark, true),
                ("Tokyo Storm".to_string(), ThemeMode::Dark, true),
                ("Tokyo Moon".to_string(), ThemeMode::Dark, true),
                ("Tokyo Day".to_string(), ThemeMode::Light, true),
            ]
        );
    }
}
