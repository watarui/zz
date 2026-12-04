//! Shell の外界（ファイル・設定ファイル・データフォルダ）への入口。
//!
//! ウインドウ（[`crate::workspace::Workspace`]）は、ファイルを読む・設定を読み書きする・セッションや
//! 最近使ったファイルを残す、をすべてこの trait 越しに頼む。本物は [`Disk`]（ディスクに読み書きする）。
//! テストでは記憶だけの実装を渡すので、見えないウインドウでタブやパレットを動かしても、
//! 利用者の設定フォルダやデータフォルダには触らない。
//!
//! 1 つの trait にまとめたのは、差し替える単位が「本物の環境か、テストの環境か」の 1 つだけだから
//! （ファイルだけ本物で設定は偽物、という組み合わせは要らない）。

use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use zz_core::app::recent::Recent;
use zz_core::encoding::DecodedDocument;

use crate::config_file::Loaded;
use crate::file::LoadError;
use crate::session::Session;

/// ウインドウが外界に頼むこと。裏のスレッド（セッションの書き出し）からも呼ぶので `Send + Sync`
pub trait Host: Send + Sync {
    /// ファイルを読み、文字コード・改行コードを判別する。返すパスは絶対パス
    fn load_file(&self, path: &Path) -> Result<(PathBuf, DecodedDocument), LoadError>;

    /// ファイルの先頭を `limit` バイトまで読む（ファイルの検索のプレビュー）。読めなければ `None`
    fn read_head(&self, path: &Path, limit: u64) -> Option<Vec<u8>>;

    /// フォルダの中のファイル（フォルダは除く。並びは決まっていない）を `limit` 個まで。読めなければ空
    fn list_files(&self, dir: &Path, limit: usize) -> Vec<PathBuf>;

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

/// 本物の環境: ディスクと、設定フォルダ・データフォルダ
pub struct Disk;

impl Host for Disk {
    fn load_file(&self, path: &Path) -> Result<(PathBuf, DecodedDocument), LoadError> {
        crate::file::load(path)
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
#[cfg(all(test, target_os = "macos"))]
pub mod memory {
    use std::collections::HashMap;
    use std::path::{Path, PathBuf};
    use std::sync::Mutex;
    use std::time::SystemTime;

    use zz_core::app::recent::Recent;
    use zz_core::app::tabs::DocumentId;
    use zz_core::config::AppConfig;
    use zz_core::encoding::{DecodedDocument, LineEnding, TextEncoding};

    use super::Host;
    use crate::config_file::Loaded;
    use crate::file::LoadError;
    use crate::session::Session;

    /// 書き出されたセッションの要点（タブの ID の並びと、選んでいるタブ）
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct SavedSession {
        pub tabs: Vec<u128>,
        pub selected: Option<u128>,
    }

    #[derive(Default)]
    pub struct MemoryHost {
        /// 読めるファイル（パス → 中身）
        files: Mutex<HashMap<PathBuf, String>>,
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
            lock(&self.files).insert(PathBuf::from(path), text.to_string());
            self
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
            let text = lock(&self.files)
                .get(path)
                .cloned()
                .ok_or_else(|| LoadError::Io(std::io::Error::from(std::io::ErrorKind::NotFound)))?;
            let document = DecodedDocument {
                text,
                encoding: TextEncoding::Utf8,
                line_ending: LineEnding::Lf,
            };
            Ok((path.to_path_buf(), document))
        }

        fn read_head(&self, path: &Path, limit: u64) -> Option<Vec<u8>> {
            let files = lock(&self.files);
            let bytes = files.get(path)?.as_bytes();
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
