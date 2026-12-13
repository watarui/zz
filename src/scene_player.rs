//! 場面（`scenes/<名前>.toml`）を、ウインドウを出さずに zz のプロセスの中で流し、絵を撮る（`scene-player` の feature）。
//!
//! `cargo xtask shot` が、一時フォルダを `HOME` にして、場面のファイル（[`zz_scene::PLAY_SCENE_ENV`]）と
//! 出力のフォルダ（[`zz_scene::PLAY_OUT_ENV`]）を環境変数で渡して起動する。引数・設定・ログ・セッションは
//! ふつうの起動と同じ道（[`super::Startup::prepare`]・[`crate::logger`]）で読む。違うのはウインドウだけで、
//! 上流の試験用の土台（`HeadlessAppContext`）の上に作る。描画（macOS は Metal、Linux は Vulkan）とフォントは本物で、
//! 画面には出ない。OS へキーやクリックを送らず、ウインドウへ直に渡す。
//!
//! - 時間: 時計は試験用の時計（`advance_clock` で進める）。キーの間・`after`・`wait` は時計を進めて待つ。
//!   本物の時間を待つのは、開いたファイルを読み終えるまでと、`wait_log` の見直しの間だけ（I/O ワーカー・外の
//!   プロセス・ファイルを待つため）
//! - 開くまで: 最初の手順の前に、開いたファイル（引数・戻したタブ・差分の引数）を読み終えて中身を入れるまで
//!   待ち、それから起動の待ち（`startup_wait`）だけ時計を進める（[`Player::finish_opening`]）。名前付きパイプ
//!   （`fifo = true`）のタブは、読み終えないのが期待どおりなので待たない
//! - キーの間（Vim の挿入モードの `jk` と表の `escape_timeout_ms`）とカーソルの点滅は GPUI の時計で測るので、
//!   時計を進めた分だけ間が空いたと見える（実機と同じに再現する）
//! - キー: 場面の `keys.linux` / `keys.mac`（流している OS のほう。どの OS でも同じなら `keys`）をそのまま渡す。
//!   読み替えはせず、キーの割り当てもふつうの起動と同じまま。流している OS のキーがなければ場面を止める
//! - クリック: 押す所は名前で指す（[`zz_scene::scene::Target`]）。`status-bar.read-only` は、`status-bar` の id を持つ
//!   要素の下の `read-only` の id の要素（上流の試験の道具が、描いた要素の id と場所を覚えている）。数字だけの語は、
//!   上流が番号で付けた id に当たる（`tab-strip.2` はタブの並びの 3 つ目のタブ）。本文の行と桁・表の
//!   セルは、選んでいるタブの画面に場所を聞く。見つからない・2 つ以上ある・画面の外なら場面を止める（座標では押さない。
//!   OS やフォントで配置が違うと外れ、外れても場面は気づけないため）。続けて押す（`clicks`）2 回目からは、押した回数を
//!   2・3 と増やして渡す
//! - ドラッグ: 押す所と離す所を、押す前の画面で決める。押す所でボタンを押し、押したまま 8 回に分けて離す所まで動かして
//!   離す（上流の試験の道具の `drag` と同じ動かし方）
//! - ホイール: 縦は `ScrollDelta` の y、横は x に、1 目盛りずつ [`zz_scene::scene::WHEEL_LINES`] 行を渡す
//! - ウインドウ（手順 `window`）: 前から外すときは、何も描かない 2 つ目のウインドウ（最初に使うときに作る）を前に
//!   する。試験用のプラットフォームが、zz のウインドウに「前から外れた」を知らせる（本物の OS と同じ入口。
//!   `observe_window_activation` が受ける）。戻すときは zz のウインドウを前にする
//! - 文字（手順 `text`）: 選んでいるタブの本文の入力欄に、日本語入力の確定と同じ口で入れる（キーの割り当てを通らない）。
//!   本文の入力欄にフォーカスがなければ場面を止める
//! - 日本語入力（手順 `preedit`・`commit`）: OS の日本語入力の代わりに、選んでいるタブのフォーカスのある入力欄
//!   （本文・Vim のコマンドライン・検索バー・レコードの項目）へ、変換の途中の文字（`replace_and_mark_text_in_range`）と
//!   確定（`replace_text_in_range`）を入れる。間に `keys` を挟むと、変換の途中に押したキーはそのままウインドウへ渡る
//!   （本物の日本語入力は、変換の途中のキーを先に受け取る。ここではそれをまねない）。入れられる入力欄にフォーカスが
//!   なければ場面を止める
//! - 絵: 倍率 2。`NN-<名前>.png` と `result.txt`・`zz.log` を出力のフォルダに書く
//! - 要素のツリー: 画像を撮るたびに、そのフレームで上流の試験の仕組みが覚えていた要素（ID の並び・場所・大きさ・
//!   役割・ラベル・値・フォーカスなど）を、出力のフォルダの `elements.tree` に書き足す（[`zz_scene::element_tree`]。
//!   頭の行は、使っているフォントの名前。基準と比べるのは `cargo xtask shot`）。実行するたびに変わる値（HOME のパス・
//!   入力の記録の時刻、シナリオが `mask` で頼んだときは今日の日付）は、書く前に決まった文字に置き換える。置き換えたあとも
//!   今日の日付か HOME のフォルダの名前が残っていれば、その `shot` の手順を落とす。並びの確かめ（窓からのはみ出しと、
//!   役割のある要素どうしの重なり。[`zz_scene::element_tree::layout_problems`]）に合わなくても落とす
//! - 時間: 起動から最初の手順の前まで（開いたファイルを読み終えるのを待つ間と起動の待ちも入る）と、手順ごとに
//!   かかった本物の時間、スパン（[`crate::instrument`]）の回数・合計・最大を、出力のフォルダの `perf.tsv` に書く
//!   （[`zz_scene::perf`]。どの手順が重いかを見る・前の値と比べるため。入るのは決まった語・手順の番号・スパンの
//!   名前・数だけで、場面の説明もファイルの名前も本文も入れない）
//! - ログ: 場面の終わりに確かめる（[`zz_scene::log_check`]）。ERROR の行（panic も）が 1 つでもあれば、手順の
//!   確かめが全部通っても場面を落とす（`allow_log` の手順で許した行は除く）。場面の頭の `never_log` の目印を含む行も、
//!   1 つでもあれば落とす（`result.txt` には行の頭だけを書く）。画面のスレッドが止まった回数（`perf.stall`）は、
//!   落とさずに `result.txt` に書く
//! - 止まりの見張り: 本物の時間で見る（[`crate::instrument::watchdog::start_for_scene`]）。仕事の切れ目
//!   （[`Player::settle`] の 1 回りごと）に動いている印を残し、切れ目のないまま 2 秒たつと `perf.stall` の行が出る。
//!   絵を撮って書く間と、手順を終えたあとの後始末は、道具の仕事なので数えない。製品が裏のスレッドで流す
//!   セッションの書き出しも、ここでは同じスレッドで走るが、数えない（実物の画面は止まらない）
//! - 残ったファイル: 場面の頭に `never_kept` があれば、場面の終わりにデータフォルダの下のファイルを全部読み、相対パスか
//!   中身に目印があるもの（読めなかったものも）が 1 つでもあれば落とす（`result.txt` には相対パスを書く）。`kept` が
//!   あれば、同じファイルの並びで、目印が残っているはずの相対パスの頭ごとに、そこで始まるファイルのどれにもなければ
//!   落とす（`never_kept` が素通りしていないことの確かめ）
//! - 利用者の文字（`zz_core::user_text`）: 中身を見せているかを `result.txt` に書く（`user text: hidden` /
//!   `revealed`）。見せるのはログが `trace` のときだけなので、細かさと合わなければ場面を始めない（場面のビルドに
//!   `zz-core` の `test-support` が混ざった・切り替えが壊れた、を見つける。混ざると `never_log` の見張りが効かない）
//! - ウインドウの大きさは `resize`、ほかのアプリの書き込みは `copy` で変える
//! - `HOME`（と、あれば `XDG_CONFIG_HOME` などの置き場）が一時フォルダ（[`std::env::temp_dir`]）の中でなければ
//!   流さない。場面は設定・セッションを書き換えるので、ふだんの置き場で流すと利用者の設定を壊す
//!
//! Mac の描画は main スレッドでしか作れないので、libtest の `#[test]` からは流せない。

