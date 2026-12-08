//! 場面（`scenes/<名前>.toml`）の読み取り（純粋関数）。
//!
//! 1 場面 = zz の 1 回の起動。起動の前に作るファイルと設定、起動したあとに順に行う手順を書く。
//! 書き間違いに早く気づけるよう、知らない項目は読み取りの失敗にする（CI の単体テストで `scenes/` を全部読む）。

use std::collections::BTreeMap;
use std::fmt::Write as _;

use serde::Deserialize;

use crate::keys::{self, Stroke};

/// 既定の画面の大きさ（論理ピクセル）
const DEFAULT_SIZE: [u32; 2] = [1280, 800];

/// 既定のログの細かさ（`ZZ_LOG`）
const DEFAULT_LOG_LEVEL: &str = "debug";

/// キーやクリックを送ったあとの既定の待ち（ms）
pub const DEFAULT_AFTER_MS: u64 = 300;

/// `wait_log` の既定の上限（ms）
const DEFAULT_WAIT_LOG_MS: u64 = 5000;

/// ウインドウが出てから最初の手順までの既定の待ち（ms）
const DEFAULT_STARTUP_WAIT_MS: u64 = 500;

/// 場面全体の既定の上限（秒）。これを過ぎると sway と zz は自分で止まる（xtask が途中で落ちたときの後始末）
const DEFAULT_TIMEOUT_SECS: u64 = 60;

/// 読み取った場面
#[derive(Debug, Clone, PartialEq)]
pub struct Scene {
    /// 何を見る場面か（`result.txt` の頭に書く）
    pub about: String,
    /// 画面の大きさ（論理ピクセル。幅・高さ）
    pub size: [u32; 2],
    /// 拡大率（1 なら絵は `size` と同じ画素数。2 なら縦横 2 倍）
    pub scale: f64,
    /// zz の設定ファイル（`config.toml`）の中身。`None` なら作らない
    pub config: Option<String>,
    /// `ZZ_LOG` に入れる細かさ
    pub log_level: String,
    /// zz の引数（作業フォルダからの相対パス）
    pub open: Vec<String>,
    /// 場面全体の上限（秒）
    pub timeout_secs: u64,
    /// ウインドウが出てから最初の手順までの待ち（ms）
    pub startup_wait_ms: u64,
    /// 起動の前に作業フォルダへ作るファイル
    pub files: Vec<File>,
    /// 起動したあとに順に行う手順
    pub steps: Vec<Step>,
}

/// 起動の前に作るファイル
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct File {
    /// 作業フォルダからの相対パス（途中のフォルダも作る）
    pub name: String,
    /// 中身
    pub text: String,
    /// 書き込みを禁じる（権限を 0o444 にする）
    pub read_only: bool,
}

/// 手順 1 つ
#[derive(Debug, Clone, PartialEq)]
pub enum Step {
    /// キーを `repeat` 回送り、`after_ms` 待つ
    Keys {
        /// 送るキー（OS ごとに書き分けられる）
        keys: Keys,
        /// 送る回数（`j` を押し続けるなど。1 回ごとに sway が受け取り終えるのを待つ）
        repeat: usize,
        /// 送ったあとの待ち（ms）
        after_ms: u64,
    },
    /// マウスのボタンを押して離し、`after_ms` 待つ
    Click {
        /// 押す所
        target: Target,
        /// 押すボタン
        button: Button,
        /// 押したあとの待ち（ms）
        after_ms: u64,
    },
    /// マウスを動かすだけ（ホバー）
    Move {
        /// 動かす先（論理ピクセル）
        at: [f64; 2],
        /// 動かしたあとの待ち（ms）
        after_ms: u64,
    },
    /// マウスのホイールを縦に回す（正は下へ、負は上へ。1 は 1 目盛り）
    Wheel {
        /// 回す目盛りの数
        notches: i32,
        /// 先にマウスを動かす先（論理ピクセル）。`None` ならその場で
        at: Option<[f64; 2]>,
        /// 回したあとの待ち（ms）
        after_ms: u64,
    },
    /// 決まった時間だけ待つ（ms）
    Wait(u64),
    /// 絵を 1 枚撮る（`NN-<名前>.png`）
    Shot(String),
    /// ここまでのログに、この文字列を含む行があること
    Log(String),
    /// ログにこの文字列を含む行が `count` 行になるまで待つ（上限つき。そろわなければ失敗）。
    /// ログは頭から探すので、同じ行がもう出ている場面で次の 1 行を待つときは `count` を 2 以上にする
    WaitLog {
        /// 探す文字列
        text: String,
        /// そろうまで待つ行の数（1 以上。既定は 1）
        count: usize,
        /// 上限（ms）
        timeout_ms: u64,
    },
    /// ウインドウの大きさを変える（論理ピクセル。幅・高さ。アプリの中で流すときだけ）
    Resize {
        /// 新しい大きさ
        size: [u32; 2],
        /// 変えたあとの待ち（ms）
        after_ms: u64,
    },
    /// `HOME` の中のファイルを写す（ほかのアプリがファイルを書き換えた、の代わり。アプリの中で流すときだけ）
    Copy {
        /// 元（`HOME` からの相対パス）
        from: String,
        /// 先（`HOME` からの相対パス）
        to: String,
        /// 写したあとの待ち（ms）
        after_ms: u64,
    },
    /// sway の命令（`swaymsg` に渡す。OS 越しに流す場面だけ）
    Sway {
        /// 命令
        command: String,
        /// 送ったあとの待ち（ms）
        after_ms: u64,
    },
}

