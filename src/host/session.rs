//! タブの並びと無題のタブの保存・復元（`session.json` と、本文を置く `session/` フォルダ）。
//!
//! 何を残すかは `zz-core` の [`Snapshot`] が決め、ここは JSON との相互変換と読み書きだけをする。
//! 本文は無題のタブと保存していないファイルだけ残し、保存済みのファイルは開き直す。
//! `session.json` には付帯情報と本文のファイルの名前だけを書き、本文はタブごとのファイルに UTF-8 のまま置く。
//! 書き直すのは本文が変わったタブだけ（置き場所と書く順は [`store`]）。
//!
//! 項目を足しやすいよう、知らない項目は読み飛ばし、ない項目は既定値で読む（本文のないタブの ID が読めなければ
//! そのタブを落とす）。版が違うもの・タブの並びがないもの・本文を持つタブの ID か本文のファイルの名前が読めない
//! ものは読まない（読めないものとして退避する。黙って落とすと、次の書き出しで本文を消してしまう）。
//! 列挙型は `Debug` の名前（`Utf8Bom` など）で書き、知らない名前はデフォルト値として読む（total）。
//! 言語は名前（`JSON` など）で書く。読むときに一覧にない名前（消した・名前を変えた定義）は、パスから決め直す。
//! 画面を作ってあるタブの本文は、エディタコンポーネントの Rope のまま受け取り（[`SessionText::Live`]）、
//! 書くときに塊ごとにファイルへ流す（全文の文字列を作らない）。
//! 戻したタブの本文は、選ばれたときに読む（[`SessionText::File`]。それまでは先頭だけを持つ）。
//! ファイルのタブは、読んだとき・保存したときのディスクの印も残す（保存していない変更を残したタブが、閉じている
//! 間にほかで書き換えられたことに次の起動で気づくため）。
//!
//! 開発のビルド（debug）は別の名前（`session.dev.json`・`session.dev/`・`session.dev.broken/`）に書く。開発中の
//! 起動が、入れてある zz のセッション（保存していない本文）を読み書きしないため。
//!
//! セッションを読み書きするのは、データフォルダの `session.lock`（開発のビルドは `session.dev.lock`）をつかんだ
//! 持ち主の zz だけ（[`claim`]）。ほかの zz が持ち主なら、そのウインドウはセッションを戻さず、書き出しもしない
//! （`Launch::SessionHeld`）。錠を使えないファイルシステムでは、守りなしで持ち主として動く。

#![expect(
    clippy::disallowed_methods,
    reason = "I/O 層: セッションのファイルを読み書きする"
)]

mod ledger;
mod store;

use std::borrow::Cow;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, UNIX_EPOCH};

use gpui_kit::base::input::Rope;
use serde::{Deserialize, Serialize};
use zz_core::app::document::{
    Access, Changes, DiskStamp, KnownDisk, Location, Override, Snapshot, ViewOptions,
};
use zz_core::app::tabs::{Pin, Tab, TabId};
use zz_core::cli::Launch;
use zz_core::config::TabWidth;
use zz_core::encoding::{DefaultLineEndings, LineEnding, TextEncoding};
use zz_core::i18n::Message;
use zz_core::sheet::Delimiter;
use zz_core::syntax::{Language, Languages};

pub use ledger::{Ledger, Written};
use store::Store;

/// タブの並びと本文の参照を書くファイル（データフォルダの中）
const FILE_NAME: &str = if cfg!(debug_assertions) {
    "session.dev.json"
} else {
    "session.json"
};

/// 本文のファイルを置くフォルダ（`session.json` の隣）
const TEXT_FOLDER: &str = if cfg!(debug_assertions) {
    "session.dev"
} else {
    "session"
};

/// 戻せなかった本文を移すフォルダ（`session/` の隣。中の形は `session/` と同じ `<持ち分>/<ファイル>`）
const BROKEN_FOLDER: &str = if cfg!(debug_assertions) {
    "session.dev.broken"
} else {
    "session.broken"
};

/// セッションの持ち主がつかむファイル（`session.json` の隣。中身は空。作ったら消さない: 消すと、つかんでいる zz
/// と次の zz が別のファイルをつかむ）
const HOLDER_LOCK: &str = if cfg!(debug_assertions) {
    "session.dev.lock"
} else {
    "session.lock"
};

/// 書き出す形式の版（形を変えたら上げる。読むのもこの版だけ）
const VERSION: u32 = 6;

/// 戻したタブの本文のうち、選ばれる前から読んでおく先頭の長さ（タブのタイトルと、ファイルの検索のプレビュー。
/// プレビューがファイルの頭を読む長さと同じ）
pub const HEAD_BYTES: usize = 64 * 1024;

