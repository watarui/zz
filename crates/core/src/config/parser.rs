//! TOML 文字列から [`AppConfig`] を作る
//!
//! 各キーは「TOML の値を検証済みの型にする関数」（`&Value -> Result<T, Problem>`）で読む。
//! 読めたら設定に入れ、読めなければデフォルトのまま [`ConfigWarning`] を積む。
//! この「読み方」を値として渡すので、キーごとの処理は 1 行で書ける。

use std::collections::BTreeMap;
use std::ops::RangeInclusive;

use toml::{Table, Value};

use crate::command::CommandId;
use crate::i18n::Message;
use crate::key::VimKey;

use super::{
    AppConfig, Color, ConfigEnum, CursorConfig, EditorConfig, EscapeSequence, FontFamilies,
    FontWeight, InvisiblesConfig, NonBlank, Palette, SettingChoices, ShortcutKey, TabWidth,
    ThemeConfig, VimConfig, mode_colors,
};

/// 設定ファイルを読み込めなかった理由。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfigError {
    /// TOML として解釈できない。`line` `column` は 1 始まり。
    Syntax {
        message: String,
        line: usize,
        column: usize,
    },
}

impl ConfigError {
    /// 利用者に見せる文（Shell が今の言語にする。TOML の誤りの文は値に入る）
    #[must_use]
    pub fn message(&self) -> Message {
        match self {
            Self::Syntax {
                message,
                line,
                column,
            } => crate::message!(
                "config.toml: {} (line {}, column {})",
                message,
                line,
                column
            ),
        }
    }
}

/// 英語の文（[`Self::message`]）
impl std::fmt::Display for ConfigError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.message().fmt(f)
    }
}

impl std::error::Error for ConfigError {}

/// 一部のキーの値が不正だったときの警告。そのキーはデフォルト値のまま扱う。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigWarning {
    pub key: String,
    /// 利用者に見せる文（Shell が今の言語にする）
    pub message: Message,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ParseOutcome {
    pub config: AppConfig,
    pub warnings: Vec<ConfigWarning>,
    /// アプリの中でも選べる 3 つの設定（言語・キー・テーマ）のうち、このファイルに読める値で書いてあるもの
    /// （状態ファイルに保存した値より勝つ）
    pub written: SettingChoices,
}

/// TOML 文字列から [`AppConfig`] を作る。
///
/// - 欠けたキーはデフォルト値で補う。
/// - 型や値が不正なキーはデフォルト値のまま、`warnings` に積む。
///
/// # Errors
///
/// TOML として壊れている場合だけ [`ConfigError::Syntax`] を返す。
pub fn parse(text: &str) -> Result<ParseOutcome, ConfigError> {
    let root = table(text)?;

    let mut reader = Reader::default();
    let mut config = AppConfig::default();
    reader.field(&root, "keymap", &mut config.keymap, choice);
    reader.section(&root, "window", &mut config.window, |r, t, window| {
        r.field(t, "window.command_bar", &mut window.command_bar, boolean);
        r.field(t, "window.tab_style", &mut window.tab_style, choice);
        r.field(
            t,
            "window.status_bar_permissions",
            &mut window.status_bar_permissions,
            boolean,
        );
        r.field(
            t,
            "window.os_notifications",
            &mut window.os_notifications,
            boolean,
        );
        r.field(t, "window.guide_bar", &mut window.guide_bar, boolean);
        r.field(
            t,
            "window.text_rendering",
            &mut window.text_rendering,
            choice,
        );
    });
    reader.section(&root, "palette", &mut config.palette, |r, t, palette| {
        r.field(
            t,
            "palette.double_shift",
            &mut palette.double_shift,
            boolean,
        );
    });
    reader.section(&root, "editor", &mut config.editor, read_editor);
    reader.section(&root, "theme", &mut config.theme, read_theme);
    reader.section(&root, "vim", &mut config.vim, read_vim);
    reader.section(&root, "cursor", &mut config.cursor, read_cursor);
    reader.section(&root, "invisibles", &mut config.invisibles, read_invisibles);
    reader.section(&root, "csv", &mut config.csv, |r, t, csv| {
        r.field(t, "csv.table", &mut csv.table, boolean);
        r.field(t, "csv.soft_wrap", &mut csv.soft_wrap, boolean);
    });
    reader.section(&root, "files", &mut config.files, |r, t, files| {
        r.field(
            t,
            "files.recent_limit",
            &mut files.recent_limit,
            int_in(1..=1000),
        );
        r.field(
            t,
            "files.read_only_tracked",
            &mut files.read_only_tracked,
            boolean,
        );
        r.field(t, "files.final_newline", &mut files.final_newline, choice);
    });
    reader.section(&root, "ui", &mut config.ui, |r, t, ui| {
        r.field(t, "ui.language", &mut ui.language, choice);
    });
    reader.section(&root, "log", &mut config.log, |r, t, log| {
        r.field(t, "log.level", &mut log.level, choice);
    });
    reader.section(&root, "usage", &mut config.usage, |r, t, usage| {
        r.field(t, "usage.enabled", &mut usage.enabled, boolean);
    });
    reader.section(&root, "keys", &mut config.keys, |r, t, keys| {
        r.section(t, "keys.shortcuts", &mut keys.shortcuts, read_shortcuts);
        r.section(t, "keys.leader", &mut keys.leader, read_leader);
    });

    Ok(ParseOutcome {
        config,
        warnings: reader.warnings,
        written: SettingChoices::read(&root),
    })
}