#![expect(
    clippy::disallowed_methods,
    reason = "シナリオの再生（開発のツール）: シナリオと基準を読み、絵と結果を書く"
)]

use std::ffi::OsString;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use gpui_kit::test::{ElementSnapshot, TestQueryExt as _, TestWindowExt};
use gpui_kit::{
    AnyWindowHandle, AppContext as _, Context, ElementId, Entity, HeadlessAppContext,
    InputEvent as _, IntoElement, Keystroke, Modifiers, ModifiersChangedEvent, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, Render, ScrollDelta, ScrollEvent,
    Window, div, point, px, size,
};
use zz_core::cli::{self, Invocation, Request};
use zz_scene::element_tree::{self, Focus, PathPart, State};
use zz_scene::keys::{KeyPress, Modifier, Press};
use zz_scene::log_check::{self, Allowance};
use zz_scene::scene::{self, Axis, Button, Os, Scene, Step, Target, WindowChange};

use crate::document_view::{DocumentView, ROW_NUMBER_ID};
use crate::workspace::{StillReading, Workspace};

/// 流している OS（場面のキーの `keys.linux` / `keys.mac` のどちらを使うか）
const OS: Os = if cfg!(target_os = "macos") {
    Os::Mac
} else {
    Os::Linux
};

/// 絵の倍率（macOS の Retina の画面と同じ）
const SCALE: f32 = 2.0;

/// 1 打鍵ごと（手順 `text` は入れたあと）に進める時計（値は入力の記録の畳み込みと同じものを引く）
const STROKE_GAP: Duration = Duration::from_millis(scene::STROKE_GAP_MS);

/// `wait_log` でログを見直す間（時計を進める分）
const LOG_POLL: Duration = Duration::from_millis(50);

/// `wait_log` でログを見直す間に、本物の時間を待つ分（外のプロセスやファイルの書き込みを待つ）
const LOG_POLL_REAL: Duration = Duration::from_millis(10);

/// 最初の手順の前に、開いたファイルを読み終えたかを見直す間に、本物の時間を待つ分（I/O ワーカーが読むのを待つ）
const OPEN_POLL_REAL: Duration = Duration::from_millis(10);

/// 打鍵や時計を進めたあと、次のフレームの仕事がなくなるまで描く回数の上限（点滅などで仕事が尽きないときのため）
const MAX_FRAMES: usize = 8;

/// ドラッグで、押す所から離す所までを分けて動かす回数（上流の試験の道具の `drag` と同じ）
const DRAG_MOVES: u8 = 8;

/// 場面の再生を頼まれていれば流して、終了コードを返す（頼まれていなければ `None`）
pub fn run_if_requested() -> Option<ExitCode> {
    let scene = std::env::var_os(zz_scene::PLAY_SCENE_ENV)?;
    let Some(out) = std::env::var_os(zz_scene::PLAY_OUT_ENV) else {
        eprintln!("zz: {} is not set", zz_scene::PLAY_OUT_ENV);
        return Some(ExitCode::FAILURE);
    };
    let arguments: Vec<OsString> = std::env::args_os().skip(1).collect();
    Some(match play(Path::new(&scene), Path::new(&out), &arguments) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(error) => {
            eprintln!("zz: {error}");
            ExitCode::FAILURE
        }
    })
}

/// 場面を流し、`out` に絵と `result.txt` と `zz.log` を書く。全部通れば `Ok(true)`
fn play(scene_file: &Path, out: &Path, arguments: &[OsString]) -> Result<bool, String> {
    let began = Instant::now();
    check_home()?;
    let scene = zz_scene::load_file(scene_file)?;
    // 場面全体の上限（開いたファイルを読み終えるのを待つ間も入れる）
    let deadline = began + Duration::from_secs(scene.timeout_secs);
    let requests = match cli::parse(arguments) {
        Ok(Invocation::Run(run)) => run.requests,
        Ok(_) => return Err("the scene's `open` must open files".to_string()),
        Err(error) => return Err(format!("the scene's `open`: {error}")),
    };
    std::fs::create_dir_all(out).map_err(|error| format!("{}: {error}", out.display()))?;
    crate::instrument::started();
    crate::logger::init();
    let mut report = Report::new(&scene);
    match check_user_text(&mut report).and_then(|()| Player::start(&scene, &requests)) {
        Ok(mut player) => {
            let outcome = match player.finish_opening(&scene, deadline) {
                Ok(()) => {
                    report.opened = Some(began.elapsed());
                    player.play(&scene, out, &mut report, deadline)
                }
                Err(error) => Err(error),
            };
            if let Err(error) = outcome {
                let _ = writeln!(report.text, "ABORT {error}");
                report.aborted = Some(error);
            }
            // 手順のあとの後始末（ウインドウを捨てる・ログを確かめる）は、止まりに数えない
            player.heartbeat.rest();
            wake_fifos(&scene);
        }
        Err(error) => {
            let _ = writeln!(report.text, "ABORT {error}");
            report.aborted = Some(error);
        }
    }
    report.finish(out);
    Ok(report.passed())
}

/// `dir` の下のファイルを全部、相対パスと中身で（[`log_check::kept`] に渡す。リンクはたどらない。並びは相対パスの順）。
/// 読めなかったファイルとフォルダは、中身を `None` にして入れる
fn files_under(dir: &Path) -> Vec<log_check::KeptFile> {
    let relative = |path: &Path| {
        path.strip_prefix(dir)
            .unwrap_or(path)
            .to_string_lossy()
            .into_owned()
    };
    let mut files = Vec::new();
    let mut folders = vec![dir.to_path_buf()];
    while let Some(folder) = folders.pop() {
        let Ok(entries) = std::fs::read_dir(&folder) else {
            files.push(log_check::KeptFile {
                path: relative(&folder),
                bytes: None,
            });
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            match entry.file_type() {
                Ok(kind) if kind.is_dir() => folders.push(path),
                Ok(kind) if kind.is_file() => files.push(log_check::KeptFile {
                    path: relative(&path),
                    bytes: std::fs::read(&path).ok(),
                }),
                _ => {}
            }
        }
    }
    files.sort_by(|a, b| a.path.cmp(&b.path));
    files
}

/// 利用者の文字（`zz_core::user_text`）の中身を見せているかを `result.txt` に書き、ログの細かさと合っているかを
/// 確かめる（見せるのは `trace` のときだけ）。合わなければ `Err`（場面を始めない）
fn check_user_text(report: &mut Report) -> Result<(), String> {
    let revealed = zz_core::user_text::is_revealed();
    let level = log::max_level();
    let _ = writeln!(
        report.text,
        "user text: {}",
        if revealed { "revealed" } else { "hidden" }
    );
    match (revealed, level == log::LevelFilter::Trace) {
        (true, false) => Err(format!(
            "user text is revealed though the log level is {level}: the scene build must not have \
             zz-core's test-support, and only the trace level reveals it"
        )),
        (false, true) => Err("user text is hidden though the log level is trace".to_string()),
        _ => Ok(()),
    }
}

/// 設定・データの置き場を決める環境変数のうち、`HOME` のほかに見るもの（あれば `HOME` より先に使われる）
const XDG_PLACES: [&str; 4] = [
    "XDG_CONFIG_HOME",
    "XDG_DATA_HOME",
    "XDG_STATE_HOME",
    "XDG_CACHE_HOME",
];

/// `HOME` と、あれば `XDG_CONFIG_HOME` などが一時フォルダの中にあること（場面は設定・セッション・ログを書くので、
/// ふだんの置き場では流さない）。リンクをたどった本当の場所で比べる（macOS の一時フォルダは `/var` →
/// `/private/var` のリンクの下）
fn check_home() -> Result<(), String> {
    let home = crate::paths::home().ok_or("HOME is not set")?;
    let temp = std::env::temp_dir();
    let real = |path: &Path| {
        path.canonicalize()
            .map_err(|error| format!("{}: {error}", path.display()))
    };
    let temp = real(&temp)?;
    let mut places = vec![("HOME", home)];
    places.extend(XDG_PLACES.into_iter().filter_map(|name| {
        std::env::var_os(name)
            .filter(|value| !value.is_empty())
            .map(|value| (name, value.into()))
    }));
    for (name, place) in places {
        if !real(&place)?.starts_with(&temp) {
            return Err(format!(
                "refusing to play a scene with {name}={}: the scene writes settings and sessions there, \
                 so it must be a folder inside {} (run it through `cargo xtask shot`)",
                place.display(),
                temp.display()
            ));
        }
    }
    Ok(())
}

