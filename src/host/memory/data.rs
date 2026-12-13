//! 試験用の土台の、設定フォルダ・状態フォルダ・データフォルダの仕事（[`DataJob`]）。記憶の上で実行する

use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::time::{Duration, SystemTime};

use zz_core::app::recent_commands::RecentCommands;
use zz_core::app::recent_files::RecentFiles;
use zz_core::app::state_file::StateFile;
use zz_core::app::tabs::TabId;
use zz_core::app::usage::{UsageDelta, UsageTotals};

use super::{
    CONFIG_FILE, DATA_DIR, MemoryHost, PersistedSession, RECORDINGS_DIR, STATE_FILE,
    SavedRecording, USAGE_TODAY, lock,
};
use crate::host::config_file::Loaded;
use crate::host::definitions::Definitions;
use crate::host::io_worker::{DataJob, DataKind, OpenedSession, Places, SessionWritten};
use crate::host::recording_store::RecordingFiles;
use crate::host::session::{Session, TextRef};

impl MemoryHost {
    /// テストの環境のデータフォルダと設定フォルダのファイルの場所（設定ファイルは、置き場所を決めていればそこ）
    pub(super) fn places(&self) -> Places {
        let config_file = lock(&self.config)
            .path
            .clone()
            .unwrap_or_else(|| PathBuf::from(CONFIG_FILE));
        Places {
            state_file: Some(PathBuf::from(STATE_FILE)),
            config_dir: config_file.parent().map(Path::to_path_buf),
            config_file: Some(config_file),
            data_dir: Some(PathBuf::from(DATA_DIR)),
        }
    }

    /// その種類の仕事が入るレーン（[`Self::hold_lane`]・[`Self::queued`] に渡す）
    pub fn data_lane(&self, kind: DataKind) -> String {
        kind.lane_path(&self.places())
            .map_or_else(String::new, |path| path.display().to_string())
    }

    /// 設定・データのフォルダの仕事を 1 つ記憶の上で実行して、結果を返す
    pub(super) fn run_data(&self, job: DataJob) {
        match job {
            DataJob::ConfigModified { reply } => {
                let _ = reply.try_send(self.config_modified());
            }
            DataJob::ReadConfig { reply } => {
                let _ = reply.try_send(self.load_config());
            }
            DataJob::ReadConfigText { reply } => {
                let _ = reply.try_send(Ok(self.config_text()));
            }
            DataJob::MakeConfig { reply } => {
                let _ = reply.try_send(self.ensure_config());
            }
            // テーマと言語の定義のファイルは置かない（テストは `theme::register`・`languages::install` で足す）。
            // 言語は今の一覧のまま返す（登録しても、ほかのテストが入れた一覧を変えない）
            DataJob::ReadDefinitions { reply } => {
                let _ = reply.try_send(Definitions {
                    themes: Vec::new(),
                    languages: (*crate::languages::current()).clone(),
                    problems: Vec::new(),
                });
            }
            DataJob::WriteBundledThemes { reply } => {
                let _ = reply.try_send(Vec::new());
            }
            DataJob::ReadState { reply } => {
                let _ = reply.try_send(self.load_state());
            }
            DataJob::SaveState { state, reply } => {
                let _ = reply.try_send(self.save_state(&state));
            }
            DataJob::ChangeState { change, reply } => {
                let state = change.apply_to(self.load_state());
                let _ = reply.try_send(self.save_state(&state));
            }
            DataJob::ReadRecent { limit, reply } => {
                let _ = reply.try_send(self.load_recent(limit));
            }
            DataJob::SaveRecent { recent, reply } => {
                self.save_recent(&recent);
                let _ = reply.try_send(Ok(()));
            }
            DataJob::ReadRecentCommands { reply } => {
                let _ = reply.try_send(self.load_recent_commands());
            }
            DataJob::SaveRecentCommands { recent, reply } => {
                *lock(&self.recent_commands) = recent.ids().to_vec();
                let _ = reply.try_send(Ok(()));
            }
            DataJob::ReadUsage { reply } => {
                let _ = reply.try_send(self.load_usage());
            }
            DataJob::AddUsage { delta, reply } => {
                let _ = reply.try_send(self.merge_usage(&delta));
            }
            DataJob::SaveRecording { files, reply } => {
                let _ = reply.try_send(self.save_recording(&files));
            }
            DataJob::RewriteRecording {
                folder,
                scene,
                reply,
            } => {
                let _ = reply.try_send(self.rewrite_recording_now(&folder, &scene));
            }
            DataJob::RemoveRecording { folder, reply } => {
                let _ = reply.try_send(self.remove_recording_now(&folder));
            }
            DataJob::PersistSession { session, reply } => {
                let result = {
                    let _span = crate::instrument::span("session.persist");
                    self.persist_session(&session)
                };
                // 書くのにかかった時間は数えない（待ち時間を延ばすテストは `set_last_took` で入れる）
                let _ = reply.try_send(SessionWritten {
                    result,
                    took: Duration::ZERO,
                });
            }
            // テストはセッションを `Workspace::new` に直に渡すので、ここでは読まない
            DataJob::OpenSession { launch, reply } => {
                let _ = reply.try_send(OpenedSession {
                    launch,
                    session: None,
                    problems: Vec::new(),
                });
            }
        }
    }

    /// 設定ファイルを読む（ないときはデフォルト値）
    fn load_config(&self) -> Loaded {
        match &lock(&self.config).text {
            Some(text) => crate::host::config_file::from_text(text),
            None => crate::host::config_file::defaults(),
        }
    }

