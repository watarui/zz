//! 場面（`scenes/<名前>.toml`）を、ウインドウを出さずに zz のプロセスの中で流し、絵を撮る（macOS。`scene-player` の feature）。
//!
//! `cargo xtask shot-mac` が、一時フォルダを `HOME` にして、場面のファイル（[`zz_scene::PLAY_SCENE_ENV`]）と
//! 出力のフォルダ（[`zz_scene::PLAY_OUT_ENV`]）を環境変数で渡して起動する。引数・設定・ログ・セッションは
//! ふつうの起動と同じ道（[`super::Startup::prepare`]・[`crate::logger`]）で読む。違うのはウインドウだけで、
//! 上流の試験用の土台（`HeadlessAppContext`）の上に作る。描画（Metal）とフォント（Core Text）は本物で、
//! 画面には出ない。OS へキーやクリックを送らず、ウインドウへ直に渡す。
//!
//! - 時間: 時計は試験用の時計（`advance_clock` で進める）。キーの間・`after`・`wait` は時計を進めて待つ。
//!   本物の時間を待つのは `wait_log` の見直しの間だけ（外のプロセスやファイルを待つため）
//! - 本物の時間（`Instant`）でキーの間を測るものは、実機と同じには再現しない。時計を進めても本物の時間は
//!   ほとんど経たないので、間が空いていないと見える: Vim の挿入モードの `jk`（`vim_effects.rs` の
//!   `started.elapsed()`。間が空いても `jk` が Esc になりうる）、表の `escape_timeout_ms`、カーソルの点滅の位相
//!   （撮るたびに点いているか消えているかが実機と合わないことがある）
//! - キー: 場面の `keys.mac`（どの OS でも同じなら `keys`）をそのまま渡す。読み替えはせず、キーの割り当ても
//!   ふつうの起動と同じまま（macOS だけの割り当てがあれば、それが受ける）。`keys.mac` がなければ場面を止める
//! - 絵: 倍率 2（Retina）。`NN-<名前>.png` と `result.txt`・`zz.log` を出力のフォルダに書く
//! - できない手順（sway の命令のうち、ファイルの写しと画面の大きさの変更のほか）は、その場面をそこで止める（`ABORT`）
//! - `HOME` が一時フォルダ（[`std::env::temp_dir`]）の中でなければ流さない。場面は設定・セッションを書き換えるので、
//!   ふだんの `HOME` で流すと利用者の設定を壊す
//!
//! Mac の描画は main スレッドでしか作れないので、libtest の `#[test]` からは流せない。

use std::ffi::OsString;
use std::fmt::Write as _;
use std::path::{Component, Path};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    AnyWindowHandle, AppContext as _, HeadlessAppContext, InputEvent as _, Keystroke, Modifiers,
    ModifiersChangedEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels,
    Point, ScrollDelta, ScrollEvent, Window, point, px, size,
};
use zz_core::cli::{self, Invocation, Request};
use zz_scene::keys::{KeyPress, Modifier, Press};
use zz_scene::scene::{self, Button, Os, Scene, Step};

use crate::workspace::Workspace;

/// 絵の倍率（macOS の Retina の画面と同じ）
const SCALE: f32 = 2.0;

/// 1 打鍵ごとに進める時計（実機の打鍵の間に近い）
const STROKE_GAP: Duration = Duration::from_millis(30);

/// `wait_log` でログを見直す間（時計を進める分）
const LOG_POLL: Duration = Duration::from_millis(50);

/// `wait_log` でログを見直す間に、本物の時間を待つ分（外のプロセスやファイルの書き込みを待つ）
const LOG_POLL_REAL: Duration = Duration::from_millis(10);

/// 打鍵や時計を進めたあと、次のフレームの仕事がなくなるまで描く回数の上限（点滅などで仕事が尽きないときのため）
const MAX_FRAMES: usize = 8;