/// 場面を流す OS。アプリのショートカットは OS で違う（Linux は Ctrl、macOS は Cmd）ので、キーを書き分ける
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Os {
    Linux,
    Mac,
}

impl Os {
    /// 場面の TOML での名前（`keys.linux` / `keys.mac`）
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Linux => "linux",
            Self::Mac => "mac",
        }
    }
}

/// キーの書き方 1 つ（書いたままの文字列と、読み取った結果）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyText {
    /// 書いたままの文字列（`result.txt` に出す）
    pub source: String,
    /// 送るキー
    pub strokes: Vec<Stroke>,
}

impl KeyText {
    fn parse(source: String) -> Result<Self, String> {
        let strokes = keys::parse(&source)?;
        Ok(Self { source, strokes })
    }
}

/// 手順で送るキー。`keys = "G<C-o>"` はどの OS でも同じ、
/// `keys.linux = "<C-h>"` と `keys.mac = "<D-A-f>"` は OS ごと（`D` は macOS の Cmd）
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Keys {
    /// どの OS でも同じキー
    Shared(KeyText),
    /// OS ごとのキー（少なくとも片方はある）
    PerOs {
        linux: Option<KeyText>,
        mac: Option<KeyText>,
    },
}

impl Keys {
    /// `os` で送るキー
    ///
    /// # Errors
    ///
    /// `os` のキーが書かれていないとき（黙って飛ばすと、場面が思った画面にならないまま進むので失敗にする）
    pub fn for_os(&self, os: Os) -> Result<&KeyText, String> {
        let per_os = match self {
            Self::Shared(text) => return Ok(text),
            Self::PerOs { linux, mac } => match os {
                Os::Linux => linux.as_ref(),
                Os::Mac => mac.as_ref(),
            },
        };
        per_os.ok_or_else(|| {
            format!(
                "no keys for {os}: write `keys.{os} = \"…\"` (or one `keys = \"…\"` for every OS)",
                os = os.name()
            )
        })
    }

    fn describe(&self) -> String {
        match self {
            Self::Shared(text) => format!("{:?}", text.source),
            Self::PerOs { linux, mac } => {
                let part = |os: Os, text: Option<&KeyText>| {
                    text.map(|text| format!("{}={:?}", os.name(), text.source))
                };
                [part(Os::Linux, linux.as_ref()), part(Os::Mac, mac.as_ref())]
                    .into_iter()
                    .flatten()
                    .collect::<Vec<_>>()
                    .join(" ")
            }
        }
    }
}

/// クリックで押す所
#[derive(Debug, Clone, PartialEq)]
pub enum Target {
    /// 名前を付けた部品の真ん中（`status-bar.read-only`。部品の名前と中の名前を `.` で区切る）
    Named(String),
    /// 本文の行（1 から数える）の頭の文字
    Line(usize),
    /// 表のセル（`B3`。ステータスバーに出す名前と同じ）
    Cell(String),
    /// 座標（論理ピクセル。画面の左上から）。OS 越しに流す場面だけ
    At([f64; 2]),
}

impl std::fmt::Display for Target {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Named(name) => write!(f, "{name:?}"),
            Self::Line(line) => write!(f, "editor line {line}"),
            Self::Cell(cell) => write!(f, "table cell {cell}"),
            Self::At(at) => write!(f, "at {at:?}"),
        }
    }
}

/// 場面を流す仕組み
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Runner {
    /// zz のプロセスの中で、ウインドウを出さずに流す（`cargo xtask shot`。ふだんの場面）
    InApp,
    /// 本物の zz に OS 越しにキーとクリックを送る（`cargo xtask shot-os`。Linux の sway。`scenes/os/` の場面）
    Os,
}

/// マウスのボタン
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Button {
    Left,
    Right,
    Middle,
}

impl Button {
    /// Linux の入力のボタンの番号（`linux/input-event-codes.h` の `BTN_*`）
    #[must_use]
    pub fn code(self) -> u32 {
        match self {
            Self::Left => 0x110,
            Self::Right => 0x111,
            Self::Middle => 0x112,
        }
    }
}

impl Step {
    /// `runner` で流せる手順か。流せなければ、どうすればよいかを書いた文
    ///
    /// # Errors
    ///
    /// アプリの中で流すときの `sway` と座標のクリック、OS 越しに流すときの名前のクリック・`resize`・`copy`
    pub fn check_runner(&self, runner: Runner) -> Result<(), String> {
        match (runner, self) {
            (Runner::InApp, Self::Sway { command, .. }) => Err(format!(
                "`sway = {command:?}` runs only in OS scenes (scenes/os/, cargo xtask shot-os); \
                 in the app use `resize` or `copy`"
            )),
            (
                Runner::InApp,
                Self::Click {
                    target: Target::At(at),
                    ..
                },
            ) => Err(format!(
                "`click = {at:?}` (a position) runs only in OS scenes (scenes/os/, cargo xtask shot-os); \
                 in the app click by name (`click = \"status-bar.read-only\"`)"
            )),
            (
                Runner::Os,
                Self::Click {
                    target: Target::Named(_) | Target::Line(_) | Target::Cell(_),
                    ..
                },
            ) => Err("OS scenes click by position (`click = [x, y]`)".to_string()),
            (Runner::Os, Self::Resize { .. } | Self::Copy { .. }) => {
                Err("`resize` and `copy` run only in the app (cargo xtask shot)".to_string())
            }
            _ => Ok(()),
        }
    }

