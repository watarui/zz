//! `cargo xtask shot`: 場面（`scenes/*.toml`）を、ウインドウを出さずに zz のプロセスの中で流して絵を撮る（Linux と macOS）。
//!
//! ```sh
//! cargo xtask shot                    # scenes/ の場面を全部
//! cargo xtask shot key-guide-top      # 名前を選んで
//! cargo xtask shot --keep …           # 一時フォルダを消さずに残す（場所を出す）
//! cargo xtask shot --dir <フォルダ> …   # scenes/ でなく、そのフォルダの場面を流す（書きかけの場面を試す）
//! cargo xtask shot --replay record-replay  # 場面の中で記録した入力の場面を 2 本目として流し、ファイルを比べる
//! cargo xtask shot --jobs 8          # 8 本ずつ同時に流す（既定は 1 本ずつ。lavapipe で同時に流すと描き遅れが増える）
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
//!
//! `--replay` を付けると、場面が通ったあと、その場面の中で入力の記録（`zz: record a scene`）が書き出した場面
//! （一時フォルダの `recordings*/<日時>/scene.toml`）を 2 本目として流す（出力は `target/shots/<場面>.replay/`）。
//! 2 本目も通り、2 本の終わりの作業フォルダで、記録した場面の `[[file]]` のファイルがバイト単位で同じなら通る。

use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread::sleep;
use std::time::{Duration, Instant};

use zz_scene::Scene;
use zz_scene::log_check::STALLS_IN_RESULT;
use zz_scene::scene::FileContent;

/// 使い方
pub const USAGE: &str = "usage: cargo xtask shot [--keep] [--replay] [--shard <i/n>] [--jobs <n>] [--dir <folder>] [scene…]";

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
    "ZZ_LOG_WGPU",
    "ZZ_SPANS_JSON",
];

