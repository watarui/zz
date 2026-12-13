//! 場面（`scenes/<名前>.toml`）の読み取り（純粋関数）。
//!
//! 1 場面 = zz の 1 回の起動。起動の前に作るファイルと設定、起動したあとに順に行う手順を書く。
//! 書き間違いに早く気づけるよう、知らない項目は読み取りの失敗にする（CI の単体テストで `scenes/` を全部読む）。

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Component, Path};

use serde::Deserialize;

use crate::keys::{self, SceneKey};

/// 既定の画面の大きさ（論理ピクセル）
pub(crate) const DEFAULT_SIZE: [u32; 2] = [1280, 800];

/// ウインドウの 1 辺の上限（論理ピクセル）。絵は倍率 2 で描くので、描画のテクスチャの上限（多くの GPU で 8192）に収める
const MAX_SIDE: u32 = 4096;

/// 既定のログの細かさ（`ZZ_LOG`）
pub(crate) const DEFAULT_LOG_LEVEL: &str = "debug";

/// キーやクリックを送ったあとの既定の待ち（ms）
pub const DEFAULT_AFTER_MS: u64 = 300;

/// 再生器が 1 打鍵ごと（手順 `text` は入れたあと）に進める時計（ms。実機の打鍵の間に近い）。手順 `keys` の打鍵の間は
/// この値で、手順の最後の打鍵から次の手順の最初の入力までは、この値と `after`。入力の記録の畳み込みも、この値で
/// 手順の間から `after` を決める（再生器と同じ値を引く）
pub const STROKE_GAP_MS: u64 = 30;

/// 再生器がホイールの 1 目盛りで送る行の数（Linux の GPUI と同じ）。入力の記録の畳み込みも、回した行の数を
/// 目盛りに直すのに使う
pub const WHEEL_LINES: f32 = 3.0;

/// `wait_log` の既定の上限（ms）
pub(crate) const DEFAULT_WAIT_LOG_MS: u64 = 5000;

/// 開いたファイルを読み終えてから最初の手順までの既定の待ち（ms）
pub(crate) const DEFAULT_STARTUP_WAIT_MS: u64 = 500;

/// 場面全体の既定の上限（秒）。これを過ぎると zz は場面を止める（xtask もそれより長くは待たない）
pub(crate) const DEFAULT_TIMEOUT_SECS: u64 = 60;

/// 読み取った場面
#[derive(Debug, Clone, PartialEq)]
pub struct Scene {
    /// 何を見る場面か（`result.txt` の頭に書く）
    pub about: String,
    /// 画面の大きさ（論理ピクセル。幅・高さ）
    pub size: [u32; 2],
    /// zz の設定ファイル（`config.toml`）の中身。`None` なら作らない
    pub config: Option<String>,
    /// 初めての起動（状態ファイルに初期設定を済ませたマークがない。場面では設定ファイルもない）として流すなら、
    /// OS の言語のふり（`ja-JP`・`en-US` など）。書いた場面だけ、初めての起動の動き（状態ファイルの最初の値・
    /// 初期設定）が出る。書かない場面は、初期設定を済ませた起動として流す。`config` とは一緒に書けない。
    /// 流した機械の言語で絵が変わらないよう、OS の言語は読まずにこの値を使う
    pub first_run: Option<String>,
    /// `ZZ_LOG` に入れる細かさ
    pub log_level: String,
    /// ログに 1 度も出てはならない文字列（目印。場面の終わりにログ全体を見て、含む行が 1 つでもあれば落とす:
    /// [`crate::log_check::leaks`]）。手順でないので、どこまでのログかによらない
    pub never_log: Vec<String>,
    /// 場面の終わりに、データフォルダ（ログ・セッション・最近開いたファイル・入力の記録など、zz が書いて残すものの
    /// 置き場）のどのファイルの相対パスにも中身にも出てはならない目印（[`crate::log_check::kept`]）。
    /// `never_log` がログだけを見るのに対し、ディスクに残ったもの全部を見る（機微なファイルの名前と本文の見張り）
    pub never_kept: Vec<String>,
    /// 場面の終わりに、データフォルダに残っているはずの目印（[`crate::log_check::missing`]）。`never_kept` が
    /// 素通りしない（セッションや最近開いたファイルが書かれ、見張りがそれを読んでいる）ことを確かめる
    pub kept: Vec<Kept>,
    /// 要素のツリーを書くときに、シナリオが頼む置き換え（`mask = ["today"]`。書いた順で、同じものは 2 度ない）。
    /// 実行するたびに変わる値を画面に出すシナリオだけが書く（[`crate::element_tree::Masks`]）
    pub masks: Vec<Mask>,
    /// 要素のツリーの並びの確かめで、窓からはみ出してよい要素の ID の並びの頭（`allow_overflow =
    /// ["status-bar.status-right"]`。[`crate::element_tree::layout_problems`]）。わけはシナリオのコメントに書く
    pub allow_overflow: Vec<String>,
    /// シナリオを実行する OS（`os = ["linux"]`。書いた順で、同じものは 2 度ない。書かなければ [`Os::ALL`]）。
    /// ほかの OS の `cargo xtask shot` は、実行せずに名前を出す
    pub os: Vec<Os>,
    /// zz の引数（作業フォルダからの相対パス）
    pub open: Vec<String>,
    /// 場面全体の上限（秒。開いたファイルを読み終えるのを待つ間も入る）
    pub timeout_secs: u64,
    /// 開いたファイルを読み終えてから（再生器は、ウインドウが出たあと、読み終えるまで時計を進めずに待つ。名前付き
    /// パイプは待たない）最初の手順までの待ち（ms）
    pub startup_wait_ms: u64,
    /// 起動の前に作業フォルダへ作るファイル
    pub files: Vec<File>,
    /// 起動の前に設定フォルダの `syntax/` へ置く言語の定義ファイル（書いた順。名前はどれも違う）
    pub syntaxes: Vec<SyntaxFile>,
    /// 起動したあとに順に行う手順
    pub steps: Vec<Step>,
}

impl Scene {
    /// 頭の欄が既定の値で、ファイルも手順もない場面（書いた場面を `about` だけで読んだときと同じ）
    #[must_use]
    pub fn new(about: String) -> Self {
        Self {
            about,
            size: DEFAULT_SIZE,
            config: None,
            first_run: None,
            log_level: DEFAULT_LOG_LEVEL.to_string(),
            never_log: Vec::new(),
            never_kept: Vec::new(),
            kept: Vec::new(),
            masks: Vec::new(),
            allow_overflow: Vec::new(),
            os: Os::ALL.to_vec(),
            open: Vec::new(),
            timeout_secs: DEFAULT_TIMEOUT_SECS,
            startup_wait_ms: DEFAULT_STARTUP_WAIT_MS,
            files: Vec::new(),
            syntaxes: Vec::new(),
            steps: Vec::new(),
        }
    }

    /// OS `os` で実行するシナリオか
    #[must_use]
    pub fn runs_on(&self, os: Os) -> bool {
        self.os.contains(&os)
    }
}

/// データフォルダに残っているはずの目印（場面の頭の `kept = [{ mark = "draft.txt", files = ["session", "recent.json"] }]`）
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Kept {
    /// 目印（空でない）
    pub mark: String,
    /// データフォルダからの相対パスの頭（`session` なら `session.json` も `session.dev.json` も）。頭ごとに、
    /// そこで始まるファイルのどれかの相対パスか中身に `mark` があるはず（1 つ以上・空でない）
    pub files: Vec<String>,
}

/// シナリオが頼む、要素のツリーの置き換え（シナリオの頭の `mask = ["today"]`）。実行するたびに変わる値を画面に出す
/// シナリオが、その値を決まった文字にして基準と比べられるようにする。頼まなければ、その値は置き換えたあとの見張り
/// （[`crate::element_tree::Masks::apply`]）に当たってシナリオが落ちる
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mask {
    /// 今日の日付（前後 1 日まで。[`crate::element_tree::MASKED_TODAY`] にする）。使用回数の表の、数え始めた日
    Today,
}

impl Mask {
    /// シナリオの TOML での名前
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Today => "today",
        }
    }
}

/// 起動の前に設定フォルダの `syntax/` へ置く言語の定義ファイル（`[[syntax]]`）。場面の中だけの言語を作る
/// （利用者の定義ファイルで決まる見え方を、組み込みの言語の一覧を変えずに確かめる）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyntaxFile {
    /// ファイル名（`.toml` で終わり、`/` を含まない）
    pub name: String,
    /// 中身（UTF-8 のまま書く）
    pub text: String,
}

/// 起動の前に作るファイル
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct File {
    /// 作業フォルダからの相対パス（途中のフォルダも作る）
    pub name: String,
    /// 中身
    pub content: FileContent,
    /// 書き込みを禁じる（権限を 0o444 にする）
    pub read_only: bool,
}

/// 起動の前に作るファイルの中身
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileContent {
    /// 場面に書いた文字列（`text`、`lines` と `line.N`。UTF-8 のまま書く）
    Text(String),
    /// 場面のファイルのあるフォルダからの相対パス（`source`）。そのファイルのバイト列をそのまま写す
    /// （UTF-8 でない文字コード・改行コードを保つため。入力の記録が、記録を始めたときのタブの本文を置く）。
    /// 場面のフォルダの外を指すもの（`..`・絶対パス）は読み取りで断る
    Source(String),
    /// 名前付きパイプ（`fifo = true`。`mkfifo` で作る）。書く側が開くまで、読む側の `open` が戻らないので、読むと
    /// 応答しないファイルになる（画面のスレッドが止まらないことを確かめる）。再生器は、場面の終わりに書く側を開いて、
    /// 止まっている読む側を起こす
    Fifo,
}

