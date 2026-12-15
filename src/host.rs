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
//! ファイルシステムに触る層（ファイル・セッション・設定ファイル・最近使ったもの・入力の記録・`zz` コマンド）は、このモジュールの下の非公開のモジュールに置く。画面のコードからはブロックする関数が
//! 見えないので、呼ぶとコンパイルが通らない。画面のコードが使う型と、ファイルに触らない関数だけを、ここから
//! 公開する。

use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use gpui_kit::App;
use zz_core::app::document::{DiskStamp, NotWritten, WriteIf};
use zz_core::app::palette_choices::PaletteChoices;
use zz_core::app::recent_commands::RecentCommands;
use zz_core::app::recent_files::RecentFiles;
use zz_core::app::save_method::{Abandon, WritePhase};
use zz_core::git::GitInfo;

use zz_core::cli::Launch;
use zz_core::config::NonBlank;
use zz_core::i18n::Message;
use zz_core::message;
use zz_core::user_text::UserText;

use crate::external_command::{CommandFailure, External};
use io_worker::{DataJob, IoWorker, Places, answer_of, merged_answer_of};

mod config_file;
mod definitions;
mod file;
mod io_worker;
mod recent_store;
mod session;
mod zz_command;

pub use config_file::{Loaded, UnusableReason, log_loaded};
pub use definitions::Definitions;
pub use file::{LoadError, PathKind, Probed, SaveError};
pub use io_worker::{Answer, FileJob, FileRead, OpenedSession, ReadAs, SessionWritten};
#[cfg(test)]
pub use io_worker::{DataKind, JobKind};
pub use session::{Session, SessionTab, SessionText, SessionTextRead, TextFile, TextVersion};
#[cfg(test)]
pub use session::{TextRef, kept_text_path};
pub use zz_command::{Installed, NotInstalled};

/// 画面が外界に頼むこと。裏のスレッド（セッションの書き出し）からも呼ぶので `Send + Sync`
pub trait Host: Send + Sync {
    /// 裏で書いている保存 `writes`（[`Self::save_file`] に渡した結果の置き場）が終わるのを、`limit`
    /// まで画面のスレッドでブロックして待つ（OS から直に終了を頼まれたとき・ウインドウを直に消したとき。消える
    /// ウインドウの保存だけを渡す。ふつうに閉じるときは [`WriteOutcome::ended`] で、止めずに待つ）。返すのは、
    /// 待ち終えても書き終えていない保存（応答しないディスク）
    fn wait_for_writes(&self, writes: &[WriteOutcome], limit: Duration) -> Vec<WriteOutcome>;

    /// ファイルとデータフォルダの仕事を I/O ワーカーに渡して、すぐ戻る。結果は仕事の返し先に届く。画面のコードは、
    /// 下の型の付いた入口（既定の実装）を使う
    fn submit(&self, job: FileJob);

    /// 読む前のディスクの印を取ってから、ファイルを読み、解いたパスも取る（I/O ワーカーで。開く・読み直す・
    /// 戻したタブ・比べる相手）
    fn read_file(&self, path: &Path, how: ReadAs) -> HostFuture<FileRead> {
        let (reply, answer) = smol::channel::bounded(1);
        self.submit(FileJob::Read {
            path: path.to_path_buf(),
            how,
            reply,
        });
        answer_of(answer)
    }

