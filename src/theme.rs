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
//! gpui-component のテーマは知らないキーを読み捨てるので、zz だけが使う色は同じファイルから別に読んでおき
//! （[`ThemeExtras`]）、[`apply`] で今の配色のものを選ぶ:
//!
//! - Vim のモード表示（ステータスバーの左下）の色: `colors` の `vim.normal.background` など（Zed のテーマと
//!   同じ名前）。設定と合わせて描く色を決める（決め方は `zz_core::config::mode_colors`）
//! - キーガイドの案内（ステータスバーの右下）の色: `colors` の `status_bar.key_guide.background`（モードに合わせて
//!   変わらない 1 色。設定の `vim.key_guide_color` が上書きする。決め方は `zz_core::config::mode_colors`）
//! - ラベルジャンプのラベルの色: `colors` の `label_jump.label.background`（書いていなければ組み込みの色。文字の色は
//!   本文の地の色と文字色から読めるほうを選ぶ）
//! - CSV / TSV の列の色: `highlight` の `csv.columns`（色の配列。最初の列から順に使い、足りなければ繰り返す）。
//!   設定の `theme.csv_palette` が上書きし、どちらもなければ組み込みの 12 色（`crate::highlight::ColumnColors`）
//!
//! どれも省ける（書かれていないもの・読めないものは、設定か組み込みの色になる）。
//!
//! 設定の `theme.preset` がテーマの名前（`zz Dark` など）なら、OS の外観にかかわらずそれを使う。
//! 組の名前（`zz` など）なら、外観に合わせて `<名前> Dark` / `<名前> Light` を選ぶ。

use std::borrow::Cow;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, OnceLock};

#[cfg(target_os = "linux")]
use std::ffi::CStr;

use gpui_kit::base::input::CursorBlink;
use gpui_kit::component::{
    Theme, ThemeConfig as ThemeFile, ThemeMode, ThemeRegistry, try_parse_color,
};
use gpui_kit::{
    App, Font, FontFallbacks, FontWeight, Global, Hsla, Rgba, SharedString, Styled,
    TextRenderingMode, Window, font, px, rgb,
};
use zz_core::config::mode_colors::{self, Badge, PerMode, TextColors};
use zz_core::config::{
    AppConfig, Appearance, Color, CursorBlinking, FallbackFont, FontChoice, FontFamilies,
    TextRendering, fallback_fonts, preferred_mono_font, system_font,
};
use zz_core::i18n::Message;
use zz_core::jsonc;
use zz_core::message;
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

/// 設定にフォント名がないときの等幅フォント（最初に決めて覚えておく。[`default_mono_font`]）。
/// Lilex・IBM Plex Mono のうち入っている最初のもの。どちらもなければ、macOS では SF Mono、Linux では fontconfig が
/// 等幅（`monospace`）に選ぶフォント。使えなければ gpui-component の既定（Menlo・DejaVu Sans Mono など）
static DEFAULT_FONT: OnceLock<SharedString> = OnceLock::new();

/// GPUI が OS の UI のフォントとして引く名前。テーマファイルが UI のフォント（`font.family`）を決めていないときの値
const SYSTEM_UI_FONT: &str = ".SystemUIFont";

/// テーマが UI のフォントを決めていないときのフォント（最初に決めて覚えておく。[`default_ui_font`]）
static DEFAULT_UI_FONT: OnceLock<Option<SharedString>> = OnceLock::new();

/// テーマが UI のフォントを決めていないときのフォント。Linux では fontconfig が UI 向き（`sans-serif`）に選ぶもの
/// （GPUI の既定は決め打ちの並び（IBM Plex Sans・Noto Sans など）で、OS の設定に従わない。日本語の字も、
/// ツールチップのように借り先を渡せない所まで、OS が選ぶフォントで描くため）。
/// ほかの OS と、入っていないときは `None`（GPUI の決め方のまま）。決めたものと、そのわけをログに書く
fn default_ui_font(cx: &App) -> Option<SharedString> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    let system = &system_fonts().sans_serif;
    match (
        system_font(system.as_deref(), installed_fonts(false, cx)),
        system,
    ) {
        (FontChoice::Installed(name), _) => {
            log::debug!(
                "font.ui_default name={} source=fontconfig",
                crate::logger::value(name)
            );
            Some(SharedString::from(name.to_string()))
        }
        (FontChoice::Default, Some(name)) => {
            log::debug!(
                "font.ui_default name={} reason=not_listed fontconfig={}",
                crate::logger::value(SYSTEM_UI_FONT),
                crate::logger::value(name)
            );
            None
        }
        (FontChoice::Default, None) => {
            log::debug!(
                "font.ui_default name={} reason=fontconfig_none",
                crate::logger::value(SYSTEM_UI_FONT)
            );
            None
        }
    }
}

/// テーマを当てたあとに置く UI のフォント。テーマファイルが決めていれば（`themed`）、gpui-component が当てたまま（`None`）。
/// 決めていなければ、OS が UI 向きに選ぶもの（`system`。[`default_ui_font`]）か、なければ GPUI の決め方に任せる名前
/// （gpui-component が、GPUI が落ち着く先（Noto Sans など）に置き換える）。
/// gpui-component は、テーマが決めていないと前のテーマのフォントを残すので、フォントを決めたテーマから
/// 決めていないテーマに替えたときも、ここで OS のものに戻す
fn ui_font_family(
    themed: Option<&SharedString>,
    system: Option<&SharedString>,
) -> Option<SharedString> {
    match themed {
        Some(_) => None,
        None => Some(
            system
                .cloned()
                .unwrap_or_else(|| SharedString::new_static(SYSTEM_UI_FONT)),
        ),
    }
}

/// 設定にフォント名がないときの等幅フォントを決める。決めたものと、そのわけをログに書く
fn default_mono_font(cx: &App) -> SharedString {
    // SF Mono は、既定にしないときも読み込んでおく（設定に `SF Mono` と書いたときに引けるように）
    let sf_mono = sf_mono_font(cx);
    if let Some(name) = preferred_mono_font(|name| font_resolves(name, cx)) {
        log::debug!(
            "font.mono_default name={} source=preferred",
            crate::logger::value(name)
        );
        return SharedString::new_static(name);
    }
    if let Some(sf_mono) = sf_mono {
        log::debug!(
            "font.mono_default name={} source=sf_mono",
            crate::logger::value(&sf_mono)
        );
        return sf_mono;
    }
    let component = Theme::global(cx).mono_font_family.clone();
    if !cfg!(target_os = "linux") {
        log::debug!(
            "font.mono_default name={} source=component",
            crate::logger::value(&component)
        );
        return component;
    }
    let system = &system_fonts().monospace;
    match (
        system_font(system.as_deref(), installed_fonts(false, cx)),
        system,
    ) {
        (FontChoice::Installed(name), _) => {
            log::debug!(
                "font.mono_default name={} source=fontconfig",
                crate::logger::value(name)
            );
            SharedString::from(name.to_string())
        }
        (FontChoice::Default, Some(name)) => {
            log::debug!(
                "font.mono_default name={} reason=not_listed fontconfig={}",
                crate::logger::value(&component),
                crate::logger::value(name)
            );
            component
        }
        (FontChoice::Default, None) => {
            log::debug!(
                "font.mono_default name={} reason=fontconfig_none",
                crate::logger::value(&component)
            );
            component
        }
    }
}