/// 1 場面の結果（`result.txt`）
struct Report {
    text: String,
    failed: usize,
    done: usize,
    aborted: Option<String>,
    /// `allow_log` の手順で許した ERROR の行
    allowances: Vec<Allowance>,
    /// ログに 1 度も出てはならない目印（場面の頭の `never_log`）
    never_log: Vec<String>,
    /// ログにあった、許していない ERROR の行の数（場面の終わりに数える）
    errors: usize,
    /// ログにあった、`never_log` の目印を含む行の数（場面の終わりに数える）
    leaks: usize,
    /// 残っていてはならない目印（場面の頭の `never_kept`）
    never_kept: Vec<String>,
    /// データフォルダに残っていた、`never_kept` の目印を含むファイルの数（場面の終わりに数える）
    kept: usize,
    /// 残っているはずの目印（場面の頭の `kept`）
    should_keep: Vec<zz_scene::scene::Kept>,
    /// `kept` の目印がなかった、相対パスの頭の数（場面の終わりに数える）
    missing: usize,
    /// 画面のスレッドが止まり始めた回数（場面の終わりに数える。場面は落とさない）
    stalls: usize,
    /// 起動から最初の手順の前まで（開いたファイルを読み終えるのを待つ間と、起動の待ちも入る）にかかった本物の時間
    /// （ウインドウを作れなかった・読み終える前に止めたら `None`）
    opened: Option<Duration>,
    /// 手順ごとにかかった本物の時間（行った順。途中で止まったら、止まった手順の前まで）
    step_times: Vec<Duration>,
}

impl Report {
    fn new(scene: &Scene) -> Self {
        Self {
            text: format!("about: {}\n", scene.about),
            failed: 0,
            done: 0,
            aborted: None,
            allowances: Vec::new(),
            never_log: scene.never_log.clone(),
            errors: 0,
            leaks: 0,
            never_kept: scene.never_kept.clone(),
            kept: 0,
            should_keep: scene.kept.clone(),
            missing: 0,
            stalls: 0,
            opened: None,
            step_times: Vec::new(),
        }
    }

    fn passed(&self) -> bool {
        self.failed == 0
            && self.aborted.is_none()
            && self.errors == 0
            && self.leaks == 0
            && self.kept == 0
            && self.missing == 0
    }

    fn summary(&self) -> String {
        let mut summary = match &self.aborted {
            Some(reason) => format!("aborted after {} steps: {reason}", self.done),
            None if self.failed > 0 => format!("{} of {} steps failed", self.failed, self.done),
            None => format!("{} steps", self.done),
        };
        if self.errors > 0 {
            let _ = write!(summary, ", {} ERROR line(s) in the log", self.errors);
        }
        if self.leaks > 0 {
            let _ = write!(summary, ", {} never_log line(s) in the log", self.leaks);
        }
        if self.kept > 0 {
            let _ = write!(
                summary,
                ", {} never_kept file(s) in the data folder",
                self.kept
            );
        }
        if self.missing > 0 {
            let _ = write!(
                summary,
                ", {} kept mark(s) missing in the data folder",
                self.missing
            );
        }
        if self.stalls > 0 {
            let _ = write!(summary, ", {} stall(s)", self.stalls);
        }
        summary
    }

    /// `allow_log` の手順: ログの `from_line` 行目（0 から数える）からあとの、`text` を含む ERROR の行を許す
    fn allow(&mut self, from_line: usize, text: &str) {
        self.allowances.push(Allowance {
            from_line,
            text: text.to_string(),
        });
    }

    /// ログの ERROR の行・`never_log` の目印を含む行と、止まった回数を確かめて書く（[`log_check`]）
    fn check_log(&mut self) {
        let log = current_log();
        let checked = log_check::check(&log, &self.allowances);
        for line in &checked.errors {
            let _ = writeln!(self.text, "FAIL  ERROR in the log: {}", line.trim_start());
        }
        for line in &checked.allowed {
            let _ = writeln!(self.text, "ok    allowed ERROR: {}", line.trim_start());
        }
        self.errors = checked.errors.len();
        // 目印を含む行は、行の頭だけを書く（行の残りは zz.log で見る）
        for mark in &self.never_log {
            let leaks = log_check::leaks(&log, mark);
            if leaks.is_empty() {
                let _ = writeln!(self.text, "ok    never_log {mark:?}");
            }
            for leak in &leaks {
                let _ = writeln!(
                    self.text,
                    "FAIL  never_log {mark:?} in zz.log line {}: {}",
                    leak.line, leak.head
                );
            }
            self.leaks += leaks.len();
        }
        self.stalls = checked.stalls;
        let _ = writeln!(
            self.text,
            "{}{}",
            log_check::STALLS_IN_RESULT,
            checked.stalls
        );
    }

    /// データフォルダに残ったファイルの相対パスと中身に、`never_kept` の目印がないか（[`log_check::kept`]）と、
    /// `kept` の目印が残っているはずの所にあるか（[`log_check::missing`]）を確かめて書く
    fn check_kept(&mut self) {
        if self.never_kept.is_empty() && self.should_keep.is_empty() {
            return;
        }
        let Some(dir) = crate::paths::data_dir() else {
            let _ = writeln!(self.text, "FAIL  never_kept: the data folder is unknown");
            self.kept += 1;
            return;
        };
        let files = files_under(&dir);
        for kept in &self.should_keep {
            let missing = log_check::missing(&files, kept);
            if missing.is_empty() {
                let _ = writeln!(
                    self.text,
                    "ok    kept {:?} in {}",
                    kept.mark,
                    kept.files.join(", ")
                );
            }
            for head in &missing {
                let _ = writeln!(
                    self.text,
                    "FAIL  kept {:?} in no file under {head}",
                    kept.mark
                );
            }
            self.missing += missing.len();
        }
        for mark in &self.never_kept {
            let found = log_check::kept(&files, mark);
            if found.is_empty() {
                let _ = writeln!(
                    self.text,
                    "ok    never_kept {mark:?} ({} files)",
                    files.len()
                );
            }
            for path in &found {
                let _ = writeln!(self.text, "FAIL  never_kept {mark:?} in {path}");
            }
            self.kept += found.len();
        }
    }

    /// ログを写して確かめ、`result.txt` と `perf.tsv` を書く
    fn finish(&mut self, out: &Path) {
        if let Some(log) = crate::logger::current_file() {
            log::logger().flush();
            let _ = std::fs::copy(log, out.join("zz.log"));
            self.check_log();
        }
        self.check_kept();
        let verdict = if self.passed() { "ok" } else { "FAIL" };
        let _ = writeln!(self.text, "result: {verdict} ({})", self.summary());
        let path = out.join("result.txt");
        if let Err(error) = std::fs::write(&path, &self.text) {
            eprintln!("zz: {}: {error}", path.display());
        }
        // 時間の表は、書けなくても場面の結果を変えない
        let table = zz_scene::perf::table(
            self.opened,
            &self.step_times,
            &perf_spans(&crate::instrument::report_json()),
        );
        let _ = std::fs::write(out.join(zz_scene::perf::FILE), table);
    }
}

/// 計装の集計（[`crate::instrument::report_json`] の形）を、時間の表のスパンの並びにする
fn perf_spans(report: &serde_json::Value) -> Vec<zz_scene::perf::Span> {
    let spans = report.get("spans").and_then(serde_json::Value::as_object);
    spans
        .into_iter()
        .flatten()
        .map(|(name, row)| {
            let number = |key: &str| {
                row.get(key)
                    .and_then(serde_json::Value::as_u64)
                    .unwrap_or(0)
            };
            zz_scene::perf::Span {
                name: name.clone(),
                count: number("count"),
                total_us: number("total_us"),
                max_us: number("max_us"),
            }
        })
        .collect()
}

