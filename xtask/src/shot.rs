//! `cargo xtask shot`: 画面のない sway の中で本物の zz を起動し、キーやクリックを送って絵を撮る（Linux だけ）。
//!
//! ```sh
//! nix develop -c cargo xtask shot                    # scenes/ の場面を全部
//! nix develop -c cargo xtask shot key-guide-top      # 名前を選んで
//! nix develop -c cargo xtask shot --release …        # release のバイナリで（既定は dev。絵は同じで、作るのが速い）
//! nix develop -c cargo xtask shot --keep …           # 一時フォルダを消さずに残す（場所を出す）
//! ```
//!
//! 流れ（1 場面 = zz の 1 回の起動）: zz を作る → 一時フォルダにファイルと設定を書く → 画面のない sway を起動 →
//! 仮想のキーボードとマウスをつなぐ → `ZZ_LOG=debug` で zz を起動 → ウインドウが出るのを待つ → 手順を順に行う →
//! zz と sway を PID で止める → 出力をまとめる。
//!
//! 出力は `target/shots/<場面>/`: `NN-<名前>.png`（`NN` は手順の番号）、`zz.log`（その起動のログ）、`result.txt`
//! （手順ごとに通ったか）、`sway.log` と `zz.stderr.txt`（調べるとき用）。ログの確かめが 1 つでも落ちたら、
//! 終了コードは 0 以外。
//!
//! 道具（`sway`・`grim`・`swaymsg`）は flake の devShell にある。CI では流さない（GPU が要る）。
//! 場面の書き方は [`scene`]、キーの書き方は [`keys`]。

mod input;
mod keys;
#[cfg(test)]
mod log_text;
mod scene;
mod session;

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread::sleep;
use std::time::{Duration, Instant};

use input::Input;
use scene::{Scene, Step};
use session::{Dirs, Session};

/// 使い方
pub const USAGE: &str = "usage: cargo xtask shot [--release] [--keep] [scene…]";

/// ウインドウが出るのを待つ上限
const WINDOW_WAIT: Duration = Duration::from_secs(30);

/// ログを読み直す間
const POLL: Duration = Duration::from_millis(50);

/// sway の出力の名前（headless の 1 枚目）
const OUTPUT: &str = "HEADLESS-1";

/// 一時フォルダを置く場所。`TMPDIR` は `nix develop` が起動ごとに変える（`/tmp/nix-shell.XXXX`）ので使わず、
/// `/tmp` に決める。Ctrl-C などで前の起動が残したものを次の起動で消せ、ソケットのパスも短く保てる
const TEMP_BASE: &str = "/tmp";

/// 一時フォルダの名前の頭（`zz-shot-<xtask の PID>-<場面の番号>`）
const TEMP_PREFIX: &str = "zz-shot-";

/// 場面を流す。全部通れば `Ok(true)`
pub fn run(args: &[String]) -> Result<bool, String> {
    let options = Options::parse(args)?;
    let root = super::root();
    let scenes = load_scenes(&root.join("scenes"), &options.names)?;
    check_tools()?;
    let binary = build_zz(&root, options.release)?;
    remove_stale_temp_dirs();
    let mut all_passed = true;
    for (index, (name, scene)) in scenes.iter().enumerate() {
        let out = root.join("target").join("shots").join(name);
        let temp =
            Path::new(TEMP_BASE).join(format!("{TEMP_PREFIX}{}-{index}", std::process::id()));
        let started = Instant::now();
        let report = run_scene(scene, &binary, &out, &temp);
        if options.keep {
            println!("kept {}", temp.display());
        } else if let Err(error) = session::remove_dir(&temp) {
            eprintln!("xtask: {error}");
        }
        let summary = report.summary();
        println!(
            "{} {name}: {summary} ({:.1} s) -> {}",
            if report.passed() { "ok  " } else { "FAIL" },
            started.elapsed().as_secs_f64(),
            out.display()
        );
        all_passed &= report.passed();
    }
    Ok(all_passed)
}

/// コマンドの引数
struct Options {
    release: bool,
    keep: bool,
    names: Vec<String>,
}

impl Options {
    fn parse(args: &[String]) -> Result<Self, String> {
        let mut options = Self {
            release: false,
            keep: false,
            names: Vec::new(),
        };
        for arg in args {
            match arg.as_str() {
                "--release" => options.release = true,
                "--keep" => options.keep = true,
                flag if flag.starts_with('-') => {
                    return Err(format!("unknown option {flag}\n{USAGE}"));
                }
                name => options
                    .names
                    .push(name.trim_end_matches(".toml").to_string()),
            }
        }
        Ok(options)
    }
}