/// `session.json` の形。書き出すときはパスを借りたまま直列化する（写さない）。
/// `T` は本文の項目の型で、読むときは [`TextRef`]（本文のファイルの名前と長さ）、書くときはその参照。
/// タブの並びがなければ読めない（空として読むと、次の書き出しで本文を消してしまう）
#[derive(Debug, Serialize, Deserialize)]
struct SessionFile<'a, T> {
    version: u32,
    #[serde(default)]
    selected: Option<String>,
    #[serde(borrow)]
    tabs: Vec<TabEntry<'a, T>>,
    /// 書いている途中だった保存の一時ファイル（次の起動で消す。[`Session::save_temporaries`]）
    #[serde(default)]
    save_temporaries: Vec<Cow<'a, Path>>,
}

/// 版だけを先に読む（版で読み方を変える）
#[derive(Deserialize)]
struct VersionOnly {
    version: u32,
}

/// タブ 1 つの項目。ない項目は既定値で読む（[`Default`]。項目を足すときは、足す前に書いたものを読める既定値にする）。
/// 本文を持つのに ID が読めないタブがあれば、`session.json` ごと読めない（[`read_json`]）
#[derive(Debug, Serialize, Deserialize)]
#[serde(default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "JSON の形そのもの。読み込んだあとは Snapshot の enum に直す"
)]
struct TabEntry<'a, T> {
    id: String,
    pinned: bool,
    path: Option<Cow<'a, Path>>,
    /// 無題のタブと保存していないファイルだけ
    text: Option<T>,
    cursor: usize,
    /// いちばん上に見えている行（テキストのタブだけ）
    top_line: usize,
    #[serde(borrow)]
    language: Cow<'a, str>,
    encoding: String,
    /// 新しく増えた改行の既定（CSV / TSV では行の区切り）
    line_ending: String,
    /// CSV / TSV のクォートしたセルの中の改行の既定
    cell_line_ending: String,
    /// セルの中の改行を見分ける区切り文字（`Comma` / `Tab`。読み込んだときの言語のもの。見分けないなら `None`）
    cell_delimiter: String,
    /// 改行コードが混在したファイルの記録を持っていたか（記録は残さず、戻すときにファイルを読んで作り直す）
    mixed_line_endings: bool,
    unsaved: bool,
    read_only: bool,
    soft_wrap: Option<bool>,
    line_numbers: Option<bool>,
    invisibles: Option<bool>,
    /// CSV / TSV を表で見せるか
    table: Option<bool>,
    /// Markdown をプレビューで見せるか
    preview: Option<bool>,
    /// 言語の色付け（このタブで選び直していなければ `None`。開いたときのテキストの重さで決める）
    highlight: Option<bool>,
    /// CSV / TSV の見出しにする行（0 始まり）。見出しなしなら `None`
    header_row: Option<usize>,
    /// CSV / TSV の表で左から固定する列の数。固定しないなら `None`
    frozen_columns: Option<usize>,
    /// このタブだけのタブの幅（範囲の外なら設定に従う）
    tab_width: Option<usize>,
    /// 読んだとき・保存したときのディスクの印（分からない・表せない時刻・新しいファイルなら `None`。確かめない）
    disk: Option<StampEntry>,
    /// 新しいファイルとして開いて、まだ保存していないタブか（ファイルがない。保存するまでにできていたら気づく）
    new_file: bool,
}

/// ない項目の既定値（ID が空なら、本文のないタブは落とす。ほかは名前の分からない列挙型と同じく、それぞれの
/// デフォルト値）
impl<T> Default for TabEntry<'_, T> {
    fn default() -> Self {
        Self {
            id: String::new(),
            pinned: false,
            path: None,
            text: None,
            cursor: 0,
            top_line: 0,
            language: Cow::Borrowed(""),
            encoding: String::new(),
            line_ending: String::new(),
            cell_line_ending: String::new(),
            cell_delimiter: String::new(),
            mixed_line_endings: false,
            unsaved: false,
            read_only: false,
            soft_wrap: None,
            line_numbers: None,
            invisibles: None,
            table: None,
            preview: None,
            highlight: None,
            header_row: None,
            frozen_columns: None,
            tab_width: None,
            disk: None,
            new_file: false,
        }
    }
}

/// ディスクの印（更新時刻は 1970 年からの秒とナノ秒）
#[derive(Debug, Serialize, Deserialize)]
struct StampEntry {
    seconds: u64,
    nanos: u32,
    len: u64,
    /// ファイルの番号（分からなければ `None`）
    inode: Option<u64>,
}

/// 本文のファイルの参照（`session.json` に書く）。ない項目は既定値で読む（名前が `<持ち分>/<ファイル>` の形で
/// なければ、`session.json` ごと読めない。[`read_json`]）
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TextRef {
    /// `session/` からの名前（`<持ち分>/<タブの ID>-<通し番号>.txt`。[`store`]）
    file: String,
    /// 本文の長さ（バイト）。読むときに、書き終えたファイルかを確かめる
    len: u64,
}

impl TextRef {
    pub fn new(file: String, len: u64) -> Self {
        Self { file, len }
    }
}