    /// 文字コード・改行コードを変えたバイト列を、利用者のファイルに保存し（I/O ワーカーで）、結果を `outcome` に
    /// 置く。返す Future は、置いたあとに終わる。
    ///
    /// - 書く直前に取ったディスクの印で `condition` を確かめ、合わなければ書かない（[`NotSaved::Refused`]）。
    /// - `parent` が [`ParentFolder::Create`] なら、確かめる前に親のフォルダを作る（途中のフォルダも）。
    /// - ふだんは一時ファイルに書いてから名前を替え、名前を替えると壊れるものがあればその場で書く。シンボリック
    ///   リンクはリンク先を替え、持ち主とアクセス権は保つ。
    /// - 書けたら、書いたあとのディスクの印・解いたパスを返す（[`Written`]）。書けなければ、書けなかった
    ///   あとの印を添える（その場で書く保存が途中で失敗すると、書きかけでファイルが変わる）。
    /// - 書き終える前に終了しても、`outcome` を [`Self::wait_for_writes`] に渡して待て、待ったあとは `outcome` から
    ///   待たずに取り出せる（`outcome` は頼んだ時から書いている途中）。
    fn save_file(
        &self,
        path: &Path,
        bytes: Arc<[u8]>,
        how: SaveHow,
        outcome: WriteOutcome,
    ) -> HostFuture<()> {
        let (reply, answer) = smol::channel::bounded(1);
        self.submit(FileJob::Save {
            path: path.to_path_buf(),
            bytes,
            how,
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

    /// フォルダの中のファイル（フォルダは除く。並びは決まっていない）を `limit` 個まで並べる（I/O ワーカーで）。
    /// 読めなければ空
    fn list_folder(&self, dir: &Path, limit: usize) -> HostFuture<Vec<PathBuf>> {
        let (reply, answer) = smol::channel::bounded(1);
        self.submit(FileJob::List {
            dir: dir.to_path_buf(),
            limit,
            reply,
        });
        answer_of(answer)
    }

    /// フォルダを作る（途中のフォルダも。あれば何もしない。I/O ワーカーで）
    fn create_dir(&self, path: &Path) -> HostFuture<std::io::Result<()>> {
        let (reply, answer) = smol::channel::bounded(1);
        self.submit(FileJob::CreateDir {
            path: path.to_path_buf(),
            reply,
        });
        answer_of(answer)
    }

    // ---- 設定フォルダ・状態フォルダ・データフォルダ（I/O ワーカーで。場所は I/O ワーカーが決める） ----

    /// 設定ファイルの更新日時（ないときは `None`）。確かめるだけの仕事なので、前の頼みがまだ終わっていなければ足さず、
    /// [`Answer::Merged`] を返す
    fn check_config(&self) -> HostFuture<Answer<Option<SystemTime>>> {
        merged_answer_of(ask(self, |reply| DataJob::ConfigModified { reply }))
    }

    /// 設定ファイルを読む（ないときはデフォルト値）
    fn read_config(&self) -> HostFuture<Loaded> {
        answer_of(ask(self, |reply| DataJob::ReadConfig { reply }))
    }

    /// 設定ファイルがなければひな形を書く。設定ファイルの場所を返す（書けなければ知らせる文）
    fn make_config(&self) -> HostFuture<Result<PathBuf, Message>> {
        answer_of(ask(self, |reply| DataJob::MakeConfig { reply }))
    }

    /// テーマのパレットで決めたテーマを、設定ファイルの `[theme]` の `preset` に書く（ほかの行は変えない。なければ
    /// 先にひな形を作り、シンボリックリンクなら指す先に書く）。書いた設定ファイルの場所を返す（書けなければ知らせる
    /// 文）。まだ書き始めていない前の頼みがあれば、それをこれに替える
    fn write_theme(&self, name: NonBlank) -> HostFuture<Answer<Result<PathBuf, Message>>> {
        merged_answer_of(ask(self, |reply| DataJob::WriteTheme { name, reply }))
    }

    /// 設定フォルダのテーマと言語の定義を読む（言語の定義は解析して一覧にする。登録は画面のスレッドで）
    fn read_definitions(&self) -> HostFuture<Definitions> {
        answer_of(ask(self, |reply| DataJob::ReadDefinitions { reply }))
    }

    /// 同梱のテーマを、設定フォルダにないものだけ書き出す（起動のとき）。返すのは書けなかったことを知らせる文
    fn write_bundled_themes(&self) -> HostFuture<Vec<Message>> {
        answer_of(ask(self, |reply| DataJob::WriteBundledThemes { reply }))
    }

    /// 最近使ったファイルを `limit` 個まで読む（ない・読めないときは空）
    fn read_recent(&self, limit: usize) -> HostFuture<RecentFiles> {
        answer_of(ask(self, |reply| DataJob::ReadRecent { limit, reply }))
    }

    /// 最近使ったファイルを書き出す。まだ書き始めていない前の頼みがあれば、その中身をこれに替える
    fn write_recent(&self, recent: RecentFiles) -> HostFuture<Answer<std::io::Result<()>>> {
        merged_answer_of(ask(self, |reply| DataJob::SaveRecent { recent, reply }))
    }

    /// パレットで最近使ったコマンドを読む（ない・読めないときは空）
    fn read_recent_commands(&self) -> HostFuture<RecentCommands> {
        answer_of(ask(self, |reply| DataJob::ReadRecentCommands { reply }))
    }

    /// パレットで最近使ったコマンドを書き出す。まだ書き始めていない前の頼みがあれば、その中身をこれに替える
    fn write_recent_commands(
        &self,
        recent: RecentCommands,
    ) -> HostFuture<Answer<std::io::Result<()>>> {
        merged_answer_of(ask(self, |reply| DataJob::SaveRecentCommands {
            recent,
            reply,
        }))
    }

    /// すべてを検索で打った文字と選んだ候補を読む（ない・読めないときは空）
    fn read_palette_choices(&self) -> HostFuture<PaletteChoices> {
        answer_of(ask(self, |reply| DataJob::ReadPaletteChoices { reply }))
    }

    /// すべてを検索で打った文字と選んだ候補を書き出す。まだ書き始めていない前の頼みがあれば、その中身をこれに替える
    fn write_palette_choices(
        &self,
        choices: PaletteChoices,
    ) -> HostFuture<Answer<std::io::Result<()>>> {
        merged_answer_of(ask(self, |reply| DataJob::SavePaletteChoices {
            choices,
            reply,
        }))
    }

    /// タブの並びと無題のタブを書き出す。まだ書き始めていない前の頼みがあれば、その中身をこれに替える
    fn write_session(&self, session: Session) -> HostFuture<Answer<SessionWritten>> {
        merged_answer_of(ask(self, |reply| DataJob::PersistSession {
            session: Box::new(session),
            reply,
        }))
    }

    /// 起動のときに、セッションの持ち主になって読む（[`session::open`]。起動の準備から 1 度だけ）
    fn open_session(&self, launch: Launch) -> HostFuture<OpenedSession> {
        answer_of(ask(self, |reply| DataJob::OpenSession { launch, reply }))
    }

    /// セッションに残した本文を読む（I/O ワーカーで。戻したタブを選んだとき）。壊れていれば `session.broken/` へ
    /// 移し、なければ前に移した先を探す（[`SessionTextRead`]）
    fn read_session_text(&self, file: &TextFile) -> HostFuture<SessionTextRead> {
        let (reply, answer) = smol::channel::bounded(1);
        self.submit(FileJob::ReadSessionText {
            file: file.clone(),
            reply,
        });
        answer_of(answer)
    }

    /// 前の起動が残した保存の一時ファイル `paths`（セッションの `save_temporaries`）を、I/O ワーカーで 1 つずつ消す
    /// （それぞれのパスのレーンで。応答しないフォルダの 1 つが、ほかを止めない）。消すのは、名前が保存の一時ファイルの
    /// 形で、ふつうのファイルのものだけ。全部消し終えたら届き、消せずに残ったものを返す（次の起動でもう 1 度
    /// 消す。[`file::remove_temporary`]・[`file::tally_removals`]）
    fn remove_save_temporaries(&self, paths: Vec<PathBuf>) -> HostFuture<Vec<PathBuf>> {
        let removals: Vec<_> = paths
            .into_iter()
            .map(|path| {
                let (reply, answer) = smol::channel::bounded(1);
                self.submit(FileJob::RemoveTemporary {
                    path: path.clone(),
                    reply,
                });
                (path, answer_of(answer))
            })
            .collect();
        Box::pin(async move {
            let mut removed = Vec::with_capacity(removals.len());
            for (path, removal) in removals {
                removed.push((path, removal.await));
            }
            file::tally_removals(removed)
        })
    }

    /// ファイルマネージャで見せる。`Reveal::Open` はフォルダを開き、`Reveal::Select` は親のフォルダで選ぶ
    fn reveal(&self, path: &Path, how: Reveal, cx: &App);

    /// OS のクリップボードのテキスト。Linux の Wayland では、zz が書いた直後は、デスクトップから知らせが
    /// 届くまで書く前の中身が返る（GPUI は届いた知らせで読む先を替える）
    fn read_clipboard(&self, cx: &App) -> Option<String>;

    /// OS の通知（通知センター）に `title` と `body` を出す。前に出したものがまだあれば置き換える（置き換えられる
    /// OS で）。出せない OS・利用者が通知を許していないときは何もしない
    fn notify_os(&self, title: &str, body: &str, cx: &App);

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

/// 設定・データのフォルダの仕事を作って `host` に渡し、結果の受け口を返す
fn ask<T, H: Host + ?Sized>(
    host: &H,
    job: impl FnOnce(io_worker::Reply<T>) -> DataJob,
) -> smol::channel::Receiver<T> {
    let (reply, answer) = smol::channel::bounded(1);
    host.submit(FileJob::Data(job(reply)));
    answer
}

/// 保存の頼み方（[`Host::save_file`]）
#[derive(Debug, Clone)]
pub struct SaveHow {
    /// 書いてよい条件（書く直前に確かめる）
    pub condition: WriteIf,
    pub parent: ParentFolder,
}

/// 書く先の親のフォルダを作るか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParentFolder {
    /// 作る（途中のフォルダも。あれば何もしない）。新しいファイルのタブを、そのファイルへ保存するとき
    Create,
    /// 作らない（なければ書けずに失敗する）。読んだことのあるファイルと、別のファイルへの保存
    Existing,
}

/// 裏で書いた保存の結果
pub type WriteResult = Result<Written, NotSaved>;

/// 書けた保存
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Written {
    /// 書く直前のディスクの印（押し切った保存が、ほかの変更を上書きしたかをログに書く）
    pub before: Option<DiskStamp>,
    /// 書いたあとの印（次の保存は、これと比べる。取れなければ `None`）
    pub disk: Option<DiskStamp>,
}

/// 書かなかった・書けなかった保存
#[derive(Debug)]
pub enum NotSaved {
    /// 書く直前に確かめた、書いてよい条件に合わなかったので書かなかった（ファイルは前のまま）。`now` は確かめた印
    Refused {
        reason: NotWritten,
        now: Option<DiskStamp>,
    },
    /// 書けなかった。`disk` は書けなかったあとの印（ない・取れない・手放したなら `None`）
    Failed {
        error: SaveError,
        disk: Option<DiskStamp>,
    },
}

/// 裏で書いた保存の結果の置き場（[`Host::save_file`] が、書き終えたら置く）。作った時から、置くまでは
/// 書いている途中（裏のスレッドが動き出す前に終了しても待てる）。終了するときは、[`Host::wait_for_writes`] で待った
/// あと、画面のスレッドの続きを待たずに取り出す。写しは同じ置き場を指す
#[derive(Debug, Clone, Default)]
pub struct WriteOutcome(Arc<OutcomeSlot>);

/// 置き場の中身と、書き終えたことを待っている側を起こす合図と、書いている状態
#[derive(Debug)]
struct OutcomeSlot {
    state: Mutex<OutcomeState>,
    /// 書き終えたことの合図（ブロックして待つ側: [`WriteOutcome::wait_until`]）
    ended: Condvar,
    /// 書き終えたら閉じるチャネル（何も送らない。ブロックせずに待つ側: [`WriteOutcome::ended`]）
    closed_on_end: (smol::channel::Sender<()>, smol::channel::Receiver<()>),
    /// 書いている状態（名前を替える保存か、その場で書く保存か）。裏のスレッドが移し、終了のときに画面のスレッドが
    /// 手放す（[`file::save_if`]）
    phase: Mutex<WritePhase>,
}

impl Default for OutcomeSlot {
    fn default() -> Self {
        Self {
            state: Mutex::default(),
            ended: Condvar::new(),
            closed_on_end: smol::channel::bounded(1),
            phase: Mutex::default(),
        }
    }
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
    /// 書いている状態（名前を替える保存なら一時ファイルのパスつき）
    pub fn phase(&self) -> WritePhase {
        self.phase_lock().clone()
    }

    /// 終了のときに手放す（その場で書いていれば手放せない。[`WritePhase::abandon`]）。手放した保存は、名前を替えず、
    /// その場でも書かずに、一時ファイルを消して終わる（結果は [`SaveError::Abandoned`]）
    pub fn abandon(&self) -> Abandon {
        self.phase_lock().abandon()
    }

    /// セッションに書く一時ファイルのパス: 一時ファイルに書いている・手放したときに一時ファイルがあった保存のもの
    pub fn session_temporary(&self) -> Option<PathBuf> {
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
        self.0.closed_on_end.0.close();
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

    /// 書き終えたら（結果を置いたら）終わる Future（画面のスレッドが、ブロックせずに書き終えるのを待つ）
    pub fn ended(&self) -> impl Future<Output = ()> + use<> {
        let closed = self.0.closed_on_end.1.clone();
        async move {
            // 何も送られないので、`recv` は書き終えて閉じたときに `Err` で終わる
            let _ = closed.recv().await;
        }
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

    /// 書いている状態（裏のスレッドが [`file::save_if`] で移す）
    fn phase_mutex(&self) -> &Mutex<WritePhase> {
        &self.0.phase
    }

    fn phase_lock(&self) -> std::sync::MutexGuard<'_, WritePhase> {
        self.0.phase.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// 裏で書いている保存（`:w ファイル` の写しも）の書く先と、書き終えた合図と結果。書いている間にタブを閉じたら、
/// 書けなかったことをウインドウが知らせるのに使う（文書の画面とテキストのタブが共に使う）
pub struct WriteWatch {
    pub path: PathBuf,
    pub outcome: WriteOutcome,
    /// 書き終えたら閉じる受け口（送る側は、書き終えたときに落ちる）。タブの画面がまだあれば、そちらが先に結果を
    /// 取り出して知らせる（ウインドウには残らない）
    pub written: smol::channel::Receiver<()>,
}

/// タブの画面が裏で書いている保存（[`WriteWatch`]）の一覧
#[derive(Default)]
pub struct WriteWatches(Vec<WriteWatch>);

impl WriteWatches {
    /// 書く先 `path` と結果の置き場 `outcome` を、書き終えるまで覚える。書き終えたら落とす送る側を返す
    pub fn watch(&mut self, path: &Path, outcome: &WriteOutcome) -> smol::channel::Sender<()> {
        // 書き終えたものは忘れる
        self.0.retain(|watch| !watch.written.is_closed());
        let (sender, written) = smol::channel::bounded(1);
        self.0.push(WriteWatch {
            path: path.to_path_buf(),
            outcome: outcome.clone(),
            written,
        });
        sender
    }

    /// 覚えている保存を渡す（タブを閉じるとき。ウインドウが、書けなかったら知らせる）
    pub fn take(&mut self) -> Vec<WriteWatch> {
        std::mem::take(&mut self.0)
    }

    /// 裏で書いている途中の保存の結果の置き場（終了するとき・ウインドウを閉じるときにウインドウが待つ）
    pub fn in_flight(&self) -> impl Iterator<Item = WriteOutcome> + '_ {
        self.0
            .iter()
            .filter(|watch| watch.outcome.is_writing())
            .map(|watch| watch.outcome.clone())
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

/// 相対パス（`:e` `:sav` `:r`）・外部コマンド・保存先を尋ねるダイアログの基準にするフォルダ: 今のファイル `file` の
/// フォルダ。なければ・消えていればホーム、ホームも決まっていなければ `/`。フォルダがあるかは I/O ワーカーで調べる
/// ので、決まったら届く（文書の画面とテキストのタブが共に使う）
pub fn base_directory(host: &dyn Host, file: Option<&Path>) -> HostFuture<PathBuf> {
    let folder = file.and_then(Path::parent).map(Path::to_path_buf);
    let fallback = host.home_dir().unwrap_or_else(|| PathBuf::from("/"));
    let Some(folder) = folder else {
        return Box::pin(std::future::ready(fallback));
    };
    let probing = host.probe(&folder);
    Box::pin(async move {
        if probing.await.is_folder() {
            folder
        } else {
            fallback
        }
    })
}

/// 書かれた名前（`:e` `:sav` `:r`）をパスにする（[`crate::paths::resolve`]）。相対パスなら、基準のフォルダ
/// （[`base_directory`]）が届いてから決まる。絶対パス（`~/` も）なら基準のフォルダを調べない（今のファイルの
/// フォルダのレーンが止まっていても進む）
pub fn resolve_name(host: &dyn Host, file: Option<&Path>, name: &str) -> HostFuture<PathBuf> {
    let home = host.home_dir();
    let named = crate::paths::resolve(name, Path::new(""), home.as_deref());
    if named.is_absolute() {
        return Box::pin(std::future::ready(named));
    }
    let base = base_directory(host, file);
    Box::pin(async move { base.await.join(named) })
}

/// 外部コマンド `command` を、今のファイル `file` の基準のフォルダ（[`base_directory`]）で動かし、`input` を標準入力に
/// 渡す（`:!` `:r !` `:{範囲}!`。文書の画面とテキストのタブが共に使う）。動かし始めた・終わったことをログに書く
/// （`external` は使い方。コマンドの文・入力・出力は書かない）。失敗したら、利用者に見せる文（コマンドの文と理由）を
/// 返す。返した Future を捨てるとプロセスも止まる。作業フォルダが届くまでは動かさない
pub fn run_external(
    host: &Arc<dyn Host>,
    file: Option<&Path>,
    external: External,
    command: UserText,
    input: String,
) -> HostFuture<Result<String, Message>> {
    log::debug!(
        "ex.external_started kind={} input_bytes={}",
        external.name(),
        input.len()
    );
    let started = Instant::now();
    let directory = base_directory(host.as_ref(), file);
    let host = host.clone();
    Box::pin(async move {
        let directory = directory.await;
        let job = host.run_external_command(&command, input, &directory);
        crate::external_command::finished(job.await, started)
            .map_err(|error| message!("{}: {}", command.as_str(), error))
    })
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
pub struct Disk {
    /// 外部コマンドに渡す環境（macOS の GUI 起動ではログインシェルの `PATH`）
    child_env: crate::login_path::ChildEnv,
    /// ファイルとデータフォルダの仕事を実行する I/O ワーカー
    worker: IoWorker,
}

impl Disk {
    /// 作るときに、外部コマンドに渡す `PATH` を要るなら裏で取りに行く（画面を出すのを待たせない）
    pub fn new() -> Self {
        Self {
            child_env: crate::login_path::ChildEnv::detect(),
            // 一時フォルダ（直下のファイルはその場で書く）は、初めて保存するときに I/O ワーカーで 1 度だけ調べる
            worker: IoWorker::new(Places::of_environment(), Arc::default()),
        }
    }
}

impl Host for Disk {
    fn wait_for_writes(&self, writes: &[WriteOutcome], limit: Duration) -> Vec<WriteOutcome> {
        wait_for(writes, limit)
    }

    fn submit(&self, job: FileJob) {
        self.worker.submit(job);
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
                outcome.put(Ok(super::Written::default()));
            })
        };
        let unfinished = super::wait_for(std::slice::from_ref(&outcome), Duration::from_secs(10));
        assert!(unfinished.is_empty());
        assert!(matches!(outcome.take(), Some(Ok(_))));
        assert!(!outcome.is_writing());
        thread.join().unwrap();
    }

    /// 書き終えるのを待つ Future（終了の待ち）は、結果を置くまで終わらず、置いたら終わる。置いたあとに作った
    /// Future は、すぐ終わる
    #[test]
    fn the_end_of_a_write_can_be_awaited() {
        use std::future::Future as _;
        use std::task::{Context, Waker};

        let outcome = super::WriteOutcome::default();
        let mut ended = std::pin::pin!(outcome.ended());
        let mut cx = Context::from_waker(Waker::noop());
        assert!(ended.as_mut().poll(&mut cx).is_pending());
        outcome.put(Ok(super::Written::default()));
        assert!(ended.as_mut().poll(&mut cx).is_ready());
        let mut later = std::pin::pin!(outcome.ended());
        assert!(later.as_mut().poll(&mut cx).is_ready());
    }

    /// 上限まで待っても書き終えない保存（応答しないディスク）は、待ち終えたあとに書き終えていないものとして返す。
    /// 書き終えたものは返さない
    #[test]
    fn waiting_for_writes_gives_up_at_the_limit() {
        let (stuck, ended) = (
            super::WriteOutcome::default(),
            super::WriteOutcome::default(),
        );
        ended.put(Ok(super::Written::default()));
        let started = std::time::Instant::now();
        let unfinished = super::wait_for(&[stuck.clone(), ended], Duration::from_millis(30));
        assert!(started.elapsed() >= Duration::from_millis(30));
        assert_eq!(unfinished.len(), 1);
        assert!(unfinished[0].same(&stuck));
        assert!(stuck.is_writing());
    }

    /// macOS の SF Mono のファイルは、先頭を読む仕事で丸ごと読める（起動のときに I/O ワーカーで読んでテーマに渡す）
    #[cfg(target_os = "macos")]
    #[test]
    fn disk_reads_the_sf_mono_files_whole() {
        let disk = Disk {
            child_env: crate::login_path::ChildEnv::default(),
            worker: super::IoWorker::new(super::Places::default(), std::sync::Arc::default()),
        };
        for path in crate::theme::SF_MONO_FILES {
            let read = smol::block_on(disk.read_file_head(std::path::Path::new(path), u64::MAX));
            assert!(read.is_some_and(|bytes| !bytes.is_empty()), "{path}");
        }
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