fn read_editor(r: &mut Reader, t: &Table, editor: &mut EditorConfig) {
    r.field(
        t,
        "editor.font_family",
        &mut editor.font_family,
        some(font_families),
    );
    r.field(t, "editor.font_size", &mut editor.font_size, |v| {
        number(v)
            .filter(|&n| n > 0.0 && n <= 200.0)
            .ok_or(Problem::Invalid)
    });
    r.field(
        t,
        "editor.font_weight",
        &mut editor.font_weight,
        font_weight,
    );
    r.field(
        t,
        "editor.line_height",
        &mut editor.line_height,
        float_in(0.5..=5.0),
    );
    r.field(t, "editor.tab_width", &mut editor.tab_width, tab_width);
    r.field(t, "editor.soft_wrap", &mut editor.soft_wrap, boolean);
    r.field(t, "editor.line_numbers", &mut editor.line_numbers, boolean);
    r.field(t, "editor.change_marks", &mut editor.change_marks, boolean);
    r.field(
        t,
        "editor.highlight_current_line",
        &mut editor.highlight_current_line,
        boolean,
    );
}

fn read_theme(r: &mut Reader, t: &Table, theme: &mut ThemeConfig) {
    r.field(t, "theme.appearance", &mut theme.appearance, choice);
    r.field(t, "theme.preset", &mut theme.preset, non_blank);
    r.field(t, "theme.background", &mut theme.background, some(color));
    r.field(t, "theme.foreground", &mut theme.foreground, some(color));
    r.field(
        t,
        "theme.current_line",
        &mut theme.current_line,
        some(color),
    );
    r.field(t, "theme.selection", &mut theme.selection, some(color));
    r.field(t, "theme.csv_palette", &mut theme.csv_palette, |v| {
        let colors = array_of(v, color)?;
        Palette::new(colors).map(Some).ok_or(Problem::Invalid)
    });
}

fn read_vim(r: &mut Reader, t: &Table, vim: &mut VimConfig) {
    r.field(t, "vim.escape_sequences", &mut vim.escape_sequences, |v| {
        array_of(v, |item| {
            item.as_str()
                .and_then(EscapeSequence::parse)
                .ok_or(Problem::Invalid)
        })
    });
    r.field(
        t,
        "vim.escape_timeout_ms",
        &mut vim.escape_timeout_ms,
        int_in(1..=5000),
    );
    r.field(t, "vim.clipboard", &mut vim.clipboard, choice);
    r.field(t, "vim.mode_colors", &mut vim.mode_colors, boolean);
    for mode in mode_colors::MODES {
        let key = format!("vim.{}_color", mode_colors::key(mode));
        r.field(t, &key, vim.colors.get_mut(mode), some(color));
    }
    r.field(
        t,
        "vim.key_guide_color",
        &mut vim.key_guide_color,
        some(color),
    );
    r.field(t, "vim.key_guide", &mut vim.key_guide, boolean);
    r.field(t, "vim.label_jump", &mut vim.label_jump, boolean);
    r.field(t, "vim.open_list_items", &mut vim.open_list_items, boolean);
    r.field(t, "vim.leader", &mut vim.leader, |v| match v.as_str() {
        Some("none") => Ok(None),
        Some(text) => one_key(text).map(|key| Some(VimKey::Char(key))),
        None => Err(Problem::Invalid),
    });
}

fn read_cursor(r: &mut Reader, t: &Table, cursor: &mut CursorConfig) {
    r.field(t, "cursor.color", &mut cursor.color, some(color));
    r.field(t, "cursor.blinking", &mut cursor.blinking, choice);
}

fn read_invisibles(r: &mut Reader, t: &Table, invisibles: &mut InvisiblesConfig) {
    r.field(t, "invisibles.newline", &mut invisibles.newline, boolean);
    r.field(t, "invisibles.tab", &mut invisibles.tab, boolean);
    r.field(t, "invisibles.space", &mut invisibles.space, boolean);
    r.field(
        t,
        "invisibles.full_width_space",
        &mut invisibles.full_width_space,
        boolean,
    );
    r.field(t, "invisibles.control", &mut invisibles.control, boolean);
    r.field(t, "invisibles.color", &mut invisibles.color, some(color));
}

/// `[keys.shortcuts]`: コマンドの ID（TOML の表のキー）ごとに、キー 1 つかキーの配列を読む。
/// 知らない ID・読めないキーは、そのコマンドを既定のキーのままにして知らせる
fn read_shortcuts(
    r: &mut Reader,
    t: &Table,
    shortcuts: &mut BTreeMap<CommandId, Vec<ShortcutKey>>,
) {
    for (id, value) in t {
        let key = format!("keys.shortcuts.\"{id}\"");
        let read = CommandId::parse(id)
            .ok_or_else(|| Problem::NotACommand(id.clone()))
            .and_then(|command| Ok((command, strokes(value)?)));
        match read {
            Ok((command, strokes)) => {
                shortcuts.insert(command, strokes);
            }
            Err(problem) => r.warn(&key, message(&key, &problem)),
        }
    }
}

/// `[keys.leader]`: `<Leader>` のあとの 1 文字（TOML の表のキー）ごとに、コマンドの ID か `"none"`（既定を外す）を読む。
/// 読めないものは、その文字を既定のままにして知らせる
fn read_leader(r: &mut Reader, t: &Table, leader: &mut BTreeMap<char, Option<CommandId>>) {
    for (typed, value) in t {
        let key = format!("keys.leader.\"{typed}\"");
        let read = one_key(typed).and_then(|typed| match value.as_str() {
            Some("none") => Ok((typed, None)),
            Some(id) => CommandId::parse(id)
                .map(|command| (typed, Some(command)))
                .ok_or_else(|| Problem::NotACommand(id.to_string())),
            None => Err(Problem::Invalid),
        });
        match read {
            Ok((typed, command)) => {
                leader.insert(typed, command);
            }
            Err(problem) => r.warn(&key, message(&key, &problem)),
        }
    }
}

