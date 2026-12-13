//! ログをファイルに書く。
//!
//! 手元で不具合や遅さを調べるためのもので、外へは送らない。`log` crate の受け口（[`log::Log`]）として入れるので、
//! zz の `log::info!` などに加えて、GPUI や依存 crate が出す警告も同じファイルに残る。
//!
//! - 場所: データフォルダの `logs/zz.log`（macOS は `~/Library/Application Support/zz/logs/`、
//!   Linux は `~/.local/share/zz/logs/`）
//! - ローテーション: 起動のたびに `zz.log` → `zz.1.log` → … と送り、[`KEEP`] 回分だけ残す
//!   （落ちたときは 1 つ前のファイルを見ればよい）。1 回の起動で [`MAX_BYTES`] を超えたときも送る
//! - 細かさ: 既定は `info`。設定の `[log] level` か、環境変数 `ZZ_LOG`（`ZZ_LOG=trace zz`。設定より優先）で変える。
//!   `trace` は打ったキーも残すので、調べ終わったら戻す
//! - 依存の crate の行は `warn` 以上だけを書く。wgpu（描画の下の層）の行は、既定では書かない。ドライバーによっては
//!   毎回 ERROR を出すが、利用者には何も起きていないため。描画を調べるときは、環境変数 `ZZ_LOG_WGPU` を付けて起動する
//! - 行の形: `起動からの秒 細かさ 出どころ: 本文`。本文は出来事の名前で始める: `<機能>.<出来事> key=value …`
//!   （`find_bar.opened focus=search`・`file.saved name=a.txt bytes=1204`）。機能は `FEATURES` の表の名前のどれか、
//!   出来事は `snake_case` の短い語（同じ出来事には、どこから書いても同じ名前）。値は空白で区切り（`=` の前後に空白を
//!   入れない）、空白を含みうる値は [`value`] を通して `"…"` にする。理由・結果も `reason=read_only` のように決まった語の
//!   値で書く。Event → Effect の行（`<機能>.handled`）だけは、名前のあとを Debug の形のまま書く。名前のテスト
//!   （`log_names_tests`）が、`src/` のログの行がどれもこの形で始まるかを確かめる
//! - 細かさの意味: `error` は起きてはならないこと（不具合）と panic の場所だけ（場面はこの行が 1 つでもあれば落ちる）。
//!   `warn` は外の事情での失敗（読めない・書けない・壊れた設定）と、利用者にエラーとして知らせたこと。`info` は利用者の
//!   大きな操作と節目（起動・開く・保存・遅い処理）。`debug` は機能の出来事・Event → Effect・利用者に出した知らせ。
//!   `trace` は入力（キー）と中身
//! - 利用者の文字（本文・検索語・置換語・Ex の引数・クリップボード・打ったキー）とフォルダの名前（利用者の名前を
//!   含む）は、`trace` の行にだけ書く。`debug` 以上の行に書いてよいのは、数・決まった名前・ファイルの名前まで。
//!   パスは [`file_value`]（[`name_of`]）を通してファイルの名前だけにし、文字やフォルダの名前を書く行は `trace` の
//!   行に分ける（`palette.closed with=ex` と、打った文字を添えた `trace` の同じ名前の行）。Event と Effect の欄の文字は
//!   `zz_core::user_text` の型が、`trace` のときだけ中身を見せる。場面の `never_log` が、目印の文字が `trace` で
//!   ないログに 1 度も出ないことを見張る
//! - `error=` の値に書いてよいのは OS のエラー（`io::Error`）と、zz のエラー型のうちパスや利用者の文字を含まない
//!   ものだけ（利用者に見せるエラーの文は、知らせの行がひな形だけを書く）。JSON・TOML・正規表現の誤りの文（serde・
//!   toml・regex の `Display`）は、誤った所の値やキーの名前を引くので、`debug` 以上の行には書かない。種類と、あれば
//!   ファイルの行・列だけを `reason=` に書き（JSON は [`json_error`]）、全文は同じ名前の `trace` の行に書く。
//!   設定ファイル・テーマ・言語の定義の中身（キーの名前・値・フォントの名前）も、利用者の文字と同じに扱う
//! - 機微なタブ（言語の定義に `sensitive = true`）が 1 つでも開いている間は、設定が `trace` でも `debug` までしか
//!   書かず、利用者の文字を見せず、ファイルの名前も伏せる（[`set_sensitive_open`]）。パスが機微な定義に当たる
//!   ファイルの名前は、タブが開いていなくても伏せる（[`file_value`]。開く前・開けなかったとき・閉じたあとの行）

use std::borrow::Cow;
use std::fs::File;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError, RwLock};
use std::time::Instant;

use log::{Level, LevelFilter, Log, Metadata, Record};
use zz_core::config::LogLevel;
use zz_core::syntax::Languages;

/// 残しておく、前の起動のログの数
const KEEP: u32 = 5;

/// 1 つのファイルの大きさの上限（超えたら次のファイルへ送る）
const MAX_BYTES: u64 = 8 * 1024 * 1024;

/// 今のログの名前
const CURRENT: &str = "zz.log";

/// 環境変数で細かさを決める（設定より優先）
const LEVEL_ENV: &str = "ZZ_LOG";

/// zz 自身が出すログの出どころ（crate 名）の先頭。ほかの crate のものは警告以上だけ残す
const OWN_TARGET: &str = "zz";

/// 付けて起動すると、wgpu の行も書く（値は問わない）
const WGPU_ENV: &str = "ZZ_LOG_WGPU";

/// wgpu（描画の下の層）の行を書くか
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum GraphicsLog {
    /// 書かない（既定）。ドライバーによっては毎回 ERROR を出すが、利用者には何も起きていないため
    Hidden,
    /// ほかの依存の crate と同じに、`warn` 以上を書く（[`WGPU_ENV`] を付けて起動したとき）
    Shown,
}

impl GraphicsLog {
    fn from_env() -> Self {
        if std::env::var_os(WGPU_ENV).is_some() {
            Self::Shown
        } else {
            Self::Hidden
        }
    }
}

struct FileLogger {
    started: Instant,
    graphics: GraphicsLog,
    sink: Mutex<Sink>,
}

/// 書き込み先と、これまでに書いた量
struct Sink {
    dir: PathBuf,
    file: File,
    written: u64,
}

/// ログを書いているフォルダ（始めていなければ `None`）
static DIR: OnceLock<PathBuf> = OnceLock::new();