/// 場面を流す。全部通れば `Ok(true)`
pub fn run(args: &[String]) -> Result<bool, String> {
    let options = Options::parse(args)?;
    let root = super::root();
    let scenes_dir = options.dir.clone().unwrap_or_else(|| root.join("scenes"));
    let all = zz_scene::load_dir(&scenes_dir, &options.names)?;
    let scenes = match options.shard {
        Some(shard) => {
            let scenes = in_shard(all, shard);
            if scenes.is_empty() {
                return Err(format!("no scenes in shard {}/{}", shard.0, shard.1));
            }
            println!("shard {}/{}: {} scene(s)", shard.0, shard.1, scenes.len());
            scenes
        }
        None => all,
    };
    let binary = build_zz(&root, Profile::Debug)?;
    let temp_base = std::env::temp_dir();
    let jobs = options.jobs.min(scenes.len()).max(1);
    if jobs > 1 {
        println!("{} scene(s) with {jobs} jobs", scenes.len());
    }
    // 次に流すシナリオの番号。手の空いた働き手が 1 つずつ取る
    let next = AtomicUsize::new(0);
    // シナリオごとの（通ったか、画面のスレッドが止まった回数）。番号の順に並べ直すため、番号の所に入れる
    let results: Mutex<Vec<Option<(bool, usize)>>> = Mutex::new(vec![None; scenes.len()]);
    let shared = Shared {
        scenes_dir: &scenes_dir,
        binary: &binary,
        root: &root,
        temp_base: &temp_base,
        options: &options,
    };
    let run_next = || {
        loop {
            let index = next.fetch_add(1, Ordering::Relaxed);
            let Some((name, scene)) = scenes.get(index) else {
                return;
            };
            let (passed, line, stalled) = run_one(name, scene, index, &shared);
            // 終わった順に 1 行ずつ出す（並列でも行は混ざらない）
            println!("{line}");
            if let Ok(mut results) = results.lock() {
                results[index] = Some((passed, stalled));
            }
        }
    };
    if jobs == 1 {
        run_next();
    } else {
        std::thread::scope(|scope| {
            for _ in 0..jobs {
                scope.spawn(run_next);
            }
        });
    }
    let results = results
        .into_inner()
        .map_err(|_| "a scene runner panicked".to_string())?;
    let mut all_passed = true;
    // 画面のスレッドが止まった回数と、止まったシナリオ（名前の順）
    let mut stalls = (0, Vec::new());
    for ((name, _), result) in scenes.iter().zip(&results) {
        // 結果のないシナリオ（働き手が途中で落ちた）は落ちたことにする
        let (passed, stalled) = result.unwrap_or((false, 0));
        all_passed &= passed;
        if stalled > 0 {
            stalls.0 += stalled;
            stalls.1.push(name.as_str());
        }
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

/// シナリオを流す働き手が分け合うもの
struct Shared<'a> {
    scenes_dir: &'a Path,
    binary: &'a Path,
    root: &'a Path,
    temp_base: &'a Path,
    options: &'a Options,
}

/// シナリオを 1 本流し（`--replay` なら 2 本目も）、（通ったか、出す 1 行、画面のスレッドが止まった回数）を返す。
/// 一時フォルダは番号 `index` で分けるので、並列に流しても重ならない
fn run_one(name: &str, scene: &Scene, index: usize, shared: &Shared<'_>) -> (bool, String, usize) {
    let out = shared.root.join("target").join("shots").join(name);
    let temp = shared
        .temp_base
        .join(format!("zz-shot-app-{}-{index}", std::process::id()));
    let started = Instant::now();
    let outcome = run_scene(
        scene,
        &shared.scenes_dir.join(format!("{name}.toml")),
        None,
        shared.binary,
        &out,
        &temp,
    )
    .map(|ran| (ran.passed, ran.summary));
    let outcome = match outcome {
        Ok((true, summary)) if shared.options.replay => {
            let second = shared
                .temp_base
                .join(format!("zz-shot-replay-{}-{index}", std::process::id()));
            let replayed = replay(name, &temp, shared.binary, shared.root, &second);
            finish_temp(&second, shared.options.keep);
            replayed.map(|(passed, replayed)| (passed, format!("{summary}; {replayed}")))
        }
        outcome => outcome,
    };
    finish_temp(&temp, shared.options.keep);
    let (passed, summary) = match outcome {
        Ok(result) => result,
        Err(error) => (false, error),
    };
    let line = format!(
        "{} {name}: {summary} ({:.1} s) -> {}",
        if passed { "ok  " } else { "FAIL" },
        started.elapsed().as_secs_f64(),
        out.display()
    );
    (passed, line, stalls_in(&out))
}

/// `--shard i/n` の i 組目。名前の順に 1 つずつ配る（続きで切ると、重い場面が 1 つの組に偏る）。
/// どの組にも入らない場面はなく、2 つの組に入る場面もない
fn in_shard<T>(scenes: Vec<T>, (index, count): (usize, usize)) -> Vec<T> {
    scenes
        .into_iter()
        .enumerate()
        .filter(|(at, _)| at % count == index - 1)
        .map(|(_, scene)| scene)
        .collect()
}

/// 一時フォルダを消す（`keep` なら残して場所を出す）
fn finish_temp(temp: &Path, keep: bool) {
    if keep {
        println!("kept {}", temp.display());
    } else if let Err(error) = remove_dir(temp) {
        eprintln!("xtask: {error}");
    }
}

/// 2 本目: 1 本目の一時フォルダ `first` から、入力の記録が書き出した場面を探して、一時フォルダ `second` で流す。
/// 2 本目も通り、記録した場面の `[[file]]` のファイルが、2 本の終わりの作業フォルダでバイト単位で同じなら通る
fn replay(
    name: &str,
    first: &Path,
    binary: &Path,
    root: &Path,
    second: &Path,
) -> Result<(bool, String), String> {
    let scene_file = find_recording(first)?;
    let source = fs::read_to_string(&scene_file)
        .map_err(|error| format!("{}: {error}", scene_file.display()))?;
    let scene =
        zz_scene::scene::parse(&source).map_err(|error| format!("the recorded scene: {error}"))?;
    let out = root
        .join("target")
        .join("shots")
        .join(format!("{name}.replay"));
    let Ran {
        passed, summary, ..
    } = run_scene(&scene, &scene_file, None, binary, &out, second)?;
    if !passed {
        return Ok((false, format!("the replay failed: {summary}")));
    }
    if scene.files.is_empty() {
        return Ok((
            false,
            "the recorded scene has no file to compare".to_string(),
        ));
    }
    for file in &scene.files {
        let read = |temp: &Path| {
            let path = temp.join("work").join(&file.name);
            fs::read(&path).map_err(|error| format!("{}: {error}", path.display()))
        };
        if read(first)? != read(second)? {
            return Ok((
                false,
                format!("{} is not the same after the replay", file.name),
            ));
        }
    }
    Ok((
        true,
        format!(
            "replayed {} steps, the same bytes in {}",
            scene.steps.len(),
            scene
                .files
                .iter()
                .map(|file| file.name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ),
    ))
}

/// 一時フォルダ `temp` の中の、入力の記録が書き出した場面（`recordings*/<日時>/scene.toml`。ちょうど 1 つ）
fn find_recording(temp: &Path) -> Result<PathBuf, String> {
    let mut found = Vec::new();
    let mut folders = vec![temp.to_path_buf()];
    while let Some(folder) = folders.pop() {
        let entries =
            fs::read_dir(&folder).map_err(|error| format!("{}: {error}", folder.display()))?;
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                folders.push(path);
            } else if path.file_name().is_some_and(|file| file == "scene.toml")
                && path
                    .parent()
                    .and_then(Path::parent)
                    .and_then(Path::file_name)
                    .and_then(|dir| dir.to_str())
                    .is_some_and(|dir| dir.starts_with("recordings"))
            {
                found.push(path);
            }
        }
    }
    match found.as_slice() {
        [one] => Ok(one.clone()),
        [] => Err("the scene recorded nothing (no recordings*/<time>/scene.toml)".to_string()),
        _ => Err(format!("the scene made {} recordings", found.len())),
    }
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
    /// 場面の中で記録した入力の場面を、2 本目として流して比べる
    replay: bool,
    /// 場面のフォルダ（`None` なら `scenes/`）
    dir: Option<PathBuf>,
    /// 全体を n 組に分けたうちの i 組目だけを流す（`--shard i/n`。1 から n）
    shard: Option<(usize, usize)>,
    /// 同時に流すシナリオの数（`--jobs n`。既定は 1）
    jobs: usize,
    names: Vec<String>,
}

