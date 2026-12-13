use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use zz_core::app::clipboard_expiry::ClipboardReach;
use zz_core::app::document::{DiskStamp, NotWritten};
use zz_core::app::save_method::{
    self, AfterFailure, FailedStep, FileFacts, FileKind, FolderKind, InPlaceReason, Ownership,
    Proceed, SaveMethod, TemporaryId, WriteAccess, WritePhase,
};
use zz_core::app::state_file::StateFile;
use zz_core::app::usage::UsageTotals;
use zz_core::command::CommandId;
use zz_core::encoding::{DecodedFile, FileMode, TextEncoding};
use zz_core::git::GitInfo;
use zz_core::i18n::Message;

use super::io_worker::{self, FileJob, FileRead, JobKind, LaneKey, ReadAs, Reply};
use super::{
    Host, HostFuture, NotSaved, ParentFolder, Reveal, SaveHow, WriteOutcome, WriteResult, Written,
};
use crate::external_command::CommandFailure;
use crate::host::file::{LoadError, PathKind, Probed, Removal, SaveError};
use crate::host::session::{Ledger, Session, SessionTextRead, TextFile, TextProblem};
use crate::host::zz_command::{Installed, NotInstalled};

/// 書き出されたセッションの要点（タブの ID の並びと、選んでいるタブ）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PersistedSession {
    pub tabs: Vec<u128>,
    pub selected: Option<u128>,
}

/// 試験用の土台が覚えている設定ファイル。更新日時の代わりに、書き換えた回数を持つ
#[derive(Default)]
struct ConfigState {
    /// 中身（`None` はファイルがない）
    text: Option<String>,
    revision: u64,
    /// 置き場所（[`MemoryHost::with_config_file`]）。決めたときは、同じ中身をそのパスのファイルとしても置き、
    /// タブで開いて保存できる（保存すると設定も変わる）。`None` なら場所は決まらない（設定ファイルを開けない）
    path: Option<PathBuf>,
}

#[derive(Default)]
pub struct MemoryHost {
    /// ファイル（パス → 中身のバイト列）。読み書きは本物と同じく、文字コードと改行コードを変換する
    files: Mutex<HashMap<PathBuf, Vec<u8>>>,
    /// ファイルの更新時刻（パス → 書いたときの時計。ディスクの印に使う）
    modified: Mutex<HashMap<PathBuf, u64>>,
    /// ファイルの番号（パス → inode。置いたときに振り、その場で書き直しても変わらない。ディスクの印に使う）
    inodes: Mutex<HashMap<PathBuf, u64>>,
    /// 次に振るファイルの番号から 1 を引いたもの
    last_inode: AtomicU64,
    /// 更新時刻の時計。ファイルに書くたびに 1 つ進む（同じ時刻の書き込みはない）
    clock: AtomicU64,
    /// シンボリックリンク（リンクのパス → 指す先）。ファイルを読み書きするときはたどる
    symlinks: Mutex<HashMap<PathBuf, PathBuf>>,
    /// アクセス権を変えたファイル（ほかは 0o644）
    modes: Mutex<HashMap<PathBuf, FileMode>>,
    /// 書けないファイル（保存すると失敗する）
    unwritable: Mutex<HashSet<PathBuf>>,
    /// ハードリンクが 2 つ以上あるファイル（たどったあとのパス。その場で書く）
    hard_links: Mutex<HashSet<PathBuf>>,
    /// 持ち主がほかの人のファイル（たどったあとのパス。一時ファイルに持ち主を当てられないので、その場で書く）
    other_owners: Mutex<HashSet<PathBuf>>,
    /// 一時フォルダ（直下のファイルはその場で書く）
    temporary_folders: Mutex<Vec<PathBuf>>,
    /// 次の保存で失敗させる手順とエラー（たどったあとのパス → 手順とエラーの種類）
    save_failures: Mutex<HashMap<PathBuf, (FailedStep, std::io::ErrorKind)>>,
    /// 次のその場で書く保存を、途中で失敗させる（たどったあとのパス → 書けたことにする頭のバイト数）
    torn_writes: Mutex<HashMap<PathBuf, usize>>,
    /// 書けた保存の書き方（書けた順）
    save_methods: Mutex<Vec<SaveMethod>>,
    /// 保存の一時ファイルの名前に入れる通し番号
    temporary_serial: AtomicU64,
    /// 消すよう頼まれた、前の起動が残した保存の一時ファイル（消す仕事を実行した順）
    temporary_removals: Mutex<Vec<PathBuf>>,
    /// 消せない保存の一時ファイル（頼まれたら、残ったものとして返す）
    unremovable: Mutex<HashSet<PathBuf>>,
    /// 読めないファイル（読むと失敗する。ディスクの印は取れる。たどったあとのパス）
    unreadable: Mutex<HashSet<PathBuf>>,
    /// 作ったフォルダ
    folders: Mutex<Vec<PathBuf>>,
    /// ファイルマネージャで見せたもの
    revealed: Mutex<Vec<(PathBuf, Reveal)>>,
    /// OS の通知に出すよう頼まれたもの（題と本文）
    os_notifications: Mutex<Vec<(String, String)>>,
    /// 書き出されたセッション（古い順）
    sessions: Mutex<Vec<PersistedSession>>,
    /// 最後に書き出されたセッションの全体（保存していないタブの本文も。戻すテストに渡せる）
    last_session: Mutex<Option<Session>>,
    /// セッションを書き出している間に、画面のスレッドで走っていたスパンの名前（書き出しごと。古い順）
    session_spans: Mutex<Vec<Vec<&'static str>>>,
    /// セッションを書き出せない（データフォルダに書けない）
    session_unwritable: Mutex<bool>,
    /// 書いた本文の控え（本物と同じく、変わっていないタブの本文は書き直さない）
    session_ledger: Mutex<Ledger>,
    /// 本文を書いたタブの ID（書いた順）
    session_text_writes: Mutex<Vec<u128>>,
    /// セッションに残した本文のファイル（場所 → 中身。戻したタブが選ばれたときに読む）
    session_texts: Mutex<HashMap<PathBuf, Vec<u8>>>,
    /// 読むと失敗する、セッションに残した本文のファイル（場所 → 失敗の種類）
    session_text_errors: Mutex<HashMap<PathBuf, std::io::ErrorKind>>,
    /// セッションに残した本文のファイルを読もうとした回数（場所 → 回数。失敗したものも数える）
    session_text_reads: Mutex<HashMap<PathBuf, usize>>,
    /// `session.broken/` へ移した本文のファイル（移した先 → 中身）
    kept_session_texts: Mutex<HashMap<PathBuf, Vec<u8>>>,
    /// セッションに残した本文を `session.broken/` へ移せない
    session_texts_unmovable: Mutex<bool>,
    /// 最後に書き出された最近使ったファイル
    recent: Mutex<Vec<PathBuf>>,
    /// 最後に書き出された、パレットで最近使ったコマンド
    recent_commands: Mutex<Vec<CommandId>>,
    /// 書き戻された使用回数の累計
    usage: Mutex<UsageTotals>,
    /// 使用回数を書き戻せない（データフォルダに書けない）
    usage_unwritable: Mutex<bool>,
    /// 書き出された入力の記録（作った順。`scene.toml` は書き直すと置き換わる）
    recordings: Mutex<Vec<SavedRecording>>,
    /// 入力の記録を書き出せない（データフォルダに書けない）
    recordings_unwritable: Mutex<bool>,
    /// 設定ファイル
    config: Mutex<ConfigState>,
    /// 状態ファイル（`None` はファイルがない）
    state: Mutex<Option<StateFile>>,
    /// 状態ファイルへ書いた回数
    state_writes: AtomicUsize,
    /// 状態ファイルに書けない（状態フォルダに書けない）
    state_unwritable: Mutex<bool>,
    /// 動かすよう頼まれた外部コマンド（古い順）
    commands: Mutex<Vec<PendingCommand>>,
    /// ファイルを読んだ回数（たどったあとのパスごと。文字コードを指定した読み直しも数える）
    loads: Mutex<HashMap<PathBuf, usize>>,
    /// ディスクの印を取った（stat した）回数（たどったあとのパスごと。ファイルがなかったときも数える）
    stamps: Mutex<HashMap<PathBuf, usize>>,
    /// 止めているレーン（鍵 → 書き始めて止まっている保存と、預かっている仕事。[`MemoryHost::hold_lane`]）。ないレーンの
    /// 仕事は、頼まれたときに実行する
    held_lanes: Mutex<HashMap<LaneKey, HeldLane>>,
    /// 止めているレーンで書き始めた保存の通し番号（書き始めた順を見せる。[`MemoryHost::held_write_phases`]）
    held_write_serial: AtomicU64,
    /// git の情報（開いたパスごと）。置いていないファイルはリポジトリの外
    git_status: Mutex<HashMap<PathBuf, GitInfo>>,
    /// git の情報を待たせているなら、渡すのを待っている結果（頼まれた順。[`MemoryHost::hold_git_status`]）。
    /// `None` ならすぐ渡す
    held_git_status: Mutex<Option<Vec<Delivery>>>,
    /// 待たせている保存が、待たれてから書き終えるまでの時間（[`Self::writes_take`]。既定は 0: 待てばすぐ書き終える）
    write_time: Mutex<Duration>,
    /// 裏で書いている保存を待つよう頼まれた上限（頼まれた順。[`Host::wait_for_writes`]）
    write_waits: Mutex<Vec<Duration>>,
    /// 最後のコミット（`HEAD`）に入っている中身（開いたパスごと）。置いていないファイルは `HEAD` にない
    git_head: Mutex<HashMap<PathBuf, Vec<u8>>>,
    /// ホームフォルダ（既定は決まっていない）
    home: Option<PathBuf>,
    /// クリップボードを読むと返す、書く前の中身（Wayland で、zz が書いた直後にデスクトップの知らせが届くまでの間。
    /// [`MemoryHost::lag_clipboard`]）。`None` なら GPUI のクリップボードをそのまま読む
    stale_clipboard: Mutex<Option<String>>,
    /// `zz` コマンドを入れるよう頼まれたときに返す結果（[`MemoryHost::set_zz_command`]。置かなければ失敗を返す）
    zz_command: Mutex<Option<Result<Installed, NotInstalled>>>,
    /// `zz` コマンドを入れるよう頼まれた回数
    zz_command_installs: AtomicUsize,
    /// Wayland のように、クリップボードへ書けるのを zz のウインドウにフォーカスがある間だけにする
    /// （[`MemoryHost::like_wayland`]）
    clipboard_needs_focus: bool,
    /// クリップボードを空にした回数（書けずに何もしなかった回は数えない）
    clipboard_clears: AtomicUsize,
    /// クリップボードを読んだ回数
    clipboard_reads: AtomicUsize,
}

