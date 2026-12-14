//! 設定ファイル（`config.toml`）を読む。中身の解釈は `zz-core` の `config::parse`。
//!
//! zz が設定ファイルに書くのは 2 つだけ:
//! - ファイルがないときのひな形（[`ensure`]。あるファイルは、シンボリックリンクでも開かない）
//! - テーマのパレットで決めたテーマ（[`write_theme`]。`[theme]` の `preset` の値だけを替え、ほかの行は変えない。
//!   シンボリックリンクなら、リンクは残して指す先のファイルを書き換える）
//!
//! 起動のときに読んだことは `config.loaded`（[`log_loaded`]）、読み直したことは `config.reloaded` /
//! `config.reload_failed`（`workspace::config_watch`）の行に書く。どれも問題の数と使えないわけ（構文の誤りの
//! 行と列）だけで、設定の中身（キーの名前・値・TOML の誤りの文）は書かない（知らせの文にだけ入る）

#![expect(
    clippy::disallowed_methods,
    reason = "I/O 層: 設定ファイルを読む・ひな形とテーマを書く"
)]

use std::fmt;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use zz_core::config::{AppConfig, ConfigError, NonBlank, parse, with_theme_preset};
use zz_core::i18n::Message;
use zz_core::message;

/// 設定ファイルを読んだ結果。
///
/// 使える設定か、使えない（読めない・構文に誤りがある）かを型で分ける。使えないときに
/// デフォルト値を返すと、読み直したときに今の設定をすべてデフォルトで上書きしてしまうので、
/// どう扱うか（起動ならデフォルト値、読み直しなら今の設定のまま）は呼ぶ側に決めさせる
pub enum Loaded {
    /// 使える設定（ファイルがなければデフォルト値）。`problems` は不正な値など、
    /// そのキーだけデフォルト値にして知らせること（設定は大きいので箱に入れる）
    Usable {
        config: Box<AppConfig>,
        problems: Vec<Message>,
    },
    /// 読めない・構文に誤りがある。中身は 1 つも使わない（`problem` は知らせる文、`reason` はログに書くわけ）
    Unusable {
        problem: Message,
        reason: UnusableReason,
    },
}

/// 設定ファイルを使えないわけ（ログの `reason=` の値。設定の中身は引かない）
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UnusableReason {
    /// 読めない（OS のエラーの文）
    Unreadable(String),
    /// TOML の構文の誤り（1 始まりの行と列）
    Syntax { line: usize, column: usize },
}

/// ログの `reason=` の値と、続けて書く値: `syntax line=3 column=7`・`unreadable error="…"`
impl fmt::Display for UnusableReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unreadable(error) => {
                write!(f, "unreadable error={}", crate::logger::value(error))
            }
            Self::Syntax { line, column } => write!(f, "syntax line={line} column={column}"),
        }
    }
}

impl Loaded {
    /// 起動するとき: 使えなければデフォルト値で始めて、そのことを知らせる
    pub fn or_defaults(self) -> (AppConfig, Vec<Message>) {
        match self {
            Self::Usable { config, problems } => (*config, problems),
            Self::Unusable { problem, .. } => (AppConfig::default(), vec![problem]),
        }
    }

    /// 使えないわけ（使える設定なら `None`）
    pub fn unusable_reason(&self) -> Option<UnusableReason> {
        match self {
            Self::Usable { .. } => None,
            Self::Unusable { reason, .. } => Some(reason.clone()),
        }
    }
}

/// 起動のときに設定ファイルを読んだことをログに書く。`problems` は設定ファイルの問題の数（テーマ・言語の定義の
/// 問題は、それぞれ `theme.load_failed`・`syntax.load_failed` の行）。使えなければ（`unusable`）デフォルト値で
/// 始めたので `warn`: `config.loaded problems=2`・`config.loaded problems=1 usable=false reason=syntax line=3 column=7`
pub fn log_loaded(problems: usize, unusable: Option<&UnusableReason>) {
    match unusable {
        None => log::info!("config.loaded problems={problems}"),
        Some(reason) => {
            log::warn!("config.loaded problems={problems} usable=false reason={reason}");
        }
    }
}

