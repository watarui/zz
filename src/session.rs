//! タブの並びとスクラッチパッドの保存・復元（`session.json`）。
//!
//! 何を残すかは `zz-core` の [`Snapshot`] が決め、ここは JSON との相互変換と読み書きだけをする。
//! 列挙型は `Debug` の名前（`Utf8Bom` など）で書き、知らない名前はデフォルト値として読む（total）。
//! 言語は名前（`JSON` など）で書く。読むときに一覧にない名前（消した定義・昔の書き方）は、パスから決め直す。
//! テキストはスクラッチパッドと保存していないファイルだけ残し、保存済みのファイルは開き直す。

use std::borrow::Cow;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use zz_core::app::document::{Access, Changes, Location, Override, Snapshot, ViewOptions};
use zz_core::app::tabs::{DocumentId, Pin, Tab};
use zz_core::config::TabWidth;
use zz_core::encoding::{LineEnding, LineEndings, TextEncoding};
use zz_core::syntax::{Language, Languages};

use crate::i18n::tf;

const FILE_NAME: &str = "session.json";

/// 書き出す形式の版（形を変えたら上げる）
const VERSION: u32 = 1;

/// `session.json` の形。書き出すときはタブの本文とパスを借りたまま直列化する（写さない）
#[derive(Debug, Serialize, Deserialize)]
struct SessionFile<'a> {
    version: u32,
    selected: Option<String>,
    #[serde(borrow)]
    tabs: Vec<TabEntry<'a>>,
}

#[derive(Debug, Serialize, Deserialize)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "JSON の形そのもの。読み込んだあとは Snapshot の enum に直す"
)]
struct TabEntry<'a> {
    id: String,
    #[serde(default)]
    pinned: bool,
    path: Option<Cow<'a, Path>>,
    /// スクラッチパッドと保存していないファイルだけ
    #[serde(borrow)]
    text: Option<Cow<'a, str>>,
    #[serde(default)]
    cursor: usize,
    #[serde(default, borrow)]
    language: Cow<'a, str>,
    #[serde(default)]
    encoding: String,
    /// 新しく増えた改行の既定（CSV / TSV では行の区切り）
    #[serde(default)]
    line_ending: String,
    /// CSV / TSV のクォートしたセルの中の改行の既定（古いセッションにはない。ないときは `line_ending` と同じ）
    #[serde(default)]
    cell_line_ending: Option<String>,
    /// 改行コードが混在したファイルの記録を持っていたか（記録は残さず、戻すときにファイルを読んで作り直す）
    #[serde(default)]
    mixed_line_endings: bool,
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
    /// このタブだけのタブの幅（古いセッションにはない。範囲の外なら設定に従う）
    tab_width: Option<usize>,
}

/// 1 つのタブの保存する中身
#[derive(Debug, Clone, PartialEq)]
pub struct SavedTab {
    pub tab: Tab,
    pub snapshot: Snapshot,
    /// `None` なら保存済みのファイルなので開き直す。タブの版の写しを共有する（書き出しのたびに写さない）
    pub text: Option<Arc<str>>,
    pub cursor: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Session {
    pub tabs: Vec<SavedTab>,
    pub selected: Option<DocumentId>,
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

impl std::fmt::Display for Broken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.kept {
            Some(kept) => f.write_str(&tf!(
                "Cannot restore the previous session (kept as {}): {}",
                kept.display(),
                self.reason
            )),
            None => f.write_str(&tf!("Cannot restore the previous session: {}", self.reason)),
        }
    }
}

/// 保存しておいたセッションを読む。ないときは `Ok(None)`。
/// 読めなければ、次の書き出しで消えないように `session.json.broken` へ移して `Err` で知らせる
pub fn load() -> Result<Option<Session>, Broken> {
    let _span = crate::telemetry::span("session.load");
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
            log::warn!("cannot read {}: {error}", path.display());
            return Err(Broken {
                kept: None,
                reason: error.to_string(),
            });
        }
    };
    match read_json(&bytes, &crate::languages::current()) {
        Ok(session) => Ok(Some(session)),
        Err(error) => {
            log::warn!("cannot read {}: {error}", path.display());
            Err(Broken {
                kept: keep_broken(path),
                reason: error.to_string(),
            })
        }
    }
}

/// `session.json` の中身を読む（言語は `languages` から名前で探す）
fn read_json(bytes: &[u8], languages: &Languages) -> serde_json::Result<Session> {
    let file: SessionFile = serde_json::from_slice(bytes)?;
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
            log::warn!("kept the unreadable session as {}", kept.display());
            Some(kept)
        }
        Err(error) => {
            log::warn!("cannot keep the unreadable session: {error}");
            None
        }
    }
}