/// 1 回のホイールの目盛りで動く行の数（Linux の GPUI と同じ）
const WHEEL_LINES: f32 = 3.0;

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
    check_home()?;
    let scene = zz_scene::load_file(scene_file)?;
    let requests = match cli::parse(arguments) {
        Ok(Invocation::Run(requests)) => requests,
        Ok(_) => return Err("the scene's `open` must open files".to_string()),
        Err(error) => return Err(format!("the scene's `open`: {error}")),
    };
    std::fs::create_dir_all(out).map_err(|error| format!("{}: {error}", out.display()))?;
    crate::instrument::started();
    crate::logger::init();
    let mut report = Report::new(&scene);
    match Player::start(&scene, &requests) {
        Ok(mut player) => {
            if let Err(error) = player.play(&scene, out, &mut report) {
                let _ = writeln!(report.text, "ABORT {error}");
                report.aborted = Some(error);
            }
        }
        Err(error) => {
            let _ = writeln!(report.text, "ABORT {error}");
            report.aborted = Some(error);
        }
    }
    report.finish(out);
    Ok(report.passed())
}

/// `HOME` が一時フォルダの中にあること（場面は設定・セッション・ログを `HOME` の下に書くので、ふだんの `HOME` では
/// 流さない）。リンクをたどった本当の場所で比べる（macOS の一時フォルダは `/var` → `/private/var` のリンクの下）
fn check_home() -> Result<(), String> {
    let home = crate::paths::home().ok_or("HOME is not set")?;
    let temp = std::env::temp_dir();
    let real = |path: &Path| {
        path.canonicalize()
            .map_err(|error| format!("{}: {error}", path.display()))
    };
    if real(&home)?.starts_with(real(&temp)?) {
        Ok(())
    } else {
        Err(format!(
            "refusing to play a scene with HOME={}: the scene writes settings and sessions under HOME, \
             so HOME must be a folder inside {} (run it through `cargo xtask shot-mac`)",
            home.display(),
            temp.display()
        ))
    }
}

/// 1 場面の結果（`result.txt` の形は Linux の `cargo xtask shot` と同じ）
struct Report {
    text: String,
    failed: usize,
    done: usize,
    aborted: Option<String>,
}

impl Report {
    fn new(scene: &Scene) -> Self {
        Self {
            text: format!("about: {}\n", scene.about),
            failed: 0,
            done: 0,
            aborted: None,
        }
    }

    fn passed(&self) -> bool {
        self.failed == 0 && self.aborted.is_none()
    }

    fn summary(&self) -> String {
        match &self.aborted {
            Some(reason) => format!("aborted after {} steps: {reason}", self.done),
            None if self.failed > 0 => format!("{} of {} steps failed", self.failed, self.done),
            None => format!("{} steps", self.done),
        }
    }

    /// ログを写し、`result.txt` を書く
    fn finish(&mut self, out: &Path) {
        if let Some(log) = crate::logger::current_file() {
            log::logger().flush();
            let _ = std::fs::copy(log, out.join("zz.log"));
        }
        let verdict = if self.passed() { "ok" } else { "FAIL" };
        let _ = writeln!(self.text, "result: {verdict} ({})", self.summary());
        let path = out.join("result.txt");
        if let Err(error) = std::fs::write(&path, &self.text) {
            eprintln!("zz: {}: {error}", path.display());
        }
    }
}

/// 手順の結果: 外の `Err` は続けられない失敗、内の `Err` はその手順だけの失敗（ログの確かめ）
type StepOutcome = Result<Result<String, String>, String>;

