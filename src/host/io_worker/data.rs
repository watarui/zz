//! 設定フォルダ・状態フォルダ・データフォルダの仕事（[`super::FileJob::Data`]）。
//!
//! どれも、扱うファイルの場所を、頼む側でなく I/O ワーカーの持つ場所（[`Places`]）から決める。レーンは扱うファイルの
//! パス。いくつかのファイルをまとめて扱う仕事（テーマと言語の定義を読む・入力の記録・セッションの書き出し）は、
//! そのフォルダのパスにする。

use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use zz_core::app::recent_commands::RecentCommands;
use zz_core::app::recent_files::RecentFiles;
use zz_core::app::setup::SetupChoice;
use zz_core::app::state_file::StateFile;
use zz_core::app::usage::{UsageDelta, UsageTotals};
use zz_core::cli::Launch;
use zz_core::i18n::Message;

use super::{LaneKey, Places, Reply};
use crate::host::config_file::Loaded;
use crate::host::definitions::Definitions;
use crate::host::recording_store::RecordingFiles;
use crate::host::session::Session;
use crate::host::{recent_store, recording_store, usage_store};

/// 設定フォルダ・状態フォルダ・データフォルダの仕事 1 回分: 何をするかと、結果の返し先
#[derive(Debug)]
pub enum DataJob {
    /// 設定ファイルの更新日時を取る（確かめるだけの仕事: 設定の監視）
    ConfigModified { reply: Reply<Option<SystemTime>> },
    /// 設定ファイルを読んで解釈する
    ReadConfig { reply: Reply<Loaded> },
    /// 設定ファイルの生の文字列を読む（なければ `None`。入力の記録に写す）
    ReadConfigText {
        reply: Reply<std::io::Result<Option<String>>>,
    },
    /// 設定ファイルがなければひな形を書く。設定ファイルの場所を返す
    MakeConfig {
        reply: Reply<Result<PathBuf, Message>>,
    },
    /// テーマと言語の定義を読む（言語の定義は解析して一覧にする）
    ReadDefinitions { reply: Reply<Definitions> },
    /// 同梱のテーマを、設定フォルダにないものだけ書き出す（起動のとき）
    WriteBundledThemes { reply: Reply<Vec<Message>> },
    /// 状態ファイルを読む
    ReadState { reply: Reply<StateFile> },
    /// 状態ファイルを書く（中身を丸ごと置き換える書く仕事）
    SaveState {
        state: StateFile,
        reply: Reply<Result<(), Message>>,
    },
    /// 状態ファイルを読み、選んだ値を入れて書く（読んでから書くまでを 1 つの仕事にし、ほかの書き込みを挟まない）
    ChangeState {
        change: StateChange,
        reply: Reply<Result<(), Message>>,
    },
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
    /// 使用回数の累計を読む
    ReadUsage { reply: Reply<UsageTotals> },
    /// 使用回数の増分を累計に足して書き戻し、足したあとの累計を返す
    AddUsage {
        delta: UsageDelta,
        reply: Reply<std::io::Result<UsageTotals>>,
    },
    /// 入力の記録のフォルダを新しく作って書き、作ったフォルダを返す
    SaveRecording {
        files: RecordingFiles,
        reply: Reply<std::io::Result<PathBuf>>,
    },
    /// 入力の記録の `scene.toml` を書き直す
    RewriteRecording {
        folder: PathBuf,
        scene: String,
        reply: Reply<std::io::Result<()>>,
    },
    /// 入力の記録のフォルダを消す
    RemoveRecording {
        folder: PathBuf,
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
    ReadConfigText,
    MakeConfig,
    ReadDefinitions,
    WriteBundledThemes,
    ReadState,
    SaveState,
    ChangeState,
    ReadRecent,
    SaveRecent,
    ReadRecentCommands,
    SaveRecentCommands,
    ReadUsage,
    AddUsage,
    SaveRecording,
    RewriteRecording,
    RemoveRecording,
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

/// 状態ファイルに入れる、選んだ値（[`DataJob::ChangeState`]）
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StateChange {
    /// 選んだ値だけを入れる（テーマの選択・途中で閉じた初期設定。済ませた印は変えない）
    Choose(Vec<SetupChoice>),
    /// 選んだ値を入れ、初期設定を済ませた印も付ける（1 つも選んでいなくても）
    FinishSetup(Vec<SetupChoice>),
}

impl StateChange {
    /// 読んだ状態ファイル `state` に入れたもの
    pub fn apply_to(&self, state: StateFile) -> StateFile {
        match self {
            Self::Choose(choices) => state.with_choices(choices),
            Self::FinishSetup(choices) => state.finished_setup(choices),
        }
    }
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
            Self::ReadConfigText { .. } => DataKind::ReadConfigText,
            Self::MakeConfig { .. } => DataKind::MakeConfig,
            Self::ReadDefinitions { .. } => DataKind::ReadDefinitions,
            Self::WriteBundledThemes { .. } => DataKind::WriteBundledThemes,
            Self::ReadState { .. } => DataKind::ReadState,
            Self::SaveState { .. } => DataKind::SaveState,
            Self::ChangeState { .. } => DataKind::ChangeState,
            Self::ReadRecent { .. } => DataKind::ReadRecent,
            Self::SaveRecent { .. } => DataKind::SaveRecent,
            Self::ReadRecentCommands { .. } => DataKind::ReadRecentCommands,
            Self::SaveRecentCommands { .. } => DataKind::SaveRecentCommands,
            Self::ReadUsage { .. } => DataKind::ReadUsage,
            Self::AddUsage { .. } => DataKind::AddUsage,
            Self::SaveRecording { .. } => DataKind::SaveRecording,
            Self::RewriteRecording { .. } => DataKind::RewriteRecording,
            Self::RemoveRecording { .. } => DataKind::RemoveRecording,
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
            Self::ReadConfigText { reply } => reply.is_closed(),
            Self::ReadDefinitions { reply } => reply.is_closed(),
            Self::ReadState { reply } => reply.is_closed(),
            Self::ReadRecent { reply, .. } => reply.is_closed(),
            Self::ReadRecentCommands { reply } => reply.is_closed(),
            Self::ReadUsage { reply } => reply.is_closed(),
            Self::MakeConfig { .. }
            | Self::WriteBundledThemes { .. }
            | Self::SaveState { .. }
            | Self::ChangeState { .. }
            | Self::SaveRecent { .. }
            | Self::SaveRecentCommands { .. }
            | Self::AddUsage { .. }
            | Self::SaveRecording { .. }
            | Self::RewriteRecording { .. }
            | Self::RemoveRecording { .. }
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
            Self::ConfigModified | Self::ReadConfig | Self::ReadConfigText | Self::MakeConfig => {
                places.config_file.clone()
            }
            Self::ReadDefinitions | Self::WriteBundledThemes => places.config_dir.clone(),
            Self::ReadState | Self::SaveState | Self::ChangeState => places.state_file.clone(),
            Self::ReadRecent | Self::SaveRecent => data_file(recent_store::FILE_NAME),
            Self::ReadRecentCommands | Self::SaveRecentCommands => {
                data_file(recent_store::COMMANDS_FILE_NAME)
            }
            Self::ReadUsage | Self::AddUsage => data_file(usage_store::FILE_NAME),
            Self::SaveRecording | Self::RewriteRecording | Self::RemoveRecording => {
                data_file(recording_store::DIR_NAME)
            }
            Self::PersistSession | Self::OpenSession => places.data_dir.clone(),
        }
    }

