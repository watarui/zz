//! 設定（`config.toml`）
//!
//! TOML を [`parse`] で一度だけ解析し、検証済みの型（[`Color`]・[`Palette`]・
//! [`EscapeSequence`]・[`NonBlank`] など）でできた [`AppConfig`] にする（Parse, Don't Validate）。
//! 以降のコードは「色の文字列が壊れていたら」といった防御を持たない。
//!
//! 欠けたキーはデフォルトで補い、不正な値はデフォルトのまま警告にする。
//!
//! 決まりごと:
//! - `window.tabbing`（macOS のウインドウのタブ化）はない。zz は自前のタブバーを使う。
//! - `editor.font_family` の既定は「指定なし」（OS が等幅に選ぶフォント。Linux は fontconfig の `monospace`、
//!   macOS は SF Mono。使えなければエディタコンポーネントの既定のフォント）。OS ごとに入っているフォントが違うため。
//!   VS Code と同じくカンマで区切って候補を並べられ、入っている最初のものを使う（[`FontFamilies`]）。
//!   選んだフォントにない字は、そのあとに書いた入っているフォントから書いた順に借り、Linux ではさらに OS が
//!   言語ごとに等幅に選ぶフォントから借りる（[`fallback_fonts`]）。
//! - 色は文字列ではなく [`Color`]、CSV の色は空にできない [`Palette`] で持つ。

mod choices;
mod font;
mod keys;
pub mod mode_colors;
mod non_default;
mod parser;
mod tab_style;
mod template;
mod types;

pub use choices::SettingChoices;
pub use font::{
    ChosenFonts, FALLBACK_LANGS, FallbackFont, FallbackSource, FontChoice, FontFamilies,
    FontFamily, fallback_fonts, preferred_mono_font, system_font,
};
pub use keys::{KeysConfig, ShortcutKey};
pub use non_default::non_default;
pub use template::TEMPLATE;

pub use parser::{ConfigError, ConfigWarning, ParseOutcome, parse};
pub use tab_style::{SideTitle, TabStyle, TabTitle};
pub use types::{Color, EscapeSequence, FontWeight, NonBlank, Palette, TabWidth};

use crate::i18n::UiLanguage;
use crate::key::VimKey;
use mode_colors::{Badge, PerMode, TextColors};

#[derive(Debug, Clone, PartialEq, Default)]
pub struct AppConfig {
    /// キーの流儀（設定ファイルの一番上の `keymap`）
    pub keymap: KeyStyle,
    pub window: WindowConfig,
    pub palette: PaletteConfig,
    pub editor: EditorConfig,
    pub theme: ThemeConfig,
    pub vim: VimConfig,
    pub cursor: CursorConfig,
    pub invisibles: InvisiblesConfig,
    pub csv: CsvConfig,
    pub files: FilesConfig,
    pub ui: UiConfig,
    pub log: LogConfig,
    pub usage: UsageConfig,
    /// キーの割り当て（`[keys]`）
    pub keys: KeysConfig,
}

/// キーの流儀（`keymap`）。本文と表（CSV / TSV）の両方に効く。
///
/// ON / OFF の `bool` ではなく enum にするのは、流儀を足したときに、分けている所をコンパイラが
/// すべて教えてくれるようにするため（使う側は `==` で比べず `match` で分ける）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum KeyStyle {
    /// Vim のキー
    #[default]
    Vim,
    /// Vim を使わない（本文はそのまま打ち、表は表計算ソフトと同じく矢印で動いて打った文字で書き始める）
    Plain,
}

impl ConfigEnum for KeyStyle {
    const CHOICES: &[(&str, Self)] = &[("vim", Self::Vim), ("plain", Self::Plain)];
}

/// 画面に出す言葉
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct UiConfig {
    /// メニュー・パレット・知らせの言語（既定は英語）
    pub language: UiLanguage,
}

impl ConfigEnum for UiLanguage {
    const CHOICES: &[(&str, Self)] = &[("en", Self::En), ("ja", Self::Ja)];
}

/// ログファイルに書く細かさ
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct LogConfig {
    pub level: LogLevel,
}

/// ログの細かさ（`log.level`）。下のものほど細かく、上のものをすべて含む
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub enum LogLevel {
    /// 書かない
    Off,
    Error,
    Warn,
    /// 起動・ファイルの開閉・遅かった処理など（打った文字やファイルの中身は書かない）
    #[default]
    Info,
    /// 状態の変化（フォーカス・選択・タブ）
    Debug,
    /// キーごとの記録。**打った文字が残る**ので、不具合を調べるときだけ使う
    Trace,
}