    /// `result.txt` に書く 1 行の説明
    #[must_use]
    pub fn describe(&self) -> String {
        match self {
            Self::Keys {
                keys, repeat: 1, ..
            } => format!("keys {}", keys.describe()),
            Self::Keys { keys, repeat, .. } => format!("keys {} x{repeat}", keys.describe()),
            Self::Click { target, button, .. } => format!("click {button:?} {target}"),
            Self::Resize { size, .. } => format!("resize to {size:?}"),
            Self::Copy { from, to, .. } => format!("copy {from:?} to {to:?}"),
            Self::Move { at, .. } => format!("move to {at:?}"),
            Self::Wheel {
                notches, at: None, ..
            } => format!("wheel {notches}"),
            Self::Wheel {
                notches,
                at: Some(at),
                ..
            } => format!("wheel {notches} at {at:?}"),
            Self::Wait(ms) => format!("wait {ms} ms"),
            Self::Shot(name) => format!("shot {name:?}"),
            Self::Log(text) => format!("log {text:?}"),
            Self::WaitLog {
                text,
                count: 1,
                timeout_ms,
            } => format!("wait_log {text:?} (up to {timeout_ms} ms)"),
            Self::WaitLog {
                text,
                count,
                timeout_ms,
            } => format!("wait_log {text:?} x{count} (up to {timeout_ms} ms)"),
            Self::Sway { command, .. } => format!("sway {command:?}"),
        }
    }
}

/// 絵のファイル名（`NN-<名前>.png`。`NN` は手順の番号で、1 から数える）
#[must_use]
pub fn shot_file_name(step_number: usize, name: &str) -> String {
    format!("{step_number:02}-{name}.png")
}

/// TOML の形そのまま（読み取ったあと [`Scene`] に直す）
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawScene {
    about: String,
    size: Option<[u32; 2]>,
    scale: Option<f64>,
    config: Option<String>,
    log_level: Option<String>,
    #[serde(default)]
    open: Vec<String>,
    timeout: Option<u64>,
    startup_wait: Option<u64>,
    #[serde(default)]
    file: Vec<RawFile>,
    #[serde(default)]
    step: Vec<RawStep>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawFile {
    name: String,
    text: Option<String>,
    lines: Option<usize>,
    /// `lines` の中の行を置き換える（`line.20 = "…"`。キーは 1 から数えた行の番号）
    #[serde(default)]
    line: BTreeMap<String, String>,
    #[serde(default)]
    read_only: bool,
}

/// `keys` の TOML の形（文字列か、`linux`・`mac` の表）
#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum RawKeys {
    Shared(String),
    PerOs(RawPerOsKeys),
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawPerOsKeys {
    linux: Option<String>,
    mac: Option<String>,
}

fn keys_of(raw: RawKeys) -> Result<Keys, String> {
    match raw {
        RawKeys::Shared(source) => KeyText::parse(source).map(Keys::Shared),
        RawKeys::PerOs(RawPerOsKeys {
            linux: None,
            mac: None,
        }) => Err("`keys` table needs `linux` or `mac`".to_string()),
        RawKeys::PerOs(RawPerOsKeys { linux, mac }) => Ok(Keys::PerOs {
            linux: linux.map(KeyText::parse).transpose()?,
            mac: mac.map(KeyText::parse).transpose()?,
        }),
    }
}

/// `click` の TOML の形（座標・名前・部品の中の位置）
#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum RawClick {
    At([f64; 2]),
    Named(String),
    On(RawClickOn),
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawClickOn {
    on: String,
    line: Option<usize>,
    cell: Option<String>,
}

fn target_of(raw: RawClick) -> Result<Target, String> {
    match raw {
        RawClick::At(at) => Ok(Target::At(at)),
        RawClick::Named(name) if is_element_name(&name) => Ok(Target::Named(name)),
        RawClick::Named(name) => Err(format!(
            "click: {name:?} is not a name like \"status-bar.read-only\" \
             (kebab-case words, `.` between the component and its part)"
        )),
        RawClick::On(RawClickOn {
            on,
            line: Some(line),
            cell: None,
        }) if on == "editor" => {
            if line == 0 {
                Err("click: `line` counts from 1".to_string())
            } else {
                Ok(Target::Line(line))
            }
        }
        RawClick::On(RawClickOn {
            on,
            line: None,
            cell: Some(cell),
        }) if on == "table" => {
            if is_cell_name(&cell) {
                Ok(Target::Cell(cell.to_ascii_uppercase()))
            } else {
                Err(format!("click: {cell:?} is not a cell name like \"B3\""))
            }
        }
        RawClick::On(_) => Err(
            "click: write `{ on = \"editor\", line = N }` or `{ on = \"table\", cell = \"B3\" }`"
                .to_string(),
        ),
    }
}

/// 部品の名前の形か（`status-bar.read-only`: 英小文字・数字の語を `-` でつなぎ、部品と中の名前を `.` で区切る）
fn is_element_name(name: &str) -> bool {
    name.split('.').all(|part| {
        !part.is_empty()
            && part.split('-').all(|word| {
                !word.is_empty()
                    && word
                        .bytes()
                        .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
            })
    })
}

/// セルの名前の形か（英字のあとに、0 で始まらない行の番号）
fn is_cell_name(name: &str) -> bool {
    let Some(digits) = name.find(|ch: char| ch.is_ascii_digit()) else {
        return false;
    };
    let (letters, row) = name.split_at(digits);
    !letters.is_empty()
        && letters.bytes().all(|byte| byte.is_ascii_alphabetic())
        && !row.starts_with('0')
        && row.bytes().all(|byte| byte.is_ascii_digit())
}

/// `HOME` の中を指す相対パスか（絶対パスや `..` で外へ出るものは断る）
fn check_home_path(path: &str) -> Result<(), String> {
    if path.is_empty() || path.starts_with('/') || path.split('/').any(|part| part == "..") {
        Err(format!(
            "copy: {path:?} must be a path relative to HOME without `..`"
        ))
    } else {
        Ok(())
    }
}

/// 手順の TOML の形。動作の項目（`keys`・`click` など）はちょうど 1 つだけ書く
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawStep {
    keys: Option<RawKeys>,
    click: Option<RawClick>,
    #[serde(rename = "move")]
    move_to: Option<[f64; 2]>,
    wait: Option<u64>,
    shot: Option<String>,
    log: Option<String>,
    wait_log: Option<String>,
    sway: Option<String>,
    resize: Option<[u32; 2]>,
    copy: Option<[String; 2]>,
    wheel: Option<i32>,
    // 動作に添える項目
    button: Option<Button>,
    after: Option<u64>,
    timeout: Option<u64>,
    count: Option<usize>,
    repeat: Option<usize>,
    at: Option<[f64; 2]>,
}

/// 場面を読む
///
/// # Errors
///
/// TOML として読めない・知らない項目がある・値がおかしいときは、どこがおかしいかを書いた文
pub fn parse(source: &str) -> Result<Scene, String> {
    let raw: RawScene = toml::from_str(source).map_err(|error| error.to_string())?;
    let size = raw.size.unwrap_or(DEFAULT_SIZE);
    if size.contains(&0) {
        return Err(format!("size must not be zero: {size:?}"));
    }
    let scale = raw.scale.unwrap_or(1.0);
    if !(scale > 0.0 && scale <= 4.0) {
        return Err(format!("scale must be in (0, 4]: {scale}"));
    }
    let files = raw
        .file
        .into_iter()
        .map(file)
        .collect::<Result<Vec<_>, _>>()?;
    let steps = raw
        .step
        .into_iter()
        .enumerate()
        .map(|(index, raw)| step(raw).map_err(|error| format!("step {}: {error}", index + 1)))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Scene {
        about: raw.about,
        size,
        scale,
        config: raw.config,
        log_level: raw
            .log_level
            .unwrap_or_else(|| DEFAULT_LOG_LEVEL.to_string()),
        open: raw.open,
        timeout_secs: raw.timeout.unwrap_or(DEFAULT_TIMEOUT_SECS),
        startup_wait_ms: raw.startup_wait.unwrap_or(DEFAULT_STARTUP_WAIT_MS),
        files,
        steps,
    })
}

