//! 最近使ったファイルの一覧の保存・復元（データフォルダの `recent.json`。パスの配列を新しい順に書く）。
//!
//! 並びのきまり（重複なし・上限）は `zz-core` の [`Recent`] が持つ。

use std::path::PathBuf;

use zz_core::app::recent::Recent;

const FILE_NAME: &str = "recent.json";

fn path() -> Option<PathBuf> {
    crate::paths::data_dir().map(|dir| dir.join(FILE_NAME))
}

/// 読む。ない・読めないときは空の一覧
pub fn load(limit: usize) -> Recent {
    let paths = path()
        .and_then(|path| std::fs::read_to_string(path).ok())
        .and_then(|text| serde_json::from_str::<Vec<PathBuf>>(&text).ok())
        .unwrap_or_default();
    Recent::from_saved(paths, limit)
}

pub fn save(recent: &Recent) -> std::io::Result<()> {
    let Some(path) = path() else {
        return Ok(());
    };
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let json = serde_json::to_string(recent.paths()).map_err(std::io::Error::other)?;
    std::fs::write(path, json)
}
