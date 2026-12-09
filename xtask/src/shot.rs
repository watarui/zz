//! `cargo xtask shot`: 場面（`scenes/*.toml`）を、ウインドウを出さずに zz のプロセスの中で流して絵を撮る（Linux と macOS）。
//!
//! ```sh
//! cargo xtask shot                    # scenes/ の場面を全部
//! cargo xtask shot key-guide-top      # 名前を選んで
//! cargo xtask shot --keep …           # 一時フォルダを消さずに残す（場所を出す）
//! cargo xtask shot --dir <フォルダ> …   # scenes/ でなく、そのフォルダの場面を流す（書きかけの場面を試す）
//! ```
//!
//! 流れ（1 場面 = zz の 1 回の起動）: zz を `scene-player` の feature 付きで作る → 一時フォルダにファイルと設定を書く →
//! その一時フォルダを `HOME` にして zz を起動し、場面のファイルと出力のフォルダを環境変数で渡す → zz が手順を流して
//! 絵と `result.txt` を書いて終わる。描画とフォントは本物で、画面には出ない。OS へキーやクリックは送らないので、
//! 画面収録やアクセシビリティの権限は要らない。手順の扱いは zz の `scene_player`。
//!
//! 描画は macOS は Metal、Linux は Vulkan。GPU のない Linux では、Mesa の CPU の Vulkan（lavapipe）に向ける
//! （`VK_DRIVER_FILES=<lvp_icd の json>`。環境変数はそのまま zz に渡る）。
//!
//! 出力は `target/shots/<場面>/`: `NN-<名前>.png`（倍率 2）、`zz.log`、`result.txt`、`zz.stderr.txt`。
//! ログの確かめが 1 つでも落ちた・ログに ERROR の行があった・途中で止まった場面があれば、終了コードは 0 以外。
//! 画面のスレッドが止まった回数（`perf.stall`）は場面を落とさず、終わりに全部の場面の分を足して出す。

use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

use zz_scene::Scene;
use zz_scene::log_check::STALLS_IN_RESULT;
use zz_scene::scene::FileContent;

/// 使い方
pub const USAGE: &str = "usage: cargo xtask shot [--keep] [--dir <folder>] [scene…]";

/// 場面の上限（`timeout`）に足す、起動と後始末の分
const STARTUP_ALLOWANCE: Duration = Duration::from_secs(60);

/// zz が終わったかを見直す間
const POLL: Duration = Duration::from_millis(50);

/// 子のプロセスに渡さない環境変数（利用者の設定・データのフォルダやログの細かさを、一時フォルダのものにするため）
const CLEARED_ENV: &[&str] = &[
    "XDG_CONFIG_HOME",
    "XDG_DATA_HOME",
    "XDG_STATE_HOME",
    "XDG_CACHE_HOME",
    "ZZ_LOG",
    "ZZ_SPANS_JSON",
];

/// 場面を流す。全部通れば `Ok(true)`
pub fn run(args: &[String]) -> Result<bool, String> {
    let options = Options::parse(args)?;
    let root = super::root();
    let scenes_dir = options.dir.clone().unwrap_or_else(|| root.join("scenes"));
    let scenes = zz_scene::load_dir(&scenes_dir, &options.names)?;
    let binary = build_zz(&root)?;
    let temp_base = std::env::temp_dir();
    let mut all_passed = true;
    // 画面のスレッドが止まった回数と、止まった場面
    let mut stalls = (0, Vec::new());
    for (index, (name, scene)) in scenes.iter().enumerate() {
        let out = root.join("target").join("shots").join(name);
        let temp = temp_base.join(format!("zz-shot-app-{}-{index}", std::process::id()));
        let started = Instant::now();
        let outcome = run_scene(
            scene,
            &scenes_dir.join(format!("{name}.toml")),
            &binary,
            &out,
            &temp,
        );
        if options.keep {
            println!("kept {}", temp.display());
        } else if let Err(error) = remove_dir(&temp) {
            eprintln!("xtask: {error}");
        }
        let (passed, summary) = match outcome {
            Ok(result) => result,
            Err(error) => (false, error),
        };
        let stalled = stalls_in(&out);
        if stalled > 0 {
            stalls.0 += stalled;
            stalls.1.push(name.as_str());
        }
        println!(
            "{} {name}: {summary} ({:.1} s) -> {}",
            if passed { "ok  " } else { "FAIL" },
            started.elapsed().as_secs_f64(),
            out.display()
        );
        all_passed &= passed;
    }
    // 止まっても場面は落とさない（GPU のない機械の描画では、製品の不具合でなくても止まりうる）。数だけ出す
    println!(
        "{STALLS_IN_RESULT}{} (UI thread stalls; not failures){}",
        stalls.0,
        if stalls.1.is_empty() {
            String::new()
        } else {
            format!(" in {}", stalls.1.join(", "))
        }
    );
    Ok(all_passed)
}

