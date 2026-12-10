//! 設定ファイル（`config.toml`）を読む。中身の解釈は `zz-core` の `config::parse`。
//!
//! 起動のときに読んだことは `config.loaded`（[`log_loaded`]）、読み直したことは `config.reloaded` /
//! `config.reload_failed`（`workspace::config_watch`）の行に書く。どれも問題の数と使えないわけ（構文の誤りの
//! 行と列）だけで、設定の中身（キーの名前・値・TOML の誤りの文）は書かない（知らせの文にだけ入る）

use std::fmt;
use std::io::Write as _;
use std::path::Path;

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

/// 設定ファイルがなければひな形を書く。設定ファイルの場所を返す
pub fn ensure() -> Result<std::path::PathBuf, Message> {
    let path = crate::paths::config_file()
        .ok_or_else(|| Message::new("Cannot locate the settings file (HOME is not set)"))?;
    if path.exists() {
        return Ok(path);
    }
    let write = || -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(&path, zz_core::config::TEMPLATE)
    };
    write().map_err(|error| message!("Cannot create {}: {}", path.display(), error))?;
    Ok(path)
}

/// 設定ファイルの `[section]` の `key` を文字列の値に書き換える（なければひな形を作ってから）。
/// コメントやほかの値はそのまま残す
pub fn set_string(section: &str, key: &str, value: &str) -> Result<(), String> {
    rewrite(|text| zz_core::config::edit::set_string(text, section, key, value))
}

/// 設定ファイルのいちばん上（どの節よりも前）の `key` を文字列の値に書き換える（なければひな形を作ってから）。
/// コメントやほかの値はそのまま残す
pub fn set_root_string(key: &str, value: &str) -> Result<(), String> {
    rewrite(|text| zz_core::config::edit::set_root_string(text, key, value))
}

/// 選んだ値を、設定ファイルに 1 回で書く（初期設定の 3 つ・テーマの選択の 1 つ）
pub fn write_choices(choices: &[SetupChoice]) -> Result<(), String> {
    rewrite(|text| setup::written_into(text, choices))
}

/// 設定ファイルを読み、`edit` で書き換えた文を書く（なければひな形を作ってから）。
///
/// 書くのは、読んだ文に当てたものを 1 回だけ（覚えている文には当てない。選んでから書くまでの間に、ほかから
/// 書き換えられた分を落とさないため）。書き込みはアトミック（[`write_atomically`]）
fn rewrite(edit: impl FnOnce(&str) -> Edited) -> Result<(), String> {
    let path = ensure().map_err(|problem| crate::i18n::render(&problem))?;
    let text = std::fs::read_to_string(&path)
        .map_err(|error| tf!("Cannot read {}: {}", path.display(), error))?;
    let Some(text) = edit(&text).text() else {
        return Err(unwritable());
    };
    write_atomically(&path, &text).map_err(|error| tf!("Cannot write {}: {}", path.display(), error))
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

/// 行の置き換えでは書けない書き方の設定ファイルだった、と知らせる文
pub fn unwritable() -> String {
    crate::i18n::t("The settings file is written in a form zz cannot edit").to_string()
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