/// 環境変数で細かさが決まっているか（決まっていれば、設定では変えない）
static FROM_ENV: OnceLock<bool> = OnceLock::new();

/// 細かさの切り替えの状態（[`Levels`]）。プロセスに 1 つ
static LEVELS: Levels = Levels::new();

/// 細かさの切り替えの状態: 設定（か環境変数）の細かさと、機微なタブが開いているか。
///
/// どちらを変えても、当てる形（[`Applied`]）を返すだけで、当てるのは呼んだ側（[`apply`]）。錠を持ったまま
/// 当てない・錠を持ったまま同じ錠を取る関数を呼ばない（同じスレッドで 2 回取ると止まる）
struct Levels {
    /// 設定（か環境変数）の細かさ。機微なタブが全部閉じたら、これに戻す（[`set_sensitive_open`]）
    configured: Mutex<LogLevel>,
    /// 機微なタブが開いているか（[`set_sensitive_open`]）
    sensitive_open: AtomicBool,
}

/// 当てる形: 書く細かさ・利用者の文字を見せるか・ファイルの名前を伏せるか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Applied {
    filter: LevelFilter,
    reveal: bool,
    conceal_names: bool,
}

impl Levels {
    const fn new() -> Self {
        Self {
            configured: Mutex::new(LogLevel::Info),
            sensitive_open: AtomicBool::new(false),
        }
    }

    /// 設定の細かさを覚え、機微なタブが開いているかと合わせて、当てる形を返す（[`effective`]）
    fn configure(&self, level: LogLevel) -> Applied {
        *self
            .configured
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = level;
        let open = self.sensitive_open.load(Ordering::Relaxed);
        let (filter, reveal) = effective(level, open);
        Applied {
            filter,
            reveal,
            conceal_names: open,
        }
    }

    /// 機微なタブが開いた・全部閉じたことを覚え、設定の細かさと合わせて、当てる形を返す
    fn switch_sensitive(&self, open: bool) -> Applied {
        self.sensitive_open.store(open, Ordering::Relaxed);
        // 細かさを写した文で錠を放してから、同じ錠を取る `configure` を呼ぶ（1 つの文にすると、写すために取った錠が
        // 文の終わりまで残り、`configure` が同じ錠を取り直して止まる）
        let level = *self
            .configured
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        self.configure(level)
    }
}

#[cfg(test)]
thread_local! {
    /// テストでの [`Levels::sensitive_open`]。テストは並べて動くので、スレッドごとに持つ（画面を出さないテストの仕事は、
    /// テストと同じスレッドで動く）。細かさと利用者の文字の切り替えはプロセスに 1 つなので、テストでは動かさない
    static SENSITIVE_OPEN_HERE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// 機微なタブが開いている間に、ファイルの値の代わりに書く形（[`file_value`]）
pub const SENSITIVE_NAME: &str = "<sensitive>";

/// パスを機微な言語の定義に当てるための、今の言語の一覧（[`use_languages`]。渡されるまでは `None`）
static LANGUAGES: RwLock<Option<Arc<Languages>>> = RwLock::new(None);

/// ログを書き始める（起動のはじめに 1 度だけ呼ぶ）。
///
/// 書けない環境（フォルダを作れないなど）では何もしない。エディタとしては動くので、起動は止めない
pub fn init() {
    let Some(dir) = crate::paths::log_dir() else {
        return;
    };
    let Ok(file) = rotate_and_open(&dir) else {
        return;
    };
    let logger = FileLogger {
        started: Instant::now(),
        graphics: GraphicsLog::from_env(),
        sink: Mutex::new(Sink {
            dir: dir.clone(),
            file,
            written: 0,
        }),
    };
    if log::set_boxed_logger(Box::new(logger)).is_err() {
        return;
    }
    let _ = DIR.set(dir);
    let from_env = level_from_env();
    let _ = FROM_ENV.set(from_env.is_some());
    apply_level(from_env.unwrap_or_default());
    log_panics();
    log::info!(
        "app.started version={} os={} unix_time={}",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_secs())
    );
}

/// 設定の細かさにする（環境変数で決まっていれば変えない）
pub fn set_level(level: LogLevel) {
    if FROM_ENV.get().copied() == Some(false) {
        apply_level(level);
    }
}

/// 機微なタブが開いた（`true`）・全部閉じた（`false`）。開いている間は、細かさを `debug` までにし、利用者の文字を
/// 見せず、ファイルの名前も伏せる（[`effective`]・[`file_value`]）。閉じたら設定の細かさに戻す。
///
/// ログを始めていなければ（テスト）、細かさと利用者の文字の切り替えには触らない（プロセスに 1 つで、並べて動く
/// ほかのテストが捕まえる行と伏せ方を変えてしまう）。ファイルの値の伏せ方だけは、テストのスレッドごとに切り替える
pub fn set_sensitive_open(open: bool) {
    #[cfg(test)]
    SENSITIVE_OPEN_HERE.set(open);
    if FROM_ENV.get().is_none() {
        return;
    }
    apply(LEVELS.switch_sensitive(open));
}

/// 機微なタブが開いているか（[`set_sensitive_open`]）。OS の通知に知らせの文を出すかにも使う
/// （`document_view::notices`）
#[cfg(not(test))]
pub(crate) fn sensitive_open() -> bool {
    LEVELS.sensitive_open.load(Ordering::Relaxed)
}

/// 機微なタブが開いているか（テストは、このスレッドで [`set_sensitive_open`] に渡したもの）
#[cfg(test)]
pub(crate) fn sensitive_open() -> bool {
    SENSITIVE_OPEN_HERE.get()
}

/// 細かさを当てる（設定の細かさとして覚え、機微なタブが開いていれば [`effective`] で下げる）。利用者の文字
/// （`zz_core::user_text`）の中身は `trace` のときだけ見せ、ほかは伏せる（Event と Effect の Debug の形に、本文や
/// 検索語が出なくなる）。機微なタブが開いている間は、パスのファイルの名前も伏せる
fn apply_level(level: LogLevel) {
    apply(LEVELS.configure(level));
}

/// 当てる形をプロセスの切り替えに写す（錠は取らない）
fn apply(applied: Applied) {
    log::set_max_level(applied.filter);
    zz_core::user_text::reveal(applied.reveal);
    zz_core::user_text::conceal_names(applied.conceal_names);
}