/// 値が読めなかった理由（警告の文面になる）
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Problem {
    Invalid,
    ExpectedBool,
    ExpectedStringArray,
    /// 選べる名前の一覧
    ExpectedOneOf(Vec<&'static str>),
    /// 知らないコマンドの ID
    NotACommand(String),
    /// キーとして読めない文字列
    NotAKey(String),
    /// 印字できる ASCII の 1 文字（空白も）でない
    NotOneKey(String),
}

// --- 値の読み方（`&Value -> Result<T, Problem>`） ---

fn boolean(value: &Value) -> Result<bool, Problem> {
    value.as_bool().ok_or(Problem::ExpectedBool)
}

pub(super) fn non_blank(value: &Value) -> Result<NonBlank, Problem> {
    value
        .as_str()
        .and_then(NonBlank::parse)
        .ok_or(Problem::Invalid)
}

fn font_families(value: &Value) -> Result<FontFamilies, Problem> {
    value
        .as_str()
        .and_then(FontFamilies::parse)
        .ok_or(Problem::Invalid)
}

/// 整数だけ（`500.0` のような小数の表記は読まない）
fn font_weight(value: &Value) -> Result<FontWeight, Problem> {
    value
        .as_integer()
        .and_then(FontWeight::new)
        .ok_or(Problem::Invalid)
}

fn color(value: &Value) -> Result<Color, Problem> {
    value
        .as_str()
        .and_then(Color::parse)
        .ok_or(Problem::Invalid)
}

fn tab_width(value: &Value) -> Result<TabWidth, Problem> {
    value
        .as_integer()
        .and_then(|v| usize::try_from(v).ok())
        .and_then(TabWidth::new)
        .ok_or(Problem::Invalid)
}

pub(super) fn choice<E: ConfigEnum>(value: &Value) -> Result<E, Problem> {
    value
        .as_str()
        .and_then(|s| E::CHOICES.iter().find(|(name, _)| *name == s))
        .map(|(_, parsed)| *parsed)
        .ok_or_else(|| Problem::ExpectedOneOf(E::CHOICES.iter().map(|(name, _)| *name).collect()))
}

/// 整数表記（`font_size = 13`）も小数として受け付ける
fn number(value: &Value) -> Option<f64> {
    #[expect(
        clippy::cast_precision_loss,
        reason = "設定で使う大きさの整数は f64 で正確に表せる"
    )]
    value
        .as_float()
        .or_else(|| value.as_integer().map(|v| v as f64))
}

fn float_in(range: RangeInclusive<f64>) -> impl Fn(&Value) -> Result<f64, Problem> {
    move |value| {
        number(value)
            .filter(|n| range.contains(n))
            .ok_or(Problem::Invalid)
    }
}

fn int_in(range: RangeInclusive<u32>) -> impl Fn(&Value) -> Result<u32, Problem> {
    move |value| {
        value
            .as_integer()
            .and_then(|v| u32::try_from(v).ok())
            .filter(|n| range.contains(n))
            .ok_or(Problem::Invalid)
    }
}

/// 配列の要素をすべて読む。1 つでも読めなければ全体を不正とする
fn array_of<T>(
    value: &Value,
    item: impl Fn(&Value) -> Result<T, Problem>,
) -> Result<Vec<T>, Problem> {
    let array = value.as_array().ok_or(Problem::ExpectedStringArray)?;
    array
        .iter()
        .map(|v| item(v).map_err(|_| Problem::Invalid))
        .collect()
}

/// `<Leader>` とそのあとのキー: 印字できる ASCII の 1 文字（空白も。キーガイドと台帳に書けるもの）
fn one_key(text: &str) -> Result<char, Problem> {
    let mut chars = text.chars();
    match (chars.next(), chars.next()) {
        (Some(key), None) if key == ' ' || key.is_ascii_graphic() => Ok(key),
        _ => Err(Problem::NotOneKey(text.to_string())),
    }
}

/// キー 1 つか、キーの配列（空なら割り当てない）
fn strokes(value: &Value) -> Result<Vec<ShortcutKey>, Problem> {
    let stroke = |item: &Value| {
        let text = item.as_str().ok_or(Problem::Invalid)?;
        ShortcutKey::parse(text).ok_or_else(|| Problem::NotAKey(text.to_string()))
    };
    match value {
        Value::Array(items) => items.iter().map(stroke).collect(),
        _ => stroke(value).map(|stroke| vec![stroke]),
    }
}

/// 省略できる項目用に、読めた値を `Some` に包む
fn some<T>(
    read: impl Fn(&Value) -> Result<T, Problem>,
) -> impl Fn(&Value) -> Result<Option<T>, Problem> {
    move |value| read(value).map(Some)
}

/// バイトオフセットを 1 始まりの行と列（文字数）にする
/// 設定ファイルの文字列を TOML の表として読む（値はまだ確かめない）
///
/// # Errors
///
/// TOML として壊れている場合は [`ConfigError::Syntax`]（壊れている所の行と桁つき）
pub(super) fn table(text: &str) -> Result<Table, ConfigError> {
    text.parse().map_err(|error: toml::de::Error| {
        let (line, column) = error
            .span()
            .map_or((0, 0), |span| line_and_column(text, span.start));
        ConfigError::Syntax {
            message: error.message().to_string(),
            line,
            column,
        }
    })
}

fn line_and_column(text: &str, offset: usize) -> (usize, usize) {
    let before = text.get(..offset).unwrap_or(text);
    let line = before.matches('\n').count() + 1;
    let column = before.rsplit('\n').next().unwrap_or("").chars().count() + 1;
    (line, column)
}

#[derive(Default)]
struct Reader {
    warnings: Vec<ConfigWarning>,
}