/// OS（Linux の fontconfig）が等幅・UI 向きに選ぶフォントの名前。引けなかったものは `None`
#[derive(Debug, Default)]
struct SystemFonts {
    /// 等幅（`monospace`）に選ぶフォント（`fc-match monospace` と同じ）
    monospace: Option<String>,
    /// UI 向き（`sans-serif`）に選ぶフォント（`fc-match sans-serif` と同じ）
    sans_serif: Option<String>,
    /// 言語ごと（[`FALLBACK_LANGS`](zz_core::config::FALLBACK_LANGS) の順）に等幅に選ぶフォント
    /// （`fc-match monospace:lang=ja` などと同じ）。本文のフォントにない字を借りる（[`choose_fallbacks`]）
    mono_by_lang: Vec<(&'static str, Option<String>)>,
    /// 言語ごとに UI 向き（`sans-serif`）に選ぶフォント（`fc-match sans-serif:lang=ja` などと同じ）。
    /// UI のフォントにない字を借りる
    sans_by_lang: Vec<(&'static str, Option<String>)>,
}

/// fontconfig に尋ねた答え（一度だけ尋ねる。[`system_fonts`]）
static SYSTEM_FONTS: OnceLock<SystemFonts> = OnceLock::new();

/// OS が等幅に選ぶフォント。まだ尋ねていなければ尋ね、裏のスレッドが尋ねている途中なら答えを待つ
fn system_fonts() -> &'static SystemFonts {
    SYSTEM_FONTS.get_or_init(ask_fontconfig)
}

/// fontconfig に尋ねるのは（設定とフォントの一覧を読むので）数 ms〜数十 ms かかるので、起動のはじめに
/// 裏のスレッドで尋ね始めておく（画面のスレッドは、使うときにまだ答えがなければ待つ）。Linux のほかでは何もしない
pub fn prefetch_system_font() {
    if cfg!(target_os = "linux") {
        // スレッドを作れなければ、使うときに画面のスレッドで尋ねる
        let _ = std::thread::Builder::new()
            .name("fontconfig".to_string())
            .spawn(system_fonts);
    }
}

/// fontconfig に、選ぶフォントを尋ねる（`monospace`・`sans-serif` と、字を借りる言語ごとのそれぞれ）
#[cfg(target_os = "linux")]
fn ask_fontconfig() -> SystemFonts {
    use zz_core::config::FALLBACK_LANGS;
    let _span = crate::instrument::span("theme.fontconfig");
    let started = std::time::Instant::now();
    let Some(fontconfig) = fontconfig::Fontconfig::new() else {
        log::debug!("font.fontconfig_init_failed");
        return SystemFonts::default();
    };
    let mut names = FaceNames(fontdb::Database::new());
    let mut ask = |generic: &CStr, lang: Option<&str>| {
        fontconfig_family(&fontconfig, &mut names, generic, lang)
    };
    let monospace = ask(MONOSPACE, None);
    let sans_serif = ask(SANS_SERIF, None);
    let mut by_lang = |generic: &CStr| -> Vec<(&'static str, Option<String>)> {
        FALLBACK_LANGS
            .iter()
            .map(|&lang| (lang, ask(generic, Some(lang))))
            .collect()
    };
    let fonts = SystemFonts {
        monospace,
        sans_serif,
        mono_by_lang: by_lang(MONOSPACE),
        sans_by_lang: by_lang(SANS_SERIF),
    };
    log::debug!(
        "font.fontconfig_asked ms={} answers={}",
        started.elapsed().as_millis(),
        crate::logger::value(fonts.answers())
    );
    fonts
}

impl SystemFonts {
    /// 尋ねた答えを、`fc-match` に渡す形で並べたもの（`monospace -> …, sans-serif -> …, monospace:lang=ja -> …`。
    /// 手で同じことを尋ねて比べられるように）
    #[cfg(any(target_os = "linux", feature = "scene-player"))]
    fn answers(&self) -> String {
        let answer = |name: &Option<String>| name.as_deref().unwrap_or("(none)").to_string();
        let mut answers = vec![
            format!("monospace -> {}", answer(&self.monospace)),
            format!("sans-serif -> {}", answer(&self.sans_serif)),
        ];
        for (generic, by_lang) in [
            ("monospace", &self.mono_by_lang),
            ("sans-serif", &self.sans_by_lang),
        ] {
            answers.extend(
                by_lang
                    .iter()
                    .map(|(lang, name)| format!("{generic}:lang={lang} -> {}", answer(name))),
            );
        }
        answers.join(", ")
    }
}

/// 使っているフォントの名前（UI と本文の等幅のフォントと、Linux なら fontconfig の答え）。シナリオの要素のツリーの
/// 頭に書く（要素の場所と大きさはフォントで変わるので、基準と同じフォントのときだけ比べる）
#[cfg(feature = "scene-player")]
pub fn fonts_in_use(cx: &App) -> String {
    let theme = Theme::global(cx);
    let families = format!("ui={}, mono={}", theme.font_family, theme.mono_font_family);
    if cfg!(target_os = "linux") {
        format!("{families}; fontconfig: {}", system_fonts().answers())
    } else {
        families
    }
}

/// fontconfig の総称の名前（等幅・UI 向き）
#[cfg(target_os = "linux")]
const MONOSPACE: &CStr = c"monospace";
#[cfg(target_os = "linux")]
const SANS_SERIF: &CStr = c"sans-serif";

/// fontconfig が総称の名前（`generic`。`monospace` など）に選ぶフォント（`lang` があれば、その言語の字を描くもの）の、
/// GPUI が呼ぶ名前（[`FaceNames`]）。引けなければ `None`。
///
/// 言語ごとのものは、fontconfig が近い順に並べたフォント（`fc-match -s`）から、その言語を描ける最初のものを選ぶ。
/// いちばん近いもの（`fc-match`）が描けるとは限らない（等幅を 1 つに決めた設定では、ハングルのない日本語の
/// フォントが韓国語にも返る）。言語は地域まで同じものだけを数える（`zh-cn` に `zh-tw` は数えない）
#[cfg(target_os = "linux")]
fn fontconfig_family(
    fontconfig: &fontconfig::Fontconfig,
    names: &mut FaceNames,
    generic: &CStr,
    lang: Option<&str>,
) -> Option<String> {
    use fontconfig::{FC_FAMILY, FC_LANG, Pattern, UnicodeCoverage};
    let mut pattern = Pattern::new(fontconfig).ok()?;
    pattern.add_string(FC_FAMILY, generic).ok()?;
    // 設定の置き換え（`monospace` → 選ぶフォントの名前）と既定の値を当ててから、いちばん合うもの・近い順に選ぶ
    let Some(lang) = lang else {
        return names.name(&pattern.font_match().ok()?);
    };
    pattern
        .add_string(FC_LANG, &std::ffi::CString::new(lang).ok()?)
        .ok()?;
    let sorted = pattern.sort_fonts(UnicodeCoverage::NoTrim).ok()?;
    let font = sorted.iter().find(|font| {
        font.lang_set()
            .is_ok_and(|mut langs| langs.any(|covered| covered == lang))
    })?;
    names.name(&font)
}

/// fontconfig が選んだフォントを、GPUI がそのフォントを呼ぶ名前にするための、読んだフォントの一覧。
///
/// GPUI（中の cosmic-text）は、フォントのファイルを fontdb で読み、英語（米国）の名前（なければフォントに書かれた
/// 最初の名前）で並べるので、fontconfig が選んだファイルの同じ番号の字体を同じ fontdb で読んで、その名前を取る。
/// fontconfig の答えの名前は書かれた順の最初のもの（`BIZ UDPゴシック` など）で、英語の名前を名前で fontconfig に
/// 引き直すと、利用者の別名・優先の規則で別のフォントの名前に化けうるため。同じファイルは 1 度だけ読む
#[cfg(target_os = "linux")]
struct FaceNames(fontdb::Database);

#[cfg(target_os = "linux")]
impl FaceNames {
    /// `font`（ファイルと、その中の番号）を GPUI が呼ぶ名前。読めなければ `None`
    fn name(&mut self, font: &fontconfig::Pattern<'_>) -> Option<String> {
        self.name_in(Path::new(font.filename().ok()?), font.face_index().ok()?)
    }