/// 設定ファイルを読む。ないときはデフォルト値
pub fn load() -> Loaded {
    let _span = crate::instrument::span("config.load");
    let Some(path) = crate::paths::config_file() else {
        return defaults();
    };
    match std::fs::read_to_string(&path) {
        Ok(text) => from_text(&text),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => defaults(),
        Err(error) => Loaded::Unusable {
            problem: message!("Cannot read {}: {}", path.display(), error),
            reason: UnusableReason::Unreadable(error.to_string()),
        },
    }
}

/// 設定ファイルの中身を解釈する
pub fn from_text(text: &str) -> Loaded {
    match parse(text) {
        Ok(outcome) => Loaded::Usable {
            config: Box::new(outcome.config),
            problems: outcome
                .warnings
                .into_iter()
                .map(|warning| {
                    message!(
                        "config.toml: {}: {}",
                        warning.key,
                        crate::i18n::render(&warning.message)
                    )
                })
                .collect(),
        },
        Err(error) => {
            let ConfigError::Syntax { line, column, .. } = error;
            Loaded::Unusable {
                problem: error.message(),
                reason: UnusableReason::Syntax { line, column },
            }
        }
    }
}

/// 設定ファイルがなければひな形を書く。設定ファイルの場所を返す（書けなければ知らせる文）
pub fn ensure() -> Result<PathBuf, Message> {
    let path = crate::paths::config_file()
        .ok_or_else(|| Message::new("Cannot locate the settings file (HOME is not set)"))?;
    create_at(&path, zz_core::config::TEMPLATE)
        .map_err(|error| message!("Cannot create {}: {}", path.display(), error))?;
    Ok(path)
}

/// テーマのパレットで決めたテーマ `name` を、設定ファイルの `[theme]` の `preset` に書く。なければ先にひな形を
/// 作る。設定ファイルの場所を返す（書けなければ知らせる文）
pub fn write_theme(name: &NonBlank) -> Result<PathBuf, Message> {
    let path = ensure()?;
    write_theme_at(&path, name)?;
    Ok(path)
}

/// `path` の設定ファイルの `preset` を `name` にする。シンボリックリンクなら、リンクは残して指す先のファイルを
/// 書き換える（指す先がないリンクには書かない）。ほかの行とコメントは変えない（[`with_theme_preset`]）
fn write_theme_at(path: &Path, name: &NonBlank) -> Result<(), Message> {
    let target = std::fs::canonicalize(path)
        .map_err(|error| message!("Cannot write {}: {}", path.display(), error))?;
    let text = std::fs::read_to_string(&target)
        .map_err(|error| message!("Cannot read {}: {}", path.display(), error))?;
    let written = with_theme_preset(&text, name).map_err(|reason| reason.message())?;
    crate::host::file::write_replacing(&target, written.as_bytes())
        .map_err(|error| message!("Cannot write {}: {}", path.display(), error))
}

/// `path` に設定ファイルがなければ、`initial` を中身にして作る（あれば何もしない）。
///
/// 作るのは [`std::fs::File::create_new`]（なければ作る、あれば誤りを返す、を OS に 1 つの操作としてさせる）。
/// 同じときに起動した zz がいくつあっても、作れるのは 1 つだけで、あるファイルの中身を上書きしない。`path` が
/// シンボリックリンクなら、指す先がなくても「ある」とし、リンクも指す先も変えない
fn create_at(path: &Path, initial: &str) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    match std::fs::File::create_new(path) {
        Ok(mut file) => {
            file.write_all(initial.as_bytes())?;
            file.sync_all()
        }
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
        Err(error) => Err(error),
    }
}

/// 設定ファイルの更新日時（変わったかを見るため。ないときは `None`）
pub fn modified() -> Option<std::time::SystemTime> {
    let path = crate::paths::config_file()?;
    std::fs::metadata(path)
        .and_then(|meta| meta.modified())
        .ok()
}