/// 手順の結果: 外の `Err` は続けられない失敗、内の `Err` はその手順だけの失敗（ログの確かめ）
type StepOutcome = Result<Result<String, String>, String>;

/// 画面を出さないウインドウと、そこへ渡す入力
struct Player {
    cx: HeadlessAppContext,
    window: AnyWindowHandle,
    /// ウインドウの中身（本文の行・表のセルを押す所を、選んでいるタブに聞く）
    workspace: Entity<Workspace>,
    /// マウスの今の場所（論理ピクセル）
    mouse: Point<Pixels>,
    /// 止まりの見張りに、画面のスレッドが動いている印を残す先
    heartbeat: crate::instrument::watchdog::Heartbeat,
    /// 要素のツリーを書くときの置き換えと見張り
    masks: element_tree::Masks,
    /// 並びの確かめで、窓からはみ出してよい要素の ID の並びの頭（シナリオの `allow_overflow`）
    allow_overflow: Vec<String>,
    /// 手順 `window` で zz のウインドウを前から外すために前にする、何も描かないウインドウ（最初に使うときに作る）
    elsewhere: Option<AnyWindowHandle>,
}

/// 手順 `window` で前にする、何も描かないウインドウの中身（ほかのアプリのウインドウの代わり）
struct Elsewhere;

impl Render for Elsewhere {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

impl Player {
    /// ふつうの起動と同じ準備をして、画面を出さないウインドウに `Workspace` を作る
    fn start(scene: &Scene, requests: &[Request]) -> Result<Self, String> {
        let text_system = gpui_kit::platform::current_platform(true).text_system();
        let mut cx = HeadlessAppContext::with_platform(
            text_system,
            Arc::new(crate::assets::AppAssets),
            gpui_kit::platform::current_headless_renderer,
        );
        // ファイルの読み書きや外のプロセスを待つ所がある（試験用の時計だけでは進まない）
        cx.allow_parking();
        let (heartbeat, startup) = cx.update(|cx| {
            gpui_kit::init(cx);
            crate::highlight::register_grammars();
            // 確かめの問いは、アプリと同じ zz のコンポーネント（場面のキー・クリック・絵で答える）
            crate::prompt::install(cx);
            // ふつうの起動と同じ所で、止まりの見張りを起こす（場面の再生では本物の時間で見る）
            let heartbeat = crate::instrument::watchdog::start_for_scene(cx);
            // 初めての起動として流すのは、場面が頼んだときだけ（OS の言語は、場面に書いた値）
            let first_run = scene
                .first_run
                .clone()
                .map_or(super::FirstRun::Never, super::FirstRun::Pretend);
            (heartbeat, super::Startup::prepare(requests, first_run, cx))
        });
        let [width, height] = scene.size.map(|side| logical(f64::from(side)));
        let requests = requests.to_vec();
        let (_sender, receiver) = smol::channel::unbounded::<Vec<String>>();
        let handle = cx
            .open_window(size(width, height), move |window, cx| {
                let super::Startup {
                    host,
                    config,
                    problems,
                    launch,
                    remembered,
                    offer_setup,
                } = startup;
                let workspace = cx.new(|cx| {
                    let mut workspace =
                        Workspace::new(config, remembered, launch, &problems, host, window, cx);
                    workspace.open_on_launch(&requests, receiver, window, cx);
                    if offer_setup {
                        workspace.start_setup(
                            zz_core::app::setup::SetupOrigin::FirstRun,
                            window,
                            cx,
                        );
                    }
                    workspace
                });
                cx.new(|cx| gpui_kit::base::Root::new(workspace, window, cx))
            })
            .map_err(|error| format!("cannot open the window: {error}"))?;
        let workspace = cx
            .update(|cx| handle.read(cx).map(|root| root.view().clone()))
            .map_err(|error| format!("the window is gone: {error}"))?
            .downcast::<Workspace>()
            .map_err(|_| "the window does not hold the workspace".to_string())?;
        let window: AnyWindowHandle = handle.into();
        cx.simulate_window_scale_factor_change(window, SCALE);
        let mut player = Self {
            cx,
            window,
            workspace,
            mouse: point(width / 2., height / 2.),
            heartbeat,
            masks: tree_masks(scene),
            allow_overflow: scene.allow_overflow.clone(),
            elsewhere: None,
        };
        player.with_window(|window, _| window.activate_window())?;
        player.settle()?;
        Ok(player)
    }

    /// 開いたファイルを読み終えて中身を入れるまで待ち、それから起動の待ち（`startup_wait`）だけ時計を進める
    /// （ここまでが `open` の時間）。
    ///
    /// まだ読んでいるもの（[`Workspace::still_reading`]: 起動の引数の名前を調べている途中と、読み込み中のタブ）が
    /// なくなるまで、落ち着くまで流しながら本物の時間で待つ。I/O ワーカーは本物のスレッドで読むので、時計を進めても
    /// 読み終えない。時計は進めない（中身を入れたあとに時計で動く仕事は、起動の待ちの中で走らせる）。待たないと、
    /// 読み込み中のタブに最初の手順のキーが届き（テキストを変えるキーは止められる）、中身を入れる時間が最初の区切りに
    /// 移る。名前付きパイプ（`fifo = true`）のタブは、読み終えないのが期待どおりなので待たない（パスで除く）。
    /// `deadline`（場面の `timeout`）を過ぎても読み終えなければ `Err`
    fn finish_opening(&mut self, scene: &Scene, deadline: Instant) -> Result<(), String> {
        let fifos: Vec<PathBuf> = scene
            .files
            .iter()
            .filter(|file| file.content == scene::FileContent::Fifo)
            .filter_map(|file| std::path::absolute(&file.name).ok())
            .collect();
        loop {
            let workspace = self.workspace.clone();
            let reading: Vec<StillReading> = self
                .cx
                .update(|cx| workspace.read(cx).still_reading(cx))
                .into_iter()
                .filter(|reading| {
                    !matches!(reading, StillReading::Tab(Some(path)) if fifos.contains(path))
                })
                .collect();
            if reading.is_empty() {
                break;
            }
            if Instant::now() > deadline {
                let reading: Vec<String> = reading.iter().map(describe_reading).collect();
                return Err(format!(
                    "the files to open were not read within the scene's timeout ({} s): still \
                     reading {}",
                    scene.timeout_secs,
                    reading.join(", ")
                ));
            }
            std::thread::sleep(OPEN_POLL_REAL);
            self.settle()?;
        }
        self.pass(Duration::from_millis(scene.startup_wait_ms))
    }

    /// 手順を順に行う。途中で続けられなくなったら `Err`（ログの確かめが落ちても続ける）。`deadline` は場面全体の上限
    fn play(
        &mut self,
        scene: &Scene,
        out: &Path,
        report: &mut Report,
        deadline: Instant,
    ) -> Result<(), String> {
        // 要素のツリーの頭は、使っているフォント（要素の場所と大きさはフォントで変わるので、基準と同じときだけ比べる）
        let fonts = self.cx.update(|cx| crate::theme::fonts_in_use(cx));
        write_file(&out.join(element_tree::FILE), &element_tree::header(&fonts))?;
        // `allow_log` が許すのは、1 つ前の手順を始めたとき（最初の手順なら起動したとき）からあとに書かれた行。
        // 手順を始めたときのログの行の数を覚えておく（`allow_log` のない場面では数えない）
        let allows = scene
            .steps
            .iter()
            .any(|step| matches!(step, Step::AllowLog(_)));
        let mut previous_start = 0;
        for (index, step) in scene.steps.iter().enumerate() {
            let number = index + 1;
            if Instant::now() > deadline {
                return Err(format!(
                    "the scene took longer than {} s",
                    scene.timeout_secs
                ));
            }
            if let Step::AllowLog(text) = step {
                report.allow(previous_start, text);
            } else if allows {
                previous_start = log_check::line_count(&current_log());
            }
            let started = Instant::now();
            let outcome = self.act(step, number, out)?;
            report.step_times.push(started.elapsed());
            report.done += 1;
            match outcome {
                Ok(detail) => {
                    let _ = writeln!(report.text, "ok    {number:02} {}{detail}", step.describe());
                }
                Err(detail) => {
                    report.failed += 1;
                    let _ = writeln!(
                        report.text,
                        "FAIL  {number:02} {}: {detail}",
                        step.describe()
                    );
                }
            }
        }
        Ok(())
    }