fn file(raw: RawFile) -> Result<File, String> {
    if raw.name.is_empty()
        || raw.name.starts_with('/')
        || raw.name.split('/').any(|part| part == "..")
    {
        return Err(format!(
            "file name must be a relative path inside the work folder: {:?}",
            raw.name
        ));
    }
    let text = match (raw.text, raw.lines) {
        (Some(_), None) if !raw.line.is_empty() => {
            return Err(format!(
                "file {:?}: `line` goes with `lines`, not `text`",
                raw.name
            ));
        }
        (Some(text), None) => text,
        (None, Some(lines)) => replace_lines(&numbered_lines(lines), &raw.line)
            .map_err(|error| format!("file {:?}: {error}", raw.name))?,
        _ => {
            return Err(format!(
                "file {:?}: write exactly one of `text` and `lines`",
                raw.name
            ));
        }
    };
    Ok(File {
        name: raw.name,
        text,
        read_only: raw.read_only,
    })
}

/// `lines = N` のファイルの中身: `line 1: …` から `line N: …` まで（行ごとに改行で終わる）
#[must_use]
pub fn numbered_lines(count: usize) -> String {
    let mut text = String::new();
    for n in 1..=count {
        let _ = writeln!(
            text,
            "line {n}: the quick brown fox jumps over the lazy dog"
        );
    }
    text
}

/// `text` の行のうち、`replacements` の番号（1 から数える）の行を置き換える（行の終わりの改行は残す）。
/// 同じ行を指す書き方が 2 つ（`line.20` と `line.020`）あれば、どちらを使うか分からないので失敗にする
fn replace_lines(text: &str, replacements: &BTreeMap<String, String>) -> Result<String, String> {
    let mut lines: Vec<&str> = text.lines().collect();
    let mut written: BTreeMap<usize, &str> = BTreeMap::new();
    for (number, line) in replacements {
        let index = number
            .parse::<usize>()
            .ok()
            .and_then(|number| number.checked_sub(1))
            .filter(|index| *index < lines.len())
            .ok_or_else(|| format!("line.{number}: not a line number in 1..={}", lines.len()))?;
        if let Some(earlier) = written.insert(index, number) {
            return Err(format!(
                "line.{earlier} and line.{number}: both name line {}; write it once",
                index + 1
            ));
        }
        if line.contains('\n') {
            return Err(format!("line.{number}: write one line (no newline)"));
        }
        lines[index] = line;
    }
    let mut replaced = String::new();
    for line in lines {
        replaced.push_str(line);
        replaced.push('\n');
    }
    Ok(replaced)
}

