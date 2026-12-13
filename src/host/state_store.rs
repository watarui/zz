//! 状態ファイル（状態フォルダの `state.toml`）の読み書き。
//!
//! 状態ファイルには、アプリの中で選んだ言語・キー・テーマ（初期設定・テーマの選択）と、初期設定を済ませた印を
//! 置く。zz は設定ファイル（`config.toml`）を書き換えないので、選んだ値はこちらに書く。中身の形（読み方・書き方）は
//! Core の `app::state_file`。ここはファイルだけを扱う。
//!
//! 書くのは置き換え書き（同じフォルダの一時ファイルに書き切ってから入れ替える）。途中で落ちても、書きかけの状態
//! ファイルは残らない。読めない・壊れている状態ファイルは空として読む（ログに残す。初期設定がもう 1 度出る）。
//! 開発のビルド（debug）は別のファイル `state.dev.toml` に書く。開発中の起動が、入れてある zz の初期設定の印と
//! 選んだ値を変えないため。

#![expect(
    clippy::disallowed_methods,
    reason = "I/O 層: 状態ファイルを読み書きする"
)]

use std::path::{Path, PathBuf};

use zz_core::app::state_file::{StateFile, StateFileProblem};
use zz_core::i18n::Message;
use zz_core::message;

/// 状態ファイルの名前（状態フォルダの中）
const FILE_NAME: &str = if cfg!(debug_assertions) {
    "state.dev.toml"
} else {
    "state.toml"
};

/// 状態ファイルを読む。ない・読めない・壊れているときは空（読めない・壊れているときはログに残す）
pub fn load() -> StateFile {
    path().map_or_else(StateFile::default, |path| load_at(&path))
}

/// 状態ファイルを書く（なければフォルダごと作る。置き換え書き）。
///
/// # Errors
///
/// 状態フォルダが決まらない（HOME がない）・フォルダを作れない・書けない。返すのは知らせる文
pub fn save(state: &StateFile) -> Result<(), Message> {
    save_to(path().as_deref(), state)
}

/// 状態ファイル `path`（決まらなければ `None`）に書く（[`save`]）。
///
/// # Errors
///
/// [`save`] と同じ
pub fn save_to(path: Option<&Path>, state: &StateFile) -> Result<(), Message> {
    let path =
        path.ok_or_else(|| Message::new("Cannot locate the state file (HOME is not set)"))?;
    save_at(path, state).map_err(|error| message!("Cannot write {}: {}", path.display(), error))
}

/// 状態フォルダの状態ファイル（HOME がなければ `None`）
pub fn path() -> Option<PathBuf> {
    crate::paths::state_dir().map(|dir| dir.join(FILE_NAME))
}

/// `path` の状態ファイルを読む（ない・読めない・壊れているときは空）
fn load_at(path: &Path) -> StateFile {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return StateFile::default(),
        Err(error) => {
            log::warn!(
                "state.read_failed name={} error={}",
                crate::logger::file_value(path),
                crate::logger::value(error)
            );
            return StateFile::default();
        }
    };
    StateFile::parse(&text).unwrap_or_else(|StateFileProblem::Syntax { line }| {
        log::warn!(
            "state.read_failed name={} reason=syntax line={line}",
            crate::logger::file_value(path)
        );
        StateFile::default()
    })
}

/// `path` に状態ファイルを書く（フォルダがなければ作る）
fn save_at(path: &Path, state: &StateFile) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    crate::host::file::write_replacing(path, state.to_toml().as_bytes())
}

#[cfg(test)]
mod tests {
    use zz_core::app::setup::SetupChoice;
    use zz_core::app::state_file::SetupMark;
    use zz_core::config::KeyStyle;

    use super::*;
    use crate::test_support::capture_log;

    /// テストごとの空のフォルダ
    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("zz-state-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// ないファイルは空として読む。書くとフォルダごと作り、読み直すと同じ。一時ファイルは残らない
    #[test]
    fn saving_creates_the_folder_and_reads_back() {
        let dir = temp_dir("save");
        let path = dir.join("zz").join(FILE_NAME);
        assert_eq!(load_at(&path), StateFile::default());
        let state = StateFile::default().finished_setup(&[SetupChoice::Keys(KeyStyle::Plain)]);
        save_at(&path, &state).unwrap();
        assert_eq!(load_at(&path), state);
        assert_eq!(load_at(&path).setup, SetupMark::Done);
        let left: Vec<PathBuf> = std::fs::read_dir(path.parent().unwrap())
            .unwrap()
            .filter_map(|entry| entry.ok().map(|entry| entry.path()))
            .collect();
        assert_eq!(left, [path]);
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// 壊れた状態ファイルは空として読み、ファイルの名前と行だけをログに書く（中身は書かない）
    #[test]
    fn a_broken_file_reads_as_empty_and_is_logged_without_its_text() {
        let dir = temp_dir("broken");
        let path = dir.join(FILE_NAME);
        std::fs::write(&path, "setup = \"done\"\nsecret = = 1\n").unwrap();
        let lines = capture_log(|| assert_eq!(load_at(&path), StateFile::default()));
        let texts: Vec<_> = lines
            .iter()
            .filter(|line| line.text.starts_with("state."))
            .map(|line| (line.level, line.text.clone()))
            .collect();
        assert_eq!(
            texts,
            [(
                log::Level::Warn,
                format!("state.read_failed name={FILE_NAME} reason=syntax line=2")
            )]
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// フォルダを作れないときは、書かずにわけを返す
    #[test]
    fn saving_into_a_folder_that_cannot_be_made_fails() {
        let dir = temp_dir("blocked");
        // フォルダの名前のところにファイルがあるので、フォルダは作れない
        let blocker = dir.join("blocked");
        std::fs::write(&blocker, "").unwrap();
        assert!(save_at(&blocker.join(FILE_NAME), &StateFile::default()).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