/// 1 つのタブの保存する中身
#[derive(Debug, Clone, PartialEq)]
pub struct SessionTab {
    pub tab: Tab,
    pub snapshot: Snapshot,
    /// `None` なら保存済みのファイルなので開き直す
    pub text: Option<SessionText>,
    pub cursor: usize,
    /// いちばん上に見えている行（テキストのタブだけが残す。文書の画面のタブは 0）
    pub top_line: usize,
}

/// 残すタブの本文。
///
/// 画面を作ってあるタブは、エディタコンポーネントの Rope をそのまま持つ（clone は O(1) で中身を共有し、
/// Send + Sync なので裏のスレッドへ渡せる）。書き出しのたびに画面のスレッドで全文を写さないため。
/// 書くときは塊ごとにファイルへ流すので、裏のスレッドでも全文の文字列を作らない。
/// 戻したがまだ選んでいないタブは、本文のファイルを指すだけで、中身は選ばれたときに読む
#[derive(Debug, Clone)]
pub enum SessionText {
    /// 画面を作ってあるタブの、書き出すときの本文
    Live(LiveText),
    /// 読んである本文（選ばれたときにファイルから読んだもの）
    Stored(Arc<str>),
    /// 本文のファイル（戻したが、まだ読んでいない）
    File(TextFile),
}

/// 画面を作ってあるタブの本文と、その版
#[derive(Debug, Clone)]
pub struct LiveText {
    pub rope: Rope,
    pub version: TextVersion,
}

/// 画面の本文の版。同じ画面で同じ版なら、本文も同じ（中身を比べずに、書き直すかを決める。[`Ledger`]）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextVersion {
    /// 本文を持つ画面（エディタコンポーネント）の番号
    pub view: u64,
    /// 文書の世代（本文が変わるたびに進む）
    pub generation: u64,
}

/// 戻したタブの本文のファイル
#[derive(Debug, Clone, PartialEq)]
pub struct TextFile {
    /// 読むファイル
    path: PathBuf,
    /// `session.json` に書く参照（次の書き出しでも同じファイルを指す）
    reference: TextRef,
    /// 先頭（[`HEAD_BYTES`] まで。字の途中では切らない。タイトルとプレビューに使う）
    head: Arc<str>,
}

impl TextFile {
    #[cfg(test)]
    pub fn new(path: PathBuf, reference: TextRef, head: &str) -> Self {
        Self {
            path,
            reference,
            head: Arc::from(head),
        }
    }

    /// 読むファイル（読む仕事のレーンを決める。書き出しはファイルを読み直さずに参照だけを指す）
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// 書いたときの長さ（バイト）
    pub fn written_len(&self) -> u64 {
        self.reference.len
    }

    pub fn reference(&self) -> &TextRef {
        &self.reference
    }
}

/// 残した本文を読めなかったわけ
#[derive(Debug)]
pub enum TextProblem {
    /// ファイルがない・読めない
    Unreadable(std::io::Error),
    /// 長さが書いたときと違う・UTF-8 として読めない（書き終える前に止まった・外で書き換えられた）。
    /// 持つのは読めた所まで（読めない字は置き換える）
    Damaged(String),
}

/// 戻すタブの本文を読んだ結果（[`read_text_to_restore`]）。読めなければ、次に何をしたか（壊れていれば移した・
/// なければ前に移した先を探した）も持つ。どう知らせるかは画面のコードが決める
#[derive(Debug)]
pub enum SessionTextRead {
    Read(Arc<str>),
    /// 今は読めない（ないのではない。一時的かもしれない）
    Unreadable(std::io::Error),
    /// ない。前に壊れていて `session.broken/` へ移してあれば、移した先
    Missing {
        error: std::io::Error,
        kept: Option<PathBuf>,
    },
    /// 壊れていた（読めた所 `text`）ので `session.broken/` へ移した。`kept` は移した先か、移せなかったわけ
    Damaged {
        text: String,
        kept: std::io::Result<PathBuf>,
    },
}

/// ログに書く文（読めた中身は書かない）
impl std::fmt::Display for TextProblem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unreadable(error) => error.fmt(f),
            Self::Damaged(text) => write!(f, "damaged ({} bytes could be read)", text.len()),
        }
    }
}

impl SessionText {
    /// 画面の本文
    pub fn live(rope: Rope, version: TextVersion) -> Self {
        Self::Live(LiveText { rope, version })
    }

    /// 長さ（バイト。どれも読まずに答える）
    pub fn len(&self) -> u64 {
        let len = match self {
            Self::Live(live) => live.rope.len(),
            Self::Stored(text) => text.len(),
            Self::File(file) => return file.written_len(),
        };
        u64::try_from(len).unwrap_or(u64::MAX)
    }

