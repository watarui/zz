//! Shell の外界（ファイル・設定ファイル・データフォルダ）への入口。
//!
//! ウインドウ（[`crate::workspace::Workspace`]）とタブの画面（[`crate::document_view::DocumentView`]）は、
//! ファイルを読み書きする・設定を読み書きする・セッションや最近使ったファイルを残す・git に尋ねる・
//! ホームフォルダを知る、をすべてこの trait 越しに頼む。
//! 本物は [`Disk`]（ディスクに読み書きする）。
//! テストでは記憶だけの実装を渡すので、見えないウインドウでタブやパレットを動かしても、
//! 利用者の設定フォルダやデータフォルダには触らない。
//!
//! 1 つの trait にまとめたのは、差し替える単位が「本物の環境か、テストの環境か」の 1 つだけだから
//! （ファイルだけ本物で設定は偽物、という組み合わせは要らない）。

use std::future::Future;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::time::SystemTime;

use gpui_kit::App;
use zz_core::app::recent::Recent;
use zz_core::encoding::{DecodedDocument, FileMode, SaveLineEndings, TextEncoding};
use zz_core::git::GitInfo;

use crate::config_file::Loaded;
use crate::file::{LoadError, SaveError};
use crate::session::Session;

/// 画面が外界に頼むこと。裏のスレッド（セッションの書き出し）からも呼ぶので `Send + Sync`
pub trait Host: Send + Sync {
    /// ファイルを読み、文字コード・改行コードを判別する。返すパスは絶対パス
    fn load_file(&self, path: &Path) -> Result<(PathBuf, DecodedDocument), LoadError>;

    /// 同じファイルかを比べるための名前: `.` と `..` を解き、シンボリックリンクをたどった絶対パス。
    /// 解けなければ（ファイルが消えたなど）`None`。開いたパス（保存先）は変えず、比べるためだけに使う
    fn canonical_path(&self, path: &Path) -> Option<PathBuf>;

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
        line_endings: &SaveLineEndings,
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

    /// 設定フォルダのテーマと言語の定義ファイルを読み直す（設定を読み直したとき）。返すのは知らせること
    fn reload_definitions(&self, cx: &mut App) -> Vec<String>;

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

    /// 外部コマンド（Vim の `:!` `:r !`）を `directory` で動かし、`input` を標準入力に渡す。
    /// 返した Future を捨てるとプロセスも止まる
    fn run_command(&self, command: &str, input: String, directory: &Path) -> CommandOutput;

    /// AI のコマンド（設定の `[ai]`）を動かす。返した Future を捨てるとプロセスも止まる
    fn run_ai(&self, job: AiJob) -> CommandOutput;

    /// `path` のファイルが git のリポジトリの中なら、その情報（ステータスバーの git の表示）。
    /// リポジトリの外にある・`git` がないときは `None`。返した Future を捨てると `git` も止まる
    fn git_status(&self, path: &Path) -> HostFuture<Option<GitInfo>>;

    /// 最後のコミット（`HEAD`）に入っている `path` のファイルの中身（HEAD との比較）。
    /// 読めなければ利用者に見せる理由。返した Future を捨てると `git` も止まる
    fn git_head_contents(&self, path: &Path) -> HostFuture<Result<Vec<u8>, String>>;

    /// ホームフォルダ（`$HOME`）。決まっていなければ `None`
    fn home_dir(&self) -> Option<PathBuf>;
}

/// AI に頼むこと
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AiJob {
    /// 指示文（テキストを含む）を標準入力で渡す
    Prompt { command: String, prompt: String },
    /// 大きなテキスト: 写しだけを置いた空のフォルダで動かし、AI にそのファイルを読ませる
    WithFile {
        command: String,
        prompt: String,
        file_name: String,
        contents: String,
    },
}

/// 外界の結果を待つ Future。画面のスレッドで待つ（`Send` でなくてよい）
pub type HostFuture<T> = Pin<Box<dyn Future<Output = T>>>;

/// 外部コマンドの結果（標準出力か、利用者に見せる失敗の理由）を待つ Future
pub type CommandOutput = HostFuture<Result<String, String>>;

/// ファイルマネージャでの見せ方
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reveal {
    /// フォルダ（かファイル）を、OS の既定のアプリで開く
    Open,
    /// 親のフォルダを開いて、それを選ぶ
    Select,
}