/// 待たせている裏の結果を、待っている側に渡す仕事（[`MemoryHost::release_git_status`]）
type Delivery = Box<dyn FnOnce() + Send>;

/// 止めているレーン（[`MemoryHost::hold_lane`]）
#[derive(Default)]
struct HeldLane {
    /// 書き始めて止まっている保存（レーンの先頭。書く直前の確かめをして書き方を決め、一時ファイルを作ったところで
    /// 止まる。応答しなくなったディスクの代わり）
    writing: Option<HeldWrite>,
    /// まだ始まっていない仕事（頼まれた順）
    queue: VecDeque<FileJob>,
}

/// 止めているレーンで、書き始めて止まっている保存: 書く先と中身と、書き始めたときに決めたことと、結果の置き場と返し先
struct HeldWrite {
    path: PathBuf,
    bytes: Arc<[u8]>,
    logged_name: String,
    started: Started,
    outcome: WriteOutcome,
    reply: Reply<()>,
    /// 書き始めた順（[`MemoryHost::held_write_phases`]）
    order: u64,
    /// 待たれた時間の合計（[`Host::wait_for_writes`] の上限を足していく。[`MemoryHost::writes_take`] に届いたら書く）
    waited: Duration,
}

/// 書き始めたときに決めたこと: 書く直前の印と、書き方
#[derive(Debug)]
struct Started {
    /// 書く直前の印（確かめに使ったもの）
    before: Option<DiskStamp>,
    start: Start,
}

/// 書き始めたときに決めた保存の書き方（本物の裏のスレッドが、書く先を調べて一時ファイルを作るまで）
#[derive(Debug)]
enum Start {
    /// 一時ファイル（このパス）に書いてから名前を替える
    ViaTemporary,
    /// その場で書く
    InPlace(InPlaceReason),
    /// 一時ファイルを作れずに失敗する
    Fail(std::io::ErrorKind),
    /// 書く直前の確かめで、書かない
    Refused(NotWritten),
}

/// テストの環境の自分の番号と、ほかの人の番号（持ち主を比べる）
const OWN_ID: u32 = 1000;
const OTHER_ID: u32 = 1001;

/// 書き出された入力の記録（[`MemoryHost::recordings`]）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedRecording {
    /// フォルダ（`/data/recordings/<名前>`）
    pub folder: PathBuf,
    /// フォルダの名前の元（記録を始めた日時）
    pub name: String,
    /// `scene.toml` の中身（最後に書いたもの）
    pub scene: String,
    /// 書き直した回数（作った時の 1 回を除く）
    pub rewrites: usize,
    /// 本文のファイル（名前と中身）
    pub body: Option<(String, Vec<u8>)>,
}

/// テストの環境で入力の記録を置くフォルダ
pub const RECORDINGS_DIR: &str = "/data/recordings";

/// テストの環境の状態ファイル（状態ファイルを読み書きする仕事のレーン）
pub const STATE_FILE: &str = "/state/state.toml";

/// テストの環境の設定ファイル（置き場所を決めていない設定ファイルの仕事のレーン。決めていればそのパス）
pub const CONFIG_FILE: &str = "/config/zz/config.toml";

/// テストの環境のデータフォルダ（セッションの書き出しのレーン。最近使ったものなどのレーンは、この中のファイル）
pub const DATA_DIR: &str = "/data";

/// テストの環境の今日（時計を読まない。使用回数の数え始めた日になる）
pub const USAGE_TODAY: &str = "2026-12-10";

/// 動かすよう頼まれた外部コマンドと、その結果を渡す口（待っている側が捨てられると送れなくなる）
struct PendingCommand {
    command: String,
    /// 標準入力に渡すもの
    input: String,
    result: smol::channel::Sender<Result<String, CommandFailure>>,
}

/// 毒されたロックでも中身を使う（テストの途中で落ちたスレッドがあっても、続きの確かめを止めない）
fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// 保存の結果の置き場の、書いている状態
fn phase_of(outcome: &WriteOutcome) -> std::sync::MutexGuard<'_, WritePhase> {
    lock(outcome.phase_mutex())
}

/// `value` を待つ Future。`held` で待たせていれば、`held` から渡すまで届かない
fn deliver_later<T: Send + 'static>(
    held: &Mutex<Option<Vec<Delivery>>>,
    value: T,
) -> HostFuture<T> {
    let mut held = lock(held);
    let Some(pending) = held.as_mut() else {
        return Box::pin(std::future::ready(value));
    };
    let (sender, receiver) = smol::channel::bounded(1);
    pending.push(Box::new(move || {
        // 待っている側がもういなければ（タブを閉じた）捨てる
        let _ = sender.try_send(value);
    }));
    Box::pin(async move {
        match receiver.recv().await {
            Ok(value) => value,
            // 渡さないまま捨てた（テストが終わった）: 届かない
            Err(_) => std::future::pending().await,
        }
    })
}