impl Options {
    fn parse(args: &[String]) -> Result<Self, String> {
        let mut options = Self {
            keep: false,
            replay: false,
            dir: None,
            shard: None,
            jobs: 1,
            names: Vec::new(),
        };
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--keep" => options.keep = true,
                "--replay" => options.replay = true,
                "--dir" => {
                    let dir = args
                        .next()
                        .ok_or_else(|| format!("--dir needs a folder\n{USAGE}"))?;
                    options.dir = Some(PathBuf::from(dir));
                }
                "--shard" => {
                    let shard = args
                        .next()
                        .ok_or_else(|| format!("--shard needs i/n\n{USAGE}"))?;
                    options.shard = Some(parse_shard(shard)?);
                }
                "--jobs" | "-j" => {
                    let jobs = args
                        .next()
                        .ok_or_else(|| format!("--jobs needs a number\n{USAGE}"))?;
                    options.jobs = jobs.parse().ok().filter(|&jobs| jobs > 0).ok_or_else(|| {
                        format!("--jobs takes a number of 1 or more, not {jobs:?}\n{USAGE}")
                    })?;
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

/// `--shard` の `i/n`（1 から n）を読む
fn parse_shard(value: &str) -> Result<(usize, usize), String> {
    let number = |text: &str| text.parse::<usize>().ok().filter(|&number| number > 0);
    match value
        .split_once('/')
        .map(|(index, count)| (number(index), number(count)))
    {
        Some((Some(index), Some(count))) if index <= count => Ok((index, count)),
        _ => Err(format!(
            "--shard takes i/n with 1 <= i <= n, not {value:?}\n{USAGE}"
        )),
    }
}

/// zz のビルドの種類
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Profile {
    /// 最適化なし（場面の動作確認）
    Debug,
    /// 最適化あり（時間を測るとき）
    Release,
}

impl Profile {
    /// `target` の下のフォルダの名前（表の頭の行にも書く）
    pub fn name(self) -> &'static str {
        match self {
            Self::Debug => "debug",
            Self::Release => "release",
        }
    }
}

/// ビルドの出力の置き場（`CARGO_TARGET_DIR`。なければ `root` の `target`）
pub fn target_dir(root: &Path) -> PathBuf {
    std::env::var_os("CARGO_TARGET_DIR").map_or_else(|| root.join("target"), PathBuf::from)
}

/// 場面を流す入口の付いた zz を作り、バイナリの場所を返す
pub fn build_zz(root: &Path, profile: Profile) -> Result<PathBuf, String> {
    build_zz_in(root, profile, &target_dir(root))
}

/// 置き場を決めて建てる（基準の commit を建てるとき。今のビルドと置き場を分けないと、依存が違えば
/// 互いに作り直しになり、同じ名前のバイナリを上書きし合う）
pub fn build_zz_in(root: &Path, profile: Profile, target: &Path) -> Result<PathBuf, String> {
    let release: &[&str] = match profile {
        Profile::Debug => &[],
        Profile::Release => &["--release"],
    };
    let status = Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()))
        .args(["build", "--package", "zz", "--features", "scene-player"])
        .args(release)
        .current_dir(root)
        .env("CARGO_TARGET_DIR", target)
        .status()
        .map_err(|error| format!("cargo: {error}"))?;
    if !status.success() {
        return Err(format!("cargo build failed ({status})"));
    }
    Ok(target.join(profile.name()).join("zz"))
}