/// 書く細かさと、利用者の文字を見せるか。機微なタブが開いている間（`sensitive_open`）は、`debug` までにして
/// 見せない（`trace` の行は打ったキー・知らせの全文・検索語を書くため）
const fn effective(level: LogLevel, sensitive_open: bool) -> (LevelFilter, bool) {
    if !sensitive_open {
        return (filter(level), matches!(level, LogLevel::Trace));
    }
    let capped = match level {
        LogLevel::Trace => LogLevel::Debug,
        other => other,
    };
    (filter(capped), false)
}

/// 今のログファイル（書いていなければ `None`）
pub fn current_file() -> Option<PathBuf> {
    DIR.get().map(|dir| dir.join(CURRENT))
}

/// `info` 以上のログに書くパスの形: ファイルの名前だけ（フォルダの名前は書かない）。名前のないパス（`/` など）は空
pub fn name_of(path: &Path) -> Cow<'_, str> {
    path.file_name().unwrap_or_default().to_string_lossy()
}

/// ログの `key=value` の値の形。空白・引用符・`=`・`\` を含む値と空の値は、文字列の Debug の形（`"…"`）にし、
/// ほかはそのまま書く（`name=a.txt`・`error="No such file or directory"`）。引用符と改行は `\"` `\n` になるので、値は
/// 1 行で終わり、行を空白で区切って読める。エラーの文・ファイルやフォントの名前・型の Debug の形のように、
/// 空白を含みうる値はこれを通す
pub fn value(text: impl std::fmt::Display) -> String {
    let text = text.to_string();
    let plain = !text.is_empty()
        && !text
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || matches!(c, '"' | '=' | '\\'));
    if plain { text } else { format!("{text:?}") }
}

/// `info` 以上のログに書くファイルの値: ファイルの名前だけ（[`name_of`]）を [`value`] の形にしたもの。
///
/// 機微なタブが開いている間（[`set_sensitive_open`]）と、パスが機微な言語の定義に当たるファイルは、名前も伏せて
/// [`SENSITIVE_NAME`] にする（開く前・開けなかったとき・閉じたあとの行は、タブがないのでパスで決める）
pub fn file_value(path: &Path) -> String {
    if sensitive_open() {
        // 言語の一覧は引かない
        return SENSITIVE_NAME.to_string();
    }
    let languages = LANGUAGES
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    file_value_in(languages.as_deref(), false, path)
}

/// [`file_value`] の決まり（言語の一覧と、機微なタブが開いているかを引数で受ける）。一覧がまだなければ
/// （組み込みの言語だけ。機微な言語はない）、パスでは伏せない
fn file_value_in(languages: Option<&Languages>, sensitive_open: bool, path: &Path) -> String {
    if sensitive_open || matches_sensitive(languages, path) {
        SENSITIVE_NAME.to_string()
    } else {
        value(name_of(path))
    }
}

/// パスが機微な言語の定義に当たるか。相対パスは絶対パスにしてから当てる（2 成分以上の `paths` に、相対パスで
/// 開いても当たるように）。絶対パスにできなければ、機微な定義があれば当たるとみなす（[`crate::paths::matches_sensitive`]）
fn matches_sensitive(languages: Option<&Languages>, path: &Path) -> bool {
    languages.is_some_and(|languages| crate::paths::matches_sensitive(languages, path))
}

/// パスが機微な言語の定義に当たるなら、先回りで切り替える（[`set_sensitive_open`] に `true`）。当たれば `true`。
///
/// タブがまだない所で使う: ファイルを読む・文字コードを判別する間、開けなかったと知らせる前。切り替えを正しい
/// 値（機微なタブのあるなし）に戻すのは、そのあとのタブの見直し（`Workspace::review_sensitive`）。言語の一覧の錠は、
/// 切り替える前に放す
pub fn switch_ahead(path: &Path) -> bool {
    let languages = LANGUAGES
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    let sensitive = matches_sensitive(languages.as_deref(), path);
    if sensitive {
        set_sensitive_open(true);
    }
    sensitive
}

/// 今の言語の一覧を受け取る（`languages` が一覧を入れ替えるたびに呼ぶ）。ログは言語の一覧より下の層なので、
/// 一覧を自分で引かず、渡されたものでパスを機微な定義に当てる（[`file_value`]）
pub fn use_languages(languages: Arc<Languages>) {
    *LANGUAGES.write().unwrap_or_else(PoisonError::into_inner) = Some(languages);
}

/// `debug` 以上のログに書く JSON の誤り: 種類（`syntax`・`data`（形が合わない）・`eof`（途中で終わった）・`io`）と
/// 1 始まりの行・列だけ（`reason=` の値として `reason=data line=3 column=17` と書く）。`serde_json` の誤りの文は、
/// 誤った所の値（`invalid type: string "…"`）を引くので書かない
pub fn json_error(error: &serde_json::Error) -> String {
    let kind = match error.classify() {
        serde_json::error::Category::Io => "io",
        serde_json::error::Category::Syntax => "syntax",
        serde_json::error::Category::Data => "data",
        serde_json::error::Category::Eof => "eof",
    };
    format!("{kind} line={} column={}", error.line(), error.column())
}

/// [`shape`] の上限（バイト）。超えた分は作らずに [`CUT`] を付ける
pub(crate) const SHAPE_LIMIT: usize = 1024;

/// [`shape`] が上限で切ったときに付ける印
pub(crate) const CUT: &str = "…(cut)";

/// 型の Debug の形（`{:?}`）を、上限つきで 1 行の文字列にする。Event → Effect の行（`<機能>.handled`）に書く形。
///
/// 上限（[`SHAPE_LIMIT`]）を超えた所で書式を止めるので、行ごとの `Vec` や 2 万個の範囲の残りの Debug は作らない。
/// 切るのは文字の境目で、切ったら [`CUT`] を付ける。改行は `\n`・`\r` と書いて 1 行にする
pub fn shape(value: &impl std::fmt::Debug) -> String {
    shape_within(value, SHAPE_LIMIT)
}

/// その細かさの行を書くときだけ [`shape`] を作る（書かないなら `None` で、Debug を作らない）。Event は `handle` に
/// 渡すと無くなるので、渡す前に形を取っておく
pub fn shape_at(level: Level, value: &impl std::fmt::Debug) -> Option<String> {
    log::log_enabled!(level).then(|| shape(value))
}

