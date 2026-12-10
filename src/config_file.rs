//! 設定ファイル（`config.toml`）を読む。中身の解釈は `zz-core` の `config::parse`。
//!
//! 起動のときに読んだことは `config.loaded`（[`log_loaded`]）、読み直したことは `config.reloaded` /
//! `config.reload_failed`（`workspace::config_watch`）の行に書く。どれも問題の数と使えないわけ（構文の誤りの
//! 行と列）だけで、設定の中身（キーの名前・値・TOML の誤りの文）は書かない（知らせの文にだけ入る）

use std::fmt;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use crate::i18n::tf;
use zz_core::app::setup::{self, SetupChoice};
use zz_core::config::edit::Edited;
use zz_core::config::{AppConfig, ConfigError, parse};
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

/// 設定ファイルの場所と、この起動で自分が作ったか（[`ensure`]）
#[derive(Debug)]
pub struct ConfigFile {
    /// 設定ファイルの場所
    pub path: PathBuf,
    /// この起動で自分が作ったか
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "初めての起動を見分けるための印だけを先に作った。起動の準備はまだ読んでいない（テストは読む）"
        )
    )]
    pub creation: Creation,
}

/// 設定ファイルを、この起動で自分が作ったか。
///
/// 自分が作ったことが「初めての起動」の印（ファイルがあるかを見て決めると、同じときに起動した zz が 2 つとも
/// 「なかった」と見て、両方が初期設定を出しうる）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Creation {
    /// 自分が作った（= 初めての起動）
    Created,
    /// もうあった（ほかの zz が今まさに作ったときも、こちら）
    Existed,
}

/// 設定ファイルがなければひな形を書く。設定ファイルの場所と、自分が作れたかどうかを返す
pub fn ensure() -> Result<ConfigFile, Message> {
    let path = crate::paths::config_file()
        .ok_or_else(|| Message::new("Cannot locate the settings file (HOME is not set)"))?;
    let creation = create_at(&path, zz_core::config::TEMPLATE)
        .map_err(|error| message!("Cannot create {}: {}", path.display(), error))?;
    Ok(ConfigFile { path, creation })
}

/// `path` に設定ファイルがなければ、`initial` を中身にして作る。自分が作れたかどうかを返す。
///
/// 作るのは [`std::fs::File::create_new`]（なければ作る、あれば誤りを返す、を OS に 1 つの操作としてさせる）。
/// 「あるか」を見てから書くのと違って、同じときに起動した zz がいくつあっても、作れるのは 1 つだけになる
fn create_at(path: &Path, initial: &str) -> std::io::Result<Creation> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    match std::fs::File::create_new(path) {
        Ok(mut file) => {
            file.write_all(initial.as_bytes())?;
            file.sync_all()?;
            Ok(Creation::Created)
        }
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => Ok(Creation::Existed),
        Err(error) => Err(error),
    }
}

/// 設定ファイルの `[section]` の `key` を文字列の値に書き換える（なければひな形を作ってから）。
/// コメントやほかの値はそのまま残す
pub fn set_string(section: &str, key: &str, value: &str) -> Result<(), WriteProblem> {
    rewrite(|text| zz_core::config::edit::set_string(text, section, key, value))
}

/// 設定ファイルのいちばん上（どの節よりも前）の `key` を文字列の値に書き換える（なければひな形を作ってから）。
/// コメントやほかの値はそのまま残す
pub fn set_root_string(key: &str, value: &str) -> Result<(), WriteProblem> {
    rewrite(|text| zz_core::config::edit::set_root_string(text, key, value))
}

/// 選んだ値を、設定ファイルに 1 回で書く（初期設定の 3 つ・テーマの選択の 1 つ）
pub fn write_choices(choices: &[SetupChoice]) -> Result<(), WriteProblem> {
    rewrite(|text| setup::written_into(text, choices))
}

/// 設定ファイルを読み、`edit` で書き換えた文を書く（なければひな形を作ってから）。
///
/// 書くのは、読んだ文に当てたものを 1 回だけ（覚えている文には当てない。選んでから書くまでの間に、ほかから
/// 書き換えられた分を落とさないため）。書き込みはアトミック（[`write_atomically`]）
fn rewrite(edit: impl FnOnce(&str) -> Edited) -> Result<(), WriteProblem> {
    let ConfigFile { path, .. } = ensure()
        .map_err(|problem| WriteProblem::Io(crate::i18n::render(&problem)))?;
    let text = std::fs::read_to_string(&path)
        .map_err(|error| WriteProblem::Io(tf!("Cannot read {}: {}", path.display(), error)))?;
    let Some(text) = edit(&text).text() else {
        return Err(WriteProblem::Unwritable);
    };
    write_atomically(&path, &text)
        .map_err(|error| WriteProblem::Io(tf!("Cannot write {}: {}", path.display(), error)))
}

/// 設定ファイルを置き換える。
///
/// 同じフォルダに一時ファイルを作って書き切ってから `rename` で置き換えるので、途中で落ちても、切り詰めた
/// 設定ファイルは残らない（次の起動で読めない設定にならない）。一時ファイルの名前はこの起動のものにするので、
/// ほかの zz が同時に書いても混ざらない
fn write_atomically(path: &Path, text: &str) -> std::io::Result<()> {
    let name = path.file_name().unwrap_or_default();
    let mut temp = name.to_os_string();
    temp.push(format!(".{}.new", std::process::id()));
    let temp = path.with_file_name(temp);
    let written = (|| -> std::io::Result<()> {
        let mut file = std::fs::File::create(&temp)?;
        file.write_all(text.as_bytes())?;
        file.sync_all()
    })();
    if let Err(error) = written.and_then(|()| std::fs::rename(&temp, path)) {
        // 置き換えられなかった一時ファイルは残さない（設定フォルダにごみを置かない）
        let _ = std::fs::remove_file(&temp);
        return Err(error);
    }
    Ok(())
}