/// `held` で待たせていた結果を、頼まれた順に渡す（そのあとに頼まれたものも、また待たせる）。渡した数を返す
fn deliver_held(held: &Mutex<Option<Vec<Delivery>>>) -> usize {
    let pending = lock(held).as_mut().map_or_else(Vec::new, std::mem::take);
    let count = pending.len();
    for deliver in pending {
        deliver();
    }
    count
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
        self.store(PathBuf::from(path), bytes.to_vec());
        self
    }

    /// ファイルに書いて、更新時刻を進める（置く・保存する・ほかのアプリが書き換える）
    fn store(&self, path: PathBuf, bytes: Vec<u8>) {
        let tick = self.clock.fetch_add(1, Ordering::Relaxed) + 1;
        lock(&self.modified).insert(path.clone(), tick);
        lock(&self.inodes)
            .entry(path.clone())
            .or_insert_with(|| self.new_inode());
        lock(&self.files).insert(path, bytes);
    }

    /// まだ振っていないファイルの番号
    fn new_inode(&self) -> u64 {
        self.last_inode.fetch_add(1, Ordering::Relaxed) + 1
    }

    /// ほかのアプリが一時ファイルに書いて名前を付け替えた（ファイルの番号が変わる）。更新時刻は、前の書き込みと同じ
    /// 時計の刻みの中（進めない。粗い時計のファイルシステム）。同じ中身なら、番号を保たないファイルシステムで
    /// 番号だけが変わったのと同じ
    pub fn replace_file_in_the_same_tick(&self, path: &str, text: &str) {
        let resolved = self.resolve(Path::new(path));
        lock(&self.inodes).insert(resolved.clone(), self.new_inode());
        lock(&self.files).insert(resolved, text.as_bytes().to_vec());
    }

    /// ファイルを書き換える（ほかのアプリが書き換えた。更新時刻も変わる。シンボリックリンクはリンク先に書く）。
    /// 設定ファイルなら、設定も変わる
    pub fn write_file(&self, path: &str, text: &str) {
        self.write_bytes(&self.resolve(Path::new(path)), text.as_bytes().to_vec());
    }

    /// たどったあとのパス `resolved` に書く。設定ファイルなら、設定も変わる（本物と同じく更新日時も変わる）
    fn write_bytes(&self, resolved: &Path, bytes: Vec<u8>) {
        {
            let mut config = lock(&self.config);
            if config.path.as_deref() == Some(resolved) {
                config.text = Some(String::from_utf8_lossy(&bytes).into_owned());
                config.revision += 1;
            }
        }
        self.store(resolved.to_path_buf(), bytes);
    }

    /// 中身はそのままで、更新時刻だけを進める（ほかのアプリが `touch` した）
    pub fn touch_file(&self, path: &str) {
        let tick = self.clock.fetch_add(1, Ordering::Relaxed) + 1;
        lock(&self.modified).insert(self.resolve(Path::new(path)), tick);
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

    /// ハードリンクが 2 つ以上あるファイルにする（保存はその場で書く）
    pub fn with_hard_link(self, path: &str) -> Self {
        let resolved = self.resolve(Path::new(path));
        lock(&self.hard_links).insert(resolved);
        self
    }

    /// 持ち主がほかの人のファイルにする（一時ファイルに持ち主を当てられないので、保存はその場で書く）
    pub fn with_other_owner(self, path: &str) -> Self {
        let resolved = self.resolve(Path::new(path));
        lock(&self.other_owners).insert(resolved);
        self
    }

    /// 一時フォルダを置く（直下のファイルの保存はその場で書く）
    pub fn with_temporary_folder(self, dir: &str) -> Self {
        lock(&self.temporary_folders).push(PathBuf::from(dir));
        self
    }

    /// `path` への次の名前を替える保存を、手順 `step` でエラー `kind` にする（どうなるかは Core の
    /// [`save_method::after_failure`] が答える: その場で書く保存に戻るか、失敗する）
    pub fn fail_next_save(&self, path: &str, step: FailedStep, kind: std::io::ErrorKind) {
        let resolved = self.resolve(Path::new(path));
        lock(&self.save_failures).insert(resolved, (step, kind));
    }

    /// `path` への次のその場で書く保存を、頭の `kept` バイトだけ書いたところで、ディスクがいっぱいで失敗させる
    /// （本物のその場で書く保存は、ファイルを空にしてから書くので、書きかけが残る）
    pub fn tear_next_write(&self, path: &str, kept: usize) {
        let resolved = self.resolve(Path::new(path));
        lock(&self.torn_writes).insert(resolved, kept);
    }

    /// 消せない保存の一時ファイルにする（消す仕事が消せなかったと返し、[`Host::remove_save_temporaries`] が残ったものと
    /// して返す）
    pub fn with_unremovable(self, path: &str) -> Self {
        lock(&self.unremovable).insert(PathBuf::from(path));
        self
    }

    /// 消すよう頼まれた、前の起動が残した保存の一時ファイル（消す仕事を実行した順）
    pub fn temporary_removals(&self) -> Vec<PathBuf> {
        lock(&self.temporary_removals).clone()
    }

    /// 書けた保存の書き方（書けた順）
    pub fn save_methods(&self) -> Vec<SaveMethod> {
        lock(&self.save_methods).clone()
    }

    /// ファイルの番号（inode。たどったあとのパスのもの。ないファイルは `None`）
    pub fn inode(&self, path: &str) -> Option<u64> {
        let resolved = self.resolve(Path::new(path));
        lock(&self.inodes).get(&resolved).copied()
    }

    /// 止めているレーンで書き始めて止まっている保存の、書いている状態（書き始めた順）
    pub fn held_write_phases(&self) -> Vec<WritePhase> {
        let lanes = lock(&self.held_lanes);
        let mut writes: Vec<&HeldWrite> = lanes
            .values()
            .filter_map(|lane| lane.writing.as_ref())
            .collect();
        writes.sort_by_key(|write| write.order);
        writes
            .into_iter()
            .map(|write| phase_of(&write.outcome).clone())
            .collect()
    }

    /// 読めないファイルにする・読めるファイルに戻す（ほかのアプリがアクセス権を変えた。ディスクの印は取れる）
    pub fn set_readable(&self, path: &str, readable: bool) {
        let resolved = self.resolve(Path::new(path));
        let mut unreadable = lock(&self.unreadable);
        if readable {
            unreadable.remove(&resolved);
        } else {
            unreadable.insert(resolved);
        }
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

    /// 設定ファイルを `path` に置く（タブで開ける。開いたタブで保存すると設定も変わる）
    pub fn with_config_file(self, path: &str, text: &str) -> Self {
        lock(&self.config).path = Some(PathBuf::from(path));
        self.write_config(text);
        self
    }

    /// 設定ファイルの置き場所だけを決める（ファイルはまだない。初めての起動の判定を見るため）
    pub fn with_config_path(self, path: &str) -> Self {
        lock(&self.config).path = Some(PathBuf::from(path));
        self
    }

    /// 設定ファイルを書き換える（利用者がほかのエディタで書き換えた。更新日時も変わる）
    pub fn write_config(&self, text: &str) {
        let path = {
            let mut config = lock(&self.config);
            config.text = Some(text.to_string());
            config.revision += 1;
            config.path.clone()
        };
        if let Some(path) = path {
            self.store(path, text.as_bytes().to_vec());
        }
    }

    /// 設定ファイルの今の中身（ないときは `None`）
    pub fn config_text(&self) -> Option<String> {
        lock(&self.config).text.clone()
    }

    /// 状態ファイルを置く（前の起動で書いたもの）
    pub fn with_state(self, state: StateFile) -> Self {
        *lock(&self.state) = Some(state);
        self
    }

    /// 状態ファイルの今の中身（ないときは `None`）
    pub fn state(&self) -> Option<StateFile> {
        lock(&self.state).clone()
    }

    /// 状態ファイルへ書いた回数（書けなかったものも数える）
    pub fn state_write_count(&self) -> usize {
        self.state_writes.load(Ordering::Relaxed)
    }

    /// 状態ファイルに書けるか（状態フォルダに書けなくなった・直った）
    pub fn set_state_writable(&self, writable: bool) {
        *lock(&self.state_unwritable) = !writable;
    }

    /// ファイルを消す（ほかのアプリが消した）
    pub fn remove_file(&self, path: &str) {
        lock(&self.files).remove(Path::new(path));
        lock(&self.inodes).remove(Path::new(path));
    }

    /// セッションを書き出せるか（データフォルダに書けなくなった・直った）
    pub fn set_session_writable(&self, writable: bool) {
        *lock(&self.session_unwritable) = !writable;
    }

    /// セッションに残した本文のファイルを置く（中身はバイト列のまま。壊れたものも置ける）
    pub fn with_session_text(self, path: &str, bytes: &[u8]) -> Self {
        self.put_session_text(path, bytes);
        self
    }

    /// セッションに残した本文のファイルを、作ったあとで置く（[`Self::with_session_text`]）
    pub fn put_session_text(&self, path: &str, bytes: &[u8]) {
        lock(&self.session_texts).insert(PathBuf::from(path), bytes.to_vec());
    }

    /// セッションに残した本文のファイルを、読むと `error` で失敗するようにする（`None` なら直す）
    pub fn set_session_text_error(&self, path: &str, error: Option<std::io::ErrorKind>) {
        let mut errors = lock(&self.session_text_errors);
        match error {
            Some(error) => errors.insert(PathBuf::from(path), error),
            None => errors.remove(Path::new(path)),
        };
    }

    /// セッションに残した本文を `session.broken/` へ移せるか
    pub fn set_session_texts_movable(&self, movable: bool) {
        *lock(&self.session_texts_unmovable) = !movable;
    }

    /// セッションに残した本文のファイル `path` を読もうとした回数（失敗したものも数える）
    pub fn session_text_reads(&self, path: &str) -> usize {
        lock(&self.session_text_reads)
            .get(Path::new(path))
            .copied()
            .unwrap_or(0)
    }

    /// `session.broken/` へ移した本文のファイルの中身
    pub fn kept_session_text(&self, path: &str) -> Option<Vec<u8>> {
        lock(&self.kept_session_texts).get(Path::new(path)).cloned()
    }

    /// 本文を書いたタブの ID（セッションを書き出すたびに、本文が変わったタブだけ。書いた順）
    pub fn session_text_writes(&self) -> Vec<u128> {
        lock(&self.session_text_writes).clone()
    }

    /// 作ったフォルダ（作った順）
    pub fn created_folders(&self) -> Vec<PathBuf> {
        lock(&self.folders).clone()
    }

    /// ファイルマネージャで見せたもの（見せた順）
    pub fn revealed(&self) -> Vec<(PathBuf, Reveal)> {
        lock(&self.revealed).clone()
    }

    /// OS の通知に出すよう頼まれたもの（題と本文。頼まれた順）
    pub fn os_notifications(&self) -> Vec<(String, String)> {
        lock(&self.os_notifications).clone()
    }

    /// Wayland のように、クリップボードを読むと、書いても `old`（書く前の中身）が返るようにする。
    /// `None` で、デスクトップの知らせが届いたことにする（書いた中身が読める）
    pub fn lag_clipboard(&self, old: Option<&str>) {
        *lock(&self.stale_clipboard) = old.map(str::to_string);
    }

    /// Wayland のように、zz のウインドウにフォーカスがない間は、クリップボードへ書けない（空にしても何もしない）
    pub fn like_wayland(mut self) -> Self {
        self.clipboard_needs_focus = true;
        self
    }

    /// クリップボードを空にした回数
    pub fn clipboard_clears(&self) -> usize {
        self.clipboard_clears.load(Ordering::Relaxed)
    }

    /// クリップボードを読んだ回数
    pub fn clipboard_reads(&self) -> usize {
        self.clipboard_reads.load(Ordering::Relaxed)
    }

    /// 動かすよう頼まれた外部コマンド（古い順）
    pub fn commands(&self) -> Vec<String> {
        lock(&self.commands)
            .iter()
            .map(|pending| pending.command.clone())
            .collect()
    }

    /// `index` 番目に頼まれた外部コマンドの、標準入力に渡すもの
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
                .unwrap_or_else(|_| Err(CommandFailure::new("the test dropped the command", None)))
        })
    }

    /// `index` 番目に頼まれた外部コマンドを終わらせる。待っている側がもういなければ（取り消されていれば）
    /// `false`
    pub fn finish_command(&self, index: usize, result: Result<String, CommandFailure>) -> bool {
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

    /// ファイルの本当の場所: `.` と `..` を解き、シンボリックリンクをたどる（パスの途中のフォルダのリンクも。
    /// まだ無いファイルも、リンクのフォルダの下なら本当の置き場になる。輪になっていても止まる）
    fn resolve(&self, path: &Path) -> PathBuf {
        let symlinks = lock(&self.symlinks);
        let mut resolved = normalize(path);
        for _ in 0..8 {
            // いちばん長い、リンクになっている先頭の部分を、指す先に替える
            let Some((link, target)) = resolved
                .ancestors()
                .find_map(|prefix| symlinks.get(prefix).map(|target| (prefix, target)))
            else {
                break;
            };
            let rest = resolved.strip_prefix(link).unwrap_or(Path::new(""));
            resolved = normalize(&target.join(rest));
        }
        resolved
    }

    /// 本物の I/O 層と同じく、パスを解いて解いたパスの表に覚える（[`crate::paths::remember_real_path`]。テストの
    /// スレッドの表）。本物は、まだ無いファイルもある祖先まで解くので、ここもいつも解ける
    fn remember_real_path(&self, path: &Path) -> PathBuf {
        let real = self.resolve(path);
        crate::paths::remember_real_path(path, Some(real.clone()));
        real
    }

    fn exists(&self, path: &Path) -> std::io::Result<()> {
        if lock(&self.files).contains_key(&self.resolve(path)) {
            Ok(())
        } else {
            Err(std::io::Error::from(std::io::ErrorKind::NotFound))
        }
    }

    /// あって、読めるか（[`Self::set_readable`]）
    fn readable(&self, path: &Path) -> std::io::Result<()> {
        self.exists(path)?;
        if lock(&self.unreadable).contains(&self.resolve(path)) {
            Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied))
        } else {
            Ok(())
        }
    }

    /// そのファイルを読んだ回数
    pub fn loads(&self, path: &Path) -> usize {
        lock(&self.loads)
            .get(&self.resolve(path))
            .copied()
            .unwrap_or(0)
    }

    /// レーン `path` の仕事（[`Host::submit`]）を、実行せずに預かる（応答しないディスクの代わり。ほかのレーンの仕事は
    /// 頼まれたときに実行する）。レーンの先頭に来た保存は、書き始めたところで止まる: 書く直前の確かめをして書き方を
    /// 決め、一時ファイルを作り、書いている状態を見せる（[`Self::held_write_phases`]）。書き終えるのは、離すときか、
    /// 終了のときにブロックして待たれて [`Self::writes_take`] の時間が過ぎたとき
    pub fn hold_lane(&self, path: &str) {
        lock(&self.held_lanes)
            .entry(LaneKey::of(Path::new(path)))
            .or_default();
    }

    /// 止めているレーン `path` の先頭の仕事を 1 つ実行して（書き始めて止まっている保存なら書き終えて）、結果を返す
    /// （レーンは止めたまま）。待つ側がいなくなった読む・調べる仕事は、実行せずに捨てて次へ進む。実行したか
    pub fn release_next(&self, path: &str) -> bool {
        let key = LaneKey::of(Path::new(path));
        let ran = loop {
            let (writing, job) = {
                let mut lanes = lock(&self.held_lanes);
                let Some(lane) = lanes.get_mut(&key) else {
                    return false;
                };
                match lane.writing.take() {
                    Some(writing) => (Some(writing), None),
                    None => (None, lane.queue.pop_front()),
                }
            };
            if let Some(writing) = writing {
                self.finish_held(writing);
                break true;
            }
            let Some(job) = job else {
                break false;
            };
            if !job.abandoned() {
                self.run_job(job);
                break true;
            }
        };
        self.start_held_head(&key);
        ran
    }

    /// 止めているレーン `path` で、保存より前に並んでいる仕事（`:` のパレットを閉じてタブに戻ったときの印を取る仕事
    /// など）を実行し、先頭の保存を書き始めたところで止める（レーンは止めたまま）。実行した数を返す
    pub fn release_until_writing(&self, path: &str) -> usize {
        let key = LaneKey::of(Path::new(path));
        let mut ran = 0;
        loop {
            let ahead = lock(&self.held_lanes)
                .get(&key)
                .is_some_and(|lane| lane.writing.is_none() && !lane.queue.is_empty());
            if !ahead || !self.release_next(path) {
                return ran;
            }
            ran += 1;
        }
    }

    /// 止めているレーン `path` で、次の保存を書き終える（前に並んでいる仕事も実行する。レーンは止めたまま）。書き終えた
    /// 保存があったか
    pub fn release_save(&self, path: &str) -> bool {
        self.release_until_writing(path);
        let writing = lock(&self.held_lanes)
            .get(&LaneKey::of(Path::new(path)))
            .is_some_and(|lane| lane.writing.is_some());
        writing && self.release_next(path)
    }

    /// レーン `path` を離す: 書き始めて止まっている保存を書き終え、預かっていた仕事を頼まれた順に全部実行して結果を
    /// 返す（待つ側がいなくなった読む・調べる仕事は捨てる）。そのあとの仕事は、頼まれたときに実行する。実行した数を
    /// 返す
    pub fn release_lane(&self, path: &str) -> usize {
        let lane = lock(&self.held_lanes)
            .remove(&LaneKey::of(Path::new(path)))
            .unwrap_or_default();
        let mut ran = 0;
        if let Some(writing) = lane.writing {
            self.finish_held(writing);
            ran += 1;
        }
        for job in lane.queue {
            if !job.abandoned() {
                self.run_job(job);
                ran += 1;
            }
        }
        ran
    }

    /// 止めているレーン `path` にある仕事の種類（書き始めて止まっている保存が先頭。あとは頼まれた順）
    pub fn queued(&self, path: &str) -> Vec<JobKind> {
        lock(&self.held_lanes)
            .get(&LaneKey::of(Path::new(path)))
            .map_or_else(Vec::new, |lane| {
                lane.writing
                    .iter()
                    .map(|_| JobKind::Save)
                    .chain(lane.queue.iter().map(FileJob::kind))
                    .collect()
            })
    }

    /// 止めているレーン `key` の先頭が、まだ始まっていない保存なら、書き始めて止める
    fn start_held_head(&self, key: &LaneKey) {
        let job = {
            let mut lanes = lock(&self.held_lanes);
            let Some(lane) = lanes.get_mut(key) else {
                return;
            };
            if lane.writing.is_some()
                || lane.queue.front().map(FileJob::kind) != Some(JobKind::Save)
            {
                return;
            }
            lane.queue.pop_front()
        };
        let Some(FileJob::Save {
            path,
            bytes,
            how,
            outcome,
            reply,
        }) = job
        else {
            return;
        };
        let started = self.start(&path, &how, &outcome);
        let writing = HeldWrite {
            path,
            bytes,
            logged_name: how.logged_name,
            started,
            outcome,
            reply,
            order: self.held_write_serial.fetch_add(1, Ordering::Relaxed),
            waited: Duration::ZERO,
        };
        if let Some(lane) = lock(&self.held_lanes).get_mut(key) {
            lane.writing = Some(writing);
        }
    }

    /// 仕事を 1 つ記憶の上で実行して、結果を返す（このスレッドで。待つ側がもういなければ、結果は捨てる）
    fn run_job(&self, job: FileJob) {
        match job {
            FileJob::Read { path, how, reply } => {
                self.remember_real_path(&path);
                let stamp = self.disk_stamp(&path);
                let file = match how {
                    ReadAs::Detect => self.load_now(&path).map(|(_, document)| document),
                    ReadAs::Exactly(encoding) => self.load_as_now(&path, encoding),
                    ReadAs::Like(encoding) => self.load_like_now(&path, encoding),
                };
                let _ = reply.try_send(FileRead { stamp, file });
            }
            FileJob::Save {
                path,
                bytes,
                how,
                outcome,
                reply,
            } => {
                let started = self.start(&path, &how, &outcome);
                outcome.put(self.finish(&path, &bytes, &how.logged_name, &started, &outcome));
                let _ = reply.try_send(());
            }
            FileJob::Probe { path, reply } => {
                let _ = reply.try_send(self.probe_now(&path));
            }
            FileJob::Stamp { path, reply } => {
                let _ = reply.try_send(self.disk_stamp(&path));
            }
            FileJob::ReadHead { path, limit, reply } => {
                let _ = reply.try_send(self.read_head_now(&path, limit));
            }
            FileJob::List { dir, limit, reply } => {
                let _ = reply.try_send(self.list_files_now(&dir, limit));
            }
            FileJob::SetMode { path, mode, reply } => {
                let _ = reply.try_send(self.set_mode_now(&path, mode));
            }
            FileJob::CreateDir { path, reply } => {
                self.create_dir_now(&path);
                let _ = reply.try_send(Ok(()));
            }
            FileJob::RemoveTemporary { path, reply } => {
                let _ = reply.try_send(self.remove_temporary_now(path));
            }
            FileJob::ReadSessionText { file, reply } => {
                let _ = reply.try_send(self.read_session_text_now(&file));
            }
            FileJob::Data(job) => self.run_data(job),
        }
    }

    /// 前の起動が残した保存の一時ファイルを消す（消せないことにしたものは残す: [`MemoryHost::with_unremovable`]）
    fn remove_temporary_now(&self, path: PathBuf) -> Removal {
        let kept = lock(&self.unremovable).contains(&path);
        if !kept {
            lock(&self.files).remove(&path);
        }
        lock(&self.temporary_removals).push(path);
        if kept {
            Removal::Kept(std::io::ErrorKind::PermissionDenied)
        } else {
            Removal::Removed
        }
    }

    /// 文字コードを指定して読む（読んだ回数を数える）
    fn load_as_now(&self, path: &Path, encoding: TextEncoding) -> Result<DecodedFile, LoadError> {
        self.readable(path).map_err(LoadError::Io)?;
        *lock(&self.loads).entry(self.resolve(path)).or_default() += 1;
        let bytes = lock(&self.files)
            .get(&self.resolve(path))
            .cloned()
            .unwrap_or_default();
        zz_core::encoding::decode_as(&bytes, encoding).map_err(|_| LoadError::NotEncoding(encoding))
    }

    /// 読んで、文字コード・改行コードを判別する（読んだ回数を数える）。本物と同じく、開いたパスのまま返す（`..` も
    /// シンボリックリンクも解かない）
    fn load_now(&self, path: &Path) -> Result<(PathBuf, DecodedFile), LoadError> {
        self.readable(path).map_err(LoadError::Io)?;
        *lock(&self.loads).entry(self.resolve(path)).or_default() += 1;
        let bytes = lock(&self.files)
            .get(&self.resolve(path))
            .cloned()
            .unwrap_or_default();
        let document = zz_core::encoding::decode(&bytes).map_err(|_| LoadError::UnknownEncoding)?;
        Ok((path.to_path_buf(), document))
    }

    /// `encoding` として読み、読めなければ判別して読む（本物の [`ReadAs::Like`]）
    fn load_like_now(&self, path: &Path, encoding: TextEncoding) -> Result<DecodedFile, LoadError> {
        match self.load_as_now(path, encoding) {
            Err(LoadError::NotEncoding(_)) => self.load_now(path).map(|(_, file)| file),
            read => read,
        }
    }

    /// アクセス権を変える（置いたファイルだけ）
    fn set_mode_now(&self, path: &Path, mode: FileMode) -> std::io::Result<()> {
        self.exists(path)?;
        lock(&self.modes).insert(self.resolve(path), mode);
        Ok(())
    }

    /// ファイルの先頭を `limit` バイトまで読む（ないファイルは `None`）
    fn read_head_now(&self, path: &Path, limit: u64) -> Option<Vec<u8>> {
        let files = lock(&self.files);
        let bytes = files.get(&self.resolve(path))?.as_slice();
        let end = usize::try_from(limit).map_or(bytes.len(), |limit| limit.min(bytes.len()));
        Some(bytes[..end].to_vec())
    }

    /// フォルダの直下に置いたファイルを `limit` 個まで
    fn list_files_now(&self, dir: &Path, limit: usize) -> Vec<PathBuf> {
        lock(&self.files)
            .keys()
            .filter(|path| path.parent() == Some(dir))
            .take(limit)
            .cloned()
            .collect()
    }

    /// 置いたファイルのどれかが入っているフォルダ（とその上のフォルダ）はある
    fn is_dir_now(&self, path: &Path) -> bool {
        lock(&self.files)
            .keys()
            .any(|file| file.ancestors().skip(1).any(|folder| folder == path))
    }

    /// フォルダを作る（作ったフォルダとして覚えるだけ。いつも作れる）
    fn create_dir_now(&self, path: &Path) {
        lock(&self.folders).push(path.to_path_buf());
    }

    /// セッションに残した本文を読む（本物と同じく、壊れていれば移し、なければ前に移した先を探す:
    /// [`crate::host::session::read_text_to_restore`]）
    fn read_session_text_now(&self, file: &TextFile) -> SessionTextRead {
        match self.load_session_text(file) {
            Ok(text) => SessionTextRead::Read(text),
            Err(TextProblem::Unreadable(error)) if error.kind() == std::io::ErrorKind::NotFound => {
                SessionTextRead::Missing {
                    error,
                    kept: self.kept_session_text_path(file),
                }
            }
            Err(TextProblem::Unreadable(error)) => SessionTextRead::Unreadable(error),
            Err(TextProblem::Damaged(text)) => SessionTextRead::Damaged {
                text,
                kept: self.keep_session_text_aside(file),
            },
        }
    }

    /// セッションに残した本文を読む（読もうとした回数を数える）
    fn load_session_text(&self, file: &TextFile) -> Result<Arc<str>, TextProblem> {
        *lock(&self.session_text_reads)
            .entry(file.path().to_path_buf())
            .or_default() += 1;
        if let Some(&error) = lock(&self.session_text_errors).get(file.path()) {
            return Err(TextProblem::Unreadable(std::io::Error::from(error)));
        }
        let bytes = lock(&self.session_texts).get(file.path()).cloned();
        let bytes = bytes.ok_or_else(|| {
            TextProblem::Unreadable(std::io::Error::from(std::io::ErrorKind::NotFound))
        })?;
        crate::host::session::decode_text(bytes, file.written_len())
    }

    /// 壊れていた本文を `session.broken/` へ移す
    fn keep_session_text_aside(&self, file: &TextFile) -> std::io::Result<PathBuf> {
        if *lock(&self.session_texts_unmovable) {
            return Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied));
        }
        let kept = crate::host::session::kept_text_path(file.path())
            .ok_or_else(|| std::io::Error::from(std::io::ErrorKind::InvalidInput))?;
        let bytes = lock(&self.session_texts)
            .remove(file.path())
            .ok_or_else(|| std::io::Error::from(std::io::ErrorKind::NotFound))?;
        lock(&self.kept_session_texts).insert(kept.clone(), bytes);
        Ok(kept)
    }

    /// 前に `session.broken/` へ移してあれば、移した先
    fn kept_session_text_path(&self, file: &TextFile) -> Option<PathBuf> {
        crate::host::session::kept_text_path(file.path())
            .filter(|kept| lock(&self.kept_session_texts).contains_key(kept))
    }

    /// パスにあるものを調べ、解いたパスを表に覚える（置いたファイルはファイル、置いたファイルのあるフォルダはフォルダ）
    fn probe_now(&self, path: &Path) -> Probed {
        let kind = if self.exists(path).is_ok() {
            PathKind::File {
                stamp: self.disk_stamp(path),
                mode: self.file_mode(path).unwrap_or(FileMode::from_bits(0o644)),
            }
        } else if self.is_dir_now(path) {
            PathKind::Folder
        } else {
            PathKind::Missing
        };
        Probed {
            kind,
            resolved: Some(self.remember_real_path(path)),
        }
    }

    /// git の情報を、[`Self::release_git_status`] まで渡さずに待たせる（git の状態が届く前の編集を確かめる）。
    /// 渡す値は頼まれたときのもの
    pub fn hold_git_status(&self) {
        lock(&self.held_git_status).get_or_insert_with(Vec::new);
    }

    /// 待たせていた git の情報を、頼まれた順に渡す（そのあとに頼まれたものも、また待たせる）。渡した数を返す
    pub fn release_git_status(&self) -> usize {
        deliver_held(&self.held_git_status)
    }

    /// 止めているレーンで書き始めて止まっている保存が、OS から直に終了を頼まれたときなどにブロックして待たれてから
    /// 書き終えるまでの時間（本物の時間は進めない。[`Host::wait_for_writes`] の上限を足していき、届いたら書く）。上限より長く
    /// すると、待ち終えても書き終えない（応答しないディスク）。待たれる前に [`Self::release_lane`] で書くこともできる
    pub fn writes_take(&self, time: Duration) {
        *lock(&self.write_time) = time;
    }

    /// 書いている保存が終わるのを待った回数（[`Host::wait_for_writes`]）
    pub fn writes_awaited(&self) -> usize {
        lock(&self.write_waits).len()
    }

    /// 裏で書いている保存を待つよう頼まれた上限（頼まれた順）
    pub fn write_waits(&self) -> Vec<Duration> {
        lock(&self.write_waits).clone()
    }

    /// 書き始めて止まっている保存 1 つを書き終えて、結果を渡す
    fn finish_held(&self, write: HeldWrite) {
        let HeldWrite {
            path,
            bytes,
            logged_name,
            started,
            outcome,
            reply,
            ..
        } = write;
        outcome.put(self.finish(&path, &bytes, &logged_name, &started, &outcome));
        // 待っている側がもういなければ（タブを閉じた）知らせない（書くことは書く）
        let _ = reply.try_send(());
    }

    /// 書く先を調べた結果（本物の `file::save_if` が `lstat`・`stat` で調べるもの）
    fn facts(&self, path: &Path) -> FileFacts {
        let resolved = self.resolve(path);
        let exists = lock(&self.files).contains_key(&resolved);
        let file = if exists {
            let mode = lock(&self.modes)
                .get(&resolved)
                .map_or(0o644, |mode| mode.bits());
            let unwritable = lock(&self.unwritable);
            let denied = unwritable.contains(path) || unwritable.contains(&resolved);
            FileKind::Regular {
                links: if lock(&self.hard_links).contains(&resolved) {
                    2
                } else {
                    1
                },
                mode: 0o100_000 | mode,
                flags: 0,
                write: if denied {
                    WriteAccess::Denied
                } else {
                    WriteAccess::Allowed
                },
            }
        } else if lock(&self.symlinks).contains_key(&normalize(path)) {
            FileKind::DanglingLink
        } else {
            FileKind::Missing
        };
        let top = resolved.parent().is_some_and(|parent| {
            lock(&self.temporary_folders)
                .iter()
                .any(|dir| dir == parent)
        });
        FileFacts {
            file,
            folder: if top {
                FolderKind::TemporaryTop
            } else {
                FolderKind::Other
            },
        }
    }

    /// 書き始める: 頼まれたら親のフォルダを作り、書く直前の印で書いてよい条件を確かめ、書き方を決めて、書いている状態を
    /// 移す（本物の裏のスレッドが、書く先を調べて一時ファイルを作り、持ち主を当てて確かめるまで。止めているレーンで
    /// 書き始めた保存も、決めた書き方の状態を見せる）
    fn start(&self, path: &Path, how: &SaveHow, outcome: &WriteOutcome) -> Started {
        if how.parent == ParentFolder::Create
            && let Some(parent) = path
                .parent()
                .filter(|parent| !parent.as_os_str().is_empty())
        {
            self.create_dir_now(parent);
        }
        let before = self.stamp_before_write(path);
        if let Err(reason) = how.condition.check(before) {
            return Started {
                before,
                start: Start::Refused(reason),
            };
        }
        let resolved = self.resolve(path);
        let start = match save_method::choose(&self.facts(path)) {
            SaveMethod::InPlace(reason) => {
                let _ = phase_of(outcome).enter_in_place();
                Start::InPlace(reason)
            }
            SaveMethod::Rename => match self.via_temporary(path, &resolved, outcome) {
                Ok(()) => Start::ViaTemporary,
                Err(start) => start,
            },
        };
        Started { before, start }
    }

    /// 書く直前に取る印（本物はフォルダにも印がある。記憶のフォルダは、置いたファイルのあるフォルダ）
    fn stamp_before_write(&self, path: &Path) -> Option<DiskStamp> {
        self.disk_stamp(path).or_else(|| {
            self.is_dir_now(path).then_some(DiskStamp {
                modified: SystemTime::UNIX_EPOCH,
                len: 0,
                inode: None,
            })
        })
    }

    /// 名前を替える保存の一時ファイルを作り、持ち主を当てて確かめる。作れない・当てられないなら、その場で書くか失敗
    /// する書き方（`Err`）
    fn via_temporary(
        &self,
        path: &Path,
        resolved: &Path,
        outcome: &WriteOutcome,
    ) -> Result<(), Start> {
        // 書けない名前（ないファイル）は、フォルダに書けないものとして、一時ファイルを作れない
        let refused = lock(&self.unwritable)
            .contains(path)
            .then_some(std::io::ErrorKind::PermissionDenied);
        let failure = refused.or_else(|| self.take_failure(resolved, FailedStep::CreateTemporary));
        if let Some(kind) = failure {
            return match save_method::after_failure(FailedStep::CreateTemporary, kind) {
                AfterFailure::InPlace(reason) => {
                    let _ = phase_of(outcome).enter_in_place();
                    Err(Start::InPlace(reason))
                }
                AfterFailure::Fail => Err(Start::Fail(kind)),
            };
        }
        let id = TemporaryId {
            process: std::process::id(),
            serial: self.temporary_serial.fetch_add(1, Ordering::Relaxed),
        };
        let name = resolved.file_name().unwrap_or_default();
        let mut phase = phase_of(outcome);
        let _ = phase.created(resolved.with_file_name(save_method::temporary_name(name, id)));
        let original = Ownership {
            owner: if lock(&self.other_owners).contains(resolved) {
                OTHER_ID
            } else {
                OWN_ID
            },
            group: OWN_ID,
            mode: 0o644,
        };
        let made = Ownership {
            owner: OWN_ID,
            ..original
        };
        save_method::check_prepared(original, made).map_err(|reason| {
            let _ = phase.enter_in_place();
            Start::InPlace(reason)
        })
    }

    /// 次の保存で失敗させる手順が `step` なら、そのエラーの種類（一度だけ）
    fn take_failure(&self, resolved: &Path, step: FailedStep) -> Option<std::io::ErrorKind> {
        let mut failures = lock(&self.save_failures);
        match failures.get(resolved) {
            Some(&(failing, kind)) if failing == step => {
                failures.remove(resolved);
                Some(kind)
            }
            _ => None,
        }
    }

    /// 決めた書き方で書き、書けたら書いたあとの印とアクセス権を添える。書けなければ書けなかったあとの印を
    /// 添える（手放したときは取らない）。書く直前の確かめで書かないと決めていたら書かない。書いたら（書けなくても）、
    /// 本物と同じく書く先のパスを解いて表に覚える
    fn finish(
        &self,
        path: &Path,
        bytes: &[u8],
        logged_name: &str,
        started: &Started,
        outcome: &WriteOutcome,
    ) -> WriteResult {
        if let Start::Refused(reason) = started.start {
            return Err(NotSaved::Refused {
                reason,
                now: started.before,
            });
        }
        let written = self.write_started(path, bytes, logged_name, &started.start, outcome);
        self.remember_real_path(path);
        match written {
            Ok(disk) => Ok(Written {
                before: started.before,
                disk,
                mode: self.file_mode(path).ok(),
            }),
            Err(SaveError::Abandoned) => Err(NotSaved::Failed {
                error: SaveError::Abandoned,
                disk: None,
            }),
            Err(error) => Err(NotSaved::Failed {
                error,
                disk: self.disk_stamp(path),
            }),
        }
    }

    /// 決めた書き方で書き、書けたら書いたあとの印を取る（本物と同じく、名前を替える保存は inode を新しくし、その場で
    /// 書く保存は保つ。書けてから保存したことのログを書く）。手放されていたら書かない
    fn write_started(
        &self,
        path: &Path,
        bytes: &[u8],
        logged_name: &str,
        start: &Start,
        outcome: &WriteOutcome,
    ) -> Result<Option<DiskStamp>, SaveError> {
        let reason = match start {
            Start::Fail(kind) => return Err(SaveError::Io(std::io::Error::from(*kind))),
            Start::Refused(_) => return Err(SaveError::Abandoned),
            Start::InPlace(reason) => *reason,
            Start::ViaTemporary => match self.rename(path, bytes, logged_name, outcome)? {
                Some(reason) => reason,
                None => return Ok(self.disk_stamp(path)),
            },
        };
        if lock(&self.unwritable).contains(path) {
            return Err(SaveError::Io(std::io::Error::from(
                std::io::ErrorKind::PermissionDenied,
            )));
        }
        let resolved = self.resolve(path);
        let torn = lock(&self.torn_writes).remove(&resolved);
        if let Some(kept) = torn {
            self.write_bytes(&resolved, bytes.get(..kept).unwrap_or(bytes).to_vec());
            return Err(SaveError::Io(std::io::Error::from(
                std::io::ErrorKind::StorageFull,
            )));
        }
        self.write_bytes(&resolved, bytes.to_vec());
        log::info!(
            "file.saved name={logged_name} bytes={} method=in_place reason={}",
            bytes.len(),
            reason.name()
        );
        lock(&self.save_methods).push(SaveMethod::InPlace(reason));
        Ok(self.disk_stamp(path))
    }

    /// 一時ファイルに書いてから名前を替える（ファイルの番号が新しくなる）。名前を替えられずにその場で書く保存へ戻るなら、
    /// そのわけ
    fn rename(
        &self,
        path: &Path,
        bytes: &[u8],
        logged_name: &str,
        outcome: &WriteOutcome,
    ) -> Result<Option<InPlaceReason>, SaveError> {
        let resolved = self.resolve(path);
        if let Some(kind) = self.take_failure(&resolved, FailedStep::WriteTemporary) {
            return Err(SaveError::Io(std::io::Error::from(kind)));
        }
        if phase_of(outcome).may_rename() == Proceed::Stop {
            return Err(SaveError::Abandoned);
        }
        if let Some(kind) = self.take_failure(&resolved, FailedStep::Rename) {
            return match save_method::after_failure(FailedStep::Rename, kind) {
                AfterFailure::InPlace(_) if phase_of(outcome).enter_in_place() == Proceed::Stop => {
                    Err(SaveError::Abandoned)
                }
                AfterFailure::InPlace(reason) => Ok(Some(reason)),
                AfterFailure::Fail => Err(SaveError::Io(std::io::Error::from(kind))),
            };
        }
        lock(&self.inodes).insert(resolved.clone(), self.new_inode());
        self.write_bytes(&resolved, bytes.to_vec());
        log::info!(
            "file.saved name={logged_name} bytes={} method=rename",
            bytes.len()
        );
        lock(&self.save_methods).push(SaveMethod::Rename);
        Ok(None)
    }

    /// 置いたファイルを読んで判別したもの（本物の開き方と同じく、読んだ回数に数える）。テストが、読み終えた画面を
    /// 作る。置いていない・読めない・判別できないファイルは誤り
    pub fn decoded(&self, path: &str) -> Result<(PathBuf, DecodedFile), LoadError> {
        self.load_now(Path::new(path))
    }

    /// そのファイルの今のディスクの印（ないファイルは `None`。取った回数には数えない。テストが、覚えている印を作る）
    pub fn stamp(&self, path: &str) -> Option<DiskStamp> {
        let resolved = self.resolve(Path::new(path));
        let len = lock(&self.files).get(&resolved)?.len();
        let tick = lock(&self.modified)
            .get(&resolved)
            .copied()
            .unwrap_or_default();
        Some(DiskStamp {
            modified: SystemTime::UNIX_EPOCH + Duration::from_secs(tick),
            len: u64::try_from(len).unwrap_or(u64::MAX),
            inode: lock(&self.inodes).get(&resolved).copied(),
        })
    }

    /// 仕事がディスクの印を取る（更新時刻は、書いたときの時計の秒。取った回数を数える）
    fn disk_stamp(&self, path: &Path) -> Option<DiskStamp> {
        *lock(&self.stamps).entry(self.resolve(path)).or_default() += 1;
        self.stamp(&path.to_string_lossy())
    }

    /// ファイルのアクセス権（決めていなければ `0o644`）
    pub fn file_mode(&self, path: &Path) -> std::io::Result<FileMode> {
        self.exists(path)?;
        Ok(lock(&self.modes)
            .get(&self.resolve(path))
            .copied()
            .unwrap_or(FileMode::from_bits(0o644)))
    }

    /// そのファイルのディスクの印を取った回数
    pub fn stamps(&self, path: &Path) -> usize {
        lock(&self.stamps)
            .get(&self.resolve(path))
            .copied()
            .unwrap_or(0)
    }

    /// 最後に書き出されたセッション（本文も含む）
    pub fn last_session(&self) -> Option<Session> {
        lock(&self.last_session).clone()
    }

    pub fn sessions(&self) -> Vec<PersistedSession> {
        lock(&self.sessions).clone()
    }

    /// セッションを書き出している間に、画面のスレッドで走っていたスパンの名前（書き出しごと。古い順）
    pub fn session_spans(&self) -> Vec<Vec<&'static str>> {
        lock(&self.session_spans).clone()
    }

    pub fn recent(&self) -> Vec<PathBuf> {
        lock(&self.recent).clone()
    }

    /// 前の起動でパレットから使ったコマンドを置く（新しい順）
    pub fn with_recent_commands(self, ids: &[CommandId]) -> Self {
        *lock(&self.recent_commands) = ids.to_vec();
        self
    }

    /// 最後に書き出された、パレットで最近使ったコマンド（新しい順）
    pub fn recent_commands(&self) -> Vec<CommandId> {
        lock(&self.recent_commands).clone()
    }

    /// 書き戻された使用回数の累計
    pub fn usage(&self) -> UsageTotals {
        lock(&self.usage).clone()
    }

    /// 使用回数を書き戻せるか（データフォルダに書けなくなった・直った）
    pub fn set_usage_writable(&self, writable: bool) {
        *lock(&self.usage_unwritable) = !writable;
    }

    /// 書き出された入力の記録（作った順）
    pub fn recordings(&self) -> Vec<SavedRecording> {
        lock(&self.recordings).clone()
    }

    /// 入力の記録を書き出せるか（データフォルダに書けなくなった・直った）
    pub fn set_recordings_writable(&self, writable: bool) {
        *lock(&self.recordings_unwritable) = !writable;
    }

    /// `zz` コマンドを入れるよう頼まれたときに返す結果を置く（置き直すまで、何度頼まれても同じものを返す）
    pub fn set_zz_command(&self, result: Result<Installed, NotInstalled>) {
        *lock(&self.zz_command) = Some(result);
    }

    /// `zz` コマンドを入れるよう頼まれた回数
    pub fn zz_command_installs(&self) -> usize {
        self.zz_command_installs.load(Ordering::Relaxed)
    }
}

