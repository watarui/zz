//! `cargo xtask perf`: 重い操作の場面（`scenes/perf/*.toml`）を流して時間を取り、受け入れた基準と比べる。
//!
//! ```sh
//! cargo xtask perf                              # 全部の場面を 5 回流し、target/perf/ に表と 1 枚を書く（比べない）
//! cargo xtask perf --table <フォルダ>             # 流したあと <フォルダ>/baseline.tsv と比べ、履歴と 1 枚を <フォルダ> に書く
//! cargo xtask perf --table <フォルダ> --accept    # 比べたうえで、今の値を新しい基準にする（--reason <わけ> を履歴に残す）
//! cargo xtask perf --runs 3 text-10m            # 回数と、場面を選ぶ
//! cargo xtask perf --debug …                    # 最適化なしのビルドで流す（release の基準とは比べられない）
//! cargo xtask perf --dir <フォルダ> …             # scenes/perf/ でなく、そのフォルダの場面を流す（書きかけの場面を試す）
//! ```
//!
//! - 場面は入力を名前で指す（`source = "gen/log-10m.txt"`）。入力は決まった種から作って `target` の下に置く（[`input`]）
//! - 区切りは絵を撮る手順（`shot = "名前"`）。前の絵（か頭）のあとからその絵の前までの手順の時間の合計が、その名前の値。
//!   ほかに、起動から最初の手順の前まで（`open`）と、最大メモリー（`rss_peak`。Linux）を取る（[`collect`]）
//! - 周を回す（1 周目に全部の場面を順に、2 周目に…）。機械が一時的に込んでも、1 つの場面の全部の回がつぶれないように。
//!   各回の前に、1 分の load が論理コアの半分を下回るまで待つ（最長 5 分。下がらなければ流して、その場面に印を付ける）
//! - 基準より遅くなった値（戻り）の候補が出た場面は、その場面だけもう 1 度同じ回数を流し、合わせた値で判定し直す
//! - 終了コード: 0 = 戻りなし／1 = 戻りあり／2 = 測れなかった（ビルドの失敗・場面が落ちた・基準がない・基準と比べられない）
//!
//! 言うのは「同じ測り方での基準との比」だけ（場面の再生は裏の仕事も同じスレッドで流すなど、実物の速さとは違う）。
//! 表の形と判定は [`table`]。

pub mod collect;
pub mod input;
pub mod table;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread::sleep;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use zz_scene::Scene;

use crate::shot::{self, Profile};
use collect::Samples;
use table::{Finding, Header, NotMeasured, Report, Round, Summary, Table, Thresholds, Verdict};

/// 使い方
pub const USAGE: &str = "usage: cargo xtask perf [--runs <n>] [--table <folder> [--accept [--reason <text>]]] \
                         [--debug] [--dir <folder>] [scene…]";

/// 測れなかったときの終了コード
const NOT_MEASURED: u8 = 2;

/// 既定の回数
const DEFAULT_RUNS: u32 = 5;

/// load が下がるのを待つ上限と、見直す間
const CALM_LIMIT: Duration = Duration::from_secs(300);
const CALM_POLL: Duration = Duration::from_secs(5);

/// コマンドの引数
#[derive(Debug, PartialEq, Eq)]
struct Options {
    runs: u32,
    /// 基準と履歴の置き場（`None` なら比べない）
    table: Option<PathBuf>,
    /// 今の値を新しい基準にする
    accept: bool,
    /// 基準を動かすわけ（履歴の注の行に残す）
    reason: String,
    /// 最適化なしのビルドで流す
    debug: bool,
    /// 測る場面のフォルダ（`None` なら `scenes/perf/`）
    dir: Option<PathBuf>,
    /// 流す場面（空なら全部）
    names: Vec<String>,
}

