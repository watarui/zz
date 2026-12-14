//! 設定ファイル・状態ファイル・保存先の場所と、解いたパスの表。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{PoisonError, RwLock};

/// ホームフォルダ（`$HOME`）。画面の基準のフォルダと `:e ~/…` などの `~` は、これを [`crate::host::Host::home_dir`] 越しに読む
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

/// 無題のタブやタブの並びを保存するフォルダ。
/// macOS は `~/Library/Application Support/zz`、Linux は `$XDG_DATA_HOME/zz`（なければ `~/.local/share/zz`）
pub fn data_dir() -> Option<PathBuf> {
    let base = if cfg!(target_os = "macos") {
        home().map(|home| home.join("Library").join("Application Support"))
    } else {
        env_path("XDG_DATA_HOME").or_else(|| home().map(|home| home.join(".local").join("share")))
    };
    Some(base?.join("zz"))
}

/// 状態ファイル（アプリの中で選んだ言語・キー・テーマと、初期設定を済ませた印）を置くフォルダ。
/// macOS は `~/Library/Application Support/zz`、Linux は `$XDG_STATE_HOME/zz`（なければ `~/.local/state/zz`）
pub fn state_dir() -> Option<PathBuf> {
    let base = if cfg!(target_os = "macos") {
        home().map(|home| home.join("Library").join("Application Support"))
    } else {
        env_path("XDG_STATE_HOME").or_else(|| home().map(|home| home.join(".local").join("state")))
    };
    Some(base?.join("zz"))
}

/// ログを書くフォルダ（データフォルダの `logs`）
pub fn log_dir() -> Option<PathBuf> {
    Some(data_dir()?.join("logs"))
}

/// 動いている zz と端末の `zz`（渡し役）が落ち合うフォルダ（受け口のソケットを置く。`crate::handoff`）。
/// Linux は `$XDG_RUNTIME_DIR/zz`（ログインしている間だけあり、本人だけが読める）、変数がなければデータフォルダ。
/// macOS はデータフォルダ（`~/Library/Application Support/zz`）
pub fn runtime_dir() -> Option<PathBuf> {
    match env_path("XDG_RUNTIME_DIR").filter(|_| !cfg!(target_os = "macos")) {
        Some(runtime) => Some(runtime.join("zz")),
        None => data_dir(),
    }
}

/// 言語の定義に当てるパス（`/` 区切りの字）。相対パスは今のフォルダから絶対パスにする（`.` は落ち、`..` は残る。
/// `..` は言語の一覧が字の上で畳んでも当てる）。2 成分以上の `paths`（`dir/*.dat`）は、相対パスのままでは成分が
/// 足りずに当たらないため。絶対パスにできなければ（今のフォルダが消えている中の相対パス・空のパス）`None`
pub fn for_detection(path: &Path) -> Option<String> {
    std::path::absolute(path)
        .ok()
        .map(|path| path.to_string_lossy().into_owned())
}

/// 解いたパスの表を引いた結果（[`real_path`]）
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RealPath {
    /// 解いたパス（シンボリックリンクと `.` `..` を解いた絶対パス。まだ無いファイルは、ある祖先まで解いて残りの
    /// 成分を継ぎ足したもの: [`zz_core::real_path::resolved`]）
    Resolved(PathBuf),
    /// 解こうとしたが解けなかった（どの祖先も解けない・末尾が `..`）
    Unresolvable,
    /// まだ解いていない（表にない）
    Unknown,
}

/// 解いたパスの表: 開いたパス（絶対パスにしただけ。シンボリックリンクも `..` も解かない）から、I/O ワーカーが
/// 解いたパス（解けなければ `None`）へ。
///
/// I/O 層がファイルに触ったついでにパスを解き、そのたびに書く（[`remember_real_path`]）。どのスレッドからも
/// 引け（[`real_path`]）、引くのにファイルシステムには触らない。同じファイルのタブを探す所が使う。
///
/// 表はプロセスに 1 つ（テストでは、テストのスレッドごとに 1 つ。画面を出さないテストの仕事は、テストと同じ
/// スレッドで動き、並べて動くほかのテストの同じ名前のパスと混ざらない）
#[derive(Default)]
pub struct RealPaths {
    known: RwLock<HashMap<PathBuf, Option<PathBuf>>>,
}

impl RealPaths {
    fn remember(&self, path: &Path, real: Option<PathBuf>) {
        self.known
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(table_key(path), real);
    }

