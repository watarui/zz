//! タブの並びとスクラッチパッドの保存・復元（`session.json`）。
//!
//! 何を残すかは `zz-core` の [`Snapshot`] が決め、ここは JSON との相互変換と読み書きだけをする。
//! 列挙型は `Debug` の名前（`Utf8Bom` など）で書き、知らない名前はデフォルト値として読む（total）。
//! テキストはスクラッチパッドと保存していないファイルだけ残し、保存済みのファイルは開き直す。

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use zz_core::app::document::{Access, Changes, Location, Override, Snapshot, ViewOptions};
use zz_core::app::tabs::{DocumentId, Pin, Tab};
use zz_core::encoding::{LineEnding, TextEncoding};
use zz_core::syntax::SyntaxLanguage;

const FILE_NAME: &str = "session.json";

/// 書き出す形式の版（形を変えたら上げる）
const VERSION: u32 = 1;

#[derive(Debug, Serialize, Deserialize)]
struct SessionFile {
    version: u32,
    selected: Option<String>,
    tabs: Vec<TabEntry>,
}

#[derive(Debug, Serialize, Deserialize)]
struct TabEntry {
    id: String,
    #[serde(default)]
    pinned: bool,
    path: Option<PathBuf>,
    /// スクラッチパッドと保存していないファイルだけ
    text: Option<String>,
    #[serde(default)]
    cursor: usize,
    #[serde(default)]
    language: String,
    #[serde(default)]
    encoding: String,
    #[serde(default)]
    line_ending: String,
    #[serde(default)]
    unsaved: bool,
    #[serde(default)]
    read_only: bool,
    wrap: Option<bool>,
    line_numbers: Option<bool>,
    invisibles: Option<bool>,
    /// CSV / TSV を表で見せるか（古いセッションにはない）
    table: Option<bool>,
    #[serde(default)]
    csv_header_line: usize,
}

/// 1 つのタブの保存する中身
pub struct SavedTab {
    pub tab: Tab,
    pub snapshot: Snapshot,
    /// `None` なら保存済みのファイルなので開き直す
    pub text: Option<String>,
    pub cursor: usize,
}

pub struct Session {
    pub tabs: Vec<SavedTab>,
    pub selected: Option<DocumentId>,
}

fn path() -> Option<PathBuf> {
    crate::paths::data_dir().map(|dir| dir.join(FILE_NAME))
}

/// 保存しておいたセッションを読む。ない・読めないときは `None`
pub fn load() -> Option<Session> {
    let _span = crate::telemetry::span("session.load");
    let text = std::fs::read_to_string(path()?).ok()?;
    let file: SessionFile = match serde_json::from_str(&text) {
        Ok(file) => file,
        Err(error) => {
            eprintln!("{FILE_NAME} を読めません: {error}");
            return None;
        }
    };
    Some(Session {
        selected: file.selected.as_deref().and_then(parse_id),
        tabs: file.tabs.into_iter().filter_map(from_entry).collect(),
    })
}

/// セッションを書き出す（書きかけのファイルを残さないよう、別名で書いてから置き換える）
pub fn save(session: &Session) -> std::io::Result<()> {
    let _span = crate::telemetry::span("session.save");
    let Some(path) = path() else {
        return Ok(());
    };
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let file = SessionFile {
        version: VERSION,
        selected: session.selected.map(format_id),
        tabs: session.tabs.iter().map(to_entry).collect(),
    };
    let json = serde_json::to_string(&file).map_err(std::io::Error::other)?;
    write_atomically(&path, json.as_bytes())
}

fn write_atomically(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let temporary = path.with_extension("json.tmp");
    std::fs::write(&temporary, bytes)?;
    std::fs::rename(&temporary, path)
}

fn format_id(id: DocumentId) -> String {
    format!("{:x}", id.get())
}

fn parse_id(text: &str) -> Option<DocumentId> {
    u128::from_str_radix(text, 16).ok().map(DocumentId::new)
}

