//! 配色（テーマ）を、設定と OS の外観から決めてコンポーネントに当てる。
//!
//! テーマは gpui-component のテーマファイル（JSON）の形で持つ。1 つのファイルに暗い・明るいの組が入り、
//! 画面の色と、本文の色分け（エディタの背景・行番号・構文の色）をまとめて決める。
//! `//`・`/* */` のコメントと最後のカンマも書ける（`zz_core::jsonc`）。
//!
//! テーマはすべて設定フォルダの `themes/`（`*.json` / `*.jsonc`）から読む。置けば足せて、消せば外せる。
//! 同梱するのは `zz`（zz Dark / zz Light）・One・Ayu・Tokyo Night で、フォルダにないものを起動時に書き出す。
//! 書き出せない環境でも動くよう、同梱のものは実行ファイルの中からも読む。同じ名前のテーマはフォルダのものを使う
//! （gpui-component は先に登録した名前を上書きしないので、フォルダのものを先に登録する）。
//! 登録済みの名前は読み直しても置き換わらないので、書き換えたテーマは次の起動から効く。
//!
//! Vim のモード表示（ステータスバーの左下）の色は、テーマファイルの `colors` の `vim.normal.background` などに
//! 書く（Zed のテーマと同じ名前）。gpui-component のテーマは知らないキーを読み捨てるので、同じファイルから
//! 別に読んでおき（[`ThemeModeColors`]）、[`apply`] で設定と合わせて描く色を決める（決め方は
//! `zz_core::config::mode_colors`）。
//!
//! 設定の `theme.preset` がテーマの名前（`zz Dark` など）なら、OS の外観にかかわらずそれを使う。
//! 組の名前（`zz` など）なら、外観に合わせて `<名前> Dark` / `<名前> Light` を選ぶ。

use std::borrow::Cow;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, OnceLock};

use crate::i18n::tf;
use gpui_kit::base::input::CursorBlink;
use gpui_kit::component::{
    Theme, ThemeConfig as ThemeFile, ThemeMode, ThemeRegistry, try_parse_color,
};
use gpui_kit::{App, Global, Hsla, Rgba, SharedString, Window, font, px, rgb};
use zz_core::config::mode_colors::{self, Badge, PerMode, TextColors};
use zz_core::config::{AppConfig, Appearance, Color, CursorBlinking, FontChoice, FontFamilies};
use zz_core::jsonc;
use zz_core::vim::ModeKind;

/// 同梱のテーマ（設定フォルダに書き出すときのファイル名と中身）
const BUNDLED: [(&str, &str); 4] = [
    ("zz.jsonc", include_str!("../themes/zz.jsonc")),
    ("ayu.json", include_str!("../themes/ayu.json")),
    ("one.json", include_str!("../themes/one.json")),
    ("tokyonight.json", include_str!("../themes/tokyonight.json")),
];

/// 見つからないときに使う同梱のテーマの名前
const FALLBACK: &str = "zz";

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

/// 設定にもテーマにも書かれていないときの選択範囲の色
const DEFAULT_SELECTION: Color = Color::rgb(0x3b, 0x82, 0xf6);

/// 設定の選択色・既定の青を重ねる濃さ（文字は上に描かれるので読める）。
/// テーマファイルが選択色（`selection.background`）を決めているときは、テーマの色をそのまま使う
const SELECTION_ALPHA_DARK: f32 = 0.45;
const SELECTION_ALPHA_LIGHT: f32 = 0.35;

/// テーマファイルに書かれた Vim のモード表示の色（テーマの名前ごと。書かれていないモードは `None`）。
/// gpui-component のテーマ（`ThemeRegistry`）と同じく、先に登録した名前を後から置き換えない
#[derive(Default)]
struct ThemeModeColors(HashMap<SharedString, PerMode<Option<Hsla>>>);

impl Global for ThemeModeColors {}

/// 今の配色で描くモード表示の色（[`apply`] が設定とテーマから決める。`None` なら色を付けない）
struct ModeBadges(Option<PerMode<Badge>>);

impl Global for ModeBadges {}

/// テーマを読み込む。読めなかったファイルは知らせる文にして返す。
///
/// 何度呼んでもよい。テーマの一覧を開くたびに呼べば、置いたばかりのファイルも選べる
/// （登録済みの名前のテーマは置き換わらない）
pub fn load(cx: &mut App) -> Vec<String> {
    load_from(crate::paths::themes_dir().as_deref(), cx)
}