impl Host for MemoryHost {
    /// 本物は上限まで書き終えるのを待つので、止めているレーンで書き始めて止まっている保存のうち `writes` にあるものは、
    /// 待った時間の合計が書く時間（[`MemoryHost::writes_take`]）に届いたらここで書く。ほかの保存（ほかのウインドウの
    /// もの）は待たない。書き終えたレーンは止めたまま、次の保存を書き始める
    fn wait_for_writes(&self, writes: &[WriteOutcome], limit: Duration) -> Vec<WriteOutcome> {
        lock(&self.write_waits).push(limit);
        let write_time = *lock(&self.write_time);
        let finished: Vec<(LaneKey, HeldWrite)> = {
            let mut lanes = lock(&self.held_lanes);
            lanes
                .iter_mut()
                .filter_map(|(key, lane)| {
                    let write = lane.writing.as_mut()?;
                    if !writes.iter().any(|waited| waited.same(&write.outcome)) {
                        return None;
                    }
                    write.waited = write.waited.saturating_add(limit);
                    if write.waited < write_time {
                        return None;
                    }
                    lane.writing.take().map(|write| (key.clone(), write))
                })
                .collect()
        };
        for (key, write) in finished {
            self.finish_held(write);
            self.start_held_head(&key);
        }
        writes
            .iter()
            .filter(|write| write.is_writing())
            .cloned()
            .collect()
    }