    fn get(&self, path: &Path) -> RealPath {
        match self
            .known
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&table_key(path))
        {
            Some(Some(real)) => RealPath::Resolved(real.clone()),
            Some(None) => RealPath::Unresolvable,
            None => RealPath::Unknown,
        }
    }
}

/// 表の鍵: 絶対パスにしただけのパス（ファイルシステムには触らない。I/O ワーカーのレーンの鍵と同じ作り方）
fn table_key(path: &Path) -> PathBuf {
    std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf())
}

/// プロセスに 1 つの解いたパスの表
#[cfg(not(test))]
static REAL_PATHS: std::sync::LazyLock<RealPaths> = std::sync::LazyLock::new(RealPaths::default);

#[cfg(test)]
thread_local! {
    /// テストでの解いたパスの表（テストのスレッドごと）
    static REAL_PATHS_HERE: RealPaths = RealPaths::default();
}

/// 解いたパスの表で `use_table` をする
fn with_real_paths<T>(use_table: impl FnOnce(&RealPaths) -> T) -> T {
    #[cfg(not(test))]
    {
        use_table(&REAL_PATHS)
    }
    #[cfg(test)]
    {
        REAL_PATHS_HERE.with(use_table)
    }
}

/// `path` を解いたパス `real`（解けなければ `None`）を、解いたパスの表に覚える（I/O 層が、ファイルに触ったついでに
/// 解いたときに呼ぶ。前に覚えたものは替える）
pub fn remember_real_path(path: &Path, real: Option<PathBuf>) {
    with_real_paths(|table| table.remember(path, real));
}

/// 解いたパスの表で、`path` の解いたパスを引く（ファイルシステムには触らない）
pub fn real_path(path: &Path) -> RealPath {
    with_real_paths(|table| table.get(path))
}

/// 同じファイルかを比べるパス: 絶対パスにして、解いたパスを覚えていればそれ（解いていなければ・解けなければ
/// 絶対パスのまま。ファイルシステムには触らない）
pub fn real_or_absolute(path: &Path) -> PathBuf {
    match real_path(path) {
        RealPath::Resolved(real) => real,
        RealPath::Unresolvable | RealPath::Unknown => table_key(path),
    }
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

/// `:e` `:sav` `:r` に書かれた名前をパスにする。`~/` は `home`（[`crate::host::Host::home_dir`]。なければ `~` のまま）、
/// 相対パスは `base`（基準のフォルダ。`DocumentView::base_directory`）から
pub fn resolve(name: &str, base: &Path, home: Option<&Path>) -> PathBuf {
    let path = match (name.strip_prefix("~/"), home) {
        (Some(rest), Some(home)) => home.join(rest),
        (None, Some(home)) if name == "~" => home.to_path_buf(),
        _ => PathBuf::from(name),
    };
    if path.is_relative() {
        base.join(path)
    } else {
        path
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 表は絶対パスにしたパスで引く（相対パスで覚えても、絶対パスで引ける）。覚え直せば替わる。同じファイルかを
    /// 比べるパスは、解いていれば解いたパス、なければ絶対パスのまま
    #[test]
    fn the_table_is_keyed_by_the_absolute_path() {
        let relative = Path::new("zz-paths-relative.txt");
        let absolute = std::path::absolute(relative).unwrap();
        assert_eq!(real_or_absolute(relative), absolute);
        remember_real_path(relative, Some(PathBuf::from("/w/real.txt")));
        assert_eq!(
            real_path(&absolute),
            RealPath::Resolved(PathBuf::from("/w/real.txt"))
        );
        assert_eq!(real_or_absolute(relative), Path::new("/w/real.txt"));
        remember_real_path(&absolute, None);
        assert_eq!(real_path(relative), RealPath::Unresolvable);
        assert_eq!(real_or_absolute(relative), absolute);
    }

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
    fn the_tilde_is_the_given_home_folder() {
        let home = Some(Path::new("/home/u"));
        let base = Path::new("/w");
        assert_eq!(
            resolve("~/notes/a.txt", base, home),
            Path::new("/home/u/notes/a.txt")
        );
        assert_eq!(resolve("~", base, home), Path::new("/home/u"));
        assert_eq!(resolve("a.txt", base, home), Path::new("/w/a.txt"));
        assert_eq!(resolve("/x/a.txt", base, home), Path::new("/x/a.txt"));
        // `~` で始まる名前（`~a`）と、ホームフォルダが決まっていないときの `~` は、ただの名前
        assert_eq!(resolve("~a", base, home), Path::new("/w/~a"));
        assert_eq!(resolve("~/a.txt", base, None), Path::new("/w/~/a.txt"));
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
