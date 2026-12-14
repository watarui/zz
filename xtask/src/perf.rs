//! `cargo xtask perf`: 重い操作のシナリオ（`scenes/perf/*.toml`）を何回か実行し、値ごとの中央値の表を出す。
//!
//! ```sh
//! cargo xtask perf                    # 全部のシナリオを 5 回ずつ実行し、表を出して target/perf/last.tsv に書く
//! cargo xtask perf --runs 3 text-10m  # 回数と、シナリオを選ぶ
//! cargo xtask perf --debug …          # 最適化なしのビルドで実行する（シナリオが通るかだけを見るとき）
//! ```
//!
//! - シナリオは入力を名前で指す（`source = "gen/log-10m.txt"`）。入力は決まった種から作って `target` の下に置く（[`input`]）
//! - 区切りは絵を撮る手順（`shot = "名前"`）。前の絵（か頭）のあとからその絵の前までの手順の時間の合計が、その名前の値。
//!   ほかに、起動から最初の手順の前まで（`open`）と、最大メモリー（`rss_peak`）を取る（[`collect`]）
//! - シナリオは、終わりの絵のあとに、測った操作が走ったことをログで確かめる手順（`log`・`wait_log`）を置く（ないと、
//!   操作が走らずに終わった回が速い値に見える。[`collect::check_case`]）。そのためシナリオのログの細かさは debug
//! - 周を回す（1 周目に全部のシナリオを順に、2 周目に…）。機械が一時的に込んでも、1 つのシナリオの全部の回が
//!   つぶれないように
//! - 止められた前の実行が残した一時フォルダ（大きい入力の写しが入る）は、次に実行するときに消す
//! - 基準とは比べない。速いか遅いかは、人が性能の目安（10 MB まで快適、100 MB は開けて固まらない）で読む
//! - 終了コード: 0 = 全部のシナリオを測れた／1 = 測れなかったシナリオがある・実行できなかった
//!
//! 言えるのは「シナリオの再生での時間」だけ（シナリオの再生は裏の仕事も同じスレッドで実行するなど、実物の速さとは
//! 違う）。

pub mod collect;
pub mod input;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use zz_scene::Scene;

use crate::shot::{self, Profile};
use collect::Samples;

/// 使い方
pub const USAGE: &str = "usage: cargo xtask perf [--runs <n>] [--debug] [scene…]";

/// 既定の回数
const DEFAULT_RUNS: u32 = 5;

/// 1 回実行するときの、zz の一時フォルダ（`HOME`）の名前の頭。後ろに xtask のプロセスの番号を付ける
const APP_TEMP_PREFIX: &str = "zz-perf-app-";

/// 表を書くファイル（`target/perf/` の中）
const LAST: &str = "last.tsv";

/// コマンドの引数
#[derive(Debug, PartialEq, Eq)]
struct Options {
    /// 回数
    runs: u32,
    /// 最適化なしのビルドで実行する
    debug: bool,
    /// 実行するシナリオ（空なら全部）
    names: Vec<String>,
}

impl Options {
    fn parse(args: &[String]) -> Result<Self, String> {
        let mut options = Self {
            runs: DEFAULT_RUNS,
            debug: false,
            names: Vec::new(),
        };
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--runs" => {
                    let runs = args
                        .next()
                        .ok_or_else(|| format!("--runs needs a number\n{USAGE}"))?;
                    options.runs = runs
                        .parse()
                        .ok()
                        .filter(|runs| *runs > 0)
                        .ok_or_else(|| format!("--runs {runs}: not a positive number"))?;
                }
                "--debug" => options.debug = true,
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

    fn profile(&self) -> Profile {
        if self.debug {
            Profile::Debug
        } else {
            Profile::Release
        }
    }
}

/// 測るシナリオのフォルダ
fn cases_dir(root: &Path) -> PathBuf {
    root.join("scenes").join("perf")
}

