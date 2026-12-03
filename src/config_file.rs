//! 設定ファイル（`config.toml`）を読む。中身の解釈は `zz-core` の `config::parse`。

use zz_core::config::{AppConfig, parse};

/// 読んだ設定と、利用者に知らせること（不正な値・壊れたファイル）
pub struct Loaded {
    pub config: AppConfig,
    pub problems: Vec<String>,
}

/// 設定ファイルを読む。ないときはデフォルト値、壊れていればデフォルト値で知らせる
pub fn load() -> Loaded {
    let Some(path) = crate::paths::config_file() else {
        return defaults(Vec::new());
    };
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return defaults(Vec::new());
        }
        Err(error) => return defaults(vec![format!("{} を読めません: {error}", path.display())]),
    };
    match parse(&text) {
        Ok(outcome) => Loaded {
            config: outcome.config,
            problems: outcome
                .warnings
                .into_iter()
                .map(|warning| format!("config.toml の {}: {}", warning.key, warning.message))
                .collect(),
        },
        Err(error) => defaults(vec![error.to_string()]),
    }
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