impl Reader {
    fn warn(&mut self, key: &str, message: Message) {
        self.warnings.push(ConfigWarning {
            key: key.to_string(),
            message,
        });
    }

    /// `[name]`（`keys.shortcuts` のような入れ子なら完全な名前）があればテーブルとして `read` に渡す。
    /// テーブルでなければ警告
    fn section<T>(
        &mut self,
        root: &Table,
        name: &str,
        target: &mut T,
        read: impl FnOnce(&mut Self, &Table, &mut T),
    ) {
        let leaf = name.rsplit('.').next().unwrap_or(name);
        match root.get(leaf).map(Value::as_table) {
            None => {}
            Some(Some(table)) => read(self, table, target),
            Some(None) => self.warn(name, crate::message!("[{}] must be a table", name)),
        }
    }

    /// `key`（`editor.font_size` のような完全な名前）を `read` で読み、読めたら `target` に入れる
    fn field<T>(
        &mut self,
        table: &Table,
        key: &str,
        target: &mut T,
        read: impl Fn(&Value) -> Result<T, Problem>,
    ) {
        let leaf = key.rsplit('.').next().unwrap_or(key);
        let Some(value) = table.get(leaf) else {
            return;
        };
        match read(value) {
            Ok(parsed) => *target = parsed,
            Err(problem) => self.warn(key, message(key, &problem)),
        }
    }
}