/// 1 場面を流した結果
#[derive(Debug)]
pub struct Ran {
    /// 通ったか
    pub passed: bool,
    /// 1 行のまとめ
    pub summary: String,
    /// zz のプロセスの最大メモリー（KiB。取れない OS・取る前に終わったときは `None`）
    pub peak_kib: Option<u64>,
}

/// 1 場面を流す。`generated` があれば、`gen/` で始まる `source` はそのフォルダから探す（作った入力の置き場）
pub fn run_scene(
    scene: &Scene,
    scene_file: &Path,
    generated: Option<&Path>,
    binary: &Path,
    out: &Path,
    temp: &Path,
) -> Result<Ran, String> {
    remove_dir(out)?;
    fs::create_dir_all(out).map_err(|error| format!("{}: {error}", out.display()))?;
    let scene_dir = scene_file.parent().unwrap_or_else(|| Path::new("."));
    let work = prepare(scene, scene_dir, generated, temp)?;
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
    let waited = wait_with_limit(child, limit);
    keep_log(temp, out);
    let (status, peak_kib) = waited.map_err(|error| format!("{error} (see {})", out.display()))?;
    let result = fs::read_to_string(out.join("result.txt")).unwrap_or_default();
    let summary = result
        .lines()
        .last()
        .and_then(|line| line.strip_prefix("result: "))
        .map(|verdict| {
            verdict
                .split_once(" (")
                // 終わりの括弧を 1 つだけ外す（まとめの終わりが `stall(s)` のときに、その括弧を残す）
                .map_or(verdict, |(_, rest)| rest.strip_suffix(')').unwrap_or(rest))
                .to_string()
        });
    Ok(match summary {
        Some(summary) => Ran {
            passed: status.success(),
            summary,
            peak_kib,
        },
        None => Ran {
            passed: false,
            summary: format!("zz ended without a result ({status}); see zz.stderr.txt"),
            peak_kib,
        },
    })
}

/// zz がログを書くフォルダ（`HOME` からの相対。macOS・Linux。場面を流すときは `XDG_DATA_HOME` を渡さないので、
/// Linux も `HOME` の下）
const LOG_DIRS: [&str; 2] = [
    "Library/Application Support/zz/logs",
    ".local/share/zz/logs",
];

/// 場面の再生が出力のフォルダ `out` へログを写さずに終わった（時間切れで止めた・途中で落ちた）とき、一時フォルダ
/// `temp`（zz の `HOME`）のログ `zz.log` を `out` へ写す。一時フォルダはこのあと消すので、写さないと止まったわけの
/// 手がかりが残らない。再生が写したログがあれば何もしない
fn keep_log(temp: &Path, out: &Path) {
    let kept = out.join("zz.log");
    if kept.exists() {
        return;
    }
    for dir in LOG_DIRS {
        let log = temp.join(dir).join("zz.log");
        if !log.is_file() {
            continue;
        }
        if let Err(error) = fs::copy(&log, &kept) {
            eprintln!("xtask: {}: {error}", log.display());
        }
        return;
    }
}

