//! 設定ファイル（`config.toml`）を読む。中身の解釈は `zz-core` の `config::parse`。

use crate::i18n::{t, tf};
use zz_core::config::{AppConfig, parse};

/// 読んだ設定と、利用者に知らせること（不正な値・壊れたファイル）
pub struct Loaded {
    pub config: AppConfig,
    pub problems: Vec<String>,
}

/// 設定ファイルを読む。ないときはデフォルト値、壊れていればデフォルト値で知らせる
pub fn load() -> Loaded {
    let _span = crate::telemetry::span("config.load");
    let Some(path) = crate::paths::config_file() else {
        return defaults(Vec::new());
    };
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return defaults(Vec::new());
        }
        Err(error) => return defaults(vec![tf!("Cannot read {}: {}", path.display(), error)]),
    };
    match parse(&text) {
        Ok(outcome) => Loaded {
            config: outcome.config,
            problems: outcome
                .warnings
                .into_iter()
                .map(|warning| {
                    tf!(
                        "config.toml: {}: {}",
                        warning.key,
                        crate::i18n::render(&warning.message)
                    )
                })
                .collect(),
        },
        Err(error) => defaults(vec![error.to_string()]),
    }
}

/// 設定ファイルがなければひな形を書く。設定ファイルの場所を返す
pub fn ensure() -> Result<std::path::PathBuf, String> {
    let path = crate::paths::config_file()
        .ok_or_else(|| t("Cannot locate the settings file (HOME is not set)").to_string())?;
    if path.exists() {
        return Ok(path);
    }
    let write = || -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(&path, zz_core::config::TEMPLATE)
    };
    write().map_err(|error| tf!("Cannot create {}: {}", path.display(), error))?;
    Ok(path)
}

/// 設定ファイルの `[section]` の `key` を文字列の値に書き換える（なければひな形を作ってから）。
/// コメントやほかの値はそのまま残す
pub fn set_string(section: &str, key: &str, value: &str) -> Result<(), String> {
    let path = ensure()?;
    let text = std::fs::read_to_string(&path)
        .map_err(|error| tf!("Cannot read {}: {}", path.display(), error))?;
    let edited = zz_core::config::edit::set_string(&text, section, key, value);
    std::fs::write(&path, edited).map_err(|error| tf!("Cannot write {}: {}", path.display(), error))
}

/// 設定ファイルの更新日時（変わったかを見るため。ないときは `None`）
pub fn modified() -> Option<std::time::SystemTime> {
    let path = crate::paths::config_file()?;
    std::fs::metadata(path)
        .and_then(|meta| meta.modified())
        .ok()
}

fn defaults(problems: Vec<String>) -> Loaded {
    Loaded {
        config: AppConfig::default(),
        problems,
    }
}