/// `dir` のテーマファイル、同梱のテーマの順に登録する（同じ名前ならフォルダのものが勝つ）
fn load_from(dir: Option<&Path>, cx: &mut App) -> Vec<String> {
    let _span = crate::telemetry::span("theme.load");
    let mut problems = Vec::new();
    for path in theme_files(dir) {
        let loaded = std::fs::read_to_string(&path)
            .map_err(|error| error.to_string())
            .and_then(|text| register(&text, cx));
        if let Err(error) = loaded {
            log::warn!("theme {} failed to load: {error}", path.display());
            problems.push(tf!("Cannot read theme {}: {}", path.display(), error));
        }
    }
    for (name, text) in BUNDLED {
        if let Err(error) = register(text, cx) {
            problems.push(tf!("Cannot read the built-in theme {}: {}", name, error));
        }
    }
    problems
}

/// `dir` にあるテーマファイル（名前順）
fn theme_files(dir: Option<&Path>) -> Vec<PathBuf> {
    let Some(entries) = dir.and_then(|dir| std::fs::read_dir(dir).ok()) else {
        return Vec::new();
    };
    let mut paths: Vec<_> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| is_theme_file(path))
        .collect();
    paths.sort();
    paths
}

/// テーマファイル 1 つ分を登録する（gpui-component のテーマと、モード表示の色）
fn register(text: &str, cx: &mut App) -> Result<(), String> {
    let json = jsonc::to_json(text);
    ThemeRegistry::global_mut(cx)
        .load_themes_from_str(&json)
        .map_err(|error| error.to_string())?;
    let known = &mut cx.default_global::<ThemeModeColors>().0;
    for (name, colors) in read_mode_colors(&json) {
        known.entry(name).or_insert(colors);
    }
    Ok(())
}

/// テーマファイル（コメントを除いた JSON）の、テーマごとのモード表示の色。
/// 色の書き方は gpui-component のテーマのほかの色と同じ。読めない色は書かれていないものとして扱う
/// （gpui-component もテーマの読めない色は既定の色にして、知らせない）
fn read_mode_colors(json: &str) -> Vec<(SharedString, PerMode<Option<Hsla>>)> {
    #[derive(serde::Deserialize)]
    struct Set {
        #[serde(default)]
        themes: Vec<Entry>,
    }
    /// 名前がなくても読む（gpui-component と同じ。読めるファイルを同じにして、先に登録したものを揃える）
    #[derive(serde::Deserialize)]
    struct Entry {
        #[serde(default)]
        name: SharedString,
        #[serde(default)]
        colors: HashMap<String, serde_json::Value>,
    }
    let Ok(set) = serde_json::from_str::<Set>(json) else {
        return Vec::new();
    };
    set.themes
        .into_iter()
        .map(|theme| {
            let colors = PerMode::default().map(|mode, ()| {
                let key = format!("vim.{}.background", mode_colors::key(mode));
                let value = theme.colors.get(&key)?;
                let parsed = value.as_str().and_then(|text| try_parse_color(text).ok());
                if parsed.is_none() {
                    log::warn!("theme {}: invalid color for {key}: {value}", theme.name);
                }
                parsed
            });
            (theme.name, colors)
        })
        .collect()
}

/// 今の配色で、そのモードの表示を描く色（`None` なら色を付けない）
pub fn mode_badge(mode: ModeKind, cx: &App) -> Option<Badge> {
    cx.try_global::<ModeBadges>()?
        .0
        .map(|badges| badges.get(mode))
}

/// 同梱のテーマを、設定フォルダにないものだけ書き出す（利用者が書き換えたものは上書きしない）。
/// 起動のときに 1 度呼ぶ。書けなかったものは知らせる文にして返す
pub fn install_bundled() -> Vec<String> {
    crate::paths::themes_dir().map_or_else(Vec::new, |dir| export_bundled(&dir))
}

fn export_bundled(dir: &Path) -> Vec<String> {
    let mut problems = Vec::new();
    for (name, text) in BUNDLED {
        let path = dir.join(name);
        if path.exists() {
            continue;
        }
        let written = std::fs::create_dir_all(dir).and_then(|()| std::fs::write(&path, text));
        if let Err(error) = written {
            problems.push(tf!("Cannot write {}: {}", path.display(), error));
        }
    }
    problems
}