impl ConfigEnum for LogLevel {
    const CHOICES: &[(&str, Self)] = &[
        ("off", Self::Off),
        ("error", Self::Error),
        ("warn", Self::Warn),
        ("info", Self::Info),
        ("debug", Self::Debug),
        ("trace", Self::Trace),
    ];
}

impl LogLevel {
    /// 設定ファイルや環境変数に書く名前から読む
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        Self::CHOICES
            .iter()
            .find(|(choice, _)| choice.eq_ignore_ascii_case(name))
            .map(|(_, level)| *level)
    }
}

/// 使用回数（どのコマンド・Ex コマンド・Vim のキーを何回使ったか）を数えるか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UsageConfig {
    /// 数えてファイルに貯める（`false` で、数えるのも書くのも止める。貯める形は [`crate::app::usage`]。数えるのと書くのは Shell）
    pub enabled: bool,
}

impl Default for UsageConfig {
    fn default() -> Self {
        Self { enabled: true }
    }
}

/// CSV / TSV の見せ方
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CsvConfig {
    /// 表（行と列のマス目）で開く（`false` なら、列ごとに色を分けたテキストで開く）
    pub table: bool,
    /// CSV / TSV の行を折り返す（ほかのファイルは `editor.soft_wrap`）。既定は折り返さない（行が長く数も多いので、
    /// 折り返しの計算で開くのが遅くなる。タブごとに `:set wrap` や折り返しのボタンで切り替えられる）
    pub soft_wrap: bool,
}

impl Default for CsvConfig {
    fn default() -> Self {
        Self {
            table: true,
            soft_wrap: false,
        }
    }
}

/// ファイルの記録と開き方
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FilesConfig {
    /// 最近使ったファイルを覚えておく数（1〜1000）
    pub recent_limit: u32,
    /// git で管理されているファイルを、読み取り専用で開く（解くのは読み取り専用の切り替え）
    pub read_only_tracked: bool,
    /// 保存のとき、末尾に改行がなければ足すか
    pub final_newline: FinalNewline,
}

impl Default for FilesConfig {
    fn default() -> Self {
        Self {
            recent_limit: 100,
            read_only_tracked: false,
            final_newline: FinalNewline::Keep,
        }
    }
}

/// 保存のとき、ファイルの末尾に改行がなければ足すか（editorconfig の `insert_final_newline`）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FinalNewline {
    /// 足さない（テキストのまま書く）
    #[default]
    Keep,
    /// 足す（書く前に本文にも足す。ふつうの編集なので、元に戻せる）
    Add,
}

impl ConfigEnum for FinalNewline {
    const CHOICES: &[(&str, Self)] = &[("keep", Self::Keep), ("add", Self::Add)];
}

/// ウインドウの枠まわり
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "設定ファイルの独立した ON / OFF の項目をそのまま持つ"
)]
pub struct WindowConfig {
    /// タイトルバーにコマンドパレットの入力欄を常に出す（`false` なら小さなアイコンだけ）
    pub command_bar: bool,
    /// タブバーのスタイル（選んでいないタブの名前をどこまで出すか）
    pub tab_style: TabStyle,
    /// 文字の描き方（字の縁をぼかす方法）
    pub text_rendering: TextRendering,
    /// ステータスバーにファイルのアクセス権（`644` など。押すと変えるメニュー）を出す（既定は出さない。
    /// パレットの Change Permissions はいつも使える）
    pub status_bar_permissions: bool,
    /// エラーの知らせを OS の通知にも出す（既定は出さない。ステータスバーにはいつも出す。[`crate::app::os_notice`]）
    pub os_notifications: bool,
    /// CSV / TSV と JSON のテキストのタブに、案内バー（カーソルの所が何かを出す 1 行）を出す（既定は出す。固定長の
    /// レコードの案内バーは、設定によらず出す。[`crate::app::guide`]）
    pub guide_bar: bool,
}

impl Default for WindowConfig {
    fn default() -> Self {
        Self {
            command_bar: false,
            tab_style: TabStyle::default(),
            text_rendering: TextRendering::default(),
            status_bar_permissions: false,
            os_notifications: false,
            guide_bar: true,
        }
    }
}