/// 手順 1 つ
#[derive(Debug, Clone, PartialEq)]
pub enum Step {
    /// キーを `repeat` 回送り、`after_ms` 待つ（1 打鍵ごとに [`STROKE_GAP_MS`] 進めてから）
    Keys {
        /// 送るキー（OS ごとに書き分けられる）
        keys: Keys,
        /// 送る回数（`j` を押し続けるなど）
        repeat: usize,
        /// 送ったあとの待ち（ms）
        after_ms: u64,
    },
    /// 文字を入れ、`after_ms` 待つ（入れたあと [`STROKE_GAP_MS`] 進めてから）。`text = "日本語"`。日本語入力で
    /// 確定した文字と同じく、選んでいるタブの本文の入力欄に直に入る（キーの割り当ては通らない）。本文の入力欄に
    /// フォーカスがなければ、再生器は場面を止める
    Text {
        /// 入れる文字（空でない）
        text: TypedText,
        /// 入れたあとの待ち（ms）
        after_ms: u64,
    },
    /// 日本語入力などの変換の途中の文字（下線の付いた、確定する前の文字）を入れ、`after_ms` 待つ（入れたあと
    /// [`STROKE_GAP_MS`] 進めてから）。`preedit = "へんかん"`。OS の日本語入力と同じく、フォーカスのある入力欄の、
    /// 今の変換の途中の文字（なければ選択）を置き換える。空なら変換をやめる（変換の途中の文字を消す）。
    /// キーの割り当ても Vim のキーも通らない。入れられる入力欄（[`Step::Commit`] と同じ）にフォーカスがなければ、
    /// 再生器は場面を止める
    Preedit {
        /// 変換の途中の文字（空なら変換をやめる）
        text: String,
        /// 入れたあとの待ち（ms）
        after_ms: u64,
    },
    /// 変換を確定して、`after_ms` 待つ（入れたあと [`STROKE_GAP_MS`] 進めてから）。`commit = "変換"`。
    /// フォーカスのある入力欄の、変換の途中の文字（なければ選択）を、この文字で置き換える。入れられるのは、本文・
    /// Vim のコマンドライン・検索バーの 2 つの欄・レコードの項目の入力欄。ほか（表のセルなど）にフォーカスがあれば、
    /// 再生器は場面を止める。手順 `text` と違い、本文の入力欄に限らない
    Commit {
        /// 確定する文字（空でない）
        text: TypedText,
        /// 入れたあとの待ち（ms）
        after_ms: u64,
    },
    /// マウスのボタンを `clicks` 回続けて押して離し（2 ならダブルクリック）、`after_ms` 待つ。続けて押す 2 回目からは、
    /// OS が数えるのと同じく、押した回数（`click_count`）を 2・3 と増やして渡す
    Click {
        /// 押す所
        target: Target,
        /// 押すボタン
        button: Button,
        /// 続けて押す回数（1 以上）
        clicks: usize,
        /// 押したあとの待ち（ms）
        after_ms: u64,
    },
    /// 左ボタンを `from` で押し、押したまま `to` まで動かして離し（ドラッグ）、`after_ms` 待つ。押す所の書き方は
    /// クリックと同じで、どちらの場所も押す前の画面で決める
    Drag {
        /// 押す所
        from: Target,
        /// 離す所
        to: Target,
        /// 離したあとの待ち（ms）
        after_ms: u64,
    },
    /// マウスを動かすだけ（ホバー）
    Move {
        /// 動かす先（論理ピクセル）
        at: [f64; 2],
        /// 動かしたあとの待ち（ms）
        after_ms: u64,
    },
    /// マウスのホイールを回す（縦は正が下へ、横は正が右へ。1 は 1 目盛りで [`WHEEL_LINES`] 行）
    Wheel {
        /// 回す目盛りの数
        notches: i32,
        /// 回す向き（縦か横か）
        axis: Axis,
        /// 先にマウスを動かす先（論理ピクセル）。`None` ならその場で
        at: Option<[f64; 2]>,
        /// 回したあとの待ち（ms）
        after_ms: u64,
    },
    /// ウインドウを前から外す（ほかのアプリへ移った）か、前に戻し（zz に戻った）、`after_ms` 待つ
    Window {
        /// どちらにするか
        change: WindowChange,
        /// 変えたあとの待ち（ms）
        after_ms: u64,
    },
    /// 決まった時間だけ待つ（ms）
    Wait(u64),
    /// 絵を 1 枚撮る（`NN-<名前>.png`）
    Shot(String),
    /// ここまでのログに、この文字列を含む行があること
    Log(String),
    /// ここまでのログに、この文字列を含む行がないこと（「起きなかった」を確かめる）。待たずにすぐ見るので、
    /// 起きるならもう書かれている所（キーやクリックの `after` のあと、ほかの `wait_log` のあと）に置く。
    /// ログは頭から探すので、前に同じ行が出ている場面では使えない
    NoLog(String),
    /// ログにこの文字列を含む行が `count` 行になるまで待つ（上限つき。そろわなければ失敗）。
    /// ログは頭から探すので、同じ行がもう出ている場面で次の 1 行を待つときは `count` を 2 以上にする
    WaitLog {
        /// 探す文字列
        text: String,
        /// そろうまで待つ行の数（1 以上。既定は 1）
        count: usize,
        /// 上限（ms）
        timeout_ms: u64,
    },
    /// ログの ERROR の行のうち、1 つ前の手順を始めたとき（最初の手順なら起動したとき）からあとに書かれ、この文字列を
    /// 含むものでは場面を落とさない（[`crate::log_check`]。わざと失敗させる場面と、上流が出す害のない ERROR のため）。
    /// ERROR を出す手順の前にもあとにも置ける（続けて置いた `allow_log` は、同じ手順から数える）。
    /// 待たず、何も確かめない（許した行が出なくても落ちない）
    AllowLog(String),
    /// ウインドウの大きさを変える（論理ピクセル。幅・高さ）
    Resize {
        /// 新しい大きさ
        size: [u32; 2],
        /// 変えたあとの待ち（ms）
        after_ms: u64,
    },
    /// `HOME` の中のファイルを写す（ほかのアプリがファイルを書き換えた、の代わり）
    Copy {
        /// 元（`HOME` からの相対パス）
        from: String,
        /// 先（`HOME` からの相対パス）
        to: String,
        /// 写したあとの待ち（ms）
        after_ms: u64,
    },
}

/// 手順 `text` で入れる文字（空でない）。入力の記録では利用者が打った文字そのものなので、`Debug` は長さだけを
/// 出す（ログやテストの失敗の文に中身を出さない）。中身は [`Self::as_str`] で読む
#[derive(Clone, PartialEq, Eq)]
pub struct TypedText(String);

impl TypedText {
    /// 空なら `None`（何も入れない手順は書き間違い）
    #[must_use]
    pub fn new(text: String) -> Option<Self> {
        (!text.is_empty()).then_some(Self(text))
    }

    /// 入れる文字
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for TypedText {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "<{} bytes>", self.0.len())
    }
}

/// 場面を流す OS。アプリのショートカットは OS で違う（Linux は Ctrl、macOS は Cmd）ので、キーを書き分ける
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Os {
    Linux,
    Mac,
}

impl Os {
    /// どの OS も（シナリオの `os` を書かないとき）
    pub const ALL: [Self; 2] = [Self::Linux, Self::Mac];

    /// 場面の TOML での名前（`keys.linux` / `keys.mac`）
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Linux => "linux",
            Self::Mac => "mac",
        }
    }
}

/// キーの書き方 1 つ（書いたままの文字列と、読み取った結果）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyText {
    /// 書いたままの文字列（`result.txt` に出す）
    pub source: String,
    /// 送るキー
    pub keys: Vec<SceneKey>,
}

impl KeyText {
    /// キーの書き方を読む（[`crate::keys::parse`]）
    ///
    /// # Errors
    ///
    /// 書き方が読めないときは、どこがおかしいかを書いた文
    pub fn parse(source: String) -> Result<Self, String> {
        Ok(Self {
            keys: keys::parse(&source)?,
            source,
        })
    }
}

/// 手順で送るキー。`keys = "G<C-o>"` はどの OS でも同じ、
/// `keys.linux = "<C-h>"` と `keys.mac = "<D-A-f>"` は OS ごと（`D` は macOS の Cmd）
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Keys {
    /// どの OS でも同じキー
    Shared(KeyText),
    /// OS ごとのキー（少なくとも片方はある）
    PerOs {
        linux: Option<KeyText>,
        mac: Option<KeyText>,
    },
}

impl Keys {
    /// `os` で送るキー
    ///
    /// # Errors
    ///
    /// `os` のキーが書かれていないとき（黙って飛ばすと、場面が思った画面にならないまま進むので失敗にする）
    pub fn for_os(&self, os: Os) -> Result<&KeyText, String> {
        let per_os = match self {
            Self::Shared(text) => return Ok(text),
            Self::PerOs { linux, mac } => match os {
                Os::Linux => linux.as_ref(),
                Os::Mac => mac.as_ref(),
            },
        };
        per_os.ok_or_else(|| {
            format!(
                "no keys for {os}: write `keys.{os} = \"…\"` (or one `keys = \"…\"` for every OS)",
                os = os.name()
            )
        })
    }

    fn describe(&self) -> String {
        match self {
            Self::Shared(text) => format!("{:?}", text.source),
            Self::PerOs { linux, mac } => {
                let part = |os: Os, text: Option<&KeyText>| {
                    text.map(|text| format!("{}={:?}", os.name(), text.source))
                };
                [part(Os::Linux, linux.as_ref()), part(Os::Mac, mac.as_ref())]
                    .into_iter()
                    .flatten()
                    .collect::<Vec<_>>()
                    .join(" ")
            }
        }
    }
}

/// クリックで押す所
#[derive(Debug, Clone, PartialEq)]
pub enum Target {
    /// 名前を付けたコンポーネントの真ん中（`status-bar.read-only`。コンポーネントの名前と中の名前を `.` で区切る）
    Named(String),
    /// 本文の行と桁（どちらも 1 から数える。桁は文字で数え、行の終わりの次の桁まで）の文字の左の端。
    /// 書かなければ桁は 1（行の頭）
    Line {
        /// 行
        line: usize,
        /// 桁
        column: usize,
    },
    /// 表のセル（`B3`。ステータスバーに出す名前と同じ）
    Cell(String),
}

impl std::fmt::Display for Target {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Named(name) => write!(f, "{name:?}"),
            Self::Line { line, column: 1 } => write!(f, "editor line {line}"),
            Self::Line { line, column } => write!(f, "editor line {line} column {column}"),
            Self::Cell(cell) => write!(f, "table cell {cell}"),
        }
    }
}

/// マウスのボタン
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Button {
    Left,
    Right,
    Middle,
}

/// ホイールを回す向き（手順 `wheel` は縦、`wheel_sideways` は横）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Axis {
    /// 縦（正は下へ）
    Vertical,
    /// 横（正は右へ。横に回せるホイール・トラックパッドの横の送り）
    Sideways,
}

impl Axis {
    /// 場面の TOML での名前（手順の項目の名前）
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Vertical => "wheel",
            Self::Sideways => "wheel_sideways",
        }
    }
}

/// ウインドウを前から外すか、前に戻すか（手順 `window`）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WindowChange {
    /// 前から外す（ほかのアプリのウインドウが前に来た）
    Deactivate,
    /// 前に戻す（zz のウインドウに戻った）
    Activate,
}

impl WindowChange {
    /// 場面の TOML での値
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Deactivate => "deactivate",
            Self::Activate => "activate",
        }
    }
}

impl Step {
    /// `result.txt` に書く 1 行の説明
    #[must_use]
    pub fn describe(&self) -> String {
        match self {
            Self::Keys {
                keys, repeat: 1, ..
            } => format!("keys {}", keys.describe()),
            Self::Keys { keys, repeat, .. } => format!("keys {} x{repeat}", keys.describe()),
            Self::Text { text, .. } => format!("text {:?}", text.as_str()),
            Self::Preedit { text, .. } if text.is_empty() => "preedit \"\" (cancel)".to_string(),
            Self::Preedit { text, .. } => format!("preedit {text:?}"),
            Self::Commit { text, .. } => format!("commit {:?}", text.as_str()),
            Self::Click {
                target,
                button,
                clicks: 1,
                ..
            } => format!("click {button:?} {target}"),
            Self::Click {
                target,
                button,
                clicks,
                ..
            } => format!("click {button:?} {target} x{clicks}"),
            Self::Drag { from, to, .. } => format!("drag {from} to {to}"),
            Self::Resize { size, .. } => format!("resize to {size:?}"),
            Self::Copy { from, to, .. } => format!("copy {from:?} to {to:?}"),
            Self::Move { at, .. } => format!("move to {at:?}"),
            Self::Wheel {
                notches,
                axis,
                at: None,
                ..
            } => format!("{} {notches}", axis.name()),
            Self::Wheel {
                notches,
                axis,
                at: Some(at),
                ..
            } => format!("{} {notches} at {at:?}", axis.name()),
            Self::Window { change, .. } => format!("window {}", change.name()),
            Self::Wait(ms) => format!("wait {ms} ms"),
            Self::Shot(name) => format!("shot {name:?}"),
            Self::Log(text) => format!("log {text:?}"),
            Self::NoLog(text) => format!("no_log {text:?}"),
            Self::WaitLog {
                text,
                count: 1,
                timeout_ms,
            } => format!("wait_log {text:?} (up to {timeout_ms} ms)"),
            Self::WaitLog {
                text,
                count,
                timeout_ms,
            } => format!("wait_log {text:?} x{count} (up to {timeout_ms} ms)"),
            Self::AllowLog(text) => format!("allow_log {text:?}"),
        }
    }
}

/// 絵のファイル名（`NN-<名前>.png`。`NN` は手順の番号で、1 から数える）
#[must_use]
pub fn shot_file_name(step_number: usize, name: &str) -> String {
    format!("{}.png", shot_stem(step_number, name))
}

/// 画像の名前（`NN-<名前>`。画像のファイル名から拡張子を除いたもの。要素のツリーの区切りにも使う）
#[must_use]
pub fn shot_stem(step_number: usize, name: &str) -> String {
    format!("{step_number:02}-{name}")
}

