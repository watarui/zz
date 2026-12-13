//! Shell の外界（ファイル・設定ファイル・データフォルダ）への入口。
//!
//! ウインドウ（[`crate::workspace::Workspace`]）とタブの画面（[`crate::document_view::DocumentView`]）は、
//! ファイルを読み書きする・設定を読み書きする・セッションや最近使ったファイルを残す・git に尋ねる・
//! ホームフォルダを知る・OS の通知を出す・端末の `zz` コマンドを入れる、をすべてこの trait 越しに頼む。
//! 本物は [`Disk`]（ディスクに読み書きする）。
//! テストでは記憶だけの実装を渡すので、見えないウインドウでタブやパレットを動かしても、
//! 利用者の設定フォルダやデータフォルダには触らない。
//!
//! 1 つの trait にまとめたのは、差し替える単位が「本物の環境か、テストの環境か」の 1 つだけだから
//! （ファイルだけ本物で設定は偽物、という組み合わせは要らない）。
//!
//! ファイルシステムに触る層（ファイル・セッション・設定ファイル・状態ファイル・最近使ったもの・使用回数・入力の
//! 記録・`zz` コマンド）は、このモジュールの下の非公開のモジュールに置く。画面のコードからはブロックする関数が
//! 見えないので、呼ぶとコンパイルが通らない。画面のコードが使う型と、ファイルに触らない関数だけを、ここから
//! 公開する。

use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::{Arc, Condvar, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use gpui_kit::{App, ClipboardItem};
use zz_core::app::clipboard_expiry::ClipboardReach;
use zz_core::app::document::DiskStamp;
use zz_core::app::recent_commands::RecentCommands;
use zz_core::app::recent_files::RecentFiles;
use zz_core::app::save_method::{Abandon, WritePhase};
use zz_core::app::state_file::StateFile;
use zz_core::app::usage::{UsageDelta, UsageTotals};
use zz_core::encoding::{DecodedFile, FileMode, TextEncoding};
use zz_core::git::GitInfo;
use zz_core::syntax::Sensitivity;

use zz_core::cli::Launch;
use zz_core::i18n::Message;

use crate::external_command::CommandFailure;
use file::TemporaryFolders;
use io_worker::{IoWorker, Places, answer_of, merged_answer_of};
use usage_store::UsageStore;

mod config_file;
mod file;
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "画面の入口を I/O ワーカーに移すまで、製品のコードからは使わない（一時的）"
    )
)]
mod io_worker;
mod recent_store;
mod recording_store;
mod session;
mod state_store;
mod usage_store;
mod zz_command;

pub use config_file::{Loaded, UnusableReason, log_loaded};
#[cfg(test)]
pub use file::PathKind;
pub use file::{LoadError, Probed, SaveError};
pub use io_worker::{Answer, FileJob, FileRead, ReadAs};
pub use recording_store::{BodyFile, RecordingFiles, folder_name};
pub use session::{Session, SessionTab, SessionText, TextFile, TextProblem, TextVersion};
#[cfg(test)]
pub use session::{TextRef, kept_text_path};
pub use zz_command::{Installed, NotInstalled};

/// 画面が外界に頼むこと。裏のスレッド（セッションの書き出し）からも呼ぶので `Send + Sync`
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "I/O ワーカーの入口（submit と型の付いた入口）は、画面の入口を移すまで使わない（一時的）"
    )
)]
pub trait Host: Send + Sync {
    /// ファイルを読み、文字コード・改行コードを判別する。返すパスは絶対パス
    fn load_file(&self, path: &Path) -> Result<(PathBuf, DecodedFile), LoadError>;

    /// 同じファイルかを比べるための名前: `.` と `..` を解き、シンボリックリンクをたどった絶対パス。
    /// 解けなければ（ファイルが消えたなど）`None`。開いたパス（保存先）は変えず、比べるためだけに使う
    fn canonical_path(&self, path: &Path) -> Option<PathBuf>;

    /// 文字コードを指定して読み直す（判別を間違えたとき）
    fn load_file_as(&self, path: &Path, encoding: TextEncoding) -> Result<DecodedFile, LoadError>;

    /// タブと同じファイルの別の版（保存されているもの）を、タブの文字コード `encoding` で読む。その文字コードとして
    /// 読めなければ、判別して読む（[`zz_core::encoding::decode_like`] と同じ決まり。読み直すのはそのときだけ）
    fn load_file_like(
        &self,
        path: &Path,
        encoding: TextEncoding,
    ) -> Result<DecodedFile, LoadError> {
        match self.load_file_as(path, encoding) {
            Err(LoadError::NotEncoding(_)) => self.load_file(path).map(|(_, file)| file),
            read => read,
        }
    }

    /// ファイルのディスクの印（更新時刻と大きさと inode。シンボリックリンクはリンク先のもの）。ない・調べられなければ
    /// `None`。読む前と書いたあとに取り、保存の前の今の印と比べて、ほかで書き換えられたかを見る
    fn disk_stamp(&self, path: &Path) -> Option<DiskStamp>;

    /// [`Self::disk_stamp`] を裏のスレッドで取る（タブに戻ったときに確かめる。つながらないネットワークのファイル
    /// システムでも、タブを選ぶ・ウインドウに戻るたびに画面を止めない）
    fn disk_stamp_in_background(&self, path: &Path) -> HostFuture<Option<DiskStamp>>;

