//! 設定ファイル・保存先の場所。

use std::path::{Path, PathBuf};

/// ホームフォルダ（`$HOME`）。画面の基準のフォルダは、これを [`crate::host::Host::home_dir`] 越しに読む
pub fn home() -> Option<PathBuf> {
    std::env::var_os("HOME").map(PathBuf::from)
}

/// 環境変数のパス（空なら使わない）
fn env_path(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

/// `~/.config/zz/config.toml`（`XDG_CONFIG_HOME` があればそちら）
pub fn config_file() -> Option<PathBuf> {
    let base = env_path("XDG_CONFIG_HOME").or_else(|| home().map(|home| home.join(".config")))?;
    Some(base.join("zz").join("config.toml"))
}

/// 利用者のテーマファイルを置くフォルダ（設定ファイルの隣の `themes`）
pub fn themes_dir() -> Option<PathBuf> {
    Some(config_file()?.parent()?.join("themes"))
}

/// 利用者の言語の定義ファイルを置くフォルダ（設定ファイルの隣の `syntax`）
pub fn syntax_dir() -> Option<PathBuf> {
    Some(config_file()?.parent()?.join("syntax"))
}

/// スクラッチパッドやタブの並びを保存するフォルダ。
/// macOS は `~/Library/Application Support/zz`、Linux は `$XDG_DATA_HOME/zz`（なければ `~/.local/share/zz`）
pub fn data_dir() -> Option<PathBuf> {
    let base = if cfg!(target_os = "macos") {
        home().map(|home| home.join("Library").join("Application Support"))
    } else {
        env_path("XDG_DATA_HOME").or_else(|| home().map(|home| home.join(".local").join("share")))
    };
    Some(base?.join("zz"))
}

/// ログを書くフォルダ（データフォルダの `logs`）
pub fn log_dir() -> Option<PathBuf> {
    Some(data_dir()?.join("logs"))
}

/// 見せるためのパス（ホームフォルダの下なら `~/…` に縮める）
pub fn abbreviate_home(path: &Path) -> String {
    abbreviate(path, home().as_deref())
}

/// 見せるためのパス（`home` の下なら `~/…` に縮める）
pub fn abbreviate(path: &Path, home: Option<&Path>) -> String {
    match home.and_then(|home| path.strip_prefix(home).ok()) {
        Some(rest) => format!("~/{}", rest.display()),
        None => path.display().to_string(),
    }
}

/// `:e` に書かれた名前をパスにする。`~/` はホームフォルダ、相対パスは `base`（今のファイルのフォルダ）から
pub fn resolve(name: &str, base: Option<&Path>) -> PathBuf {
    let path = match (name.strip_prefix("~/"), home()) {
        (Some(rest), Some(home)) => home.join(rest),
        (None, Some(home)) if name == "~" => home,
        _ => PathBuf::from(name),
    };
    match base {
        Some(base) if path.is_relative() => base.join(path),
        _ => path,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_under_the_home_folder_are_abbreviated() {
        let home = Some(Path::new("/home/u"));
        assert_eq!(
            abbreviate(Path::new("/home/u/notes/a.txt"), home),
            "~/notes/a.txt"
        );
        assert_eq!(abbreviate(Path::new("/home/u"), home), "~/");
    }

    #[test]
    fn paths_outside_the_home_folder_are_shown_in_full() {
        let home = Some(Path::new("/home/u"));
        assert_eq!(abbreviate(Path::new("/w/a.txt"), home), "/w/a.txt");
        // 名前の途中で切らない（フォルダの単位で比べる）
        assert_eq!(
            abbreviate(Path::new("/home/user/a.txt"), home),
            "/home/user/a.txt"
        );
        assert_eq!(
            abbreviate(Path::new("/home/u/a.txt"), None),
            "/home/u/a.txt"
        );
    }
}
