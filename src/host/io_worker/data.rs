//! 設定フォルダ・データフォルダの仕事（[`super::FileJob::Data`]）。
//!
//! どれも、扱うファイルの場所を、頼む側でなく I/O ワーカーの持つ場所（[`Places`]）から決める。レーンは扱うファイルの
//! パス。いくつかのファイルをまとめて扱う仕事（テーマと言語の定義を読む・セッションの書き出し）は、
//! そのフォルダのパスにする。

use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use zz_core::app::palette_choices::PaletteChoices;
use zz_core::app::recent_commands::RecentCommands;
use zz_core::app::recent_files::RecentFiles;
use zz_core::cli::Launch;
use zz_core::config::NonBlank;
use zz_core::i18n::Message;

use super::{LaneKey, Places, Reply};
use crate::host::config_file::Loaded;
use crate::host::definitions::Definitions;
use crate::host::recent_store;
use crate::host::session::Session;

/// 設定フォルダ・データフォルダの仕事 1 回分: 何をするかと、結果の返し先
#[derive(Debug)]
pub enum DataJob {
    /// 設定ファイルの更新日時を取る（確かめるだけの仕事: 設定の監視）
    ConfigModified { reply: Reply<Option<SystemTime>> },
    /// 設定ファイルを読んで解釈する
    ReadConfig { reply: Reply<Loaded> },
    /// 設定ファイルがなければひな形を書く。設定ファイルの場所を返す
    MakeConfig {
        reply: Reply<Result<PathBuf, Message>>,
    },
    /// テーマのパレットで決めたテーマを、設定ファイルの `[theme]` の `preset` に書く（中身を丸ごと置き換える書く仕事）
    WriteTheme {
        name: NonBlank,
        reply: Reply<Result<PathBuf, Message>>,
    },
    /// テーマと言語の定義を読む（言語の定義は解析して一覧にする）
    ReadDefinitions { reply: Reply<Definitions> },
    /// 同梱のテーマを、設定フォルダにないものだけ書き出す（起動のとき）
    WriteBundledThemes { reply: Reply<Vec<Message>> },
    /// 最近使ったファイルを `limit` 個まで読む
    ReadRecent {
        limit: usize,
        reply: Reply<RecentFiles>,
    },
    /// 最近使ったファイルを書く（中身を丸ごと置き換える書く仕事）
    SaveRecent {
        recent: RecentFiles,
        reply: Reply<std::io::Result<()>>,
    },
    /// パレットで最近実行したコマンドを読む
    ReadRecentCommands { reply: Reply<RecentCommands> },
    /// パレットで最近実行したコマンドを書く（中身を丸ごと置き換える書く仕事）
    SaveRecentCommands {
        recent: RecentCommands,
        reply: Reply<std::io::Result<()>>,
    },
    /// すべてを検索で打った文字と選んだ候補を読む
    ReadPaletteChoices { reply: Reply<PaletteChoices> },
    /// すべてを検索で打った文字と選んだ候補を書く（中身を丸ごと置き換える書く仕事）
    SavePaletteChoices {
        choices: PaletteChoices,
        reply: Reply<std::io::Result<()>>,
    },
    /// セッションを書き出す（中身を丸ごと置き換える書く仕事）
    PersistSession {
        session: Box<Session>,
        reply: Reply<SessionWritten>,
    },
    /// 起動のときに、セッションの持ち主になって読む（`crate::host::session::open`）
    OpenSession {
        launch: Launch,
        reply: Reply<OpenedSession>,
    },
}

/// 仕事の種類（[`DataJob`] の中身を除いたもの）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DataKind {
    ConfigModified,
    ReadConfig,
    MakeConfig,
    WriteTheme,
    ReadDefinitions,
    WriteBundledThemes,
    ReadRecent,
    SaveRecent,
    ReadRecentCommands,
    SaveRecentCommands,
    ReadPaletteChoices,
    SavePaletteChoices,
    PersistSession,
    OpenSession,
}

/// 同じレーンに同じ種類の仕事が待っているときのまとめ方（[`super::enqueue`]）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Merging {
    /// 確かめるだけの仕事: 同じ仕事が実行中か並んでいれば足さない
    CheckOnly,
    /// 中身を丸ごと置き換える書く仕事: まだ始まっていない同じ仕事を、新しいものに替える
    Replace,
    /// まとめない（後ろに足す）
    Never,
}

/// セッションを書き出した結果と、書くのにかかった時間（次の書き出しまでの待ち時間を決める）
#[derive(Debug)]
pub struct SessionWritten {
    pub result: std::io::Result<()>,
    pub took: Duration,
}

/// 起動のときに読んだセッション: ウインドウの起動の種類と、戻すセッションと、知らせること
#[derive(Debug)]
pub struct OpenedSession {
    pub launch: Launch,
    pub session: Option<Session>,
    pub problems: Vec<Message>,
}

impl DataJob {
    pub fn kind(&self) -> DataKind {
        match self {
            Self::ConfigModified { .. } => DataKind::ConfigModified,
            Self::ReadConfig { .. } => DataKind::ReadConfig,
            Self::MakeConfig { .. } => DataKind::MakeConfig,
            Self::WriteTheme { .. } => DataKind::WriteTheme,
            Self::ReadDefinitions { .. } => DataKind::ReadDefinitions,
            Self::WriteBundledThemes { .. } => DataKind::WriteBundledThemes,
            Self::ReadRecent { .. } => DataKind::ReadRecent,
            Self::SaveRecent { .. } => DataKind::SaveRecent,
            Self::ReadRecentCommands { .. } => DataKind::ReadRecentCommands,
            Self::SaveRecentCommands { .. } => DataKind::SaveRecentCommands,
            Self::ReadPaletteChoices { .. } => DataKind::ReadPaletteChoices,
            Self::SavePaletteChoices { .. } => DataKind::SavePaletteChoices,
            Self::PersistSession { .. } => DataKind::PersistSession,
            Self::OpenSession { .. } => DataKind::OpenSession,
        }
    }