/// `scenes/*.toml` を名前の順に読む（`names` が空なら全部）
fn load_scenes(dir: &Path, names: &[String]) -> Result<Vec<(String, Scene)>, String> {
    let all = scene_names(dir)?;
    for name in names {
        if !all.contains(name) {
            return Err(format!(
                "no scene {name:?} in {} (have: {})",
                dir.display(),
                all.join(", ")
            ));
        }
    }
    all.into_iter()
        .filter(|name| names.is_empty() || names.contains(name))
        .map(|name| {
            let path = dir.join(format!("{name}.toml"));
            let source = fs::read_to_string(&path)
                .map_err(|error| format!("{}: {error}", path.display()))?;
            let scene =
                scene::parse(&source).map_err(|error| format!("{}: {error}", path.display()))?;
            Ok((name, scene))
        })
        .collect()
}

/// フォルダにある場面の名前（`.toml` を除いた名前。並べて返す）
fn scene_names(dir: &Path) -> Result<Vec<String>, String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .map_err(|error| format!("{}: {error}", dir.display()))?
        .filter_map(Result::ok)
        .filter_map(|entry| {
            entry
                .file_name()
                .to_str()?
                .strip_suffix(".toml")
                .map(str::to_string)
        })
        .collect();
    names.sort();
    Ok(names)
}

/// 前の起動が残した一時フォルダ（作った xtask がもう動いていないもの）を消す
fn remove_stale_temp_dirs() {
    let Ok(entries) = fs::read_dir(TEMP_BASE) else {
        return;
    };
    for entry in entries.filter_map(Result::ok) {
        let Some(pid) = entry.file_name().to_str().and_then(temp_dir_owner) else {
            continue;
        };
        if !Path::new("/proc").join(pid.to_string()).exists() {
            // ほかの人のものなどで消せなければ、そのままにする
            let _ = session::remove_dir(&entry.path());
        }
    }
}

/// 一時フォルダの名前から、作った xtask の PID を読む（`zz-shot-<PID>-<番号>` の形でなければ `None`）
fn temp_dir_owner(name: &str) -> Option<u32> {
    let (pid, index) = name.strip_prefix(TEMP_PREFIX)?.split_once('-')?;
    index.parse::<usize>().ok()?;
    pid.parse().ok()
}

/// 道具がそろっているか（devShell の外で動かしたときに、分かりやすく止める）
fn check_tools() -> Result<(), String> {
    for tool in ["sway", "swaymsg", "grim", "timeout", "kill"] {
        let found = std::env::var_os("PATH")
            .is_some_and(|path| std::env::split_paths(&path).any(|dir| dir.join(tool).is_file()));
        if !found {
            return Err(format!("{tool} is not on PATH; run inside `nix develop`"));
        }
    }
    Ok(())
}

/// zz を作り、バイナリの場所を返す
fn build_zz(root: &Path, release: bool) -> Result<PathBuf, String> {
    let mut command = Command::new(env!("CARGO"));
    command.args(["build", "--package", "zz"]).current_dir(root);
    if release {
        command.arg("--release");
    }
    let status = command
        .status()
        .map_err(|error| format!("cargo: {error}"))?;
    if !status.success() {
        return Err(format!("cargo build failed ({status})"));
    }
    let target =
        std::env::var_os("CARGO_TARGET_DIR").map_or_else(|| root.join("target"), PathBuf::from);
    Ok(target
        .join(if release { "release" } else { "debug" })
        .join("zz"))
}

/// 1 場面の結果
struct Report {
    /// `result.txt` の中身
    text: String,
    /// 落ちた手順の数
    failed: usize,
    /// 行った手順の数
    done: usize,
    /// 途中で止まったときの理由
    aborted: Option<String>,
}

impl Report {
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
}