    /// 空か（どれも読まずに長さで答える）
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// 先頭（[`HEAD_BYTES`] まで。字の途中では切らない）。画面の本文は先頭だけを写す
    pub fn head(&self) -> Cow<'_, str> {
        match self {
            Self::Live(live) => {
                let mut head = String::new();
                for chunk in live.rope.chunks() {
                    let room = HEAD_BYTES - head.len();
                    if chunk.len() >= room {
                        head.push_str(&chunk[..chunk.floor_char_boundary(room)]);
                        break;
                    }
                    head.push_str(chunk);
                }
                Cow::Owned(head)
            }
            Self::Stored(text) => Cow::Borrowed(&text[..text.floor_char_boundary(HEAD_BYTES)]),
            Self::File(file) => Cow::Borrowed(&file.head),
        }
    }

    /// 先頭が本文の全部か
    pub fn head_is_whole(&self) -> bool {
        u64::try_from(self.head().len()).is_ok_and(|head| head == self.len())
    }

    /// ファイルの検索のプレビューに見せる本文（読んである本文は全部、ファイルの本文は先頭）
    pub fn preview(&self) -> Arc<str> {
        match self {
            Self::Stored(text) => text.clone(),
            Self::File(file) => file.head.clone(),
            Self::Live(_) => Arc::from(self.head()),
        }
    }

    /// 読んである全文（戻すとき）。読んだ本文はそのまま貸し、画面の本文（Rope）は写す（書き出したものを
    /// そのまま戻すテストだけ）。ファイルの本文はまだ読んでいないので `None`（読むのは [`read_text`]）
    pub fn loaded(&self) -> Option<Arc<str>> {
        match self {
            Self::Live(live) => Some(Arc::from(crate::rope_text::whole(&live.rope))),
            Self::Stored(text) => Some(text.clone()),
            Self::File(_) => None,
        }
    }
}

/// 中身が同じなら等しい（持ち方は問わない）。ファイルの本文は読まないので、同じファイルを指すときだけ等しい
impl PartialEq for SessionText {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Live(a), Self::Live(b)) => a.rope == b.rope,
            (Self::Stored(a), Self::Stored(b)) => a == b,
            (Self::Live(live), Self::Stored(text)) | (Self::Stored(text), Self::Live(live)) => {
                live.rope == **text
            }
            (Self::File(a), Self::File(b)) => a.path == b.path && a.reference == b.reference,
            (Self::File(_), _) | (_, Self::File(_)) => false,
        }
    }
}

impl From<&str> for SessionText {
    fn from(text: &str) -> Self {
        Self::Stored(Arc::from(text))
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Session {
    pub tabs: Vec<SessionTab>,
    pub selected: Option<TabId>,
    /// 書いている途中だった名前を替える保存の一時ファイルと、前の起動から消せずに
    /// 残っているもの。次の起動で、セッションの持ち主が消す（[`crate::host::Host::remove_save_temporaries`]）
    pub save_temporaries: Vec<PathBuf>,
}

/// データフォルダの置き場所（プロセスに 1 つ。データフォルダが決まらなければ `None`）
fn data_store() -> Option<MutexGuard<'static, Store>> {
    static STORE: OnceLock<Option<Mutex<Store>>> = OnceLock::new();
    let store = STORE
        .get_or_init(|| crate::paths::data_dir().map(|dir| Mutex::new(Store::new(&dir))))
        .as_ref()?;
    Some(
        store
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner),
    )
}

/// 読めなかった `session.json`。前回のタブは戻せないが、中身は別の名前で残して知らせる
#[derive(Debug)]
pub struct Broken {
    /// 中身を移して残した場所（移せなかったら `None`）
    kept: Option<PathBuf>,
    reason: String,
}

impl Broken {
    /// 知らせる文。残したファイルは名前だけにする（フォルダまで書くと長くて、ステータスバーで切れる。
    /// 場所は移したときにログに書いてある）
    pub fn message(&self) -> Message {
        match &self.kept {
            Some(kept) => zz_core::message!(
                "Cannot restore the previous session (kept as {}): {}",
                Path::new(kept.file_name().unwrap_or(kept.as_os_str())).display(),
                self.reason
            ),
            None => zz_core::message!("Cannot restore the previous session: {}", self.reason),
        }
    }
}

/// 見せる文
impl std::fmt::Display for Broken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message().to_string())
    }
}

/// セッションの持ち主（[`claim`]）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Holder {
    /// このプロセス: セッションを読み書きする（錠を使えないファイルシステムでも、守りなしでこちら）
    This,
    /// ほかの zz: セッションを読まず、書き出さない（置き場も、書く・消す・移すを断る）
    Another,
}

/// セッションの持ち主になる: データフォルダの `session.lock` をつかむ（待たない）。起動のとき、[`load`] の前に
/// 呼ぶ（2 度目からは同じ答え。持ち主が終わっても、途中で持ち主に上がらない）。つかんだ錠は、プロセスが終わるまで
/// 放さない。データフォルダが決まらなければ [`Holder::This`]（今までどおり、読まず書かない）
pub fn claim() -> Holder {
    match data_store() {
        Some(mut store) => store.claim(),
        None => Holder::This,
    }
}