    /// 手順を 1 つ行う
    fn act(&mut self, step: &Step, number: usize, out: &Path) -> StepOutcome {
        match step {
            Step::Keys {
                keys,
                repeat,
                after_ms,
            } => {
                // この OS のキーがなければ場面を止める（飛ばすと、思った画面にならないまま先へ進む）
                let text = keys.for_os(OS)?;
                for _ in 0..*repeat {
                    for stroke in &text.keys {
                        self.press(&stroke.press())?;
                        self.pass(STROKE_GAP)?;
                    }
                }
                self.pass(Duration::from_millis(*after_ms))?;
            }
            Step::Text { text, after_ms } => {
                self.put_text(text.as_str(), DocumentView::type_text)?;
                self.pass(STROKE_GAP)?;
                self.pass(Duration::from_millis(*after_ms))?;
            }
            Step::Preedit { text, after_ms } => {
                self.put_text(text, DocumentView::compose)?;
                self.pass(STROKE_GAP)?;
                self.pass(Duration::from_millis(*after_ms))?;
            }
            Step::Commit { text, after_ms } => {
                self.put_text(text.as_str(), DocumentView::commit)?;
                self.pass(STROKE_GAP)?;
                self.pass(Duration::from_millis(*after_ms))?;
            }
            mouse @ (Step::Click { after_ms, .. }
            | Step::Drag { after_ms, .. }
            | Step::Move { after_ms, .. }
            | Step::Wheel { after_ms, .. }) => {
                self.mouse(mouse)?;
                self.pass(Duration::from_millis(*after_ms))?;
            }
            Step::Window { change, after_ms } => {
                self.change_window(*change)?;
                self.pass(Duration::from_millis(*after_ms))?;
            }
            Step::Wait(ms) => self.pass(Duration::from_millis(*ms))?,
            Step::Shot(name) => {
                let file = scene::shot_file_name(number, name);
                let problems = self.shot(&out.join(&file), out, &scene::shot_stem(number, name))?;
                return Ok(if problems.is_empty() {
                    Ok(format!(" -> {file}"))
                } else {
                    Err(format!("{file}: {}", problems.join("; ")))
                });
            }
            Step::Log(text) => {
                return Ok(if log_lines_with(text) > 0 {
                    Ok(String::new())
                } else {
                    Err("not in the log".to_string())
                });
            }
            Step::NoLog(text) => {
                return Ok(match log_lines_with(text) {
                    0 => Ok(String::new()),
                    found => Err(format!("{found} line(s) in the log")),
                });
            }
            Step::WaitLog {
                text,
                count,
                timeout_ms,
            } => return self.wait_log(text, *count, *timeout_ms),
            Step::Resize { size, after_ms } => {
                self.resize(*size)?;
                self.pass(Duration::from_millis(*after_ms))?;
            }
            Step::Copy { from, to, after_ms } => {
                copy_in_home(from, to)?;
                self.pass(Duration::from_millis(*after_ms))?;
            }
            // 許す行は結果（[`Report::allow`]）が覚える。ここでは何もしない
            Step::AllowLog(_) => {}
        }
        Ok(Ok(String::new()))
    }

    /// マウスの手順（押す・ドラッグ・動かす・ホイール）の入力を送る（`after` の時計は呼ぶ側が進める）
    fn mouse(&mut self, step: &Step) -> Result<(), String> {
        match step {
            Step::Click {
                target,
                button,
                clicks,
                ..
            } => {
                let at = self.point_of(target)?;
                self.click(at, *button, *clicks)
            }
            Step::Drag { from, to, .. } => {
                let from = self.point_of(from)?;
                let to = self.point_of(to)?;
                self.drag(from, to)
            }
            Step::Move { at, .. } => self.move_to(*at),
            Step::Wheel {
                notches, axis, at, ..
            } => {
                if let Some(at) = at {
                    self.move_to(*at)?;
                }
                self.wheel(*notches, *axis)
            }
            _ => Ok(()),
        }
    }

    /// ウインドウに触る（ウインドウがなくなっていれば `Err`）
    fn with_window<R>(
        &mut self,
        f: impl FnOnce(&mut Window, &mut gpui_kit::App) -> R,
    ) -> Result<R, String> {
        self.cx
            .update_window(self.window, |_, window, cx| f(window, cx))
            .map_err(|error| format!("the window is gone: {error}"))
    }

    /// 仕事がなくなるまで流し、次のフレームの仕事がなくなるまで（上限まで）描く
    fn settle(&mut self) -> Result<(), String> {
        for _ in 0..MAX_FRAMES {
            self.heartbeat.beat();
            self.cx.run_until_parked();
            let ran = self.with_window(|window, cx| {
                window.render_frame(cx);
                window.simulate_next_frame(cx)
            })?;
            if ran == 0 {
                break;
            }
        }
        self.cx.run_until_parked();
        self.heartbeat.beat();
        Ok(())
    }

    /// 時計を `duration` だけ進めて、落ち着くまで流す
    fn pass(&mut self, duration: Duration) -> Result<(), String> {
        if !duration.is_zero() {
            self.cx.advance_clock(duration);
        }
        self.settle()
    }

    /// 打鍵を 1 つ渡す
    fn press(&mut self, press: &Press) -> Result<(), String> {
        match press {
            Press::Key(key) => {
                let keystroke = keystroke(key);
                self.with_window(|window, cx| window.dispatch_keystroke(keystroke, cx))?;
                self.settle()
            }
            Press::ModifierTap(modifier) => {
                let held = modifiers(&[*modifier]);
                for modifiers in [held, Modifiers::none()] {
                    self.with_window(|window, cx| {
                        let capslock = window.capslock();
                        window.dispatch_event(
                            ModifiersChangedEvent {
                                modifiers,
                                capslock,
                            }
                            .to_platform_input(),
                            cx,
                        );
                    })?;
                    self.settle()?;
                }
                Ok(())
            }
        }
    }

    /// 文字を、選んでいるタブの入力欄に `put` で入れる（手順 `text` は本文に確定と同じ口で
    /// [`DocumentView::type_text`]、`preedit` はフォーカスのある入力欄に変換の途中の文字で [`DocumentView::compose`]、
    /// `commit` は確定で [`DocumentView::commit`]）
    fn put_text(
        &mut self,
        text: &str,
        put: fn(&Entity<DocumentView>, &str, &mut Window, &mut gpui_kit::App) -> Result<(), String>,
    ) -> Result<(), String> {
        self.settle()?;
        let workspace = self.workspace.clone();
        self.with_window(|window, cx| put(&selected_document(&workspace, cx)?, text, window, cx))??;
        self.settle()
    }

    /// マウスを動かす
    fn move_to(&mut self, at: [f64; 2]) -> Result<(), String> {
        let position = position(at);
        self.mouse = position;
        self.with_window(|window, cx| {
            let modifiers = window.modifiers();
            window.dispatch_event(
                MouseMoveEvent {
                    position,
                    pressed_button: None,
                    modifiers,
                }
                .to_platform_input(),
                cx,
            );
        })?;
        self.settle()
    }

    /// クリックで押す所（論理ピクセル）。描いたばかりのフレームで探す
    fn point_of(&mut self, target: &Target) -> Result<Point<Pixels>, String> {
        self.settle()?;
        self.with_window(TestWindowExt::render_frame)?;
        let workspace = self.workspace.clone();
        self.with_window(|window, cx| match target {
            Target::Named(name) => named_point(window, name),
            Target::Line { line, column } => selected_document(&workspace, cx)?
                .read(cx)
                .line_point(*line, *column, cx),
            Target::Cell(name) => {
                let (id, uncovered_top) = selected_document(&workspace, cx)?
                    .read(cx)
                    .cell_element(name, cx)?;
                cell_point(window, &id, uncovered_top, name)
            }
        })?
    }

