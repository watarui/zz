//! Shell の外界（ファイル・設定ファイル・データフォルダ）への入口。
//!
//! ウインドウ（[`crate::workspace::Workspace`]）とタブの画面（[`crate::document_view::DocumentView`]）は、
//! ファイルを読み書きする・設定を読み書きする・セッションや最近使ったファイルを残す、をすべてこの trait 越しに頼む。
//! 本物は [`Disk`]（ディスクに読み書きする）。
//! テストでは記憶だけの実装を渡すので、見えないウインドウでタブやパレットを動かしても、
//! 利用者の設定フォルダやデータフォルダには触らない。
//!
//! 1 つの trait にまとめたのは、差し替える単位が「本物の環境か、テストの環境か」の 1 つだけだから
//! （ファイルだけ本物で設定は偽物、という組み合わせは要らない）。

use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use gpui_kit::App;
use zz_core::app::recent::Recent;
use zz_core::encoding::{DecodedDocument, FileMode, LineEnding, TextEncoding};

use crate::config_file::Loaded;
use crate::file::{LoadError, SaveError};
use crate::session::Session;

/// 画面が外界に頼むこと。裏のスレッド（セッションの書き出し）からも呼ぶので `Send + Sync`
pub trait Host: Send + Sync {
    /// ファイルを読み、文字コード・改行コードを判別する。返すパスは絶対パス
    fn load_file(&self, path: &Path) -> Result<(PathBuf, DecodedDocument), LoadError>;

    /// 文字コードを指定して読み直す（判別を間違えたとき）
    fn load_file_as(
        &self,
        path: &Path,
        encoding: TextEncoding,
    ) -> Result<DecodedDocument, LoadError>;

    /// 文字コード・改行コードを変えて保存する（シンボリックリンクはリンク先に書き、アクセス権は変えない）
    fn save_file(
        &self,
        path: &Path,
        text: &str,
        encoding: TextEncoding,
        line_ending: LineEnding,
    ) -> Result<(), SaveError>;

    /// ファイルのアクセス権
    fn file_mode(&self, path: &Path) -> std::io::Result<FileMode>;

    /// アクセス権を変える
    fn set_file_mode(&self, path: &Path, mode: FileMode) -> std::io::Result<()>;

    /// ファイルの先頭を `limit` バイトまで読む（ファイルの検索のプレビュー）。読めなければ `None`
    fn read_head(&self, path: &Path, limit: u64) -> Option<Vec<u8>>;

    /// フォルダの中のファイル（フォルダは除く。並びは決まっていない）を `limit` 個まで。読めなければ空
    fn list_files(&self, dir: &Path, limit: usize) -> Vec<PathBuf>;

    /// フォルダがあるか（外部コマンドを動かす作業フォルダにできるか）
    fn is_dir(&self, path: &Path) -> bool;

    /// フォルダを作る（途中のフォルダも。あれば何もしない）
    fn create_dir(&self, path: &Path) -> std::io::Result<()>;

    /// ファイルマネージャで見せる。`Reveal::Open` はフォルダを開き、`Reveal::Select` は親のフォルダで選ぶ
    fn reveal(&self, path: &Path, how: Reveal, cx: &App);

    /// 設定ファイルを読む（ないときはデフォルト値）
    fn load_config(&self) -> Loaded;

    /// 設定ファイルの更新日時（変わったかを見るため。ないときは `None`）
    fn config_modified(&self) -> Option<SystemTime>;

    /// 設定ファイルがなければひな形を書く。設定ファイルの場所を返す
    fn ensure_config(&self) -> Result<PathBuf, String>;

    /// 設定ファイルの `[section]` の `key` を文字列の値に書き換える
    fn set_config_string(&self, section: &str, key: &str, value: &str) -> Result<(), String>;

    /// タブの並びとスクラッチパッドを書き出す
    fn save_session(&self, session: &Session) -> std::io::Result<()>;

    /// 最近使ったファイルを読む（ない・読めないときは空）
    fn load_recent(&self, limit: usize) -> Recent;

    /// 最近使ったファイルを書き出す
    fn save_recent(&self, recent: &Recent) -> std::io::Result<()>;
}

/// ファイルマネージャでの見せ方
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reveal {
    /// フォルダ（かファイル）を、OS の既定のアプリで開く
    Open,
    /// 親のフォルダを開いて、それを選ぶ
    Select,
}

/// 本物の環境: ディスクと、設定フォルダ・データフォルダ
pub struct Disk;

impl Host for Disk {
    fn load_file(&self, path: &Path) -> Result<(PathBuf, DecodedDocument), LoadError> {
        crate::file::load(path)
    }

    fn load_file_as(
        &self,
        path: &Path,
        encoding: TextEncoding,
    ) -> Result<DecodedDocument, LoadError> {
        crate::file::load_as(path, encoding)
    }

    fn save_file(
        &self,
        path: &Path,
        text: &str,
        encoding: TextEncoding,
        line_ending: LineEnding,
    ) -> Result<(), SaveError> {
        crate::file::save(path, text, encoding, line_ending)
    }