/// 起動のときに、セッションをどう扱うかを決めて読む（起動の準備から 1 度だけ呼ぶ。`claim` は [`claim`]、`load` は
/// [`load`]。テストは、呼ばれた順を数えるものを渡す）。返すのは、ウインドウの起動の種類と戻すセッション。
///
/// - ふつうの起動（[`Launch::Normal`]）だけが持ち主になろうとし、持ち主と決まってから読む。読めなかったセッション
///   は、別の名前で残したことを `problems` に足して空で始める
/// - ほかの zz が持ち主なら、読まずに知らせを `problems` に足して [`Launch::SessionHeld`] にする（このウインドウの
///   タブは残さない）
/// - 差分ビューアとして呼ばれたとき（[`Launch::DiffOnly`]）は、錠もつかまず読まない
pub fn open(
    launch: Launch,
    claim: impl FnOnce() -> Holder,
    load: impl FnOnce() -> Result<Option<Session>, Broken>,
    problems: &mut Vec<Message>,
) -> (Launch, Option<Session>) {
    match launch {
        Launch::Normal => match claim() {
            Holder::This => {
                let session = load().unwrap_or_else(|broken| {
                    problems.push(broken.message());
                    None
                });
                (Launch::Normal, session)
            }
            Holder::Another => {
                problems.push(Message::new(
                    "Another zz is using the session, so the tabs in this window will not be kept.",
                ));
                (Launch::SessionHeld, None)
            }
        },
        Launch::DiffOnly | Launch::SessionHeld => (launch, None),
    }
}

/// 保存しておいたセッションを読む（持ち主のときだけ呼ぶ。[`claim`]）。ないときは `Ok(None)`。
/// 読めなければ、次の書き出しで消えないように `session.json.broken` へ移して `Err` で知らせる。
/// 本文は先頭だけを読む（全文は、タブが選ばれたときに [`read_text`] で）
pub fn load() -> Result<Option<Session>, Broken> {
    let _span = crate::instrument::span("session.load");
    let Some(mut store) = data_store() else {
        return Ok(None);
    };
    let loaded = store.load(&crate::languages::current());
    // 片付けは、置き場が持ち主と確かめて証を渡したときだけ（持ち主でなければ、読みも片付けもしない）
    let permit = store.cleanup_permit();
    drop(store);
    if let Some(permit) = permit {
        clean_up_in_background(permit);
    }
    loaded
}

/// 古い残りもの（壊れていて移して残したもの）を、裏のスレッドで 1 回片付ける（起動のとき。[`store::cleanup`]。
/// 証は持ち主の置き場だけが渡す）
fn clean_up_in_background(permit: store::cleanup::Permit) {
    let spawned = std::thread::Builder::new()
        .name("session cleanup".to_string())
        .spawn(move || {
            let _span = crate::instrument::span("session.clean_up");
            store::cleanup::clean_up(&permit, std::time::SystemTime::now());
        });
    if let Err(error) = spawned {
        log::warn!(
            "session.cleanup_start_failed error={}",
            crate::logger::value(&error)
        );
    }
}

/// セッションを書き出す（本文が変わったタブだけ本文のファイルを書き、`session.json` を置き換える）
/// 時間は呼ぶ側が、書くスレッドごとに名前を分けたスパンで測る（`workspace::persist`）
pub fn persist(session: &Session) -> std::io::Result<()> {
    match data_store() {
        Some(mut store) => store.persist(session),
        None => Ok(()),
    }
}

/// 戻したタブの本文を読む（選ばれたとき）
pub fn read_text(file: &TextFile) -> Result<Arc<str>, TextProblem> {
    let _span = crate::instrument::span("session.read_text");
    let bytes = std::fs::read(&file.path).map_err(TextProblem::Unreadable)?;
    decode_text(bytes, file.written_len())
}

/// 戻すタブの本文を読む（選ばれたとき。I/O ワーカーで）。壊れていれば `session.broken/` へ移し（読めた所も捨てない）、
/// なければ前に移した先を探す（[`SessionTextRead`]）
pub fn read_text_to_restore(file: &TextFile) -> SessionTextRead {
    match read_text(file) {
        Ok(text) => SessionTextRead::Read(text),
        Err(TextProblem::Unreadable(error)) if error.kind() == std::io::ErrorKind::NotFound => {
            SessionTextRead::Missing {
                error,
                kept: kept_text(file),
            }
        }
        Err(TextProblem::Unreadable(error)) => SessionTextRead::Unreadable(error),
        Err(TextProblem::Damaged(text)) => SessionTextRead::Damaged {
            text,
            kept: keep_text_aside(file),
        },
    }
}