/// テーマファイルとして読む拡張子か
fn is_theme_file(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            extension.eq_ignore_ascii_case("json") || extension.eq_ignore_ascii_case("jsonc")
        })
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
            log::debug!("default mono font: {chosen}");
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
        // テーマが選択色を決めているか（決めていなければ、コンポーネントの既定の薄い色になっている）
        let themed_selection = file
            .as_ref()
            .is_some_and(|file| file.colors.selection.is_some());
        overlay(theme, config, font_family, themed_selection);
    });
    let themed = file
        .as_ref()
        .and_then(|file| {
            cx.try_global::<ThemeModeColors>()?
                .0
                .get(&file.name)
                .copied()
        })
        .unwrap_or_default();
    let badges = mode_badges(config, themed, Theme::global(cx));
    cx.set_global(ModeBadges(badges));
}

/// モード表示を描く色を、設定・テーマファイルの色・当てたテーマから決める。
/// テーマファイルの半透明の色はステータスバーの地に重ねた色にする（透明ならステータスバーの地と同じ）
fn mode_badges(
    config: &AppConfig,
    themed: PerMode<Option<Hsla>>,
    theme: &Theme,
) -> Option<PerMode<Badge>> {
    let surface = theme.status_bar;
    let themed = themed.map(|_, color| color.map(|color| to_color(surface.blend(color))));
    let built_in = if theme.mode.is_dark() {
        &mode_colors::BUILT_IN_DARK
    } else {
        &mode_colors::BUILT_IN_LIGHT
    };
    let text = TextColors {
        surface: to_color(surface),
        foreground: to_color(theme.foreground),
    };
    config.vim.mode_badges(&themed, built_in, text)
}