    /// `file` の中の `face_index`（fontconfig の書き方の番号）の字体を GPUI が呼ぶ名前。読めない・その番号の
    /// 字体がなければ `None`
    fn name_in(&mut self, file: &Path, face_index: i32) -> Option<String> {
        // 可変フォントの名前付きの字体は、上の 16 ビットに字体の番号が入る（下の 16 ビットがファイルの中の番号）
        let index = u32::try_from(face_index & 0xFFFF).ok()?;
        let in_file = |face: &&fontdb::FaceInfo| matches!(&face.source, fontdb::Source::File(path) if path == file);
        if !self.0.faces().any(|face| in_file(&face)) {
            self.0.load_font_file(file).ok()?;
        }
        let face = self
            .0
            .faces()
            .filter(in_file)
            .find(|face| face.index == index)?;
        face.families.first().map(|(name, _)| name.clone())
    }
}

/// fontconfig は Linux だけで引く
#[cfg(not(target_os = "linux"))]
fn ask_fontconfig() -> SystemFonts {
    SystemFonts::default()
}

/// macOS に入っている SF Mono。ふつうのフォントとしては登録されていないので、ファイルを読み込んで使う
const SF_MONO_FILES: [&str; 2] = [
    "/System/Library/Fonts/SFNSMono.ttf",
    "/System/Library/Fonts/SFNSMonoItalic.ttf",
];
const SF_MONO_FAMILY: &str = ".SF NS Mono";

/// その名前のフォントが入っているか（引いたフォントがその名前か。引けない名前は別のフォントに置き換わる）。
/// 入っているフォントを全部調べる（[`installed_fonts`]。macOS では 100 ミリ秒ほど）より速い
fn font_resolves(name: &str, cx: &App) -> bool {
    let text_system = cx.text_system();
    let id = text_system.resolve_font(&font(name.to_string()));
    text_system
        .get_font_for_id(id)
        .is_some_and(|found| found.family == name)
}

/// SF Mono を読み込めて、その名前で引けたら名前を返す（macOS 以外や、読めないときは `None`）
#[expect(
    clippy::disallowed_methods,
    reason = "OS のフォントのファイルを、テーマを当てるときに画面のスレッドで読む（一時的な許し）"
)]
fn sf_mono_font(cx: &App) -> Option<SharedString> {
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

/// テーマファイルに書かれた、gpui-component のテーマが読み捨てる色（テーマの名前ごと）。
/// gpui-component のテーマ（`ThemeRegistry`）と同じく、先に登録した名前を後から置き換えない
#[derive(Default)]
struct ThemeExtras(HashMap<SharedString, Extras>);

impl Global for ThemeExtras {}

/// 1 つのテーマの、zz だけが読む色
#[derive(Debug, Clone, Default, PartialEq)]
struct Extras {
    /// Vim のモード表示の色（`colors` の `vim.{モード}.background`。書かれていないモードは `None`）
    modes: PerMode<Option<Hsla>>,
    /// キーガイドの案内の色（`colors` の [`KEY_GUIDE_BACKGROUND`]）
    key_guide: Option<Hsla>,
    /// ラベルジャンプのラベルの色（`colors` の [`LABEL_BACKGROUND`]）
    label: Option<Hsla>,
    /// CSV / TSV の列の色（`highlight` の `csv.columns`。1 色以上。書かれていない・読めなければ `None`）
    csv_columns: Option<Rc<[Hsla]>>,
}

/// テーマファイルで CSV / TSV の列の色を書くキー（`highlight` の中）
const CSV_COLUMNS: &str = "csv.columns";

/// テーマファイルでキーガイドの案内の地の色を書くキー（`colors` の中）
const KEY_GUIDE_BACKGROUND: &str = "status_bar.key_guide.background";

/// テーマファイルでラベルジャンプのラベルの地の色を書くキー（`colors` の中）
const LABEL_BACKGROUND: &str = "label_jump.label.background";

/// 今の配色で描くモード表示の色（[`apply`] が設定とテーマから決める。`None` なら色を付けない）
struct ModeBadges(Option<PerMode<Badge>>);

impl Global for ModeBadges {}

/// 今の配色で描くキーガイドの案内の色（[`apply`] がテーマから決める）
struct KeyGuideBadge(Badge);

impl Global for KeyGuideBadge {}

/// 今の配色で描くラベルジャンプのラベルの色（[`apply`] がテーマから決める）
struct LabelBadge(Badge);

impl Global for LabelBadge {}

/// 今の配色のテーマファイルに書かれた列の色（[`apply`] が決める）
struct ThemeColumns(Option<Rc<[Hsla]>>);

impl Global for ThemeColumns {}

/// 本文のフォントの、名前と大きさのほか（[`apply`] が決める）。
/// gpui-component のテーマには等幅フォントの名前と大きさしかないので、別に持つ
struct MonoFontExtras {
    /// 文字の太さ（設定の `editor.font_weight`）
    weight: FontWeight,
    /// 本文のフォントにない字を借りるフォント（[`choose_fallbacks`]。Linux では借りるものがなくても空の一覧を持つ。
    /// ほかの OS では、設定の `font_family` に書いた借り先がなければ `None`）
    fallbacks: Option<FontFallbacks>,
}

impl Global for MonoFontExtras {}

/// UI のフォント（テーマの `font_family`）にない字を借りるフォント（[`apply`] が決める。Linux だけで、
/// 借りるものがなくても空の一覧を持つ。ほかの OS では `None`）。
/// gpui-component のテーマにはフォントの名前しかないので、別に持つ
struct UiFontFallbacks(Option<FontFallbacks>);

impl Global for UiFontFallbacks {}

/// テーマを読み込む。読めなかったファイルは知らせる文にして返す。
///
/// 何度呼んでもよい。テーマの一覧を開くたびに呼べば、置いたばかりのファイルも選べる
/// （登録済みの名前のテーマは置き換わらない）
pub fn load(cx: &mut App) -> Vec<Message> {
    load_from(crate::paths::themes_dir().as_deref(), cx)
}

/// `dir` のテーマファイル、同梱のテーマの順に登録する（同じ名前ならフォルダのものが勝つ）
#[expect(
    clippy::disallowed_methods,
    reason = "設定を読み直すときに画面のスレッドでテーマのファイルを読む。読む仕事と登録を分けるまでの一時的な許し"
)]
fn load_from(dir: Option<&Path>, cx: &mut App) -> Vec<Message> {
    let _span = crate::instrument::span("theme.load");
    let mut problems = Vec::new();
    for path in theme_files(dir) {
        let loaded = std::fs::read_to_string(&path)
            .map_err(ThemeError::Io)
            .and_then(|text| register(&text, cx));
        if let Err(error) = loaded {
            // ふだんも残る行にはファイルの名前と誤りの種類だけを書く（フォルダの名前と誤りの文は知らせの文面と
            // trace の行にだけ）
            let name = crate::logger::file_value(&path);
            log::warn!(
                "theme.load_failed name={name} reason={}",
                error.log_reason()
            );
            log::trace!(
                "theme.load_failed name={name} error={}",
                crate::logger::value(&error)
            );
            problems.push(message!("Cannot read theme {}: {}", path.display(), error));
        }
    }
    for (name, text) in BUNDLED {
        if let Err(error) = register(text, cx) {
            // 同梱のテーマはテストで読めることを確かめてあるので、読めなければ不具合
            log::error!(
                "theme.load_failed name={} builtin=true reason={}",
                crate::logger::value(name),
                error.log_reason()
            );
            log::trace!(
                "theme.load_failed name={} builtin=true error={}",
                crate::logger::value(name),
                crate::logger::value(&error)
            );
            problems.push(message!(
                "Cannot read the built-in theme {}: {}",
                name,
                error
            ));
        }
    }
    problems
}