/// 測るシナリオ 1 つ
struct Case {
    name: String,
    scene: Scene,
    file: PathBuf,
}

/// 測るシナリオを読む（`names` が空なら全部）。読めない・測るシナリオとして使えないものが 1 つでもあれば、1 つも
/// 実行しない
fn load_cases(dir: &Path, names: &[String]) -> Result<Vec<Case>, String> {
    let scenes = zz_scene::load_dir(dir, names)?;
    if scenes.is_empty() {
        return Err(format!("no scene in {}", dir.display()));
    }
    scenes
        .into_iter()
        .map(|(name, scene)| {
            collect::check_case(&scene).map_err(|error| format!("{name}: {error}"))?;
            let file = dir.join(format!("{name}.toml"));
            Ok(Case { name, scene, file })
        })
        .collect()
}

/// シナリオが指す入力を、`generated` の下に作る（もうあれば使い回す）
fn make_inputs(cases: &[Case], generated: &Path) -> Result<(), String> {
    let mut made = Vec::new();
    for case in cases {
        for spec in collect::generated(&case.scene)? {
            if made.contains(&spec) {
                continue;
            }
            let input = input::ensure(generated, spec)?;
            if !input.reused {
                println!("made {}", input.path.display());
            }
            made.push(spec);
        }
    }
    Ok(())
}

/// コマンドの入口。終了コードを返す
pub fn run(args: &[String]) -> Result<u8, String> {
    let options = Options::parse(args)?;
    remove_leftover_temps(&std::env::temp_dir(), std::process::id(), running);
    let root = crate::root();
    let cases = load_cases(&cases_dir(&root), &options.names)?;
    let target = shot::target_dir(&root);
    let generated = input::root_dir(&target);
    make_inputs(&cases, &generated)?;
    let binary = shot::build_zz(&root, options.profile())?;
    let shots = target.join("perf").join("shots");
    let started = Instant::now();
    let mut samples = Samples::default();
    // 測れなかったシナリオと、そのわけ（落ちたシナリオは、あとの周で実行しない）
    let mut failed: BTreeMap<&str, String> = BTreeMap::new();
    for round in 1..=options.runs {
        for case in &cases {
            if failed.contains_key(case.name.as_str()) {
                continue;
            }
            let began = Instant::now();
            match run_once(case, &binary, &generated, &shots) {
                Ok(values) => {
                    samples.add(&case.name, values);
                    println!(
                        "ok   {} #{round} ({:.1} s)",
                        case.name,
                        began.elapsed().as_secs_f64()
                    );
                }
                Err(detail) => {
                    println!("FAIL {} #{round}: {detail}", case.name);
                    failed.insert(&case.name, detail);
                }
            }
        }
    }
    let measured: Vec<&str> = cases
        .iter()
        .map(|case| case.name.as_str())
        .filter(|name| !failed.contains_key(name))
        .collect();
    let rows = samples.rows(&measured);
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs());
    let head = format!(
        "commit={} date={} runs={} build={} os={}",
        commit_id(&root),
        utc_date(now),
        options.runs,
        options.profile().name(),
        std::env::consts::OS
    );
    let path = target.join("perf").join(LAST);
    fs::create_dir_all(target.join("perf"))
        .and_then(|()| fs::write(&path, collect::tsv(&head, &rows)))
        .map_err(|error| format!("{}: {error}", path.display()))?;
    print!("{}", collect::render(&rows));
    println!(
        "perf: {} of {} scene(s) measured in {} s -> {}",
        measured.len(),
        cases.len(),
        started.elapsed().as_secs(),
        path.display()
    );
    Ok(u8::from(!failed.is_empty()))
}