/// `value` の Debug の形を、`limit` バイトまでで作る（[`shape`]）
fn shape_within(value: &impl std::fmt::Debug, limit: usize) -> String {
    let mut shaped = Bounded {
        text: String::new(),
        limit,
        cut: false,
    };
    // 上限で止めたときと、型の Debug が自分で失敗したときは `Err`。止めたときだけ印を付ける
    let _ = std::fmt::write(&mut shaped, format_args!("{value:?}"));
    if shaped.cut {
        shaped.text.push_str(CUT);
    }
    shaped.text
}

/// [`shape`] の書き先: `limit` バイトを超える分が来たら、収まる所までを文字の境目で書いて `Err` を返す
/// （書式はそこで止まり、残りの欄の Debug を作らない）
struct Bounded {
    text: String,
    limit: usize,
    cut: bool,
}

impl Bounded {
    fn push(&mut self, piece: &str) -> std::fmt::Result {
        let room = self.limit - self.text.len();
        if piece.len() <= room {
            self.text.push_str(piece);
            return Ok(());
        }
        let mut end = room;
        while !piece.is_char_boundary(end) {
            end -= 1;
        }
        self.text.push_str(&piece[..end]);
        self.cut = true;
        Err(std::fmt::Error)
    }
}

impl std::fmt::Write for Bounded {
    fn write_str(&mut self, mut rest: &str) -> std::fmt::Result {
        // 型の Debug が改行をそのまま書いても、ログの行は 1 行で終える
        while let Some(at) = rest.find(['\n', '\r']) {
            self.push(&rest[..at])?;
            self.push(if rest.as_bytes()[at] == b'\n' {
                "\\n"
            } else {
                "\\r"
            })?;
            rest = &rest[at + 1..];
        }
        self.push(rest)
    }
}

/// ログの行の頭の機能の名前（`<機能>.<出来事>` の `<機能>`。用語の表の英語の名前を `snake_case` にしたもの）。
/// 名前のテスト（`log_names_tests`）が、`src/` のログの行がどれもこの名前のどれかで始まることと、この名前が
/// どれもどこかの行で使われていることを確かめる。機能を足したら 1 行足す
#[cfg(test)]
pub const FEATURES: &[&str] = &[
    // 起動・終了・panic・ウインドウ・起動のときに渡されたファイル
    "app",
    // 変更箇所の印（比べる相手を読む・計算する・出さないわけ）
    "change_marks",
    // 機微なタブから写したクリップボードの期限（付けた・消した・触らないわけ。中身・長さは出さない）
    "clipboard",
    // 設定ファイル（読む・読み直す）
    "config",
    // Vim の `Q` で置いたカーソル（置いた・消した・戻した・繰り返した・断った。数と決まった語だけ）
    "cursors",
    // 差分のタブ・比べる
    "diff",
    // 文書（タブの中身）の重さ・状態
    "document",
    // Shift 2 回
    "double_shift",
    // Vim の Ex コマンドと、表表示の Ex コマンド
    "ex",
    // 外の変更（ほかのアプリがファイルを書き換えた）
    "external_change",
    // 開く・保存
    "file",
    // 検索バー
    "find_bar",
    // フォーカスの移り
    "focus",
    // フォントの決め方（fontconfig・字を借りる順）
    "font",
    // 案内バー（出す種類・索引を作った時間。列の名前・キー・値は出さない）
    "guide",
    // 端末の `zz` から渡された頼み（受け口・`--wait` の待ち）
    "handoff",
    // 編集の履歴（元に戻す・やり直す）
    "history",
    // 入力（キー）。trace だけ
    "input",
    // ジャンプリスト
    "jump_list",
    // キーガイド
    "key_guide",
    // キーの割り当て
    "keys",
    // ラベルジャンプ
    "label_jump",
    // 外部コマンドのための PATH の読み取り
    "login_path",
    // 利用者に出した知らせ
    "notice",
    // パレット
    "palette",
    // 計装（遅い処理・画面のスレッドの止まり・集計の表）
    "perf",
    // Markdown のプレビュー
    "preview",
    // 確かめの問い（出さなかったわけ。題・説明・ボタンの名前は出さない）
    "prompt",
    // 最近使ったもの（ファイル・コマンド）
    "recent",
    // 入力の記録（始める・止める・書き出す）
    "recording",
    // 固定長のレコード（長さの確かめ・項目の入力欄。項目の名前・値は出さない）
    "records",
    // ルーラー（スクロールバーの溝）のマークを押した（行の番号だけ）
    "ruler",
    // 選択
    "selection",
    // セッション（読む・書く・片付け）
    "session",
    // 初期設定（始めた・聞いた・選んだ・書いた）
    "setup",
    // 状態ファイル（アプリの中で選んだ言語・キー・テーマと、初期設定を済ませた印。読む・書く）
    "state",
    // 言語の定義
    "syntax",
    // 表表示
    "table",
    // タブ
    "tabs",
    // テーマ
    "theme",
    // 使用回数（貯める・書き戻す・表）
    "usage",
    // Vim
    "vim",
    // 端末の `zz` コマンドを入れる（取り消した・入れられなかったわけ。パスと `osascript` の文は trace だけ）
    "zz_command",
];

/// 環境変数の細かさ。`ZZ_LOG=1` のような名前でない値は、いちばん細かい `trace` として扱う
fn level_from_env() -> Option<LogLevel> {
    let value = std::env::var(LEVEL_ENV).ok()?;
    Some(LogLevel::parse(value.trim()).unwrap_or(LogLevel::Trace))
}

const fn filter(level: LogLevel) -> LevelFilter {
    match level {
        LogLevel::Off => LevelFilter::Off,
        LogLevel::Error => LevelFilter::Error,
        LogLevel::Warn => LevelFilter::Warn,
        LogLevel::Info => LevelFilter::Info,
        LogLevel::Debug => LevelFilter::Debug,
        LogLevel::Trace => LevelFilter::Trace,
    }
}

/// 前の起動までのログを 1 つずつ後ろへ送り、新しいファイルを開く
#[expect(
    clippy::disallowed_methods,
    reason = "ログのファイルを開いて回す。ログの書き手のスレッドを作るまでの一時的な許し"
)]
fn rotate_and_open(dir: &Path) -> std::io::Result<File> {
    std::fs::create_dir_all(dir)?;
    // いちばん古いものは、次の名前に上書きされて消える。ないファイルは飛ばす
    for index in (0..KEEP).rev() {
        let _ = std::fs::rename(dir.join(file_name(index)), dir.join(file_name(index + 1)));
    }
    File::create(dir.join(CURRENT))
}