    /// マウスをそこへ動かし、ボタンを `clicks` 回押して離す（2 回目からは押した回数を 2・3 と増やして渡す）
    fn click(&mut self, at: Point<Pixels>, button: Button, clicks: usize) -> Result<(), String> {
        self.move_to([f64::from(at.x.as_f32()), f64::from(at.y.as_f32())])?;
        let button = mouse_button(button);
        for click_count in 1..=clicks {
            self.button_down(button, click_count)?;
            self.button_up(button, click_count)?;
        }
        Ok(())
    }

    /// 今のマウスの場所でボタンを押す（OS が数えた、続けて押した回数 `click_count` を添える）
    fn button_down(&mut self, button: MouseButton, click_count: usize) -> Result<(), String> {
        let position = self.mouse;
        self.with_window(|window, cx| {
            let modifiers = window.modifiers();
            window.dispatch_event(
                MouseDownEvent {
                    button,
                    position,
                    modifiers,
                    click_count,
                    first_mouse: false,
                }
                .to_platform_input(),
                cx,
            );
        })?;
        self.settle()
    }

    /// 今のマウスの場所でボタンを離す
    fn button_up(&mut self, button: MouseButton, click_count: usize) -> Result<(), String> {
        let position = self.mouse;
        self.with_window(|window, cx| {
            let modifiers = window.modifiers();
            window.dispatch_event(
                MouseUpEvent {
                    button,
                    position,
                    modifiers,
                    click_count,
                }
                .to_platform_input(),
                cx,
            );
        })?;
        self.settle()
    }

    /// `from` で左ボタンを押し、押したまま [`DRAG_MOVES`] 回に分けて `to` まで動かして離す
    fn drag(&mut self, from: Point<Pixels>, to: Point<Pixels>) -> Result<(), String> {
        self.move_to([f64::from(from.x.as_f32()), f64::from(from.y.as_f32())])?;
        self.button_down(MouseButton::Left, 1)?;
        for step in 1..=DRAG_MOVES {
            let fraction = f32::from(step) / f32::from(DRAG_MOVES);
            let position = point(
                from.x + (to.x - from.x) * fraction,
                from.y + (to.y - from.y) * fraction,
            );
            self.mouse = position;
            self.with_window(|window, cx| {
                let modifiers = window.modifiers();
                window.dispatch_event(
                    MouseMoveEvent {
                        position,
                        pressed_button: Some(MouseButton::Left),
                        modifiers,
                    }
                    .to_platform_input(),
                    cx,
                );
            })?;
            self.settle()?;
        }
        self.button_up(MouseButton::Left, 1)
    }

    /// 手順 `window` で前にする、何も描かないウインドウ（なければ作る）
    fn elsewhere(&mut self) -> Result<AnyWindowHandle, String> {
        if let Some(elsewhere) = self.elsewhere {
            return Ok(elsewhere);
        }
        let elsewhere: AnyWindowHandle = self
            .cx
            .open_window(size(px(200.), px(100.)), |_, cx| cx.new(|_| Elsewhere))
            .map_err(|error| format!("cannot open the other window: {error}"))?
            .into();
        self.elsewhere = Some(elsewhere);
        Ok(elsewhere)
    }

    /// 今のマウスの場所でホイールを回す（縦は正が下へ、横は正が右へ。1 目盛りずつ）
    fn wheel(&mut self, notches: i32, axis: Axis) -> Result<(), String> {
        let position = self.mouse;
        // GPUI は上へ・左へ回すと正（場面の向きと逆）
        let lines = if notches > 0 {
            -scene::WHEEL_LINES
        } else {
            scene::WHEEL_LINES
        };
        let delta = match axis {
            Axis::Vertical => point(0., lines),
            Axis::Sideways => point(lines, 0.),
        };
        for _ in 0..notches.unsigned_abs() {
            self.with_window(|window, cx| {
                let modifiers = window.modifiers();
                window.dispatch_event(
                    ScrollEvent {
                        position,
                        delta: ScrollDelta::Lines(delta),
                        modifiers,
                        ..ScrollEvent::default()
                    }
                    .to_platform_input(),
                    cx,
                );
            })?;
            self.settle()?;
        }
        Ok(())
    }

    /// zz のウインドウを前から外す（何も描かないウインドウを前にする）か、前に戻す
    fn change_window(&mut self, change: WindowChange) -> Result<(), String> {
        let front = match change {
            WindowChange::Deactivate => self.elsewhere()?,
            WindowChange::Activate => self.window,
        };
        self.cx
            .update_window(front, |_, window, _| window.activate_window())
            .map_err(|error| format!("the window is gone: {error}"))?;
        self.settle()
    }

    /// 絵を撮って PNG（`path`）に書き、同じフレームの要素を、置き換えて（[`element_tree::Masks`]）出力のフォルダ
    /// `out` の要素のツリーに `stem` とウインドウの大きさの区切りで書き足す。置き換えたあとも残った、実行するたびに
    /// 変わる値と、並びの確かめ（[`element_tree::layout_problems`]）に合わなかったことを、人が読む形で返す
    fn shot(&mut self, path: &Path, out: &Path, stem: &str) -> Result<Vec<String>, String> {
        self.settle()?;
        self.with_window(TestWindowExt::render_frame)?;
        // 絵を撮って書くのは道具の仕事なので、止まりに数えない
        self.heartbeat.rest();
        let (size, mut elements) = self.with_window(|window, _| {
            let size = window.viewport_size();
            (
                [size.width, size.height].map(Pixels::as_f32),
                window
                    .elements()
                    .iter()
                    .map(tree_element)
                    .collect::<Vec<_>>(),
            )
        })?;
        let left = self.masks.apply(&mut elements);
        let layout = element_tree::layout_problems(size, &elements, &self.allow_overflow);
        let mut problems = Vec::new();
        if !left.is_empty() {
            let left: Vec<String> = left.iter().map(element_tree::Leftover::describe).collect();
            problems.push(format!(
                "values that change on every run are in the element tree after masking: {} \
                 (keep them out of the tree, or mask them with the scene's `mask`)",
                left.join(", ")
            ));
        }
        if !layout.is_empty() {
            let layout: Vec<String> = layout
                .iter()
                .map(element_tree::LayoutProblem::describe)
                .collect();
            problems.push(format!(
                "the layout check failed: {} (fix it, or allow an overflow with the scene's \
                 `allow_overflow`)",
                layout.join(", ")
            ));
        }
        append_file(
            &out.join(element_tree::FILE),
            &element_tree::section(stem, size, &elements),
        )?;
        let saved = self
            .cx
            .capture_screenshot(self.window)
            .map_err(|error| format!("cannot capture the window: {error}"))
            .and_then(|image| {
                image
                    .save(path)
                    .map_err(|error| format!("{}: {error}", path.display()))
            });
        self.heartbeat.beat();
        saved.map(|()| problems)
    }

    /// ログにその文字列を含む行が `count` 行になるまで待つ。あきらめるのは、試験用の時計と本物の時間の
    /// 両方で `timeout_ms` を過ぎたとき。時計だけだと、本物の時間がかかる仕事（外のプロセス・ファイルの
    /// 書き込み・別のスレッドの読み込み）を待ちきれずに落ちる（1 回の見直しで本物の時間は
    /// [`LOG_POLL_REAL`] しか待たないので、時計の `timeout_ms` は本物の時間ではその 1/5 ほどで尽きる）。
    /// 本物の時間だけだと、時計で動くもの（`after` のような遅らせた仕事）が進まない。
    ///
    /// 見つけたら、落ち着くまで流してから返す。ログを書いた仕事の続き（読み終えた本文を描くなど）を、この手順の
    /// 時間に入れるため（流さないと、続きが次の手順で走る。次が `shot` なら、どの区切りの時間にも入らない）
    fn wait_log(&mut self, text: &str, count: usize, timeout_ms: u64) -> StepOutcome {
        let limit = Duration::from_millis(timeout_ms);
        let started = Instant::now();
        let mut waited = Duration::ZERO;
        loop {
            let found = log_lines_with(text);
            if found >= count {
                self.settle()?;
                return Ok(Ok(format!(" (after {} ms)", waited.as_millis())));
            }
            if waited > limit && started.elapsed() > limit {
                return Ok(Err(if count == 1 {
                    format!("not in the log after {timeout_ms} ms")
                } else {
                    format!("{found} of {count} lines in the log after {timeout_ms} ms")
                }));
            }
            std::thread::sleep(LOG_POLL_REAL);
            self.pass(LOG_POLL)?;
            waited += LOG_POLL;
        }
    }