fn step(raw: RawStep) -> Result<Step, String> {
    let after_ms = raw.after.unwrap_or(DEFAULT_AFTER_MS);
    let mut actions = Vec::new();
    if let Some(keys) = raw.keys {
        let keys = keys_of(keys)?;
        let repeat = raw.repeat.unwrap_or(1);
        if repeat == 0 {
            return Err("`repeat` must be 1 or more".to_string());
        }
        actions.push(Step::Keys {
            keys,
            repeat,
            after_ms,
        });
    } else if raw.repeat.is_some() {
        return Err("`repeat` goes with `keys`".to_string());
    }
    if let Some(click) = raw.click {
        actions.push(Step::Click {
            target: target_of(click)?,
            button: raw.button.unwrap_or(Button::Left),
            after_ms,
        });
    } else if raw.button.is_some() {
        return Err("`button` goes with `click`".to_string());
    }
    if let Some(at) = raw.move_to {
        actions.push(Step::Move { at, after_ms });
    }
    if let Some(ms) = raw.wait {
        actions.push(Step::Wait(ms));
    }
    if let Some(name) = raw.shot {
        if name.is_empty()
            || !name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        {
            return Err(format!("shot name must be [A-Za-z0-9_-]+: {name:?}"));
        }
        actions.push(Step::Shot(name));
    }
    if let Some(text) = raw.log {
        actions.push(Step::Log(text));
    }
    if let Some(text) = raw.wait_log {
        let count = raw.count.unwrap_or(1);
        if count == 0 {
            return Err("`count` must be 1 or more".to_string());
        }
        actions.push(Step::WaitLog {
            text,
            count,
            timeout_ms: raw.timeout.unwrap_or(DEFAULT_WAIT_LOG_MS),
        });
    } else if raw.timeout.is_some() {
        return Err("`timeout` goes with `wait_log`".to_string());
    } else if raw.count.is_some() {
        return Err("`count` goes with `wait_log`".to_string());
    }
    if let Some(command) = raw.sway {
        actions.push(Step::Sway { command, after_ms });
    }
    if let Some(size) = raw.resize {
        if size.contains(&0) {
            return Err(format!("resize must not be zero: {size:?}"));
        }
        actions.push(Step::Resize { size, after_ms });
    }
    if let Some([from, to]) = raw.copy {
        check_home_path(&from)?;
        check_home_path(&to)?;
        actions.push(Step::Copy { from, to, after_ms });
    }
    if let Some(notches) = raw.wheel {
        if notches == 0 {
            return Err("`wheel` must not be 0".to_string());
        }
        actions.push(Step::Wheel {
            notches,
            at: raw.at,
            after_ms,
        });
    } else if raw.at.is_some() {
        return Err("`at` goes with `wheel`".to_string());
    }
    only_action(actions, raw.after.is_some())
}