/// 本物の環境: ディスクと、設定フォルダ・データフォルダ
pub struct Disk {
    /// 外部コマンドに渡す環境（macOS の GUI 起動ではログインシェルの `PATH`）
    child_env: crate::login_path::ChildEnv,
}

impl Disk {
    /// 作るときに、外部コマンドに渡す `PATH` を要るなら裏で取りに行く（画面を出すのを待たせない）
    pub fn new() -> Self {
        Self {
            child_env: crate::login_path::ChildEnv::detect(),
        }
    }
}

impl Host for Disk {
    fn load_file(&self, path: &Path) -> Result<(PathBuf, DecodedDocument), LoadError> {
        crate::file::load(path)
    }

    fn canonical_path(&self, path: &Path) -> Option<PathBuf> {
        std::fs::canonicalize(path).ok()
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
        line_endings: &SaveLineEndings,
    ) -> Result<(), SaveError> {
        crate::file::save(path, text, encoding, line_endings)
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

    fn reload_definitions(&self, cx: &mut App) -> Vec<String> {
        let mut problems = crate::theme::load(cx);
        problems.extend(crate::languages::load());
        problems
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

    fn run_command(&self, command: &str, input: String, directory: &Path) -> CommandOutput {
        let (command, directory) = (command.to_string(), directory.to_path_buf());
        let env = self.child_env.clone();
        Box::pin(async move { crate::shell_command::run(&command, &input, &directory, &env).await })
    }

    fn run_ai(&self, job: AiJob) -> CommandOutput {
        let env = self.child_env.clone();
        match job {
            AiJob::Prompt { command, prompt } => {
                Box::pin(crate::ai_process::run(command, prompt, env))
            }
            AiJob::WithFile {
                command,
                prompt,
                file_name,
                contents,
            } => Box::pin(crate::ai_process::run_with_file(
                command, prompt, file_name, contents, env,
            )),
        }
    }

    fn git_status(&self, path: &Path) -> HostFuture<Option<GitInfo>> {
        let path = path.to_path_buf();
        Box::pin(async move { crate::git::read(&path).await })
    }

    fn git_head_contents(&self, path: &Path) -> HostFuture<Result<Vec<u8>, String>> {
        let path = path.to_path_buf();
        Box::pin(async move { crate::git::head_contents(&path).await })
    }

    fn home_dir(&self) -> Option<PathBuf> {
        crate::paths::home()
    }
}

/// テストの環境: ファイルも設定も記憶の中だけに持ち、書き出されたものを覚えておく。
/// 外部コマンドは動かさず、結果はテストが渡す（[`memory::MemoryHost::finish_command`]。GPUI のテスト用の
/// 実行環境は、ほかのスレッドからの起こしを許さないので、本物のプロセスは待てない）。
/// git も動かさず、テストが置いた情報と `HEAD` の中身を返す（[`memory::MemoryHost::with_git_status`]）
#[cfg(test)]
pub mod memory {
    use std::collections::{HashMap, HashSet};
    use std::path::{Component, Path, PathBuf};
    use std::sync::Mutex;
    use std::time::{Duration, SystemTime};

    use zz_core::app::recent::Recent;
    use zz_core::app::tabs::DocumentId;
    use zz_core::encoding::{DecodedDocument, FileMode, SaveLineEndings, TextEncoding};
    use zz_core::git::GitInfo;

    use super::{Host, HostFuture, Reveal};
    use crate::config_file::Loaded;
    use crate::file::{LoadError, SaveError};
    use crate::session::Session;

    /// 書き出されたセッションの要点（タブの ID の並びと、選んでいるタブ）
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct SavedSession {
        pub tabs: Vec<u128>,
        pub selected: Option<u128>,
    }

    /// 設定ファイル。更新日時の代わりに、書き換えた回数を持つ
    #[derive(Default)]
    struct ConfigFile {
        /// 中身（`None` はファイルがない）
        text: Option<String>,
        revision: u64,
    }

    #[derive(Default)]
    pub struct MemoryHost {
        /// ファイル（パス → 中身のバイト列）。読み書きは本物と同じく、文字コードと改行コードを変換する
        files: Mutex<HashMap<PathBuf, Vec<u8>>>,
        /// シンボリックリンク（リンクのパス → 指す先）。ファイルを読み書きするときはたどる
        symlinks: Mutex<HashMap<PathBuf, PathBuf>>,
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
        /// 最後に書き出されたセッションの全体（保存していないタブの本文も。戻すテストに渡せる）
        last_session: Mutex<Option<Session>>,
        /// セッションを書き出せない（データフォルダに書けない）
        session_unwritable: Mutex<bool>,
        /// 最後に書き出された最近使ったファイル
        recent: Mutex<Vec<PathBuf>>,
        /// 設定ファイル
        config: Mutex<ConfigFile>,
        /// 設定ファイルへの書き込み（節・キー・値）
        config_writes: Mutex<Vec<(String, String, String)>>,
        /// 動かすよう頼まれた外部コマンド（古い順）
        commands: Mutex<Vec<PendingCommand>>,
        /// ファイルを読んだ回数（たどったあとのパスごと。文字コードを指定した読み直しも数える）
        loads: Mutex<HashMap<PathBuf, usize>>,
        /// git の情報（開いたパスごと）。置いていないファイルはリポジトリの外
        git_status: Mutex<HashMap<PathBuf, GitInfo>>,
        /// 最後のコミット（`HEAD`）に入っている中身（開いたパスごと）。置いていないファイルは `HEAD` にない
        git_head: Mutex<HashMap<PathBuf, Vec<u8>>>,
        /// ホームフォルダ（既定は決まっていない）
        home: Option<PathBuf>,
    }

    /// 動かすよう頼まれた外部コマンド（AI のコマンドも）と、その結果を渡す口（待っている側が捨てられると送れなくなる）
    struct PendingCommand {
        command: String,
        /// 標準入力に渡すもの（AI なら指示文）
        input: String,
        result: smol::channel::Sender<Result<String, String>>,
    }

    /// 毒されたロックでも中身を使う（テストの途中で落ちたスレッドがあっても、続きの確かめを止めない）
    fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
        mutex
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// `.` と `..` を字面の上で解く（`/w/sub/../a.txt` → `/w/a.txt`）
    fn normalize(path: &Path) -> PathBuf {
        let mut normalized = PathBuf::new();
        for component in path.components() {
            match component {
                Component::CurDir => {}
                Component::ParentDir => {
                    normalized.pop();
                }
                other => normalized.push(other),
            }
        }
        normalized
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

        /// `link` を `target` を指すシンボリックリンクにする
        pub fn with_symlink(self, link: &str, target: &str) -> Self {
            lock(&self.symlinks).insert(PathBuf::from(link), PathBuf::from(target));
            self
        }

        /// 書けないファイルにする（保存すると失敗する）
        pub fn with_unwritable(self, path: &str) -> Self {
            lock(&self.unwritable).insert(PathBuf::from(path));
            self
        }

        /// ホームフォルダを決める（決めなければ、ないものとして動く）
        pub fn with_home(mut self, path: &str) -> Self {
            self.home = Some(PathBuf::from(path));
            self
        }

        /// git で管理されているファイルにする（置かなければリポジトリの外）
        pub fn with_git_status(self, path: &str, info: GitInfo) -> Self {
            self.set_git_status(path, Some(info));
            self
        }

        /// git の情報を変える（ほかのところでコミットした・`None` でリポジトリの外）。次に読み直したときに見える
        pub fn set_git_status(&self, path: &str, info: Option<GitInfo>) {
            let mut status = lock(&self.git_status);
            match info {
                Some(info) => status.insert(PathBuf::from(path), info),
                None => status.remove(Path::new(path)),
            };
        }

        /// 最後のコミット（`HEAD`）に入っている中身を、バイト列のまま置く（置かなければ `HEAD` にない）
        pub fn with_git_head(self, path: &str, bytes: &[u8]) -> Self {
            lock(&self.git_head).insert(PathBuf::from(path), bytes.to_vec());
            self
        }

        /// 設定ファイルを置く
        pub fn with_config(self, text: &str) -> Self {
            self.write_config(text);
            self
        }

        /// 設定ファイルを書き換える（利用者がほかのエディタで書き換えた。更新日時も変わる）
        pub fn write_config(&self, text: &str) {
            let mut config = lock(&self.config);
            config.text = Some(text.to_string());
            config.revision += 1;
        }

        /// ファイルを消す（ほかのアプリが消した）
        pub fn remove_file(&self, path: &str) {
            lock(&self.files).remove(Path::new(path));
        }

        /// セッションを書き出せるか（データフォルダに書けなくなった・直った）
        pub fn set_session_writable(&self, writable: bool) {
            *lock(&self.session_unwritable) = !writable;
        }

        /// 作ったフォルダ（作った順）
        pub fn created_folders(&self) -> Vec<PathBuf> {
            lock(&self.folders).clone()
        }

        /// ファイルマネージャで見せたもの（見せた順）
        pub fn revealed(&self) -> Vec<(PathBuf, Reveal)> {
            lock(&self.revealed).clone()
        }

        /// 動かすよう頼まれた外部コマンド（古い順）
        pub fn commands(&self) -> Vec<String> {
            lock(&self.commands)
                .iter()
                .map(|pending| pending.command.clone())
                .collect()
        }

        /// `index` 番目に頼まれた外部コマンドの、標準入力に渡すもの（AI なら指示文）
        pub fn command_input(&self, index: usize) -> Option<String> {
            lock(&self.commands)
                .get(index)
                .map(|pending| pending.input.clone())
        }

        /// 外部コマンドを頼まれたことにして、結果を待つ Future を返す
        fn pending(&self, command: String, input: String) -> super::CommandOutput {
            let (sender, receiver) = smol::channel::bounded(1);
            lock(&self.commands).push(PendingCommand {
                command,
                input,
                result: sender,
            });
            Box::pin(async move {
                receiver
                    .recv()
                    .await
                    .unwrap_or_else(|_| Err("the test dropped the command".to_string()))
            })
        }

        /// `index` 番目に頼まれた外部コマンドを終わらせる。待っている側がもういなければ（取り消されていれば）
        /// `false`
        pub fn finish_command(&self, index: usize, result: Result<String, String>) -> bool {
            lock(&self.commands)
                .get(index)
                .is_some_and(|pending| pending.result.try_send(result).is_ok())
        }

        /// ファイルの今の中身（バイト列）
        pub fn bytes(&self, path: &str) -> Option<Vec<u8>> {
            lock(&self.files)
                .get(&self.resolve(Path::new(path)))
                .cloned()
        }

        /// ファイルの本当の場所: `.` と `..` を解き、シンボリックリンクをたどる（輪になっていても止まる）
        fn resolve(&self, path: &Path) -> PathBuf {
            let symlinks = lock(&self.symlinks);
            let mut resolved = normalize(path);
            for _ in 0..8 {
                match symlinks.get(&resolved) {
                    Some(target) => resolved = normalize(target),
                    None => break,
                }
            }
            resolved
        }

        fn exists(&self, path: &Path) -> std::io::Result<()> {
            if lock(&self.files).contains_key(&self.resolve(path)) {
                Ok(())
            } else {
                Err(std::io::Error::from(std::io::ErrorKind::NotFound))
            }
        }

        /// そのファイルを読んだ回数
        pub fn loads(&self, path: &Path) -> usize {
            lock(&self.loads)
                .get(&self.resolve(path))
                .copied()
                .unwrap_or(0)
        }

        /// 最後に書き出されたセッション（本文も含む）
        pub fn last_session(&self) -> Option<Session> {
            lock(&self.last_session).clone()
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
            *lock(&self.loads).entry(self.resolve(path)).or_default() += 1;
            let bytes = lock(&self.files)
                .get(&self.resolve(path))
                .cloned()
                .unwrap_or_default();
            let document =
                zz_core::encoding::decode(&bytes).map_err(|_| LoadError::UnknownEncoding)?;
            // 本物と同じく、開いたパスのまま返す（`..` もシンボリックリンクも解かない）
            Ok((path.to_path_buf(), document))
        }

        fn canonical_path(&self, path: &Path) -> Option<PathBuf> {
            self.exists(path).ok()?;
            Some(self.resolve(path))
        }

        fn load_file_as(
            &self,
            path: &Path,
            encoding: TextEncoding,
        ) -> Result<DecodedDocument, LoadError> {
            self.exists(path).map_err(LoadError::Io)?;
            *lock(&self.loads).entry(self.resolve(path)).or_default() += 1;
            let bytes = lock(&self.files)
                .get(&self.resolve(path))
                .cloned()
                .unwrap_or_default();
            zz_core::encoding::decode_as(&bytes, encoding)
                .map_err(|_| LoadError::NotEncoding(encoding))
        }

        fn save_file(
            &self,
            path: &Path,
            text: &str,
            encoding: TextEncoding,
            line_endings: &SaveLineEndings,
        ) -> Result<(), SaveError> {
            if lock(&self.unwritable).contains(path) {
                return Err(SaveError::Io(std::io::Error::from(
                    std::io::ErrorKind::PermissionDenied,
                )));
            }
            let bytes = zz_core::encoding::encode(text, encoding, line_endings)
                .map_err(SaveError::Encode)?;
            // シンボリックリンクは、リンク先に書く
            lock(&self.files).insert(self.resolve(path), bytes);
            Ok(())
        }

        fn file_mode(&self, path: &Path) -> std::io::Result<FileMode> {
            self.exists(path)?;
            Ok(lock(&self.modes)
                .get(&self.resolve(path))
                .copied()
                .unwrap_or(FileMode::from_bits(0o644)))
        }

        fn set_file_mode(&self, path: &Path, mode: FileMode) -> std::io::Result<()> {
            self.exists(path)?;
            lock(&self.modes).insert(self.resolve(path), mode);
            Ok(())
        }

        fn read_head(&self, path: &Path, limit: u64) -> Option<Vec<u8>> {
            let files = lock(&self.files);
            let bytes = files.get(&self.resolve(path))?.as_slice();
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
            match &lock(&self.config).text {
                Some(text) => crate::config_file::from_text(text),
                None => crate::config_file::defaults(),
            }
        }

        fn config_modified(&self) -> Option<SystemTime> {
            let config = lock(&self.config);
            config.text.as_ref()?;
            Some(SystemTime::UNIX_EPOCH + Duration::from_secs(config.revision))
        }

        /// 利用者の設定フォルダは読まない（組み込みのテーマと言語だけ）
        fn reload_definitions(&self, _: &mut gpui_kit::App) -> Vec<String> {
            Vec::new()
        }

        fn ensure_config(&self) -> Result<PathBuf, String> {
            Err("no settings file in tests".to_string())
        }

        /// 本物と同じく、中身を書き換えて更新日時も変える
        fn set_config_string(&self, section: &str, key: &str, value: &str) -> Result<(), String> {
            lock(&self.config_writes).push((
                section.to_string(),
                key.to_string(),
                value.to_string(),
            ));
            let edited = {
                let config = lock(&self.config);
                let text = config.text.as_deref().unwrap_or_default();
                zz_core::config::edit::set_string(text, section, key, value)
            };
            self.write_config(&edited);
            Ok(())
        }

        fn save_session(&self, session: &Session) -> std::io::Result<()> {
            if *lock(&self.session_unwritable) {
                return Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied));
            }
            lock(&self.sessions).push(SavedSession {
                tabs: session
                    .tabs
                    .iter()
                    .map(|saved| saved.tab.id.get())
                    .collect(),
                selected: session.selected.map(DocumentId::get),
            });
            *lock(&self.last_session) = Some(session.clone());
            Ok(())
        }

        fn load_recent(&self, limit: usize) -> Recent {
            Recent::from_saved(lock(&self.recent).clone(), limit)
        }

        fn save_recent(&self, recent: &Recent) -> std::io::Result<()> {
            *lock(&self.recent) = recent.paths().to_vec();
            Ok(())
        }

        fn run_command(
            &self,
            command: &str,
            input: String,
            _directory: &Path,
        ) -> super::CommandOutput {
            self.pending(command.to_string(), input)
        }

        fn run_ai(&self, job: super::AiJob) -> super::CommandOutput {
            match job {
                super::AiJob::Prompt { command, prompt } => self.pending(command, prompt),
                super::AiJob::WithFile {
                    command,
                    prompt,
                    file_name,
                    ..
                } => self.pending(format!("{command} ({file_name})"), prompt),
            }
        }

        /// 置いた情報をすぐ返す（本物と同じく、待つのは画面のスレッドで）
        fn git_status(&self, path: &Path) -> HostFuture<Option<GitInfo>> {
            let info = lock(&self.git_status).get(path).cloned();
            Box::pin(std::future::ready(info))
        }

        fn git_head_contents(&self, path: &Path) -> HostFuture<Result<Vec<u8>, String>> {
            let contents = lock(&self.git_head)
                .get(path)
                .cloned()
                .ok_or_else(|| format!("{} is not in HEAD", path.display()));
            Box::pin(std::future::ready(contents))
        }

        fn home_dir(&self) -> Option<PathBuf> {
            self.home.clone()
        }
    }
}