    /// 同じレーンに同じ種類の仕事が待っているときのまとめ方
    pub const fn merging(self) -> Merging {
        match self {
            Self::ConfigModified => Merging::CheckOnly,
            Self::SaveState
            | Self::SaveRecent
            | Self::SaveRecentCommands
            | Self::PersistSession => Merging::Replace,
            Self::ReadConfig
            | Self::ReadConfigText
            | Self::MakeConfig
            | Self::ReadDefinitions
            | Self::WriteBundledThemes
            | Self::ReadState
            | Self::ChangeState
            | Self::ReadRecent
            | Self::ReadRecentCommands
            | Self::ReadUsage
            | Self::AddUsage
            | Self::SaveRecording
            | Self::RewriteRecording
            | Self::RemoveRecording
            | Self::OpenSession => Merging::Never,
        }
    }
}

/// 本物の環境で仕事を実行して、結果を返す（待つ側がもういなければ、結果は捨てる）
pub fn run(job: DataJob, context: &super::Context) {
    use crate::host::{config_file, definitions, session, state_store};
    match job {
        DataJob::ConfigModified { reply } => {
            let _ = reply.try_send(config_file::modified());
        }
        DataJob::ReadConfig { reply } => {
            let _ = reply.try_send(config_file::load());
        }
        DataJob::ReadConfigText { reply } => {
            let _ = reply.try_send(config_file::text());
        }
        DataJob::MakeConfig { reply } => {
            let _ = reply.try_send(config_file::ensure());
        }
        DataJob::ReadDefinitions { reply } => {
            let _ = reply.try_send(definitions::read());
        }
        DataJob::WriteBundledThemes { reply } => {
            let _ = reply.try_send(definitions::write_bundled_themes());
        }
        DataJob::ReadState { reply } => {
            let _ = reply.try_send(state_store::load());
        }
        DataJob::SaveState { state, reply } => {
            let saved = state_store::save_to(context.places.state_file.as_deref(), &state);
            let _ = reply.try_send(saved);
        }
        DataJob::ChangeState { change, reply } => {
            let path = context.places.state_file.as_deref();
            let state = path.map_or_else(StateFile::default, state_store::load_at);
            let saved = state_store::save_to(path, &change.apply_to(state));
            let _ = reply.try_send(saved);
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
        DataJob::ReadUsage { reply } => {
            let _ = reply.try_send(usage_store::load());
        }
        DataJob::AddUsage { delta, reply } => {
            let _ = reply.try_send(context.usage.merge(&delta));
        }
        DataJob::SaveRecording { files, reply } => {
            let _ = reply.try_send(recording_store::save(&files));
        }
        DataJob::RewriteRecording {
            folder,
            scene,
            reply,
        } => {
            let _ = reply.try_send(recording_store::rewrite_scene(&folder, &scene));
        }
        DataJob::RemoveRecording { folder, reply } => {
            let _ = reply.try_send(recording_store::remove(&folder));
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
