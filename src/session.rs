//! タブの並びと無題のタブの保存・復元（`session.json`）。
//!
//! 何を残すかは `zz-core` の [`Snapshot`] が決め、ここは JSON との相互変換と読み書きだけをする。
//! 書くのは zz だけなので、読むのも今の形だけ（欠けた項目を既定値で埋めない。版が違うものも読まない。
//! 読めなければ壊れたものとして退避する）。
//! 列挙型は `Debug` の名前（`Utf8Bom` など）で書き、知らない名前はデフォルト値として読む（total）。
//! 言語は名前（`JSON` など）で書く。読むときに一覧にない名前（消した・名前を変えた定義）は、パスから決め直す。
//! テキストは無題のタブと保存していないファイルだけ残し、保存済みのファイルは開き直す。
//! 画面を作ってあるタブの本文は、エディタコンポーネントの Rope のまま受け取り（[`SessionText::Live`]）、
//! 書くときに塊ごとに JSON へ流す（全文の文字列を作らない）。
//! ファイルのタブは、読んだとき・保存したときのディスクの印も残す（保存していない変更を残したタブが、閉じている
//! 間にほかで書き換えられたことに次の起動で気づくため）。

use std::borrow::Cow;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, UNIX_EPOCH};

use gpui_kit::base::input::Rope;
use serde::{Deserialize, Serialize, Serializer};
use zz_core::app::document::{
    Access, Changes, DiskStamp, Location, Override, Snapshot, ViewOptions,
};
use zz_core::app::tabs::{Pin, Tab, TabId};
use zz_core::config::TabWidth;
use zz_core::encoding::{DefaultLineEndings, LineEnding, TextEncoding};
use zz_core::i18n::Message;
use zz_core::sheet::Delimiter;
use zz_core::syntax::{Language, Languages};

const FILE_NAME: &str = "session.json";

/// 書き出す形式の版（形を変えたら上げる。読むのはこの版だけ）
const VERSION: u32 = 5;

/// `session.json` の形。書き出すときはタブの本文とパスを借りたまま直列化する（写さない）。
/// `T` は本文の項目の型で、書くときは [`&SessionText`](SessionText)（塊ごとに流す）、読むときは `String`
#[derive(Debug, Serialize, Deserialize)]
struct SessionFile<'a, T> {
    version: u32,
    selected: Option<String>,
    #[serde(borrow)]
    tabs: Vec<TabEntry<'a, T>>,
}

#[derive(Debug, Serialize, Deserialize)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "JSON の形そのもの。読み込んだあとは Snapshot の enum に直す"
)]
struct TabEntry<'a, T> {
    id: String,
    pinned: bool,
    path: Option<Cow<'a, Path>>,
    /// 無題のタブと保存していないファイルだけ
    text: Option<T>,
    cursor: usize,
    #[serde(borrow)]
    language: Cow<'a, str>,
    encoding: String,
    /// 新しく増えた改行の既定（CSV / TSV では行の区切り）
    line_ending: String,
    /// CSV / TSV のクォートしたセルの中の改行の既定
    cell_line_ending: String,
    /// セルの中の改行を見分ける区切り文字（`Comma` / `Tab`。読み込んだときの言語のもの。見分けないなら `None`）
    cell_delimiter: String,
    /// 改行コードが混在したファイルの記録を持っていたか（記録は残さず、戻すときにファイルを読んで作り直す）
    mixed_line_endings: bool,
    unsaved: bool,
    read_only: bool,
    soft_wrap: Option<bool>,
    line_numbers: Option<bool>,
    invisibles: Option<bool>,
    /// CSV / TSV を表で見せるか
    table: Option<bool>,
    /// Markdown をプレビューで見せるか
    preview: Option<bool>,
    /// CSV / TSV の見出しにする行（0 始まり）。見出しなしなら `None`
    header_row: Option<usize>,
    /// CSV / TSV の表で左から固定する列の数。固定しないなら `None`
    frozen_columns: Option<usize>,
    /// このタブだけのタブの幅（範囲の外なら設定に従う）
    tab_width: Option<usize>,
    /// 読んだとき・保存したときのディスクの印（分からない・表せない時刻なら `None`。確かめない）
    disk: Option<StampEntry>,
}

/// ディスクの印（更新時刻は 1970 年からの秒とナノ秒）
#[derive(Debug, Serialize, Deserialize)]
struct StampEntry {
    seconds: u64,
    nanos: u32,
    len: u64,
    /// ファイルの番号（分からなければ `None`）
    inode: Option<u64>,
}