impl Options {
    fn parse(args: &[String]) -> Result<Self, String> {
        let mut options = Self {
            runs: DEFAULT_RUNS,
            table: None,
            accept: false,
            reason: "-".to_string(),
            debug: false,
            dir: None,
            names: Vec::new(),
        };
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            let mut value = |what: &str| {
                args.next()
                    .ok_or_else(|| format!("{arg} needs {what}\n{USAGE}"))
            };
            match arg.as_str() {
                "--runs" => {
                    let runs = value("a number")?;
                    options.runs = runs
                        .parse()
                        .ok()
                        .filter(|runs| *runs > 0)
                        .ok_or_else(|| format!("--runs {runs}: not a positive number"))?;
                }
                "--table" => options.table = Some(PathBuf::from(value("a folder")?)),
                "--accept" => options.accept = true,
                "--reason" => options.reason.clone_from(value("a text")?),
                "--debug" => options.debug = true,
                "--dir" => options.dir = Some(PathBuf::from(value("a folder")?)),
                flag if flag.starts_with('-') => {
                    return Err(format!("unknown option {flag}\n{USAGE}"));
                }
                name => options
                    .names
                    .push(name.trim_end_matches(".toml").to_string()),
            }
        }
        if options.accept && options.table.is_none() {
            return Err(format!("--accept needs --table\n{USAGE}"));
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

/// 測る場面のフォルダ
fn cases_dir(root: &Path) -> PathBuf {
    root.join("scenes").join("perf")
}

/// 測る場面 1 つ
struct Case {
    name: String,
    scene: Scene,
    file: PathBuf,
}

/// 測る場面を読む（`names` が空なら全部）。読めない・測る場面として使えないものが 1 つでもあれば、1 つも流さない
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

/// 場面が指す入力を、`generated` の下に作る（もうあれば使い回す）
fn make_inputs(cases: &[Case], generated: &Path) -> Result<(), String> {
    let mut made = BTreeSet::new();
    for case in cases {
        for spec in collect::generated(&case.scene)? {
            if !made.insert(spec.name()) {
                continue;
            }
            let input = input::ensure(generated, &spec)?;
            if !input.reused {
                println!("made {}", input.path.display());
            }
        }
    }
    Ok(())
}

/// 流す道具立て（バイナリと置き場）
struct Runner {
    binary: PathBuf,
    /// 作った入力の置き場（この下の `gen/`）
    generated: PathBuf,
    /// 場面の出力（絵・ログ・時間の表）の置き場。場面ごとに、最後に流した回のものが残る
    shots: PathBuf,
    /// 各回の前に、機械が空くのを待つか
    waits: bool,
}

/// 流して取れたもの
#[derive(Default)]
struct Measured {
    samples: Samples,
    /// 込んだまま流した回のある場面
    crowded: BTreeSet<String>,
    /// 測れなかった場面
    failed: Vec<NotMeasured>,
    rounds: Vec<Round>,
    /// 場面ごとの、遅い手順のログの行（`perf.slow`）の数（最後に流した回）
    slow: BTreeMap<String, u64>,
}

impl Measured {
    fn failed_cases(&self) -> BTreeSet<String> {
        self.failed.iter().map(|entry| entry.case.clone()).collect()
    }

    fn rows(&self, cases: &[Case]) -> Vec<table::Row> {
        let names: Vec<&str> = cases.iter().map(|case| case.name.as_str()).collect();
        self.samples
            .rows(&names, &self.crowded, &self.failed_cases())
    }
}

impl Runner {
    /// `cases` を `runs` 周流して、取れたものを `measured` に足す。前に落ちた場面は流さない
    fn measure(&self, cases: &[&Case], runs: u32, measured: &mut Measured) {
        let first = measured.rounds.len();
        for round in 1..=runs {
            let mut record = Round {
                load_hundredths: 0,
                waited_secs: 0,
                took_secs: 0,
                crowded: 0,
            };
            for case in cases {
                if measured.failed_cases().contains(&case.name) {
                    continue;
                }
                let calm = if self.waits {
                    wait_for_calm()
                } else {
                    Calm::now()
                };
                record.load_hundredths = record.load_hundredths.max(calm.load_hundredths);
                record.waited_secs += calm.waited.as_secs();
                if calm.crowded {
                    record.crowded += 1;
                    measured.crowded.insert(case.name.clone());
                }
                let started = Instant::now();
                let outcome = self.run_once(case);
                let took = started.elapsed();
                record.took_secs += took.as_secs();
                let number = first + usize::try_from(round).unwrap_or(usize::MAX);
                let load = format!(
                    "load {}.{:02}",
                    calm.load_hundredths / 100,
                    calm.load_hundredths % 100
                );
                match outcome {
                    Ok((values, slow)) => {
                        measured.samples.add(&case.name, values);
                        measured.slow.insert(case.name.clone(), slow);
                        println!(
                            "ok   {} #{number} ({:.1} s, {load})",
                            case.name,
                            took.as_secs_f64()
                        );
                    }
                    Err(detail) => {
                        println!("FAIL {} #{number}: {detail}", case.name);
                        measured.failed.push(NotMeasured {
                            case: case.name.clone(),
                            detail,
                        });
                    }
                }
            }
            measured.rounds.push(record);
        }
    }

    /// 場面を 1 回流して、取れた値と、遅い手順のログの行の数を返す
    fn run_once(&self, case: &Case) -> Result<(Vec<collect::Value>, u64), String> {
        let out = self.shots.join(&case.name);
        let temp = std::env::temp_dir().join(format!("zz-perf-app-{}", std::process::id()));
        let ran = shot::run_scene(
            &case.scene,
            &case.file,
            Some(&self.generated),
            &self.binary,
            &out,
            &temp,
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
        let text =
            fs::read_to_string(&path).map_err(|error| format!("{}: {error}", path.display()))?;
        let timing =
            zz_scene::perf::parse(&text).map_err(|error| format!("{}: {error}", path.display()))?;
        let values = collect::values(&case.scene, &timing, ran.peak_kib)?;
        let log = fs::read_to_string(out.join("zz.log")).unwrap_or_default();
        let slow = log
            .lines()
            .filter(|line| line.contains("perf.slow "))
            .count();
        Ok((values, u64::try_from(slow).unwrap_or(u64::MAX)))
    }
}

/// 流す前の機械の様子
struct Calm {
    /// 流す直前の 1 分の load（100 倍。読めなければ 0）
    load_hundredths: u32,
    /// 待った時間
    waited: Duration,
    /// 上限まで待っても込んでいた
    crowded: bool,
}

impl Calm {
    /// 待たずに、今の load だけ読む
    fn now() -> Self {
        Self {
            load_hundredths: load_hundredths().unwrap_or(0),
            waited: Duration::ZERO,
            crowded: false,
        }
    }
}

/// 1 分の load が論理コアの半分を下回るまで待つ（最長 [`CALM_LIMIT`]）。load を読めない OS では待たない
fn wait_for_calm() -> Calm {
    let cores = std::thread::available_parallelism().map_or(1, std::num::NonZero::get);
    let limit = u32::try_from(cores * 50).unwrap_or(u32::MAX);
    let started = Instant::now();
    let mut told = false;
    loop {
        let Some(load) = load_hundredths() else {
            return Calm::now();
        };
        let waited = started.elapsed();
        if load < limit || waited >= CALM_LIMIT {
            return Calm {
                load_hundredths: load,
                waited,
                crowded: load >= limit,
            };
        }
        if !told {
            println!(
                "waiting for the load to fall below {}.{:02} (now {}.{:02})",
                limit / 100,
                limit % 100,
                load / 100,
                load % 100
            );
            told = true;
        }
        sleep(CALM_POLL);
    }
}

/// 1 分の load（100 倍した整数）。Linux の `/proc/loadavg`。ほかの OS では `None`
fn load_hundredths() -> Option<u32> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    parse_load(&fs::read_to_string("/proc/loadavg").ok()?)
}

/// `/proc/loadavg` の中身（`2.10 1.50 1.20 3/900 12345`）の頭の値を、100 倍した整数にする
fn parse_load(text: &str) -> Option<u32> {
    let (whole, fraction) = text.split_whitespace().next()?.split_once('.')?;
    let fraction = fraction.get(..2)?;
    Some(whole.parse::<u32>().ok()? * 100 + fraction.parse::<u32>().ok()?)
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

/// 描画の名前: `VK_DRIVER_FILES`（Linux で Vulkan のドライバを選ぶ変数）のファイルの名前の幹。なければ `-`
fn renderer_name(driver_files: Option<&str>) -> String {
    driver_files
        .and_then(|files| Path::new(files).file_stem()?.to_str())
        .filter(|name| !name.is_empty() && !name.contains(char::is_whitespace))
        .map_or_else(|| "-".to_string(), str::to_string)
}

/// 今の表の頭の行
fn header(root: &Path, runs: u32, profile: Profile) -> Header {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs());
    Header {
        commit: commit_id(root),
        date: utc_date(now),
        runs,
        input_version: format!("v{}", input::GEN_VERSION),
        os: std::env::consts::OS.to_string(),
        build: profile.name().to_string(),
        renderer: renderer_name(std::env::var("VK_DRIVER_FILES").ok().as_deref()),
    }
}

/// 戻りと判定された値のある場面
fn regressed_cases(findings: &[Finding]) -> BTreeSet<&str> {
    findings
        .iter()
        .filter(|finding| finding.verdict == Verdict::Regression)
        .map(|finding| finding.case.as_str())
        .collect()
}

/// 文をファイルに書く（書けなければ、パスを添えた説明）
fn write(path: &Path, text: &str) -> Result<(), String> {
    table::write_file(path, text).map_err(|error| format!("{}: {error}", path.display()))
}

/// 履歴のファイルの終わりに足す（なければ、列の名前の行から作る）
fn append_history(path: &Path, text: &str) -> Result<(), String> {
    let failed = |error: std::io::Error| format!("{}: {error}", path.display());
    let new = !path.exists();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(failed)?;
    }
    let mut file = fs::File::options()
        .create(true)
        .append(true)
        .open(path)
        .map_err(failed)?;
    if new {
        writeln!(file, "{}", table::HISTORY_COLUMNS).map_err(failed)?;
    }
    file.write_all(text.as_bytes()).map_err(failed)
}

/// 測って、表と 1 枚を書き、（`--table` があれば）基準と比べる。終了コードを返す
pub fn run(args: &[String]) -> Result<u8, String> {
    let options = Options::parse(args)?;
    let root = crate::root();
    let dir = options.dir.clone().unwrap_or_else(|| cases_dir(&root));
    let cases = load_cases(&dir, &options.names)?;
    let target = shot::target_dir(&root);
    let generated = input::root_dir(&target);
    make_inputs(&cases, &generated)?;
    let profile = options.profile();
    let runner = Runner {
        binary: shot::build_zz(&root, profile)?,
        generated,
        shots: target.join("perf").join("shots"),
        waits: true,
    };
    let started = Instant::now();
    let mut measured = Measured::default();
    let all: Vec<&Case> = cases.iter().collect();
    runner.measure(&all, options.runs, &mut measured);
    let header = header(&root, options.runs, profile);
    let mut now = Table {
        header,
        rows: measured.rows(&cases),
    };

    let baseline_file = options.table.as_ref().map(|dir| dir.join("baseline.tsv"));
    let baseline = match &baseline_file {
        Some(path) if path.exists() => Some(table::read_file(path).map_err(|e| e.to_string())?),
        _ => None,
    };
    let compared = baseline.as_ref().map(|baseline| {
        judge(
            &runner,
            &cases,
            options.runs,
            &mut measured,
            &mut now,
            baseline,
        )
    });
    let (findings, incomparable) = match compared {
        Some(Ok(findings)) => (findings, None),
        Some(Err(incomparable)) => (Vec::new(), Some(incomparable)),
        None => (Vec::new(), None),
    };

    let elapsed_secs = started.elapsed().as_secs();
    let slow: Vec<(String, u64)> = measured.slow.clone().into_iter().collect();
    let table_name = options
        .table
        .as_deref()
        .and_then(|dir| dir.file_name()?.to_str())
        .unwrap_or("-");
    let report = Report {
        table_name,
        now: &now,
        baseline: baseline.as_ref().filter(|_| incomparable.is_none()),
        findings: &findings,
        not_measured: &measured.failed,
        rounds: &measured.rounds,
        slow: &slow,
        elapsed_secs,
    }
    .render();
    let rendered = now.render().map_err(|problem| problem.to_string())?;
    let report_file = target.join("perf").join("report.md");
    write(&target.join("perf").join("last.tsv"), &rendered)?;
    write(&report_file, &report)?;

    let mut code = Summary::of(&findings).exit_code();
    if !measured.failed.is_empty() {
        code = NOT_MEASURED;
    }
    if let Some(dir) = &options.table {
        let outcome = Outcome {
            now: &now,
            rendered: &rendered,
            report: &report,
            all_measured: measured.failed.is_empty(),
            has_baseline: baseline.is_some(),
            incomparable: incomparable.as_ref(),
        };
        code = keep(dir, &options, &outcome, code)?;
    }
    println!(
        "{} -> {}",
        Summary::of(&findings).line(options.runs, elapsed_secs),
        report_file.display()
    );
    Ok(code)
}

/// 基準と比べる。戻りの候補が出た場面は、その場面だけもう 1 度同じ回数を流し、合わせた値（`now` を書き換える）で
/// 判定し直す（込んでいて遅かっただけなら、ここで消える）
fn judge(
    runner: &Runner,
    cases: &[Case],
    runs: u32,
    measured: &mut Measured,
    now: &mut Table,
    baseline: &Table,
) -> Result<Vec<Finding>, table::Incomparable> {
    let thresholds = Thresholds::default();
    let findings = table::compare(baseline, now, &thresholds)?;
    let again = regressed_cases(&findings);
    if again.is_empty() {
        return Ok(findings);
    }
    println!(
        "measuring again: {}",
        again.iter().copied().collect::<Vec<_>>().join(", ")
    );
    let again: Vec<&Case> = cases
        .iter()
        .filter(|case| again.contains(case.name.as_str()))
        .collect();
    runner.measure(&again, runs, measured);
    now.rows = measured.rows(cases);
    table::compare(baseline, now, &thresholds)
}

/// 基準の置き場に残すもの
struct Outcome<'a> {
    now: &'a Table,
    /// 今の表の文
    rendered: &'a str,
    /// 1 枚の文
    report: &'a str,
    /// 全部の場面を測れたか
    all_measured: bool,
    /// 基準があったか
    has_baseline: bool,
    incomparable: Option<&'a table::Incomparable>,
}