/// セッションを書き出す（書きかけのファイルを残さないよう、別名で書いてから置き換える）
pub fn save(session: &Session) -> std::io::Result<()> {
    let _span = crate::telemetry::span("session.save");
    match path() {
        Some(path) => save_to(&path, session),
        None => Ok(()),
    }
}

fn save_to(path: &Path, session: &Session) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    // 一時ファイルへ直に書く（JSON の文字列をメモリの上に作らない）
    crate::file::write_replacing_with(path, |out| write_json(out, session))
}

/// `session.json` の中身を書く。本文とパスは借りたまま直列化する（写さない）
fn write_json(out: &mut dyn std::io::Write, session: &Session) -> std::io::Result<()> {
    let file = SessionFile {
        version: VERSION,
        selected: session.selected.map(format_id),
        tabs: session.tabs.iter().map(to_entry).collect(),
    };
    serde_json::to_writer(out, &file).map_err(std::io::Error::other)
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

/// 行の区切りとセルの中の改行の既定。セルの中がない・知らない名前なら、行の区切りと同じ
fn line_endings(line: &str, in_cell: Option<&str>) -> LineEndings {
    let line = by_name(&LineEnding::ALL, line).unwrap_or(LineEnding::Lf);
    LineEndings {
        line,
        in_cell: in_cell
            .and_then(|name| by_name(&LineEnding::ALL, name))
            .unwrap_or(line),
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

/// 保存しておいた名前から言語を決める。
///
/// 一覧にある名前（大文字小文字は問わない）ならその言語。なければ（定義ファイルを消した、名前を変えた、
/// 昔の書き方だった）、ファイルならパスから決め直し、スクラッチパッドならプレーンテキスト
fn language_of(name: &str, path: Option<&Path>, languages: &Languages) -> Language {
    // 昔の書き方でのプレーンテキスト（利用者が選んでいたかもしれないので、パスから決め直さない）
    if name == "PlainText" {
        return languages.plain();
    }
    languages.by_name(name).unwrap_or_else(|| {
        path.map_or_else(
            || languages.plain(),
            |path| languages.detect_path(&path.to_string_lossy()),
        )
    })
}

fn from_entry(entry: TabEntry<'_>, languages: &Languages) -> Option<SavedTab> {
    let id = parse_id(&entry.id)?;
    let language = language_of(&entry.language, entry.path.as_deref(), languages);
    let location = match entry.path {
        Some(path) => Location::File(path.into_owned()),
        None => Location::Scratch,
    };
    // 保存済みのファイルを開き直すなら、テキストは要らない
    let snapshot = Snapshot {
        location,
        encoding: by_name(&TextEncoding::ALL, &entry.encoding).unwrap_or(TextEncoding::Utf8),
        line_endings: line_endings(&entry.line_ending, entry.cell_line_ending.as_deref()),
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
            wrap: to_override(entry.wrap),
            line_numbers: to_override(entry.line_numbers),
            invisibles: to_override(entry.invisibles),
            table: to_override(entry.table),
            tab_width: entry.tab_width.and_then(TabWidth::new),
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
        text: entry.text.as_deref().map(Arc::from),
        cursor: entry.cursor,
    })
}

fn to_entry(saved: &SavedTab) -> TabEntry<'_> {
    let snapshot = &saved.snapshot;
    TabEntry {
        id: format_id(saved.tab.id),
        pinned: saved.tab.pin == Pin::Pinned,
        path: match &snapshot.location {
            Location::Scratch => None,
            Location::File(path) => Some(Cow::Borrowed(path.as_path())),
        },
        text: saved.text.as_deref().map(Cow::Borrowed),
        cursor: saved.cursor,
        language: Cow::Borrowed(snapshot.language.name()),
        encoding: format!("{:?}", snapshot.encoding),
        line_ending: format!("{:?}", snapshot.line_endings.line),
        cell_line_ending: Some(format!("{:?}", snapshot.line_endings.in_cell)),
        mixed_line_endings: snapshot.mixed_line_endings,
        unsaved: snapshot.changes == Changes::Unsaved,
        read_only: snapshot.access == Access::ReadOnly,
        wrap: from_override(snapshot.options.wrap),
        line_numbers: from_override(snapshot.options.line_numbers),
        invisibles: from_override(snapshot.options.invisibles),
        table: from_override(snapshot.options.table),
        csv_header_line: snapshot.csv_header_line,
        tab_width: snapshot.options.tab_width.map(TabWidth::get),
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
                line_endings: LineEndings {
                    line: LineEnding::Crlf,
                    in_cell: LineEnding::Lf,
                },
                mixed_line_endings: true,
                language: Languages::builtin().by_name("CSV").unwrap(),
                changes: Changes::Unsaved,
                access: Access::ReadOnly,
                options: ViewOptions {
                    wrap: Override::Off,
                    line_numbers: Override::FollowConfig,
                    invisibles: Override::On,
                    table: Override::On,
                    tab_width: TabWidth::new(2),
                },
                csv_header_line: 3,
            },
            text: text.map(Arc::from),
            cursor: 7,
        }
    }

    mod round_trip {
        use proptest::prelude::*;
        use proptest::sample::select;

        use super::*;

        /// 組み込みの言語の一覧（例ごとに作ると遅いので 1 回だけ）
        static LANGUAGES: std::sync::LazyLock<Languages> =
            std::sync::LazyLock::new(Languages::builtin);

        fn override_value() -> impl Strategy<Value = Override> {
            select(vec![Override::FollowConfig, Override::On, Override::Off])
        }

        fn options() -> impl Strategy<Value = ViewOptions> {
            (
                override_value(),
                override_value(),
                override_value(),
                override_value(),
                proptest::option::of(1usize..=16),
            )
                .prop_map(|(wrap, line_numbers, invisibles, table, tab_width)| {
                    ViewOptions {
                        wrap,
                        line_numbers,
                        invisibles,
                        table,
                        tab_width: tab_width.and_then(TabWidth::new),
                    }
                })
        }

        fn snapshot() -> impl Strategy<Value = Snapshot> {
            let languages = LANGUAGES.all().to_vec();
            (
                proptest::option::of("/[a-zあ ._-]{1,8}(/[a-zあ ._-]{1,8}){0,3}"),
                select(TextEncoding::ALL.to_vec()),
                select(LineEnding::ALL.to_vec()),
                select(LineEnding::ALL.to_vec()),
                any::<bool>(),
                select(languages),
                any::<bool>(),
                any::<bool>(),
                options(),
                any::<usize>(),
            )
                .prop_map(
                    |(
                        path,
                        encoding,
                        line,
                        in_cell,
                        mixed_line_endings,
                        language,
                        unsaved,
                        read_only,
                        options,
                        csv_header_line,
                    )| Snapshot {
                        location: path.map_or(Location::Scratch, |path| {
                            Location::File(PathBuf::from(path))
                        }),
                        encoding,
                        line_endings: LineEndings { line, in_cell },
                        mixed_line_endings,
                        language,
                        changes: if unsaved {
                            Changes::Unsaved
                        } else {
                            Changes::Saved
                        },
                        access: if read_only {
                            Access::ReadOnly
                        } else {
                            Access::Editable
                        },
                        options,
                        csv_header_line,
                    },
                )
        }

        fn saved_tab() -> impl Strategy<Value = SavedTab> {
            (
                any::<u128>(),
                any::<bool>(),
                snapshot(),
                // 本文は改行・引用符・バックスラッシュ・制御文字・全角・絵文字を含む
                proptest::option::of("[a-z\n\r\t\"\\\\\u{0}\u{1b}あ😀 ]{0,40}"),
                any::<usize>(),
            )
                .prop_map(|(id, pinned, snapshot, text, cursor)| SavedTab {
                    tab: Tab {
                        id: DocumentId::new(id),
                        pin: if pinned { Pin::Pinned } else { Pin::Unpinned },
                    },
                    snapshot,
                    text: text.as_deref().map(Arc::from),
                    cursor,
                })
        }

        proptest! {
            /// セッションの形式は、書いて読むと元と同じになる（付帯情報・本文・カーソル・選んでいるタブ）
            #[test]
            fn a_written_session_reads_back_the_same(
                tabs in proptest::collection::vec(saved_tab(), 0..4),
                selected in proptest::option::of(any::<u128>()),
            ) {
                let session = Session {
                    tabs,
                    selected: selected.map(DocumentId::new),
                };
                let mut bytes = Vec::new();
                write_json(&mut bytes, &session).unwrap();
                let back = read_json(&bytes, &LANGUAGES).unwrap();
                prop_assert_eq!(back, session);
            }
        }
    }

    /// テストごとの空のフォルダ
    fn scratch_dir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("zz-session-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn written_session_is_read_back() {
        let dir = scratch_dir("round-trip");
        let path = dir.join(FILE_NAME);
        assert!(
            load_from(&path).unwrap().is_none(),
            "ないときは何も戻さない"
        );
        let session = Session {
            tabs: vec![saved(Location::Scratch, Some("memo"))],
            selected: Some(DocumentId::new(0xabc)),
        };
        save_to(&path, &session).unwrap();
        let back = load_from(&path).unwrap().unwrap();
        assert_eq!(back.selected, session.selected);
        assert_eq!(back.tabs.len(), 1);
        assert_eq!(back.tabs[0].text.as_deref(), Some("memo"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// 保存していない大きなタブを 3 つ持つセッションを、ファイルに書き出す時間を測る（落とさない）。
    /// `cargo test --release -p zz measure_session_save -- --ignored --nocapture`
    #[test]
    #[ignore = "測るだけ（手で動かす。release で）"]
    fn measure_session_save() {
        let line = "the quick brown fox jumps over the lazy dog 0123456789\n";
        let text = line.repeat(10 * 1024 * 1024 / line.len());
        let session = Session {
            tabs: (0..3)
                .map(|_| saved(Location::Scratch, Some(&text)))
                .collect(),
            selected: None,
        };
        let dir = scratch_dir("measure");
        let path = dir.join(FILE_NAME);
        for _ in 0..5 {
            let started = std::time::Instant::now();
            save_to(&path, &session).unwrap();
            eprintln!("save 3 x {} bytes: {:?}", text.len(), started.elapsed());
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn unreadable_session_is_kept_aside_and_reported() {
        let dir = scratch_dir("broken");
        let path = dir.join(FILE_NAME);
        std::fs::write(&path, "{\"version\":1,\"tabs\":[{\"id\":").unwrap();
        let broken = load_from(&path).err().unwrap();
        let kept = dir.join("session.json.broken");
        assert_eq!(broken.kept.as_deref(), Some(kept.as_path()));
        assert!(
            broken.to_string().contains("session.json.broken"),
            "{broken}"
        );
        // 中身はそのまま残り、次の書き出しで上書きされない
        assert_eq!(
            std::fs::read_to_string(&kept).unwrap(),
            "{\"version\":1,\"tabs\":[{\"id\":"
        );
        assert!(!path.exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn json_round_trip_preserves_session() {
        let original = saved(Location::File(PathBuf::from("/tmp/a.csv")), Some("a,b"));
        let json = serde_json::to_string(&to_entry(&original)).unwrap();
        let back = from_entry(serde_json::from_str(&json).unwrap(), &Languages::builtin()).unwrap();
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
        let back = from_entry(entry, &Languages::builtin()).unwrap();
        assert_eq!(back.snapshot.location, Location::Scratch);
        assert_eq!(back.snapshot.encoding, TextEncoding::Utf8);
        assert!(back.snapshot.language.is_plain());
        assert_eq!(back.tab.pin, Pin::Unpinned);
        assert_eq!(back.text.as_deref(), Some("x"));
        assert_eq!(back.snapshot.options.tab_width, None);
    }

    /// セルの中の改行の既定がない古いセッションは、行の区切りと同じ。混在の記録は持っていなかったことにする
    #[test]
    fn a_session_without_the_cell_line_ending_uses_the_line_ending() {
        let entry: TabEntry =
            serde_json::from_str(r#"{"id":"1","path":null,"text":"x","line_ending":"Crlf"}"#)
                .unwrap();
        let back = from_entry(entry, &Languages::builtin()).unwrap();
        assert_eq!(
            back.snapshot.line_endings,
            LineEndings::uniform(LineEnding::Crlf)
        );
        assert!(!back.snapshot.mixed_line_endings);
    }

    /// 手で書き換えたなどで範囲の外になったタブの幅は、設定に従う
    #[test]
    fn tab_width_out_of_range_follows_the_config() {
        let entry: TabEntry =
            serde_json::from_str(r#"{"id":"1","path":null,"text":"x","tab_width":0}"#).unwrap();
        let back = from_entry(entry, &Languages::builtin()).unwrap();
        assert_eq!(back.snapshot.options.tab_width, None);
    }

    #[test]
    fn tabs_with_unreadable_id_are_dropped() {
        let entry: TabEntry = serde_json::from_str(
            r#"{"id":"zz","path":null,"text":null,"wrap":null,"line_numbers":null,"invisibles":null}"#,
        )
        .unwrap();
        assert!(from_entry(entry, &Languages::builtin()).is_none());
    }

    #[test]
    fn language_is_restored_by_name_or_detected_again_from_path() {
        let languages = Languages::builtin();
        let name = |saved: &str, path: Option<&str>| {
            language_of(saved, path.map(Path::new), &languages)
                .name()
                .to_string()
        };
        assert_eq!(name("JSON", Some("/tmp/a.txt")), "JSON", "選んだ言語を保つ");
        // 昔の書き方（大文字小文字が違うだけのものは、そのまま見つかる）
        assert_eq!(name("Csv", None), "CSV");
        assert_eq!(name("TypeScript", None), "TypeScript");
        assert!(languages.by_name("PlainText").is_none());
        assert_eq!(
            name("PlainText", Some("/tmp/a.json")),
            languages.plain().name()
        );
        // 見つからない名前は、パスから決め直す
        assert_eq!(name("Conf", Some("/etc/my.cnf")), "Config");
        assert_eq!(name("Gone", Some("/tmp/a.json")), "JSON");
        assert_eq!(name("Gone", None), languages.plain().name());
        assert_eq!(name("", None), languages.plain().name());
    }
}