/// 文字の描き方（`window.text_rendering`）。字の縁を灰色の濃淡でぼかすか、画素の赤・緑・青を別々に使って
/// ぼかすか。どちらがきれいに見えるかは画面の解像度と好みによるので、選べるようにする
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TextRendering {
    /// OS ごとの既定（GPUI が決める）
    #[default]
    Auto,
    /// 灰色の濃淡（グレースケール）
    Grayscale,
    /// 画素の赤・緑・青を別々に使う（サブピクセル）。画面が対応していなければ灰色の濃淡になる
    Subpixel,
}

impl ConfigEnum for TextRendering {
    const CHOICES: &[(&str, Self)] = &[
        ("auto", Self::Auto),
        ("grayscale", Self::Grayscale),
        ("subpixel", Self::Subpixel),
    ];
}

/// パレットの開き方
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PaletteConfig {
    /// Shift を 2 回続けて押すと、すべてを検索を開く（`false` で止める。見張りは
    /// [`crate::app::double_shift`]。止めたときに入力を渡さないのは Shell）
    pub double_shift: bool,
}

impl Default for PaletteConfig {
    fn default() -> Self {
        Self { double_shift: true }
    }
}

#[derive(Debug, Clone, PartialEq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "設定ファイルの独立した ON / OFF の項目をそのまま持つ"
)]
pub struct EditorConfig {
    /// `None` なら OS が等幅に選ぶフォント（[`system_font`]。使えなければエディタコンポーネントの既定のフォント）
    pub font_family: Option<FontFamilies>,
    /// 0 より大きく 200 以下
    pub font_size: f64,
    /// 本文の文字の太さ（本文と差分の一覧）
    pub font_weight: FontWeight,
    /// 0.5 以上 5 以下
    pub line_height: f64,
    pub tab_width: TabWidth,
    pub soft_wrap: bool,
    /// 行番号を表示するか
    pub line_numbers: bool,
    /// 行番号の左に変更箇所の印（足した・変えた・消した行）を出すか
    pub change_marks: bool,
    /// カーソルのある行の背景に色を付けるか
    pub highlight_current_line: bool,
}

impl Default for EditorConfig {
    fn default() -> Self {
        Self {
            font_family: None,
            font_size: 14.0,
            font_weight: FontWeight::NORMAL,
            line_height: 1.6,
            tab_width: TabWidth::DEFAULT,
            soft_wrap: true,
            line_numbers: true,
            change_marks: true,
            highlight_current_line: true,
        }
    }
}

/// 設定ファイルで文字列として書く列挙型
pub trait ConfigEnum: Sized + Copy + 'static {
    /// 設定ファイルに書く名前と値の組
    const CHOICES: &[(&str, Self)];
}

/// Vim のレジスタと OS のクリップボードのつなぎ方（`vim.clipboard`）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ClipboardSync {
    /// ヤンクも削除もクリップボードに書き、ほかでコピーしたものを `p` で貼る（Vim の `clipboard=unnamedplus`）
    #[default]
    Always,
    /// ヤンクだけクリップボードに書く。削除した文字列は zz の中だけで覚える
    Yank,
    /// クリップボードとやり取りしない（Vim の既定）
    Never,
}