/// 1 場面を流し、出力を `out` にまとめる
fn run_scene(scene: &Scene, binary: &Path, out: &Path, temp: &Path) -> Report {
    let mut report = Report {
        text: format!("about: {}\n", scene.about),
        failed: 0,
        done: 0,
        aborted: None,
    };
    if let Err(error) = session::remove_dir(out).and_then(|()| {
        fs::create_dir_all(out).map_err(|error| format!("{}: {error}", out.display()))
    }) {
        report.aborted = Some(error);
        return report;
    }
    let dirs = match prepare(scene, temp) {
        Ok(dirs) => dirs,
        Err(error) => {
            report.aborted = Some(error);
            return finish(report, out, None);
        }
    };
    if let Err(error) = play(scene, binary, out, &dirs, &mut report) {
        let _ = writeln!(report.text, "ABORT {error}");
        report.aborted = Some(error);
    }
    finish(report, out, Some(&dirs))
}

/// 一時フォルダを作り、場面のファイルと設定を書く
fn prepare(scene: &Scene, temp: &Path) -> Result<Dirs, String> {
    let dirs = Dirs::create(temp.to_path_buf())?;
    for file in &scene.files {
        let path = dirs.work.join(&file.name);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|error| format!("{}: {error}", parent.display()))?;
        }
        fs::write(&path, &file.text).map_err(|error| format!("{}: {error}", path.display()))?;
        if file.read_only {
            session::set_mode(&path, 0o444)?;
        }
    }
    if let Some(config) = &scene.config {
        let dir = dirs.config.join("zz");
        fs::create_dir_all(&dir).map_err(|error| format!("{}: {error}", dir.display()))?;
        let path = dir.join("config.toml");
        fs::write(&path, config).map_err(|error| format!("{}: {error}", path.display()))?;
    }
    Ok(dirs)
}

/// sway の設定（画面の大きさだけを決め、ほかの飾りは出さない）
fn sway_config(scene: &Scene) -> String {
    let [width, height] = scene
        .size
        .map(|side| (f64::from(side) * scene.scale).round());
    format!(
        "output {OUTPUT} resolution {width}x{height} scale {scale}\n\
         default_border none\n\
         default_floating_border none\n\
         xwayland disable\n\
         swaynag_command -\n\
         focus_follows_mouse no\n",
        scale = scene.scale
    )
}