fn message(key: &str, problem: &Problem) -> Message {
    match problem {
        Problem::Invalid => crate::message!("Invalid value for {}", key),
        Problem::ExpectedBool => crate::message!("{} must be true or false", key),
        Problem::ExpectedStringArray => crate::message!("{} must be an array of strings", key),
        Problem::ExpectedOneOf(names) => {
            let choices = names
                .iter()
                .map(|name| format!("\"{name}\""))
                .collect::<Vec<_>>()
                .join(" | ");
            crate::message!("{} must be one of {}", key, choices)
        }
        Problem::NotACommand(id) => crate::message!("\"{}\" is not a command", id),
        Problem::NotAKey(text) => crate::message!(
            "\"{}\" is not a key: write modifiers and a key name joined with -, such as ctrl-s",
            text
        ),
        Problem::NotOneKey(text) => crate::message!(
            "\"{}\" is not one key: write one letter, digit, symbol or space",
            text
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Appearance, CursorBlinking, KeyStyle};
    use super::*;
    use crate::config::mode_colors::{MODES, PerMode};
    use crate::config::{ClipboardSync, KeysConfig};

    fn keys(outcome: &ParseOutcome) -> Vec<&str> {
        outcome.warnings.iter().map(|w| w.key.as_str()).collect()
    }

    fn color(hex: &str) -> Color {
        Color::parse(hex).unwrap()
    }

    fn name(text: &str) -> NonBlank {
        NonBlank::parse(text).unwrap()
    }

    #[test]
    fn empty_input_gives_default() {
        let outcome = parse("").unwrap();
        assert_eq!(outcome.config, AppConfig::default());
        assert_eq!(outcome.warnings, []);
    }

    /// 文字の大きさは 0 より大きく 200 まで
    #[test]
    fn font_size_bounds() {
        let size = |value: &str| {
            let outcome = parse(&format!("[editor]\nfont_size = {value}\n")).unwrap();
            (outcome.config.editor.font_size, keys(&outcome).len())
        };
        let default = AppConfig::default().editor.font_size;
        assert_eq!(size("0"), (default, 1));
        assert_eq!(size("200"), (200.0, 0));
        assert_eq!(size("200.5"), (default, 1));
    }

    /// 文字の太さは 100 から 900 の整数。書かなければ 400、読めなければ知らせて 400 のまま
    #[test]
    fn font_weight_bounds() {
        let weight = |value: &str| {
            let outcome = parse(&format!("[editor]\nfont_weight = {value}\n")).unwrap();
            let warned: Vec<String> = keys(&outcome).into_iter().map(String::from).collect();
            (outcome.config.editor.font_weight.get(), warned)
        };
        assert_eq!(AppConfig::default().editor.font_weight, FontWeight::NORMAL);
        assert_eq!(weight("100"), (100, vec![]));
        assert_eq!(weight("450"), (450, vec![]));
        assert_eq!(weight("900"), (900, vec![]));
        for written in ["99", "901", "0", "-400", "500.0", "\"500\"", "\"bold\""] {
            assert_eq!(
                weight(written),
                (400, vec!["editor.font_weight".to_string()]),
                "{written}"
            );
        }
        let outcome = parse("[editor]\nfont_weight = 1000\n").unwrap();
        assert_eq!(
            outcome.warnings[0].message.to_string(),
            "Invalid value for editor.font_weight"
        );
    }

    #[test]
    fn syntax_error_tells_where() {
        let error = parse("[editor\n").unwrap_err();
        let shown = error.to_string();
        assert!(shown.starts_with("config.toml: "), "{shown}");
        assert!(shown.ends_with("(line 1, column 8)"), "{shown}");
    }

    #[test]
    fn parses_all_fields() {
        let outcome = parse(
            r##"
keymap = "plain"

[editor]
font_family = "'PlemolJP Console NF', Menlo, monospace"
font_size = 15.5
line_height = 1.2
tab_width = 2
soft_wrap = false

[theme]
appearance = "dark"
preset = "solarized"
background = "#1e1e1e"
foreground = "#d4d4d4"
csv_palette = ["#e06c75", "#98c379"]
selection = "#264f78"

[vim]
escape_sequences = ["jj"]
escape_timeout_ms = 300
mode_colors = false
"##,
        )
        .unwrap();
        assert_eq!(outcome.warnings, []);
        let config = outcome.config;
        assert_eq!(config.keymap, KeyStyle::Plain);
        assert_eq!(
            config.editor,
            EditorConfig {
                font_family: FontFamilies::parse("'PlemolJP Console NF', Menlo, monospace"),
                font_size: 15.5,
                line_height: 1.2,
                tab_width: TabWidth::new(2).unwrap(),
                soft_wrap: false,
                ..EditorConfig::default()
            }
        );
        assert_eq!(
            config.theme,
            ThemeConfig {
                appearance: Appearance::Dark,
                preset: name("solarized"),
                background: Some(color("#1e1e1e")),
                foreground: Some(color("#d4d4d4")),
                csv_palette: Palette::new(vec![color("#e06c75"), color("#98c379")]),
                current_line: None,
                selection: Some(color("#264f78")),
            }
        );
        assert_eq!(
            config.vim,
            VimConfig {
                escape_sequences: vec![EscapeSequence::new('j', 'j')],
                escape_timeout_ms: 300,
                mode_colors: false,
                ..VimConfig::default()
            }
        );
    }

    #[test]
    fn cursor_settings() {
        let outcome = parse(
            r##"
[cursor]
color = "#ff8800"
blinking = "smooth"
"##,
        )
        .unwrap();
        assert_eq!(outcome.warnings, []);
        assert_eq!(
            outcome.config.cursor,
            CursorConfig {
                color: Some(color("#ff8800")),
                blinking: CursorBlinking::Smooth,
            }
        );
        let invalid = parse("[cursor]\ncolor = \"orange\"\nblinking = \"beam\"").unwrap();
        assert_eq!(invalid.config.cursor, CursorConfig::default());
        assert_eq!(keys(&invalid), ["cursor.color", "cursor.blinking"]);
        assert_eq!(
            invalid.warnings[1].message.to_string(),
            "cursor.blinking must be one of \"blink\" | \"smooth\" | \"phase\" | \"expand\" | \"solid\""
        );
    }

    #[test]
    fn line_number_and_invisibles_settings() {
        assert!(AppConfig::default().editor.line_numbers);
        assert!(AppConfig::default().editor.change_marks);
        let outcome = parse(
            r##"
[editor]
line_numbers = false
change_marks = false

[invisibles]
newline = false
tab = true
space = false
full_width_space = false
control = false
color = "#808080"
"##,
        )
        .unwrap();
        assert_eq!(outcome.warnings, []);
        assert!(!outcome.config.editor.line_numbers);
        assert!(!outcome.config.editor.change_marks);
        assert_eq!(
            outcome.config.invisibles,
            InvisiblesConfig {
                newline: false,
                tab: true,
                space: false,
                full_width_space: false,
                control: false,
                color: Some(color("#808080")),
            }
        );
        let invalid = parse("[invisibles]\nnewline = \"yes\"\ncolor = \"gray\"").unwrap();
        assert_eq!(invalid.config.invisibles, InvisiblesConfig::default());
        assert_eq!(keys(&invalid), ["invisibles.newline", "invisibles.color"]);
    }

    /// キーの流儀は一番上の `keymap`。書かなければ Vim、知らない値も Vim（知らせる）
    #[test]
    fn keymap_is_vim_unless_plain() {
        assert_eq!(parse("").unwrap().config.keymap, KeyStyle::Vim);
        let outcome = parse("keymap = \"plain\"\n").unwrap();
        assert_eq!(outcome.warnings, []);
        assert_eq!(outcome.config.keymap, KeyStyle::Plain);
        let outcome = parse("keymap = \"vim\"\n").unwrap();
        assert_eq!(outcome.config.keymap, KeyStyle::Vim);
        let outcome = parse("keymap = \"emacs\"\n").unwrap();
        assert_eq!(outcome.config.keymap, KeyStyle::Vim);
        assert_eq!(keys(&outcome), ["keymap"]);
        assert_eq!(
            outcome.warnings[0].message.to_string(),
            "keymap must be one of \"vim\" | \"plain\""
        );
        // `[vim]` の中に書いても効かない（読むのは一番上だけ）
        let outcome = parse("[vim]\nkeymap = \"plain\"\n").unwrap();
        assert_eq!(outcome.config.keymap, KeyStyle::Vim);
    }

    /// `[palette] double_shift`: 既定は ON で、`false` で止める。真偽でなければ知らせて既定のまま。
    /// 知らないキーは、ほかの表と同じく黙って読まない
    #[test]
    fn double_shift_can_be_turned_off() {
        assert!(parse("").unwrap().config.palette.double_shift);
        let outcome = parse("[palette]\ndouble_shift = false\n").unwrap();
        assert_eq!(outcome.warnings, []);
        assert!(!outcome.config.palette.double_shift);
        let outcome = parse("[palette]\ndouble_shift = \"no\"\n").unwrap();
        assert!(outcome.config.palette.double_shift, "不正なら既定（ON）");
        assert_eq!(keys(&outcome), ["palette.double_shift"]);
        assert_eq!(
            outcome.warnings[0].message.to_string(),
            "palette.double_shift must be true or false"
        );
        let outcome = parse("[palette]\nshift_twice = false\n").unwrap();
        assert_eq!(outcome.warnings, []);
        assert!(outcome.config.palette.double_shift);
        let outcome = parse("palette = false\n").unwrap();
        assert_eq!(keys(&outcome), ["palette"]);
        assert!(outcome.config.palette.double_shift);
    }

    /// `[usage] enabled`: 既定は ON（数える）で、`false` で止める。真偽でなければ知らせて既定のまま。
    /// 知らないキーは、ほかの表と同じく黙って読まない
    #[test]
    fn usage_counting_can_be_turned_off() {
        assert!(parse("").unwrap().config.usage.enabled);
        let outcome = parse("[usage]\nenabled = false\n").unwrap();
        assert_eq!(outcome.warnings, []);
        assert!(!outcome.config.usage.enabled);
        let outcome = parse("[usage]\nenabled = 0\n").unwrap();
        assert!(outcome.config.usage.enabled, "不正なら既定（ON）");
        assert_eq!(keys(&outcome), ["usage.enabled"]);
        assert_eq!(
            outcome.warnings[0].message.to_string(),
            "usage.enabled must be true or false"
        );
        let outcome = parse("[usage]\ncount = false\n").unwrap();
        assert_eq!(outcome.warnings, []);
        assert!(outcome.config.usage.enabled);
        let outcome = parse("usage = false\n").unwrap();
        assert_eq!(keys(&outcome), ["usage"]);
        assert!(outcome.config.usage.enabled);
    }

    #[test]
    fn key_guide_can_be_turned_off() {
        assert!(parse("").unwrap().config.vim.key_guide);
        let outcome = parse("[vim]\nkey_guide = false\n").unwrap();
        assert_eq!(outcome.warnings, []);
        assert!(!outcome.config.vim.key_guide);
    }

    #[test]
    fn label_jump_can_be_turned_off() {
        assert!(parse("").unwrap().config.vim.label_jump);
        let outcome = parse("[vim]\nlabel_jump = false\n").unwrap();
        assert_eq!(outcome.warnings, []);
        assert!(!outcome.config.vim.label_jump);
        let outcome = parse("[vim]\nlabel_jump = \"no\"\n").unwrap();
        assert_eq!(keys(&outcome), ["vim.label_jump"]);
        assert!(outcome.config.vim.label_jump);
    }

    #[test]
    fn list_items_on_open_can_be_turned_off() {
        assert!(parse("").unwrap().config.vim.open_list_items);
        let outcome = parse("[vim]\nopen_list_items = false\n").unwrap();
        assert_eq!(outcome.warnings, []);
        assert!(!outcome.config.vim.open_list_items);
        let outcome = parse("[vim]\nopen_list_items = 1\n").unwrap();
        assert_eq!(keys(&outcome), ["vim.open_list_items"]);
        assert!(outcome.config.vim.open_list_items);
    }

    /// `[keys.shortcuts]`: コマンドの ID ごとに、キー 1 つか配列。空の配列は既定のキーを外す
    #[test]
    fn reads_shortcuts() {
        assert_eq!(parse("").unwrap().config.keys.shortcuts, BTreeMap::new());
        let outcome = parse(
            r#"
[keys.shortcuts]
"file.save" = "ctrl-s"
"edit.select_all" = ["ctrl-a", "super-a"]
"edit.select_next_occurrence" = []
"#,
        )
        .unwrap();
        assert_eq!(outcome.warnings, []);
        let strokes = |texts: &[&str]| -> Vec<ShortcutKey> {
            texts
                .iter()
                .map(|text| ShortcutKey::parse(text).unwrap())
                .collect()
        };
        assert_eq!(
            outcome.config.keys.shortcuts,
            BTreeMap::from([
                (CommandId::Save, strokes(&["ctrl-s"])),
                (CommandId::SelectAll, strokes(&["ctrl-a", "super-a"])),
                (CommandId::SelectNextOccurrence, strokes(&[])),
            ])
        );
    }

    /// 知らない ID・読めないキー・文字列でない値は、そのコマンドを既定のままにして知らせる（ほかの行は効く）
    #[test]
    fn unknown_commands_and_unreadable_keys_are_reported() {
        let outcome = parse(
            r#"
[keys.shortcuts]
"file.save" = "ctrl-s"
"file.sav" = "ctrl-s"
"edit.select_all" = ["ctrl-a", "control-a"]
"tab.close" = 1
"#,
        )
        .unwrap();
        assert_eq!(
            outcome.config.keys.shortcuts.keys().collect::<Vec<_>>(),
            [&CommandId::Save]
        );
        assert_eq!(
            keys(&outcome),
            [
                "keys.shortcuts.\"edit.select_all\"",
                "keys.shortcuts.\"file.sav\"",
                "keys.shortcuts.\"tab.close\"",
            ]
        );
        let messages: Vec<String> = outcome
            .warnings
            .iter()
            .map(|warning| warning.message.to_string())
            .collect();
        assert_eq!(
            messages,
            [
                "\"control-a\" is not a key: write modifiers and a key name joined with -, such as ctrl-s",
                "\"file.sav\" is not a command",
                "Invalid value for keys.shortcuts.\"tab.close\"",
            ]
        );
        // ID を引用符で囲まないと TOML の入れ子の表になり、知らない ID として知らせる
        let outcome = parse("[keys.shortcuts]\nfile.save = \"ctrl-s\"\n").unwrap();
        assert_eq!(keys(&outcome), ["keys.shortcuts.\"file\""]);
        let outcome = parse("[keys]\nshortcuts = 1\n").unwrap();
        assert_eq!(keys(&outcome), ["keys.shortcuts"]);
        assert_eq!(
            outcome.warnings[0].message.to_string(),
            "[keys.shortcuts] must be a table"
        );
    }

    /// `[keys.leader]`: 既定に重ねる。`"none"` で既定を外す。1 文字でないキー・知らない ID は知らせて既定のまま
    #[test]
    fn reads_leader_keys() {
        let outcome = parse(
            r#"
[keys.leader]
d = "none"
w = "file.save"
" " = "palette.commands"
f = "file_finder.togle"
ab = "file.save"
"#,
        )
        .unwrap();
        let mut expected = KeysConfig::default().leader;
        expected.insert('d', None);
        expected.insert('w', Some(CommandId::Save));
        expected.insert(' ', Some(CommandId::ToggleCommandPalette));
        assert_eq!(outcome.config.keys.leader, expected);
        assert_eq!(keys(&outcome), ["keys.leader.\"ab\"", "keys.leader.\"f\""]);
        assert_eq!(
            outcome.warnings[0].message.to_string(),
            "\"ab\" is not one key: write one letter, digit, symbol or space"
        );
        assert_eq!(
            outcome.warnings[1].message.to_string(),
            "\"file_finder.togle\" is not a command"
        );
    }

    /// `vim.leader`: 既定は Space。`"none"` で使わない。1 文字でないもの・文字列でないものは知らせて既定のまま
    #[test]
    fn reads_the_leader() {
        let leader = |text: &str| parse(&format!("[vim]\nleader = {text}\n")).unwrap();
        assert_eq!(VimConfig::default().leader, Some(VimKey::Char(' ')));
        assert_eq!(leader("\",\"").config.vim.leader, Some(VimKey::Char(',')));
        assert_eq!(leader("\"none\"").config.vim.leader, None);
        for written in ["\"ab\"", "\"\"", "\"\\t\"", "1"] {
            let outcome = leader(written);
            assert_eq!(
                outcome.config.vim.leader,
                Some(VimKey::Char(' ')),
                "{written}"
            );
            assert_eq!(keys(&outcome), ["vim.leader"], "{written}");
        }
    }

    #[test]
    fn mode_colors() {
        // 書かなければテーマの色（どのモードも `None`）
        assert_eq!(VimConfig::default().colors, PerMode::default());
        let outcome = parse(
            r##"
[vim]
normal_color = "#000000"
insert_color = "#111111"
replace_color = "#222222"
visual_color = "#333333"
visual_line_color = "#444444"
visual_block_color = "#555555"
command_color = "#666666"
"##,
        )
        .unwrap();
        assert_eq!(outcome.warnings, []);
        let vim = outcome.config.vim;
        assert_eq!(
            MODES.map(|mode| vim.colors.get(mode)),
            [
                "#000000", "#111111", "#222222", "#333333", "#444444", "#555555", "#666666"
            ]
            .map(|hex| Some(color(hex)))
        );
        assert!(vim.mode_colors);
        // 書いたモードだけ。VISUAL を書いても V-LINE / V-BLOCK はテーマの色のまま
        let outcome = parse("[vim]\nvisual_color = \"#222222\"").unwrap();
        assert_eq!(
            outcome.config.vim.colors,
            PerMode {
                visual: Some(color("#222222")),
                ..PerMode::default()
            }
        );
        let invalid = parse("[vim]\ninsert_color = \"green\"\nvisual_block_color = 1").unwrap();
        assert_eq!(invalid.config.vim.colors, PerMode::default());
        assert_eq!(
            keys(&invalid),
            ["vim.insert_color", "vim.visual_block_color"]
        );
    }

    #[test]
    fn key_guide_color() {
        // 書かなければテーマの色
        assert_eq!(VimConfig::default().key_guide_color, None);
        let outcome = parse("[vim]\nkey_guide_color = \"#123456\"").unwrap();
        assert_eq!(outcome.warnings, []);
        assert_eq!(outcome.config.vim.key_guide_color, Some(color("#123456")));
        // モードの色ではないので、ほかのモードの色は変わらない
        assert_eq!(outcome.config.vim.colors, PerMode::default());
        let invalid = parse("[vim]\nkey_guide_color = \"gray\"").unwrap();
        assert_eq!(invalid.config.vim.key_guide_color, None);
        assert_eq!(keys(&invalid), ["vim.key_guide_color"]);
    }

    #[test]
    fn current_line_background() {
        assert!(AppConfig::default().editor.highlight_current_line);
        assert_eq!(AppConfig::default().theme.current_line, None);
        let outcome = parse(
            "[editor]\nhighlight_current_line = false\n\n[theme]\ncurrent_line = \"#2c313a\"",
        )
        .unwrap();
        assert_eq!(outcome.warnings, []);
        assert!(!outcome.config.editor.highlight_current_line);
        assert_eq!(outcome.config.theme.current_line, Some(color("#2c313a")));
        let invalid = parse("[theme]\ncurrent_line = \"gray\"").unwrap();
        assert_eq!(invalid.config.theme.current_line, None);
        assert_eq!(keys(&invalid), ["theme.current_line"]);
    }

    #[test]
    fn partial_config_defaults_the_rest() {
        let outcome = parse("[editor]\nfont_size = 18").unwrap();
        let mut expected = AppConfig::default();
        expected.editor.font_size = 18.0;
        assert_eq!(outcome.config, expected);
        assert_eq!(outcome.warnings, []);
    }

    #[test]
    fn empty_array_disables_escape_sequence() {
        let outcome = parse("[vim]\nescape_sequences = []").unwrap();
        assert_eq!(outcome.config.vim.escape_sequences, []);
    }

    #[test]
    fn clipboard_integration() {
        assert_eq!(
            parse("").unwrap().config.vim.clipboard,
            ClipboardSync::Always
        );
        let outcome = parse("[vim]\nclipboard = \"yank\"").unwrap();
        assert_eq!(outcome.config.vim.clipboard, ClipboardSync::Yank);
        let outcome = parse("[vim]\nclipboard = \"sometimes\"").unwrap();
        assert_eq!(outcome.config.vim.clipboard, ClipboardSync::Always);
        assert_eq!(keys(&outcome), ["vim.clipboard"]);
    }

    #[test]
    fn reads_csv_wrapping() {
        let outcome = parse("[csv]\nsoft_wrap = true").unwrap();
        assert!(outcome.config.csv.soft_wrap);
        let outcome = parse("[csv]\nsoft_wrap = 1").unwrap();
        assert!(
            !outcome.config.csv.soft_wrap,
            "不正なら既定（折り返さない）"
        );
        assert_eq!(keys(&outcome), ["csv.soft_wrap"]);
    }

    #[test]
    fn reads_read_only_for_tracked_files() {
        assert!(!parse("").unwrap().config.files.read_only_tracked);
        let outcome = parse("[files]\nread_only_tracked = true").unwrap();
        assert_eq!(outcome.warnings, []);
        assert!(outcome.config.files.read_only_tracked);
        let outcome = parse("[files]\nread_only_tracked = \"yes\"").unwrap();
        assert!(
            !outcome.config.files.read_only_tracked,
            "不正なら既定（読み取り専用にしない）"
        );
        assert_eq!(keys(&outcome), ["files.read_only_tracked"]);
    }

    #[test]
    fn reads_final_newline() {
        use crate::config::FinalNewline;
        let final_newline = |text| parse(text).unwrap().config.files.final_newline;
        assert_eq!(final_newline(""), FinalNewline::Keep);
        assert_eq!(
            final_newline("[files]\nfinal_newline = \"add\""),
            FinalNewline::Add
        );
        assert_eq!(
            final_newline("[files]\nfinal_newline = \"keep\""),
            FinalNewline::Keep
        );
        let outcome = parse("[files]\nfinal_newline = true").unwrap();
        assert_eq!(
            outcome.config.files.final_newline,
            FinalNewline::Keep,
            "不正なら既定（足さない）"
        );
        assert_eq!(keys(&outcome), ["files.final_newline"]);
    }

    #[test]
    fn reads_tab_style() {
        use crate::config::TabStyle;
        assert_eq!(parse("").unwrap().config.window.tab_style, TabStyle::Full);
        let outcome = parse("[window]\ntab_style = \"flexible\"").unwrap();
        assert_eq!(outcome.config.window.tab_style, TabStyle::Flexible);
        let outcome = parse("[window]\ntab_style = \"minimal\"").unwrap();
        assert_eq!(outcome.config.window.tab_style, TabStyle::Minimal);
        let outcome = parse("[window]\ntab_style = \"tiny\"").unwrap();
        assert_eq!(outcome.config.window.tab_style, TabStyle::Full);
        assert_eq!(keys(&outcome), ["window.tab_style"]);
    }

    /// 文字の描き方: 既定は `auto`。知らない名前は知らせて `auto` のまま
    #[test]
    fn reads_text_rendering() {
        use crate::config::TextRendering;
        let rendering = |text: &str| parse(&format!("[window]\ntext_rendering = {text}")).unwrap();
        assert_eq!(
            parse("").unwrap().config.window.text_rendering,
            TextRendering::Auto
        );
        for (written, expected) in [
            ("\"auto\"", TextRendering::Auto),
            ("\"grayscale\"", TextRendering::Grayscale),
            ("\"subpixel\"", TextRendering::Subpixel),
        ] {
            let outcome = rendering(written);
            assert_eq!(outcome.warnings, [], "{written}");
            assert_eq!(outcome.config.window.text_rendering, expected, "{written}");
        }
        for written in ["\"lcd\"", "\"Subpixel\"", "true"] {
            let outcome = rendering(written);
            assert_eq!(
                outcome.config.window.text_rendering,
                TextRendering::Auto,
                "{written}"
            );
            assert_eq!(keys(&outcome), ["window.text_rendering"], "{written}");
        }
        assert_eq!(
            rendering("\"lcd\"").warnings[0].message.to_string(),
            "window.text_rendering must be one of \"auto\" | \"grayscale\" | \"subpixel\""
        );
    }

    /// 案内バー: 既定は出す。`false` で CSV / TSV と JSON に出さない。真偽値でなければ知らせて既定のまま
    #[test]
    fn reads_guide_bar() {
        assert!(parse("").unwrap().config.window.guide_bar);
        let outcome = parse("[window]\nguide_bar = false").unwrap();
        assert_eq!(outcome.warnings, []);
        assert!(!outcome.config.window.guide_bar);
        let outcome = parse("[window]\nguide_bar = \"no\"").unwrap();
        assert!(outcome.config.window.guide_bar);
        assert_eq!(keys(&outcome), ["window.guide_bar"]);
    }

    #[test]
    fn empty_palette_is_invalid() {
        let outcome = parse("[theme]\ncsv_palette = []").unwrap();
        assert_eq!(outcome.config.theme.csv_palette, None);
        assert_eq!(keys(&outcome), ["theme.csv_palette"]);
    }

    #[test]
    fn invalid_value_keeps_default_and_warns() {
        let outcome = parse(
            r#"
[editor]
font_family = " "
font_size = "big"
tab_width = 0

[theme]
background = "red"

[vim]
escape_sequences = ["jkl"]
"#,
        )
        .unwrap();
        assert_eq!(outcome.config, AppConfig::default());
        assert_eq!(
            keys(&outcome),
            [
                "editor.font_family",
                "editor.font_size",
                "editor.tab_width",
                "theme.background",
                "vim.escape_sequences"
            ]
        );
    }

    #[test]
    fn warns_when_section_is_not_table() {
        let outcome = parse("editor = 1").unwrap();
        assert_eq!(outcome.config, AppConfig::default());
        assert_eq!(keys(&outcome), ["editor"]);
    }

    #[test]
    fn malformed_toml_fails() {
        let ConfigError::Syntax { line, .. } = parse("[editor\nfont_size = ").unwrap_err();
        assert_eq!(line, 1);
    }

    #[test]
    fn offset_to_line_and_column() {
        assert_eq!(line_and_column("ab\ncdé\nf", 7), (2, 4));
        assert_eq!(line_and_column("abc", 0), (1, 1));
    }
}