    /// [`Self::load_file_as`] を裏のスレッドで読む（タブに戻ったときに、ほかで書き換えられたファイルを読み直す）
    fn load_file_as_in_background(
        &self,
        path: &Path,
        encoding: TextEncoding,
    ) -> HostFuture<Result<DecodedFile, LoadError>>;

    /// ディスクの印を取ってから、ファイルを読む（裏のスレッドで。`:e!`・文字コードを指定して開き直す）。`encoding`
    /// を指定しなければ判別する。印は読む前に取る（次の保存は、読んだものと比べる）
    fn read_file_in_background(
        &self,
        path: &Path,
        encoding: Option<TextEncoding>,
    ) -> HostFuture<(Option<DiskStamp>, Result<DecodedFile, LoadError>)>;

    /// 外界を読む仕事 `read` を裏のスレッドで動かす（セッションから戻したタブを読み込む）。返す Future は、`read` が
    /// 終わったあとに終わる。`read` は、この入口の読み書き（本文のファイル・ディスクの印・ファイル）を続けて呼び、
    /// 結果を自分で置く。本文のファイルがないときに保存済みのファイルを読み直すなど、読んだものを見て次に読むものを
    /// 決めるので、読むものごとの入口でなく 1 つの仕事として渡す
    fn read_in_background(&self, read: BackgroundRead) -> HostFuture<()>;

    /// 文字コード・改行コードを変えたバイト列を裏のスレッドで保存し（ふだんは一時ファイルに書いてから名前を替え、
    /// 名前を替えると壊れるものがあればその場で書く。シンボリックリンクはリンク先を替え、持ち主とアクセス権は保つ）、
    /// 書けたらディスクの印を取って、結果を `outcome` に置く（印が取れなければ `None`）。返す Future は、
    /// 置いたあとに終わる。書き終える前に終了しても、`outcome` を [`Self::wait_for_writes`] に渡して待て、待ったあとは
    /// `outcome` から待たずに取り出せる（`outcome` は頼んだ時から書いている途中）。`logged_name` は、書けたときの
    /// 保存したことのログに書く名前（伏せるかは、頼んだときに画面のスレッドで決める: [`crate::logger::file_value`]。
    /// 書き終える前にタブを閉じると、ログの切り替えが戻っていることがある）
    fn save_file_in_background(
        &self,
        path: &Path,
        bytes: Arc<[u8]>,
        logged_name: String,
        outcome: WriteOutcome,
    ) -> HostFuture<()>;

    /// 裏で書いている保存 `writes`（[`Self::save_file_in_background`] に渡した結果の置き場）が終わるのを、`limit`
    /// まで画面のスレッドで待つ（終了するとき・ウインドウを閉じるとき。閉じるウインドウの保存だけを渡す）。返すのは、
    /// 待ち終えても書き終えていない保存（応答しないディスク）
    fn wait_for_writes(&self, writes: &[WriteOutcome], limit: Duration) -> Vec<WriteOutcome>;

    /// ファイルとデータフォルダの仕事を I/O ワーカーに渡して、すぐ戻る。結果は仕事の返し先に届く。画面のコードは、
    /// 下の型の付いた入口（既定の実装）を使う
    fn submit(&self, job: FileJob);

    /// 読む前のディスクの印を取ってから、ファイルを読む（I/O ワーカーで）
    fn read_file(&self, path: &Path, how: ReadAs) -> HostFuture<FileRead> {
        let (reply, answer) = smol::channel::bounded(1);
        self.submit(FileJob::Read {
            path: path.to_path_buf(),
            how,
            reply,
        });
        answer_of(answer)
    }

    /// 利用者のファイルに保存し、結果を `outcome` に置く（I/O ワーカーで。書き方と `outcome` の扱いは
    /// [`Self::save_file_in_background`] と同じ）。返す Future は、置いたあとに終わる
    fn save_file(
        &self,
        path: &Path,
        bytes: Arc<[u8]>,
        logged_name: String,
        outcome: WriteOutcome,
    ) -> HostFuture<()> {
        let (reply, answer) = smol::channel::bounded(1);
        self.submit(FileJob::Save {
            path: path.to_path_buf(),
            bytes,
            logged_name,
            outcome,
            reply,
        });
        answer_of(answer)
    }

    /// パスにあるものを調べ、解いたパスも取る（I/O ワーカーで）
    fn probe(&self, path: &Path) -> HostFuture<Probed> {
        let (reply, answer) = smol::channel::bounded(1);
        self.submit(FileJob::Probe {
            path: path.to_path_buf(),
            reply,
        });
        answer_of(answer)
    }

    /// ディスクの印を取る（I/O ワーカーで。確かめるだけの仕事なので、同じパスの印をまだ取っている途中なら足さず、
    /// [`Answer::Merged`] を返す）
    fn check_stamp(&self, path: &Path) -> HostFuture<Answer<Option<DiskStamp>>> {
        let (reply, answer) = smol::channel::bounded(1);
        self.submit(FileJob::Stamp {
            path: path.to_path_buf(),
            reply,
        });
        merged_answer_of(answer)
    }

    /// ファイルの先頭を `limit` バイトまで読む（I/O ワーカーで）。読めなければ `None`
    fn read_file_head(&self, path: &Path, limit: u64) -> HostFuture<Option<Vec<u8>>> {
        let (reply, answer) = smol::channel::bounded(1);
        self.submit(FileJob::ReadHead {
            path: path.to_path_buf(),
            limit,
            reply,
        });
        answer_of(answer)
    }