    /// 並べるレーン。場所が決まらなければ（HOME がない）`None`
    pub fn lane(&self, places: &Places) -> Option<LaneKey> {
        self.kind().lane_path(places).map(|path| LaneKey::of(&path))
    }

    /// 始める前に捨ててよいか: 読む仕事で、結果を待つ側がもういない。書く仕事と、セッションの持ち主になる仕事は
    /// 捨てない
    pub fn abandoned(&self) -> bool {
        match self {
            Self::ConfigModified { reply } => reply.is_closed(),
            Self::ReadConfig { reply } => reply.is_closed(),
            Self::ReadDefinitions { reply } => reply.is_closed(),
            Self::ReadRecent { reply, .. } => reply.is_closed(),
            Self::ReadRecentCommands { reply } => reply.is_closed(),
            Self::ReadPaletteChoices { reply } => reply.is_closed(),
            Self::MakeConfig { .. }
            | Self::WriteTheme { .. }
            | Self::WriteBundledThemes { .. }
            | Self::SaveRecent { .. }
            | Self::SaveRecentCommands { .. }
            | Self::SavePaletteChoices { .. }
            | Self::PersistSession { .. }
            | Self::OpenSession { .. } => false,
        }
    }
}

impl DataKind {
    /// レーンの鍵にするパス（扱うファイルか、いくつかのファイルをまとめて扱うならそのフォルダ）。場所が決まらなければ
    /// （HOME がない）`None`
    pub fn lane_path(self, places: &Places) -> Option<PathBuf> {
        let data_file = |name: &str| places.data_dir.as_deref().map(|dir| dir.join(name));
        match self {
            Self::ConfigModified | Self::ReadConfig | Self::MakeConfig | Self::WriteTheme => {
                places.config_file.clone()
            }
            Self::ReadDefinitions | Self::WriteBundledThemes => places.config_dir.clone(),
            Self::ReadRecent | Self::SaveRecent => data_file(recent_store::FILE_NAME),
            Self::ReadRecentCommands | Self::SaveRecentCommands => {
                data_file(recent_store::COMMANDS_FILE_NAME)
            }
            Self::ReadPaletteChoices | Self::SavePaletteChoices => {
                data_file(recent_store::CHOICES_FILE_NAME)
            }
            Self::PersistSession | Self::OpenSession => places.data_dir.clone(),
        }
    }

    /// 同じレーンに同じ種類の仕事が待っているときのまとめ方
    pub const fn merging(self) -> Merging {
        match self {
            Self::ConfigModified => Merging::CheckOnly,
            Self::WriteTheme
            | Self::SaveRecent
            | Self::SaveRecentCommands
            | Self::SavePaletteChoices
            | Self::PersistSession => Merging::Replace,
            Self::ReadConfig
            | Self::MakeConfig
            | Self::ReadDefinitions
            | Self::WriteBundledThemes
            | Self::ReadRecent
            | Self::ReadRecentCommands
            | Self::ReadPaletteChoices
            | Self::OpenSession => Merging::Never,
        }
    }
}

/// 本物の環境で仕事を実行して、結果を返す（待つ側がもういなければ、結果は捨てる）
pub fn run(job: DataJob) {
    use crate::host::{config_file, definitions, session};
    match job {
        DataJob::ConfigModified { reply } => {
            let _ = reply.try_send(config_file::modified());
        }
        DataJob::ReadConfig { reply } => {
            let _ = reply.try_send(config_file::load());
        }
        DataJob::MakeConfig { reply } => {
            let _ = reply.try_send(config_file::ensure());
        }
        DataJob::WriteTheme { name, reply } => {
            let _ = reply.try_send(config_file::write_theme(&name));
        }
        DataJob::ReadDefinitions { reply } => {
            let _ = reply.try_send(definitions::read());
        }
        DataJob::WriteBundledThemes { reply } => {
            let _ = reply.try_send(definitions::write_bundled_themes());
        }
        DataJob::ReadRecent { limit, reply } => {
            let _ = reply.try_send(recent_store::load(limit));
        }
        DataJob::SaveRecent { recent, reply } => {
            let _ = reply.try_send(recent_store::save(&recent));
        }
        DataJob::ReadRecentCommands { reply } => {
            let _ = reply.try_send(recent_store::load_commands());
        }
        DataJob::SaveRecentCommands { recent, reply } => {
            let _ = reply.try_send(recent_store::save_commands(&recent));
        }
        DataJob::ReadPaletteChoices { reply } => {
            let _ = reply.try_send(recent_store::load_choices());
        }
        DataJob::SavePaletteChoices { choices, reply } => {
            let _ = reply.try_send(recent_store::save_choices(&choices));
        }
        DataJob::PersistSession { session, reply } => {
            let started = std::time::Instant::now();
            let result = {
                let _span = crate::instrument::span("session.persist");
                session::persist(&session)
            };
            let _ = reply.try_send(SessionWritten {
                result,
                took: started.elapsed(),
            });
        }
        DataJob::OpenSession { launch, reply } => {
            let mut problems = Vec::new();
            let (launch, session) =
                session::open(launch, session::claim, session::load, &mut problems);
            let _ = reply.try_send(OpenedSession {
                launch,
                session,
                problems,
            });
        }
    }
}