/// sway と zz を起動して、手順を順に行う。途中で続けられなくなったら `Err`（ログの確かめが落ちても続ける）
fn play(
    scene: &Scene,
    binary: &Path,
    out: &Path,
    dirs: &Dirs,
    report: &mut Report,
) -> Result<(), String> {
    let mut session = Session::start_sway(
        dirs,
        &sway_config(scene),
        scene.timeout_secs,
        &out.join("sway.log"),
    )?;
    // zz より先につなぐ（席にキーボードがある状態で zz を起動する）
    let mut input = Input::connect(
        &session.wayland_socket,
        &dirs.root.join("keymap.xkb"),
        scene.size,
    )?;
    session.start_zz(
        dirs,
        binary,
        &scene.open,
        &scene.log_level,
        &out.join("zz.stderr.txt"),
    )?;
    wait_for_window(&mut session)?;
    sleep(Duration::from_millis(scene.startup_wait_ms));
    let deadline = Instant::now() + Duration::from_secs(scene.timeout_secs);
    for (index, step) in scene.steps.iter().enumerate() {
        let number = index + 1;
        if Instant::now() > deadline {
            return Err(format!(
                "the scene took longer than {} s",
                scene.timeout_secs
            ));
        }
        if let Some(status) = session.zz_exited() {
            return Err(format!("zz exited before step {number} ({status})"));
        }
        let outcome = act(step, number, &mut session, &mut input, dirs, out)?;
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
    session.stop();
    Ok(())
}

/// 手順の結果: 外の `Err` は続けられない失敗、内の `Err` はその手順だけの失敗（ログの確かめ）
type StepOutcome = Result<Result<String, String>, String>;

/// 手順を 1 つ行う
fn act(
    step: &Step,
    number: usize,
    session: &mut Session,
    input: &mut Input,
    dirs: &Dirs,
    out: &Path,
) -> StepOutcome {
    match step {
        Step::Keys {
            strokes,
            repeat,
            after_ms,
            ..
        } => {
            for _ in 0..*repeat {
                input.type_strokes(strokes)?;
            }
            sleep(Duration::from_millis(*after_ms));
        }
        Step::Click {
            at,
            button,
            after_ms,
        } => {
            input.click(*at, button.code())?;
            sleep(Duration::from_millis(*after_ms));
        }
        Step::Move { at, after_ms } => {
            input.move_to(*at)?;
            sleep(Duration::from_millis(*after_ms));
        }
        Step::Wheel {
            notches,
            at,
            after_ms,
        } => {
            if let Some(at) = at {
                input.move_to(*at)?;
            }
            input.wheel(*notches)?;
            sleep(Duration::from_millis(*after_ms));
        }
        Step::Wait(ms) => sleep(Duration::from_millis(*ms)),
        Step::Shot(name) => {
            let file = scene::shot_file_name(number, name);
            grim(dirs, &session.wayland_socket, &out.join(&file))?;
            return Ok(Ok(format!(" -> {file}")));
        }
        Step::Log(text) => {
            return Ok(if log_lines_with(&dirs.zz_log(), text) > 0 {
                Ok(String::new())
            } else {
                Err("not in the log".to_string())
            });
        }
        Step::WaitLog {
            text,
            count,
            timeout_ms,
        } => {
            let started = Instant::now();
            let limit = Duration::from_millis(*timeout_ms);
            loop {
                let found = log_lines_with(&dirs.zz_log(), text);
                if found >= *count {
                    break;
                }
                if started.elapsed() > limit {
                    return Ok(Err(if *count == 1 {
                        format!("not in the log after {timeout_ms} ms")
                    } else {
                        format!("{found} of {count} lines in the log after {timeout_ms} ms")
                    }));
                }
                sleep(POLL);
            }
            return Ok(Ok(format!(" (after {} ms)", started.elapsed().as_millis())));
        }
        Step::Sway { command, after_ms } => {
            session.swaymsg(&[command])?;
            sleep(Duration::from_millis(*after_ms));
        }
    }
    Ok(Ok(String::new()))
}

/// zz のウインドウが sway の木に出るまで待つ（出た = 最初の絵を描き終えた）
fn wait_for_window(session: &mut Session) -> Result<(), String> {
    let started = Instant::now();
    loop {
        if let Some(status) = session.zz_exited() {
            return Err(format!(
                "zz exited at startup ({status}); see zz.stderr.txt"
            ));
        }
        let tree = session.swaymsg(&["-t", "get_tree", "--raw"])?;
        let tree: serde_json::Value =
            serde_json::from_str(&tree).map_err(|error| format!("swaymsg get_tree: {error}"))?;
        if has_view(&tree) {
            return Ok(());
        }
        if started.elapsed() > WINDOW_WAIT {
            return Err(format!(
                "no zz window after {} s; see zz.stderr.txt",
                WINDOW_WAIT.as_secs()
            ));
        }
        sleep(Duration::from_millis(100));
    }
}

/// sway の木に、見えているウインドウ（プロセスの番号を持つ節）があるか
fn has_view(node: &serde_json::Value) -> bool {
    if node.get("pid").is_some_and(serde_json::Value::is_u64)
        && node.get("visible") == Some(&serde_json::Value::Bool(true))
    {
        return true;
    }
    ["nodes", "floating_nodes"].iter().any(|key| {
        node.get(key)
            .and_then(serde_json::Value::as_array)
            .is_some_and(|children| children.iter().any(has_view))
    })
}

/// 画面を撮る
fn grim(dirs: &Dirs, wayland_socket: &Path, path: &Path) -> Result<(), String> {
    let mut command = Command::new("grim");
    dirs.apply_env(&mut command);
    let socket_name = wayland_socket.file_name().ok_or("no wayland socket")?;
    let output = command
        .env("WAYLAND_DISPLAY", socket_name)
        .args(["-o", OUTPUT])
        .arg(path)
        .output()
        .map_err(|error| format!("grim: {error}"))?;
    if output.status.success() {
        Ok(())
    } else {
        Err(format!(
            "grim: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ))
    }
}

/// ログの中で `text` を含む行の数（まだファイルがなければ 0）
fn log_lines_with(log: &Path, text: &str) -> usize {
    fs::read_to_string(log).map_or(0, |log| count_lines_with(&log, text))
}

/// `log` の中で `text` を含む行の数
fn count_lines_with(log: &str, text: &str) -> usize {
    log.lines().filter(|line| line.contains(text)).count()
}

/// zz のログを写し、`result.txt` を書く
fn finish(mut report: Report, out: &Path, dirs: Option<&Dirs>) -> Report {
    if let Some(dirs) = dirs {
        let _ = fs::copy(dirs.zz_log(), out.join("zz.log"));
    }
    let verdict = if report.passed() { "ok" } else { "FAIL" };
    let _ = writeln!(report.text, "result: {verdict} ({})", report.summary());
    let path = out.join("result.txt");
    if let Err(error) = fs::write(&path, &report.text) {
        eprintln!("xtask: {}: {error}", path.display());
    }
    report
}

#[cfg(test)]
mod tests {
    use super::*;

    /// リポジトリの場面は全部読めること（書き間違いを CI で見つける。流すのは手元だけ）
    #[test]
    fn every_scene_in_the_repository_parses() {
        let dir = crate::root().join("scenes");
        let scenes = load_scenes(&dir, &[]).unwrap();
        assert_ne!(scenes.len(), 0);
        for (name, scene) in &scenes {
            assert!(!scene.about.is_empty(), "{name}: about is empty");
        }
    }

    /// 場面がログで探す文字列は、zz の `src/` のどれかのログの書式から出うること（`src/` の文言を変えて場面を
    /// 直し忘れたら、流さなくても CI で分かる）
    #[test]
    fn every_logged_text_in_the_scenes_can_come_from_src() {
        let formats = log_text::log_formats(&crate::root().join("src"));
        assert!(formats.len() > 20, "ログの書式を読めていない");
        let scenes = load_scenes(&crate::root().join("scenes"), &[]).unwrap();
        let mut checked = 0;
        for (name, scene) in &scenes {
            for step in &scene.steps {
                let (Step::Log(text) | Step::WaitLog { text, .. }) = step else {
                    continue;
                };
                assert!(
                    formats
                        .iter()
                        .any(|format| log_text::can_contain(format, text)),
                    "{name}: {text:?} は src/ のどのログの書式からも出ない"
                );
                checked += 1;
            }
        }
        assert_ne!(checked, 0);
    }

    #[test]
    fn unknown_scene_names_are_errors() {
        let dir = crate::root().join("scenes");
        let error = load_scenes(&dir, &["no-such-scene".to_string()]).unwrap_err();
        assert!(error.contains("no-such-scene"), "{error}");
    }

    #[test]
    fn options() {
        let args = ["--keep", "a.toml", "b"].map(String::from);
        let options = Options::parse(&args).unwrap();
        assert!(options.keep && !options.release);
        assert_eq!(options.names, ["a", "b"]);
        assert!(Options::parse(&["--fast".to_string()]).is_err());
    }

    #[test]
    fn temp_dirs_name_their_owner() {
        assert_eq!(temp_dir_owner("zz-shot-1234-0"), Some(1234));
        assert_eq!(temp_dir_owner("zz-shot-1234-12"), Some(1234));
        assert_eq!(temp_dir_owner("zz-shot-1234"), None);
        assert_eq!(temp_dir_owner("zz-shot-abc-0"), None);
        assert_eq!(temp_dir_owner("zz-shot-1-x"), None);
        assert_eq!(temp_dir_owner("other-1234-0"), None);
    }

    #[test]
    fn counts_the_log_lines_with_the_text() {
        let log = "1.0 DEBUG band placed at Top\n2.0 DEBUG other\n3.0 DEBUG band placed at Top\n";
        assert_eq!(count_lines_with(log, "band placed at Top"), 2);
        assert_eq!(count_lines_with(log, "other"), 1);
        assert_eq!(count_lines_with(log, "missing"), 0);
        assert_eq!(count_lines_with("", "band"), 0);
    }

    #[test]
    fn sway_config_scales_the_output() {
        let mut scene = scene::parse("about = \"x\"\nsize = [640, 400]\nscale = 2.0").unwrap();
        assert!(sway_config(&scene).starts_with("output HEADLESS-1 resolution 1280x800 scale 2\n"));
        scene.scale = 1.0;
        assert!(sway_config(&scene).starts_with("output HEADLESS-1 resolution 640x400 scale 1\n"));
    }

    #[test]
    fn finds_a_visible_view_in_the_sway_tree() {
        let tree = serde_json::json!({
            "type": "root",
            "nodes": [{
                "type": "output",
                "nodes": [{
                    "type": "workspace",
                    "nodes": [],
                    "floating_nodes": [{ "type": "floating_con", "pid": 42, "visible": true }]
                }]
            }]
        });
        assert!(has_view(&tree));
        let hidden = serde_json::json!({ "nodes": [{ "pid": 42, "visible": false }] });
        assert!(!has_view(&hidden));
        assert!(!has_view(&serde_json::json!({ "nodes": [] })));
    }
}