    /// フォルダの中のファイルを `limit` 個まで並べる（I/O ワーカーで）。読めなければ空
    fn list_folder(&self, dir: &Path, limit: usize) -> HostFuture<Vec<PathBuf>> {
        let (reply, answer) = smol::channel::bounded(1);
        self.submit(FileJob::List {
            dir: dir.to_path_buf(),
            limit,
            reply,
        });
        answer_of(answer)
    }

    /// 状態ファイルを書く（I/O ワーカーで）。まだ書き始めていない前の頼みがあれば、その中身をこれに替え、前の頼みには
    /// [`Answer::Merged`] を返す
    fn write_state(&self, state: StateFile) -> HostFuture<Answer<Result<(), Message>>> {
        let (reply, answer) = smol::channel::bounded(1);
        self.submit(FileJob::SaveState { state, reply });
        merged_answer_of(answer)
    }

    /// 前の起動が残した保存の一時ファイル `paths`（セッションの `save_temporaries`）を、裏のスレッドで消す。消すのは、
    /// 名前が保存の一時ファイルの形で、ふつうのファイルのものだけ。返すのは、消せずに残ったもの（次の起動でもう 1 度
    /// 消す。[`file::remove_temporaries`]）
    fn remove_save_temporaries(&self, paths: Vec<PathBuf>) -> HostFuture<Vec<PathBuf>>;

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

    /// その名前に何か（ファイル・フォルダ）あるか。シンボリックリンクはたどり、切れていればない（`:sav` が `!` なしで
    /// 上書きしないため。Neovim と同じく、切れたリンクには書く）
    fn path_exists(&self, path: &Path) -> bool;

    /// フォルダを作る（途中のフォルダも。あれば何もしない）
    fn create_dir(&self, path: &Path) -> std::io::Result<()>;

    /// ファイルマネージャで見せる。`Reveal::Open` はフォルダを開き、`Reveal::Select` は親のフォルダで選ぶ
    fn reveal(&self, path: &Path, how: Reveal, cx: &App);

    /// OS のクリップボードのテキスト。Linux の Wayland では、zz が書いた直後は、デスクトップから知らせが
    /// 届くまで書く前の中身が返る（GPUI は届いた知らせで読む先を替える）
    fn read_clipboard(&self, cx: &App) -> Option<String>;

    /// OS のクリップボードを空にする。Linux の Wayland では、zz のウインドウにフォーカスがないと何もしない
    /// （誤りも返らない。[`Self::clipboard_reach`] で先に尋ねる）
    fn clear_clipboard(&self, cx: &mut App);

    /// 今、クリップボードへ書けるか（Linux の Wayland は、zz のウインドウにフォーカスがあるときだけ書ける）
    fn clipboard_reach(&self, cx: &App) -> ClipboardReach;

    /// OS の通知（通知センター）に `title` と `body` を出す。前に出したものがまだあれば置き換える（置き換えられる
    /// OS で）。出せない OS・利用者が通知を許していないときは何もしない
    fn notify_os(&self, title: &str, body: &str, cx: &App);

    /// 設定ファイルを読む（ないときはデフォルト値）
    fn load_config(&self) -> Loaded;

    /// 設定ファイルの更新日時（変わったかを見るため。ないときは `None`）
    fn config_modified(&self) -> Option<SystemTime>;

    /// 設定フォルダのテーマと言語の定義ファイルを読み直す（設定を読み直したとき）。返すのは知らせること
    fn reload_definitions(&self, cx: &mut App) -> Vec<zz_core::i18n::Message>;

    /// 設定ファイルがなければひな形を書く。設定ファイルの場所を返す（書けなければ知らせる文）。zz が設定ファイルに
    /// 書くのはここだけで、あるファイルは書き換えない
    fn ensure_config(&self) -> Result<PathBuf, zz_core::i18n::Message>;

    /// 状態ファイル（アプリの中で選んだ言語・キー・テーマと、初期設定を済ませた印）を読む。ない・読めない・壊れて
    /// いるときは空
    fn load_state(&self) -> StateFile;

    /// 状態ファイルを書く（置き換え書き）。書けなければ知らせる文
    fn save_state(&self, state: &StateFile) -> Result<(), zz_core::i18n::Message>;

    /// OS の言語（`ja-JP` のような名前。分からなければ `None`）。初めての起動で、表示の言語を決めるのに読む
    fn os_locale(&self) -> Option<String>;

    /// タブの並びと無題のタブを書き出す
    fn persist_session(&self, session: &Session) -> std::io::Result<()>;

    /// セッションに残した本文を読む（戻したタブが選ばれたとき）
    fn load_session_text(&self, file: &TextFile) -> Result<Arc<str>, TextProblem>;

    /// セッションに残した本文のうち、壊れていて戻せなかったものを `session.broken/` へ移す（次の書き出しで
    /// 消さない）。返すのは移した先
    fn keep_session_text_aside(&self, file: &TextFile) -> std::io::Result<PathBuf>;

    /// セッションに残した本文が `session.broken/` へ移してあれば、その場所（前に壊れていて移した。移していなければ
    /// `None`）
    fn kept_session_text_path(&self, file: &TextFile) -> Option<PathBuf>;

    /// 最近使ったファイルを読む（ない・読めないときは空）
    fn load_recent(&self, limit: usize) -> RecentFiles;