/// 子が終わるのを待つ。上限を過ぎたら止める。見直すたびに子の最大メモリーを読み、最後に読めた値も返す
/// （山の値なので、最後に読めた値が最大。終わる直前の見直しの間 1 つぶんは取りこぼしうる）
fn wait_with_limit(
    mut child: Child,
    limit: Duration,
) -> Result<(std::process::ExitStatus, Option<u64>), String> {
    let started = Instant::now();
    let mut peak_kib = None;
    loop {
        if let Some(status) = child.try_wait().map_err(|error| error.to_string())? {
            return Ok((status, peak_kib));
        }
        peak_kib = peak_kib_of(child.id()).or(peak_kib);
        if started.elapsed() > limit {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!("zz did not finish in {} s", limit.as_secs()));
        }
        sleep(POLL);
    }
}

/// 動いているプロセスの最大メモリー（KiB）。Linux の `/proc/<pid>/status` の `VmHWM`。ほかの OS では `None`
fn peak_kib_of(pid: u32) -> Option<u64> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    vm_hwm_kib(&fs::read_to_string(format!("/proc/{pid}/status")).ok()?)
}

/// `/proc/<pid>/status` の中身から、`VmHWM`（最大の常駐メモリー。kB = KiB）を読む
fn vm_hwm_kib(status: &str) -> Option<u64> {
    let value = status
        .lines()
        .find_map(|line| line.strip_prefix("VmHWM:"))?;
    value.trim().strip_suffix("kB")?.trim().parse().ok()
}