/// 本文のファイルの中身を、書いたときの長さ `len` と比べて UTF-8 として読む
pub fn decode_text(bytes: Vec<u8>, len: u64) -> Result<Arc<str>, TextProblem> {
    let complete = u64::try_from(bytes.len()).is_ok_and(|read| read == len);
    match String::from_utf8(bytes) {
        Ok(text) if complete => Ok(Arc::from(text)),
        Ok(text) => Err(TextProblem::Damaged(text)),
        Err(error) => Err(TextProblem::Damaged(
            String::from_utf8_lossy(error.as_bytes()).into_owned(),
        )),
    }
}

/// 壊れていて戻せなかった本文のファイルを `session.broken/` へ移す（次の書き出しで消さない）。返すのは移した先
pub fn keep_text_aside(file: &TextFile) -> std::io::Result<PathBuf> {
    data_store()
        .ok_or_else(|| std::io::Error::other("no data folder"))?
        .keep_text_aside(&file.path)
}

/// 本文のファイルを `session.broken/` へ移してあれば、その場所（[`keep_text_aside`]）
pub fn kept_text(file: &TextFile) -> Option<PathBuf> {
    kept_text_path(&file.path).filter(|kept| kept.is_file())
}

/// 本文のファイル（`<データフォルダ>/session/<持ち分>/<ファイル>`）を移す先
/// （`<データフォルダ>/session.broken/<持ち分>/<ファイル>`）
pub fn kept_text_path(path: &Path) -> Option<PathBuf> {
    let file = path.file_name()?;
    let owner_dir = path.parent()?;
    let owner = owner_dir.file_name()?;
    let folder = owner_dir.parent()?;
    Some(folder.with_file_name(BROKEN_FOLDER).join(owner).join(file))
}

/// `session.json` の中身が読めなかった理由
#[derive(Debug)]
enum ReadError {
    /// JSON として読めない
    Json(serde_json::Error),
    /// 版が [`VERSION`] と違う（書いてあった版）
    Version(u32),
    /// 本文を持つタブの ID か、本文のファイルの名前が読めない（書いてあった ID と名前）
    Text { id: String, file: String },
}

impl ReadError {
    /// ログの `debug` 以上の行に書くわけ（`reason=` の値）: JSON の誤りは種類と行・列、版は書いてあった版の数、
    /// 本文のタブは種類だけ。JSON の誤りの文と、書いてあった ID・本文のファイルの名前は書かない
    fn log_reason(&self) -> String {
        match self {
            Self::Json(error) => crate::logger::json_error(error),
            Self::Version(found) => format!("version found={found}"),
            Self::Text { .. } => "bad_text_entry".to_string(),
        }
    }
}

impl std::fmt::Display for ReadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Json(error) => error.fmt(f),
            Self::Version(found) => write!(f, "version {found} (this zz reads {VERSION})"),
            Self::Text { id, file } => {
                write!(
                    f,
                    "a tab with a saved text has a bad id or file name ({id:?}, {file:?})"
                )
            }
        }
    }
}

/// `session.json` の中身を読む（言語は `languages` から名前で探す。本文のファイルは `folder` の下）。
/// 本文はファイルを指すだけ（先頭はまだ空。[`store`] が読む）。
/// ほかの版は読まない。本文を持つタブの ID か本文のファイルの名前が読めなければ、読まない（そのタブを落とすと、
/// 次の書き出しでその本文を消してしまう）
fn read_json(bytes: &[u8], folder: &Path, languages: &Languages) -> Result<Session, ReadError> {
    let VersionOnly { version } = serde_json::from_slice(bytes).map_err(ReadError::Json)?;
    match version {
        VERSION => {
            let file: SessionFile<TextRef> =
                serde_json::from_slice(bytes).map_err(ReadError::Json)?;
            for entry in &file.tabs {
                if let Some(text) = &entry.text
                    && (parse_id(&entry.id).is_none() || !is_text_name(&text.file))
                {
                    return Err(ReadError::Text {
                        id: entry.id.clone(),
                        file: text.file.clone(),
                    });
                }
            }
            Ok(session_of(file, languages, |reference| {
                SessionText::File(TextFile {
                    path: folder.join(&reference.file),
                    reference,
                    head: Arc::from(""),
                })
            }))
        }
        other => Err(ReadError::Version(other)),
    }
}

/// 読んだ形からセッションに直す（`text` は本文の項目を直す）
fn session_of<T>(
    file: SessionFile<'_, T>,
    languages: &Languages,
    mut text: impl FnMut(T) -> SessionText,
) -> Session {
    Session {
        selected: file.selected.as_deref().and_then(parse_id),
        tabs: file
            .tabs
            .into_iter()
            .filter_map(|entry| from_entry(entry, languages, &mut text))
            .collect(),
        save_temporaries: file
            .save_temporaries
            .into_iter()
            .map(Cow::into_owned)
            .collect(),
    }
}

/// 本文のファイルの名前が `<持ち分>/<ファイル>` の形か（`session/` の外を指さない）
fn is_text_name(name: &str) -> bool {
    let components: Vec<Component<'_>> = Path::new(name).components().collect();
    matches!(
        components.as_slice(),
        [Component::Normal(_), Component::Normal(_)]
    )
}