/// 基準の置き場 `dir` に、今の表・1 枚・履歴を書き、`--accept` なら基準を置き換える。終了コード（`code` から、
/// 比べられなかった・基準がないときは 2 に、基準にしたら 0 に）を返す
fn keep(dir: &Path, options: &Options, outcome: &Outcome<'_>, code: u8) -> Result<u8, String> {
    let history = dir.join("history.tsv");
    write(&dir.join("last.tsv"), outcome.rendered)?;
    write(&dir.join("last.md"), outcome.report)?;
    append_history(&history, &table::history_rows(outcome.now))?;
    let mut code = code;
    if let Some(incomparable) = outcome.incomparable {
        println!("perf: {incomparable}");
        code = NOT_MEASURED;
    }
    if options.accept {
        if outcome.all_measured {
            write(&dir.join("baseline.tsv"), outcome.rendered)?;
            let note = table::accepted_note(&outcome.now.header, &options.reason);
            append_history(&history, &note)?;
            println!("perf: accepted as the baseline in {}", dir.display());
            code = 0;
        } else {
            println!("perf: not accepted (some scenes were not measured)");
        }
    } else if !outcome.has_baseline {
        println!(
            "perf: no baseline in {} (run with --accept to make one)",
            dir.display()
        );
        code = NOT_MEASURED;
    }
    Ok(code)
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
        assert_eq!(default.runs, 5);
        assert_eq!(default.profile(), Profile::Release);
        assert!(default.table.is_none() && !default.accept && default.names.is_empty());
        let options = parsed(&[
            "--runs",
            "3",
            "text-10m",
            "--table",
            "t/x",
            "--accept",
            "--reason",
            "faster find",
            "--debug",
            "--dir",
            "drafts",
            "md-20m.toml",
        ])
        .unwrap();
        assert_eq!(options.runs, 3);
        assert_eq!(options.table, Some(PathBuf::from("t/x")));
        assert!(options.accept);
        assert_eq!(options.reason, "faster find");
        assert_eq!(options.profile(), Profile::Debug);
        assert_eq!(options.dir, Some(PathBuf::from("drafts")));
        assert_eq!(options.names, ["text-10m", "md-20m"]);
        // 使い方の誤り
        assert!(parsed(&["--runs"]).is_err());
        assert!(parsed(&["--runs", "0"]).is_err());
        assert!(parsed(&["--runs", "many"]).is_err());
        assert!(parsed(&["--accept"]).is_err());
        assert!(parsed(&["--fast"]).is_err());
    }

    #[test]
    fn the_load_is_read_in_hundredths() {
        assert_eq!(parse_load("2.10 1.50 1.20 3/900 12345\n"), Some(210));
        assert_eq!(parse_load("0.00 0.01 0.05 1/100 1\n"), Some(0));
        assert_eq!(parse_load("17.44 11.84 12.47 9/2000 7\n"), Some(1_744));
        assert_eq!(parse_load(""), None);
        assert_eq!(parse_load("busy"), None);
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

    #[test]
    fn the_renderer_is_named_after_the_driver_file() {
        assert_eq!(
            renderer_name(Some("/usr/share/vulkan/icd.d/lvp_icd.x86_64.json")),
            "lvp_icd.x86_64"
        );
        assert_eq!(renderer_name(Some("")), "-");
        assert_eq!(renderer_name(None), "-");
    }

    /// 戻りの候補のある場面だけを、流し直す相手にする
    #[test]
    fn only_cases_with_a_regression_are_measured_again() {
        let finding = |case: &str, verdict: Verdict| Finding {
            case: case.to_string(),
            metric: "open".to_string(),
            kind: table::Kind::Time,
            verdict,
            baseline: None,
            now: None,
        };
        let findings = [
            finding("a", Verdict::Same),
            finding("b", Verdict::Regression),
            finding("c", Verdict::Suspect(Vec::new())),
            finding("b", Verdict::Faster),
        ];
        assert_eq!(regressed_cases(&findings), BTreeSet::from(["b"]));
    }

    /// 履歴は、なければ列の名前の行から作り、あれば終わりに足す
    #[test]
    fn the_history_grows_at_the_end() {
        let base =
            std::env::temp_dir().join(format!("zz-xtask-perf-history-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let path = base.join("table").join("history.tsv");
        append_history(&path, "d\tc\ta\topen\t5\n").unwrap();
        append_history(&path, "# accepted\n").unwrap();
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "date\tcommit\tcase\tmetric\tmedian\nd\tc\ta\topen\t5\n# accepted\n"
        );
        fs::remove_dir_all(&base).unwrap();
    }
}
