//! 設定ファイル・状態ファイル・保存先の場所。

use std::path::{Path, PathBuf};

use zz_core::syntax::{Language, Languages};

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
/// 足りずに当たらないため。絶対パスにできなければ（今のフォルダが消えている中の相対パス・空のパス）`None`:
/// 当たるかは分からない（機微かの判定は [`matches_sensitive`]）
pub fn for_detection(path: &Path) -> Option<String> {
    std::path::absolute(path)
        .ok()
        .map(|path| path.to_string_lossy().into_owned())
}

/// パスが `languages` の機微な定義に当たるか。相対パスは絶対パスにしてから当てる（[`for_detection`]）。
/// 絶対パスにできなければ、当たるかが分からないので、機微な定義が 1 つでもあれば当たるとみなす（名前を伏せる
/// 側に倒す。そのパスのファイルは、どのみち読めない）。字面で当たらなければ、シンボリックリンクを解いたパスでも
/// 当てる（[`resolved`]。機微な定義がなければ解かない）
pub fn matches_sensitive(languages: &Languages, path: &Path) -> bool {
    if !languages.all().iter().any(Language::is_sensitive) {
        return false;
    }
    let Some(written) = for_detection(path) else {
        return true;
    };
    languages.detect_path(&written).is_sensitive()
        || resolved(path).is_some_and(|real| languages.detect_path(&real).is_sensitive())
}

/// シンボリックリンクを解いたパス（`/` 区切りの字。`std::fs::canonicalize`）。まだ無いファイルは、あるところ
/// までの祖先を解いて残りの成分を継ぎ足す（[`zz_core::real_path::resolved`]。リンクのフォルダの下の、まだ無い
/// ファイルも本当の置き場で当てるため）。どの祖先も解けなければ（読む許しのないフォルダなど）`None` で、
/// 字面だけで当てる。
///
/// ファイルシステムに問うので、機微な定義があって、字面で当たらないときだけ使う（その判断は [`matches_sensitive`]
/// と `crate::languages` の当て方）。開いたときに付いた守りは下がらない
/// （`zz_core::app::document` の `detected_sensitive`）。
///
/// ファイルシステムに `crate::host::Host` を通さずに問う（決まりの例外）。ログの受け口がパスをファイルの名前に
/// するときにも、機微な定義に当たるかを見るために呼ばれ（`crate::logger::file_value` → [`matches_sensitive`]）、
/// ロガーは `Host` を持たないため。読むだけで、何も書かない。動きは、本当の一時フォルダにリンクを作るテストで
/// 確かめる
#[expect(
    clippy::disallowed_methods,
    reason = "機微かを決めるのに、画面のスレッドでもパスを解く。解いたパスの表を作るまでの一時的な許し"
)]
pub fn resolved(path: &Path) -> Option<String> {
    zz_core::real_path::resolved(path, |path| std::fs::canonicalize(path).ok())
        .map(|path| path.to_string_lossy().into_owned())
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

    /// 空の一時フォルダ（テストごとに別の名前）
    fn temporary_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("zz-paths-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// `name` のフォルダの下の何にでも当たる、作り話の機微な定義（ほかのテストに当たらないよう、フォルダの
    /// 名前にプロセスの番号を入れる）
    fn under_folder(name: &str) -> Languages {
        let mut languages = Languages::builtin();
        languages.add(
            zz_core::syntax::LanguageDefinition::parse(&format!(
                "name = \"Sample Vault\"\npaths = [\"{name}/*\"]\nsensitive = true\n"
            ))
            .unwrap(),
        );
        languages
    }

    /// 絶対パスにできないパスは、機微な定義が 1 つでもあれば機微とみなす（空のパスで確かめる。今のフォルダが
    /// 消えている中の相対パスも、同じく `std::path::absolute` が誤りを返す）。絶対パスにできれば、当たるときだけ
    #[test]
    fn a_path_that_cannot_be_made_absolute_counts_as_sensitive() {
        let mut languages = Languages::builtin();
        assert_eq!(for_detection(Path::new("")), None);
        assert!(!matches_sensitive(&languages, Path::new("")));
        languages.add(
            zz_core::syntax::LanguageDefinition::parse(
                "name = \"Sample Secret\"\nextensions = [\"zzsecret\"]\nsensitive = true\n",
            )
            .unwrap(),
        );
        assert!(matches_sensitive(&languages, Path::new("")));
        assert!(matches_sensitive(&languages, Path::new("/w/a.zzsecret")));
        assert!(!matches_sensitive(&languages, Path::new("/w/a.txt")));
        assert!(!matches_sensitive(&languages, Path::new("a.txt")));
    }

    /// リンクのフォルダの下の、まだ無いファイルも、本当の置き場（リンクの先）で `paths` の定義に当てる。
    /// まるごとは解けないので、あるところまでの祖先を解いて残りの成分を継ぎ足す（[`resolved`]）
    #[cfg(unix)]
    #[test]
    fn a_missing_file_under_a_linked_folder_counts_as_sensitive() {
        let dir = temporary_dir("missing-under-link");
        let folder = format!("zzvault-{}", std::process::id());
        let secrets = dir.join(&folder);
        std::fs::create_dir_all(&secrets).unwrap();
        std::os::unix::fs::symlink(&secrets, dir.join("link")).unwrap();
        let languages = under_folder(&folder);
        // 字面では当たらない（成分に機微なフォルダの名前がない）
        let missing = dir.join("link").join("new.csv");
        assert!(
            !languages
                .detect_path(&missing.to_string_lossy())
                .is_sensitive()
        );
        assert!(matches_sensitive(&languages, &missing));
        // もうあるファイルも、リンクでないフォルダの下の、まだ無いファイルは当たらない
        std::fs::write(secrets.join("real.csv"), "x").unwrap();
        assert!(matches_sensitive(
            &languages,
            &dir.join("link").join("real.csv")
        ));
        assert!(!matches_sensitive(&languages, &dir.join("plain.csv")));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// 字面で当たらなくても、シンボリックリンクを解いたパスが機微な定義に当たれば機微。まだ無いファイルは、
    /// あるフォルダの下にあれば解け（[`resolved`]）、当たらなければ機微でない
    #[cfg(unix)]
    #[test]
    fn a_link_to_a_sensitive_file_counts_as_sensitive() {
        let dir = temporary_dir("link");
        std::fs::write(dir.join("real.zzsecret"), "x").unwrap();
        std::os::unix::fs::symlink(dir.join("real.zzsecret"), dir.join("link.txt")).unwrap();
        std::fs::write(dir.join("plain.txt"), "x").unwrap();
        let mut languages = Languages::builtin();
        languages.add(
            zz_core::syntax::LanguageDefinition::parse(
                "name = \"Sample Secret\"\nextensions = [\"zzsecret\"]\nsensitive = true\n",
            )
            .unwrap(),
        );
        assert!(matches_sensitive(&languages, &dir.join("link.txt")));
        assert!(!matches_sensitive(&languages, &dir.join("plain.txt")));
        assert!(!matches_sensitive(&languages, &dir.join("gone.txt")));
        // まだ無いファイルは、あるフォルダ（ここでは一時フォルダ）まで解いて名前を継ぎ足す。リンクのない所の
        // 絶対パスは、根まで解いても字面のまま（当たり方は変わらない）
        let real = resolved(&dir.join("gone.txt")).unwrap();
        assert!(real.ends_with("/gone.txt"), "{real}");
        assert_eq!(
            resolved(Path::new("/gone/gone.txt")).as_deref(),
            Some("/gone/gone.txt")
        );
        std::fs::remove_dir_all(&dir).unwrap();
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