/// `session.json` の中身を書く。本文は書き終えたファイルの参照（`texts` はタブと同じ並び）。
/// パスは借りたまま直列化する（写さない）
fn write_json(
    out: &mut dyn std::io::Write,
    session: &Session,
    texts: &[Option<TextRef>],
) -> std::io::Result<()> {
    let file = SessionFile::<&TextRef> {
        version: VERSION,
        selected: session.selected.map(format_id),
        tabs: session
            .tabs
            .iter()
            .zip(texts)
            .map(|(session_tab, text)| to_entry(session_tab, text.as_ref()))
            .collect(),
        save_temporaries: session
            .save_temporaries
            .iter()
            .map(|path| Cow::Borrowed(path.as_path()))
            .collect(),
    };
    serde_json::to_writer(out, &file).map_err(std::io::Error::other)
}

/// 読めなかったファイルを移す先（隣の `….broken`）
fn broken_path(path: &Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".broken");
    path.with_file_name(name)
}

/// `session.json`（か、読めずに退避した `session.json.broken`）の中身が指す本文のファイルの名前
/// （`<持ち分>/<ファイル>`）。版は見ずに、タブの並びの本文の名前（`tabs[].text.file`）だけを読む（退避したものは、
/// 今の zz が読めない版のことが多い）。名前を読めなければ（JSON でない・形が違う）、どの本文を指すか分からないので
/// `None`（呼ぶ側は、指しうる本文を消さない）
fn text_names(bytes: &[u8]) -> Option<Vec<String>> {
    let file: NamesOnly = serde_json::from_slice(bytes).ok()?;
    Some(
        file.tabs
            .into_iter()
            .filter_map(|tab| tab.text)
            .map(|text| text.file)
            .collect(),
    )
}

/// 本文の名前だけを読む形（[`text_names`]。ほかの項目は読まない）
#[derive(Deserialize)]
struct NamesOnly {
    tabs: Vec<TabNames>,
}

/// タブ 1 つの、本文の名前だけ（本文を持たないタブは `None`）
#[derive(Deserialize)]
struct TabNames {
    #[serde(default)]
    text: Option<TextName>,
}

/// 本文のファイルの名前（`session/` からの名前）
#[derive(Deserialize)]
struct TextName {
    file: String,
}

/// 読めなかったファイルを隣の `….broken` に移す（前に移したものがあれば置き換える）
fn keep_broken(path: &Path) -> Option<PathBuf> {
    path.file_name()?;
    let kept = broken_path(path);
    // 移した時刻から古さを数える（印は移す前に付ける）
    store::cleanup::mark_kept(path);
    match std::fs::rename(path, &kept) {
        Ok(()) => {
            log::warn!(
                "session.kept_aside name={}",
                crate::logger::file_value(&kept)
            );
            Some(kept)
        }
        Err(error) => {
            log::warn!(
                "session.keep_aside_failed error={}",
                crate::logger::value(&error)
            );
            None
        }
    }
}

fn format_id(id: TabId) -> String {
    format!("{:x}", id.get())
}

fn parse_id(text: &str) -> Option<TabId> {
    u128::from_str_radix(text, 16).ok().map(TabId::new)
}

/// 列挙型を `Debug` の名前で探す
fn by_name<T: Copy + std::fmt::Debug>(all: &[T], name: &str) -> Option<T> {
    all.iter()
        .copied()
        .find(|value| format!("{value:?}") == name)
}

/// 行の区切りとセルの中の改行の既定。セルの中が知らない名前なら、行の区切りと同じ
fn line_endings(line: &str, in_cell: &str) -> DefaultLineEndings {
    let line = by_name(&LineEnding::ALL, line).unwrap_or(LineEnding::Lf);
    DefaultLineEndings {
        line,
        in_cell: by_name(&LineEnding::ALL, in_cell).unwrap_or(line),
    }
}

fn to_override(value: Option<bool>) -> Override {
    match value {
        None => Override::FollowConfig,
        Some(true) => Override::On,
        Some(false) => Override::Off,
    }
}

fn from_override(value: Override) -> Option<bool> {
    match value {
        Override::FollowConfig => None,
        Override::On => Some(true),
        Override::Off => Some(false),
    }
}

/// 書き出す印。1970 年より前の時刻は表せないので残さない（次の起動では確かめない）
fn to_stamp_entry(stamp: DiskStamp) -> Option<StampEntry> {
    let since = stamp.modified.duration_since(UNIX_EPOCH).ok()?;
    Some(StampEntry {
        seconds: since.as_secs(),
        nanos: since.subsec_nanos(),
        len: stamp.len,
        inode: stamp.inode,
    })
}