/// シナリオを 1 回実行して、取れた値を返す
fn run_once(
    case: &Case,
    binary: &Path,
    generated: &Path,
    shots: &Path,
) -> Result<Vec<collect::Value>, String> {
    let out = shots.join(&case.name);
    let temp = std::env::temp_dir().join(format!("{APP_TEMP_PREFIX}{}", std::process::id()));
    let ran = shot::run_scene(
        &case.scene,
        &case.file,
        Some(generated),
        binary,
        &out,
        &temp,
        // 利用者と同じ描き方の時間を測るので、手元のフォントのまま
        shot::Fonts::System,
    );
    if let Err(error) = fs::remove_dir_all(&temp)
        && error.kind() != std::io::ErrorKind::NotFound
    {
        eprintln!("xtask: {}: {error}", temp.display());
    }
    let ran = ran?;
    if !ran.passed {
        return Err(format!("{} (see {})", ran.summary, out.display()));
    }
    let path = out.join(zz_scene::perf::FILE);
    let text = fs::read_to_string(&path).map_err(|error| format!("{}: {error}", path.display()))?;
    let timing =
        zz_scene::perf::parse(&text).map_err(|error| format!("{}: {error}", path.display()))?;
    collect::values(&case.scene, &timing, ran.peak_kib)
}

/// 止められた前の `cargo xtask perf` が残した一時フォルダ（名前の頭が [`APP_TEMP_PREFIX`] で、番号のプロセスが
/// もう動いていないもの）を `base` から消す。大きい入力の写しが入っているので、残すと一時フォルダの置き場を埋める
/// （実行し終えた回のフォルダは、そのたびに消している）
fn remove_leftover_temps(base: &Path, own: u32, running: impl Fn(u32) -> bool) {
    let Ok(entries) = fs::read_dir(base) else {
        return;
    };
    for entry in entries.flatten() {
        let Some(pid) = entry.file_name().to_str().and_then(leftover_pid) else {
            continue;
        };
        if pid == own || running(pid) {
            continue;
        }
        let path = entry.path();
        match fs::remove_dir_all(&path) {
            Ok(()) => println!("removed {} (left by a stopped run)", path.display()),
            Err(error) => eprintln!("xtask: {}: {error}", path.display()),
        }
    }
}

/// 一時フォルダの名前から、作った xtask のプロセスの番号を読む（`zz-perf-app-123` → 123）
fn leftover_pid(name: &str) -> Option<u32> {
    name.strip_prefix(APP_TEMP_PREFIX)?.parse().ok()
}

/// その番号のプロセスが動いているか（`ps -p`。調べられなければ、動いているとみなす = 消さない）
fn running(pid: u32) -> bool {
    Command::new("ps")
        .args(["-p", &pid.to_string()])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .ok()
        .is_none_or(|status| status.success())
}

/// 1970-01-01 からの秒を、UTC の日付（`2026-12-10`）にする
fn utc_date(secs: u64) -> String {
    // 3 月を年の頭にして数える（うるう日が年の終わりに来る）
    let days = secs / 86_400 + 719_468;
    let (era, day_of_era) = (days / 146_097, days % 146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted_month = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * shifted_month + 2) / 5 + 1;
    let month = if shifted_month < 10 {
        shifted_month + 3
    } else {
        shifted_month - 9
    };
    let year = year_of_era + era * 400 + u64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}