    /// 最近使ったファイルを書き出す
    fn save_recent(&self, recent: &RecentFiles) -> std::io::Result<()>;

    /// コマンドパレットで最近使ったコマンドを読む（ない・読めないときは空）
    fn load_recent_commands(&self) -> RecentCommands;

    /// コマンドパレットで最近使ったコマンドを書き出す
    fn save_recent_commands(&self, recent: &RecentCommands) -> std::io::Result<()>;

    /// 使用回数の累計を読む（ない・読めない・壊れているときは空。壊れたファイルは、次に書き戻すときに退ける）
    fn load_usage(&self) -> UsageTotals;

    /// 使用回数の増分を累計に足して書き戻し（読む → 足す → 書く。ファイルがなければ作り、壊れていれば退けて
    /// 作り直す）、足したあとの累計を返す。数え始めた日がまだなければ今日にする（空の増分でも）
    fn merge_usage(&self, delta: &UsageDelta) -> std::io::Result<UsageTotals>;

    /// 入力の記録を、データフォルダの `recordings` の下の新しいフォルダ（名前は `files.name`。同じ名前があれば
    /// `-2` などを付ける）に書き出し、作ったフォルダを返す
    fn save_recording(&self, files: &RecordingFiles) -> std::io::Result<PathBuf>;

    /// [`Host::save_recording`] で作ったフォルダの `scene.toml` を書き直す
    fn rewrite_recording(&self, folder: &Path, scene: &str) -> std::io::Result<()>;

    /// [`Host::save_recording`] で作ったフォルダを、中のファイルごと消す（記録を捨てる時。機微なタブが開いた）
    fn remove_recording(&self, folder: &Path) -> std::io::Result<()>;

    /// 設定ファイルの生の文字列（ファイルがなければ `None`。入力の記録が、既定と違う所を場面に写す）
    fn config_text(&self) -> std::io::Result<Option<String>>;

    /// 外部コマンド（Vim の `:!` `:r !`）を `directory` で動かし、`input` を標準入力に渡す。
    /// 返した Future を捨てるとプロセスも止まる
    fn run_external_command(&self, command: &str, input: String, directory: &Path)
    -> CommandOutput;

    /// `path` のファイルが git のリポジトリの中なら、その情報（ステータスバーの git の表示）。
    /// リポジトリの外にある・`git` がないときは `None`。返した Future を捨てると `git` も止まる
    fn git_status(&self, path: &Path) -> HostFuture<Option<GitInfo>>;

    /// 最後のコミット（`HEAD`）に入っている `path` のファイルの中身（HEAD との比較）。
    /// 読めなければ利用者に見せる理由。返した Future を捨てると `git` も止まる
    fn git_head_contents(&self, path: &Path) -> HostFuture<Result<Vec<u8>, String>>;

    /// ホームフォルダ（`$HOME`）。決まっていなければ `None`
    fn home_dir(&self) -> Option<PathBuf>;

    /// 端末から zz を開く `zz` コマンドを入れる（パレットの「シェルコマンドを入れる」）。macOS は
    /// `/usr/local/bin/zz` にこの実行ファイルへのリンクを置き（書けなければ OS の管理者のパスワードのダイアログを
    /// 出す）、Linux はパッケージが入れているので何もしない（[`zz_command`]）。入れなかったら、取り消したのか
    /// 知らせる文か
    fn install_zz_command(&self) -> HostFuture<Result<Installed, NotInstalled>>;
}

/// 外界の結果を待つ Future。画面のスレッドで待つ（`Send` でなくてよい）
pub type HostFuture<T> = Pin<Box<dyn Future<Output = T>>>;

/// 裏のスレッドで動かす、外界を読む仕事（[`Host::read_in_background`]）
pub type BackgroundRead = Box<dyn FnOnce() + Send>;

/// 裏で書いた保存の結果（書けたら書いたあとのディスクの印）
pub type WriteResult = Result<Option<DiskStamp>, SaveError>;

/// 裏で書いた保存の結果の置き場（[`Host::save_file_in_background`] が、書き終えたら置く）。作った時から、置くまでは
/// 書いている途中（裏のスレッドが動き出す前に終了しても待てる）。終了するときは、[`Host::wait_for_writes`] で待った
/// あと、画面のスレッドの続きを待たずに取り出す。写しは同じ置き場を指す
#[derive(Debug, Clone, Default)]
pub struct WriteOutcome(Arc<OutcomeSlot>);

/// 置き場の中身と、書き終えたことを待っている側を起こす合図と、書いている状態
#[derive(Debug, Default)]
struct OutcomeSlot {
    state: Mutex<OutcomeState>,
    ended: Condvar,
    /// 書いている状態（名前を替える保存か、その場で書く保存か）。裏のスレッドが移し、終了のときに画面のスレッドが
    /// 手放す（[`file::save`]）
    phase: Mutex<WritePhase>,
    /// 機微なタブの保存か、機微な定義に当たる名前への保存か（頼んだときに決める）。機微なら、一時ファイルのパスを
    /// セッションに書かない（[`WriteOutcome::session_temporary`]）
    sensitivity: Sensitivity,
}

/// 置き場の状態
#[derive(Debug, Default)]
enum OutcomeState {
    /// 書いている途中（まだ置いていない）
    #[default]
    Writing,
    /// 書き終えて、結果を置いた
    Ended(WriteResult),
    /// 書き終えて、置いた結果を取り出した
    Taken,
}