/// `index` 回前のログの名前（0 は今のもの）
fn file_name(index: u32) -> String {
    if index == 0 {
        CURRENT.to_string()
    } else {
        format!("zz.{index}.log")
    }
}

/// 落ちたときの場所をログに残す（[`log_panic`]。そのあとは今までどおり標準エラーにも出る）。
///
/// 機微なタブが開いている間は、元のフック（文をそのまま標準エラーに出す）を呼ばず、標準エラーにも場所だけを書く
/// （文字の境目でない所で切ったときなどの Rust の文は、その文字列を引く）
fn log_panics() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let open = sensitive_open();
        log_panic(info.location(), info.payload_as_str(), open);
        log::logger().flush();
        match panic_stderr(info.location(), open) {
            PanicStderr::PlaceOnly(line) => eprintln!("{line}"),
            PanicStderr::AsRust => previous(info),
        }
    }));
}

/// 落ちたときに標準エラーに書くもの
#[derive(Debug, PartialEq, Eq)]
enum PanicStderr {
    /// 機微なタブが開いているので、文を出さずに場所だけを書く（この 1 行）
    PlaceOnly(String),
    /// 元のフックに任せる（Rust の文をそのまま書く）
    AsRust,
}

/// 落ちたときに標準エラーに何を書くか。機微なタブが開いている間（`sensitive_open`）は、文を出さずに場所
/// （[`panic_place`]）だけにする
fn panic_stderr(location: Option<&std::panic::Location<'_>>, sensitive_open: bool) -> PanicStderr {
    if sensitive_open {
        PanicStderr::PlaceOnly(format!("zz panicked at {}", panic_place(location)))
    } else {
        PanicStderr::AsRust
    }
}

/// 落ちたことを書く。文には利用者の文字が入りうるので、`error` には場所（[`panic_place`]）だけを書き、文は
/// 利用者の文字と同じく `trace` のときだけ書く。機微なタブが開いている間（`sensitive_open`）は、文を書かない
/// （細かさも `debug` までに下げてあるが、下げる前に落ちても書かない）
fn log_panic(
    location: Option<&std::panic::Location<'_>>,
    message: Option<&str>,
    sensitive_open: bool,
) {
    log::error!("app.panicked at={}", panic_place(location));
    if !sensitive_open {
        log::trace!(
            "app.panic_message text={}",
            value(message.unwrap_or("(not text)"))
        );
    }
}

/// `error` のログに書く、落ちた場所: ソースのファイルの名前と行と列（依存の crate のソースは手元のフォルダにあるので、
/// フォルダの名前は書かない。[`name_of`]）
fn panic_place(location: Option<&std::panic::Location<'_>>) -> String {
    location.map_or_else(
        || "unknown".to_string(),
        |location| {
            format!(
                "{}:{}:{}",
                name_of(Path::new(location.file())),
                location.line(),
                location.column()
            )
        },
    )
}

/// ログの 1 行。機微なタブが開いている間（`sensitive_open`）は、出どころが zz でない行（依存の crate の警告・誤り）の
/// 文を書かず、重さと出どころだけにする（依存の文は、描こうとした本文やドロップしたパスをそのまま引くことがあり、
/// 利用者の文字の伏せ（`zz_core::user_text`）も [`file_value`] の伏せも通らない）。開いていない間は、診断に要るのでそのまま書く
fn line_of(elapsed: f64, record: &Record<'_>, sensitive_open: bool) -> String {
    let target = record.target();
    if sensitive_open && !target.starts_with(OWN_TARGET) {
        return format!("{elapsed:>10.3} {:<5} {target}: <hidden>\n", record.level());
    }
    format!(
        "{elapsed:>10.3} {:<5} {target}: {}\n",
        record.level(),
        record.args()
    )
}

/// 出どころが wgpu（描画の下の層）の行か。`wgpu`・`wgpu_core`・`wgpu_hal` など `wgpu` の crate と、シェーダーを
/// 読む `naga`。GPUI の描画の層（`gpui_wgpu`）は含めない
fn is_wgpu(target: &str) -> bool {
    let krate = target.split("::").next().unwrap_or(target);
    krate == "wgpu" || krate.starts_with("wgpu_") || krate == "naga"
}

impl Log for FileLogger {
    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        let target = metadata.target();
        metadata.level() <= log::max_level()
            && (target.starts_with(OWN_TARGET) || metadata.level() <= Level::Warn)
            && (self.graphics == GraphicsLog::Shown || !is_wgpu(target))
    }

    fn log(&self, record: &Record<'_>) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let line = line_of(
            self.started.elapsed().as_secs_f64(),
            record,
            sensitive_open(),
        );
        // ほかのスレッドがログを書いている途中で落ちても、書けるなら書く
        let mut sink = match self.sink.lock() {
            Ok(sink) => sink,
            Err(poisoned) => poisoned.into_inner(),
        };
        sink.write(&line);
    }

    fn flush(&self) {
        if let Ok(mut sink) = self.sink.lock() {
            let _ = sink.file.flush();
        }
    }
}

