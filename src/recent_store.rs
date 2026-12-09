//! 最近使ったものの一覧の保存・復元（データフォルダの JSON。どちらも新しい順の配列）。
//! - 最近使ったファイル: `recent.json`（パスの配列）
//! - コマンドパレットで最近使ったコマンド: `recent_commands.json`（コマンドの表の ID の配列）
//!
//! 並びのきまり（重複なし・上限）は `zz-core` の [`RecentFiles`] と [`RecentCommands`] が持つ。

use std::path::{Path, PathBuf};

use serde::de::DeserializeOwned;
use zz_core::app::recent_commands::RecentCommands;
use zz_core::app::recent_files::RecentFiles;
use zz_core::command::CommandId;

const FILE_NAME: &str = "recent.json";
const COMMANDS_FILE_NAME: &str = "recent_commands.json";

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

/// データフォルダの `name` の配列を読む。ないとき・読めないときは空（読めなければログに残す）
fn load_list<T: DeserializeOwned>(name: &str) -> Vec<T> {
    path(name).map_or_else(Vec::new, |path| match read(&path) {
        Ok(items) => items,
        Err(error) => {
            log::warn!(
                "recent.read_failed name={} error={}",
                crate::logger::file_value(&path),
                crate::logger::value(error)
            );
            Vec::new()
        }
    })
}

/// 一覧を読む。ないときは空。壊れていれば理由
fn read<T: DeserializeOwned>(path: &Path) -> Result<Vec<T>, String> {
    match std::fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|error| error.to_string()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(error) => Err(error.to_string()),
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

fn save_list<T: serde::Serialize>(name: &str, items: &[T]) -> std::io::Result<()> {
    let Some(path) = path(name) else {
        return Ok(());
    };
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let json = serde_json::to_string(items).map_err(std::io::Error::other)?;
    crate::file::write_replacing(&path, json.as_bytes())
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
        assert_eq!(read::<PathBuf>(&path), Ok(Vec::new()));
        std::fs::write(&path, r#"["/w/a.txt","/w/b.txt"]"#).unwrap();
        assert_eq!(
            read(&path),
            Ok(vec![PathBuf::from("/w/a.txt"), PathBuf::from("/w/b.txt")])
        );
        std::fs::write(&path, r#"["/w/a.txt","#).unwrap();
        assert!(read::<PathBuf>(&path).is_err());
        // コマンドの ID の一覧も同じ形（文字列の配列）
        std::fs::write(&path, r#"["tab.close","zz.open_log"]"#).unwrap();
        assert_eq!(
            read::<String>(&path),
            Ok(vec!["tab.close".to_string(), "zz.open_log".to_string()])
        );
        std::fs::remove_dir_all(dir).unwrap();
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