    /// 止めているレーン（[`MemoryHost::hold_lane`]）の仕事は預かり（先頭に来た保存は書き始めて止める）、ほかは
    /// 頼まれたときにこのスレッドで実行する
    fn submit(&self, job: FileJob) {
        let Some(key) = job.lane(&self.places()) else {
            self.run_job(job);
            return;
        };
        {
            let mut held = lock(&self.held_lanes);
            if let Some(lane) = held.get_mut(&key) {
                let running = lane.writing.as_ref().map(|_| JobKind::Save);
                io_worker::enqueue(&mut lane.queue, running, job);
                drop(held);
                self.start_held_head(&key);
                return;
            }
        }
        self.run_job(job);
    }

    fn reveal(&self, path: &Path, how: Reveal, _: &gpui_kit::App) {
        lock(&self.revealed).push((path.to_path_buf(), how));
    }

    fn read_clipboard(&self, cx: &gpui_kit::App) -> Option<String> {
        self.clipboard_reads.fetch_add(1, Ordering::Relaxed);
        if let Some(old) = lock(&self.stale_clipboard).clone() {
            return Some(old);
        }
        cx.read_from_clipboard().and_then(|item| item.text())
    }

    /// 試験用の土台のクリップボードに、空のテキストを書く（本物の Linux と同じ）。数える
    fn clear_clipboard(&self, cx: &mut gpui_kit::App) {
        if self.clipboard_reach(cx) == ClipboardReach::Writable {
            cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(String::new()));
            self.clipboard_clears.fetch_add(1, Ordering::Relaxed);
        }
    }

    fn clipboard_reach(&self, cx: &gpui_kit::App) -> ClipboardReach {
        if self.clipboard_needs_focus && cx.active_window().is_none() {
            ClipboardReach::OutOfReach
        } else {
            ClipboardReach::Writable
        }
    }

    fn notify_os(&self, title: &str, body: &str, _: &gpui_kit::App) {
        lock(&self.os_notifications).push((title.to_string(), body.to_string()));
    }

    /// 分からない（初めての起動の値は、Core のテストと場面で見る）
    fn os_locale(&self) -> Option<String> {
        None
    }

    fn run_external_command(
        &self,
        command: &str,
        input: String,
        _directory: &Path,
    ) -> super::CommandOutput {
        self.pending(command.to_string(), input)
    }

    /// 置いた情報を返す（本物と同じく、待つのは画面のスレッドで）。待たせていれば、渡すまで届かない
    /// （[`MemoryHost::hold_git_status`]）
    fn git_status(&self, path: &Path) -> HostFuture<Option<GitInfo>> {
        let info = lock(&self.git_status).get(path).cloned();
        deliver_later(&self.held_git_status, info)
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

    /// 頼まれた回数を数え、置いた結果をすぐ返す（本物と同じく、待つのは画面のスレッドで）
    fn install_zz_command(&self) -> HostFuture<Result<Installed, NotInstalled>> {
        self.zz_command_installs.fetch_add(1, Ordering::Relaxed);
        let result = lock(&self.zz_command).clone().unwrap_or_else(|| {
            Err(NotInstalled::Failed(Message::from(
                "no result for installing the zz command",
            )))
        });
        Box::pin(std::future::ready(result))
    }
}

#[cfg(test)]
mod lane_tests;

mod data;
