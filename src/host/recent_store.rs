//! 最近使ったものの一覧の保存・復元（データフォルダの JSON。どちらも新しい順の配列）。
//! - 最近使ったファイル: `recent.json`（パスの配列）
//! - パレットで最近使ったコマンド: `recent_commands.json`（コマンドの表の ID の配列）
//! - すべてを検索で打った文字と選んだ候補: `palette_choices.json`（`{"typed": "sav", "command": "file.save"}` の形の
//!   配列。候補は `command`（表の ID）・`item`（値で増える項目の名前）・`file`（パス）のどれか 1 つ）
//!
//! 並びのきまり（重複なし・上限）は `zz-core` の [`RecentFiles`]・[`RecentCommands`]・[`PaletteChoices`] が持つ。

#![expect(
    clippy::disallowed_methods,
    reason = "I/O 層: 最近使ったファイルとコマンドを読み書きする"
)]

use std::path::{Path, PathBuf};

use serde::de::DeserializeOwned;
use zz_core::app::palette_choices::{Choice, PaletteChoices};
use zz_core::app::recent_commands::RecentCommands;
use zz_core::app::recent_files::RecentFiles;
use zz_core::command::CommandId;

pub(super) const FILE_NAME: &str = "recent.json";
pub(super) const COMMANDS_FILE_NAME: &str = "recent_commands.json";
pub(super) const CHOICES_FILE_NAME: &str = "palette_choices.json";

/// `palette_choices.json` の 1 組
#[derive(Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct SavedChoice {
    typed: String,
    #[serde(flatten)]
    choice: SavedTarget,
}

/// 選んだ候補の書き方（JSON の鍵の名前で種類を分ける）
#[derive(Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
enum SavedTarget {
    Command(String),
    Item(String),
    File(PathBuf),
}

fn path(name: &str) -> Option<PathBuf> {
    crate::paths::data_dir().map(|dir| dir.join(name))
}

/// 読む。ないときは空の一覧。読めなければ、ログに残して空の一覧
/// （次の書き出しで置き換わるが、一覧は開き直せば戻るので退避まではしない）
pub fn load(limit: usize) -> RecentFiles {
    RecentFiles::from_saved(load_list(FILE_NAME), limit)
}

/// 最近使ったコマンドを読む。ないとき・読めないときは、[`load`] と同じく空の一覧
/// （使い直せば戻るので退避まではしない）
pub fn load_commands() -> RecentCommands {
    commands_from(&load_list(COMMANDS_FILE_NAME))
}

/// 読んだ ID の並びから作る。コマンドの ID でないもの（手で書き換えたものなど）は読み飛ばす
fn commands_from(ids: &[String]) -> RecentCommands {
    RecentCommands::from_saved(ids.iter().filter_map(|id| CommandId::parse(id)))
}

/// すべてを検索で打った文字と選んだ候補を読む。ないとき・読めないときは、[`load`] と同じく空
/// （選び直せば戻るので退避まではしない）
pub fn load_choices() -> PaletteChoices {
    choices_from(load_list(CHOICES_FILE_NAME))
}

/// 読んだ組から作る。コマンドの ID でないもの（手で書き換えたものなど）は読み飛ばす
fn choices_from(saved: Vec<SavedChoice>) -> PaletteChoices {
    PaletteChoices::from_saved(saved.into_iter().filter_map(|saved| {
        let choice = match saved.choice {
            SavedTarget::Command(id) => Choice::Command(CommandId::parse(&id)?),
            SavedTarget::Item(name) => Choice::Item(name),
            SavedTarget::File(path) => Choice::File(path),
        };
        Some((saved.typed, choice))
    }))
}

/// データフォルダの `name` の配列を読む。ないとき・読めないときは空（読めなければログに残す）
fn load_list<T: DeserializeOwned>(name: &str) -> Vec<T> {
    path(name).map_or_else(Vec::new, |path| match read(&path) {
        Ok(items) => items,
        Err(error) => {
            log_read_failed(&path, &error);
            Vec::new()
        }
    })
}

/// 一覧を読めなかったわけ
#[derive(Debug)]
enum ReadError {
    /// 読めない（OS のエラー）
    Io(std::io::Error),
    /// JSON として読めない・文字列の配列でない（誤りの文は、誤った所の値（パスなど）を引くことがある）
    Json(serde_json::Error),
}

/// 読めなかったことを書く: `warn` の行には種類と、JSON なら行・列だけ（`reason=syntax line=1 column=12`）。
/// JSON の誤りの文（パスを引くことがある）は `trace` の行にだけ書く
fn log_read_failed(path: &Path, error: &ReadError) {
    let name = crate::logger::file_value(path);
    match error {
        ReadError::Io(error) => log::warn!(
            "recent.read_failed name={name} reason=io error={}",
            crate::logger::value(error)
        ),
        ReadError::Json(error) => {
            log::warn!(
                "recent.read_failed name={name} reason={}",
                crate::logger::json_error(error)
            );
            log::trace!(
                "recent.read_failed name={name} error={}",
                crate::logger::value(error)
            );
        }
    }
}

/// 一覧を読む。ないときは空。壊れていれば理由
fn read<T: DeserializeOwned>(path: &Path) -> Result<Vec<T>, ReadError> {
    match std::fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(ReadError::Json),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(error) => Err(ReadError::Io(error)),
    }
}

/// 書き出す（書きかけのファイルを残さないよう、別名で書いてから置き換える）
pub fn save(recent: &RecentFiles) -> std::io::Result<()> {
    save_list(FILE_NAME, recent.paths())
}