/// 設定ファイルに書けなかったわけ
pub enum WriteProblem {
    /// 場所が決まらない・読めない・書けない（知らせる文は OS のエラーの文を含みうる）
    Io(String),
    /// 行の置き換えでは書けない書き方だった（何も変えていない）
    Unwritable,
}

impl WriteProblem {
    /// ログに書く名前（`setup.write_failed reason=`）
    pub const fn reason(&self) -> &'static str {
        match self {
            Self::Io(_) => "io",
            Self::Unwritable => "unwritable",
        }
    }

    /// 利用者に知らせる文（今の言語）
    pub fn text(self) -> String {
        match self {
            Self::Io(text) => text,
            Self::Unwritable => {
                crate::i18n::t("The settings file is written in a form zz cannot edit").to_string()
            }
        }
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

    /// 設定ファイルは、なければ作り、あれば中身を変えない。作れたのは「まだなかった」ときだけ
    /// （これが「初めての起動」の印）
    #[test]
    fn creating_the_settings_file_tells_whether_it_was_new() {
        let dir = temp_dir("create");
        let path = dir.join("sub").join("config.toml");
        assert_eq!(
            create_at(&path, "keymap = \"plain\"\n").expect("作れる"),
            Creation::Created
        );
        assert_eq!(
            std::fs::read_to_string(&path).expect("読める"),
            "keymap = \"plain\"\n"
        );
        // 2 度目は作らない（中身も上書きしない）
        assert_eq!(
            create_at(&path, "keymap = \"vim\"\n").expect("作れる"),
            Creation::Existed
        );
        assert_eq!(
            std::fs::read_to_string(&path).expect("読める"),
            "keymap = \"plain\"\n"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 同じときに zz をいくつ起動しても、設定ファイルを作れるのは 1 つだけ（初期設定を出すのも 1 つだけ）
    #[test]
    fn only_one_of_many_launches_creates_the_settings_file() {
        let dir = temp_dir("race");
        let path = dir.join("config.toml");
        let created: usize = std::thread::scope(|scope| {
            let launches: Vec<_> = (0..8)
                .map(|_| scope.spawn(|| create_at(&path, zz_core::config::TEMPLATE)))
                .collect();
            launches
                .into_iter()
                // 起動の 1 つだけが、作れたと言う
                .filter_map(|launch| launch.join().ok())
                .filter(|outcome| matches!(outcome, Ok(Creation::Created)))
                .count()
        });
        assert_eq!(created, 1);
        assert_eq!(
            std::fs::read_to_string(&path).expect("読める"),
            zz_core::config::TEMPLATE
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 書き込みは置き換え: 書き切ってから入れ替えるので、一時ファイルは残らない
    #[test]
    fn writing_replaces_the_file_and_leaves_no_temporary_file() {
        let dir = temp_dir("write");
        let path = dir.join("config.toml");
        std::fs::write(&path, "keymap = \"vim\"\n").expect("書ける");
        write_atomically(&path, "keymap = \"plain\"\n").expect("置き換えられる");
        assert_eq!(
            std::fs::read_to_string(&path).expect("読める"),
            "keymap = \"plain\"\n"
        );
        let left: Vec<PathBuf> = std::fs::read_dir(&dir)
            .expect("フォルダを読める")
            .filter_map(|entry| entry.ok().map(|entry| entry.path()))
            .collect();
        assert_eq!(left, [path]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 試験用の土台も、本物と同じく「自分が作れたか」を返す（初めての起動の判定が、テストでも同じ道を通る）
    #[test]
    fn the_test_host_tells_whether_it_created_the_settings_file() {
        use crate::host::Host as _;
        let host = crate::host::memory::MemoryHost::default().with_config_path("/zz/config.toml");
        let created = host.ensure_config().expect("作れる");
        assert_eq!(created.creation, Creation::Created);
        assert_eq!(created.path, PathBuf::from("/zz/config.toml"));
        // 2 度目はもうある（= 初めての起動ではない）
        assert_eq!(
            host.ensure_config().expect("ある").creation,
            Creation::Existed
        );
        // 置き場所が決まらなければ、作れたとも、もうあったとも言わない
        crate::host::memory::MemoryHost::default()
            .ensure_config()
            .expect_err("置き場所がない");
    }

    /// 設定フォルダがない・書けないときは、書かずにわけを返す
    #[test]
    fn writing_into_a_folder_that_is_not_there_fails() {
        let dir = temp_dir("unwritable");
        // フォルダの名前のところにファイルがあるので、フォルダは作れない
        let blocker = dir.join("blocked");
        std::fs::write(&blocker, "").expect("書ける");
        // 「もうある」と取り違えず、誤りとして返す（初めての起動とも、2 度目の起動とも言わない）
        create_at(&blocker.join("config.toml"), "").expect_err("作れない");
        assert!(
            write_atomically(&blocker.join("config.toml"), "keymap = \"plain\"\n").is_err(),
            "書けない"
        );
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