impl Sink {
    /// 1 行書く。大きくなりすぎていたら、先に次のファイルへ送る。書けなくても何もしない（ログのために止めない）
    fn write(&mut self, line: &str) {
        let bytes = line.len() as u64;
        if self.written + bytes > MAX_BYTES
            && let Ok(file) = rotate_and_open(&self.dir)
        {
            self.file = file;
            self.written = 0;
        }
        if self.file.write_all(line.as_bytes()).is_ok() {
            self.written += bytes;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::LogLine;

    /// テストごとの空のフォルダ
    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("zz-logger-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    /// 落ちたときは、場所を error に、文を trace にだけ書く（文には利用者の文字が入りうるので、debug の細かさでは出さない）
    #[test]
    fn a_panic_writes_its_place_at_error_and_its_message_only_at_trace() {
        let here = std::panic::Location::caller();
        let lines =
            crate::test_support::capture_log(|| log_panic(Some(here), Some("my notes"), false));
        assert_eq!(
            lines,
            [
                LogLine {
                    level: Level::Error,
                    text: format!(
                        "app.panicked at=logger.rs:{}:{}",
                        here.line(),
                        here.column()
                    ),
                },
                LogLine {
                    level: Level::Trace,
                    text: "app.panic_message text=\"my notes\"".to_string(),
                },
            ]
        );
    }

    #[test]
    fn a_panic_place_is_the_file_name_line_and_column_only() {
        let here = std::panic::Location::caller();
        assert_eq!(
            panic_place(Some(here)),
            format!("logger.rs:{}:{}", here.line(), here.column())
        );
        assert_eq!(panic_place(None), "unknown");
    }

    #[test]
    fn rotation_shifts_previous_logs_and_keeps_a_limited_number() {
        let dir = temp_dir("rotate");
        // 起動を KEEP + 3 回くり返す。毎回、そのときの番号を書く
        for run in 0..KEEP + 3 {
            let mut file = rotate_and_open(&dir).unwrap();
            write!(file, "{run}").unwrap();
        }
        let last = KEEP + 2;
        let read = |index| std::fs::read_to_string(dir.join(file_name(index))).ok();
        assert_eq!(read(0), Some(last.to_string()));
        assert_eq!(read(1), Some((last - 1).to_string()));
        assert_eq!(read(KEEP), Some((last - KEEP).to_string()));
        // それより古いものは残らない
        assert_eq!(read(KEEP + 1), None);
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), KEEP as usize + 1);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// 機微なタブが開いている間は、依存の crate の行（`tracing` が `log` へ流す警告など）の文を書かず、重さと出どころ
    /// だけにする。zz の行と、開いていない間の依存の行は、今までどおり文も書く。本物の [`FileLogger`] に書かせて読む
    #[test]
    fn a_dependency_line_is_hidden_while_a_sensitive_tab_is_open() {
        // 細かさの上限をテストの決まり（`trace` のまま）にしておく（受け口の `enabled` が上限を見る）
        crate::test_support::capture_log(|| ());
        let dir = temp_dir("dependency");
        let logger = FileLogger {
            started: Instant::now(),
            graphics: GraphicsLog::Shown,
            sink: Mutex::new(Sink {
                file: rotate_and_open(&dir).unwrap(),
                dir: dir.clone(),
                written: 0,
            }),
        };
        let write = |target: &str, text: &str| {
            logger.log(
                &Record::builder()
                    .level(Level::Warn)
                    .target(target)
                    .args(format_args!("{text}"))
                    .build(),
            );
        };
        let dependency = "gpui_base::text::format::markdown";
        set_sensitive_open(true);
        write(dependency, "unsupported inline html tag: ZZSECRET");
        write("zz::document_view", "app.kept reason=fixed");
        write("zz_core::app", "core.kept reason=fixed");
        set_sensitive_open(false);
        write(dependency, "unsupported inline html tag: shown");
        let written = std::fs::read_to_string(dir.join(CURRENT)).unwrap();
        let lines: Vec<&str> = written
            .lines()
            .map(|line| {
                let line = line.trim_start();
                line.split_once(' ').map_or(line, |(_, rest)| rest)
            })
            .collect();
        assert_eq!(
            lines,
            [
                "WARN  gpui_base::text::format::markdown: <hidden>",
                "WARN  zz::document_view: app.kept reason=fixed",
                "WARN  zz_core::app: core.kept reason=fixed",
                "WARN  gpui_base::text::format::markdown: unsupported inline html tag: shown",
            ]
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// 本物の [`FileLogger`] に、出どころごとに 1 行ずつ書かせて、ファイルに残った行（時刻を除く）を返す
    fn written_by(graphics: GraphicsLog, name: &str, lines: &[(Level, &str)]) -> Vec<String> {
        // 細かさの上限をテストの決まり（`trace` のまま）にしておく（受け口の `enabled` が上限を見る）
        crate::test_support::capture_log(|| ());
        let dir = temp_dir(name);
        let logger = FileLogger {
            started: Instant::now(),
            graphics,
            sink: Mutex::new(Sink {
                file: rotate_and_open(&dir).unwrap(),
                dir: dir.clone(),
                written: 0,
            }),
        };
        for (level, target) in lines {
            logger.log(
                &Record::builder()
                    .level(*level)
                    .target(target)
                    .args(format_args!("text"))
                    .build(),
            );
        }
        let written = std::fs::read_to_string(dir.join(CURRENT)).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        written
            .lines()
            .map(|line| {
                let line = line.trim_start();
                line.split_once(' ')
                    .map_or(line, |(_, rest)| rest)
                    .to_string()
            })
            .collect()
    }

    /// 描画のドライバーによっては wgpu が毎回 ERROR を出すが、利用者には何も起きていない。既定では wgpu の行を書かない。
    /// 同じ描画まわりでも、GPUI の行（`gpui_wgpu`）と zz の行は書く
    #[test]
    fn wgpu_lines_are_not_written_by_default() {
        let lines = written_by(
            GraphicsLog::Hidden,
            "wgpu-hidden",
            &[
                (Level::Error, "wgpu_core::indirect_validation"),
                (Level::Warn, "wgpu_hal::vulkan::instance"),
                (Level::Warn, "wgpu"),
                (Level::Warn, "naga::front"),
                (Level::Warn, "gpui_wgpu::wgpu_context"),
                (Level::Warn, "zz::workspace"),
            ],
        );
        assert_eq!(
            lines,
            [
                "WARN  gpui_wgpu::wgpu_context: text",
                "WARN  zz::workspace: text",
            ]
        );
    }

    /// `ZZ_LOG_WGPU` を付けて起動したときは、wgpu の行も、ほかの依存の crate と同じに `warn` 以上を書く
    #[test]
    fn wgpu_lines_are_written_when_asked() {
        let lines = written_by(
            GraphicsLog::Shown,
            "wgpu-shown",
            &[
                (Level::Error, "wgpu_core::indirect_validation"),
                (Level::Warn, "naga::front"),
                (Level::Info, "wgpu_hal::vulkan::instance"),
            ],
        );
        assert_eq!(
            lines,
            [
                "ERROR wgpu_core::indirect_validation: text",
                "WARN  naga::front: text",
            ]
        );
    }

    #[test]
    fn sink_moves_to_a_new_file_when_the_current_one_is_full() {
        let dir = temp_dir("full");
        let mut sink = Sink {
            file: rotate_and_open(&dir).unwrap(),
            dir: dir.clone(),
            written: MAX_BYTES - 3,
        };
        sink.write("first\n");
        sink.write("second\n");
        assert_eq!(
            std::fs::read_to_string(dir.join(file_name(0))).unwrap(),
            "first\nsecond\n"
        );
        // それまでのファイルは 1 つ後ろへ送られている
        assert!(dir.join(file_name(1)).exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn paths_in_the_log_keep_only_the_file_name() {
        assert_eq!(name_of(Path::new("/home/someone/notes/a.txt")), "a.txt");
        assert_eq!(name_of(Path::new("notes/a.txt")), "a.txt");
        assert_eq!(name_of(Path::new("a.txt")), "a.txt");
        assert_eq!(name_of(Path::new("/")), "");
    }

    #[test]
    fn values_with_spaces_or_quotes_are_quoted_on_one_line() {
        assert_eq!(value("a.txt"), "a.txt");
        assert_eq!(value(42), "42");
        assert_eq!(value("No such file"), "\"No such file\"");
        assert_eq!(value(""), "\"\"");
        assert_eq!(value("a=b"), "\"a=b\"");
        assert_eq!(value("say \"hi\""), "\"say \\\"hi\\\"\"");
        assert_eq!(value("two\nlines"), "\"two\\nlines\"");
        assert_eq!(
            file_value(Path::new("/home/someone/my notes.txt")),
            "\"my notes.txt\""
        );
    }

    /// 機微なタブが開いた・閉じたときに細かさを当て直しても止まらない（設定の細かさの錠を持ったまま、同じ錠を
    /// 取り直さない）。開いている間は `debug` までにして文字と名前を伏せ、閉じたら設定の細かさに戻す。
    /// 止まったら数秒で落とす（別のスレッドで動かすので、ほかのテストは止めない）
    #[test]
    fn switching_a_sensitive_tab_does_not_take_the_level_lock_twice() {
        let (sent, received) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let levels = Levels::new();
            let configured = levels.configure(LogLevel::Trace);
            let opened = levels.switch_sensitive(true);
            let reconfigured = levels.configure(LogLevel::Trace);
            let closed = levels.switch_sensitive(false);
            let _ = sent.send([configured, opened, reconfigured, closed]);
        });
        let applied = received
            .recv_timeout(std::time::Duration::from_secs(5))
            .expect("switching a sensitive tab blocked");
        let plain = Applied {
            filter: LevelFilter::Trace,
            reveal: true,
            conceal_names: false,
        };
        let switched = Applied {
            filter: LevelFilter::Debug,
            reveal: false,
            conceal_names: true,
        };
        assert_eq!(applied, [plain, switched, switched, plain]);
    }

    /// 機微なタブが開いている間は、設定が `trace` でも `debug` までしか書かず、利用者の文字を見せない。それより
    /// 粗い細かさはそのまま
    #[test]
    fn effective_level_is_capped_at_debug_while_a_sensitive_tab_is_open() {
        assert_eq!(
            effective(LogLevel::Trace, true),
            (LevelFilter::Debug, false)
        );
        assert_eq!(
            effective(LogLevel::Trace, false),
            (LevelFilter::Trace, true)
        );
        assert_eq!(
            effective(LogLevel::Debug, true),
            (LevelFilter::Debug, false)
        );
        assert_eq!(
            effective(LogLevel::Debug, false),
            (LevelFilter::Debug, false)
        );
        assert_eq!(effective(LogLevel::Info, true), (LevelFilter::Info, false));
        assert_eq!(effective(LogLevel::Off, true), (LevelFilter::Off, false));
    }

    /// パスが機微な定義に当たるファイルは、タブが開いていなくても名前を伏せる。機微なタブが開いている間は、
    /// どのファイルの名前も伏せる
    #[test]
    fn file_value_hides_a_name_that_matches_a_sensitive_definition() {
        let mut languages = Languages::builtin();
        languages.add(
            zz_core::syntax::LanguageDefinition::parse(
                "name = \"Sample Secret\"\nextensions = [\"zzsecret\"]\nsensitive = true\n",
            )
            .expect("the definition is valid"),
        );
        let secret = Path::new("/home/someone/ZZSECRETname.zzsecret");
        let plain = Path::new("/home/someone/my notes.txt");
        let languages = Some(&languages);
        assert_eq!(file_value_in(languages, false, secret), "<sensitive>");
        assert_eq!(file_value_in(languages, false, plain), "\"my notes.txt\"");
        assert_eq!(file_value_in(languages, true, plain), "<sensitive>");
        assert_eq!(file_value_in(languages, true, secret), "<sensitive>");
        // 定義がなければ（一覧をまだ受け取っていなくても）、ふつうのファイルの名前と同じ
        let builtin = Languages::builtin();
        for languages in [Some(&builtin), None] {
            assert_eq!(
                file_value_in(languages, false, secret),
                "ZZSECRETname.zzsecret"
            );
        }
        assert_eq!(file_value_in(None, true, plain), "<sensitive>");
    }

    /// 2 成分の `paths`（今のフォルダの名前 `/*.zzrel`）の機微な定義に、今のフォルダからの相対パス（`./`・`..` 入り
    /// も）で当たる。絶対パスにしないと、成分が足りずに当たらない
    #[test]
    fn file_value_hides_a_relative_name_that_matches_a_sensitive_definition() {
        let here = std::env::current_dir().expect("the tests run in a folder");
        let folder = here
            .file_name()
            .expect("the folder has a name")
            .to_string_lossy();
        let mut languages = Languages::builtin();
        languages.add(
            zz_core::syntax::LanguageDefinition::parse(&format!(
                "name = \"Sample Relative\"\npaths = [\"{folder}/*.zzrel\"]\nsensitive = true\n"
            ))
            .expect("the definition is valid"),
        );
        let languages = Some(&languages);
        for path in [
            "ZZSECRETa.zzrel".to_string(),
            "./ZZSECRETa.zzrel".to_string(),
            "sub/../ZZSECRETa.zzrel".to_string(),
            format!("../{folder}/ZZSECRETa.zzrel"),
            here.join("ZZSECRETa.zzrel").to_string_lossy().into_owned(),
        ] {
            assert_eq!(
                file_value_in(languages, false, Path::new(&path)),
                "<sensitive>",
                "{path}"
            );
        }
        let elsewhere = Path::new("/elsewhere/ZZSECRETa.zzrel");
        assert_eq!(
            file_value_in(languages, false, elsewhere),
            "ZZSECRETa.zzrel"
        );
    }

    /// 機微なタブが開いている間に落ちたら、標準エラーにも場所だけを書く（文は入らない）
    #[test]
    fn a_panic_while_a_sensitive_tab_is_open_shows_only_its_place_on_stderr() {
        let here = std::panic::Location::caller();
        assert_eq!(
            panic_stderr(Some(here), true),
            PanicStderr::PlaceOnly(format!(
                "zz panicked at logger.rs:{}:{}",
                here.line(),
                here.column()
            ))
        );
    }

    /// 機微なタブが開いていなければ、標準エラーは元のフック（Rust の文）に任せる
    #[test]
    fn a_panic_without_a_sensitive_tab_leaves_stderr_to_rust() {
        let here = std::panic::Location::caller();
        assert_eq!(panic_stderr(Some(here), false), PanicStderr::AsRust);
    }

    /// 機微なタブが開いている間に落ちたら、場所だけを書き、文は `trace` の行にも書かない
    #[test]
    fn a_panic_while_a_sensitive_tab_is_open_writes_only_its_place() {
        let here = std::panic::Location::caller();
        let lines = crate::test_support::capture_log(|| {
            log_panic(Some(here), Some("ZZSECRET notes"), true);
        });
        assert_eq!(
            lines,
            [LogLine {
                level: Level::Error,
                text: format!(
                    "app.panicked at=logger.rs:{}:{}",
                    here.line(),
                    here.column()
                ),
            }]
        );
    }

    /// テストでは、機微なタブが開いたことはこのスレッドのファイルの値の伏せ方だけを変え、細かさは変えない
    /// （並べて動くほかのテストの行を欠けさせない）
    #[test]
    fn the_switch_in_tests_hides_names_on_this_thread_only() {
        let path = Path::new("/w/a.txt");
        let lines = crate::test_support::capture_log(|| {
            set_sensitive_open(true);
            log::info!("file.opened name={}", file_value(path));
            let other = std::thread::spawn(move || file_value(path))
                .join()
                .expect("the thread ends");
            log::trace!("file.opened name={other}");
            set_sensitive_open(false);
            log::info!("file.opened name={}", file_value(path));
        });
        let texts: Vec<_> = lines.iter().map(|line| line.text.as_str()).collect();
        assert_eq!(
            texts,
            [
                "file.opened name=<sensitive>",
                "file.opened name=a.txt",
                "file.opened name=a.txt"
            ]
        );
        assert_eq!(log::max_level(), LevelFilter::Trace);
    }

    #[test]
    fn file_names_count_back_from_the_current_log() {
        assert_eq!(file_name(0), "zz.log");
        assert_eq!(file_name(2), "zz.2.log");
    }

    /// Debug を作った回数を数える型（[`shape`] が上限で書式を止めることを見る）
    struct Counted<'a>(&'a std::cell::Cell<usize>);

    impl std::fmt::Debug for Counted<'_> {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            self.0.set(self.0.get() + 1);
            f.write_str("Counted")
        }
    }

    #[test]
    fn a_short_shape_is_the_debug_form_as_it_is() {
        let value = (Some("a b"), vec![1, 2], 'x');
        assert_eq!(shape(&value), format!("{value:?}"));
        assert_eq!(shape(&""), "\"\"");
    }

    #[test]
    fn a_long_shape_is_cut_at_the_limit() {
        let shaped = shape(&"x".repeat(5000));
        assert_eq!(
            shaped,
            format!("\"{}{CUT}", "x".repeat(SHAPE_LIMIT - 1)),
            "頭の引用符を入れて上限のバイトまで"
        );
        // ちょうど上限に収まるものは切らない
        let fits = "y".repeat(SHAPE_LIMIT - 2);
        assert_eq!(shape(&fits), format!("{fits:?}"));
        assert!(shape(&format!("{fits}y")).ends_with(CUT));
    }

    #[test]
    fn a_shape_is_cut_between_characters() {
        // `"`（1 バイト）と `あ`（3 バイト）のあと、2 つ目の `あ` の途中が上限
        assert_eq!(shape_within(&"あああ", 5), format!("\"あ{CUT}"));
        assert_eq!(shape_within(&"あああ", 4), format!("\"あ{CUT}"));
        assert_eq!(shape_within(&"あああ", 3), format!("\"{CUT}"));
        // 上限の長さでも、切る所は文字の境目（1 + 2 + 3 × 340 = 1023 バイトで、次の `あ` は入らない）
        let shaped = shape(&format!("ab{}", "あ".repeat(2000)));
        let kept = shaped.strip_suffix(CUT).unwrap();
        assert_eq!(kept.len(), SHAPE_LIMIT - 1);
        assert!(kept.ends_with('あ'));
    }

    #[test]
    fn a_cut_shape_does_not_make_the_rest() {
        let calls = std::cell::Cell::new(0);
        let many: Vec<Counted> = (0..100_000).map(|_| Counted(&calls)).collect();
        let shaped = shape(&many);
        assert!(shaped.starts_with("[Counted, Counted"));
        assert!(shaped.ends_with(CUT));
        // 1 つの形は 7 バイト以上なので、上限までに作るのはそれだけ（10 万個の全部は作らない）
        assert!(
            calls.get() <= SHAPE_LIMIT / "Counted".len() + 1,
            "{} 個の Debug を作った",
            calls.get()
        );
    }

    #[test]
    fn a_shape_is_one_line() {
        struct Lines;
        impl std::fmt::Debug for Lines {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("first\nsecond\r\nthird")
            }
        }
        assert_eq!(shape(&Lines), "first\\nsecond\\r\\nthird");
        // 改行を書いた分も上限に数える
        assert_eq!(shape_within(&Lines, 7), format!("first\\n{CUT}"));
    }

    #[test]
    fn a_shape_at_a_level_not_written_is_not_made() {
        // このスレッドではログを捕まえていないので、どの細かさも書かない
        let calls = std::cell::Cell::new(0);
        assert_eq!(shape_at(Level::Error, &Counted(&calls)), None);
        assert_eq!(shape_at(Level::Trace, &Counted(&calls)), None);
        assert_eq!(calls.get(), 0);
    }

    #[test]
    fn a_shape_at_a_level_written_is_made() {
        let mut shaped = None;
        let lines = crate::test_support::capture_log(|| {
            shaped = shape_at(Level::Trace, &Some("a"));
        });
        assert_eq!(shaped.as_deref(), Some("Some(\"a\")"));
        // 形を作るだけで、行は書かない
        assert_eq!(lines, []);
    }
}
