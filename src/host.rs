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
use zz_core::app::recent_commands::RecentCommands;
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

    /// コマンドパレットで最近使ったコマンドを読む（ない・読めないときは空）
    fn load_recent_commands(&self) -> RecentCommands;

    /// コマンドパレットで最近使ったコマンドを書き出す
    fn save_recent_commands(&self, recent: &RecentCommands) -> std::io::Result<()>;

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

    fn load_recent_commands(&self) -> RecentCommands {
        crate::recent_file::load_commands()
    }

    fn save_recent_commands(&self, recent: &RecentCommands) -> std::io::Result<()> {
        crate::recent_file::save_commands(recent)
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
pub mod memory;