impl WriteOutcome {
    /// 書いている途中の置き場。`sensitivity` は、機微なタブの保存か、機微な定義に当たる名前への保存か
    pub fn new(sensitivity: Sensitivity) -> Self {
        Self(Arc::new(OutcomeSlot {
            sensitivity,
            ..OutcomeSlot::default()
        }))
    }

    /// 書いている状態（名前を替える保存なら一時ファイルのパスつき）
    pub fn phase(&self) -> WritePhase {
        self.phase_lock().clone()
    }

    /// 終了のときに手放す（その場で書いていれば手放せない。[`WritePhase::abandon`]）。手放した保存は、名前を替えず、
    /// その場でも書かずに、一時ファイルを消して終わる（結果は [`SaveError::Abandoned`]）
    pub fn abandon(&self) -> Abandon {
        self.phase_lock().abandon()
    }

    /// セッションに書く一時ファイルのパス: 一時ファイルに書いている・手放したときに一時ファイルがあった保存のもの。
    /// 機微な保存のものは書かない（機微なファイルのパスはセッションに残さない）
    pub fn session_temporary(&self) -> Option<PathBuf> {
        if self.0.sensitivity == Sensitivity::Sensitive {
            return None;
        }
        match self.phase() {
            WritePhase::ViaTemporary(temporary)
            | WritePhase::Abandoned {
                temporary: Some(temporary),
            } => Some(temporary),
            WritePhase::Preparing
            | WritePhase::InPlace
            | WritePhase::Abandoned { temporary: None } => None,
        }
    }

    /// 結果を置き、待っている側を起こす（裏のスレッドから）
    pub fn put(&self, result: WriteResult) {
        *self.lock() = OutcomeState::Ended(result);
        self.0.ended.notify_all();
    }

    /// 置いた結果を取り出す（まだ置いていない・取り出したあとなら `None`）
    pub fn take(&self) -> Option<WriteResult> {
        let mut state = self.lock();
        match std::mem::replace(&mut *state, OutcomeState::Taken) {
            OutcomeState::Ended(result) => Some(result),
            OutcomeState::Writing => {
                *state = OutcomeState::Writing;
                None
            }
            OutcomeState::Taken => None,
        }
    }

    /// まだ書いている途中か（結果を置いていない）
    pub fn is_writing(&self) -> bool {
        matches!(*self.lock(), OutcomeState::Writing)
    }

    /// 同じ置き場か（写しどうしも同じ。テストの環境が、待つよう頼まれた保存を見分ける）
    #[cfg(test)]
    pub fn same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    /// 書き終えるのを `deadline` まで待つ。書き終えたら `true`
    fn wait_until(&self, deadline: Instant) -> bool {
        let mut state = self.lock();
        while matches!(*state, OutcomeState::Writing) {
            let Some(left) = deadline.checked_duration_since(Instant::now()) else {
                return false;
            };
            state = self
                .0
                .ended
                .wait_timeout(state, left)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
        true
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, OutcomeState> {
        self.0.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// 書いている状態（裏のスレッドが [`file::save`] で移す）
    fn phase_mutex(&self) -> &Mutex<WritePhase> {
        &self.0.phase
    }

    fn phase_lock(&self) -> std::sync::MutexGuard<'_, WritePhase> {
        self.0.phase.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// 書いている保存 `writes` が終わるのを `limit` まで待ち、書き終えていないものを返す（本物の環境の
/// [`Host::wait_for_writes`]）。待った数と時間をログに書く（待つものがなければ書かない）
fn wait_for(writes: &[WriteOutcome], limit: Duration) -> Vec<WriteOutcome> {
    if writes.is_empty() {
        return Vec::new();
    }
    let started = Instant::now();
    // 上限が大きすぎて時刻にできなければ待たない（渡すのは 10 秒なので、ここへは来ない）
    let deadline = started.checked_add(limit).unwrap_or(started);
    let unfinished: Vec<WriteOutcome> = writes
        .iter()
        .filter(|write| !write.wait_until(deadline))
        .cloned()
        .collect();
    log::info!(
        "file.writes_awaited count={} unfinished={} ms={}",
        writes.len(),
        unfinished.len(),
        started.elapsed().as_millis()
    );
    unfinished
}

/// 外部コマンドの結果（標準出力か、利用者に見せる失敗の理由と終了コード）を待つ Future
pub type CommandOutput = HostFuture<Result<String, CommandFailure>>;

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
    /// 使用回数のファイル（書き戻すのを 1 つずつ通す）
    usage: UsageStore,
    /// 一時フォルダ（直下のファイルはその場で書く）。初めて保存するときに、裏のスレッドで 1 度だけ調べる
    temporary_folders: Arc<OnceLock<TemporaryFolders>>,
    /// ファイルとデータフォルダの仕事を実行する I/O ワーカー
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "画面の入口を I/O ワーカーに移すまで、製品のコードからは使わない（一時的）"
        )
    )]
    worker: IoWorker,
}

impl Disk {
    /// 作るときに、外部コマンドに渡す `PATH` を要るなら裏で取りに行く（画面を出すのを待たせない）
    pub fn new() -> Self {
        let temporary_folders = Arc::default();
        Self {
            child_env: crate::login_path::ChildEnv::detect(),
            usage: UsageStore::default(),
            worker: IoWorker::new(Places::of_environment(), Arc::clone(&temporary_folders)),
            temporary_folders,
        }
    }