/// `dir` にあるテーマファイル（名前順）
#[expect(
    clippy::disallowed_methods,
    reason = "設定を読み直すときに画面のスレッドでテーマのフォルダを読む。読む仕事と登録を分けるまでの一時的な許し"
)]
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

/// 同梱のテーマの名前か（ログに名前を書いてよいかを決める。利用者が置いたテーマの名前は書かない）。
/// 同梱のテーマファイルを読み直して比べるので、テーマを決めたときのような 1 回きりの所で呼ぶ
pub(crate) fn is_bundled(name: &str) -> bool {
    BUNDLED.iter().any(|(_, text)| {
        read_extras(&jsonc::to_json(text))
            .iter()
            .any(|(bundled, _)| bundled.as_ref() == name)
    })
}

/// テーマファイルを読めなかったわけ（[`load_from`]）。知らせの文には全文（[`std::fmt::Display`]）を入れ、ログの
/// `debug` 以上の行には種類と位置（[`Self::log_reason`]）だけを書く
#[derive(Debug)]
pub(crate) enum ThemeError {
    /// 読めない（OS のエラー）
    Io(std::io::Error),
    /// JSON として読めない・テーマの形に合わない（誤りの文は、誤った所の値を引くことがある）
    Json(serde_json::Error),
    /// gpui-component のそのほかの誤り（今は JSON の誤りしか返さない。文はログに書かない）
    Other(String),
}

impl ThemeError {
    /// ログの `reason=` の値: `io error="…"`（OS のエラー）・`syntax line=3 column=7`・`other`
    fn log_reason(&self) -> String {
        match self {
            Self::Io(error) => format!("io error={}", crate::logger::value(error)),
            Self::Json(error) => crate::logger::json_error(error),
            Self::Other(_) => "other".to_string(),
        }
    }
}

impl std::fmt::Display for ThemeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(error) => error.fmt(f),
            Self::Json(error) => error.fmt(f),
            Self::Other(error) => error.fmt(f),
        }
    }
}

/// テーマファイル 1 つ分を登録する（gpui-component のテーマと、zz だけが読む色）。
/// テストでは、設定フォルダに置く代わりにこれでテーマを足す
pub(crate) fn register(text: &str, cx: &mut App) -> Result<(), ThemeError> {
    let json = jsonc::to_json(text);
    ThemeRegistry::global_mut(cx)
        .load_themes_from_str(&json)
        // gpui-component の誤りの中は serde_json の誤り
        .map_err(|error| match error.downcast::<serde_json::Error>() {
            Ok(json) => ThemeError::Json(json),
            Err(other) => ThemeError::Other(other.to_string()),
        })?;
    let known = &mut cx.default_global::<ThemeExtras>().0;
    for (name, extras) in read_extras(&json) {
        known.entry(name).or_insert(extras);
    }
    Ok(())
}