/// 1 つのタブの保存する中身
#[derive(Debug, Clone, PartialEq)]
pub struct SessionTab {
    pub tab: Tab,
    pub snapshot: Snapshot,
    /// `None` なら保存済みのファイルなので開き直す
    pub text: Option<SessionText>,
    pub cursor: usize,
}

/// 残すタブの本文。
///
/// 画面を作ってあるタブは、エディタコンポーネントの Rope をそのまま持つ（clone は O(1) で中身を共有し、
/// Send + Sync なので裏のスレッドへ渡せる）。書き出しのたびに画面のスレッドで全文を写さないため。
/// 書くときは塊ごとに JSON へ流すので、裏のスレッドでも全文の文字列を作らない。
/// `session.json` から読んだ本文（まだ画面を作っていないタブ）は、読んだ文字列のまま持つ
#[derive(Debug, Clone)]
pub enum SessionText {
    /// 画面を作ってあるタブの、書き出すときの本文
    Live(Rope),
    /// `session.json` から読んだ本文
    Stored(Arc<str>),
}

impl SessionText {
    /// 空か（どちらも写さずに答える）
    pub fn is_empty(&self) -> bool {
        match self {
            Self::Live(rope) => rope.len() == 0,
            Self::Stored(text) => text.is_empty(),
        }
    }

    /// 全文の文字列（戻すとき・まだ画面を作っていないタブの本文を読むときに使う）。読んだ本文はそのまま貸し、
    /// 画面の本文（Rope）は写す。アプリで戻すのは `session.json` から読んだ本文だけなので、写すのは
    /// 書き出したものをそのまま戻すテストだけ
    pub fn whole(&self) -> Arc<str> {
        match self {
            Self::Live(rope) => {
                let mut text = String::with_capacity(rope.len());
                for chunk in rope.chunks() {
                    text.push_str(chunk);
                }
                Arc::from(text)
            }
            Self::Stored(text) => text.clone(),
        }
    }
}

/// 中身が同じなら等しい（持ち方は問わない）
impl PartialEq for SessionText {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Live(a), Self::Live(b)) => a == b,
            (Self::Stored(a), Self::Stored(b)) => a == b,
            (Self::Live(rope), Self::Stored(text)) | (Self::Stored(text), Self::Live(rope)) => {
                *rope == **text
            }
        }
    }
}

impl From<&str> for SessionText {
    fn from(text: &str) -> Self {
        Self::Stored(Arc::from(text))
    }
}

/// JSON の文字列として書く。Rope の `Display` は塊ごとに書くので、`collect_str` に渡すと `serde_json` が
/// 塊ごとにエスケープして書く（全文の文字列を作らない）
impl Serialize for SessionText {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Live(rope) => serializer.collect_str(rope),
            Self::Stored(text) => serializer.serialize_str(text),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Session {
    pub tabs: Vec<SessionTab>,
    pub selected: Option<TabId>,
}

fn path() -> Option<PathBuf> {
    crate::paths::data_dir().map(|dir| dir.join(FILE_NAME))
}

/// 読めなかった `session.json`。前回のタブは戻せないが、中身は別の名前で残して知らせる
#[derive(Debug)]
pub struct Broken {
    /// 中身を移して残した場所（移せなかったら `None`）
    kept: Option<PathBuf>,
    reason: String,
}

impl Broken {
    /// 知らせる文。残したファイルは名前だけにする（フォルダまで書くと長くて、ステータスバーで切れる。
    /// 場所は移したときにログに書いてある）
    fn message(&self) -> Message {
        match &self.kept {
            Some(kept) => zz_core::message!(
                "Cannot restore the previous session (kept as {}): {}",
                Path::new(kept.file_name().unwrap_or(kept.as_os_str())).display(),
                self.reason
            ),
            None => zz_core::message!("Cannot restore the previous session: {}", self.reason),
        }
    }
}

/// 今の言語の文
impl std::fmt::Display for Broken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&crate::i18n::render(&self.message()))
    }
}

/// 保存しておいたセッションを読む。ないときは `Ok(None)`。
/// 読めなければ、次の書き出しで消えないように `session.json.broken` へ移して `Err` で知らせる
pub fn load() -> Result<Option<Session>, Broken> {
    let _span = crate::instrument::span("session.load");
    match path() {
        Some(path) => load_from(&path),
        None => Ok(None),
    }
}

fn load_from(path: &Path) -> Result<Option<Session>, Broken> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => {
            log::warn!("cannot read {}: {error}", crate::logger::name_of(path));
            return Err(Broken {
                kept: None,
                reason: error.to_string(),
            });
        }
    };
    match read_json(&bytes, &crate::languages::current()) {
        Ok(session) => Ok(Some(session)),
        Err(error) => {
            log::warn!("cannot read {}: {error}", crate::logger::name_of(path));
            Err(Broken {
                kept: keep_broken(path),
                reason: error.to_string(),
            })
        }
    }
}