/// 手順の動作がちょうど 1 つで、`after` を書いたならそれが待ちのある動作であること
fn only_action(mut actions: Vec<Step>, after_written: bool) -> Result<Step, String> {
    if after_written
        && !actions.iter().any(|action| {
            matches!(
                action,
                Step::Keys { .. }
                    | Step::Click { .. }
                    | Step::Move { .. }
                    | Step::Wheel { .. }
                    | Step::Sway { .. }
                    | Step::Resize { .. }
                    | Step::Copy { .. }
            )
        })
    {
        return Err(
            "`after` goes with `keys`, `click`, `move`, `wheel`, `sway`, `resize` or `copy`"
                .to_string(),
        );
    }
    match actions.len() {
        1 => Ok(actions.remove(0)),
        0 => Err(
            "write one of keys, click, move, wheel, wait, shot, log, wait_log, sway, resize, copy"
                .to_string(),
        ),
        _ => Err("write only one action per step".to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXAMPLE: &str = r##"
about = "カーソルが下にあるとき、基本のキーの一覧が上の端に見える"
size = [1024, 600]
open = ["sample.txt"]
config = '''
[log]
level = "debug"
'''

[[file]]
name = "sample.txt"
lines = 3

[[file]]
name = "dir/note.md"
text = "# note\n"
read_only = true

[[step]]
keys = "G"

[[step]]
keys = "<Space>?"
after = 800

[[step]]
shot = "overview"

[[step]]
log = "key guide: band placed at Top"

[[step]]
wait_log = "opened"
timeout = 2000

[[step]]
click = [10.5, 20]
button = "right"

[[step]]
move = [1, 2]

[[step]]
wait = 100

[[step]]
sway = "floating enable"
"##;

    #[test]
    fn reads_every_kind_of_item() {
        let scene = parse(EXAMPLE).unwrap();
        assert_eq!(scene.size, [1024, 600]);
        assert!((scene.scale - 1.0).abs() < f64::EPSILON);
        assert_eq!(scene.open, ["sample.txt"]);
        assert_eq!(scene.config.as_deref(), Some("[log]\nlevel = \"debug\"\n"));
        assert_eq!(scene.log_level, "debug");
        assert_eq!(scene.files.len(), 2);
        assert_eq!(scene.files[0].text.lines().count(), 3);
        assert!(!scene.files[0].read_only);
        assert_eq!(scene.files[1].name, "dir/note.md");
        assert!(scene.files[1].read_only);
        assert_eq!(scene.steps.len(), 9);
        assert!(matches!(
            &scene.steps[0],
            Step::Keys {
                after_ms: DEFAULT_AFTER_MS,
                ..
            }
        ));
        assert!(matches!(&scene.steps[1], Step::Keys { after_ms: 800, .. }));
        assert_eq!(scene.steps[2], Step::Shot("overview".to_string()));
        assert_eq!(
            scene.steps[3],
            Step::Log("key guide: band placed at Top".to_string())
        );
        assert_eq!(
            scene.steps[4],
            Step::WaitLog {
                text: "opened".to_string(),
                count: 1,
                timeout_ms: 2000
            }
        );
        assert_eq!(
            scene.steps[5],
            Step::Click {
                target: Target::At([10.5, 20.0]),
                button: Button::Right,
                after_ms: DEFAULT_AFTER_MS
            }
        );
        assert_eq!(scene.steps[7], Step::Wait(100));
    }

    #[test]
    fn fills_defaults() {
        let scene = parse("about = \"x\"").unwrap();
        assert_eq!(scene.size, DEFAULT_SIZE);
        assert_eq!(scene.config, None);
        assert_eq!(scene.log_level, DEFAULT_LOG_LEVEL);
        assert_eq!(scene.timeout_secs, DEFAULT_TIMEOUT_SECS);
        assert_eq!(scene.startup_wait_ms, DEFAULT_STARTUP_WAIT_MS);
        assert!(scene.files.is_empty() && scene.steps.is_empty() && scene.open.is_empty());
    }

    #[test]
    fn rejects_typos_and_ambiguous_steps() {
        // 知らない項目（綴りの間違い）
        assert!(parse("about = \"x\"\nsiz = [1, 2]").is_err());
        assert!(parse("about = \"x\"\n[[step]]\nkey = \"G\"").is_err());
        // about がない
        assert!(parse("size = [1, 2]").is_err());
        // 1 つの手順に動作が 2 つ・0 こ
        let two = parse("about = \"x\"\n[[step]]\nkeys = \"G\"\nshot = \"a\"").unwrap_err();
        assert!(two.contains("step 1"), "{two}");
        assert!(parse("about = \"x\"\n[[step]]\nafter = 3").is_err());
        // 添える項目の場所の間違い
        assert!(parse("about = \"x\"\n[[step]]\nshot = \"a\"\nafter = 3").is_err());
        assert!(parse("about = \"x\"\n[[step]]\nkeys = \"a\"\ntimeout = 3").is_err());
        assert!(parse("about = \"x\"\n[[step]]\nkeys = \"a\"\nbutton = \"left\"").is_err());
        // 絵の名前はファイル名に使える文字だけ
        assert!(parse("about = \"x\"\n[[step]]\nshot = \"a b\"").is_err());
        // キーの書き方の間違いは、読み取りの時点で分かる
        assert!(parse("about = \"x\"\n[[step]]\nkeys = \"<Spcae>\"").is_err());
    }

    #[test]
    fn rejects_bad_files() {
        let both = "about = \"x\"\n[[file]]\nname = \"a\"\ntext = \"\"\nlines = 1";
        assert!(parse(both).is_err());
        assert!(parse("about = \"x\"\n[[file]]\nname = \"a\"").is_err());
        assert!(parse("about = \"x\"\n[[file]]\nname = \"/etc/a\"\nlines = 1").is_err());
        assert!(parse("about = \"x\"\n[[file]]\nname = \"../a\"\nlines = 1").is_err());
        assert!(parse("about = \"x\"\nsize = [0, 1]").is_err());
        assert!(parse("about = \"x\"\nscale = 0.0").is_err());
    }

    #[test]
    fn numbered_lines_end_with_newlines() {
        assert_eq!(numbered_lines(0), "");
        let text = numbered_lines(200);
        assert_eq!(text.lines().count(), 200);
        assert!(text.starts_with("line 1: "));
        assert!(text.ends_with("line 200: the quick brown fox jumps over the lazy dog\n"));
    }

    #[test]
    fn replaces_numbered_lines() {
        let scene = parse(
            "about = \"x\"\n[[file]]\nname = \"a\"\nlines = 3\nline.1 = \"first\"\nline.3 = \"    x mark\"",
        )
        .unwrap();
        assert_eq!(
            scene.files[0].text,
            "first\nline 2: the quick brown fox jumps over the lazy dog\n    x mark\n"
        );
    }

    #[test]
    fn rejects_bad_line_replacements() {
        let file = |extra: &str| format!("about = \"x\"\n[[file]]\nname = \"a\"\n{extra}");
        // 行の番号は 1 から `lines` まで
        let zero = parse(&file("lines = 3\nline.0 = \"x\"")).unwrap_err();
        assert!(zero.contains("line.0"), "{zero}");
        assert!(parse(&file("lines = 3\nline.4 = \"x\"")).is_err());
        assert!(parse(&file("lines = 3\nline.a = \"x\"")).is_err());
        // 1 行だけ
        assert!(parse(&file("lines = 3\nline.1 = \"x\\ny\"")).is_err());
        // `text` には添えられない
        let text = parse(&file("text = \"a\\n\"\nline.1 = \"x\"")).unwrap_err();
        assert!(text.contains("`line` goes with `lines`"), "{text}");
    }

    #[test]
    fn rejects_two_names_for_the_same_line() {
        let file =
            |extra: &str| format!("about = \"x\"\n[[file]]\nname = \"a\"\nlines = 30\n{extra}");
        // 頭に 0 を付けても同じ行（黙ってどちらかを使うと、場面の書いた人の思った中身にならない）
        let leading_zero =
            parse(&file("line.20 = \"twenty\"\nline.020 = \"zero twenty\"")).unwrap_err();
        assert!(
            leading_zero.contains("line.020 and line.20") && leading_zero.contains("line 20"),
            "{leading_zero}"
        );
        // `+` の付いた番号（TOML では引用符で書ける）も同じ行
        assert!(parse(&file("line.3 = \"a\"\nline.\"+3\" = \"b\"")).is_err());
        // 違う行なら、いくつ書いてもよい
        let scene = parse(&file("line.2 = \"two\"\nline.20 = \"twenty\"")).unwrap();
        let lines: Vec<&str> = scene.files[0].text.lines().collect();
        assert_eq!((lines[1], lines[19]), ("two", "twenty"));
    }

    #[test]
    fn reads_repeat_and_wheel() {
        let scene = parse(
            "about = \"x\"\n\
             [[step]]\nkeys = \"<Down>\"\nrepeat = 10\n\
             [[step]]\nwheel = -2\nat = [640, 400]\nafter = 100\n\
             [[step]]\nwheel = 3",
        )
        .unwrap();
        assert!(matches!(&scene.steps[0], Step::Keys { repeat: 10, .. }));
        assert_eq!(scene.steps[0].describe(), "keys \"<Down>\" x10");
        assert_eq!(
            scene.steps[1],
            Step::Wheel {
                notches: -2,
                at: Some([640.0, 400.0]),
                after_ms: 100
            }
        );
        assert_eq!(scene.steps[1].describe(), "wheel -2 at [640.0, 400.0]");
        assert_eq!(
            scene.steps[2],
            Step::Wheel {
                notches: 3,
                at: None,
                after_ms: DEFAULT_AFTER_MS
            }
        );
        assert_eq!(scene.steps[2].describe(), "wheel 3");
        // 1 回のキーは今までどおりの書き方
        let once = parse("about = \"x\"\n[[step]]\nkeys = \"G\"").unwrap();
        assert_eq!(once.steps[0].describe(), "keys \"G\"");
    }

    #[test]
    fn rejects_bad_repeat_and_wheel() {
        let step = |body: &str| parse(&format!("about = \"x\"\n[[step]]\n{body}"));
        assert!(step("keys = \"j\"\nrepeat = 0").is_err());
        assert!(step("shot = \"a\"\nrepeat = 2").is_err());
        assert!(step("wheel = 0").is_err());
        assert!(step("click = [1, 2]\nat = [1, 2]").is_err());
        assert!(step("wheel = 1\nkeys = \"j\"").is_err());
    }

    #[test]
    fn reads_the_count_of_wait_log() {
        let scene = parse(
            "about = \"x\"\n\
             [[step]]\nwait_log = \"band placed\"\ncount = 2\n\
             [[step]]\nwait_log = \"opened\"",
        )
        .unwrap();
        assert_eq!(
            scene.steps[0],
            Step::WaitLog {
                text: "band placed".to_string(),
                count: 2,
                timeout_ms: DEFAULT_WAIT_LOG_MS
            }
        );
        assert_eq!(
            scene.steps[0].describe(),
            "wait_log \"band placed\" x2 (up to 5000 ms)"
        );
        assert!(matches!(&scene.steps[1], Step::WaitLog { count: 1, .. }));
        // 1 行のときは今までどおりの書き方
        assert_eq!(
            scene.steps[1].describe(),
            "wait_log \"opened\" (up to 5000 ms)"
        );
    }

    #[test]
    fn rejects_bad_counts() {
        let step = |body: &str| parse(&format!("about = \"x\"\n[[step]]\n{body}"));
        let zero = step("wait_log = \"a\"\ncount = 0").unwrap_err();
        assert!(zero.contains("`count` must be 1 or more"), "{zero}");
        // `wait_log` のほか（`log` も）には添えられない
        let on_log = step("log = \"a\"\ncount = 2").unwrap_err();
        assert!(on_log.contains("`count` goes with `wait_log`"), "{on_log}");
        assert!(step("keys = \"d\"\ncount = 2").is_err());
    }

    #[test]
    fn reads_keys_per_os() {
        let scene = parse(
            "about = \"x\"\n\
             [[step]]\nkeys = \"G<C-o>\"\n\
             [[step]]\nkeys.linux = \"<C-h>\"\nkeys.mac = \"<D-A-f>\"\n\
             [[step]]\nkeys = { mac = \"<D-s>\" }",
        )
        .unwrap();
        let keys = |index: usize| {
            match &scene.steps[index] {
                Step::Keys { keys, .. } => Some(keys.clone()),
                _ => None,
            }
            .unwrap()
        };
        // どの OS でも同じ
        assert_eq!(
            keys(0).for_os(Os::Linux).unwrap(),
            keys(0).for_os(Os::Mac).unwrap()
        );
        assert_eq!(scene.steps[0].describe(), "keys \"G<C-o>\"");
        // OS ごと（`D` は Cmd）
        assert_eq!(keys(1).for_os(Os::Linux).unwrap().source, "<C-h>");
        let mac = keys(1).for_os(Os::Mac).unwrap().clone();
        assert_eq!(mac.source, "<D-A-f>");
        assert_eq!(mac.strokes, crate::keys::parse("<D-A-f>").unwrap());
        assert_eq!(
            scene.steps[1].describe(),
            "keys linux=\"<C-h>\" mac=\"<D-A-f>\""
        );
        // 片方しかなければ、もう片方の OS では失敗（黙って飛ばさない）
        let missing = keys(2).for_os(Os::Linux).unwrap_err();
        assert!(missing.contains("keys.linux"), "{missing}");
        assert_eq!(keys(2).for_os(Os::Mac).unwrap().source, "<D-s>");
    }

    #[test]
    fn reads_click_targets() {
        let scene = parse(
            "about = \"x\"\n\
             [[step]]\nclick = \"status-bar.read-only\"\n\
             [[step]]\nclick = { on = \"editor\", line = 30 }\n\
             [[step]]\nclick = { on = \"table\", cell = \"b3\" }\n\
             [[step]]\nclick = [1, 2]\nbutton = \"right\"",
        )
        .unwrap();
        let targets: Vec<_> = scene
            .steps
            .iter()
            .filter_map(|step| match step {
                Step::Click { target, .. } => Some(target.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(
            targets,
            [
                Target::Named("status-bar.read-only".to_string()),
                Target::Line(30),
                Target::Cell("B3".to_string()),
                Target::At([1.0, 2.0]),
            ]
        );
        assert_eq!(
            scene.steps[0].describe(),
            "click Left \"status-bar.read-only\""
        );
        assert_eq!(scene.steps[1].describe(), "click Left editor line 30");
        assert_eq!(scene.steps[2].describe(), "click Left table cell B3");
        assert_eq!(scene.steps[3].describe(), "click Right at [1.0, 2.0]");
    }

    #[test]
    fn rejects_bad_click_targets() {
        let step = |body: &str| parse(&format!("about = \"x\"\n[[step]]\nclick = {body}"));
        // 名前は kebab-case の語を `.` で区切る
        for name in [
            "StatusBar",
            "status_bar",
            "status-bar.",
            ".a",
            "a..b",
            "a--b",
            "",
        ] {
            assert!(step(&format!("{name:?}")).is_err(), "{name}");
        }
        assert!(step("\"find-bar.replace-all\"").is_ok());
        // 行は 1 から、セルは英字と 0 で始まらない数字
        assert!(step("{ on = \"editor\", line = 0 }").is_err());
        assert!(step("{ on = \"table\", cell = \"B0\" }").is_err());
        assert!(step("{ on = \"table\", cell = \"3B\" }").is_err());
        assert!(step("{ on = \"table\", cell = \"B\" }").is_err());
        // 部品と添え字の組み合わせ・知らない項目
        assert!(step("{ on = \"table\", line = 3 }").is_err());
        assert!(step("{ on = \"editor\", cell = \"B3\" }").is_err());
        assert!(step("{ on = \"status-bar\" }").is_err());
        assert!(step("{ on = \"editor\", line = 3, column = 2 }").is_err());
    }

    #[test]
    fn reads_resize_and_copy() {
        let scene = parse(
            "about = \"x\"\n\
             [[step]]\nresize = [400, 600]\nafter = 800\n\
             [[step]]\ncopy = [\"work/changed.txt\", \"work/sample.txt\"]",
        )
        .unwrap();
        assert_eq!(
            scene.steps[0],
            Step::Resize {
                size: [400, 600],
                after_ms: 800
            }
        );
        assert_eq!(
            scene.steps[1],
            Step::Copy {
                from: "work/changed.txt".to_string(),
                to: "work/sample.txt".to_string(),
                after_ms: DEFAULT_AFTER_MS
            }
        );
        let step = |body: &str| parse(&format!("about = \"x\"\n[[step]]\n{body}"));
        assert!(step("resize = [0, 600]").is_err());
        assert!(step("copy = [\"/etc/passwd\", \"a\"]").is_err());
        assert!(step("copy = [\"a\", \"../a\"]").is_err());
        assert!(step("copy = [\"a\"]").is_err());
    }

    #[test]
    fn each_runner_refuses_the_steps_it_cannot_do() {
        let steps = parse(
            "about = \"x\"\n\
             [[step]]\nsway = \"exec true\"\n\
             [[step]]\nclick = [1, 2]\n\
             [[step]]\nclick = \"status-bar.key-guide\"\n\
             [[step]]\nresize = [400, 600]\n\
             [[step]]\ncopy = [\"a\", \"b\"]\n\
             [[step]]\nkeys = \"j\"",
        )
        .unwrap()
        .steps;
        let allowed = |runner: Runner| -> Vec<bool> {
            steps
                .iter()
                .map(|step| step.check_runner(runner).is_ok())
                .collect()
        };
        assert_eq!(
            allowed(Runner::InApp),
            [false, false, true, true, true, true]
        );
        assert_eq!(allowed(Runner::Os), [true, true, false, false, false, true]);
        let sway = steps[0].check_runner(Runner::InApp).unwrap_err();
        assert!(sway.contains("shot-os"), "{sway}");
    }

    #[test]
    fn rejects_bad_keys_per_os() {
        let step = |body: &str| parse(&format!("about = \"x\"\n[[step]]\n{body}"));
        // 知らない OS の名前・空の表
        assert!(step("keys.windows = \"<C-s>\"").is_err());
        assert!(step("keys = {}").is_err());
        // OS ごとのキーも読み取りの時点で確かめる
        let typo = step("keys.linux = \"<C-h>\"\nkeys.mac = \"<Spcae>\"").unwrap_err();
        assert!(typo.contains("step 1"), "{typo}");
    }

    #[test]
    fn shot_files_are_numbered_by_step() {
        assert_eq!(shot_file_name(3, "overview"), "03-overview.png");
        assert_eq!(shot_file_name(12, "a"), "12-a.png");
    }
}