impl ConfigEnum for ClipboardSync {
    const CHOICES: &[(&str, Self)] = &[
        ("always", Self::Always),
        ("yank", Self::Yank),
        ("never", Self::Never),
    ];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Appearance {
    #[default]
    System,
    Light,
    Dark,
}

impl ConfigEnum for Appearance {
    const CHOICES: &[(&str, Self)] = &[
        ("system", Self::System),
        ("light", Self::Light),
        ("dark", Self::Dark),
    ];
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThemeConfig {
    pub appearance: Appearance,
    pub preset: NonBlank,
    /// `None` ならプリセットの色を使う
    pub background: Option<Color>,
    pub foreground: Option<Color>,
    /// CSV / TSV の列ごとの色。`None` ならプリセットのパレットを使う
    pub csv_palette: Option<Palette>,
    /// カーソルのある行の背景色。`None` なら文字色をごく薄くした色
    pub current_line: Option<Color>,
    /// 選択範囲の色（半透明で文字の下に重ねる）。`None` ならテーマの色（テーマになければ青）
    pub selection: Option<Color>,
}

impl Default for ThemeConfig {
    fn default() -> Self {
        Self {
            appearance: Appearance::System,
            preset: NonBlank::from_static("zz"),
            background: None,
            foreground: None,
            csv_palette: None,
            current_line: None,
            selection: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "設定ファイルの独立した ON / OFF の項目をそのまま持つ"
)]
pub struct VimConfig {
    /// Insert から Normal へ抜ける 2 文字のシーケンス。空なら無効
    pub escape_sequences: Vec<EscapeSequence>,
    /// 1 以上 5000 以下
    pub escape_timeout_ms: u32,
    pub clipboard: ClipboardSync,
    /// ステータスバーのモード表示をモードごとの色にする
    pub mode_colors: bool,
    /// モード表示の地の色（`normal_color` など。書いたモードだけ `Some`。書かなければテーマの色）
    pub colors: PerMode<Option<Color>>,
    /// ステータスバーの右下のキーガイドの案内の地の色（`key_guide_color`。モードに合わせて変わらない。
    /// 書かなければテーマの色）
    pub key_guide_color: Option<Color>,
    /// 続きのキーを待ったまま間が空いたら、次に打てるキーをキーガイドに出す
    pub key_guide: bool,
    /// ラベルジャンプ（`gs`）を使う。切ると `gs` は打ちかけを捨てるだけで、キーガイドにも出ない
    pub label_jump: bool,
    /// Markdown のリストの項目の行で、`o` `O` が開く行に項目の印を入れる（切ると Neovim と同じく字下げだけ。
    /// Insert モードの Enter はいつも続ける）
    pub open_list_items: bool,
    /// `<Leader>` にするキー（既定は Space。`None` なら使わない）。そのあとのキーは [`KeysConfig::leader`]
    pub leader: Option<VimKey>,
}

impl VimConfig {
    /// ステータスバーのモード表示を描く色。`mode_colors` が OFF なら `None`（色を付けない）。
    /// 決め方は [`mode_colors`] の先頭
    #[must_use]
    pub fn mode_badges(
        &self,
        theme: &PerMode<Option<Color>>,
        built_in: &PerMode<Color>,
        text: TextColors,
    ) -> Option<PerMode<Badge>> {
        self.mode_colors
            .then(|| mode_colors::badges(&self.colors, theme, built_in, text))
    }

    /// キーガイドの案内を描く色。地の色は設定 → テーマファイルの色 `theme` → 組み込みの色 `built_in` の順。
    /// モードの色ではないので、`mode_colors` が OFF でも色を付ける
    #[must_use]
    pub fn key_guide_badge(
        &self,
        theme: Option<Color>,
        built_in: Color,
        text: TextColors,
    ) -> Badge {
        Badge::on(self.key_guide_color.or(theme).unwrap_or(built_in), text)
    }
}

impl Default for VimConfig {
    fn default() -> Self {
        Self {
            escape_sequences: vec![EscapeSequence::new('j', 'k'), EscapeSequence::new('k', 'j')],
            escape_timeout_ms: 200,
            clipboard: ClipboardSync::Always,
            mode_colors: true,
            colors: PerMode::default(),
            key_guide_color: None,
            key_guide: true,
            label_jump: true,
            open_list_items: true,
            leader: Some(VimKey::Char(' ')),
        }
    }
}

/// カーソルの点滅のしかた（`cursor.blinking`。VS Code の `editor.cursorBlinking` と同じ名前）。
/// 動きそのもの（経過時間ごとの見え方）は [`crate::layout::cursor`]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CursorBlinking {
    /// 見える・消えるを切り替える
    #[default]
    Blink,
    /// ゆっくり薄くなって消え、また濃くなる
    Smooth,
    /// `smooth` より長く見えていて、すばやく薄くなる
    Phase,
    /// 上下から縮んで消え、また伸びる
    Expand,
    /// 点滅しない
    Solid,
}

impl ConfigEnum for CursorBlinking {
    const CHOICES: &[(&str, Self)] = &[
        ("blink", Self::Blink),
        ("smooth", Self::Smooth),
        ("phase", Self::Phase),
        ("expand", Self::Expand),
        ("solid", Self::Solid),
    ];
}

/// カーソルの色と点滅のしかた
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CursorConfig {
    /// `None` なら文字色
    pub color: Option<Color>,
    pub blinking: CursorBlinking,
}

impl Default for CursorConfig {
    fn default() -> Self {
        Self {
            color: None,
            blinking: CursorBlinking::Expand,
        }
    }
}

/// 不可視文字の表示: 種類ごとの ON / OFF と色。見せるかどうかの設定はなく、開いたタブではいつも見せる
/// （[`Self::SHOWN`]。開いたときのテキストが 1 MiB を超えるタブは見せない。タブごとに `:set list` / `nolist`・
/// メニューで切り替える）
#[derive(Debug, Clone, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "設定ファイルの独立した ON / OFF の項目をそのまま持つ"
)]
pub struct InvisiblesConfig {
    /// 改行
    pub newline: bool,
    pub tab: bool,
    /// 半角スペース
    pub space: bool,
    /// 全角スペース
    pub full_width_space: bool,
    /// 制御文字（タブ・改行以外の C0 制御文字と DEL）
    pub control: bool,
    /// `None` なら文字色を薄くした色
    pub color: Option<Color>,
}

