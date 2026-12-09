//! 設定ファイル（`config.toml`）を読む。中身の解釈は `zz-core` の `config::parse`。

use crate::i18n::tf;
use zz_core::config::{AppConfig, parse};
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
    /// 読めない・構文に誤りがある。中身は 1 つも使わない
    Unusable { problem: Message },
}

impl Loaded {
    /// 起動するとき: 使えなければデフォルト値で始めて、そのことを知らせる
    pub fn or_defaults(self) -> (AppConfig, Vec<Message>) {
        match self {
            Self::Usable { config, problems } => (*config, problems),
            Self::Unusable { problem } => (AppConfig::default(), vec![problem]),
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
        Err(error) => Loaded::Unusable {
            problem: error.message(),
        },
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
    let path = ensure().map_err(|problem| crate::i18n::render(&problem))?;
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

/// 設定ファイルがないとき
pub fn defaults() -> Loaded {
    Loaded::Usable {
        config: Box::default(),
        problems: Vec::new(),
    }
}