    /// ウインドウの大きさを変える（論理ピクセル）
    fn resize(&mut self, [width, height]: [u32; 2]) -> Result<(), String> {
        let new_size = size(logical(f64::from(width)), logical(f64::from(height)));
        self.with_window(|window, _| window.resize(new_size))?;
        // 試験用のウインドウは大きさの変更を知らせないので、倍率の変化として知らせて描き直させる
        self.cx
            .simulate_window_scale_factor_change(self.window, SCALE);
        self.settle()
    }
}

/// 要素のツリーを書くときの置き換えと見張り（[`element_tree::Masks`]）。HOME のパスと、リンクをたどった本当の場所
/// （macOS の一時フォルダは `/var` → `/private/var` のリンクの下）、今日と前後 1 日の UTC の日付、シナリオの `mask`
fn tree_masks(scene: &Scene) -> element_tree::Masks {
    let homes: Vec<String> = crate::paths::home()
        .into_iter()
        .flat_map(|home| {
            let real = home.canonicalize().ok();
            [Some(home), real]
        })
        .flatten()
        .map(|path| path.to_string_lossy().into_owned())
        .collect();
    let today = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
        / SECONDS_PER_DAY;
    let dates = [today.saturating_sub(1), today, today.saturating_add(1)]
        .map(zz_core::app::usage::utc_date);
    element_tree::Masks::new(&homes, &dates, &scene.masks)
}

/// 1 日の秒数
const SECONDS_PER_DAY: u64 = 86_400;

/// 上流の試験の仕組みが覚えていた要素を、要素のツリーの 1 要素にする。役割のない要素は OS のアクセシビリティの木に
/// 入らない（名前も値も OS へ渡らない）ので、上流が覚えていても名前・説明・入力の案内・値を書かない
fn tree_element(element: &ElementSnapshot) -> element_tree::Element {
    let bounds = element.bounds();
    let role = element.role();
    let exposed = |text: Option<&str>| text.filter(|_| role.is_some()).map(str::to_string);
    element_tree::Element {
        path: element.path().iter().filter_map(id_in_tree).collect(),
        bounds: [
            bounds.origin.x,
            bounds.origin.y,
            bounds.size.width,
            bounds.size.height,
        ]
        .map(Pixels::as_f32),
        visible: element.visible(),
        role: role.map(|role| format!("{role:?}")),
        label: exposed(element.label()),
        description: exposed(element.description()),
        placeholder: exposed(element.placeholder()),
        value: exposed(element.value()),
        states: [
            (State::Checked, element.checked()),
            (State::Indeterminate, element.indeterminate()),
            (State::Selected, element.selected()),
            (State::Expanded, element.expanded()),
            (State::Disabled, element.disabled()),
        ]
        .into_iter()
        .filter_map(|(state, on)| on.map(|on| (state, on)))
        .collect(),
        focus: focus_of(element),
    }
}

/// エンティティの番号の下限（上の 32 ビットが版で、版は 1 から。上流は入力欄などの ID を、名前と状態のエンティティの
/// 番号で作る: `("input", state.entity_id())`）
const ENTITY_NUMBERS: u64 = 1 << 32;

/// 番号に場所（行を上の 32 ビット、列を下の 32 ビット）を詰めた ID の名前（上流の表のセルと、zz の表のセル）。
/// 番号が [`ENTITY_NUMBERS`] 以上でも、走らせるたびに同じ
const POSITIONAL: [&str; 2] = ["table-cell", "table-pane-cell"];

/// 要素のツリーに書く ID。ビューの番号と、上流のコンポーネントが自分の型の名前で付ける ID
/// （`gpui_base::button::Button` のような `::` を含む名前）は書かない（ビューの番号は作った順で決まり、型の名前は
/// 上流の中の都合で、どちらも画面の形ではないため。残りは、シナリオで押す所の名前と同じ語の並びになる）。
/// エンティティの番号を持つ ID（[`ENTITY_NUMBERS`] 以上の番号。場所を詰めた [`POSITIONAL`] は除く）は、番号が
/// 走らせるたびに変わる（エンティティを作る順が、裏の仕事の終わる順で前後する）ので、画像ごとに振り直す
/// （[`PathPart::Numbered`]）
fn id_in_tree(id: &ElementId) -> Option<PathPart> {
    match id {
        ElementId::View(_) => None,
        ElementId::Name(name) if name.contains("::") => None,
        ElementId::NamedInteger(name, number)
            if *number >= ENTITY_NUMBERS && !POSITIONAL.contains(&name.as_ref()) =>
        {
            Some(PathPart::Numbered {
                name: name.to_string(),
                number: *number,
            })
        }
        ElementId::Integer(number) if *number >= ENTITY_NUMBERS => Some(PathPart::Numbered {
            name: String::new(),
            number: *number,
        }),
        id => Some(PathPart::Fixed(id.to_string())),
    }
}

/// 要素のフォーカス。上流の `ElementSnapshot::focused` は、フォーカスを受ける要素なのに結び付けを見られなかった
/// ときに panic するので、上流の `Debug` の書き方（`focused: Some(true)`・`focused: <binding missed>`）から読む。
/// 場所と見えているかの欄のすぐ後ろを読むので、ラベルや値の文字には惑わされない
fn focus_of(element: &ElementSnapshot) -> Focus {
    let debug = format!("{element:?}");
    let marker = format!(
        "{:?}, visible: {}, focused: ",
        element.bounds(),
        element.visible()
    );
    let Some((_, focused)) = debug.split_once(&marker) else {
        return Focus::Unknown;
    };
    if focused.starts_with("Some(true)") {
        Focus::Focused
    } else if focused.starts_with("Some(false)") {
        Focus::Unfocused
    } else if focused.starts_with("<binding missed>") {
        Focus::Missed
    } else {
        Focus::Unknown
    }
}

/// ファイルを書く（あれば置き換える）
fn write_file(path: &Path, text: &str) -> Result<(), String> {
    std::fs::write(path, text).map_err(|error| format!("{}: {error}", path.display()))
}

/// ファイルの終わりに書き足す
fn append_file(path: &Path, text: &str) -> Result<(), String> {
    use std::io::Write as _;
    std::fs::OpenOptions::new()
        .append(true)
        .open(path)
        .and_then(|mut file| file.write_all(text.as_bytes()))
        .map_err(|error| format!("{}: {error}", path.display()))
}

/// 名前（`status-bar.read-only`）の要素の真ん中。名前の最後の語がその要素の id で、前の語はその上に順に並ぶ
/// 要素の id（間にほかの要素があってもよい）。数字だけの語は、上流が番号で付けた id（`tab-strip.2` の `2`。要素の
/// ツリーにも数字で出る）。見えているものだけを探し、ちょうど 1 つでなければ `Err`
fn named_point(window: &Window, name: &str) -> Result<Point<Pixels>, String> {
    let words: Vec<ElementId> = name
        .split('.')
        .map(|word| match word.parse::<u64>() {
            Ok(number) => ElementId::Integer(number),
            Err(_) => ElementId::Name(word.to_string().into()),
        })
        .collect();
    let Some((last, scope)) = words.split_last() else {
        return Err(format!("no element named {name:?}"));
    };
    let snapshots = gpui_kit::base::test_support::snapshots(window);
    let found: Vec<_> = snapshots
        .iter()
        .filter(|element| element.visible())
        .filter(|element| {
            element
                .path()
                .split_last()
                .is_some_and(|(id, above)| id == last && is_in_order(scope, above))
        })
        .collect();
    match found.as_slice() {
        [element] => {
            let center = element.bounds().center();
            if is_unclipped(window, &snapshots, element, center) {
                Ok(center)
            } else {
                Err(format!(
                    "the middle of {name:?} is cut off: outside the window or one of its parents"
                ))
            }
        }
        [] => Err(format!("no visible element named {name:?}")),
        many => Err(format!(
            "{} visible elements are named {name:?}; name the component too",
            many.len()
        )),
    }
}

/// 選んでいるタブの画面（ファイルのタブでなければ `Err`）
fn selected_document(
    workspace: &Entity<Workspace>,
    cx: &gpui_kit::App,
) -> Result<Entity<DocumentView>, String> {
    workspace
        .read(cx)
        .selected_document()
        .cloned()
        .ok_or_else(|| "the selected tab does not show a file".to_string())
}

/// 表のセルの要素の真ん中。セルがまるごと見えていなければ `Err`（スクロールして見せてから押す）。
/// まるごと見えているとは、ウインドウと親の要素の中にあり、`uncovered_top`（見出しの下。表の画面が求める）より
/// 下で、行番号の欄の右にあること（見出しと行番号はスクロールしても動かずに残るので、その下に半分入ったセルの
/// 真ん中を押すと、見出し・固定した行・行番号に当たりうる）
fn cell_point(
    window: &Window,
    id: &ElementId,
    uncovered_top: Pixels,
    name: &str,
) -> Result<Point<Pixels>, String> {
    let snapshots = gpui_kit::base::test_support::snapshots(window);
    let found: Vec<_> = snapshots
        .iter()
        .filter(|element| element.visible())
        .filter(|element| element.path().last() == Some(id))
        .collect();
    let element = match found.as_slice() {
        [element] => element,
        [] => return Err(format!("cell {name} is not shown")),
        many => {
            return Err(format!(
                "{} elements are cell {name}; the window shows more than one table",
                many.len()
            ));
        }
    };
    let bounds = element.bounds();
    let corners = [
        bounds.origin,
        bounds.bottom_right() - point(px(0.5), px(0.5)),
    ];
    let whole = corners
        .iter()
        .all(|corner| is_unclipped(window, &snapshots, element, *corner));
    let numbers_right = edge_of(&snapshots, ROW_NUMBER_ID, gpui_kit::Bounds::right);
    // 境は行の高さから求めるので、線 1 本の分は許す
    let uncovered = bounds.top() + px(1.) >= uncovered_top
        && numbers_right.is_none_or(|right| bounds.left() >= right);
    if whole && uncovered {
        Ok(bounds.center())
    } else {
        Err(format!(
            "cell {name} is not wholly shown: cut off, or under the column or row headers"
        ))
    }
}

/// 見えている `kind` の要素（行番号）のうち最も外の端（`edge` で選ぶ）。なければ `None`
fn edge_of(
    snapshots: &[gpui_kit::test::ElementSnapshot],
    kind: &str,
    edge: impl Fn(&gpui_kit::Bounds<Pixels>) -> Pixels,
) -> Option<Pixels> {
    snapshots
        .iter()
        .filter(|element| element.visible())
        .filter(|element| {
            matches!(element.path().last(), Some(ElementId::NamedInteger(named, _)) if named == kind)
        })
        .map(|element| edge(&element.bounds()))
        .reduce(Ord::max)
}

/// `at` がウインドウの中で、`element` の上に並ぶ要素（覚えているもの）からはみ出していないか。
/// 上流は描いたあとの切り取り（クリップ）や重なりを外に見せないので、親の要素の枠で近く確かめる。
/// 親の枠とまったく重ならない要素は、親の外に描くもの（ボタンから開くメニューのように、後から上に描くもの）と
/// みなして、その親では確かめない。ほかの要素が上に重なっているかは見られないので、押したあとはログで確かめる
fn is_unclipped(
    window: &Window,
    snapshots: &[gpui_kit::test::ElementSnapshot],
    element: &gpui_kit::test::ElementSnapshot,
    at: Point<Pixels>,
) -> bool {
    let viewport = window.viewport_size();
    let in_window =
        at.x >= px(0.) && at.y >= px(0.) && at.x < viewport.width && at.y < viewport.height;
    let path = element.path();
    let bounds = element.bounds();
    in_window
        && snapshots
            .iter()
            .filter(|parent| parent.path().len() < path.len() && path.starts_with(parent.path()))
            .filter(|parent| parent.bounds().intersects(&bounds))
            .all(|parent| parent.bounds().contains(&at))
}

/// `scope` の語が、`path` の中にこの順で（飛び飛びでよい）並んでいるか
fn is_in_order(scope: &[ElementId], path: &[ElementId]) -> bool {
    let mut path = path.iter();
    scope.iter().all(|word| path.any(|id| id == word))
}

/// `HOME` の中でファイルの中身を写す（ほかのアプリがファイルを書き換えた、の代わり）。書き込むだけなので、
/// 写し先のアクセス権（読み取り専用など）は変えない
fn copy_in_home(from: &str, to: &str) -> Result<(), String> {
    let home = crate::paths::home().ok_or("HOME is not set")?;
    let from = home.join(scene::check_home_path(from)?);
    let to = home.join(scene::check_home_path(to)?);
    std::fs::read(&from)
        .and_then(|bytes| std::fs::write(&to, bytes))
        .map_err(|error| format!("copy {} {}: {error}", from.display(), to.display()))
}

/// 場面の名前付きパイプ（`fifo = true`）を書く側で開いてすぐ閉じ、読む側の `open` で止まっている I/O ワーカーの
/// スレッドを起こす（場面の終わり。読む側は空のファイルとして読み終える）。読む側がいなければ、書く側の `open` が
/// 戻らないので、パイプごとに自分のスレッドで開く（プロセスが終わると一緒に消える）。名前は作業フォルダ（今の
/// フォルダ）からの相対パス
fn wake_fifos(scene: &Scene) {
    for file in &scene.files {
        if file.content != scene::FileContent::Fifo {
            continue;
        }
        let path = std::path::PathBuf::from(&file.name);
        let _ = std::thread::Builder::new()
            .name("scene fifo".to_string())
            .spawn(move || {
                let _ = std::fs::OpenOptions::new().write(true).open(path);
            });
    }
}

/// まだ読んでいるもの 1 つを、場面を止める文に入れる形にする（ファイルは名前だけ）
fn describe_reading(reading: &StillReading) -> String {
    match reading {
        StillReading::Arguments => "the names of the arguments".to_string(),
        StillReading::Tab(Some(path)) => path.file_name().map_or_else(
            || path.display().to_string(),
            |name| name.to_string_lossy().into_owned(),
        ),
        StillReading::Tab(None) => "an untitled or diff tab".to_string(),
    }
}

/// 場面のボタンを GPUI のボタンにする
fn mouse_button(button: Button) -> MouseButton {
    match button {
        Button::Left => MouseButton::Left,
        Button::Right => MouseButton::Right,
        Button::Middle => MouseButton::Middle,
    }
}

/// 場面の座標（論理ピクセル）
fn position([x, y]: [f64; 2]) -> Point<Pixels> {
    point(logical(x), logical(y))
}

/// 場面に書いた長さ（論理ピクセル）を GPUI の長さにする
#[expect(
    clippy::cast_possible_truncation,
    reason = "画面の中の座標と大きさ（数千ピクセルまで）なので、f32 で足りる"
)]
fn logical(value: f64) -> Pixels {
    px(value as f32)
}

/// 場面のキーを GPUI の打鍵にする
fn keystroke(press: &KeyPress) -> Keystroke {
    Keystroke {
        modifiers: modifiers(&press.modifiers),
        key: press.key.clone(),
        key_char: press.key_char.clone(),
    }
}

/// 修飾キーの並びを GPUI の形にする
fn modifiers(held: &[Modifier]) -> Modifiers {
    Modifiers {
        control: held.contains(&Modifier::Control),
        alt: held.contains(&Modifier::Alt),
        shift: held.contains(&Modifier::Shift),
        platform: held.contains(&Modifier::Super),
        function: false,
    }
}

/// 今のログで `text` を含む行の数（ログを書いていなければ 0）
fn log_lines_with(text: &str) -> usize {
    current_log()
        .lines()
        .filter(|line| line.contains(text))
        .count()
}

/// 今のログの中身（書いていない・読めなければ空）。ログの書き手のスレッドが、ここまでに書いた行をファイルに
/// 書き終えるのを待ってから読む（待たないと、直前の手順が書いた行がまだファイルにないことがある）
fn current_log() -> String {
    crate::logger::current_file()
        .and_then(|file| {
            log::logger().flush();
            std::fs::read_to_string(file).ok()
        })
        .unwrap_or_default()
}