impl InvisiblesConfig {
    /// 開いたタブで不可視文字を見せるか（タブごとに切り替えるまで。大きいテキストは別:
    /// [`crate::app::document::TextSize::shows_invisibles`]）
    pub const SHOWN: bool = true;
}

impl Default for InvisiblesConfig {
    fn default() -> Self {
        Self {
            newline: true,
            tab: true,
            space: true,
            full_width_space: true,
            control: true,
            color: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 環境変数の `ZZ_LOG` に書く名前（大文字・小文字は問わない）
    #[test]
    fn log_level_names() {
        assert_eq!(LogLevel::parse("trace"), Some(LogLevel::Trace));
        assert_eq!(LogLevel::parse("DEBUG"), Some(LogLevel::Debug));
        assert_eq!(LogLevel::parse("loud"), None);
    }

    #[test]
    fn mode_badges_use_config_colors_and_none_when_off() {
        let text = TextColors {
            surface: Color::rgb(0x1c, 0x1c, 0x1c),
            foreground: Color::rgb(0xd2, 0xce, 0xc6),
        };
        let theme = PerMode {
            insert: Some(Color::rgb(0xbb, 0xcc, 0xdd)),
            ..PerMode::default()
        };
        let config = VimConfig {
            colors: PerMode {
                visual_line: Some(Color::rgb(0xaa, 0xbb, 0xcc)),
                ..PerMode::default()
            },
            ..VimConfig::default()
        };
        let badges = config
            .mode_badges(&theme, &mode_colors::BUILT_IN_DARK, text)
            .unwrap();
        assert_eq!(badges.visual_line.background, Color::rgb(0xaa, 0xbb, 0xcc));
        assert_eq!(badges.insert.background, Color::rgb(0xbb, 0xcc, 0xdd));
        assert_eq!(badges.normal.background, mode_colors::BUILT_IN_DARK.normal);
        let plain = VimConfig {
            mode_colors: false,
            ..config
        };
        assert_eq!(
            plain.mode_badges(&theme, &mode_colors::BUILT_IN_DARK, text),
            None
        );
    }

    /// キーガイドの案内の地の色は、設定 → テーマ → 組み込みの順。モードの色を切っても色を付ける
    #[test]
    fn key_guide_badge_uses_config_then_theme_then_built_in() {
        let text = TextColors {
            surface: Color::rgb(0x1c, 0x1c, 0x1c),
            foreground: Color::rgb(0xd2, 0xce, 0xc6),
        };
        let themed = Some(Color::rgb(0xbb, 0xcc, 0xdd));
        let built_in = mode_colors::KEY_GUIDE_DARK;
        let plain = VimConfig::default();
        assert_eq!(
            plain.key_guide_badge(None, built_in, text),
            Badge::on(built_in, text)
        );
        assert_eq!(
            plain.key_guide_badge(themed, built_in, text).background,
            Color::rgb(0xbb, 0xcc, 0xdd)
        );
        let config = VimConfig {
            key_guide_color: Some(Color::rgb(0xaa, 0xbb, 0xcc)),
            mode_colors: false,
            ..VimConfig::default()
        };
        let badge = config.key_guide_badge(themed, built_in, text);
        assert_eq!(badge.background, Color::rgb(0xaa, 0xbb, 0xcc));
        assert_eq!(
            badge.text,
            mode_colors::readable_text(badge.background, text)
        );
    }
}