/// テーマファイル（コメントを除いた JSON）の、テーマごとの zz だけが読む色。
/// 色の書き方は gpui-component のテーマのほかの色と同じ。読めない色は書かれていないものとして扱う
/// （gpui-component もテーマの読めない色は既定の色にして、知らせない）
fn read_extras(json: &str) -> Vec<(SharedString, Extras)> {
    #[derive(serde::Deserialize)]
    struct Set {
        #[serde(default)]
        themes: Vec<Entry>,
    }
    /// 名前がなくても読む（gpui-component と同じ。読めるファイルを同じにして、先に登録したものを揃える）。
    /// `highlight` は gpui-component と同じく `null` でもよい
    #[derive(serde::Deserialize)]
    struct Entry {
        #[serde(default)]
        name: SharedString,
        #[serde(default)]
        colors: HashMap<String, serde_json::Value>,
        #[serde(default)]
        highlight: Option<HashMap<String, serde_json::Value>>,
    }
    let Ok(set) = serde_json::from_str::<Set>(json) else {
        return Vec::new();
    };
    set.themes
        .into_iter()
        .map(|theme| {
            let color = |key: &str| {
                let value = theme.colors.get(key)?;
                let parsed = value.as_str().and_then(|text| try_parse_color(text).ok());
                if parsed.is_none() {
                    log_invalid_color(&theme.name, key, value);
                }
                parsed
            };
            let modes = PerMode::default()
                .map(|mode, ()| color(&format!("vim.{}.background", mode_colors::key(mode))));
            let key_guide = color(KEY_GUIDE_BACKGROUND);
            let label = color(LABEL_BACKGROUND);
            let csv_columns = theme
                .highlight
                .as_ref()
                .and_then(|highlight| highlight.get(CSV_COLUMNS))
                .and_then(|value| {
                    let parsed = read_color_list(value);
                    if parsed.is_none() {
                        log_invalid_color(&theme.name, CSV_COLUMNS, value);
                    }
                    parsed
                });
            let extras = Extras {
                modes,
                key_guide,
                label,
                csv_columns,
            };
            (theme.name, extras)
        })
        .collect()
}

/// 読めない色を書く: `warn` の行には色の項目（zz が決めた名前）と、書いてあった値の JSON の型だけ
/// （`theme.invalid_color key=vim.normal.background kind=string`）。テーマの名前と値は利用者が書いたものなので、
/// 同じ名前の `trace` の行にだけ書く
fn log_invalid_color(theme: &str, key: &str, value: &serde_json::Value) {
    let kind = match value {
        serde_json::Value::Null => "null",
        serde_json::Value::Bool(_) => "bool",
        serde_json::Value::Number(_) => "number",
        serde_json::Value::String(_) => "string",
        serde_json::Value::Array(_) => "array",
        serde_json::Value::Object(_) => "object",
    };
    log::warn!("theme.invalid_color key={key} kind={kind}");
    log::trace!(
        "theme.invalid_color key={key} theme={} value={}",
        crate::logger::value(theme),
        crate::logger::value(value)
    );
}

/// 1 色以上の色の配列。どれか 1 つでも読めなければ、全体を読めないものとする
/// （読めた色だけを使うと、それより後ろの列の色がずれるため）
fn read_color_list(value: &serde_json::Value) -> Option<Rc<[Hsla]>> {
    let colors: Vec<Hsla> = value
        .as_array()?
        .iter()
        .map(|color| color.as_str().and_then(|text| try_parse_color(text).ok()))
        .collect::<Option<_>>()?;
    (!colors.is_empty()).then(|| Rc::from(colors))
}

/// 今の配色で、そのモードの表示を描く色（`None` なら色を付けない）
pub fn mode_badge(mode: ModeKind, cx: &App) -> Option<Badge> {
    cx.try_global::<ModeBadges>()?
        .0
        .map(|badges| badges.get(mode))
}

/// 今の配色で、キーガイドの案内を描く色（配色を当てる前は `None`）
pub fn key_guide_badge(cx: &App) -> Option<Badge> {
    cx.try_global::<KeyGuideBadge>().map(|badge| badge.0)
}

/// 今の配色で、ラベルジャンプのラベルを描く色（配色を当てる前は `None`）
pub fn label_badge(cx: &App) -> Option<Badge> {
    cx.try_global::<LabelBadge>().map(|badge| badge.0)
}

/// 今の配色のテーマファイルに書かれた、CSV / TSV の列の色（1 色以上。書かれていなければ `None`）
pub fn csv_columns(cx: &App) -> Option<Rc<[Hsla]>> {
    cx.try_global::<ThemeColumns>()?.0.clone()
}

/// パレットの候補で、打った文字に一致した文字の色。
///
/// テーマの `list.highlight.foreground`（書いていなければテーマの青）を、一覧の地（`popover.background`）と、
/// 選んでいる行の地（`list.active.background` を一覧の地に重ねた色）のどちらの上でも読める濃さに直す
/// （コントラスト比 [`mode_colors::MIN_CONTRAST`] 以上。白か黒へ寄せるだけなので、色相は残る）。
/// 太さで見せないのは、太さの段が少ないフォントでは差が見えにくいから
pub fn palette_match_color(cx: &App) -> Hsla {
    let theme = Theme::global(cx);
    let list = theme.popover;
    let selected = list.blend(theme.list_active);
    let color = to_color(list.blend(theme.list_highlight_foreground))
        .separated_from(to_color(list), mode_colors::MIN_CONTRAST)
        .separated_from(to_color(selected), mode_colors::MIN_CONTRAST);
    Hsla::from(rgb(color.to_u32()))
}

/// 本文の文字の太さ（設定の `editor.font_weight`。当てる前は標準の太さ）
pub fn mono_font_weight(cx: &App) -> FontWeight {
    cx.try_global::<MonoFontExtras>()
        .map_or(FontWeight::NORMAL, |extras| extras.weight)
}

/// 本文の字で書く見出し（表の見出しの行）の太さ。本文の太さより 2 段（200）太くし、下限は 600、上限は 900。
/// 本文を太くしても、見出しが本文より細くならないように（決め打ちの 600 だと、本文 700 で逆になる）。本文を細く
/// しても、見出しは太字にする（Regular と Bold しかないフォントで、500 以下は Regular で描かれる）
pub fn mono_heading_weight(cx: &App) -> FontWeight {
    heading_weight(mono_font_weight(cx))
}

/// [`mono_heading_weight`] の決め方（本文の太さ + 200、下限 600、上限 900）
fn heading_weight(body: FontWeight) -> FontWeight {
    FontWeight((body.0 + 200.).clamp(FontWeight::SEMIBOLD.0, FontWeight::BLACK.0))
}