    /// 設定ファイルと状態ファイルを読む（`zz --keys` が、ウインドウも外界への入口も作らずに表示の言語を決める）。
    /// `Disk` を作るのは `main.rs` だけなので、画面のコードからは呼ばない
    pub fn read_settings() -> (Loaded, StateFile) {
        (config_file::load(), state_store::load())
    }

    /// 起動のとき、ウインドウを作る前に、持ち主になれたらセッションを読む（[`session::open`]）。ウインドウを出す前に
    /// `main.rs` だけが呼ぶ
    pub fn open_session(launch: Launch, problems: &mut Vec<Message>) -> (Launch, Option<Session>) {
        session::open(launch, session::claim, session::load, problems)
    }
}

impl Host for Disk {
    fn load_file(&self, path: &Path) -> Result<(PathBuf, DecodedFile), LoadError> {
        file::load(path)
    }

    fn canonical_path(&self, path: &Path) -> Option<PathBuf> {
        file::canonical(path)
    }

    fn load_file_as(&self, path: &Path, encoding: TextEncoding) -> Result<DecodedFile, LoadError> {
        file::load_as(path, encoding)
    }

    fn disk_stamp(&self, path: &Path) -> Option<DiskStamp> {
        file::stamp(path)
    }

    fn disk_stamp_in_background(&self, path: &Path) -> HostFuture<Option<DiskStamp>> {
        let path = path.to_path_buf();
        Box::pin(smol::unblock(move || file::stamp(&path)))
    }

    fn load_file_as_in_background(
        &self,
        path: &Path,
        encoding: TextEncoding,
    ) -> HostFuture<Result<DecodedFile, LoadError>> {
        let path = path.to_path_buf();
        Box::pin(smol::unblock(move || file::load_as(&path, encoding)))
    }

    fn read_file_in_background(
        &self,
        path: &Path,
        encoding: Option<TextEncoding>,
    ) -> HostFuture<(Option<DiskStamp>, Result<DecodedFile, LoadError>)> {
        let path = path.to_path_buf();
        Box::pin(smol::unblock(move || {
            let disk = file::stamp(&path);
            let loaded = match encoding {
                Some(encoding) => file::load_as(&path, encoding),
                None => file::load(&path).map(|(_, document)| document),
            };
            (disk, loaded)
        }))
    }

    fn read_in_background(&self, read: BackgroundRead) -> HostFuture<()> {
        Box::pin(smol::unblock(read))
    }

    fn save_file_in_background(
        &self,
        path: &Path,
        bytes: Arc<[u8]>,
        logged_name: String,
        outcome: WriteOutcome,
    ) -> HostFuture<()> {
        let path = path.to_path_buf();
        let folders = Arc::clone(&self.temporary_folders);
        Box::pin(smol::unblock(move || {
            let folders = folders.get_or_init(TemporaryFolders::of_environment);
            outcome.put(file::save(
                &path,
                &bytes,
                &logged_name,
                folders,
                outcome.phase_mutex(),
            ));
        }))
    }

    fn wait_for_writes(&self, writes: &[WriteOutcome], limit: Duration) -> Vec<WriteOutcome> {
        wait_for(writes, limit)
    }

    fn submit(&self, job: FileJob) {
        self.worker.submit(job);
    }

    fn remove_save_temporaries(&self, paths: Vec<PathBuf>) -> HostFuture<Vec<PathBuf>> {
        Box::pin(smol::unblock(move || file::remove_temporaries(&paths)))
    }

    fn file_mode(&self, path: &Path) -> std::io::Result<FileMode> {
        file::mode(path)
    }

    fn set_file_mode(&self, path: &Path, mode: FileMode) -> std::io::Result<()> {
        file::set_mode(path, mode)
    }

    fn read_head(&self, path: &Path, limit: u64) -> Option<Vec<u8>> {
        file::read_head(path, limit)
    }

    fn list_files(&self, dir: &Path, limit: usize) -> Vec<PathBuf> {
        file::list_files(dir, limit)
    }

    fn is_dir(&self, path: &Path) -> bool {
        file::is_dir(path)
    }

    fn path_exists(&self, path: &Path) -> bool {
        file::exists(path)
    }

    fn create_dir(&self, path: &Path) -> std::io::Result<()> {
        file::create_dir(path)
    }

    fn reveal(&self, path: &Path, how: Reveal, cx: &App) {
        match how {
            Reveal::Open => cx.open_with_system(path),
            Reveal::Select => cx.reveal_path(path),
        }
    }

    fn read_clipboard(&self, cx: &App) -> Option<String> {
        cx.read_from_clipboard().and_then(|item| item.text())
    }

    /// macOS は、空の一覧を書くと中身を消す（GPUI が `clearContents` を呼ぶ）。Linux は空の一覧を書けないので、
    /// 空のテキストを書く
    fn clear_clipboard(&self, cx: &mut App) {
        let item = if cfg!(target_os = "macos") {
            ClipboardItem {
                entries: Vec::new(),
            }
        } else {
            ClipboardItem::new_string(String::new())
        };
        cx.write_to_clipboard(item);
    }

