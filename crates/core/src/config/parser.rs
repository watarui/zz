//! TOML 文字列から [`AppConfig`] を作る
//!
//! 各キーは「TOML の値を検証済みの型にする関数」（`&Value -> Result<T, Problem>`）で読む。
//! 読めたら設定に入れ、読めなければデフォルトのまま [`ConfigWarning`] を積む。
//! この「読み方」を値として渡すので、キーごとの処理は 1 行で書ける。

use std::ops::RangeInclusive;

use toml::{Table, Value};

use super::{
    AppConfig, Color, CommandInput, CommandOutput, ConfigEnum, CursorConfig, EditorConfig,
    EscapeSequence, InvisiblesConfig, NonBlank, Palette, ThemeConfig, UserCommand, VimConfig,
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

impl std::fmt::Display for ConfigError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Syntax {
                message,
                line,
                column,
            } => write!(f, "config.toml: {message} (line {line}, column {column})"),
        }
    }
}

impl std::error::Error for ConfigError {}

/// 一部のキーの値が不正だったときの警告。そのキーはデフォルト値のまま扱う。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigWarning {
    pub key: String,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ParseOutcome {
    pub config: AppConfig,
    pub warnings: Vec<ConfigWarning>,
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
    let root: Table = text.parse().map_err(|error: toml::de::Error| {
        let (line, column) = error
            .span()
            .map_or((0, 0), |span| line_and_column(text, span.start));
        ConfigError::Syntax {
            message: error.message().to_string(),
            line,
            column,
        }
    })?;

    let mut reader = Reader::default();
    let mut config = AppConfig::default();
    reader.section(&root, "window", &mut config.window, |r, t, window| {
        r.field(t, "window.command_bar", &mut window.command_bar, boolean);
    });
    reader.section(&root, "editor", &mut config.editor, read_editor);
    reader.section(&root, "theme", &mut config.theme, read_theme);
    reader.section(&root, "vim", &mut config.vim, read_vim);
    reader.section(&root, "cursor", &mut config.cursor, read_cursor);
    reader.section(&root, "invisibles", &mut config.invisibles, read_invisibles);
    reader.section(&root, "csv", &mut config.csv, |r, t, csv| {
        r.field(t, "csv.table", &mut csv.table, boolean);
    });
    reader.section(&root, "files", &mut config.files, |r, t, files| {
        r.field(t, "files.recent", &mut files.recent, int_in(1..=1000));
    });
    reader.section(&root, "ai", &mut config.ai, |r, t, ai| {
        r.field(t, "ai.command", &mut ai.command, non_blank);
        r.field(t, "ai.file_command", &mut ai.file_command, non_blank);
    });
    config.commands = read_commands(&mut reader, &root);

    Ok(ParseOutcome {
        config,
        warnings: reader.warnings,
    })
}

fn read_editor(r: &mut Reader, t: &Table, editor: &mut EditorConfig) {
    r.field(
        t,
        "editor.font_family",
        &mut editor.font_family,
        some(non_blank),
    );
    r.field(t, "editor.font_size", &mut editor.font_size, |v| {
        number(v)
            .filter(|&n| n > 0.0 && n <= 200.0)
            .ok_or(Problem::Invalid)
    });
    r.field(
        t,
        "editor.line_height",
        &mut editor.line_height,
        float_in(0.5..=5.0),
    );
    r.field(t, "editor.tab_width", &mut editor.tab_width, int_in(1..=16));
    r.field(t, "editor.soft_wrap", &mut editor.soft_wrap, boolean);
    r.field(t, "editor.line_numbers", &mut editor.line_numbers, boolean);
    r.field(t, "editor.wrap_at", &mut editor.wrap_at, choice);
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
    r.field(t, "vim.enabled", &mut vim.enabled, boolean);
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
    r.field(t, "vim.normal_color", &mut vim.normal_color, color);
    r.field(t, "vim.insert_color", &mut vim.insert_color, color);
    r.field(t, "vim.visual_color", &mut vim.visual_color, color);
    r.field(t, "vim.command_color", &mut vim.command_color, color);
}