    /// 設定ファイルの更新日時の代わり（書き換えた回数の秒。ないときは `None`）
    fn config_modified(&self) -> Option<SystemTime> {
        let config = lock(&self.config);
        config.text.as_ref()?;
        Some(SystemTime::UNIX_EPOCH + Duration::from_secs(config.revision))
    }

    /// 置き場所を決めていれば（[`MemoryHost::with_config_file`]）、本物と同じく、なければひな形を書いて
    /// その場所を返す（あれば中身を変えない）
    fn ensure_config(&self) -> Result<PathBuf, zz_core::i18n::Message> {
        let (path, exists) = {
            let config = lock(&self.config);
            (config.path.clone(), config.text.is_some())
        };
        let path = path.ok_or(zz_core::i18n::Message::from("no settings file in tests"))?;
        if !exists {
            self.write_config(zz_core::config::TEMPLATE);
        }
        Ok(path)
    }

    /// 状態ファイル（ないときは空）
    fn load_state(&self) -> StateFile {
        lock(&self.state).clone().unwrap_or_default()
    }

    /// 状態ファイルを書く（書いた回数を数える）
    fn save_state(&self, state: &StateFile) -> Result<(), zz_core::i18n::Message> {
        self.state_writes.fetch_add(1, Ordering::Relaxed);
        if *lock(&self.state_unwritable) {
            return Err(zz_core::message!(
                "Cannot write {}: {}",
                "state.toml",
                std::io::Error::from(std::io::ErrorKind::PermissionDenied)
            ));
        }
        *lock(&self.state) = Some(state.clone());
        Ok(())
    }

    /// セッションを書き出す（書き出している間に画面のスレッドで走っていたスパンも覚える）
    fn persist_session(&self, session: &Session) -> std::io::Result<()> {
        lock(&self.session_spans).push(crate::instrument::running());
        if *lock(&self.session_unwritable) {
            return Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied));
        }
        let mut ledger = lock(&self.session_ledger);
        let written = ledger.write(session, |id, text| {
            let mut writes = lock(&self.session_text_writes);
            writes.push(id.get());
            Ok(TextRef::new(
                format!("{:x}-{}.txt", id.get(), writes.len()),
                text.len(),
            ))
        })?;
        ledger.commit(written);
        lock(&self.sessions).push(PersistedSession {
            tabs: session
                .tabs
                .iter()
                .map(|session_tab| session_tab.tab.id.get())
                .collect(),
            selected: session.selected.map(TabId::get),
        });
        *lock(&self.last_session) = Some(session.clone());
        Ok(())
    }

    /// 最近使ったファイル（最後に書き出されたもの）
    fn load_recent(&self, limit: usize) -> RecentFiles {
        RecentFiles::from_saved(lock(&self.recent).clone(), limit)
    }

    /// 最近使ったファイルを書き出す（テストが、前の起動で残したものを置くのにも使う）
    pub fn save_recent(&self, recent: &RecentFiles) {
        *lock(&self.recent) = recent.paths().to_vec();
    }

    /// パレットで最近使ったコマンド
    fn load_recent_commands(&self) -> RecentCommands {
        RecentCommands::from_saved(lock(&self.recent_commands).clone())
    }

    /// 使用回数の累計
    fn load_usage(&self) -> UsageTotals {
        lock(&self.usage).clone()
    }

    /// 本物と同じく、空の増分でも数え始めた日を入れる。今日はいつも [`USAGE_TODAY`]
    fn merge_usage(&self, delta: &UsageDelta) -> std::io::Result<UsageTotals> {
        if *lock(&self.usage_unwritable) {
            return Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied));
        }
        let mut usage = lock(&self.usage);
        usage.merge(delta, USAGE_TODAY);
        Ok(usage.clone())
    }

    /// 本物と同じく、同じ名前のフォルダがあれば `-2` などを付ける
    fn save_recording(&self, files: &RecordingFiles) -> std::io::Result<PathBuf> {
        if *lock(&self.recordings_unwritable) {
            return Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied));
        }
        let mut recordings = lock(&self.recordings);
        let taken = |folder: &Path| recordings.iter().any(|saved| saved.folder == folder);
        let mut folder = Path::new(RECORDINGS_DIR).join(&files.name);
        let mut suffix = 1;
        while taken(&folder) {
            suffix += 1;
            folder = Path::new(RECORDINGS_DIR).join(format!("{}-{suffix}", files.name));
        }
        recordings.push(SavedRecording {
            folder: folder.clone(),
            name: files.name.clone(),
            scene: files.scene.clone(),
            rewrites: 0,
            body: files
                .body
                .as_ref()
                .map(|body| (body.name.clone(), body.bytes.clone())),
        });
        Ok(folder)
    }

    /// 記録の `scene.toml` を書き直す
    fn rewrite_recording_now(&self, folder: &Path, scene: &str) -> std::io::Result<()> {
        if *lock(&self.recordings_unwritable) {
            return Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied));
        }
        let mut recordings = lock(&self.recordings);
        let saved = recordings
            .iter_mut()
            .find(|saved| saved.folder == folder)
            .ok_or_else(|| std::io::Error::from(std::io::ErrorKind::NotFound))?;
        saved.scene = scene.to_string();
        saved.rewrites += 1;
        Ok(())
    }

    /// 記録のフォルダを消す
    fn remove_recording_now(&self, folder: &Path) -> std::io::Result<()> {
        if *lock(&self.recordings_unwritable) {
            return Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied));
        }
        let mut recordings = lock(&self.recordings);
        let before = recordings.len();
        recordings.retain(|saved| saved.folder != folder);
        if recordings.len() == before {
            return Err(std::io::Error::from(std::io::ErrorKind::NotFound));
        }
        Ok(())
    }
}