/// 最近使ったコマンドを書き出す
pub fn save_commands(recent: &RecentCommands) -> std::io::Result<()> {
    let ids: Vec<&str> = recent.ids().iter().map(|id| id.as_str()).collect();
    save_list(COMMANDS_FILE_NAME, &ids)
}

/// すべてを検索で打った文字と選んだ候補を書き出す
pub fn save_choices(choices: &PaletteChoices) -> std::io::Result<()> {
    save_list(CHOICES_FILE_NAME, &saved_choices(choices))
}

fn saved_choices(choices: &PaletteChoices) -> Vec<SavedChoice> {
    choices
        .pairs()
        .iter()
        .map(|(typed, choice)| SavedChoice {
            typed: typed.clone(),
            choice: match choice {
                Choice::Command(id) => SavedTarget::Command(id.as_str().to_string()),
                Choice::Item(name) => SavedTarget::Item(name.clone()),
                Choice::File(path) => SavedTarget::File(path.clone()),
            },
        })
        .collect()
}

fn save_list<T: serde::Serialize>(name: &str, items: &[T]) -> std::io::Result<()> {
    let Some(path) = path(name) else {
        return Ok(());
    };
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let json = serde_json::to_string(items).map_err(std::io::Error::other)?;
    crate::host::file::write_replacing(&path, json.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_list_is_empty_and_broken_list_is_an_error() {
        let dir = std::env::temp_dir().join(format!("zz-recent-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(FILE_NAME);
        assert_eq!(read::<PathBuf>(&path).unwrap(), Vec::<PathBuf>::new());
        std::fs::write(&path, r#"["/w/a.txt","/w/b.txt"]"#).unwrap();
        assert_eq!(
            read::<PathBuf>(&path).unwrap(),
            vec![PathBuf::from("/w/a.txt"), PathBuf::from("/w/b.txt")]
        );
        std::fs::write(&path, r#"["/w/a.txt","#).unwrap();
        assert!(read::<PathBuf>(&path).is_err());
        // コマンドの ID の一覧も同じ形（文字列の配列）
        std::fs::write(&path, r#"["tab.close","zz.open_log"]"#).unwrap();
        assert_eq!(
            read::<String>(&path).unwrap(),
            vec!["tab.close".to_string(), "zz.open_log".to_string()]
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// 読めない一覧の `warn` の行は、JSON の誤りの種類と行・列だけで、誤りの文（誤った所の値を引く）を書かない。
    /// 全文は `trace` の行にだけ出る
    #[test]
    fn a_broken_list_logs_the_kind_and_position_without_the_values() {
        let dir = std::env::temp_dir().join(format!("zz-recent-log-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(FILE_NAME);
        std::fs::write(&path, r#"["/w/secret-dir/a.txt", 3]"#).unwrap();
        let error = read::<PathBuf>(&path).unwrap_err();
        assert!(
            error_text(&error).contains("invalid type: integer `3`"),
            "{error:?}"
        );
        let lines = crate::test_support::capture_log(|| log_read_failed(&path, &error));
        let texts: Vec<_> = lines
            .iter()
            .map(|line| (line.level, line.text.as_str()))
            .collect();
        assert_eq!(
            texts[0],
            (
                log::Level::Warn,
                "recent.read_failed name=recent.json reason=data line=1 column=25"
            )
        );
        assert_eq!(texts[1].0, log::Level::Trace);
        assert!(
            texts[1].1.contains("invalid type: integer `3`"),
            "{texts:?}"
        );
        assert_eq!(texts.len(), 2);
        std::fs::remove_dir_all(dir).unwrap();
    }

    fn error_text(error: &ReadError) -> String {
        match error {
            ReadError::Io(error) => error.to_string(),
            ReadError::Json(error) => error.to_string(),
        }
    }

    /// 打った文字と選んだ候補は、候補の種類を鍵の名前にした JSON で書き、同じものに読み戻る。
    /// コマンドの ID でないものは読み飛ばす
    #[test]
    fn palette_choices_round_trip_through_json() {
        let mut choices = PaletteChoices::default();
        choices.chose("me", Choice::File(PathBuf::from("/w/memo.md")));
        choices.chose("utf", Choice::Item("encoding: save as UTF-8".to_string()));
        choices.chose("sav", Choice::Command(CommandId::Save));
        let json = serde_json::to_string(&saved_choices(&choices)).unwrap();
        assert_eq!(
            json,
            r#"[{"typed":"sav","command":"file.save"},{"typed":"utf","item":"encoding: save as UTF-8"},{"typed":"me","file":"/w/memo.md"}]"#
        );
        let read: Vec<SavedChoice> = serde_json::from_str(&json).unwrap();
        assert_eq!(choices_from(read), choices);
        let unknown: Vec<SavedChoice> = serde_json::from_str(
            r#"[{"typed":"x","command":"no.such_command"},{"typed":"me","file":"/w/memo.md"}]"#,
        )
        .unwrap();
        assert_eq!(
            choices_from(unknown).pairs(),
            [("me".to_string(), Choice::File(PathBuf::from("/w/memo.md")))]
        );
    }

    /// コマンドの ID でないものは読み飛ばし、残りを新しい順のまま読む
    #[test]
    fn unknown_command_ids_are_skipped() {
        let saved = [
            "tab.close",
            "tab.no_such_command",
            "Tab.Close",
            "zz.open_log",
        ]
        .map(String::from);
        assert_eq!(
            commands_from(&saved).ids(),
            [CommandId::CloseTab, CommandId::OpenLog]
        );
    }
}