    fn file_mode(&self, path: &Path) -> std::io::Result<FileMode> {
        crate::file::mode(path)
    }

    fn set_file_mode(&self, path: &Path, mode: FileMode) -> std::io::Result<()> {
        crate::file::set_mode(path, mode)
    }

    fn read_head(&self, path: &Path, limit: u64) -> Option<Vec<u8>> {
        let file = std::fs::File::open(path).ok()?;
        let mut bytes = Vec::new();
        file.take(limit).read_to_end(&mut bytes).ok()?;
        Some(bytes)
    }

    fn list_files(&self, dir: &Path, limit: usize) -> Vec<PathBuf> {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return Vec::new();
        };
        entries
            .filter_map(Result::ok)
            .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
            .map(|entry| entry.path())
            .take(limit)
            .collect()
    }

    fn is_dir(&self, path: &Path) -> bool {
        path.is_dir()
    }

    fn create_dir(&self, path: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(path)
    }

    fn reveal(&self, path: &Path, how: Reveal, cx: &App) {
        match how {
            Reveal::Open => cx.open_with_system(path),
            Reveal::Select => cx.reveal_path(path),
        }
    }

    fn load_config(&self) -> Loaded {
        crate::config_file::load()
    }

    fn config_modified(&self) -> Option<SystemTime> {
        crate::config_file::modified()
    }

    fn ensure_config(&self) -> Result<PathBuf, String> {
        crate::config_file::ensure()
    }

    fn set_config_string(&self, section: &str, key: &str, value: &str) -> Result<(), String> {
        crate::config_file::set_string(section, key, value)
    }

    fn save_session(&self, session: &Session) -> std::io::Result<()> {
        crate::session::save(session)
    }

    fn load_recent(&self, limit: usize) -> Recent {
        crate::recent_file::load(limit)
    }

    fn save_recent(&self, recent: &Recent) -> std::io::Result<()> {
        crate::recent_file::save(recent)
    }
}

/// テストの環境: ファイルも設定も記憶の中だけに持ち、書き出されたものを覚えておく。
/// 使うのは画面を出さないテスト（今は macOS でだけ動かしている）なので、同じ条件で作る
#[cfg(all(test, any(target_os = "macos", zz_ui_tests)))]
pub mod memory {
    use std::collections::{HashMap, HashSet};
    use std::path::{Path, PathBuf};
    use std::sync::Mutex;
    use std::time::SystemTime;

    use zz_core::app::recent::Recent;
    use zz_core::app::tabs::DocumentId;
    use zz_core::config::AppConfig;
    use zz_core::encoding::{DecodedDocument, FileMode, LineEnding, TextEncoding};

    use super::{Host, Reveal};
    use crate::config_file::Loaded;
    use crate::file::{LoadError, SaveError};
    use crate::session::Session;

    /// 書き出されたセッションの要点（タブの ID の並びと、選んでいるタブ）
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct SavedSession {
        pub tabs: Vec<u128>,
        pub selected: Option<u128>,
    }

    #[derive(Default)]
    pub struct MemoryHost {
        /// ファイル（パス → 中身のバイト列）。読み書きは本物と同じく、文字コードと改行コードを変換する
        files: Mutex<HashMap<PathBuf, Vec<u8>>>,
        /// アクセス権を変えたファイル（ほかは 0o644）
        modes: Mutex<HashMap<PathBuf, FileMode>>,
        /// 書けないファイル（保存すると失敗する）
        unwritable: Mutex<HashSet<PathBuf>>,
        /// 作ったフォルダ
        folders: Mutex<Vec<PathBuf>>,
        /// ファイルマネージャで見せたもの
        revealed: Mutex<Vec<(PathBuf, Reveal)>>,
        /// 書き出されたセッション（古い順）
        sessions: Mutex<Vec<SavedSession>>,
        /// 最後に書き出された最近使ったファイル
        recent: Mutex<Vec<PathBuf>>,
        /// 設定ファイルへの書き込み（節・キー・値）
        config_writes: Mutex<Vec<(String, String, String)>>,
    }

    /// 毒されたロックでも中身を使う（テストの途中で落ちたスレッドがあっても、続きの確かめを止めない）
    fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
        mutex
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    impl MemoryHost {
        /// 読めるファイルを置く
        pub fn with_file(self, path: &str, text: &str) -> Self {
            self.with_bytes(path, text.as_bytes())
        }

        /// 読めるファイルを、バイト列のまま置く（文字コードの判別を確かめるとき）
        pub fn with_bytes(self, path: &str, bytes: &[u8]) -> Self {
            lock(&self.files).insert(PathBuf::from(path), bytes.to_vec());
            self
        }

        /// 書けないファイルにする（保存すると失敗する）
        pub fn with_unwritable(self, path: &str) -> Self {
            lock(&self.unwritable).insert(PathBuf::from(path));
            self
        }

        /// 作ったフォルダ（作った順）
        pub fn created_folders(&self) -> Vec<PathBuf> {
            lock(&self.folders).clone()
        }

        /// ファイルマネージャで見せたもの（見せた順）
        pub fn revealed(&self) -> Vec<(PathBuf, Reveal)> {
            lock(&self.revealed).clone()
        }

        /// ファイルの今の中身（バイト列）
        pub fn bytes(&self, path: &str) -> Option<Vec<u8>> {
            lock(&self.files).get(Path::new(path)).cloned()
        }

        fn exists(&self, path: &Path) -> std::io::Result<()> {
            if lock(&self.files).contains_key(path) {
                Ok(())
            } else {
                Err(std::io::Error::from(std::io::ErrorKind::NotFound))
            }
        }

        pub fn sessions(&self) -> Vec<SavedSession> {
            lock(&self.sessions).clone()
        }

        pub fn recent(&self) -> Vec<PathBuf> {
            lock(&self.recent).clone()
        }

        pub fn config_writes(&self) -> Vec<(String, String, String)> {
            lock(&self.config_writes).clone()
        }
    }