/// 場面の `result.txt` に書いた、画面のスレッドが止まり始めた回数（書いていなければ 0）
fn stalls_in(out: &Path) -> usize {
    fs::read_to_string(out.join("result.txt"))
        .unwrap_or_default()
        .lines()
        .find_map(|line| line.strip_prefix(STALLS_IN_RESULT)?.parse().ok())
        .unwrap_or(0)
}

/// コマンドの引数
struct Options {
    keep: bool,
    /// 場面のフォルダ（`None` なら `scenes/`）
    dir: Option<PathBuf>,
    names: Vec<String>,
}

impl Options {
    fn parse(args: &[String]) -> Result<Self, String> {
        let mut options = Self {
            keep: false,
            dir: None,
            names: Vec::new(),
        };
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--keep" => options.keep = true,
                "--dir" => {
                    let dir = args
                        .next()
                        .ok_or_else(|| format!("--dir needs a folder\n{USAGE}"))?;
                    options.dir = Some(PathBuf::from(dir));
                }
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

/// 場面を流す入口の付いた zz を作り、バイナリの場所を返す
fn build_zz(root: &Path) -> Result<PathBuf, String> {
    let status = Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()))
        .args(["build", "--package", "zz", "--features", "scene-player"])
        .current_dir(root)
        .status()
        .map_err(|error| format!("cargo: {error}"))?;
    if !status.success() {
        return Err(format!("cargo build failed ({status})"));
    }
    let target =
        std::env::var_os("CARGO_TARGET_DIR").map_or_else(|| root.join("target"), PathBuf::from);
    Ok(target.join("debug").join("zz"))
}

/// 1 場面を流す。結果は（通ったか・1 行のまとめ）
fn run_scene(
    scene: &Scene,
    scene_file: &Path,
    binary: &Path,
    out: &Path,
    temp: &Path,
) -> Result<(bool, String), String> {
    remove_dir(out)?;
    fs::create_dir_all(out).map_err(|error| format!("{}: {error}", out.display()))?;
    let scene_dir = scene_file.parent().unwrap_or_else(|| Path::new("."));
    let work = prepare(scene, scene_dir, temp)?;
    let stderr_path = out.join("zz.stderr.txt");
    let stderr = fs::File::create(&stderr_path)
        .map_err(|error| format!("{}: {error}", stderr_path.display()))?;
    let mut command = Command::new(binary);
    for name in CLEARED_ENV {
        command.env_remove(name);
    }
    let child = command
        .args(&scene.open)
        .current_dir(&work)
        .env("HOME", temp)
        .env("ZZ_LOG", &scene.log_level)
        .env(zz_scene::PLAY_SCENE_ENV, scene_file)
        .env(zz_scene::PLAY_OUT_ENV, out)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(stderr)
        .spawn()
        .map_err(|error| format!("{}: {error}", binary.display()))?;
    let limit = Duration::from_secs(scene.timeout_secs) + STARTUP_ALLOWANCE;
    let status = wait_with_limit(child, limit)?;
    let result = fs::read_to_string(out.join("result.txt")).unwrap_or_default();
    let summary = result
        .lines()
        .last()
        .and_then(|line| line.strip_prefix("result: "))
        .map(|verdict| {
            verdict
                .split_once(" (")
                .map_or(verdict, |(_, rest)| rest.trim_end_matches(')'))
                .to_string()
        });
    match summary {
        Some(summary) => Ok((status.success(), summary)),
        None => Ok((
            false,
            format!("zz ended without a result ({status}); see zz.stderr.txt"),
        )),
    }
}