/// 測っている commit の短い ID（変更が残っていれば `-dirty` を付ける。git で読めなければ `-`）
fn commit_id(root: &Path) -> String {
    let git = |args: &[&str]| {
        let output = Command::new("git")
            .args(args)
            .current_dir(root)
            .output()
            .ok()?;
        output
            .status
            .success()
            .then(|| String::from_utf8_lossy(&output.stdout).trim().to_string())
    };
    let Some(id) = git(&["rev-parse", "--short", "HEAD"]).filter(|id| !id.is_empty()) else {
        return "-".to_string();
    };
    match git(&["status", "--porcelain"]) {
        Some(changes) if changes.is_empty() => id,
        _ => format!("{id}-dirty"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(args: &[&str]) -> Result<Options, String> {
        Options::parse(&args.iter().map(ToString::to_string).collect::<Vec<_>>())
    }

    #[test]
    fn options() {
        let default = parsed(&[]).unwrap();
        assert_eq!(default.runs, DEFAULT_RUNS);
        assert_eq!(default.profile(), Profile::Release);
        assert_eq!(default.names, Vec::<String>::new());
        let options = parsed(&["--runs", "3", "text-10m", "--debug", "text-100m.toml"]).unwrap();
        assert_eq!(options.runs, 3);
        assert_eq!(options.profile(), Profile::Debug);
        assert_eq!(options.names, ["text-10m", "text-100m"]);
        assert!(parsed(&["--runs"]).is_err());
        assert!(parsed(&["--runs", "0"]).is_err());
        assert!(parsed(&["--runs", "many"]).is_err());
        assert!(parsed(&["--table", "t"]).is_err());
    }

    #[test]
    fn dates_are_utc_calendar_days() {
        assert_eq!(utc_date(0), "1970-01-01");
        assert_eq!(utc_date(86_399), "1970-01-01");
        assert_eq!(utc_date(86_400), "1970-01-02");
        // うるう日と、その次の日
        assert_eq!(utc_date(1_709_164_800), "2024-02-29");
        assert_eq!(utc_date(1_709_251_200), "2024-03-01");
        assert_eq!(utc_date(1_796_860_800), "2026-12-10");
        assert_eq!(utc_date(4_102_444_799), "2099-12-31");
    }

    /// リポジトリの性能のシナリオは、どれも測れる形で、入力はどれも作るもの
    #[test]
    fn every_case_in_the_repository_can_be_measured() {
        let cases = load_cases(&cases_dir(&crate::root()), &[]).unwrap();
        let names: Vec<&str> = cases.iter().map(|case| case.name.as_str()).collect();
        assert_eq!(
            names,
            ["text-100m", "text-10m", "text-tab-100m", "text-tab-10m"]
        );
        for case in &cases {
            // 測った操作が走ったことを終わりの絵のあとでログで確かめるので、細かさは debug（操作の名前の行が
            // debug に出る）。debug で増えるのは zz の操作ごとに数行で、入力の大きさでは増えない
            assert_eq!(case.scene.log_level, "debug", "{}", case.name);
            // 入力はどれも作るもの（リポジトリに大きいファイルを置かない）
            assert!(
                !collect::generated(&case.scene).unwrap().is_empty(),
                "{}",
                case.name
            );
        }
    }

    /// 止められた回が残した一時フォルダだけを消す（動いているプロセスの番号・自分の番号・ほかの名前は残す）
    #[test]
    fn leftover_temps_of_stopped_runs_are_removed() {
        let base =
            std::env::temp_dir().join(format!("zz-perf-leftover-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let names = [
            "zz-perf-app-1",
            "zz-perf-app-2",
            "zz-perf-app-3",
            "zz-perf-app-x",
            "zz-perf-app-",
            "other-4",
        ];
        for name in names {
            fs::create_dir_all(base.join(name).join("work")).unwrap();
        }
        fs::write(base.join("zz-perf-app-1").join("work").join("big.txt"), "x").unwrap();
        remove_leftover_temps(&base, 3, |pid| pid == 2);
        let mut left: Vec<String> = fs::read_dir(&base)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        left.sort();
        assert_eq!(
            left,
            [
                "other-4",
                "zz-perf-app-",
                "zz-perf-app-2",
                "zz-perf-app-3",
                "zz-perf-app-x"
            ]
        );
        fs::remove_dir_all(&base).unwrap();
        assert_eq!(leftover_pid("zz-perf-app-123"), Some(123));
        assert_eq!(leftover_pid("zz-perf-app--1"), None);
        // 自分のプロセスは動いている
        assert!(running(std::process::id()));
    }
}
