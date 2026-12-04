//! 最近使ったファイルの一覧の保存・復元（データフォルダの `recent.json`。パスの配列を新しい順に書く）。
//!
//! 並びのきまり（重複なし・上限）は `zz-core` の [`Recent`] が持つ。

use std::path::{Path, PathBuf};

use zz_core::app::recent::Recent;

const FILE_NAME: &str = "recent.json";

fn path() -> Option<PathBuf> {
    crate::paths::data_dir().map(|dir| dir.join(FILE_NAME))
}

/// 読む。ないときは空の一覧。読めなければ、ログに残して空の一覧
/// （次の書き出しで置き換わるが、一覧は開き直せば戻るので退避まではしない）
pub fn load(limit: usize) -> Recent {
    let paths = path().map_or_else(Vec::new, |path| match read(&path) {
        Ok(paths) => paths,
        Err(error) => {
            log::warn!("cannot read {}: {error}", path.display());
            Vec::new()
        }
    });
    Recent::from_saved(paths, limit)
}

/// 一覧を読む。ないときは空。壊れていれば理由
fn read(path: &Path) -> Result<Vec<PathBuf>, String> {
    match std::fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|error| error.to_string()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(error) => Err(error.to_string()),
    }
}

/// 書き出す（書きかけのファイルを残さないよう、別名で書いてから置き換える）
pub fn save(recent: &Recent) -> std::io::Result<()> {
    let Some(path) = path() else {
        return Ok(());
    };
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let json = serde_json::to_string(recent.paths()).map_err(std::io::Error::other)?;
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
        assert_eq!(read(&path), Ok(Vec::new()));
        std::fs::write(&path, r#"["/w/a.txt","/w/b.txt"]"#).unwrap();
        assert_eq!(
            read(&path),
            Ok(vec![PathBuf::from("/w/a.txt"), PathBuf::from("/w/b.txt")])
        );
        std::fs::write(&path, r#"["/w/a.txt","#).unwrap();
        assert!(read(&path).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