/// 一時フォルダ（zz の `HOME`）を作り、作業フォルダ（`~/work`）に場面のファイルを、`~/.config/zz/` に設定を、
/// `~/.config/zz/syntax/` に言語の定義ファイルを書く。`source` のファイルは、場面のファイルのあるフォルダ
/// `scene_dir` から、バイト列をそのまま写す（`generated` があれば、`gen/` で始まるものはそこから）。作業フォルダを返す
fn prepare(
    scene: &Scene,
    scene_dir: &Path,
    generated: Option<&Path>,
    temp: &Path,
) -> Result<PathBuf, String> {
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
                let from = generated
                    .filter(|_| source.starts_with(crate::perf::input::SOURCE_PREFIX))
                    .unwrap_or(scene_dir);
                let source = from.join(source);
                fs::read(&source).map_err(|error| format!("{}: {error}", source.display()))?
            }
        };
        fs::write(&path, bytes).map_err(|error| format!("{}: {error}", path.display()))?;
        if file.read_only {
            fs::set_permissions(&path, fs::Permissions::from_mode(0o444))
                .map_err(|error| format!("{}: {error}", path.display()))?;
        }
    }
    let config_dir = temp.join(".config").join("zz");
    if let Some(config) = &scene.config {
        fs::create_dir_all(&config_dir)
            .map_err(|error| format!("{}: {error}", config_dir.display()))?;
        let path = config_dir.join("config.toml");
        fs::write(&path, config).map_err(|error| format!("{}: {error}", path.display()))?;
    }
    if !scene.syntaxes.is_empty() {
        let dir = config_dir.join("syntax");
        fs::create_dir_all(&dir).map_err(|error| format!("{}: {error}", dir.display()))?;
        for syntax in &scene.syntaxes {
            let path = dir.join(&syntax.name);
            fs::write(&path, &syntax.text)
                .map_err(|error| format!("{}: {error}", path.display()))?;
        }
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

    /// 再生がログを写さずに終わったときは、一時フォルダのログを出力のフォルダへ写す（写したログがあれば残す）
    #[test]
    fn the_log_is_kept_when_the_player_did_not_copy_it() {
        let base =
            std::env::temp_dir().join(format!("zz-shot-keep-log-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        for (dir, text) in [(LOG_DIRS[0], "mac"), (LOG_DIRS[1], "linux")] {
            let temp = base.join(text).join("home");
            let out = base.join(text).join("out");
            fs::create_dir_all(temp.join(dir)).unwrap();
            fs::create_dir_all(&out).unwrap();
            fs::write(temp.join(dir).join("zz.log"), text).unwrap();
            keep_log(&temp, &out);
            assert_eq!(fs::read_to_string(out.join("zz.log")).unwrap(), text);
            fs::write(out.join("zz.log"), "copied by the player").unwrap();
            keep_log(&temp, &out);
            assert_eq!(
                fs::read_to_string(out.join("zz.log")).unwrap(),
                "copied by the player"
            );
        }
        // ログがなければ何もしない
        let out = base.join("none").join("out");
        fs::create_dir_all(&out).unwrap();
        keep_log(&base.join("none").join("home"), &out);
        assert!(!out.join("zz.log").exists());
        fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn options() {
        let args = ["--keep", "a.toml", "--replay", "b"].map(String::from);
        let options = Options::parse(&args).unwrap();
        assert!(options.keep && options.replay);
        assert_eq!(options.names, ["a", "b"]);
        assert_eq!(options.shard, None);
        assert_eq!(options.jobs, 1);
        assert!(Options::parse(&["--release".to_string()]).is_err());
    }

    /// `--jobs n`（`-j n`）は 1 以上。読めない形は使い方を添えて落ちる
    #[test]
    fn the_jobs_are_one_or_more() {
        let jobs = |args: &[&str]| {
            let args: Vec<String> = args.iter().map(|arg| (*arg).to_string()).collect();
            Options::parse(&args).map(|options| options.jobs)
        };
        assert_eq!(jobs(&["--jobs", "8"]).unwrap(), 8);
        assert_eq!(jobs(&["-j", "1"]).unwrap(), 1);
        for wrong in ["0", "-1", "a", ""] {
            assert!(jobs(&["--jobs", wrong]).is_err(), "{wrong}");
        }
        assert!(jobs(&["--jobs"]).is_err());
    }

    /// `--shard i/n` は 1 から n まで。読めない形は使い方を添えて落ちる（黙って全部流さない）
    #[test]
    fn the_shard_is_read_as_one_of_n() {
        let shard = |value: &str| {
            let args = ["--shard".to_string(), value.to_string()];
            Options::parse(&args).map(|options| options.shard)
        };
        assert_eq!(shard("1/4").unwrap(), Some((1, 4)));
        assert_eq!(shard("4/4").unwrap(), Some((4, 4)));
        for wrong in ["0/4", "5/4", "4", "a/4", "4/0", "-1/4", "1/4/4", ""] {
            assert!(shard(wrong).is_err(), "{wrong}");
        }
        assert!(Options::parse(&["--shard".to_string()]).is_err());
    }

    /// 組に配ると、どの場面もちょうど 1 つの組に入る（名前の順に 1 つずつ）
    #[test]
    fn the_shards_together_are_every_scene() {
        let scenes: Vec<usize> = (0..10).collect();
        assert_eq!(in_shard(scenes.clone(), (1, 3)), [0, 3, 6, 9]);
        assert_eq!(in_shard(scenes.clone(), (2, 3)), [1, 4, 7]);
        assert_eq!(in_shard(scenes.clone(), (3, 3)), [2, 5, 8]);
        assert_eq!(in_shard(scenes.clone(), (1, 1)), scenes);
        let mut together: Vec<usize> = (1..=4)
            .flat_map(|index| in_shard(scenes.clone(), (index, 4)))
            .collect();
        together.sort_unstable();
        assert_eq!(together, scenes);
    }

    /// 記録の場面は、データのフォルダの `recordings*/<日時>/scene.toml` を 1 つだけ探す
    #[test]
    fn finds_the_one_recording() {
        let base = std::env::temp_dir().join(format!("zz-xtask-recording-{}", std::process::id()));
        remove_dir(&base).unwrap();
        fs::create_dir_all(base.join("work")).unwrap();
        fs::write(base.join("work/scene.toml"), "").unwrap();
        assert!(find_recording(&base).is_err());
        let folder = base.join(".local/share/zz/recordings.dev/2026-12-10T04-08-33Z");
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("scene.toml"), "").unwrap();
        assert_eq!(find_recording(&base).unwrap(), folder.join("scene.toml"));
        let other = base.join(".local/share/zz/recordings.dev/2026-12-10T04-08-33Z-2");
        fs::create_dir_all(&other).unwrap();
        fs::write(other.join("scene.toml"), "").unwrap();
        assert!(find_recording(&base).is_err());
        remove_dir(&base).unwrap();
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
        let work = prepare(&scene, &scene_dir, None, &base.join("home")).unwrap();
        assert_eq!(fs::read(work.join("dir/note.txt")).unwrap(), bytes);
        assert_eq!(fs::read(work.join("a.txt")).unwrap(), b"a\n");
        // ないファイルは止める
        let missing = zz_scene::scene::parse(
            "about = \"x\"\n[[file]]\nname = \"a\"\nsource = \"files/none.txt\"",
        )
        .unwrap();
        let error = prepare(&missing, &scene_dir, None, &base.join("home")).unwrap_err();
        assert!(error.contains("none.txt"), "{error}");
        remove_dir(&base).unwrap();
    }

    /// `gen/` で始まる `source` は、作った入力の置き場があればそこから写す（ほかの `source` は場面のフォルダから）
    #[test]
    fn prepare_takes_generated_sources_from_their_own_folder() {
        let base = std::env::temp_dir().join(format!("zz-xtask-gen-{}", std::process::id()));
        let (scene_dir, generated) = (base.join("scenes"), base.join("made"));
        fs::create_dir_all(scene_dir.join("files")).unwrap();
        fs::create_dir_all(generated.join("gen")).unwrap();
        fs::write(scene_dir.join("files/note.txt"), "note").unwrap();
        fs::write(generated.join("gen/log-1k.txt"), "made").unwrap();
        let scene = zz_scene::scene::parse(
            "about = \"x\"\n\
             [[file]]\nname = \"big.txt\"\nsource = \"gen/log-1k.txt\"\n\
             [[file]]\nname = \"note.txt\"\nsource = \"files/note.txt\"",
        )
        .unwrap();
        let home = base.join("home");
        let work = prepare(&scene, &scene_dir, Some(&generated), &home).unwrap();
        assert_eq!(fs::read(work.join("big.txt")).unwrap(), b"made");
        assert_eq!(fs::read(work.join("note.txt")).unwrap(), b"note");
        // 置き場を渡さなければ、場面のフォルダから探す（ないので止まる）
        assert!(prepare(&scene, &scene_dir, None, &home).is_err());
        remove_dir(&base).unwrap();
    }

    #[test]
    fn reads_the_peak_memory_of_a_process() {
        let status = "Name:\tzz\nVmPeak:\t 9000000 kB\nVmHWM:\t  123456 kB\nVmRSS:\t  100000 kB\n";
        assert_eq!(vm_hwm_kib(status), Some(123_456));
        assert_eq!(vm_hwm_kib("Name:\tzz\n"), None);
        assert_eq!(vm_hwm_kib("VmHWM:\t many kB\n"), None);
    }

    /// 言語の定義ファイル（`[[syntax]]`）は、設定フォルダの `syntax/` に書く（設定ファイルがなくても）
    #[test]
    fn prepare_writes_syntax_files_into_the_config_folder() {
        let base = std::env::temp_dir().join(format!("zz-xtask-syntax-{}", std::process::id()));
        let scene = zz_scene::scene::parse(
            "about = \"x\"\n\
             [[syntax]]\nname = \"sample.toml\"\ntext = \"name = 'Sample'\\n\"\n\
             [[syntax]]\nname = \"other.toml\"\ntext = \"name = 'Other'\\n\"",
        )
        .unwrap();
        let home = base.join("home");
        prepare(&scene, &base, None, &home).unwrap();
        let dir = home.join(".config/zz/syntax");
        assert_eq!(
            fs::read_to_string(dir.join("sample.toml")).unwrap(),
            "name = 'Sample'\n"
        );
        assert_eq!(
            fs::read_to_string(dir.join("other.toml")).unwrap(),
            "name = 'Other'\n"
        );
        assert!(!home.join(".config/zz/config.toml").exists());
        // 書かなければ、フォルダも作らない
        prepare(
            &zz_scene::scene::parse("about = \"x\"").unwrap(),
            &base,
            None,
            &home,
        )
        .unwrap();
        assert!(!home.join(".config").exists());
        remove_dir(&base).unwrap();
    }
}