/// 画面の色を zz-core の色にする（透明度は捨てる）
fn to_color(color: Hsla) -> Color {
    let rgba = Rgba::from(color);
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "0〜1 に収めてから 0〜255 の整数に丸める"
    )]
    let channel = |value: f32| (value.clamp(0., 1.) * 255.).round() as u8;
    Color::rgb(channel(rgba.r), channel(rgba.g), channel(rgba.b))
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
    log::debug!("font_family {families} -> {chosen}");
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
fn overlay(
    theme: &mut Theme,
    config: &AppConfig,
    font_family: SharedString,
    themed_selection: bool,
) {
    let color = |color: Color| -> Hsla { rgb(color.to_u32()).into() };
    if config.theme.selection.is_some() || !themed_selection {
        theme.selection = selection_color(config.theme.selection, theme.mode);
    }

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

    /// 同梱のテーマはどれも読めて、暗い・明るいの組がそろっている（zz だけは選択範囲の色も決めている）
    #[test]
    fn bundled_themes_load_with_dark_and_light() {
        let mut themes: Vec<_> = BUNDLED
            .iter()
            .flat_map(|(_, text)| {
                let set: gpui_kit::component::ThemeSet =
                    serde_json::from_str(&jsonc::to_json(text)).unwrap();
                set.themes
            })
            .map(|theme| {
                (
                    theme.name.to_string(),
                    theme.mode,
                    theme.highlight.is_some(),
                    theme.colors.selection.is_some(),
                )
            })
            .collect();
        themes.sort_by(|a, b| a.0.cmp(&b.0));
        let expected = [
            ("Ayu Dark", ThemeMode::Dark, true, false),
            ("Ayu Light", ThemeMode::Light, true, false),
            ("Ayu Mirage", ThemeMode::Dark, true, false),
            ("One Dark", ThemeMode::Dark, true, false),
            ("One Light", ThemeMode::Light, true, false),
            ("Tokyo Day", ThemeMode::Light, true, false),
            ("Tokyo Moon", ThemeMode::Dark, true, false),
            ("Tokyo Night", ThemeMode::Dark, true, false),
            ("Tokyo Storm", ThemeMode::Dark, true, false),
            ("zz Dark", ThemeMode::Dark, true, true),
            ("zz Light", ThemeMode::Light, true, true),
        ]
        .map(|(name, mode, highlight, selection)| (name.to_string(), mode, highlight, selection));
        assert_eq!(themes, expected);
    }

    #[test]
    fn exports_missing_bundled_themes_without_overwriting() {
        let dir = std::env::temp_dir().join(format!("zz-theme-export-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(export_bundled(&dir), Vec::<String>::new());
        for (name, text) in BUNDLED {
            assert_eq!(std::fs::read_to_string(dir.join(name)).unwrap(), text);
        }
        let path = dir.join("zz.jsonc");
        // 書き換えたものはそのまま残す
        std::fs::write(&path, "{}").unwrap();
        assert_eq!(export_bundled(&dir), Vec::<String>::new());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    fn hex(text: &str) -> Color {
        Color::parse(text).unwrap()
    }

    /// 同梱のテーマはどれも、すべてのモードの色を書いている。zz Dark / zz Light の色は組み込みの色と同じ
    #[test]
    fn bundled_themes_color_every_vim_mode() {
        let mut themes = Vec::new();
        for (_, text) in BUNDLED {
            for (name, colors) in read_mode_colors(&jsonc::to_json(text)) {
                let missing: Vec<_> = mode_colors::MODES
                    .into_iter()
                    .filter(|&mode| colors.get(mode).is_none())
                    .collect();
                assert_eq!(missing, [], "{name}");
                themes.push((name, colors.map(|_, color| color.map(to_color))));
            }
        }
        assert_eq!(themes.len(), 11);
        let colors_of = |wanted: &str| {
            themes
                .iter()
                .find(|(name, _)| name == wanted)
                .map(|(_, colors)| *colors)
                .unwrap()
        };
        let built_in = |colors: PerMode<Color>| colors.map(|_, color| Some(color));
        assert_eq!(colors_of("zz Dark"), built_in(mode_colors::BUILT_IN_DARK));
        assert_eq!(colors_of("zz Light"), built_in(mode_colors::BUILT_IN_LIGHT));
    }

    #[test]
    fn reads_mode_colors_and_skips_ones_it_cannot_read() {
        let json = r##"{
            "name": "Mine",
            "themes": [
                {
                    "name": "Mine Dark",
                    "mode": "dark",
                    "colors": {
                        "background": "#000000",
                        "vim.normal.background": "#112233",
                        "vim.insert.background": "#11223380",
                        "vim.visual.background": "pastel",
                        "vim.visual_line.background": 42
                    }
                },
                { "name": "Mine Light", "mode": "light" }
            ]
        }"##;
        let themes = read_mode_colors(json);
        assert_eq!(themes.len(), 2);
        let (name, dark) = &themes[0];
        assert_eq!(name, "Mine Dark");
        assert_eq!(dark.normal.map(to_color), Some(hex("#112233")));
        // 半透明の色も読む（描くときにステータスバーの地に重ねる）
        assert!(
            dark.insert
                .is_some_and(|color| (color.a - 0.5).abs() < 0.01)
        );
        assert_eq!((dark.visual, dark.visual_line), (None, None));
        assert_eq!((dark.visual_block, dark.command), (None, None));
        assert_eq!(themes[1].1, PerMode::default());
        assert_eq!(read_mode_colors("{ not json"), []);
    }

    /// 同梱のテーマだけを読み込み、見えないウインドウを 1 つ開く
    fn bundled_only(cx: &mut gpui_kit::TestAppContext) -> &mut gpui_kit::VisualTestContext {
        cx.update(|cx| {
            gpui_kit::init(cx);
            assert_eq!(load_from(None, cx), Vec::<String>::new());
        });
        cx.add_empty_window()
    }

    /// `preset` のテーマを `configure` した設定で当て、モード表示の色を返す
    fn badges_with(
        cx: &mut gpui_kit::VisualTestContext,
        preset: &str,
        configure: impl FnOnce(&mut AppConfig),
    ) -> Option<PerMode<Badge>> {
        let mut config = AppConfig::default();
        config.theme.preset = zz_core::config::NonBlank::parse(preset).unwrap();
        configure(&mut config);
        cx.update(|window, cx| {
            apply(&config, window, cx);
            assert_eq!(current(cx).as_ref(), preset);
            cx.global::<ModeBadges>().0
        })
    }

    #[gpui_kit::test]
    fn mode_badges_come_from_config_then_theme(cx: &mut gpui_kit::TestAppContext) {
        let cx = bundled_only(cx);
        let badges = badges_with(cx, "One Dark", |_| {}).unwrap();
        // One Dark のテーマファイルの色。淡い地なので、文字はステータスバーの地の色
        assert_eq!(
            badges.normal,
            Badge {
                background: hex("#a1c1e4"),
                text: hex("#3b414d"),
            }
        );
        assert_eq!(badges.visual_block.background, hex("#dac99e"));

        // 設定に書いたモードだけ設定の色。濃い地なら、文字はテーマの文字色
        let badges = badges_with(cx, "One Dark", |config| {
            config.vim.colors.insert = Some(hex("#203050"));
        })
        .unwrap();
        assert_eq!(
            badges.insert,
            Badge {
                background: hex("#203050"),
                text: hex("#dce0e5"),
            }
        );
        assert_eq!(badges.normal.background, hex("#a1c1e4"));

        // 色を付けない設定
        let badges = badges_with(cx, "One Dark", |config| {
            config.vim.mode_colors = false;
            config.vim.colors.insert = Some(hex("#203050"));
        });
        assert_eq!(badges, None);
        cx.update(|_, cx| assert_eq!(mode_badge(ModeKind::Insert, cx), None));
    }

    /// 同梱のどのテーマでも、地はテーマファイルの色で、文字は読める（AA）。
    /// 文字色が中くらいの明るさのテーマ（Ayu Light・Tokyo Day）だけ、テーマの色では足りずに黒で書く
    #[gpui_kit::test]
    fn every_bundled_theme_draws_readable_mode_badges(cx: &mut gpui_kit::TestAppContext) {
        let cx = bundled_only(cx);
        let names = cx.update(|_, cx| names(cx));
        assert_eq!(names.len(), 11);
        let mut black_or_white = Vec::new();
        for name in names {
            let themed = cx.update(|_, cx| cx.global::<ThemeModeColors>().0[&name]);
            let badges = badges_with(cx, &name, |_| {}).unwrap();
            let (surface, foreground) = cx.update(|_, cx| {
                let theme = Theme::global(cx);
                (to_color(theme.status_bar), to_color(theme.foreground))
            });
            for mode in mode_colors::MODES {
                let badge = badges.get(mode);
                assert_eq!(Some(badge.background), themed.get(mode).map(to_color));
                assert!(
                    badge.background.contrast_ratio(badge.text) >= mode_colors::MIN_CONTRAST,
                    "{name} {mode}"
                );
                if badge.text != surface && badge.text != foreground {
                    black_or_white.push(name.to_string());
                }
            }
        }
        black_or_white.dedup();
        assert_eq!(black_or_white, ["Ayu Light", "Tokyo Day"]);
    }

    /// 設定フォルダのテーマは、同じ名前の同梱のテーマより優先する（読み直しても入れ替わらない）。
    /// フォルダのテーマに書かれていないモードは組み込みの色
    #[gpui_kit::test]
    fn themes_in_the_folder_win_over_bundled_ones(cx: &mut gpui_kit::TestAppContext) {
        let dir = std::env::temp_dir().join(format!("zz-theme-folder-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("zz.jsonc"),
            r##"// 書き換えた zz
            {
              "name": "zz",
              "themes": [{
                "name": "zz Dark",
                "mode": "dark",
                "colors": {
                  "background": "#102030",
                  "vim.insert.background": "#405060",
                },
              }],
            }"##,
        )
        .unwrap();
        cx.update(|cx| {
            gpui_kit::init(cx);
            assert_eq!(load_from(Some(&dir), cx), Vec::<String>::new());
            assert_eq!(load_from(Some(&dir), cx), Vec::<String>::new());
        });
        let cx = cx.add_empty_window();
        let badges = badges_with(cx, "zz Dark", |_| {}).unwrap();
        let background = cx.update(|_, cx| to_color(Theme::global(cx).background));
        assert_eq!(background, hex("#102030"));
        assert_eq!(badges.insert.background, hex("#405060"));
        assert_eq!(badges.normal.background, mode_colors::BUILT_IN_DARK.normal);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn theme_files_are_json_or_jsonc() {
        assert!(is_theme_file(Path::new("/t/zz.jsonc")));
        assert!(is_theme_file(Path::new("/t/One.JSON")));
        assert!(!is_theme_file(Path::new("/t/notes.txt")));
        assert!(!is_theme_file(Path::new("/t/json")));
    }
}