/// 画面を出さないウインドウと、そこへ渡す入力
struct Player {
    cx: HeadlessAppContext,
    window: AnyWindowHandle,
    /// マウスの今の場所（論理ピクセル）
    mouse: Point<Pixels>,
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
        let startup = cx.update(|cx| {
            gpui_kit::init(cx);
            crate::highlight::register_grammars();
            super::Startup::prepare(requests, cx)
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
                    session,
                } = startup;
                let workspace = cx.new(|cx| {
                    let mut workspace =
                        Workspace::new(config, session, launch, &problems, host, window, cx);
                    for failure in workspace.open_on_launch(&requests, receiver, window, cx) {
                        eprintln!("zz: {failure}");
                    }
                    workspace
                });
                cx.new(|cx| gpui_kit::base::Root::new(workspace, window, cx))
            })
            .map_err(|error| format!("cannot open the window: {error}"))?;
        let window: AnyWindowHandle = handle.into();
        cx.simulate_window_scale_factor_change(window, SCALE);
        let mut player = Self {
            cx,
            window,
            mouse: point(width / 2., height / 2.),
        };
        player.with_window(|window, _| window.activate_window())?;
        player.settle()?;
        player.pass(Duration::from_millis(scene.startup_wait_ms))?;
        Ok(player)
    }

    /// 手順を順に行う。途中で続けられなくなったら `Err`（ログの確かめが落ちても続ける）
    fn play(&mut self, scene: &Scene, out: &Path, report: &mut Report) -> Result<(), String> {
        let deadline = Instant::now() + Duration::from_secs(scene.timeout_secs);
        for (index, step) in scene.steps.iter().enumerate() {
            let number = index + 1;
            if Instant::now() > deadline {
                return Err(format!(
                    "the scene took longer than {} s",
                    scene.timeout_secs
                ));
            }
            let outcome = self.act(scene, step, number, out)?;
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
    fn act(&mut self, scene: &Scene, step: &Step, number: usize, out: &Path) -> StepOutcome {
        match step {
            Step::Keys {
                keys,
                repeat,
                after_ms,
            } => {
                // `keys.mac` がなければ場面を止める（飛ばすと、思った画面にならないまま先へ進む）
                let text = keys.for_os(Os::Mac)?;
                for _ in 0..*repeat {
                    for stroke in &text.strokes {
                        self.press(&stroke.press())?;
                        self.pass(STROKE_GAP)?;
                    }
                }
                self.pass(Duration::from_millis(*after_ms))?;
            }
            Step::Click {
                at,
                button,
                after_ms,
            } => {
                self.click(*at, *button)?;
                self.pass(Duration::from_millis(*after_ms))?;
            }
            Step::Move { at, after_ms } => {
                self.move_to(*at)?;
                self.pass(Duration::from_millis(*after_ms))?;
            }
            Step::Wheel {
                notches,
                at,
                after_ms,
            } => {
                if let Some(at) = at {
                    self.move_to(*at)?;
                }
                self.wheel(*notches)?;
                self.pass(Duration::from_millis(*after_ms))?;
            }
            Step::Wait(ms) => self.pass(Duration::from_millis(*ms))?,
            Step::Shot(name) => {
                let file = scene::shot_file_name(number, name);
                self.shot(&out.join(&file))?;
                return Ok(Ok(format!(" -> {file}")));
            }
            Step::Log(text) => {
                return Ok(if log_lines_with(text) > 0 {
                    Ok(String::new())
                } else {
                    Err("not in the log".to_string())
                });
            }
            Step::WaitLog {
                text,
                count,
                timeout_ms,
            } => return self.wait_log(text, *count, *timeout_ms),
            Step::Sway { command, after_ms } => {
                self.sway(scene, command)?;
                self.pass(Duration::from_millis(*after_ms))?;
            }
        }
        Ok(Ok(String::new()))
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

    /// マウスをそこへ動かし、ボタンを押して離す
    fn click(&mut self, at: [f64; 2], button: Button) -> Result<(), String> {
        self.move_to(at)?;
        let position = self.mouse;
        let button = match button {
            Button::Left => MouseButton::Left,
            Button::Right => MouseButton::Right,
            Button::Middle => MouseButton::Middle,
        };
        self.with_window(|window, cx| {
            let modifiers = window.modifiers();
            window.dispatch_event(
                MouseDownEvent {
                    button,
                    position,
                    modifiers,
                    click_count: 1,
                    first_mouse: false,
                }
                .to_platform_input(),
                cx,
            );
        })?;
        self.settle()?;
        self.with_window(|window, cx| {
            let modifiers = window.modifiers();
            window.dispatch_event(
                MouseUpEvent {
                    button,
                    position,
                    modifiers,
                    click_count: 1,
                }
                .to_platform_input(),
                cx,
            );
        })?;
        self.settle()
    }

    /// 今のマウスの場所でホイールを回す（正は下へ。1 目盛りずつ）
    fn wheel(&mut self, notches: i32) -> Result<(), String> {
        let position = self.mouse;
        let lines = if notches > 0 {
            -WHEEL_LINES
        } else {
            WHEEL_LINES
        };
        for _ in 0..notches.unsigned_abs() {
            self.with_window(|window, cx| {
                let modifiers = window.modifiers();
                window.dispatch_event(
                    ScrollEvent {
                        position,
                        delta: ScrollDelta::Lines(point(0., lines)),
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

    /// 絵を撮って PNG に書く
    fn shot(&mut self, path: &Path) -> Result<(), String> {
        self.settle()?;
        self.with_window(TestWindowExt::render_frame)?;
        let image = self
            .cx
            .capture_screenshot(self.window)
            .map_err(|error| format!("cannot capture the window: {error}"))?;
        image
            .save(path)
            .map_err(|error| format!("{}: {error}", path.display()))
    }

    /// ログにその文字列を含む行が `count` 行になるまで待つ。あきらめるのは、試験用の時計と本物の時間の
    /// 両方で `timeout_ms` を過ぎたとき。時計だけだと、本物の時間がかかる仕事（外のプロセス・ファイルの
    /// 書き込み・別のスレッドの読み込み）を待ちきれずに落ちる（1 回の見直しで本物の時間は
    /// [`LOG_POLL_REAL`] しか待たないので、時計の `timeout_ms` は本物の時間ではその 1/5 ほどで尽きる）。
    /// 本物の時間だけだと、時計で動くもの（`after` のような遅らせた仕事）が進まない
    fn wait_log(&mut self, text: &str, count: usize, timeout_ms: u64) -> StepOutcome {
        let limit = Duration::from_millis(timeout_ms);
        let started = Instant::now();
        let mut waited = Duration::ZERO;
        loop {
            let found = log_lines_with(text);
            if found >= count {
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

    /// sway の命令のうち、プロセスの中でできるもの: ファイルの写し（`exec cp <元> <先>`。`HOME` からの相対パス）と、
    /// 画面の大きさの変更（`output <名前> resolution <幅>x<高さ>`。ピクセルは場面の `scale` の倍率のもの）
    fn sway(&mut self, scene: &Scene, command: &str) -> Result<(), String> {
        let words: Vec<&str> = command.split_whitespace().collect();
        match words.as_slice() {
            ["exec", "cp", from, to] => {
                let home = crate::paths::home().ok_or("HOME is not set")?;
                let (from, to) = (inside_home(&home, from)?, inside_home(&home, to)?);
                std::fs::copy(&from, &to)
                    .map(drop)
                    .map_err(|error| format!("cp {} {}: {error}", from.display(), to.display()))
            }
            ["output", _, "resolution", resolution, ..] => {
                let (width, height) = resolution
                    .split_once('x')
                    .and_then(|(width, height)| {
                        Some((width.parse::<f64>().ok()?, height.parse::<f64>().ok()?))
                    })
                    .ok_or_else(|| format!("unsupported resolution {resolution:?}"))?;
                let new_size = size(logical(width / scene.scale), logical(height / scene.scale));
                self.with_window(|window, _| window.resize(new_size))?;
                // 試験用のウインドウは大きさの変更を知らせないので、倍率の変化として知らせて描き直させる
                self.cx
                    .simulate_window_scale_factor_change(self.window, SCALE);
                self.settle()
            }
            _ => Err(format!(
                "unsupported on macOS: sway {command:?} (only `exec cp` and `output … resolution`)"
            )),
        }
    }
}

/// `HOME` からの相対パスを `HOME` の下のパスにする（絶対パスや `..` で `HOME` の外へ出るものは失敗）
fn inside_home(home: &Path, relative: &str) -> Result<std::path::PathBuf, String> {
    let path = Path::new(relative);
    if path
        .components()
        .all(|component| matches!(component, Component::Normal(_) | Component::CurDir))
    {
        Ok(home.join(path))
    } else {
        Err(format!(
            "`exec cp` takes paths relative to HOME without `..`: {relative:?}"
        ))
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
    crate::logger::current_file()
        .and_then(|file| std::fs::read_to_string(file).ok())
        .map_or(0, |log| {
            log.lines().filter(|line| line.contains(text)).count()
        })
}