/// 列挙型を `Debug` の名前で探す
fn by_name<T: Copy + std::fmt::Debug>(all: &[T], name: &str) -> Option<T> {
    all.iter()
        .copied()
        .find(|value| format!("{value:?}") == name)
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

fn from_entry(entry: TabEntry) -> Option<SavedTab> {
    let id = parse_id(&entry.id)?;
    let location = match entry.path {
        Some(path) => Location::File(path),
        None => Location::Scratch,
    };
    // 保存済みのファイルを開き直すなら、テキストは要らない
    let snapshot = Snapshot {
        location,
        encoding: by_name(&TextEncoding::ALL, &entry.encoding).unwrap_or(TextEncoding::Utf8),
        line_ending: by_name(&LineEnding::ALL, &entry.line_ending).unwrap_or(LineEnding::Lf),
        language: by_name(&SyntaxLanguage::ALL, &entry.language).unwrap_or_default(),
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
            wrap: to_override(entry.wrap),
            line_numbers: to_override(entry.line_numbers),
            invisibles: to_override(entry.invisibles),
            table: to_override(entry.table),
        },
        csv_header_line: entry.csv_header_line,
    };
    Some(SavedTab {
        tab: Tab {
            id,
            pin: if entry.pinned {
                Pin::Pinned
            } else {
                Pin::Unpinned
            },
        },
        snapshot,
        text: entry.text,
        cursor: entry.cursor,
    })
}

fn to_entry(saved: &SavedTab) -> TabEntry {
    let snapshot = &saved.snapshot;
    TabEntry {
        id: format_id(saved.tab.id),
        pinned: saved.tab.pin == Pin::Pinned,
        path: match &snapshot.location {
            Location::Scratch => None,
            Location::File(path) => Some(path.clone()),
        },
        text: saved.text.clone(),
        cursor: saved.cursor,
        language: format!("{:?}", snapshot.language),
        encoding: format!("{:?}", snapshot.encoding),
        line_ending: format!("{:?}", snapshot.line_ending),
        unsaved: snapshot.changes == Changes::Unsaved,
        read_only: snapshot.access == Access::ReadOnly,
        wrap: from_override(snapshot.options.wrap),
        line_numbers: from_override(snapshot.options.line_numbers),
        invisibles: from_override(snapshot.options.invisibles),
        table: from_override(snapshot.options.table),
        csv_header_line: snapshot.csv_header_line,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn saved(location: Location, text: Option<&str>) -> SavedTab {
        SavedTab {
            tab: Tab {
                id: DocumentId::new(0xabc),
                pin: Pin::Pinned,
            },
            snapshot: Snapshot {
                location,
                encoding: TextEncoding::ShiftJis,
                line_ending: LineEnding::Crlf,
                language: SyntaxLanguage::Csv,
                changes: Changes::Unsaved,
                access: Access::ReadOnly,
                options: ViewOptions {
                    wrap: Override::Off,
                    line_numbers: Override::FollowConfig,
                    invisibles: Override::On,
                    table: Override::On,
                },
                csv_header_line: 3,
            },
            text: text.map(str::to_string),
            cursor: 7,
        }
    }

    #[test]
    fn json_round_trip_preserves_session() {
        let original = saved(Location::File(PathBuf::from("/tmp/a.csv")), Some("a,b"));
        let json = serde_json::to_string(&to_entry(&original)).unwrap();
        let back = from_entry(serde_json::from_str(&json).unwrap()).unwrap();
        assert_eq!(back.tab, original.tab);
        assert_eq!(back.snapshot, original.snapshot);
        assert_eq!(back.text, original.text);
        assert_eq!(back.cursor, 7);
    }

    #[test]
    fn missing_or_unknown_values_fall_back_to_default() {
        let entry: TabEntry =
            serde_json::from_str(r#"{"id":"1","path":null,"text":"x","encoding":"Latin1","wrap":null,"line_numbers":null,"invisibles":null}"#)
                .unwrap();
        let back = from_entry(entry).unwrap();
        assert_eq!(back.snapshot.location, Location::Scratch);
        assert_eq!(back.snapshot.encoding, TextEncoding::Utf8);
        assert_eq!(back.snapshot.language, SyntaxLanguage::PlainText);
        assert_eq!(back.tab.pin, Pin::Unpinned);
        assert_eq!(back.text.as_deref(), Some("x"));
    }

    #[test]
    fn tabs_with_unreadable_id_are_dropped() {
        let entry: TabEntry = serde_json::from_str(
            r#"{"id":"zz","path":null,"text":null,"wrap":null,"line_numbers":null,"invisibles":null}"#,
        )
        .unwrap();
        assert!(from_entry(entry).is_none());
    }
}