    /// Wayland で書けるのは、zz のウインドウにキーボードかマウスのフォーカスがあるとき。GPUI が尋ねられるのは
    /// キーボードのフォーカスのあるウインドウだけなので、それがなければ書けないとみなす（待つ側に倒す）
    fn clipboard_reach(&self, cx: &App) -> ClipboardReach {
        if cx.compositor_name() == "Wayland" && cx.active_window().is_none() {
            ClipboardReach::OutOfReach
        } else {
            ClipboardReach::Writable
        }
    }

    /// GPUI の OS の通知（Linux は freedesktop の通知、macOS は通知センター）に渡す。印はいつも同じにして、
    /// zz の通知を 1 つずつしか残さない。GPUI は、起動のはじめにアプリの名前（`App::set_app_identity`）を
    /// 渡しておくことを求める（`main` で渡す）
    fn notify_os(&self, title: &str, body: &str, cx: &App) {
        cx.show_system_notification(gpui_kit::SystemNotification {
            tag: "zz".into(),
            title: title.to_string().into(),
            body: body.to_string().into(),
            actions: Vec::new(),
        });
    }

    fn load_config(&self) -> Loaded {
        config_file::load()
    }

    fn config_modified(&self) -> Option<SystemTime> {
        config_file::modified()
    }

    fn reload_definitions(&self, cx: &mut App) -> Vec<zz_core::i18n::Message> {
        let mut problems = crate::theme::load(cx);
        problems.extend(crate::languages::load());
        problems
    }

    fn ensure_config(&self) -> Result<PathBuf, zz_core::i18n::Message> {
        config_file::ensure()
    }

    fn load_state(&self) -> StateFile {
        state_store::load()
    }

    fn save_state(&self, state: &StateFile) -> Result<(), zz_core::i18n::Message> {
        state_store::save(state)
    }

    fn os_locale(&self) -> Option<String> {
        sys_locale::get_locale()
    }

    fn persist_session(&self, session: &Session) -> std::io::Result<()> {
        session::persist(session)
    }

    fn load_session_text(&self, file: &TextFile) -> Result<Arc<str>, TextProblem> {
        session::read_text(file)
    }

    fn keep_session_text_aside(&self, file: &TextFile) -> std::io::Result<PathBuf> {
        session::keep_text_aside(file)
    }

    fn kept_session_text_path(&self, file: &TextFile) -> Option<PathBuf> {
        session::kept_text(file)
    }

    fn load_recent(&self, limit: usize) -> RecentFiles {
        recent_store::load(limit)
    }

    fn save_recent(&self, recent: &RecentFiles) -> std::io::Result<()> {
        recent_store::save(recent)
    }

    fn load_recent_commands(&self) -> RecentCommands {
        recent_store::load_commands()
    }

    fn save_recent_commands(&self, recent: &RecentCommands) -> std::io::Result<()> {
        recent_store::save_commands(recent)
    }

    fn load_usage(&self) -> UsageTotals {
        usage_store::load()
    }

    fn merge_usage(&self, delta: &UsageDelta) -> std::io::Result<UsageTotals> {
        self.usage.merge(delta)
    }

    fn save_recording(&self, files: &RecordingFiles) -> std::io::Result<PathBuf> {
        recording_store::save(files)
    }

    fn rewrite_recording(&self, folder: &Path, scene: &str) -> std::io::Result<()> {
        recording_store::rewrite_scene(folder, scene)
    }

    fn remove_recording(&self, folder: &Path) -> std::io::Result<()> {
        recording_store::remove(folder)
    }

    fn config_text(&self) -> std::io::Result<Option<String>> {
        config_file::text()
    }

    fn run_external_command(
        &self,
        command: &str,
        input: String,
        directory: &Path,
    ) -> CommandOutput {
        let (command, directory) = (command.to_string(), directory.to_path_buf());
        let env = self.child_env.clone();
        Box::pin(
            async move { crate::external_command::run(&command, &input, &directory, &env).await },
        )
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

    /// 裏のスレッドで入れる（管理者のパスワードのダイアログに答えるまで、画面を止めない）
    fn install_zz_command(&self) -> HostFuture<Result<Installed, NotInstalled>> {
        Box::pin(smol::unblock(zz_command::install))
    }
}

/// テストの環境: ファイルも設定も記憶の中だけに持ち、書き出されたものを覚えておく。
/// 外部コマンドは動かさず、結果はテストが渡す（[`memory::MemoryHost::finish_command`]。GPUI のテスト用の
/// 実行環境は、ほかのスレッドからの起こしを許さないので、本物のプロセスは待てない）。
/// git も動かさず、テストが置いた情報と `HEAD` の中身を返す（[`memory::MemoryHost::with_git_status`]）
#[cfg(test)]
pub mod memory;

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use gpui_kit::TestAppContext;

    use super::memory::MemoryHost;
    use super::{Disk, Host as _};

    /// 本物の環境は GPUI の OS の通知に渡す。同じ印なので、あとの通知が前のものに置き換わる
    #[gpui_kit::test]
    fn disk_posts_os_notifications_that_replace_each_other(cx: &mut TestAppContext) {
        let disk = Disk {
            child_env: crate::login_path::ChildEnv::default(),
            usage: super::usage_store::UsageStore::default(),
            temporary_folders: std::sync::Arc::default(),
            worker: super::IoWorker::new(super::Places::default(), std::sync::Arc::default()),
        };
        cx.update(|cx| {
            cx.set_app_identity("zz", "zz");
            disk.notify_os("Saved", "a.txt", cx);
            disk.notify_os("Done", "b.txt", cx);
        });
        let shown: Vec<(String, String)> = cx
            .shown_system_notifications()
            .iter()
            .map(|shown| (shown.title.to_string(), shown.body.to_string()))
            .collect();
        assert_eq!(
            shown,
            [
                ("Saved".to_string(), "a.txt".to_string()),
                ("Done".to_string(), "b.txt".to_string()),
            ]
        );
        let delivered = cx.delivered_system_notifications();
        assert_eq!(delivered.len(), 1, "{delivered:?}");
        assert_eq!(delivered[0].title.as_ref(), "Done");
    }