/// 本文のフォントにない字を借りるフォント（当てる前と、ほかの OS で借り先を書いていなければ `None`）
fn mono_font_fallbacks(cx: &App) -> Option<FontFallbacks> {
    cx.try_global::<MonoFontExtras>()?.fallbacks.clone()
}

/// 本文のフォント（テーマの等幅フォントと、設定の太さ・字を借りるフォント）。エディタコンポーネントの外で本文の字を
/// 描くとき（カーソルの下の字・改行の印・差分の行番号）に使い、エディタコンポーネントが描く本文と同じ形にする
pub fn mono_font(cx: &App) -> Font {
    Font {
        weight: mono_font_weight(cx),
        fallbacks: mono_font_fallbacks(cx),
        ..font(Theme::global(cx).mono_font_family.clone())
    }
}

/// テーマの等幅フォントで字を書く要素（エディタコンポーネント・表・キーの名前）に、本文のフォントにない字を
/// 借りるフォントを当てる（中の要素にも効く）。Linux では借りるものがなくても空の一覧を当て、外側の
/// UI の借り先（[`UiFallbacks`]。等幅でない）を受け継がないようにする。ほかの OS では、設定に書いた借り先が
/// なければ何も変えない
pub trait MonoFallbacks: Styled + Sized {
    #[must_use]
    fn mono_fallbacks(mut self, cx: &App) -> Self {
        self.text_style().font_fallbacks = mono_font_fallbacks(cx);
        self
    }
}

impl<E: Styled> MonoFallbacks for E {}

/// UI の字を書く要素の根元（作業画面）に、UI のフォントにない字を借りるフォントを当てる（中の要素にも効く。
/// 等幅の字を書く要素は [`MonoFallbacks`] で当て直す）。ほかの OS では何も変えない。
/// ツールチップ（GPUI がウインドウの根元とは別に描く）と、gpui-component の Root が作業画面のそばに描く層
/// （ダイアログ・通知。今は使っていない）には届かない（UI のフォントそのものにある字は、それで描く。[`default_ui_font`]）
pub trait UiFallbacks: Styled + Sized {
    #[must_use]
    fn ui_fallbacks(mut self, cx: &App) -> Self {
        self.text_style().font_fallbacks = cx
            .try_global::<UiFontFallbacks>()
            .and_then(|fallbacks| fallbacks.0.clone());
        self
    }
}

impl<E: Styled> UiFallbacks for E {}

/// 同梱のテーマを、設定フォルダにないものだけ書き出す（利用者が書き換えたものは上書きしない）。
/// 起動のときに 1 度呼ぶ。書けなかったものは知らせる文にして返す
pub fn install_bundled() -> Vec<Message> {
    crate::paths::themes_dir().map_or_else(Vec::new, |dir| export_bundled(&dir))
}

#[expect(
    clippy::disallowed_methods,
    reason = "起動のとき、ウインドウを出す前に同梱のテーマを書き出す（一時的な許し）"
)]
fn export_bundled(dir: &Path) -> Vec<Message> {
    let mut problems = Vec::new();
    for (name, text) in BUNDLED {
        let path = dir.join(name);
        if path.exists() {
            continue;
        }
        let written = std::fs::create_dir_all(dir).and_then(|()| std::fs::write(&path, text));
        if let Err(error) = written {
            problems.push(message!("Cannot write {}: {}", path.display(), error));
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
/// テーマを当てたあと、設定で上書きするもの（本文の背景・文字色・今いる行の色、フォントと字の太さ、カーソル）を重ねる。
/// 文字の描き方（`window.text_rendering`）もここで当てる（起動のときと、設定を読み直したときに通る）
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
    let default_font = DEFAULT_FONT.get_or_init(|| default_mono_font(cx)).clone();
    let ui_font = DEFAULT_UI_FONT.get_or_init(|| default_ui_font(cx)).clone();
    let (font_family, written_fallbacks) = match &config.editor.font_family {
        Some(families) => choose_fonts(families, &default_font, cx),
        None => (default_font, Vec::new()),
    };
    // テーマを入れるのと、zz が重ねる色は、分けて 2 回に渡す。コンポーネントは「この更新で触っていない欄」を
    // 更新の**前**の値と比べて決め、触っていない欄にはテーマファイルの色（グラデーション）を戻す。同じテーマを
    // 2 度当てると、前の更新で直した値と同じ値を書くことになって「触っていない」と見なされ、直しが捨てられる
    // （起動では、ウインドウの外観の知らせで 2 度目が来る）
    Theme::update(cx, |theme| match &file {
        Some(file) => {
            theme.apply_config(file);
            if let Some(family) = ui_font_family(file.font_family.as_ref(), ui_font.as_ref()) {
                theme.font_family = family;
            }
        }
        None => theme.mode = mode,
    });
    // テーマが選択色を決めているか（決めていなければ、コンポーネントの既定の薄い色になっている）
    let themed_selection = file
        .as_ref()
        .is_some_and(|file| file.colors.selection.is_some());
    Theme::update(cx, |theme| {
        overlay(theme, config, font_family, themed_selection);
    });
    let extras = file
        .as_ref()
        .and_then(|file| cx.try_global::<ThemeExtras>()?.0.get(&file.name).cloned())
        .unwrap_or_default();
    let badges = mode_badges(config, extras.modes, Theme::global(cx));
    cx.set_global(ModeBadges(badges));
    let key_guide = key_guide_badge_of(config, extras.key_guide, Theme::global(cx));
    cx.set_global(KeyGuideBadge(key_guide));
    let label = label_badge_of(extras.label, Theme::global(cx));
    cx.set_global(LabelBadge(label));
    // 列の色の上書き（設定の `csv_palette`）と組み込みの色は、色を付けるときに決める（`crate::highlight`）。
    // タブは配色が変わった知らせ（`Theme` の global）で色を付け直す。知らせは今の更新が終わってから届くので、
    // テーマを当てたあとに置いても間に合う
    cx.set_global(ThemeColumns(extras.csv_columns));
    set_mono_font_extras(config, &written_fallbacks, cx);
    set_ui_font_fallbacks(cx);
    set_text_rendering(config.window.text_rendering, cx);
}

/// 文字の描き方（設定の `window.text_rendering`）を GPUI に当てる。アプリ全体に効く。
/// 変わったときだけ、すべてのウインドウを描き直す（描き直さないと、前の描き方で描いた字が残る）
fn set_text_rendering(rendering: TextRendering, cx: &mut App) {
    let mode = match rendering {
        TextRendering::Auto => TextRenderingMode::PlatformDefault,
        TextRendering::Grayscale => TextRenderingMode::Grayscale,
        TextRendering::Subpixel => TextRenderingMode::Subpixel,
    };
    if cx.text_rendering_mode() != mode {
        log::debug!("theme.text_rendering mode={mode:?}");
        cx.set_text_rendering_mode(mode);
        cx.refresh_windows();
    }
}

/// モード表示を描く色を、設定・テーマファイルの色・当てたテーマから決める。
/// テーマファイルの半透明の色はステータスバーの地に重ねた色にする（透明ならステータスバーの地と同じ）
fn mode_badges(
    config: &AppConfig,
    themed: PerMode<Option<Hsla>>,
    theme: &Theme,
) -> Option<PerMode<Badge>> {
    let themed = themed.map(|_, color| color.map(|color| on_status_bar(color, theme)));
    let built_in = if theme.mode.is_dark() {
        &mode_colors::BUILT_IN_DARK
    } else {
        &mode_colors::BUILT_IN_LIGHT
    };
    config
        .vim
        .mode_badges(&themed, built_in, text_colors(theme))
}

/// キーガイドの案内を描く色を、設定・テーマファイルの色・当てたテーマから決める
fn key_guide_badge_of(config: &AppConfig, themed: Option<Hsla>, theme: &Theme) -> Badge {
    let built_in = if theme.mode.is_dark() {
        mode_colors::KEY_GUIDE_DARK
    } else {
        mode_colors::KEY_GUIDE_LIGHT
    };
    let themed = themed.map(|color| on_status_bar(color, theme));
    config
        .vim
        .key_guide_badge(themed, built_in, text_colors(theme))
}

/// ラベルジャンプのラベルを描く色を、テーマファイルの色と当てたテーマから決める。ラベルは本文の上に描くので、
/// 半透明の色は本文の地に重ね、文字の色の候補も本文の地の色と文字色にする
fn label_badge_of(themed: Option<Hsla>, theme: &Theme) -> Badge {
    let built_in = if theme.mode.is_dark() {
        mode_colors::LABEL_DARK
    } else {
        mode_colors::LABEL_LIGHT
    };
    let background = themed.map_or(built_in, |color| to_color(theme.background.blend(color)));
    let text = TextColors {
        surface: to_color(theme.background),
        foreground: to_color(theme.foreground),
    };
    Badge::on(background, text)
}

/// テーマファイルの色をステータスバーの地に重ねた色（半透明の色を重ねた色にする。透明ならステータスバーの地と同じ）
fn on_status_bar(color: Hsla, theme: &Theme) -> Color {
    to_color(theme.status_bar.blend(color))
}

/// モード表示とキーガイドの案内に書く文字の色の候補（ステータスバーの地の色と文字色）
fn text_colors(theme: &Theme) -> TextColors {
    TextColors {
        surface: to_color(theme.status_bar),
        foreground: to_color(theme.foreground),
    }
}

/// 画面の色を zz-core の色にする（透明度は捨てる）
pub(crate) fn to_color(color: Hsla) -> Color {
    let rgba = Rgba::from(color);
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "0〜1 に収めてから 0〜255 の整数に丸める"
    )]
    let channel = |value: f32| (value.clamp(0., 1.) * 255.).round() as u8;
    Color::rgb(channel(rgba.r), channel(rgba.g), channel(rgba.b))
}