/// TOML の形そのまま（読み取ったあと [`Scene`] に直す）
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawScene {
    about: String,
    size: Option<[u32; 2]>,
    config: Option<String>,
    first_run: Option<String>,
    log_level: Option<String>,
    #[serde(default)]
    never_log: Vec<String>,
    #[serde(default)]
    never_kept: Vec<String>,
    #[serde(default)]
    kept: Vec<Kept>,
    #[serde(default)]
    mask: Vec<Mask>,
    #[serde(default)]
    allow_overflow: Vec<String>,
    os: Option<Vec<Os>>,
    #[serde(default)]
    open: Vec<String>,
    timeout: Option<u64>,
    startup_wait: Option<u64>,
    #[serde(default)]
    file: Vec<RawFile>,
    #[serde(default)]
    syntax: Vec<RawSyntax>,
    #[serde(default)]
    step: Vec<RawStep>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawSyntax {
    name: String,
    text: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawFile {
    name: String,
    text: Option<String>,
    lines: Option<usize>,
    source: Option<String>,
    /// `lines` の中の行を置き換える（`line.20 = "…"`。キーは 1 から数えた行の番号）
    #[serde(default)]
    line: BTreeMap<String, String>,
    #[serde(default)]
    read_only: bool,
    #[serde(default)]
    fifo: bool,
}

/// `keys` の TOML の形（文字列か、`linux`・`mac` の表）
#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum RawKeys {
    Shared(String),
    PerOs(RawPerOsKeys),
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawPerOsKeys {
    linux: Option<String>,
    mac: Option<String>,
}

fn keys_of(raw: RawKeys) -> Result<Keys, String> {
    match raw {
        RawKeys::Shared(source) => KeyText::parse(source).map(Keys::Shared),
        RawKeys::PerOs(RawPerOsKeys {
            linux: None,
            mac: None,
        }) => Err("`keys` table needs `linux` or `mac`".to_string()),
        RawKeys::PerOs(RawPerOsKeys { linux, mac }) => Ok(Keys::PerOs {
            linux: linux.map(KeyText::parse).transpose()?,
            mac: mac.map(KeyText::parse).transpose()?,
        }),
    }
}

/// `click` の TOML の形（名前・コンポーネントの中の位置。座標は読んで断る）
#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum RawClick {
    At([f64; 2]),
    Named(String),
    On(RawClickOn),
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawClickOn {
    on: String,
    line: Option<usize>,
    column: Option<usize>,
    cell: Option<String>,
}

/// 押す所の TOML の形を読む（`item` は失敗の文の頭に書く項目の名前: `click`・`drag`・`to`）
fn target_of(item: &str, raw: RawClick) -> Result<Target, String> {
    match raw {
        // 座標で押すと、OS やフォントで配置が違うと外れる（外れても場面は気づけない）
        RawClick::At(at) => Err(format!(
            "{item}: {at:?} is a position; {item} by name (`{item} = \"status-bar.read-only\"`)"
        )),
        RawClick::Named(name) if is_element_name(&name) => Ok(Target::Named(name)),
        RawClick::Named(name) => Err(format!(
            "{item}: {name:?} is not a name like \"status-bar.read-only\" \
             (kebab-case words, `.` between the component and its part)"
        )),
        RawClick::On(RawClickOn {
            on,
            line: Some(line),
            column,
            cell: None,
        }) if on == "editor" => {
            if line == 0 {
                Err(format!("{item}: `line` counts from 1"))
            } else if column == Some(0) {
                Err(format!("{item}: `column` counts from 1"))
            } else {
                Ok(Target::Line {
                    line,
                    column: column.unwrap_or(1),
                })
            }
        }
        RawClick::On(RawClickOn {
            on,
            line: None,
            column: None,
            cell: Some(cell),
        }) if on == "table" => {
            if is_cell_name(&cell) {
                Ok(Target::Cell(cell.to_ascii_uppercase()))
            } else {
                Err(format!("{item}: {cell:?} is not a cell name like \"B3\""))
            }
        }
        RawClick::On(_) => Err(format!(
            "{item}: write `{{ on = \"editor\", line = N }}` (`column = M` too if not the line's head) \
             or `{{ on = \"table\", cell = \"B3\" }}`"
        )),
    }
}

/// コンポーネントの名前の形か（`status-bar.read-only`: 英小文字・数字の語を `-` でつなぎ、コンポーネントと中の名前を `.` で区切る）
fn is_element_name(name: &str) -> bool {
    name.split('.').all(|part| {
        !part.is_empty()
            && part.split('-').all(|word| {
                !word.is_empty()
                    && word
                        .bytes()
                        .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
            })
    })
}

/// セルの名前の形か（英字のあとに、0 で始まらない行の番号）
fn is_cell_name(name: &str) -> bool {
    let Some(digits) = name.find(|ch: char| ch.is_ascii_digit()) else {
        return false;
    };
    let (letters, row) = name.split_at(digits);
    !letters.is_empty()
        && letters.bytes().all(|byte| byte.is_ascii_alphabetic())
        && !row.starts_with('0')
        && row.bytes().all(|byte| byte.is_ascii_digit())
}

/// `HOME` の中を指す相対パスか（空・絶対パス・`..` で外へ出るものは断る）。場面を読むときと、`copy` を
/// 行うとき（zz の `scene_player`）の両方がこれで確かめる
///
/// # Errors
///
/// `HOME` の中を指さないときは、そう書いた文
pub fn check_home_path(path: &str) -> Result<&Path, String> {
    let relative = Path::new(path);
    if is_inside(relative) {
        Ok(relative)
    } else {
        Err(format!(
            "copy: {path:?} must be a path relative to HOME without `..`"
        ))
    }
}

/// そのフォルダの中を指す相対パスか（空・絶対パス・`..` で外へ出るものは `false`）
fn is_inside(relative: &Path) -> bool {
    relative
        .components()
        .any(|component| matches!(component, Component::Normal(_)))
        && relative
            .components()
            .all(|component| matches!(component, Component::Normal(_) | Component::CurDir))
}

/// 書いて読み直すと同じ押す所になるか（名前・行と桁・セルの名前の形。セルの名前は読むと大文字になるので、大文字だけ）。
/// 入力の記録が、押す所を手順にしてよいかを見る
pub(crate) fn is_readable_target(target: &Target) -> bool {
    match target {
        Target::Named(name) => is_element_name(name),
        Target::Line { line, column } => *line >= 1 && *column >= 1,
        Target::Cell(name) => is_cell_name(name) && !name.bytes().any(|b| b.is_ascii_lowercase()),
    }
}

/// ウインドウの大きさ（`size`・`resize`。論理ピクセル）が 0 でなく、上限を超えないか
pub(crate) fn check_size(item: &str, size: [u32; 2]) -> Result<(), String> {
    if size.contains(&0) {
        Err(format!("{item} must not be zero: {size:?}"))
    } else if size.iter().any(|side| *side > MAX_SIDE) {
        Err(format!(
            "{item} must be at most {MAX_SIDE} on each side: {size:?}"
        ))
    } else {
        Ok(())
    }
}

/// 手順の TOML の形。動作の項目（`keys`・`click` など）はちょうど 1 つだけ書く
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawStep {
    keys: Option<RawKeys>,
    text: Option<String>,
    preedit: Option<String>,
    commit: Option<String>,
    click: Option<RawClick>,
    drag: Option<RawClick>,
    #[serde(rename = "move")]
    move_to: Option<[f64; 2]>,
    wait: Option<u64>,
    shot: Option<String>,
    log: Option<String>,
    no_log: Option<String>,
    wait_log: Option<String>,
    allow_log: Option<String>,
    resize: Option<[u32; 2]>,
    copy: Option<[String; 2]>,
    wheel: Option<i32>,
    wheel_sideways: Option<i32>,
    window: Option<WindowChange>,
    // 動作に添える項目
    button: Option<Button>,
    clicks: Option<usize>,
    to: Option<RawClick>,
    after: Option<u64>,
    timeout: Option<u64>,
    count: Option<usize>,
    repeat: Option<usize>,
    at: Option<[f64; 2]>,
}

/// 場面を読む
///
/// # Errors
///
/// TOML として読めない・知らない項目がある・値がおかしいときは、どこがおかしいかを書いた文
pub fn parse(source: &str) -> Result<Scene, String> {
    let raw: RawScene = toml::from_str(source).map_err(|error| error.to_string())?;
    let size = raw.size.unwrap_or(DEFAULT_SIZE);
    check_size("size", size)?;
    if raw.never_log.iter().any(String::is_empty) {
        return Err("`never_log` must not have an empty text (every line contains it)".to_string());
    }
    if raw.never_kept.iter().any(String::is_empty) {
        return Err(
            "`never_kept` must not have an empty text (every file contains it)".to_string(),
        );
    }
    if raw.kept.iter().any(|kept| {
        kept.mark.is_empty() || kept.files.is_empty() || kept.files.iter().any(String::is_empty)
    }) {
        return Err(
            "`kept` needs a mark and the heads of the files that keep it (none empty)".to_string(),
        );
    }
    if let Some(twice) = raw
        .mask
        .iter()
        .enumerate()
        .find_map(|(index, mask)| raw.mask[..index].contains(mask).then_some(mask))
    {
        return Err(format!("`mask` has {:?} twice", twice.name()));
    }
    let os = raw.os.unwrap_or_else(|| Os::ALL.to_vec());
    if os.is_empty() {
        return Err(
            "`os` needs at least one OS (\"linux\" or \"mac\"); leave it out for every OS"
                .to_string(),
        );
    }
    if let Some(twice) = os
        .iter()
        .enumerate()
        .find_map(|(index, one)| os[..index].contains(one).then_some(one))
    {
        return Err(format!("`os` has {:?} twice", twice.name()));
    }
    if let Some(wrong) = raw
        .allow_overflow
        .iter()
        .find(|head| head.split('.').any(str::is_empty))
    {
        return Err(format!(
            "`allow_overflow` needs IDs joined with `.` (like \"status-bar.status-right\"), not {wrong:?}"
        ));
    }
    if raw.first_run.as_deref() == Some("") {
        return Err("`first_run` needs the name of a locale (like \"ja-JP\")".to_string());
    }
    if raw.first_run.is_some() && raw.config.is_some() {
        return Err(
            "`first_run` and `config` cannot be used together (a first run has no settings file)"
                .to_string(),
        );
    }
    let files = raw
        .file
        .into_iter()
        .map(file)
        .collect::<Result<Vec<_>, _>>()?;
    let syntaxes = syntax_files(raw.syntax)?;
    let steps = raw
        .step
        .into_iter()
        .enumerate()
        .map(|(index, raw)| step(raw).map_err(|error| format!("step {}: {error}", index + 1)))
        .collect::<Result<Vec<_>, _>>()?;
    check_composing(&steps)?;
    check_window(&steps)?;
    Ok(Scene {
        about: raw.about,
        size,
        config: raw.config,
        first_run: raw.first_run,
        log_level: raw
            .log_level
            .unwrap_or_else(|| DEFAULT_LOG_LEVEL.to_string()),
        never_log: raw.never_log,
        never_kept: raw.never_kept,
        kept: raw.kept,
        masks: raw.mask,
        allow_overflow: raw.allow_overflow,
        os,
        open: raw.open,
        timeout_secs: raw.timeout.unwrap_or(DEFAULT_TIMEOUT_SECS),
        startup_wait_ms: raw.startup_wait.unwrap_or(DEFAULT_STARTUP_WAIT_MS),
        files,
        syntaxes,
        steps,
    })
}

/// 変換の途中（空でない `preedit` のあと、`commit` か空の `preedit` の前）に書けるのは、待ち・絵・ログの確かめなど、
/// 入力でない手順と、変換の途中の文字を替える `preedit` だけであること。本物の日本語入力は、変換の途中のキー
/// （Enter・Escape・矢印など）とクリックを先に受け取り、zz には確定か取り消しだけを渡す。再生器はこれをまねず、
/// 入力をウインドウへ直に渡すので、変換の途中に書くと、実物では起きない並びを確かめてしまう。書けるものを並べる
/// 形にして、手順の種類を足したら、変換の途中に書けるかを決めないとビルドが通らないようにしている
fn check_composing(steps: &[Step]) -> Result<(), String> {
    // 変換を始めた手順の番号（0 から）。変換の途中でなければ `None`
    let mut composing: Option<usize> = None;
    for (index, step) in steps.iter().enumerate() {
        let kind = match step {
            Step::Preedit { text, .. } if text.is_empty() => {
                composing = None;
                continue;
            }
            Step::Preedit { .. } => {
                composing = composing.or(Some(index));
                continue;
            }
            Step::Commit { .. } => {
                composing = None;
                continue;
            }
            Step::Wait(_)
            | Step::Shot(_)
            | Step::Log(_)
            | Step::NoLog(_)
            | Step::WaitLog { .. }
            | Step::AllowLog(_) => continue,
            Step::Keys { .. } => "keys",
            Step::Text { .. } => "text",
            Step::Click { .. } => "click",
            Step::Drag { .. } => "drag",
            Step::Move { .. } => "move",
            Step::Wheel { axis, .. } => axis.name(),
            // フォーカスが移ったときに変換の途中の文字を確定するか消すかは、OS の日本語入力が決める（再生器はまねない）
            Step::Window { .. } => "window",
            Step::Resize { .. } => "resize",
            Step::Copy { .. } => "copy",
        };
        if let Some(start) = composing {
            return Err(format!(
                "step {}: `{kind}` cannot come while composing (after the `preedit` of step {}): while \
                 composing, only `preedit` and steps that only watch (`shot`, `log`, `no_log`, `wait_log`, \
                 `allow_log`, `wait`) may come, so write `commit` (or an empty `preedit` to cancel) first",
                index + 1,
                start + 1
            ));
        }
    }
    Ok(())
}

/// 手順 `window` が、ウインドウの今の状態を変えること（前にあるウインドウを前に戻す・前にないウインドウを
/// 前から外す手順は、何も起きないのに確かめたつもりになるので断る）。ウインドウは前にある状態で始まる
fn check_window(steps: &[Step]) -> Result<(), String> {
    // 前から外した手順の番号（0 から）。前にあれば `None`
    let mut inactive_since: Option<usize> = None;
    for (index, step) in steps.iter().enumerate() {
        let Step::Window { change, .. } = step else {
            continue;
        };
        match (change, inactive_since) {
            (WindowChange::Deactivate, None) => inactive_since = Some(index),
            (WindowChange::Activate, Some(_)) => inactive_since = None,
            (WindowChange::Deactivate, Some(since)) => {
                return Err(format!(
                    "step {}: `window = \"deactivate\"` but the window is not in front since step {}; \
                     write `window = \"activate\"` first",
                    index + 1,
                    since + 1
                ));
            }
            (WindowChange::Activate, None) => {
                return Err(format!(
                    "step {}: `window = \"activate\"` but the window is in front (a scene starts with \
                     the window in front); write `window = \"deactivate\"` first",
                    index + 1
                ));
            }
        }
    }
    Ok(())
}

/// 言語の定義ファイル（`[[syntax]]`）。名前は、設定フォルダの `syntax/` にじかに置く `.toml` のファイル名
/// （`.toml` の前に 1 字以上。`/` は書けない）。同じ名前を 2 度書くと、どちらを置くか分からないので失敗にする
fn syntax_files(raw: Vec<RawSyntax>) -> Result<Vec<SyntaxFile>, String> {
    let mut syntaxes: Vec<SyntaxFile> = Vec::with_capacity(raw.len());
    for RawSyntax { name, text } in raw {
        let stem = name.strip_suffix(".toml").unwrap_or_default();
        if stem.is_empty() || name.contains('/') {
            return Err(format!(
                "syntax name must be a file name ending in `.toml` without `/`: {name:?}"
            ));
        }
        if syntaxes.iter().any(|syntax| syntax.name == name) {
            return Err(format!("syntax {name:?}: written twice; write it once"));
        }
        syntaxes.push(SyntaxFile { name, text });
    }
    Ok(syntaxes)
}

fn file(raw: RawFile) -> Result<File, String> {
    if raw.name.is_empty()
        || raw.name.starts_with('/')
        || raw.name.split('/').any(|part| part == "..")
    {
        return Err(format!(
            "file name must be a relative path inside the work folder: {:?}",
            raw.name
        ));
    }
    if raw.fifo {
        return fifo(raw);
    }
    let content = match (raw.text, raw.lines, raw.source) {
        (Some(_), None, None) | (None, None, Some(_)) if !raw.line.is_empty() => {
            return Err(format!(
                "file {:?}: `line` goes with `lines`, not `text` or `source`",
                raw.name
            ));
        }
        (Some(text), None, None) => FileContent::Text(text),
        (None, Some(lines), None) => FileContent::Text(
            replace_lines(&numbered_lines(lines), &raw.line)
                .map_err(|error| format!("file {:?}: {error}", raw.name))?,
        ),
        (None, None, Some(source)) => {
            if !is_inside(Path::new(&source)) {
                return Err(format!(
                    "file {:?}: `source` must be a path relative to the scene's folder without `..`: \
                     {source:?}",
                    raw.name
                ));
            }
            FileContent::Source(source)
        }
        _ => {
            return Err(format!(
                "file {:?}: write exactly one of `text`, `lines`, `source` and `fifo`",
                raw.name
            ));
        }
    };
    Ok(File {
        name: raw.name,
        content,
        read_only: raw.read_only,
    })
}

/// `fifo = true` のファイル: 中身（`text`・`lines`・`line.N`・`source`）と `read_only` は並べられない（中身は
/// 書けず、場面の終わりに書く側で開くので書き込みも禁じない）
fn fifo(raw: RawFile) -> Result<File, String> {
    if raw.text.is_some()
        || raw.lines.is_some()
        || raw.source.is_some()
        || !raw.line.is_empty()
        || raw.read_only
    {
        return Err(format!(
            "file {:?}: `fifo` goes alone, without `text`, `lines`, `line`, `source` or `read_only`",
            raw.name
        ));
    }
    Ok(File {
        name: raw.name,
        content: FileContent::Fifo,
        read_only: false,
    })
}

/// `lines = N` のファイルの中身: `line 1: …` から `line N: …` まで（行ごとに改行で終わる）
#[must_use]
pub fn numbered_lines(count: usize) -> String {
    let mut text = String::new();
    for n in 1..=count {
        let _ = writeln!(
            text,
            "line {n}: the quick brown fox jumps over the lazy dog"
        );
    }
    text
}

/// `text` の行のうち、`replacements` の番号（1 から数える）の行を置き換える（行の終わりの改行は残す）。
/// 同じ行を指す書き方が 2 つ（`line.20` と `line.020`）あれば、どちらを使うか分からないので失敗にする
fn replace_lines(text: &str, replacements: &BTreeMap<String, String>) -> Result<String, String> {
    let mut lines: Vec<&str> = text.lines().collect();
    let mut written: BTreeMap<usize, &str> = BTreeMap::new();
    for (number, line) in replacements {
        let index = number
            .parse::<usize>()
            .ok()
            .and_then(|number| number.checked_sub(1))
            .filter(|index| *index < lines.len())
            .ok_or_else(|| format!("line.{number}: not a line number in 1..={}", lines.len()))?;
        if let Some(earlier) = written.insert(index, number) {
            return Err(format!(
                "line.{earlier} and line.{number}: both name line {}; write it once",
                index + 1
            ));
        }
        if line.contains('\n') {
            return Err(format!("line.{number}: write one line (no newline)"));
        }
        lines[index] = line;
    }
    let mut replaced = String::new();
    for line in lines {
        replaced.push_str(line);
        replaced.push('\n');
    }
    Ok(replaced)
}

fn step(raw: RawStep) -> Result<Step, String> {
    let after_ms = raw.after.unwrap_or(DEFAULT_AFTER_MS);
    let mut actions = Vec::new();
    if let Some(keys) = raw.keys {
        let keys = keys_of(keys)?;
        let repeat = raw.repeat.unwrap_or(1);
        if repeat == 0 {
            return Err("`repeat` must be 1 or more".to_string());
        }
        actions.push(Step::Keys {
            keys,
            repeat,
            after_ms,
        });
    } else if raw.repeat.is_some() {
        return Err("`repeat` goes with `keys`".to_string());
    }
    typing(raw.text, raw.preedit, raw.commit, after_ms, &mut actions)?;
    pressing(
        Pressing {
            click: raw.click,
            button: raw.button,
            clicks: raw.clicks,
            drag: raw.drag,
            to: raw.to,
        },
        after_ms,
        &mut actions,
    )?;
    if let Some(change) = raw.window {
        actions.push(Step::Window { change, after_ms });
    }
    if let Some(at) = raw.move_to {
        actions.push(Step::Move { at, after_ms });
    }
    if let Some(ms) = raw.wait {
        actions.push(Step::Wait(ms));
    }
    if let Some(name) = raw.shot {
        if name.is_empty()
            || !name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        {
            return Err(format!("shot name must be [A-Za-z0-9_-]+: {name:?}"));
        }
        actions.push(Step::Shot(name));
    }
    if let Some(text) = raw.log {
        actions.push(Step::Log(text));
    }
    if let Some(text) = raw.no_log {
        actions.push(Step::NoLog(text));
    }
    if let Some(text) = raw.wait_log {
        let count = raw.count.unwrap_or(1);
        if count == 0 {
            return Err("`count` must be 1 or more".to_string());
        }
        actions.push(Step::WaitLog {
            text,
            count,
            timeout_ms: raw.timeout.unwrap_or(DEFAULT_WAIT_LOG_MS),
        });
    } else if raw.timeout.is_some() {
        return Err("`timeout` goes with `wait_log`".to_string());
    } else if raw.count.is_some() {
        return Err("`count` goes with `wait_log`".to_string());
    }
    if let Some(text) = raw.allow_log {
        if text.is_empty() {
            return Err(
                "`allow_log` must not be empty (it would allow every ERROR line)".to_string(),
            );
        }
        actions.push(Step::AllowLog(text));
    }
    if let Some(size) = raw.resize {
        check_size("resize", size)?;
        actions.push(Step::Resize { size, after_ms });
    }
    if let Some([from, to]) = raw.copy {
        check_home_path(&from)?;
        check_home_path(&to)?;
        actions.push(Step::Copy { from, to, after_ms });
    }
    wheeling(
        [
            (Axis::Vertical, raw.wheel),
            (Axis::Sideways, raw.wheel_sideways),
        ],
        raw.at,
        after_ms,
        &mut actions,
    )?;
    only_action(actions, raw.after.is_some())
}

/// ホイールを回す動作（`wheel`・`wheel_sideways`。添える `at` はどちらにも効く）を `actions` に足す
fn wheeling(
    wheels: [(Axis, Option<i32>); 2],
    at: Option<[f64; 2]>,
    after_ms: u64,
    actions: &mut Vec<Step>,
) -> Result<(), String> {
    let mut turned = false;
    for (axis, notches) in wheels {
        if let Some(notches) = notches {
            if notches == 0 {
                return Err(format!("`{}` must not be 0", axis.name()));
            }
            turned = true;
            actions.push(Step::Wheel {
                notches,
                axis,
                at,
                after_ms,
            });
        }
    }
    if at.is_some() && !turned {
        return Err("`at` goes with `wheel` or `wheel_sideways`".to_string());
    }
    Ok(())
}

/// ボタンを押す動作の項目（`click` と、添える `button`・`clicks`。`drag` と、添える `to`）
struct Pressing {
    click: Option<RawClick>,
    button: Option<Button>,
    clicks: Option<usize>,
    drag: Option<RawClick>,
    to: Option<RawClick>,
}

/// ボタンを押す動作（`click`・`drag`）を `actions` に足す。添える項目だけを書いたものは書き間違い
fn pressing(raw: Pressing, after_ms: u64, actions: &mut Vec<Step>) -> Result<(), String> {
    if let Some(click) = raw.click {
        let clicks = raw.clicks.unwrap_or(1);
        if clicks == 0 {
            return Err("`clicks` must be 1 or more".to_string());
        }
        actions.push(Step::Click {
            target: target_of("click", click)?,
            button: raw.button.unwrap_or(Button::Left),
            clicks,
            after_ms,
        });
    } else if raw.button.is_some() {
        return Err("`button` goes with `click`".to_string());
    } else if raw.clicks.is_some() {
        return Err("`clicks` goes with `click`".to_string());
    }
    match (raw.drag, raw.to) {
        (Some(from), Some(to)) => actions.push(Step::Drag {
            from: target_of("drag", from)?,
            to: target_of("to", to)?,
            after_ms,
        }),
        (Some(_), None) => {
            return Err("`drag` needs `to` (the place to release the button)".to_string());
        }
        (None, Some(_)) => return Err("`to` goes with `drag`".to_string()),
        (None, None) => {}
    }
    Ok(())
}

/// 文字を入れる動作（`text`・`preedit`・`commit`）を `actions` に足す。`text` と `commit` の空の文字は書き間違い
/// （`preedit` の空は変換をやめる）
fn typing(
    text: Option<String>,
    preedit: Option<String>,
    commit: Option<String>,
    after_ms: u64,
    actions: &mut Vec<Step>,
) -> Result<(), String> {
    if let Some(text) = text {
        let text = TypedText::new(text).ok_or("`text` must not be empty")?;
        actions.push(Step::Text { text, after_ms });
    }
    if let Some(text) = preedit {
        actions.push(Step::Preedit { text, after_ms });
    }
    if let Some(text) = commit {
        let text = TypedText::new(text).ok_or("`commit` must not be empty")?;
        actions.push(Step::Commit { text, after_ms });
    }
    Ok(())
}

/// 手順の動作がちょうど 1 つで、`after` を書いたならそれが待ちのある動作であること
fn only_action(mut actions: Vec<Step>, after_written: bool) -> Result<Step, String> {
    if after_written
        && !actions.iter().any(|action| {
            matches!(
                action,
                Step::Keys { .. }
                    | Step::Text { .. }
                    | Step::Preedit { .. }
                    | Step::Commit { .. }
                    | Step::Click { .. }
                    | Step::Drag { .. }
                    | Step::Move { .. }
                    | Step::Wheel { .. }
                    | Step::Window { .. }
                    | Step::Resize { .. }
                    | Step::Copy { .. }
            )
        })
    {
        return Err(
            "`after` goes with `keys`, `text`, `preedit`, `commit`, `click`, `drag`, `move`, `wheel`, \
             `wheel_sideways`, `window`, `resize` or `copy`"
                .to_string(),
        );
    }
    match actions.len() {
        1 => Ok(actions.remove(0)),
        0 => Err(
            "write one of keys, text, preedit, commit, click, drag, move, wheel, wheel_sideways, \
             window, wait, shot, log, no_log, wait_log, allow_log, resize, copy"
                .to_string(),
        ),
        _ => Err("write only one action per step".to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 場面に書いた中身（`text`・`lines`）のファイルの中身（`source`・`fifo` なら空）
    fn text_of(file: &File) -> &str {
        match &file.content {
            FileContent::Text(text) => text,
            FileContent::Source(_) | FileContent::Fifo => "",
        }
    }

    const EXAMPLE: &str = r##"
about = "カーソルが下にあるとき、基本のキーの一覧が上の端に見える"
size = [1024, 600]
open = ["sample.txt"]
config = '''
[log]
level = "debug"
'''

[[file]]
name = "sample.txt"
lines = 3

[[file]]
name = "dir/note.md"
text = "# note\n"
read_only = true

[[step]]
keys = "G"

[[step]]
keys = "<Space>?"
after = 800

[[step]]
shot = "overview"

[[step]]
log = "key_guide.band_placed at=Top"

[[step]]
wait_log = "find_bar.opened"
timeout = 2000

[[step]]
click = "status-bar.read-only"
button = "right"

[[step]]
move = [1, 2]

[[step]]
wait = 100

[[step]]
resize = [400, 600]
"##;

    #[test]
    fn reads_every_kind_of_item() {
        let scene = parse(EXAMPLE).unwrap();
        assert_eq!(scene.size, [1024, 600]);
        assert_eq!(scene.open, ["sample.txt"]);
        assert_eq!(scene.config.as_deref(), Some("[log]\nlevel = \"debug\"\n"));
        assert_eq!(scene.log_level, "debug");
        assert_eq!(scene.files.len(), 2);
        assert_eq!(text_of(&scene.files[0]).lines().count(), 3);
        assert!(!scene.files[0].read_only);
        assert_eq!(scene.files[1].name, "dir/note.md");
        assert!(scene.files[1].read_only);
        assert_eq!(scene.steps.len(), 9);
        assert!(matches!(
            &scene.steps[0],
            Step::Keys {
                after_ms: DEFAULT_AFTER_MS,
                ..
            }
        ));
        assert!(matches!(&scene.steps[1], Step::Keys { after_ms: 800, .. }));
        assert_eq!(scene.steps[2], Step::Shot("overview".to_string()));
        assert_eq!(
            scene.steps[3],
            Step::Log("key_guide.band_placed at=Top".to_string())
        );
        assert_eq!(
            scene.steps[4],
            Step::WaitLog {
                text: "find_bar.opened".to_string(),
                count: 1,
                timeout_ms: 2000
            }
        );
        assert_eq!(
            scene.steps[5],
            Step::Click {
                target: Target::Named("status-bar.read-only".to_string()),
                button: Button::Right,
                clicks: 1,
                after_ms: DEFAULT_AFTER_MS
            }
        );
        assert_eq!(scene.steps[7], Step::Wait(100));
    }

    #[test]
    fn fills_defaults() {
        let scene = parse("about = \"x\"").unwrap();
        assert_eq!(scene.size, DEFAULT_SIZE);
        assert_eq!(scene.config, None);
        assert_eq!(scene.first_run, None);
        assert_eq!(scene.log_level, DEFAULT_LOG_LEVEL);
        assert_eq!(scene.never_log, Vec::<String>::new());
        assert_eq!(scene.never_kept, Vec::<String>::new());
        assert_eq!(scene.masks, []);
        assert_eq!(scene.allow_overflow, Vec::<String>::new());
        assert_eq!(scene.os, Os::ALL);
        assert!(scene.runs_on(Os::Linux) && scene.runs_on(Os::Mac));
        assert_eq!(scene.timeout_secs, DEFAULT_TIMEOUT_SECS);
        assert_eq!(scene.startup_wait_ms, DEFAULT_STARTUP_WAIT_MS);
        assert!(scene.files.is_empty() && scene.steps.is_empty() && scene.open.is_empty());
        assert_eq!(scene.syntaxes, []);
    }

    #[test]
    fn rejects_typos_and_ambiguous_steps() {
        // 知らない項目（綴りの間違い）
        assert!(parse("about = \"x\"\nsiz = [1, 2]").is_err());
        assert!(parse("about = \"x\"\n[[step]]\nkey = \"G\"").is_err());
        // about がない
        assert!(parse("size = [1, 2]").is_err());
        // 初めての起動は、設定ファイルと一緒に書けない・言語の名前が要る
        assert_eq!(
            parse("about = \"x\"\nfirst_run = \"ja-JP\"")
                .unwrap()
                .first_run
                .as_deref(),
            Some("ja-JP")
        );
        assert!(parse("about = \"x\"\nfirst_run = \"ja-JP\"\nconfig = \"\"").is_err());
        assert!(parse("about = \"x\"\nfirst_run = \"\"").is_err());
        // 1 つの手順に動作が 2 つ・0 こ
        let two = parse("about = \"x\"\n[[step]]\nkeys = \"G\"\nshot = \"a\"").unwrap_err();
        assert!(two.contains("step 1"), "{two}");
        assert!(parse("about = \"x\"\n[[step]]\nafter = 3").is_err());
        // 添える項目の場所の間違い
        assert!(parse("about = \"x\"\n[[step]]\nshot = \"a\"\nafter = 3").is_err());
        assert!(parse("about = \"x\"\n[[step]]\nkeys = \"a\"\ntimeout = 3").is_err());
        assert!(parse("about = \"x\"\n[[step]]\nkeys = \"a\"\nbutton = \"left\"").is_err());
        // 絵の名前はファイル名に使える文字だけ
        assert!(parse("about = \"x\"\n[[step]]\nshot = \"a b\"").is_err());
        // キーの書き方の間違いは、読み取りの時点で分かる
        assert!(parse("about = \"x\"\n[[step]]\nkeys = \"<Spcae>\"").is_err());
    }

    #[test]
    fn rejects_bad_files() {
        let both = "about = \"x\"\n[[file]]\nname = \"a\"\ntext = \"\"\nlines = 1";
        assert!(parse(both).is_err());
        assert!(parse("about = \"x\"\n[[file]]\nname = \"a\"").is_err());
        assert!(parse("about = \"x\"\n[[file]]\nname = \"/etc/a\"\nlines = 1").is_err());
        assert!(parse("about = \"x\"\n[[file]]\nname = \"../a\"\nlines = 1").is_err());
        assert!(parse("about = \"x\"\nsize = [0, 1]").is_err());
        // もうない項目（拡大率は再生器が決める）
        assert!(parse("about = \"x\"\nscale = 2.0").is_err());
    }

    #[test]
    fn numbered_lines_end_with_newlines() {
        assert_eq!(numbered_lines(0), "");
        let text = numbered_lines(200);
        assert_eq!(text.lines().count(), 200);
        assert!(text.starts_with("line 1: "));
        assert!(text.ends_with("line 200: the quick brown fox jumps over the lazy dog\n"));
    }

    #[test]
    fn replaces_numbered_lines() {
        let scene = parse(
            "about = \"x\"\n[[file]]\nname = \"a\"\nlines = 3\nline.1 = \"first\"\nline.3 = \"    x mark\"",
        )
        .unwrap();
        assert_eq!(
            text_of(&scene.files[0]),
            "first\nline 2: the quick brown fox jumps over the lazy dog\n    x mark\n"
        );
    }

    #[test]
    fn rejects_bad_line_replacements() {
        let file = |extra: &str| format!("about = \"x\"\n[[file]]\nname = \"a\"\n{extra}");
        // 行の番号は 1 から `lines` まで
        let zero = parse(&file("lines = 3\nline.0 = \"x\"")).unwrap_err();
        assert!(zero.contains("line.0"), "{zero}");
        assert!(parse(&file("lines = 3\nline.4 = \"x\"")).is_err());
        assert!(parse(&file("lines = 3\nline.a = \"x\"")).is_err());
        // 1 行だけ
        assert!(parse(&file("lines = 3\nline.1 = \"x\\ny\"")).is_err());
        // `text` には添えられない
        let text = parse(&file("text = \"a\\n\"\nline.1 = \"x\"")).unwrap_err();
        assert!(text.contains("`line` goes with `lines`"), "{text}");
    }

    #[test]
    fn rejects_two_names_for_the_same_line() {
        let file =
            |extra: &str| format!("about = \"x\"\n[[file]]\nname = \"a\"\nlines = 30\n{extra}");
        // 頭に 0 を付けても同じ行（黙ってどちらかを使うと、場面の書いた人の思った中身にならない）
        let leading_zero =
            parse(&file("line.20 = \"twenty\"\nline.020 = \"zero twenty\"")).unwrap_err();
        assert!(
            leading_zero.contains("line.020 and line.20") && leading_zero.contains("line 20"),
            "{leading_zero}"
        );
        // `+` の付いた番号（TOML では引用符で書ける）も同じ行
        assert!(parse(&file("line.3 = \"a\"\nline.\"+3\" = \"b\"")).is_err());
        // 違う行なら、いくつ書いてもよい
        let scene = parse(&file("line.2 = \"two\"\nline.20 = \"twenty\"")).unwrap();
        let lines: Vec<&str> = text_of(&scene.files[0]).lines().collect();
        assert_eq!((lines[1], lines[19]), ("two", "twenty"));
    }

    #[test]
    fn reads_repeat_and_wheel() {
        let scene = parse(
            "about = \"x\"\n\
             [[step]]\nkeys = \"<Down>\"\nrepeat = 10\n\
             [[step]]\nwheel = -2\nat = [640, 400]\nafter = 100\n\
             [[step]]\nwheel = 3",
        )
        .unwrap();
        assert!(matches!(&scene.steps[0], Step::Keys { repeat: 10, .. }));
        assert_eq!(scene.steps[0].describe(), "keys \"<Down>\" x10");
        assert_eq!(
            scene.steps[1],
            Step::Wheel {
                notches: -2,
                axis: Axis::Vertical,
                at: Some([640.0, 400.0]),
                after_ms: 100
            }
        );
        assert_eq!(scene.steps[1].describe(), "wheel -2 at [640.0, 400.0]");
        assert_eq!(
            scene.steps[2],
            Step::Wheel {
                notches: 3,
                axis: Axis::Vertical,
                at: None,
                after_ms: DEFAULT_AFTER_MS
            }
        );
        assert_eq!(scene.steps[2].describe(), "wheel 3");
        // 1 回のキーは今までどおりの書き方
        let once = parse("about = \"x\"\n[[step]]\nkeys = \"G\"").unwrap();
        assert_eq!(once.steps[0].describe(), "keys \"G\"");
    }

    #[test]
    fn rejects_bad_repeat_and_wheel() {
        let step = |body: &str| parse(&format!("about = \"x\"\n[[step]]\n{body}"));
        assert!(step("keys = \"j\"\nrepeat = 0").is_err());
        assert!(step("shot = \"a\"\nrepeat = 2").is_err());
        assert!(step("wheel = 0").is_err());
        assert!(step("click = [1, 2]\nat = [1, 2]").is_err());
        assert!(step("wheel = 1\nkeys = \"j\"").is_err());
    }

    /// 手順 `click` の `clicks`（続けて押す回数。2 ならダブルクリック）
    #[test]
    fn reads_clicks_in_a_row() {
        let scene = parse(
            "about = \"x\"\n\
             [[step]]\nclick = { on = \"table\", cell = \"B2\" }\nclicks = 2\n\
             [[step]]\nclick = \"status-bar.mode\"\nclicks = 3\nbutton = \"right\"",
        )
        .unwrap();
        assert_eq!(
            scene.steps[0],
            Step::Click {
                target: Target::Cell("B2".to_string()),
                button: Button::Left,
                clicks: 2,
                after_ms: DEFAULT_AFTER_MS,
            }
        );
        assert_eq!(scene.steps[0].describe(), "click Left table cell B2 x2");
        assert!(matches!(
            &scene.steps[1],
            Step::Click {
                button: Button::Right,
                clicks: 3,
                ..
            }
        ));
        let step = |body: &str| parse(&format!("about = \"x\"\n[[step]]\n{body}"));
        assert!(step("click = \"status-bar.mode\"\nclicks = 0").is_err());
        assert_eq!(
            step("keys = \"j\"\nclicks = 2").unwrap_err(),
            "step 1: `clicks` goes with `click`"
        );
    }

    /// 手順 `drag`（押す所）と `to`（離す所）。書き方はクリックの押す所と同じ
    #[test]
    fn reads_drags() {
        let scene = parse(
            "about = \"x\"\n\
             [[step]]\ndrag = { on = \"editor\", line = 1, column = 3 }\n\
             to = { on = \"editor\", line = 2 }\nafter = 100\n\
             [[step]]\ndrag = \"tab-strip.0\"\nto = \"tab-strip.2\"",
        )
        .unwrap();
        assert_eq!(
            scene.steps[0],
            Step::Drag {
                from: Target::Line { line: 1, column: 3 },
                to: Target::Line { line: 2, column: 1 },
                after_ms: 100,
            }
        );
        assert_eq!(
            scene.steps[0].describe(),
            "drag editor line 1 column 3 to editor line 2"
        );
        assert_eq!(
            scene.steps[1],
            Step::Drag {
                from: Target::Named("tab-strip.0".to_string()),
                to: Target::Named("tab-strip.2".to_string()),
                after_ms: DEFAULT_AFTER_MS,
            }
        );
    }

    #[test]
    fn rejects_bad_drags() {
        let step = |body: &str| parse(&format!("about = \"x\"\n[[step]]\n{body}"));
        assert_eq!(
            step("drag = \"tab-strip.0\"").unwrap_err(),
            "step 1: `drag` needs `to` (the place to release the button)"
        );
        assert_eq!(
            step("click = \"tab-strip.0\"\nto = \"tab-strip.2\"").unwrap_err(),
            "step 1: `to` goes with `drag`"
        );
        // 座標では押せない（離す所も）
        assert!(
            step("drag = [1, 2]\nto = \"tab-strip.2\"")
                .unwrap_err()
                .contains("drag by name")
        );
        assert!(
            step("drag = \"tab-strip.0\"\nto = [1, 2]")
                .unwrap_err()
                .contains("to by name")
        );
        assert!(step("drag = \"tab-strip.0\"\nto = { on = \"editor\", line = 0 }").is_err());
        assert!(step("drag = \"a\"\nto = \"b\"\nbutton = \"right\"").is_err());
    }

    /// 手順 `wheel_sideways`（横のホイール。正は右へ）。`at` も書ける
    #[test]
    fn reads_sideways_wheels() {
        let scene = parse(
            "about = \"x\"\n\
             [[step]]\nwheel_sideways = 2\nat = [640, 16]\n\
             [[step]]\nwheel_sideways = -1",
        )
        .unwrap();
        assert_eq!(
            scene.steps[0],
            Step::Wheel {
                notches: 2,
                axis: Axis::Sideways,
                at: Some([640.0, 16.0]),
                after_ms: DEFAULT_AFTER_MS,
            }
        );
        assert_eq!(
            scene.steps[0].describe(),
            "wheel_sideways 2 at [640.0, 16.0]"
        );
        assert_eq!(scene.steps[1].describe(), "wheel_sideways -1");
        let step = |body: &str| parse(&format!("about = \"x\"\n[[step]]\n{body}"));
        assert_eq!(
            step("wheel_sideways = 0").unwrap_err(),
            "step 1: `wheel_sideways` must not be 0"
        );
        assert_eq!(
            step("wheel = 1\nwheel_sideways = 1").unwrap_err(),
            "step 1: write only one action per step"
        );
    }

    /// 手順 `window`（ウインドウを前から外す・戻す）
    #[test]
    fn reads_window_changes() {
        let scene = parse(
            "about = \"x\"\n\
             [[step]]\nwindow = \"deactivate\"\n\
             [[step]]\nwindow = \"activate\"\nafter = 50",
        )
        .unwrap();
        assert_eq!(
            scene.steps,
            [
                Step::Window {
                    change: WindowChange::Deactivate,
                    after_ms: DEFAULT_AFTER_MS,
                },
                Step::Window {
                    change: WindowChange::Activate,
                    after_ms: 50,
                },
            ]
        );
        assert_eq!(scene.steps[0].describe(), "window deactivate");
        let step = |body: &str| parse(&format!("about = \"x\"\n[[step]]\n{body}"));
        assert!(step("window = \"blur\"").is_err());
    }

    /// 手順 `window` は、ウインドウの今の状態を変えるものだけ（シナリオは前にある状態で始まる）
    #[test]
    fn rejects_window_changes_that_change_nothing() {
        let parse_steps = |steps: &[&str]| {
            let source = steps
                .iter()
                .fold("about = \"x\"\n".to_string(), |source, step| {
                    format!("{source}[[step]]\nwindow = \"{step}\"\n")
                });
            parse(&source).map(|_| ())
        };
        assert!(
            parse_steps(&["activate"])
                .unwrap_err()
                .starts_with("step 1: `window = \"activate\"` but the window is in front")
        );
        assert!(
            parse_steps(&["deactivate", "deactivate"])
                .unwrap_err()
                .starts_with(
                    "step 2: `window = \"deactivate\"` but the window is not in front since step 1"
                )
        );
        assert!(parse_steps(&["deactivate", "activate", "deactivate"]).is_ok());
    }

    #[test]
    fn reads_the_count_of_wait_log() {
        let scene = parse(
            "about = \"x\"\n\
             [[step]]\nwait_log = \"band placed\"\ncount = 2\n\
             [[step]]\nwait_log = \"opened\"",
        )
        .unwrap();
        assert_eq!(
            scene.steps[0],
            Step::WaitLog {
                text: "band placed".to_string(),
                count: 2,
                timeout_ms: DEFAULT_WAIT_LOG_MS
            }
        );
        assert_eq!(
            scene.steps[0].describe(),
            "wait_log \"band placed\" x2 (up to 5000 ms)"
        );
        assert!(matches!(&scene.steps[1], Step::WaitLog { count: 1, .. }));
        // 1 行のときは今までどおりの書き方
        assert_eq!(
            scene.steps[1].describe(),
            "wait_log \"opened\" (up to 5000 ms)"
        );
    }

    #[test]
    fn reads_no_log() {
        let scene = parse("about = \"x\"\n[[step]]\nno_log = \"find_bar.replaced_all\"").unwrap();
        assert_eq!(
            scene.steps[0],
            Step::NoLog("find_bar.replaced_all".to_string())
        );
        assert_eq!(
            scene.steps[0].describe(),
            "no_log \"find_bar.replaced_all\""
        );
        let step = |body: &str| parse(&format!("about = \"x\"\n[[step]]\n{body}"));
        // 待たないので、上限と数は添えられない。ほかの動作と同じ手順にも書けない
        assert!(step("no_log = \"a\"\ntimeout = 100").is_err());
        assert!(step("no_log = \"a\"\ncount = 2").is_err());
        assert!(step("no_log = \"a\"\nlog = \"b\"").is_err());
    }

    #[test]
    fn reads_allow_log() {
        let scene = parse("about = \"x\"\n[[step]]\nallow_log = \"window not found\"").unwrap();
        assert_eq!(
            scene.steps[0],
            Step::AllowLog("window not found".to_string())
        );
        assert_eq!(scene.steps[0].describe(), "allow_log \"window not found\"");
        let step = |body: &str| parse(&format!("about = \"x\"\n[[step]]\n{body}"));
        // 空の文字列はどの行にも含まれるので、ERROR の行を全部許してしまう
        let empty = step("allow_log = \"\"").unwrap_err();
        assert!(empty.contains("must not be empty"), "{empty}");
        // 待たないので、上限・数・待ちは添えられない。ほかの動作と同じ手順にも書けない
        assert!(step("allow_log = \"a\"\ntimeout = 100").is_err());
        assert!(step("allow_log = \"a\"\nafter = 100").is_err());
        assert!(step("allow_log = \"a\"\nkeys = \"j\"").is_err());
    }

    #[test]
    fn reads_never_kept() {
        let scene = parse("about = \"x\"\nnever_kept = [\"ZZSECRET\"]").unwrap();
        assert_eq!(scene.never_kept, ["ZZSECRET"]);
        assert_eq!(scene.never_log, Vec::<String>::new());
        let empty = parse("about = \"x\"\nnever_kept = [\"\"]").unwrap_err();
        assert!(
            empty.contains("`never_kept` must not have an empty text"),
            "{empty}"
        );
        assert!(parse("about = \"x\"\n[[step]]\nnever_kept = [\"a\"]").is_err());
    }

    /// 置き換えは、知っている名前だけを、1 度ずつ書ける
    #[test]
    fn reads_masks() {
        let scene = parse("about = \"x\"\nmask = [\"today\"]").unwrap();
        assert_eq!(scene.masks, [Mask::Today]);
        assert!(parse("about = \"x\"\nmask = [\"now\"]").is_err());
        let twice = parse("about = \"x\"\nmask = [\"today\", \"today\"]").unwrap_err();
        assert!(twice.contains("`mask` has \"today\" twice"), "{twice}");
        assert!(parse("about = \"x\"\n[[step]]\nmask = [\"today\"]").is_err());
    }

    /// 実行する OS は、`os = ["linux"]` のように 1 つ以上を 1 度ずつ書く
    #[test]
    fn reads_the_oses_to_run_on() {
        let scene = parse("about = \"x\"\nos = [\"linux\"]").unwrap();
        assert_eq!(scene.os, [Os::Linux]);
        assert!(scene.runs_on(Os::Linux));
        assert!(!scene.runs_on(Os::Mac));
        let empty = parse("about = \"x\"\nos = []").unwrap_err();
        assert!(empty.contains("`os` needs at least one OS"), "{empty}");
        let twice = parse("about = \"x\"\nos = [\"mac\", \"mac\"]").unwrap_err();
        assert!(twice.contains("`os` has \"mac\" twice"), "{twice}");
        let unknown = parse("about = \"x\"\nos = [\"windows\"]").unwrap_err();
        assert!(unknown.contains("windows"), "{unknown}");
    }

    /// はみ出してよい要素は、`.` でつないだ空でない ID で書く
    #[test]
    fn reads_allow_overflow() {
        let scene =
            parse("about = \"x\"\nallow_overflow = [\"status-bar.status-right\", \"input-#\"]")
                .unwrap();
        assert_eq!(scene.allow_overflow, ["status-bar.status-right", "input-#"]);
        for wrong in ["", "a..b", ".a", "a."] {
            let error = parse(&format!("about = \"x\"\nallow_overflow = [{wrong:?}]")).unwrap_err();
            assert!(
                error.contains("`allow_overflow` needs IDs"),
                "{wrong}: {error}"
            );
        }
    }

    #[test]
    fn reads_kept() {
        let scene = parse(
            "about = \"x\"\nkept = [{ mark = \"draft.txt\", files = [\"session\", \"recent.json\"] }]",
        )
        .unwrap();
        assert_eq!(
            scene.kept,
            [Kept {
                mark: "draft.txt".to_string(),
                files: vec!["session".to_string(), "recent.json".to_string()],
            }]
        );
        assert_eq!(scene.never_kept, Vec::<String>::new());
        for wrong in [
            "kept = [{ mark = \"\", files = [\"session\"] }]",
            "kept = [{ mark = \"a\", files = [] }]",
            "kept = [{ mark = \"a\", files = [\"\"] }]",
        ] {
            let error = parse(&format!("about = \"x\"\n{wrong}")).unwrap_err();
            assert!(error.contains("`kept` needs a mark"), "{wrong}: {error}");
        }
        assert!(parse("about = \"x\"\nkept = [{ mark = \"a\" }]").is_err());
        assert!(
            parse("about = \"x\"\nkept = [{ mark = \"a\", files = [\"b\"], other = 1 }]").is_err()
        );
    }

    #[test]
    fn reads_never_log() {
        let scene =
            parse("about = \"x\"\nnever_log = [\"ZZCANARY\", \"other\"]\n[[step]]\nkeys = \"j\"")
                .unwrap();
        assert_eq!(scene.never_log, ["ZZCANARY", "other"]);
        // 手順ではない
        assert_eq!(scene.steps.len(), 1);
        // 空の文字列はどの行にも含まれるので、どの場面も落ちてしまう
        let empty = parse("about = \"x\"\nnever_log = [\"ZZCANARY\", \"\"]").unwrap_err();
        assert!(
            empty.contains("`never_log` must not have an empty text"),
            "{empty}"
        );
        // 文字列の並びで書く
        assert!(parse("about = \"x\"\nnever_log = \"ZZCANARY\"").is_err());
        // 手順の中には書けない
        assert!(parse("about = \"x\"\n[[step]]\nnever_log = [\"a\"]").is_err());
    }

    #[test]
    fn rejects_bad_counts() {
        let step = |body: &str| parse(&format!("about = \"x\"\n[[step]]\n{body}"));
        let zero = step("wait_log = \"a\"\ncount = 0").unwrap_err();
        assert!(zero.contains("`count` must be 1 or more"), "{zero}");
        // `wait_log` のほか（`log` も）には添えられない
        let on_log = step("log = \"a\"\ncount = 2").unwrap_err();
        assert!(on_log.contains("`count` goes with `wait_log`"), "{on_log}");
        assert!(step("keys = \"d\"\ncount = 2").is_err());
    }

    #[test]
    fn reads_keys_per_os() {
        let scene = parse(
            "about = \"x\"\n\
             [[step]]\nkeys = \"G<C-o>\"\n\
             [[step]]\nkeys.linux = \"<C-h>\"\nkeys.mac = \"<D-A-f>\"\n\
             [[step]]\nkeys = { mac = \"<D-s>\" }",
        )
        .unwrap();
        let keys = |index: usize| {
            match &scene.steps[index] {
                Step::Keys { keys, .. } => Some(keys.clone()),
                _ => None,
            }
            .unwrap()
        };
        // どの OS でも同じ
        assert_eq!(
            keys(0).for_os(Os::Linux).unwrap(),
            keys(0).for_os(Os::Mac).unwrap()
        );
        assert_eq!(scene.steps[0].describe(), "keys \"G<C-o>\"");
        // OS ごと（`D` は Cmd）
        assert_eq!(keys(1).for_os(Os::Linux).unwrap().source, "<C-h>");
        let mac = keys(1).for_os(Os::Mac).unwrap().clone();
        assert_eq!(mac.source, "<D-A-f>");
        assert_eq!(mac.keys, crate::keys::parse("<D-A-f>").unwrap());
        assert_eq!(
            scene.steps[1].describe(),
            "keys linux=\"<C-h>\" mac=\"<D-A-f>\""
        );
        // 片方しかなければ、もう片方の OS では失敗（黙って飛ばさない）
        let missing = keys(2).for_os(Os::Linux).unwrap_err();
        assert!(missing.contains("keys.linux"), "{missing}");
        assert_eq!(keys(2).for_os(Os::Mac).unwrap().source, "<D-s>");
    }

    #[test]
    fn reads_click_targets() {
        let scene = parse(
            "about = \"x\"\n\
             [[step]]\nclick = \"status-bar.read-only\"\n\
             [[step]]\nclick = { on = \"editor\", line = 30 }\n\
             [[step]]\nclick = { on = \"table\", cell = \"b3\" }\nbutton = \"right\"",
        )
        .unwrap();
        let targets: Vec<_> = scene
            .steps
            .iter()
            .filter_map(|step| match step {
                Step::Click { target, .. } => Some(target.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(
            targets,
            [
                Target::Named("status-bar.read-only".to_string()),
                Target::Line {
                    line: 30,
                    column: 1
                },
                Target::Cell("B3".to_string()),
            ]
        );
        assert_eq!(
            scene.steps[0].describe(),
            "click Left \"status-bar.read-only\""
        );
        assert_eq!(scene.steps[1].describe(), "click Left editor line 30");
        assert_eq!(scene.steps[2].describe(), "click Right table cell B3");
    }

    #[test]
    fn rejects_bad_click_targets() {
        let step = |body: &str| parse(&format!("about = \"x\"\n[[step]]\nclick = {body}"));
        // 名前は kebab-case の語を `.` で区切る
        for name in [
            "StatusBar",
            "status_bar",
            "status-bar.",
            ".a",
            "a..b",
            "a--b",
            "",
        ] {
            assert!(step(&format!("{name:?}")).is_err(), "{name}");
        }
        assert!(step("\"find-bar.replace-all\"").is_ok());
        // 座標では押せない（配置が OS やフォントで違うと外れる）
        let position = step("[1, 2]").unwrap_err();
        assert!(position.contains("click by name"), "{position}");
        // 行は 1 から、セルは英字と 0 で始まらない数字
        assert!(step("{ on = \"editor\", line = 0 }").is_err());
        assert!(step("{ on = \"table\", cell = \"B0\" }").is_err());
        assert!(step("{ on = \"table\", cell = \"3B\" }").is_err());
        assert!(step("{ on = \"table\", cell = \"B\" }").is_err());
        // コンポーネントと添え字の組み合わせ・知らない項目
        assert!(step("{ on = \"table\", line = 3 }").is_err());
        assert!(step("{ on = \"editor\", cell = \"B3\" }").is_err());
        assert!(step("{ on = \"status-bar\" }").is_err());
        // 桁は本文の行だけ。1 から数える
        assert!(step("{ on = \"editor\", column = 2 }").is_err());
        assert!(step("{ on = \"editor\", line = 3, column = 0 }").is_err());
        assert!(step("{ on = \"table\", cell = \"B3\", column = 2 }").is_err());
    }

    #[test]
    fn reads_resize_and_copy() {
        let scene = parse(
            "about = \"x\"\n\
             [[step]]\nresize = [400, 600]\nafter = 800\n\
             [[step]]\ncopy = [\"work/changed.txt\", \"work/sample.txt\"]",
        )
        .unwrap();
        assert_eq!(
            scene.steps[0],
            Step::Resize {
                size: [400, 600],
                after_ms: 800
            }
        );
        assert_eq!(
            scene.steps[1],
            Step::Copy {
                from: "work/changed.txt".to_string(),
                to: "work/sample.txt".to_string(),
                after_ms: DEFAULT_AFTER_MS
            }
        );
        let step = |body: &str| parse(&format!("about = \"x\"\n[[step]]\n{body}"));
        assert!(step("resize = [0, 600]").is_err());
        assert!(step("resize = [4097, 600]").is_err());
        assert!(step("resize = [4096, 600]").is_ok());
        assert!(step("copy = [\"\", \"a\"]").is_err());
        assert!(step("copy = [\".\", \"a\"]").is_err());
        assert!(step("copy = [\"./a\", \"b\"]").is_ok());
        assert!(step("copy = [\"/etc/passwd\", \"a\"]").is_err());
        assert!(step("copy = [\"a\", \"../a\"]").is_err());
        assert!(step("copy = [\"a\"]").is_err());
    }

    #[test]
    fn rejects_bad_keys_per_os() {
        let step = |body: &str| parse(&format!("about = \"x\"\n[[step]]\n{body}"));
        // 知らない OS の名前・空の表
        assert!(step("keys.windows = \"<C-s>\"").is_err());
        assert!(step("keys = {}").is_err());
        // OS ごとのキーも読み取りの時点で確かめる
        let typo = step("keys.linux = \"<C-h>\"\nkeys.mac = \"<Spcae>\"").unwrap_err();
        assert!(typo.contains("step 1"), "{typo}");
    }

    #[test]
    fn reads_text_steps() {
        let scene = parse(
            "about = \"x\"\n\
             [[step]]\ntext = \"日本語\"\n\
             [[step]]\ntext = \"a\\\"b\\n\"\nafter = 50",
        )
        .unwrap();
        assert_eq!(
            scene.steps[0],
            Step::Text {
                text: TypedText::new("日本語".to_string()).unwrap(),
                after_ms: DEFAULT_AFTER_MS
            }
        );
        assert_eq!(scene.steps[0].describe(), "text \"日本語\"");
        assert!(matches!(
            &scene.steps[1],
            Step::Text { text, after_ms: 50 } if text.as_str() == "a\"b\n"
        ));
        let step = |body: &str| parse(&format!("about = \"x\"\n[[step]]\n{body}"));
        // 空の文字は書き間違い。ほかの動作と同じ手順には書けない・`repeat` は添えられない
        let empty = step("text = \"\"").unwrap_err();
        assert!(empty.contains("`text` must not be empty"), "{empty}");
        assert!(step("text = \"a\"\nkeys = \"j\"").is_err());
        assert!(step("text = \"a\"\nrepeat = 2").is_err());
    }

    #[test]
    fn reads_preedit_and_commit_steps() {
        let scene = parse(
            "about = \"x\"\n\
             [[step]]\npreedit = \"へんかん\"\n\
             [[step]]\nshot = \"composing\"\n\
             [[step]]\ncommit = \"変換\"\nafter = 50\n\
             [[step]]\npreedit = \"\"",
        )
        .unwrap();
        assert_eq!(
            scene.steps[0],
            Step::Preedit {
                text: "へんかん".to_string(),
                after_ms: DEFAULT_AFTER_MS
            }
        );
        assert_eq!(scene.steps[0].describe(), "preedit \"へんかん\"");
        assert!(matches!(
            &scene.steps[2],
            Step::Commit { text, after_ms: 50 } if text.as_str() == "変換"
        ));
        assert_eq!(scene.steps[2].describe(), "commit \"変換\"");
        // 空の変換の途中の文字は、変換をやめる
        assert_eq!(scene.steps[3].describe(), "preedit \"\" (cancel)");
        let step = |body: &str| parse(&format!("about = \"x\"\n[[step]]\n{body}"));
        // 空の確定は書き間違い。ほかの動作と同じ手順には書けない
        let empty = step("commit = \"\"").unwrap_err();
        assert!(empty.contains("`commit` must not be empty"), "{empty}");
        assert!(step("preedit = \"a\"\ncommit = \"b\"").is_err());
        assert!(step("commit = \"a\"\nkeys = \"j\"").is_err());
        assert!(step("preedit = \"a\"\nrepeat = 2").is_err());
    }

    /// 変換の途中の手順の並びを読んだ結果
    enum Order {
        /// 読める
        Passes,
        /// 断る（失敗の文の頭）
        Rejects(&'static str),
    }

    /// 手順を並べた場面を読み、`order` のとおりかを確かめる
    fn check_order(steps: &[&str], order: &Order) {
        let source = steps
            .iter()
            .fold("about = \"x\"\n".to_string(), |source, step| {
                format!("{source}[[step]]\n{step}\n")
            });
        let result = parse(&source).map(|_| ());
        match order {
            Order::Passes => assert!(result.is_ok(), "{result:?}\n{source}"),
            Order::Rejects(head) => assert!(
                result.as_ref().is_err_and(|error| error.starts_with(head)),
                "{result:?}\n{source}"
            ),
        }
    }

    /// 変換の途中（空でない `preedit` のあと、`commit` か空の `preedit` の前）の並びを、並びごとの `#[test]` にする
    macro_rules! composing_orders {
        ($($name:ident: [$($step:literal),* $(,)?] => $order:expr;)*) => {
            $(
                #[test]
                fn $name() {
                    check_order(&[$($step),*], &$order);
                }
            )*
        };
    }

    composing_orders! {
        keys_while_composing_are_rejected: ["preedit = \"か\"", "keys = \"<CR>\""]
            => Order::Rejects("step 2: `keys` cannot come while composing (after the `preedit` of step 1)");
        keys_per_os_while_composing_are_rejected:
            ["preedit = \"か\"", "keys.linux = \"<C-w>\"\nkeys.mac = \"<D-w>\""]
            => Order::Rejects("step 2: `keys` cannot come while composing (after the `preedit` of step 1)");
        a_click_while_composing_is_rejected:
            ["keys = \"i\"", "preedit = \"か\"", "click = \"status-bar.mode\""]
            => Order::Rejects("step 3: `click` cannot come while composing (after the `preedit` of step 2)");
        keys_after_changing_the_preedit_are_rejected:
            ["preedit = \"か\"", "preedit = \"かん\"", "keys = \"<Esc>\""]
            => Order::Rejects("step 3: `keys` cannot come while composing (after the `preedit` of step 1)");
        keys_after_watching_while_composing_are_rejected:
            ["preedit = \"か\"", "shot = \"composing\"", "wait = 100", "keys = \"y\""]
            => Order::Rejects("step 4: `keys` cannot come while composing (after the `preedit` of step 1)");
        text_while_composing_is_rejected: ["preedit = \"か\"", "text = \"火\""]
            => Order::Rejects("step 2: `text` cannot come while composing (after the `preedit` of step 1)");
        a_move_while_composing_is_rejected: ["preedit = \"か\"", "move = [1, 2]"]
            => Order::Rejects("step 2: `move` cannot come while composing (after the `preedit` of step 1)");
        a_wheel_while_composing_is_rejected: ["preedit = \"か\"", "wheel = 3"]
            => Order::Rejects("step 2: `wheel` cannot come while composing (after the `preedit` of step 1)");
        a_sideways_wheel_while_composing_is_rejected: ["preedit = \"か\"", "wheel_sideways = 1"]
            => Order::Rejects("step 2: `wheel_sideways` cannot come while composing (after the `preedit` of step 1)");
        a_drag_while_composing_is_rejected:
            ["preedit = \"か\"", "drag = \"tab-strip.0\"\nto = \"tab-strip.1\""]
            => Order::Rejects("step 2: `drag` cannot come while composing (after the `preedit` of step 1)");
        a_window_change_while_composing_is_rejected: ["preedit = \"か\"", "window = \"deactivate\""]
            => Order::Rejects("step 2: `window` cannot come while composing (after the `preedit` of step 1)");
        a_resize_while_composing_is_rejected: ["preedit = \"か\"", "resize = [400, 600]"]
            => Order::Rejects("step 2: `resize` cannot come while composing (after the `preedit` of step 1)");
        a_copy_while_composing_is_rejected:
            ["preedit = \"か\"", "copy = [\"work/changed.txt\", \"work/sample.txt\"]"]
            => Order::Rejects("step 2: `copy` cannot come while composing (after the `preedit` of step 1)");
        allowing_errors_while_composing_passes:
            ["preedit = \"か\"", "allow_log = \"window not found\"", "commit = \"火\""]
            => Order::Passes;
        keys_after_a_commit_pass: ["preedit = \"か\"", "commit = \"火\"", "keys = \"<CR>\""]
            => Order::Passes;
        keys_after_cancelling_pass: ["preedit = \"か\"", "preedit = \"\"", "keys = \"<Esc>\""]
            => Order::Passes;
        a_click_after_a_commit_passes:
            ["preedit = \"か\"", "commit = \"火\"", "click = \"status-bar.mode\""]
            => Order::Passes;
        keys_before_composing_pass: ["keys = \"i\"", "preedit = \"か\"", "commit = \"火\""]
            => Order::Passes;
        watching_while_composing_passes: [
            "preedit = \"か\"",
            "shot = \"composing\"",
            "log = \"input.\"",
            "no_log = \"find_bar.replaced_one\"",
            "wait_log = \"input.\"",
            "wait = 100",
            "commit = \"火\"",
        ] => Order::Passes;
        a_scene_may_end_while_composing: ["keys = \"i\"", "preedit = \"か\"", "shot = \"composing\""]
            => Order::Passes;
        an_empty_preedit_without_composing_ends_nothing:
            ["preedit = \"\"", "keys = \"i\"", "preedit = \"か\"", "commit = \"火\"", "keys = \"<Esc>\""]
            => Order::Passes;
    }

    /// 入れる文字は利用者の文字なので、`Debug` には長さだけを出す
    #[test]
    fn typed_text_debug_shows_only_the_length() {
        let text = TypedText::new("秘密".to_string()).unwrap();
        assert_eq!(format!("{text:?}"), "<6 bytes>");
        let step = Step::Text {
            text,
            after_ms: 300,
        };
        assert!(!format!("{step:?}").contains("秘密"));
        assert_eq!(TypedText::new(String::new()), None);
    }

    #[test]
    fn reads_click_columns() {
        let scene = parse(
            "about = \"x\"\n\
             [[step]]\nclick = { on = \"editor\", line = 2, column = 5 }\n\
             [[step]]\nclick = { on = \"editor\", line = 2, column = 1 }",
        )
        .unwrap();
        assert!(matches!(
            &scene.steps[0],
            Step::Click {
                target: Target::Line { line: 2, column: 5 },
                ..
            }
        ));
        assert_eq!(
            scene.steps[0].describe(),
            "click Left editor line 2 column 5"
        );
        // 1 桁目は書かないのと同じ
        assert!(matches!(
            &scene.steps[1],
            Step::Click {
                target: Target::Line { line: 2, column: 1 },
                ..
            }
        ));
        assert_eq!(scene.steps[1].describe(), "click Left editor line 2");
    }

    #[test]
    fn reads_file_sources() {
        let scene = parse(
            "about = \"x\"\n\
             [[file]]\nname = \"note.md\"\nsource = \"files/note.md\"\nread_only = true\n\
             [[file]]\nname = \"b.txt\"\nsource = \"./b.txt\"",
        )
        .unwrap();
        assert_eq!(
            scene.files[0],
            File {
                name: "note.md".to_string(),
                content: FileContent::Source("files/note.md".to_string()),
                read_only: true,
            }
        );
        assert_eq!(
            scene.files[1].content,
            FileContent::Source("./b.txt".to_string())
        );
        let file = |extra: &str| parse(&format!("about = \"x\"\n[[file]]\nname = \"a\"\n{extra}"));
        // 場面のフォルダの外は指せない
        for outside in ["../a.txt", "files/../../a.txt", "/etc/passwd", "", "."] {
            let error = file(&format!("source = {outside:?}")).unwrap_err();
            assert!(
                error.contains("relative to the scene's folder"),
                "{outside}: {error}"
            );
        }
        // `text`・`lines` とは並べられない。`line.N` は `lines` だけ
        assert!(file("source = \"a\"\ntext = \"b\"").is_err());
        assert!(file("source = \"a\"\nlines = 3").is_err());
        let line = file("source = \"a\"\nline.1 = \"x\"").unwrap_err();
        assert!(line.contains("`line` goes with `lines`"), "{line}");
    }

    /// `fifo = true` は名前付きパイプ。中身と `read_only` は並べられない
    #[test]
    fn reads_fifo_files() {
        let scene = parse("about = \"x\"\n[[file]]\nname = \"stuck.txt\"\nfifo = true").unwrap();
        assert_eq!(
            scene.files[0],
            File {
                name: "stuck.txt".to_string(),
                content: FileContent::Fifo,
                read_only: false,
            }
        );
        let file = |extra: &str| {
            parse(&format!(
                "about = \"x\"\n[[file]]\nname = \"a\"\nfifo = true\n{extra}"
            ))
        };
        for extra in [
            "text = \"b\"",
            "lines = 3",
            "line.1 = \"x\"",
            "source = \"a\"",
            "read_only = true",
        ] {
            let error = file(extra).unwrap_err();
            assert!(error.contains("`fifo` goes alone"), "{extra}: {error}");
        }
        // `fifo = false` は書かないのと同じ（中身を書く）
        assert_eq!(
            parse("about = \"x\"\n[[file]]\nname = \"a\"\nfifo = false\ntext = \"b\"")
                .unwrap()
                .files[0]
                .content,
            FileContent::Text("b".to_string())
        );
    }

    /// 言語の定義ファイルは、名前と中身を書いた順に持つ
    #[test]
    fn reads_syntax_files() {
        let scene = parse(
            "about = \"x\"\n\
             [[syntax]]\nname = \"sample.toml\"\ntext = '''\nname = \"Sample\"\nextensions = [\"smp\"]\n'''\n\
             [[syntax]]\nname = \"a.b.toml\"\ntext = \"\"",
        )
        .unwrap();
        assert_eq!(
            scene.syntaxes,
            [
                SyntaxFile {
                    name: "sample.toml".to_string(),
                    text: "name = \"Sample\"\nextensions = [\"smp\"]\n".to_string(),
                },
                SyntaxFile {
                    name: "a.b.toml".to_string(),
                    text: String::new(),
                },
            ]
        );
        assert_eq!(scene.files, []);
    }

    /// 名前は `syntax/` にじかに置く `.toml` のファイル名だけ。同じ名前を 2 度は書けない。中身はなくてはならない
    #[test]
    fn rejects_bad_syntax_files() {
        let syntax = |body: &str| parse(&format!("about = \"x\"\n[[syntax]]\n{body}"));
        for name in [
            "sample.txt",
            "sample",
            ".toml",
            "",
            "dir/sample.toml",
            "../sample.toml",
            "/sample.toml",
            "sample.toml/",
        ] {
            let error = syntax(&format!("name = {name:?}\ntext = \"\"")).unwrap_err();
            assert!(error.contains("ending in `.toml`"), "{name}: {error}");
        }
        assert!(syntax("name = \"a.toml\"").is_err());
        assert!(syntax("text = \"\"").is_err());
        assert!(syntax("name = \"a.toml\"\ntext = \"\"\nsource = \"a.toml\"").is_err());
        let twice = parse(
            "about = \"x\"\n\
             [[syntax]]\nname = \"a.toml\"\ntext = \"\"\n\
             [[syntax]]\nname = \"a.toml\"\ntext = \"name = 'A'\"",
        )
        .unwrap_err();
        assert!(twice.contains("written twice"), "{twice}");
    }

    #[test]
    fn new_scene_has_the_defaults_of_a_written_scene() {
        assert_eq!(Scene::new("x".to_string()), parse("about = \"x\"").unwrap());
    }

    #[test]
    fn shot_files_are_numbered_by_step() {
        assert_eq!(shot_file_name(3, "overview"), "03-overview.png");
        assert_eq!(shot_file_name(12, "a"), "12-a.png");
    }
}