/// 子が終わるのを待つ。上限を過ぎたら止める
fn wait_with_limit(mut child: Child, limit: Duration) -> Result<std::process::ExitStatus, String> {
    let started = Instant::now();
    loop {
        if let Some(status) = child.try_wait().map_err(|error| error.to_string())? {
            return Ok(status);
        }
        if started.elapsed() > limit {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!("zz did not finish in {} s", limit.as_secs()));
        }
        sleep(POLL);
    }
}

/// 一時フォルダ（zz の `HOME`）を作り、作業フォルダ（`~/work`）に場面のファイルを、`~/.config/zz/` に設定を書く。
/// `source` のファイルは、場面のファイルのあるフォルダ `scene_dir` から、バイト列をそのまま写す。
/// 作業フォルダを返す
fn prepare(scene: &Scene, scene_dir: &Path, temp: &Path) -> Result<PathBuf, String> {
    remove_dir(temp)?;
    let work = temp.join("work");
    fs::create_dir_all(&work).map_err(|error| format!("{}: {error}", work.display()))?;
    for file in &scene.files {
        let path = work.join(&file.name);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|error| format!("{}: {error}", parent.display()))?;
        }
        let bytes = match &file.content {
            FileContent::Text(text) => text.as_bytes().to_vec(),
            FileContent::Source(source) => {
                let source = scene_dir.join(source);
                fs::read(&source).map_err(|error| format!("{}: {error}", source.display()))?
            }
        };
        fs::write(&path, bytes).map_err(|error| format!("{}: {error}", path.display()))?;
        if file.read_only {
            fs::set_permissions(&path, fs::Permissions::from_mode(0o444))
                .map_err(|error| format!("{}: {error}", path.display()))?;
        }
    }
    if let Some(config) = &scene.config {
        let dir = temp.join(".config").join("zz");
        fs::create_dir_all(&dir).map_err(|error| format!("{}: {error}", dir.display()))?;
        let path = dir.join("config.toml");
        fs::write(&path, config).map_err(|error| format!("{}: {error}", path.display()))?;
    }
    Ok(work)
}

/// フォルダを消す（なければ何もしない）
fn remove_dir(path: &Path) -> Result<(), String> {
    match fs::remove_dir_all(path) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
            Err(format!("{}: {error}", path.display()))
        }
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options() {
        let args = ["--keep", "a.toml", "b"].map(String::from);
        let options = Options::parse(&args).unwrap();
        assert!(options.keep);
        assert_eq!(options.names, ["a", "b"]);
        assert!(Options::parse(&["--release".to_string()]).is_err());
    }

    /// `source` のファイルは、場面のフォルダからバイト列のまま写す（UTF-8 でない文字コードも保つ）
    #[test]
    fn prepare_copies_source_files_byte_for_byte() {
        let base = std::env::temp_dir().join(format!("zz-xtask-source-{}", std::process::id()));
        let scene_dir = base.join("scenes");
        fs::create_dir_all(scene_dir.join("files")).unwrap();
        // Shift_JIS の「日本」と CRLF
        let bytes = [0x93, 0xfa, 0x96, 0x7b, b'\r', b'\n'];
        fs::write(scene_dir.join("files/note.txt"), bytes).unwrap();
        let scene = zz_scene::scene::parse(
            "about = \"x\"\n\
             [[file]]\nname = \"dir/note.txt\"\nsource = \"files/note.txt\"\n\
             [[file]]\nname = \"a.txt\"\ntext = \"a\\n\"",
        )
        .unwrap();
        let work = prepare(&scene, &scene_dir, &base.join("home")).unwrap();
        assert_eq!(fs::read(work.join("dir/note.txt")).unwrap(), bytes);
        assert_eq!(fs::read(work.join("a.txt")).unwrap(), b"a\n");
        // ないファイルは止める
        let missing = zz_scene::scene::parse(
            "about = \"x\"\n[[file]]\nname = \"a\"\nsource = \"files/none.txt\"",
        )
        .unwrap();
        let error = prepare(&missing, &scene_dir, &base.join("home")).unwrap_err();
        assert!(error.contains("none.txt"), "{error}");
        remove_dir(&base).unwrap();
    }
}