/// 設定のフォントの候補から、本文のフォント（入っている最初のもの。なければ既定の等幅フォント）と、そのあとに
/// 書いた入っているもの（本文のフォントにない字を借りる先。書いた順）を選ぶ。
/// 入っていない名前を渡すと GPUI は文字を並べるときに落ちるので、必ず入っているものにする
fn choose_fonts(
    families: &FontFamilies,
    default_font: &SharedString,
    cx: &App,
) -> (SharedString, Vec<SharedString>) {
    // SF Mono は、既定のフォントを決めるときに読み込んである（既定にしなかったときも）
    let sf_mono_loaded = cfg!(target_os = "macos") && font_resolves(SF_MONO_FAMILY, cx);
    let chosen = families.choose(installed_fonts(sf_mono_loaded, cx));
    let name = |choice: FontChoice<'_>| match choice {
        // ファイルから読み込んだ SF Mono は `.SF NS Mono` という名前で引く
        FontChoice::Installed(SF_MONO_ALIAS) if sf_mono_loaded => {
            SharedString::new_static(SF_MONO_FAMILY)
        }
        FontChoice::Installed(name) => SharedString::from(name.to_string()),
        FontChoice::Default => default_font.clone(),
    };
    let primary = name(chosen.primary);
    let fallbacks: Vec<SharedString> = chosen.fallbacks.into_iter().map(name).collect();
    // 決めたものは入っているフォントの名前か既定のものだけ。設定に書いた名前（入っていないものも）は trace の行に
    log::debug!(
        "font.family_resolved primary={} fallbacks={}",
        crate::logger::value(&primary),
        crate::logger::value(fallbacks.join(", "))
    );
    log::trace!(
        "font.family_resolved asked={}",
        crate::logger::value(families)
    );
    (primary, fallbacks)
}

/// 本文のフォントの太さ（設定）と、字を借りるフォント（`written`（設定の `font_family` で本文のフォントのあとに
/// 書いたもの）と OS が選ぶもの。[`choose_fallbacks`]）を決めて覚える。借りるフォントが変わったら（起動のときも）
/// ログに書く
fn set_mono_font_extras(config: &AppConfig, written: &[SharedString], cx: &mut App) {
    let weight = FontWeight(f32::from(config.editor.font_weight.get()));
    let primary = Theme::global(cx).mono_font_family.clone();
    let written: Vec<&str> = written.iter().map(SharedString::as_ref).collect();
    let fonts = choose_fallbacks(&primary, &written, &system_fonts().mono_by_lang, cx);
    let fallbacks = fonts.as_deref().map(font_fallbacks);
    let changed = cx
        .try_global::<MonoFontExtras>()
        .is_none_or(|extras| extras.fallbacks != fallbacks);
    if changed {
        log_fallbacks("mono", &primary, fonts.as_deref());
    }
    cx.set_global(MonoFontExtras { weight, fallbacks });
}