    /// 終了するときは、渡した保存が書き終えるまで待つ（書き終える前に戻らない）。待ち終えたら結果を取り出せる
    #[test]
    fn waiting_for_writes_returns_after_the_writes_end() {
        let outcome = super::WriteOutcome::default();
        let thread = {
            let outcome = outcome.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(50));
                outcome.put(Ok(None));
            })
        };
        let unfinished = super::wait_for(std::slice::from_ref(&outcome), Duration::from_secs(10));
        assert!(unfinished.is_empty());
        assert!(matches!(outcome.take(), Some(Ok(None))));
        assert!(!outcome.is_writing());
        thread.join().unwrap();
    }

    /// 上限まで待っても書き終えない保存（応答しないディスク）は、待ち終えたあとに書き終えていないものとして返す。
    /// 書き終えたものは返さない
    #[test]
    fn waiting_for_writes_gives_up_at_the_limit() {
        let (stuck, ended) = (
            super::WriteOutcome::default(),
            super::WriteOutcome::default(),
        );
        ended.put(Ok(None));
        let started = std::time::Instant::now();
        let unfinished = super::wait_for(&[stuck.clone(), ended], Duration::from_millis(30));
        assert!(started.elapsed() >= Duration::from_millis(30));
        assert_eq!(unfinished.len(), 1);
        assert!(unfinished[0].same(&stuck));
        assert!(stuck.is_writing());
    }

    /// テストの環境は、書き戻された使用回数を足して覚える（数え始めた日は決まった日）。書けないようにすると失敗し、
    /// 累計は変わらない
    #[test]
    fn memory_host_merges_usage() {
        use zz_core::app::usage::{UsageDelta, UsageSection};

        use super::memory::USAGE_TODAY;

        let host = MemoryHost::default();
        let mut delta = UsageDelta::default();
        delta.add(UsageSection::App, "file.save", 2);
        let merged = host.merge_usage(&delta).unwrap();
        assert_eq!(merged.since(), Some(USAGE_TODAY));
        assert_eq!(
            host.merge_usage(&delta)
                .unwrap()
                .count(UsageSection::App, "file.save"),
            4
        );
        host.set_usage_writable(false);
        assert!(host.merge_usage(&delta).is_err());
        assert_eq!(host.load_usage(), host.usage());
        assert_eq!(host.usage().count(UsageSection::App, "file.save"), 4);
    }

    /// テストの環境は、書き出された入力の記録を覚える。同じ名前なら `-2`、書き直すと `scene.toml` が置き換わる。
    /// 書けないようにすると失敗する
    #[test]
    fn memory_host_keeps_recordings() {
        use super::memory::RECORDINGS_DIR;
        use super::{BodyFile, RecordingFiles};

        let host = MemoryHost::default();
        let files = RecordingFiles {
            name: "2026-12-10T04-08-33Z".to_string(),
            scene: "about = \"a\"\n".to_string(),
            body: Some(BodyFile {
                name: "note.md".to_string(),
                bytes: b"x\r\n".to_vec(),
            }),
        };
        let first = host.save_recording(&files).unwrap();
        let second = host.save_recording(&files).unwrap();
        assert_eq!(
            first,
            std::path::Path::new(RECORDINGS_DIR).join("2026-12-10T04-08-33Z")
        );
        assert_eq!(
            second,
            std::path::Path::new(RECORDINGS_DIR).join("2026-12-10T04-08-33Z-2")
        );
        host.rewrite_recording(&first, "about = \"b\"\n").unwrap();
        let saved = host.recordings();
        assert_eq!(saved[0].scene, "about = \"b\"\n");
        assert_eq!(saved[0].rewrites, 1);
        assert_eq!(
            saved[0].body,
            Some(("note.md".to_string(), b"x\r\n".to_vec()))
        );
        assert!(
            host.rewrite_recording(std::path::Path::new("/nowhere"), "")
                .is_err()
        );
        host.set_recordings_writable(false);
        assert!(host.save_recording(&files).is_err());
        assert!(host.rewrite_recording(&first, "").is_err());
        assert_eq!(host.recordings().len(), 2);
        assert_eq!(super::Host::config_text(&host).unwrap(), None);
    }

    /// テストの環境は、出すよう頼まれた通知を覚えておく（出した順）
    #[gpui_kit::test]
    fn memory_host_records_os_notifications(cx: &mut TestAppContext) {
        let host = MemoryHost::default();
        cx.update(|cx| {
            host.notify_os("Saved", "a.txt", cx);
            host.notify_os("Done", "b.txt", cx);
        });
        assert_eq!(
            host.os_notifications(),
            [
                ("Saved".to_string(), "a.txt".to_string()),
                ("Done".to_string(), "b.txt".to_string()),
            ]
        );
    }
}