/// 設定ファイルがないとき
pub fn defaults() -> Loaded {
    Loaded::Usable {
        config: Box::default(),
        problems: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::capture_log;

    /// テストのための空の一時フォルダ（名前は、並んで走るテストと重ならないように）
    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("zz-config-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("一時フォルダを作れる");
        dir
    }

    /// 設定ファイルは、なければ作り、あれば中身を変えない
    #[test]
    fn the_settings_file_is_created_only_when_missing() {
        let dir = temp_dir("create");
        let path = dir.join("sub").join("config.toml");
        create_at(&path, "keymap = \"plain\"\n").expect("作れる");
        assert_eq!(
            std::fs::read_to_string(&path).expect("読める"),
            "keymap = \"plain\"\n"
        );
        // 2 度目は作らない（中身も上書きしない）
        create_at(&path, "keymap = \"vim\"\n").expect("作れる");
        assert_eq!(
            std::fs::read_to_string(&path).expect("読める"),
            "keymap = \"plain\"\n"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 同じときに zz をいくつ起動しても、ひな形を書くのは 1 回だけ（あとの起動は、書きかけの中身を上書きしない）
    #[test]
    fn many_launches_write_the_template_once() {
        let dir = temp_dir("race");
        let path = dir.join("config.toml");
        std::thread::scope(|scope| {
            let launches: Vec<_> = (0..8)
                .map(|_| scope.spawn(|| create_at(&path, zz_core::config::TEMPLATE)))
                .collect();
            for launch in launches {
                assert!(matches!(launch.join(), Ok(Ok(()))));
            }
        });
        assert_eq!(
            std::fs::read_to_string(&path).expect("読める"),
            zz_core::config::TEMPLATE
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 設定ファイルがシンボリックリンク（dotfiles・home-manager）なら、リンクのまま残り、指す先の中身も変わらない。
    /// 指す先がないリンクでも、指す先を作らない
    #[cfg(unix)]
    #[test]
    fn a_linked_settings_file_stays_a_link() {
        let dir = temp_dir("link");
        let target = dir.join("dotfiles").join("zz.toml");
        std::fs::create_dir_all(target.parent().expect("親がある")).expect("作れる");
        std::fs::write(&target, "keymap = \"plain\"\n").expect("書ける");
        let link = dir.join("zz").join("config.toml");
        std::fs::create_dir_all(link.parent().expect("親がある")).expect("作れる");
        std::os::unix::fs::symlink(&target, &link).expect("リンクを作れる");
        create_at(&link, zz_core::config::TEMPLATE).expect("あるので何もしない");
        assert!(
            std::fs::symlink_metadata(&link)
                .expect("ある")
                .file_type()
                .is_symlink()
        );
        assert_eq!(std::fs::read_link(&link).expect("リンク"), target);
        assert_eq!(
            std::fs::read_to_string(&target).expect("読める"),
            "keymap = \"plain\"\n"
        );
        // 指す先がないリンク
        let missing = dir.join("dotfiles").join("missing.toml");
        let dangling = dir.join("zz").join("dangling.toml");
        std::os::unix::fs::symlink(&missing, &dangling).expect("リンクを作れる");
        create_at(&dangling, zz_core::config::TEMPLATE).expect("あるので何もしない");
        assert!(!missing.exists(), "指す先を作らない");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// テーマを書くと、`preset` の行だけが替わる。シンボリックリンクなら、リンクのまま残り、指す先のファイルが替わる
    #[cfg(unix)]
    #[test]
    fn a_theme_is_written_through_a_link_and_the_link_stays() {
        let dir = temp_dir("theme-link");
        let target = dir.join("dotfiles").join("zz.toml");
        std::fs::create_dir_all(target.parent().expect("親がある")).expect("作れる");
        std::fs::write(
            &target,
            "# mine
[theme]
preset = \"zz\"  # dark
",
        )
        .expect("書ける");
        let link = dir.join("zz").join("config.toml");
        std::fs::create_dir_all(link.parent().expect("親がある")).expect("作れる");
        std::os::unix::fs::symlink(&target, &link).expect("リンクを作れる");
        let name = NonBlank::parse("One Light").expect("空でない");
        write_theme_at(&link, &name).expect("書ける");
        assert_eq!(std::fs::read_link(&link).expect("リンク"), target);
        assert_eq!(
            std::fs::read_to_string(&target).expect("読める"),
            "# mine\n[theme]\npreset = \"One Light\"  # dark\n"
        );
        // 指す先がないリンクには書かない（指す先を作らない）
        let missing = dir.join("dotfiles").join("missing.toml");
        let dangling = dir.join("zz").join("dangling.toml");
        std::os::unix::fs::symlink(&missing, &dangling).expect("リンクを作れる");
        write_theme_at(&dangling, &name).expect_err("指す先がない");
        assert!(!missing.exists(), "指す先を作らない");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 書けない場所（読み取り専用のフォルダの中のファイル）なら、書かずにわけを返す
    #[cfg(unix)]
    #[test]
    fn a_theme_in_a_read_only_folder_is_not_written() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = temp_dir("theme-read-only");
        let store = dir.join("store");
        std::fs::create_dir_all(&store).expect("作れる");
        let file = store.join("zz.toml");
        std::fs::write(&file, "[theme]\n").expect("書ける");
        std::fs::set_permissions(&store, std::fs::Permissions::from_mode(0o555))
            .expect("変えられる");
        let name = NonBlank::parse("zz").expect("空でない");
        let result = write_theme_at(&file, &name);
        std::fs::set_permissions(&store, std::fs::Permissions::from_mode(0o755)).expect("戻せる");
        result.expect_err("書けない");
        assert_eq!(std::fs::read_to_string(&file).expect("読める"), "[theme]\n");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 試験用の土台も、本物と同じく、ないときだけひな形を書いて場所を返す
    #[test]
    fn the_test_host_writes_the_template_only_when_missing() {
        use crate::host::Host as _;
        let host = crate::host::memory::MemoryHost::default().with_config_path("/zz/config.toml");
        assert_eq!(
            smol::block_on(host.make_config()).expect("作れる"),
            PathBuf::from("/zz/config.toml")
        );
        assert_eq!(
            host.config_text().as_deref(),
            Some(zz_core::config::TEMPLATE)
        );
        host.write_config("keymap = \"plain\"\n");
        smol::block_on(host.make_config()).expect("ある");
        assert_eq!(host.config_text().as_deref(), Some("keymap = \"plain\"\n"));
        // 置き場所が決まらなければ、作らない
        smol::block_on(crate::host::memory::MemoryHost::default().make_config())
            .expect_err("置き場所がない");
    }

    /// 設定フォルダを作れないときは、書かずにわけを返す
    #[test]
    fn creating_in_a_folder_that_is_not_there_fails() {
        let dir = temp_dir("unwritable");
        // フォルダの名前のところにファイルがあるので、フォルダは作れない
        let blocker = dir.join("blocked");
        std::fs::write(&blocker, "").expect("書ける");
        create_at(&blocker.join("config.toml"), "").expect_err("作れない");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 起動のときの行: 使える設定は問題の数だけ、使えない設定は `warn` でわけ（構文の誤りの行と列）を足す。
    /// TOML の誤りの文が引く値は、わけに入らない
    #[test]
    fn the_loaded_line_counts_problems_and_names_the_reason_without_values() {
        let usable = from_text("[editor]\nfont_size = \"secret-value\"\n");
        assert_eq!(usable.unusable_reason(), None);
        let reason = from_text("[editor]\nsecret-key = = 1\n").unusable_reason();
        assert_eq!(
            reason,
            Some(UnusableReason::Syntax {
                line: 2,
                column: 14
            })
        );
        let lines = capture_log(|| {
            log_loaded(1, None);
            log_loaded(1, reason.as_ref());
        });
        let texts: Vec<_> = lines
            .iter()
            .map(|line| (line.level, line.text.as_str()))
            .collect();
        assert_eq!(
            texts,
            [
                (log::Level::Info, "config.loaded problems=1"),
                (
                    log::Level::Warn,
                    "config.loaded problems=1 usable=false reason=syntax line=2 column=14"
                ),
            ]
        );
        assert_eq!(
            UnusableReason::Unreadable("Permission denied (os error 13)".into()).to_string(),
            r#"unreadable error="Permission denied (os error 13)""#
        );
    }
}