/// UI のフォントにない字を借りるフォント（[`choose_fallbacks`]）を決めて覚える。変わったら（起動のときも）ログに書く。
/// UI のフォントの名前は、gpui-component が `.SystemUIFont` を入っているフォントの名前に置き換える前のこともある
/// （置き換えたあとの名前と同じフォントを借りても、先に UI のフォントで描くので見た目は変わらない）
fn set_ui_font_fallbacks(cx: &mut App) {
    let primary = Theme::global(cx).font_family.clone();
    let fonts = choose_fallbacks(&primary, &[], &system_fonts().sans_by_lang, cx);
    let fallbacks = fonts.as_deref().map(font_fallbacks);
    let changed = cx
        .try_global::<UiFontFallbacks>()
        .is_none_or(|current| current.0 != fallbacks);
    if changed {
        log_fallbacks("ui", &primary, fonts.as_deref());
    }
    cx.set_global(UiFontFallbacks(fallbacks));
}

/// 字を借りるフォントをログに書く（当てるときだけ。`kind` は本文・UI のどちらか）
fn log_fallbacks(kind: &str, primary: &str, fonts: Option<&[FallbackFont<'_>]>) {
    let Some(fonts) = fonts else {
        return;
    };
    let listed: Vec<String> = fonts.iter().map(ToString::to_string).collect();
    log::debug!(
        "font.fallbacks kind={kind} primary={} list={}",
        crate::logger::value(primary),
        crate::logger::value(listed.join(", "))
    );
}

/// フォント（`primary`）にない字を借りるフォント（借りる順）。設定に書いた借り先（`written`。UI のフォントには
/// ない）を先に、そのあとに fontconfig が言語ごとに選ぶもの（`by_lang`。Linux だけ。GPUI の既定は cosmic-text の
/// 決め打ちの一覧で、OS の設定に従わない）を並べる。
///
/// Linux では借りるものがなくても空の一覧で返す（空でも当てて、外側の要素の借り先を受け継がないように）。
/// macOS では書いた借り先があればそれだけを返し（GPUI が Core Text に、OS の借り先より前に見るものとして渡す）、
/// なければ `None`（OS が借りる）
fn choose_fallbacks<'a>(
    primary: &str,
    written: &[&'a str],
    by_lang: &'a [(&'static str, Option<String>)],
    cx: &App,
) -> Option<Vec<FallbackFont<'a>>> {
    let linux = cfg!(target_os = "linux");
    // macOS で書いた借り先がないときは、入っているフォントを調べずに済ませる（調べると 100 ミリ秒ほどかかる）
    if !linux && written.is_empty() {
        return None;
    }
    let by_lang: Vec<(&'static str, Option<&str>)> = by_lang
        .iter()
        .map(|(lang, name)| (*lang, name.as_deref()))
        .collect();
    let fonts = fallback_fonts(written, &by_lang, primary, installed_fonts(false, cx));
    (linux || !fonts.is_empty()).then_some(fonts)
}

/// GPUI に渡す形の、字を借りるフォント
fn font_fallbacks(fonts: &[FallbackFont<'_>]) -> FontFallbacks {
    FontFallbacks::from_fonts(fonts.iter().map(|font| font.family.to_string()).collect())
}

/// 設定に書く SF Mono の名前
const SF_MONO_ALIAS: &str = "SF Mono";

/// テストで、入っているフォントの名前にするもの（GPUI のテストの文字の仕組みはフォントの名前を返さない。
/// [`installed_fonts`] の覚えはプロセスで 1 つなので、それより先に見る）
#[cfg(test)]
struct TestInstalledFonts(&'static [String]);

#[cfg(test)]
impl Global for TestInstalledFonts {}

/// 入っているフォントの名前（一度だけ調べる。macOS では 100 ミリ秒ほどかかる）。
/// SF Mono をファイルから読み込めていて、フォントとしては入っていなければ `SF Mono` も入っていることにする
fn installed_fonts(sf_mono_loaded: bool, cx: &App) -> &'static [String] {
    static NAMES: OnceLock<Vec<String>> = OnceLock::new();
    #[cfg(test)]
    if let Some(names) = cx.try_global::<TestInstalledFonts>() {
        return names.0;
    }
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

    // 問いを出すときに窓を覆う層: コンポーネントの既定は黒の α なので、暗いテーマではほとんど見えない
    // （`#141414` に黒を 20% 重ねても `#101010`）。覆ったと分かるまで、zz が α を決める
    theme.overlay = overlay_color(theme.overlay, body, theme.mode);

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

/// 問いを出すときに窓を覆う層が、本文の地から明るさでこれだけは離れるようにする（タブバーと同じ流儀。
/// 広い面なので、コントラスト比でなく明るさの差で見る）
const OVERLAY_CONTRAST_DARK: f32 = 0.06;
const OVERLAY_CONTRAST_LIGHT: f32 = 0.07;

/// 覆う層の濃さの上限。これを超えないと明るさが足りない色なら、地から遠い端に振る。
///
/// 濃く覆うと問いの後ろの本文が読めなくなるのと、同梱のどのテーマでも同じ濃さ（0.07 くらい）に揃うため:
/// 暗いテーマ（地の明るさ 0.07〜0.19）は黒で覆うと 0.3 を超えるので、どれも白で薄く覆うことになる
const MAX_OVERLAY_ALPHA: f32 = 0.25;

/// 窓を覆う層の色。テーマの色（書いていなければコンポーネントの既定の黒）の色味は残し、**α だけ zz が決める**。
///
/// 灰色を重ねたあとの明るさは `α × 覆う色 + (1 - α) × 地` なので、要る α は `明るさの差 ÷ 覆う色と地の明るさの差`。
/// 薄く（[`MAX_OVERLAY_ALPHA`] まで）重ねて届かないなら、地から遠い端（地が暗ければ白、明るければ黒）に振る。
/// 暗いテーマを黒で覆っても暗くならないのが、いちばん多い場合
fn overlay_color(veil: Hsla, body: Hsla, mode: ThemeMode) -> Hsla {
    let contrast = if mode.is_dark() {
        OVERLAY_CONTRAST_DARK
    } else {
        OVERLAY_CONTRAST_LIGHT
    };
    let alpha_for = |veil: f32| {
        let distance = (veil - body.l).abs();
        (distance > f32::EPSILON).then(|| contrast / distance)
    };
    let (veil, alpha) = match alpha_for(veil.l) {
        Some(alpha) if alpha <= MAX_OVERLAY_ALPHA => (veil, alpha),
        // テーマの色では薄く覆って届かない（地と明るさが近い）ので、反対側の端から覆う
        _ => {
            let far = if body.l < 0.5 { 1. } else { 0. };
            (Hsla { l: far, ..veil }, alpha_for(far).unwrap_or(1.))
        }
    };
    Hsla {
        a: alpha.clamp(0., 1.),
        ..veil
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

#[cfg(test)]
mod tests;