/// `session.json` の中身が読めなかった理由
#[derive(Debug)]
enum ReadError {
    /// JSON として読めない・項目が欠けている
    Json(serde_json::Error),
    /// 版が今のもの（[`VERSION`]）と違う（書いてあった版）
    Version(u32),
}

impl std::fmt::Display for ReadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Json(error) => error.fmt(f),
            Self::Version(found) => write!(f, "version {found} (this zz reads {VERSION})"),
        }
    }
}

/// `session.json` の中身を読む（言語は `languages` から名前で探す）。
/// 版が今のものと違えば読まない（古い形・新しい形を救わない）
fn read_json(bytes: &[u8], languages: &Languages) -> Result<Session, ReadError> {
    let file: SessionFile<String> = serde_json::from_slice(bytes).map_err(ReadError::Json)?;
    if file.version != VERSION {
        return Err(ReadError::Version(file.version));
    }
    Ok(Session {
        selected: file.selected.as_deref().and_then(parse_id),
        tabs: file
            .tabs
            .into_iter()
            .filter_map(|entry| from_entry(entry, languages))
            .collect(),
    })
}

/// 読めなかったファイルを隣の `….broken` に移す（前に移したものがあれば置き換える）
fn keep_broken(path: &Path) -> Option<PathBuf> {
    let mut name = path.file_name()?.to_os_string();
    name.push(".broken");
    let kept = path.with_file_name(name);
    match std::fs::rename(path, &kept) {
        Ok(()) => {
            log::warn!(
                "kept the unreadable session as {}",
                crate::logger::name_of(&kept)
            );
            Some(kept)
        }
        Err(error) => {
            log::warn!("cannot keep the unreadable session: {error}");
            None
        }
    }
}

/// セッションを書き出す（書きかけのファイルを残さないよう、別名で書いてから置き換える）
pub fn persist(session: &Session) -> std::io::Result<()> {
    let _span = crate::instrument::span("session.persist");
    match path() {
        Some(path) => persist_to(&path, session),
        None => Ok(()),
    }
}

fn persist_to(path: &Path, session: &Session) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    // 一時ファイルへ直に書く（JSON の文字列をメモリの上に作らない）
    crate::file::write_replacing_with(path, |out| write_json(out, session))
}

/// `session.json` の中身を書く。本文とパスは借りたまま直列化する（写さない。Rope の本文は塊ごとに流す）
fn write_json(out: &mut dyn std::io::Write, session: &Session) -> std::io::Result<()> {
    let file = SessionFile::<&SessionText> {
        version: VERSION,
        selected: session.selected.map(format_id),
        tabs: session.tabs.iter().map(to_entry).collect(),
    };
    serde_json::to_writer(out, &file).map_err(std::io::Error::other)
}

fn format_id(id: TabId) -> String {
    format!("{:x}", id.get())
}

fn parse_id(text: &str) -> Option<TabId> {
    u128::from_str_radix(text, 16).ok().map(TabId::new)
}

/// 列挙型を `Debug` の名前で探す
fn by_name<T: Copy + std::fmt::Debug>(all: &[T], name: &str) -> Option<T> {
    all.iter()
        .copied()
        .find(|value| format!("{value:?}") == name)
}

/// 行の区切りとセルの中の改行の既定。セルの中が知らない名前なら、行の区切りと同じ
fn line_endings(line: &str, in_cell: &str) -> DefaultLineEndings {
    let line = by_name(&LineEnding::ALL, line).unwrap_or(LineEnding::Lf);
    DefaultLineEndings {
        line,
        in_cell: by_name(&LineEnding::ALL, in_cell).unwrap_or(line),
    }
}

fn to_override(value: Option<bool>) -> Override {
    match value {
        None => Override::FollowConfig,
        Some(true) => Override::On,
        Some(false) => Override::Off,
    }
}

fn from_override(value: Override) -> Option<bool> {
    match value {
        Override::FollowConfig => None,
        Override::On => Some(true),
        Override::Off => Some(false),
    }
}

/// 書き出す印。1970 年より前の時刻は表せないので残さない（次の起動では確かめない）
fn to_stamp_entry(stamp: DiskStamp) -> Option<StampEntry> {
    let since = stamp.modified.duration_since(UNIX_EPOCH).ok()?;
    Some(StampEntry {
        seconds: since.as_secs(),
        nanos: since.subsec_nanos(),
        len: stamp.len,
        inode: stamp.inode,
    })
}