fn read_cursor(r: &mut Reader, t: &Table, cursor: &mut CursorConfig) {
    r.field(t, "cursor.color", &mut cursor.color, some(color));
    r.field(t, "cursor.normal", &mut cursor.normal, choice);
    r.field(t, "cursor.insert", &mut cursor.insert, choice);
    r.field(t, "cursor.visual", &mut cursor.visual, choice);
    r.field(t, "cursor.blink", &mut cursor.blink, boolean);
}

fn read_invisibles(r: &mut Reader, t: &Table, invisibles: &mut InvisiblesConfig) {
    r.field(t, "invisibles.show", &mut invisibles.show, boolean);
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

/// `[[commands]]` を読む。名前かコマンドが読めないものは、警告して飛ばす
/// （ほかのコマンドは使えるようにする）
fn read_commands(r: &mut Reader, root: &Table) -> Vec<UserCommand> {
    let Some(value) = root.get("commands") else {
        return Vec::new();
    };
    let Some(items) = value.as_array() else {
        r.warn(
            "commands",
            "commands は [[commands]] で書いてください".to_string(),
        );
        return Vec::new();
    };
    items
        .iter()
        .enumerate()
        .filter_map(|(index, item)| {
            // 警告に出す番号は 1 始まり
            let at = format!("commands[{}]", index + 1);
            let Some(table) = item.as_table() else {
                r.warn(&at, format!("{at} はテーブルである必要があります"));
                return None;
            };
            let required = |r: &mut Reader, leaf: &str| {
                let key = format!("{at}.{leaf}");
                match table.get(leaf).map(non_blank) {
                    Some(Ok(text)) => Some(text),
                    Some(Err(problem)) => {
                        r.warn(&key, message(&key, &problem));
                        None
                    }
                    None => {
                        r.warn(&key, format!("{key} を書いてください"));
                        None
                    }
                }
            };
            let name = required(r, "name");
            let run = required(r, "run");
            let mut command = UserCommand {
                name: name?,
                run: run?,
                input: CommandInput::default(),
                output: CommandOutput::default(),
                key: None,
            };
            r.field_at(table, &at, "input", &mut command.input, choice);
            r.field_at(table, &at, "output", &mut command.output, choice);
            r.field_at(table, &at, "key", &mut command.key, some(non_blank));
            Some(command)
        })
        .collect()
}

/// 値が読めなかった理由（警告の文面になる）
#[derive(Debug, Clone, PartialEq, Eq)]
enum Problem {
    Invalid,
    ExpectedBool,
    ExpectedStringArray,
    /// 選べる名前の一覧
    ExpectedOneOf(Vec<&'static str>),
}

// --- 値の読み方（`&Value -> Result<T, Problem>`） ---

fn boolean(value: &Value) -> Result<bool, Problem> {
    value.as_bool().ok_or(Problem::ExpectedBool)
}

fn non_blank(value: &Value) -> Result<NonBlank, Problem> {
    value
        .as_str()
        .and_then(NonBlank::parse)
        .ok_or(Problem::Invalid)
}

fn color(value: &Value) -> Result<Color, Problem> {
    value
        .as_str()
        .and_then(Color::parse)
        .ok_or(Problem::Invalid)
}

fn choice<E: ConfigEnum>(value: &Value) -> Result<E, Problem> {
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

/// 省略できる項目用に、読めた値を `Some` に包む
fn some<T>(
    read: impl Fn(&Value) -> Result<T, Problem>,
) -> impl Fn(&Value) -> Result<Option<T>, Problem> {
    move |value| read(value).map(Some)
}

/// バイトオフセットを 1 始まりの行と列（文字数）にする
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
    fn warn(&mut self, key: &str, message: String) {
        self.warnings.push(ConfigWarning {
            key: key.to_string(),
            message,
        });
    }

    /// `[name]` があればテーブルとして `read` に渡す。テーブルでなければ警告
    fn section<T>(
        &mut self,
        root: &Table,
        name: &str,
        target: &mut T,
        read: impl FnOnce(&mut Self, &Table, &mut T),
    ) {
        match root.get(name).map(Value::as_table) {
            None => {}
            Some(Some(table)) => read(self, table, target),
            Some(None) => self.warn(name, format!("[{name}] はテーブルである必要があります")),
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

    /// 配列の中のテーブル（`commands[1]` など、`at` で示すもの）の `leaf` を読む
    fn field_at<T>(
        &mut self,
        table: &Table,
        at: &str,
        leaf: &str,
        target: &mut T,
        read: impl Fn(&Value) -> Result<T, Problem>,
    ) {
        self.field(table, &format!("{at}.{leaf}"), target, read);
    }
}

fn message(key: &str, problem: &Problem) -> String {
    match problem {
        Problem::Invalid => format!("{key} の値が不正です"),
        Problem::ExpectedBool => format!("{key} は true / false を指定してください"),
        Problem::ExpectedStringArray => format!("{key} は文字列の配列を指定してください"),
        Problem::ExpectedOneOf(names) => {
            let choices = names
                .iter()
                .map(|name| format!("\"{name}\""))
                .collect::<Vec<_>>()
                .join(" | ");
            format!("{key} は {choices} のいずれかを指定してください")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Appearance, CursorShape, WrapPosition};
    use super::*;
    use super::{CommandInput, CommandOutput, UserCommand};
    use crate::config::ClipboardSync;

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
    fn 空ならデフォルト() {
        let outcome = parse("").unwrap();
        assert_eq!(outcome.config, AppConfig::default());
        assert_eq!(outcome.warnings, []);
    }

    #[test]
    fn 全項目を読む() {
        let outcome = parse(
            r##"
[editor]
font_family = "Menlo"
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
enabled = false
escape_sequences = ["jj"]
escape_timeout_ms = 300
mode_colors = false
"##,
        )
        .unwrap();
        assert_eq!(outcome.warnings, []);
        let config = outcome.config;
        assert_eq!(
            config.editor,
            EditorConfig {
                font_family: Some(name("Menlo")),
                font_size: 15.5,
                line_height: 1.2,
                tab_width: 2,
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
                enabled: false,
                escape_sequences: vec![EscapeSequence::new('j', 'j')],
                escape_timeout_ms: 300,
                mode_colors: false,
                ..VimConfig::default()
            }
        );
    }

    #[test]
    fn カーソルの設定() {
        let outcome = parse(
            r##"
[cursor]
color = "#ff8800"
normal = "underline"
insert = "block"
visual = "bar"
blink = false
"##,
        )
        .unwrap();
        assert_eq!(outcome.warnings, []);
        assert_eq!(
            outcome.config.cursor,
            CursorConfig {
                color: Some(color("#ff8800")),
                normal: CursorShape::Underline,
                insert: CursorShape::Block,
                visual: CursorShape::Bar,
                blink: false,
            }
        );
        let invalid = parse("[cursor]\ncolor = \"orange\"\nnormal = \"beam\"").unwrap();
        assert_eq!(invalid.config.cursor, CursorConfig::default());
        assert_eq!(keys(&invalid), ["cursor.color", "cursor.normal"]);
        assert_eq!(
            invalid.warnings[1].message,
            "cursor.normal は \"block\" | \"bar\" | \"underline\" のいずれかを指定してください"
        );
    }

    #[test]
    fn 行番号と不可視文字の設定() {
        assert!(AppConfig::default().editor.line_numbers);
        assert!(!AppConfig::default().invisibles.show);
        let outcome = parse(
            r##"
[editor]
line_numbers = false
wrap_at = "word"

[invisibles]
show = true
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
        assert_eq!(outcome.config.editor.wrap_at, WrapPosition::Word);
        assert_eq!(
            AppConfig::default().editor.wrap_at,
            WrapPosition::Character,
            "CSV などスペースのないデータでも幅いっぱいで折り返す"
        );
        assert_eq!(
            outcome.config.invisibles,
            InvisiblesConfig {
                show: true,
                newline: false,
                tab: true,
                space: false,
                full_width_space: false,
                control: false,
                color: Some(color("#808080")),
            }
        );
        let invalid = parse("[invisibles]\nshow = \"yes\"\ncolor = \"gray\"").unwrap();
        assert_eq!(invalid.config.invisibles, InvisiblesConfig::default());
        assert_eq!(keys(&invalid), ["invisibles.show", "invisibles.color"]);
    }

    #[test]
    fn モードの色() {
        let outcome = parse(
            r##"
[vim]
normal_color = "#000000"
insert_color = "#111111"
visual_color = "#222222"
command_color = "#333333"
"##,
        )
        .unwrap();
        assert_eq!(outcome.warnings, []);
        let vim = outcome.config.vim;
        assert_eq!(
            [
                vim.normal_color,
                vim.insert_color,
                vim.visual_color,
                vim.command_color
            ],
            ["#000000", "#111111", "#222222", "#333333"].map(color)
        );
        assert!(vim.mode_colors);
        let invalid = parse("[vim]\ninsert_color = \"green\"").unwrap();
        assert_eq!(
            invalid.config.vim.insert_color,
            VimConfig::default().insert_color
        );
        assert_eq!(keys(&invalid), ["vim.insert_color"]);
    }

    #[test]
    fn 現在行の背景() {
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
    fn 一部だけ指定すると残りはデフォルト() {
        let outcome = parse("[editor]\nfont_size = 18").unwrap();
        let mut expected = AppConfig::default();
        expected.editor.font_size = 18.0;
        assert_eq!(outcome.config, expected);
        assert_eq!(outcome.warnings, []);
    }

    #[test]
    fn 空配列で脱出シーケンスを無効化できる() {
        let outcome = parse("[vim]\nescape_sequences = []").unwrap();
        assert_eq!(outcome.config.vim.escape_sequences, []);
    }

    #[test]
    fn クリップボードとのつなぎ方() {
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
    fn 利用者のコマンド() {
        let outcome = parse(
            r#"
[[commands]]
name = "UUID"
run = "uuidgen"
input = "none"
output = "clipboard"
key = "secondary-shift-u"

[[commands]]
name = "Base64"
run = "base64"
"#,
        )
        .unwrap();
        assert_eq!(outcome.warnings, []);
        assert_eq!(
            outcome.config.commands,
            [
                UserCommand {
                    name: name("UUID"),
                    run: name("uuidgen"),
                    input: CommandInput::None,
                    output: CommandOutput::Clipboard,
                    key: Some(name("secondary-shift-u")),
                },
                UserCommand {
                    name: name("Base64"),
                    run: name("base64"),
                    input: CommandInput::Selection,
                    output: CommandOutput::Replace,
                    key: None,
                },
            ]
        );
    }

    #[test]
    fn 名前かコマンドのないコマンドは飛ばす() {
        let outcome = parse(
            r#"
[[commands]]
run = "date"

[[commands]]
name = "ok"
run = "date"
output = "somewhere"

[[commands]]
name = " "
run = "date"
"#,
        )
        .unwrap();
        assert_eq!(
            outcome
                .config
                .commands
                .iter()
                .map(|c| (c.name.as_str(), c.output))
                .collect::<Vec<_>>(),
            [("ok", CommandOutput::Replace)]
        );
        assert_eq!(
            keys(&outcome),
            ["commands[1].name", "commands[2].output", "commands[3].name"]
        );
        let outcome = parse("commands = 1").unwrap();
        assert_eq!(keys(&outcome), ["commands"]);
    }

    #[test]
    fn 空のパレットは不正() {
        let outcome = parse("[theme]\ncsv_palette = []").unwrap();
        assert_eq!(outcome.config.theme.csv_palette, None);
        assert_eq!(keys(&outcome), ["theme.csv_palette"]);
    }

    #[test]
    fn 不正な値はデフォルトのまま警告する() {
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
    fn セクションがテーブルでなければ警告() {
        let outcome = parse("editor = 1").unwrap();
        assert_eq!(outcome.config, AppConfig::default());
        assert_eq!(keys(&outcome), ["editor"]);
    }

    #[test]
    fn 壊れたtomlは失敗() {
        let ConfigError::Syntax { line, .. } = parse("[editor\nfont_size = ").unwrap_err();
        assert_eq!(line, 1);
    }

    #[test]
    fn 行と列() {
        assert_eq!(line_and_column("ab\ncdé\nf", 7), (2, 4));
        assert_eq!(line_and_column("abc", 0), (1, 1));
    }
}