/// 読んだ印。表せない時刻（手で書き換えたなど）なら `None`（確かめない）
fn from_stamp_entry(entry: &StampEntry) -> Option<DiskStamp> {
    let since = Duration::from_secs(entry.seconds)
        .checked_add(Duration::from_nanos(u64::from(entry.nanos)))?;
    Some(DiskStamp {
        modified: UNIX_EPOCH.checked_add(since)?,
        len: entry.len,
        inode: entry.inode,
    })
}

/// 保存しておいた名前から言語を決める。
///
/// 一覧にある名前（大文字小文字は問わない）ならその言語。なければ（定義ファイルを消した、名前を変えた）、
/// ファイルならパスから決め直し、無題のタブならプレーンテキスト
fn language_of(name: &str, path: Option<&Path>, languages: &Languages) -> Language {
    languages.by_name(name).unwrap_or_else(|| {
        path.map_or_else(
            || languages.plain(),
            |path| languages.detect_path(&path.to_string_lossy()),
        )
    })
}

/// 読んだタブ 1 つ（`text` は本文の項目を直す）。ID が読めなければ落とす
fn from_entry<T>(
    entry: TabEntry<'_, T>,
    languages: &Languages,
    text: impl FnOnce(T) -> SessionText,
) -> Option<SessionTab> {
    let id = parse_id(&entry.id)?;
    let language = language_of(&entry.language, entry.path.as_deref(), languages);
    let location = match entry.path {
        Some(path) => Location::File(path.into_owned()),
        None => Location::Untitled,
    };
    // 保存済みのファイルを開き直すなら、テキストは要らない
    let snapshot = Snapshot {
        location,
        encoding: by_name(&TextEncoding::ALL, &entry.encoding).unwrap_or(TextEncoding::Utf8),
        line_endings: line_endings(&entry.line_ending, &entry.cell_line_ending),
        cell_delimiter: by_name(&Delimiter::ALL, &entry.cell_delimiter),
        mixed_line_endings: entry.mixed_line_endings,
        language,
        changes: if entry.unsaved {
            Changes::Unsaved
        } else {
            Changes::Saved
        },
        access: if entry.read_only {
            Access::ReadOnly
        } else {
            Access::Editable
        },
        options: ViewOptions {
            soft_wrap: to_override(entry.soft_wrap),
            line_numbers: to_override(entry.line_numbers),
            invisibles: to_override(entry.invisibles),
            table: to_override(entry.table),
            preview: to_override(entry.preview),
            tab_width: entry.tab_width.and_then(TabWidth::new),
            highlight: to_override(entry.highlight),
        },
        header_row: entry.header_row,
        disk: if entry.new_file {
            KnownDisk::Absent
        } else {
            KnownDisk::from(entry.disk.as_ref().and_then(from_stamp_entry))
        },
        frozen_columns: entry.frozen_columns.unwrap_or(0),
    };
    Some(SessionTab {
        tab: Tab {
            id,
            pin: if entry.pinned {
                Pin::Pinned
            } else {
                Pin::Unpinned
            },
        },
        snapshot,
        text: entry.text.map(text),
        cursor: entry.cursor,
        top_line: entry.top_line,
    })
}

/// 書くタブ 1 つ（本文は書き終えたファイルの参照 `text`）
fn to_entry<'a>(
    session_tab: &'a SessionTab,
    text: Option<&'a TextRef>,
) -> TabEntry<'a, &'a TextRef> {
    let snapshot = &session_tab.snapshot;
    TabEntry {
        id: format_id(session_tab.tab.id),
        pinned: session_tab.tab.pin == Pin::Pinned,
        path: snapshot.location.path().map(Cow::Borrowed),
        text,
        cursor: session_tab.cursor,
        top_line: session_tab.top_line,
        language: Cow::Borrowed(snapshot.language.name()),
        encoding: format!("{:?}", snapshot.encoding),
        line_ending: format!("{:?}", snapshot.line_endings.line),
        cell_line_ending: format!("{:?}", snapshot.line_endings.in_cell),
        cell_delimiter: snapshot
            .cell_delimiter
            .map_or_else(|| "None".to_string(), |delimiter| format!("{delimiter:?}")),
        mixed_line_endings: snapshot.mixed_line_endings,
        unsaved: snapshot.changes == Changes::Unsaved,
        read_only: snapshot.access == Access::ReadOnly,
        soft_wrap: from_override(snapshot.options.soft_wrap),
        line_numbers: from_override(snapshot.options.line_numbers),
        invisibles: from_override(snapshot.options.invisibles),
        table: from_override(snapshot.options.table),
        preview: from_override(snapshot.options.preview),
        highlight: from_override(snapshot.options.highlight),
        header_row: snapshot.header_row,
        frozen_columns: (snapshot.frozen_columns > 0).then_some(snapshot.frozen_columns),
        tab_width: snapshot.options.tab_width.map(TabWidth::get),
        disk: snapshot.disk.stamp().and_then(to_stamp_entry),
        new_file: snapshot.disk == KnownDisk::Absent,
    }
}

#[cfg(test)]
mod tests;