    impl Host for MemoryHost {
        fn load_file(&self, path: &Path) -> Result<(PathBuf, DecodedDocument), LoadError> {
            self.exists(path).map_err(LoadError::Io)?;
            let bytes = lock(&self.files).get(path).cloned().unwrap_or_default();
            let document =
                zz_core::encoding::decode(&bytes).map_err(|_| LoadError::UnknownEncoding)?;
            Ok((path.to_path_buf(), document))
        }

        fn load_file_as(
            &self,
            path: &Path,
            encoding: TextEncoding,
        ) -> Result<DecodedDocument, LoadError> {
            self.exists(path).map_err(LoadError::Io)?;
            let bytes = lock(&self.files).get(path).cloned().unwrap_or_default();
            zz_core::encoding::decode_as(&bytes, encoding)
                .map_err(|_| LoadError::NotEncoding(encoding))
        }

        fn save_file(
            &self,
            path: &Path,
            text: &str,
            encoding: TextEncoding,
            line_ending: LineEnding,
        ) -> Result<(), SaveError> {
            if lock(&self.unwritable).contains(path) {
                return Err(SaveError::Io(std::io::Error::from(
                    std::io::ErrorKind::PermissionDenied,
                )));
            }
            let bytes = zz_core::encoding::encode(text, encoding, line_ending)
                .map_err(SaveError::Encode)?;
            lock(&self.files).insert(path.to_path_buf(), bytes);
            Ok(())
        }

        fn file_mode(&self, path: &Path) -> std::io::Result<FileMode> {
            self.exists(path)?;
            Ok(lock(&self.modes)
                .get(path)
                .copied()
                .unwrap_or(FileMode::from_bits(0o644)))
        }

        fn set_file_mode(&self, path: &Path, mode: FileMode) -> std::io::Result<()> {
            self.exists(path)?;
            lock(&self.modes).insert(path.to_path_buf(), mode);
            Ok(())
        }

        fn read_head(&self, path: &Path, limit: u64) -> Option<Vec<u8>> {
            let files = lock(&self.files);
            let bytes = files.get(path)?.as_slice();
            let end = usize::try_from(limit).map_or(bytes.len(), |limit| limit.min(bytes.len()));
            Some(bytes[..end].to_vec())
        }

        fn list_files(&self, dir: &Path, limit: usize) -> Vec<PathBuf> {
            lock(&self.files)
                .keys()
                .filter(|path| path.parent() == Some(dir))
                .take(limit)
                .cloned()
                .collect()
        }

        /// 置いたファイルのどれかが入っているフォルダ（とその上のフォルダ）はある
        fn is_dir(&self, path: &Path) -> bool {
            lock(&self.files)
                .keys()
                .any(|file| file.ancestors().skip(1).any(|folder| folder == path))
        }

        fn create_dir(&self, path: &Path) -> std::io::Result<()> {
            lock(&self.folders).push(path.to_path_buf());
            Ok(())
        }

        fn reveal(&self, path: &Path, how: Reveal, _: &gpui_kit::App) {
            lock(&self.revealed).push((path.to_path_buf(), how));
        }

        fn load_config(&self) -> Loaded {
            Loaded {
                config: AppConfig::default(),
                problems: Vec::new(),
            }
        }

        fn config_modified(&self) -> Option<SystemTime> {
            None
        }

        fn ensure_config(&self) -> Result<PathBuf, String> {
            Err("no settings file in tests".to_string())
        }

        fn set_config_string(&self, section: &str, key: &str, value: &str) -> Result<(), String> {
            lock(&self.config_writes).push((
                section.to_string(),
                key.to_string(),
                value.to_string(),
            ));
            Ok(())
        }

        fn save_session(&self, session: &Session) -> std::io::Result<()> {
            lock(&self.sessions).push(SavedSession {
                tabs: session
                    .tabs
                    .iter()
                    .map(|saved| saved.tab.id.get())
                    .collect(),
                selected: session.selected.map(DocumentId::get),
            });
            Ok(())
        }

        fn load_recent(&self, limit: usize) -> Recent {
            Recent::from_saved(lock(&self.recent).clone(), limit)
        }

        fn save_recent(&self, recent: &Recent) -> std::io::Result<()> {
            *lock(&self.recent) = recent.paths().to_vec();
            Ok(())
        }
    }
}