/// 読んだ印。表せない時刻（手で書き換えたなど）なら `None`（確かめない）
fn from_stamp_entry(entry: &StampEntry) -> Option<DiskStamp> {
    let since = Duration::from_secs(entry.seconds)
        .checked_add(Duration::from_nanos(u64::from(entry.nanos)))?;
    Some(DiskStamp {
        modified: UNIX_EPOCH.checked_add(since)?,
        len: entry.len,
        inode: entry.inode,
    })
}

/// 保存しておいた名前から言語を決める。
///
/// 一覧にある名前（大文字小文字は問わない）ならその言語。なければ（定義ファイルを消した、名前を変えた）、
/// ファイルならパスから決め直し、無題のタブならプレーンテキスト
fn language_of(name: &str, path: Option<&Path>, languages: &Languages) -> Language {
    languages.by_name(name).unwrap_or_else(|| {
        path.map_or_else(
            || languages.plain(),
            |path| languages.detect_path(&path.to_string_lossy()),
        )
    })
}

fn from_entry(entry: TabEntry<'_, String>, languages: &Languages) -> Option<SessionTab> {
    let id = parse_id(&entry.id)?;
    let language = language_of(&entry.language, entry.path.as_deref(), languages);
    let location = match entry.path {
        Some(path) => Location::File(path.into_owned()),
        None => Location::Untitled,
    };
    // 保存済みのファイルを開き直すなら、テキストは要らない
    let snapshot = Snapshot {
        location,
        encoding: by_name(&TextEncoding::ALL, &entry.encoding).unwrap_or(TextEncoding::Utf8),
        line_endings: line_endings(&entry.line_ending, &entry.cell_line_ending),
        cell_delimiter: by_name(&Delimiter::ALL, &entry.cell_delimiter),
        mixed_line_endings: entry.mixed_line_endings,
        language,
        changes: if entry.unsaved {
            Changes::Unsaved
        } else {
            Changes::Saved
        },
        access: if entry.read_only {
            Access::ReadOnly
        } else {
            Access::Editable
        },
        options: ViewOptions {
            soft_wrap: to_override(entry.soft_wrap),
            line_numbers: to_override(entry.line_numbers),
            invisibles: to_override(entry.invisibles),
            table: to_override(entry.table),
            preview: to_override(entry.preview),
            tab_width: entry.tab_width.and_then(TabWidth::new),
        },
        header_row: entry.header_row,
        disk: entry.disk.as_ref().and_then(from_stamp_entry),
        frozen_columns: entry.frozen_columns.unwrap_or(0),
    };
    Some(SessionTab {
        tab: Tab {
            id,
            pin: if entry.pinned {
                Pin::Pinned
            } else {
                Pin::Unpinned
            },
        },
        snapshot,
        text: entry.text.map(|text| SessionText::Stored(Arc::from(text))),
        cursor: entry.cursor,
    })
}

fn to_entry(session_tab: &SessionTab) -> TabEntry<'_, &SessionText> {
    let snapshot = &session_tab.snapshot;
    TabEntry {
        id: format_id(session_tab.tab.id),
        pinned: session_tab.tab.pin == Pin::Pinned,
        path: snapshot.location.path().map(Cow::Borrowed),
        text: session_tab.text.as_ref(),
        cursor: session_tab.cursor,
        language: Cow::Borrowed(snapshot.language.name()),
        encoding: format!("{:?}", snapshot.encoding),
        line_ending: format!("{:?}", snapshot.line_endings.line),
        cell_line_ending: format!("{:?}", snapshot.line_endings.in_cell),
        cell_delimiter: snapshot
            .cell_delimiter
            .map_or_else(|| "None".to_string(), |delimiter| format!("{delimiter:?}")),
        mixed_line_endings: snapshot.mixed_line_endings,
        unsaved: snapshot.changes == Changes::Unsaved,
        read_only: snapshot.access == Access::ReadOnly,
        soft_wrap: from_override(snapshot.options.soft_wrap),
        line_numbers: from_override(snapshot.options.line_numbers),
        invisibles: from_override(snapshot.options.invisibles),
        table: from_override(snapshot.options.table),
        preview: from_override(snapshot.options.preview),
        header_row: snapshot.header_row,
        frozen_columns: (snapshot.frozen_columns > 0).then_some(snapshot.frozen_columns),
        tab_width: snapshot.options.tab_width.map(TabWidth::get),
        disk: snapshot.disk.and_then(to_stamp_entry),
    }
}

#[cfg(test)]
mod tests;
