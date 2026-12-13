//! `cargo xtask perf`: 重い操作の場面（`scenes/perf/*.toml`）を流して時間を取り、受け入れた基準と比べる。
//!
//! ```sh
//! cargo xtask perf                              # 全部の場面を 5 回流し、target/perf/ に表と 1 枚を書く（比べない）
//! cargo xtask perf --table <フォルダ>             # 流したあと <フォルダ>/baseline.tsv と比べ、履歴と 1 枚を <フォルダ> に書く
//! cargo xtask perf --table <フォルダ> --accept --reason <わけ>  # 比べたうえで、今の値を新しい基準にする（わけを履歴に残す）
//!                                               # （場面を選んだときは、その場面の行だけを置き換える）
//! cargo xtask perf --runs 3 text-10m            # 回数と、場面を選ぶ
//! cargo xtask perf --debug …                    # 最適化なしのビルドで流す（release の基準とは比べられない）
//! cargo xtask perf --dir <フォルダ> …             # scenes/perf/ でなく、そのフォルダの場面を流す（書きかけの場面を試す）
//! cargo xtask perf --no-wait …                  # 機械が空くのを待たない（込んでいれば、待ったときと同じく値に印を付ける）
//! cargo xtask perf --smoke                      # 入力を 256 KiB までに縮め、最適化なしのビルドで 1 回ずつ。比べない
//!                                               # （場面が腐っていないか）
//! cargo xtask perf --selftest                   # この道具そのものの確かめ（下）
//! cargo xtask perf --compare <今.tsv> <基準.tsv>  # 流さずに、2 つの表を比べるだけ（判定のやり直し）
//! ```
//!
//! - 場面は入力を名前で指す（`source = "gen/log-10m.txt"`）。入力は決まった種から作って `target` の下に置く（[`input`]）
//! - 区切りは絵を撮る手順（`shot = "名前"`）。前の絵（か頭）のあとからその絵の前までの手順の時間の合計が、その名前の値。
//!   ほかに、起動から最初の手順の前まで（`open`）と、最大メモリー（`rss_peak`）を取る（[`collect`]）
//! - 場面は、終わりの絵のあとに、測った操作が走ったことをログで確かめる手順（`log`・`wait_log`）を置く（ないと、
//!   操作が走らずに終わった回が「速くなった」と読める。[`collect::check_case`]）。そのため場面のログの細かさは debug
//! - 周を回す（1 周目に全部の場面を順に、2 周目に…）。機械が一時的に込んでも、1 つの場面の全部の回がつぶれないように。
//!   各回の前に、1 分の load が論理コアの半分を下回るまで待つ（最長 5 分。下がらなければ流して、その場面に印を付ける。
//!   待つのは 1 つの表で合計 30 分まで。使い切ったら待たずに流し、込んでいれば印を付ける）
//! - 止められた前の流しが残した一時フォルダ（大きい入力の写しが入る）は、次に流すときに消す
//! - 基準より遅くなった値（戻り）の候補が出た場面は、その場面だけもう 1 度同じ回数を流し、合わせた値で判定し直す
//! - それでも戻りが残った場面は、**基準の表を取った commit をその場で建てて、同じ機械・同じ条件で続けて測り、
//!   同じ実行の中の比で決め直す**（[`confirm`]）。絶対値の表は、カーネル・ドライバ・rustc が変われば土台に
//!   ならない（2026-12-11 に、カーネルの更新だけでメモリーが一律 +13 % ずれ、戻り 10 件に見えた）。
//!   比なら、環境の分は両方に同じだけ乗るので消え、残るのはコードの差だけ。建てるのは戻りが出た夜だけなので、
//!   ふだんの夜の時間は変わらない（基準のビルドは、依存ごと作り直しても 2 分ほど）
//! - 終了コード: 0 = 戻りなし／1 = 戻りあり／2 = 測れなかった（ビルドの失敗・場面が落ちた・基準がない・基準と比べられない）
//!
//! `--selftest` は、場面 `selftest` を 3 回流して基準にし、同じ場面を、入力だけ 4 倍の大きさにして 3 回流して比べ
//! （時間の戻りが 1 つ以上出るはず。メモリーの戻りは数えない）、続けて元の入力でもう 3 回流して比べる（戻りは 0 の
//! はず）。どちらかが外れたら失敗。
//! 製品を遅くする口は作らず、入力を大きくして確実に遅くする。
//!
//! 言うのは「同じ測り方での基準との比」だけ（場面の再生は裏の仕事も同じスレッドで流すなど、実物の速さとは違う）。
//! 表の形と判定は [`table`]。

pub mod collect;
pub mod env;
pub mod input;
pub mod table;

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsStr;
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use zz_scene::Scene;

use crate::shot::{self, Profile};
use collect::Samples;
use table::{
    Finding, Header, Kind, NotMeasured, Report, Round, Summary, Table, Thresholds, Verdict,
};

/// 使い方
pub const USAGE: &str = "usage: cargo xtask perf [--runs <n>] [--table <folder> [--accept --reason <text>]] \
                         [--debug] [--no-wait] [--dir <folder>] [scene…]\n       \
                         cargo xtask perf --smoke [scene…]\n       \
                         cargo xtask perf --selftest [--runs <n>] [--debug] [--no-wait]\n       \
                         cargo xtask perf --compare <now.tsv> <baseline.tsv>";

/// 測れなかったときの終了コード
const NOT_MEASURED: u8 = 2;

/// 基準の置き場の、基準の表のファイルの名前
const BASELINE: &str = "baseline.tsv";

/// 既定の回数
const DEFAULT_RUNS: u32 = 5;

/// `--selftest` の既定の回数
const SELFTEST_RUNS: u32 = 3;

/// `--selftest` が流す場面の名前（ふだんの流しには入れない）
const SELFTEST: &str = "selftest";

/// `--selftest` が、場面の入力の代わりに置く大きい入力（場面の入力の 4 倍）
const SELFTEST_SLOW_INPUT: &str = "log-8m.txt";

/// `--smoke` で入力を縮める大きさ
const SMOKE_BYTES: &str = "256k";

/// load が下がるのを待つ上限（1 回の前に）と、見直す間
const CALM_LIMIT: Duration = Duration::from_secs(300);
const CALM_POLL: Duration = Duration::from_secs(5);

/// 1 つの表を測るあいだに、load が下がるのを待つ合計の上限。使い切ったら、あとの回は待たずに流す（込んでいれば
/// 印は付ける）。込んだままの機械で、場面の数 × 回数 × [`CALM_LIMIT`] 待ち続けないように
const CALM_BUDGET: Duration = Duration::from_mins(30);

/// 1 回流すときの、zz の一時フォルダ（`HOME`）の名前の頭。後ろに xtask のプロセスの番号を付ける
const APP_TEMP_PREFIX: &str = "zz-perf-app-";

/// 何をするか
#[derive(Debug, PartialEq, Eq)]
enum Mode {
    /// 測る（`--table` があれば比べる）
    Measure,
    /// 入力を縮めて、場面が通ることだけを見る
    Smoke,
    /// この道具そのものの確かめ
    Selftest,
    /// 流さずに 2 つの表（今・基準）を比べる
    Compare(PathBuf, PathBuf),
}

/// 基準と比べるとき（`--table`）の、置き場と、基準を動かすか
#[derive(Debug, PartialEq, Eq)]
struct Keep {
    /// 基準と履歴の置き場
    dir: PathBuf,
    /// 今の値を新しい基準にするときの、わけ（`--accept --reason <わけ>`。履歴の注の行に残す）。`None` なら動かさない
    accept: Option<String>,
}

/// コマンドの引数
#[derive(Debug, PartialEq, Eq)]
struct Options {
    /// 回数（書かなければ、ふつうは [`DEFAULT_RUNS`]、`--selftest` は [`SELFTEST_RUNS`]）
    runs: Option<u32>,
    /// 基準と比べるときの置き場と、基準を動かすか（`None` なら比べない）
    keep: Option<Keep>,
    /// 最適化なしのビルドで流す
    debug: bool,
    /// 測る場面のフォルダ（`None` なら `scenes/perf/`）
    dir: Option<PathBuf>,
    /// 機械が空くのを待たない
    no_wait: bool,
    /// 何をするか
    mode: Mode,
    /// 流す場面（空なら全部）
    names: Vec<String>,
}

impl Options {
    fn parse(args: &[String]) -> Result<Self, String> {
        let mut options = Self {
            runs: None,
            keep: None,
            debug: false,
            dir: None,
            no_wait: false,
            mode: Mode::Measure,
            names: Vec::new(),
        };
        let (mut table, mut accept, mut reason) = (None, false, None);
        let mut modes = 0;
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            let mut value = |what: &str| {
                args.next()
                    .ok_or_else(|| format!("{arg} needs {what}\n{USAGE}"))
            };
            match arg.as_str() {
                "--runs" => {
                    let runs = value("a number")?;
                    let runs = runs
                        .parse()
                        .ok()
                        .filter(|runs| *runs > 0)
                        .ok_or_else(|| format!("--runs {runs}: not a positive number"))?;
                    options.runs = Some(runs);
                }
                "--table" => table = Some(PathBuf::from(value("a folder")?)),
                "--accept" => accept = true,
                "--reason" => reason = Some(value("a text")?.clone()),
                "--debug" => options.debug = true,
                "--dir" => options.dir = Some(PathBuf::from(value("a folder")?)),
                "--no-wait" => options.no_wait = true,
                "--smoke" | "--selftest" | "--compare" => {
                    modes += 1;
                    options.mode = match arg.as_str() {
                        "--smoke" => Mode::Smoke,
                        "--selftest" => Mode::Selftest,
                        _ => {
                            let now = PathBuf::from(value("two tables")?);
                            Mode::Compare(now, PathBuf::from(value("two tables")?))
                        }
                    };
                }
                flag if flag.starts_with('-') => {
                    return Err(format!("unknown option {flag}\n{USAGE}"));
                }
                name => options
                    .names
                    .push(name.trim_end_matches(".toml").to_string()),
            }
        }
        // 基準を動かすわけは必ず書く（履歴に残し、あとで「なぜこの値が基準か」を引けるように）
        let accept = match (accept, reason) {
            (false, None) => None,
            (false, Some(_)) => return Err(format!("--reason goes with --accept\n{USAGE}")),
            (true, Some(reason)) if !reason.trim().is_empty() => Some(reason),
            (true, _) => {
                return Err(format!(
                    "--accept needs --reason <text> (why the baseline moves; it goes into the history)\n{USAGE}"
                ));
            }
        };
        options.keep = match (table, accept) {
            (Some(dir), accept) => Some(Keep { dir, accept }),
            (None, Some(_)) => return Err(format!("--accept needs --table\n{USAGE}")),
            (None, None) => None,
        };
        // 流さない・比べない道には、基準の置き場を渡せない（渡しても使わないので、誤りにする）
        if modes > 1 || (modes == 1 && options.keep.is_some()) {
            return Err(format!(
                "--smoke, --selftest, --compare and --table do not go together\n{USAGE}"
            ));
        }
        Ok(options)
    }

    /// どの場面を流すか
    fn scope(&self) -> Scope {
        if self.names.is_empty() {
            Scope::All
        } else {
            Scope::Chosen
        }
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

/// 測る場面を読む（`names` が空なら、[`SELFTEST`] のほか全部）。読めない・測る場面として使えないものが 1 つでも
/// あれば、1 つも流さない
fn load_cases(dir: &Path, names: &[String]) -> Result<Vec<Case>, String> {
    let mut scenes = zz_scene::load_dir(dir, names)?;
    if names.is_empty() {
        scenes.retain(|(name, _)| name != SELFTEST);
    }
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

/// 場面が指す入力を、`generated` の下に作る（もうあれば使い回す）。`cap` があれば、名前はそのままで、中身を
/// その大きさまでに縮める
fn make_inputs(cases: &[Case], generated: &Path, cap: Option<&str>) -> Result<(), String> {
    let mut made = BTreeSet::new();
    for case in cases {
        for spec in collect::generated(&case.scene)? {
            if !made.insert(spec.name()) {
                continue;
            }
            let input = match cap {
                Some(cap) => input::ensure_as(generated, &spec.name(), &spec.capped(cap)?)?,
                None => input::ensure(generated, &spec)?,
            };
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
    /// 各回の前に、機械が空くのを待つか（待たなくても、込んでいればその場面の値に印を付ける）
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
    /// load が下がるのを待った合計（[`CALM_BUDGET`] まで）
    waited: Duration,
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
                let calm = wait_for_calm(wait_limit(self.waits, measured.waited));
                let before = measured.waited;
                measured.waited += calm.waited;
                if before < CALM_BUDGET && measured.waited >= CALM_BUDGET {
                    println!(
                        "waited {} min for the load in all; the rest runs without waiting (marked when busy)",
                        measured.waited.as_secs() / 60
                    );
                }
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
                        let peak = values
                            .iter()
                            .find(|(name, ..)| name == collect::RSS_PEAK)
                            .map_or_else(String::new, |&(_, kind, kib)| {
                                format!(", {} {}", collect::RSS_PEAK, kind.unit().show(kib))
                            });
                        measured.samples.add(&case.name, values);
                        measured.slow.insert(case.name.clone(), slow);
                        println!(
                            "ok   {} #{number} ({:.1} s, {load}{peak})",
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
        let temp = std::env::temp_dir().join(format!("{APP_TEMP_PREFIX}{}", std::process::id()));
        let ran = shot::run_scene(
            &case.scene,
            &case.file,
            Some(&self.generated),
            &self.binary,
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
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Calm {
    /// 流す直前の 1 分の load（100 倍。読めなければ 0）
    load_hundredths: u32,
    /// 待った時間
    waited: Duration,
    /// 込んだまま流す（load が論理コアの半分を下回らなかった）
    crowded: bool,
}

/// 1 分の load が論理コアの半分を下回るまで、最長 `limit` 待つ。下回らなければそのまま流し、込んでいた印を付ける
/// （`limit` が 0 なら待たずに、今の load だけで印を決める = `--no-wait`）。load を読めない OS では待たず、印も付けない
fn wait_for_calm(limit: Duration) -> Calm {
    let threshold =
        calm_threshold(std::thread::available_parallelism().map_or(1, std::num::NonZero::get));
    let started = Instant::now();
    let mut told = false;
    loop {
        let Some(load) = load_hundredths() else {
            return Calm {
                load_hundredths: 0,
                waited: started.elapsed(),
                crowded: false,
            };
        };
        if let Some(calm) = calm_after(load, threshold, started.elapsed(), limit) {
            return calm;
        }
        if !told {
            println!(
                "waiting for the load to fall below {}.{:02} (now {}.{:02})",
                threshold / 100,
                threshold % 100,
                load / 100,
                load % 100
            );
            told = true;
        }
        sleep(CALM_POLL);
    }
}

/// 次の回の前に、load が下がるのを待つ上限。待たない（`--no-wait`）か、合計の上限を使い切ったら 0
fn wait_limit(waits: bool, waited: Duration) -> Duration {
    if waits {
        CALM_LIMIT.min(CALM_BUDGET.saturating_sub(waited))
    } else {
        Duration::ZERO
    }
}

/// 込んでいるとみなす 1 分の load（100 倍）: 論理コアの半分
fn calm_threshold(cores: usize) -> u32 {
    u32::try_from(cores * 50).unwrap_or(u32::MAX)
}

/// 読んだ load で待ちを終えるか（終えるなら流す前の様子、まだ待つなら `None`）。`threshold` を下回れば終え、
/// `limit` まで待ったら、込んだまま（印を付けて）終える
fn calm_after(load: u32, threshold: u32, waited: Duration, limit: Duration) -> Option<Calm> {
    (load < threshold || waited >= limit).then_some(Calm {
        load_hundredths: load,
        waited,
        crowded: load >= threshold,
    })
}

/// 止められた前の `cargo xtask perf` が残した一時フォルダ（名前の頭が [`APP_TEMP_PREFIX`] で、番号のプロセスが
/// もう動いていないもの）を `base` から消す。大きい入力の写しが入っているので、残すと一時フォルダの置き場を埋める
/// （流し終えた回のフォルダは、そのたびに消している）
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

/// 1 分の load（100 倍した整数）。Linux は `/proc/loadavg`、macOS は `sysctl -n vm.loadavg`。ほかの OS では `None`
fn load_hundredths() -> Option<u32> {
    if cfg!(target_os = "linux") {
        parse_load(&fs::read_to_string("/proc/loadavg").ok()?)
    } else if cfg!(target_os = "macos") {
        let output = Command::new("/usr/sbin/sysctl")
            .args(["-n", "vm.loadavg"])
            .stderr(Stdio::null())
            .output()
            .ok()?;
        parse_sysctl_load(&String::from_utf8_lossy(&output.stdout))
    } else {
        None
    }
}

/// `/proc/loadavg` の中身（`2.10 1.50 1.20 3/900 12345`）の頭の値を、100 倍した整数にする
fn parse_load(text: &str) -> Option<u32> {
    let (whole, fraction) = text.split_whitespace().next()?.split_once('.')?;
    let fraction = fraction.get(..2)?;
    Some(whole.parse::<u32>().ok()? * 100 + fraction.parse::<u32>().ok()?)
}

/// macOS の `sysctl -n vm.loadavg` の出力（`{ 2.10 1.50 1.20 }`）の頭の値を、100 倍した整数にする
fn parse_sysctl_load(text: &str) -> Option<u32> {
    parse_load(text.trim_start().strip_prefix('{')?)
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
    let versions = env::Versions::current();
    let or_dash = |value: Option<String>| value.unwrap_or_else(|| "-".to_string());
    Header {
        commit: commit_id(root),
        date: utc_date(now),
        runs,
        input_version: format!("v{}", input::GEN_VERSION),
        os: std::env::consts::OS.to_string(),
        build: profile.name().to_string(),
        renderer: renderer_name(std::env::var("VK_DRIVER_FILES").ok().as_deref()),
        kernel: or_dash(versions.kernel),
        gpu: or_dash(versions.gpu),
        rustc: or_dash(versions.rustc),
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

/// コマンドの入口。終了コードを返す
pub fn run(args: &[String]) -> Result<u8, String> {
    let options = Options::parse(args)?;
    if !matches!(options.mode, Mode::Compare(..)) {
        remove_leftover_temps(&std::env::temp_dir(), std::process::id(), running);
    }
    match &options.mode {
        Mode::Compare(now, baseline) => compare_files(now, baseline),
        Mode::Smoke => smoke(&options),
        Mode::Selftest => selftest(&options),
        Mode::Measure => measure_and_judge(&options),
    }
}

/// 流さずに、2 つの表を比べて 1 枚を標準出力に書く
fn compare_files(now: &Path, baseline: &Path) -> Result<u8, String> {
    let now = table::read_file(now).map_err(|error| error.to_string())?;
    let baseline = table::read_file(baseline).map_err(|error| error.to_string())?;
    let findings = match table::compare(&baseline, &now, &Thresholds::default()) {
        Ok(findings) => findings,
        Err(incomparable) => {
            println!("perf: {incomparable}");
            return Ok(NOT_MEASURED);
        }
    };
    let report = Report {
        table_name: "-",
        now: &now,
        baseline: Some(&baseline),
        findings: &findings,
        not_measured: &[],
        rounds: &[],
        slow: &[],
        rebuilt: None,
        elapsed_secs: 0,
    };
    print!("{}", report.render());
    Ok(Summary::of(&findings).exit_code())
}

/// 入力を縮めて、最適化なしのビルドで 1 回ずつ流す（時間は比べない。場面が通ることだけを見る）
fn smoke(options: &Options) -> Result<u8, String> {
    let root = crate::root();
    let dir = options.dir.clone().unwrap_or_else(|| cases_dir(&root));
    let cases = load_cases(&dir, &options.names)?;
    let target = shot::target_dir(&root);
    let generated = input::root_dir(&target).join("smoke");
    make_inputs(&cases, &generated, Some(SMOKE_BYTES))?;
    let runner = Runner {
        binary: shot::build_zz(&root, Profile::Debug)?,
        generated,
        shots: target.join("perf").join("smoke-shots"),
        waits: false,
    };
    let mut measured = Measured::default();
    runner.measure(&cases.iter().collect::<Vec<_>>(), 1, &mut measured);
    let failed = measured.failed.len();
    println!("perf smoke: {} ok, {failed} failed", cases.len() - failed);
    Ok(if failed == 0 { 0 } else { NOT_MEASURED })
}

/// この道具そのものの確かめ: 入力を大きくした場面を「戻り」と言い、同じ入力の流し直しを「戻り」と言わないこと
fn selftest(options: &Options) -> Result<u8, String> {
    let root = crate::root();
    let cases = load_cases(&cases_dir(&root), &[SELFTEST.to_string()])?;
    let target = shot::target_dir(&root);
    let generated = input::root_dir(&target);
    make_inputs(&cases, &generated, None)?;
    // 遅いほう: 場面の指す名前のまま、中身だけ大きい入力を、別の置き場に作る
    let slow_inputs = generated.join("selftest");
    let slow = input::GenSpec::parse(SELFTEST_SLOW_INPUT)?;
    for case in &cases {
        for spec in collect::generated(&case.scene)? {
            input::ensure_as(&slow_inputs, &spec.name(), &slow)?;
        }
    }
    let profile = options.profile();
    let binary = shot::build_zz(&root, profile)?;
    let runs = options.runs.unwrap_or(SELFTEST_RUNS);
    let header = header(&root, runs, profile);
    let all: Vec<&Case> = cases.iter().collect();
    let measure = |inputs: &Path| -> Result<Table, String> {
        let runner = Runner {
            binary: binary.clone(),
            generated: inputs.to_path_buf(),
            shots: target.join("perf").join("selftest-shots"),
            waits: !options.no_wait,
        };
        let mut measured = Measured::default();
        runner.measure(&all, runs, &mut measured);
        match measured.failed.first() {
            Some(failed) => Err(format!("{}: {}", failed.case, failed.detail)),
            None => Ok(Table {
                header: header.clone(),
                rows: measured.rows(&cases),
            }),
        }
    };
    let thresholds = Thresholds::default();
    let judge = |baseline: &Table, now: &Table| {
        table::compare(baseline, now, &thresholds).map_err(|incomparable| incomparable.to_string())
    };
    println!("selftest 1/3: the baseline");
    let baseline = measure(&generated)?;
    println!("selftest 2/3: the same scene with an input 4 times as large");
    let slowed = judge(&baseline, &measure(&slow_inputs)?)?;
    println!("selftest 3/3: the first input again");
    let same = judge(&baseline, &measure(&generated)?)?;
    let slowed_time = time_regressions(&slowed);
    let (slowed, same) = (Summary::of(&slowed), Summary::of(&same));
    let caught = slowed_time > 0;
    let quiet = same.regressions == 0;
    println!(
        "perf selftest: larger input -> {} time regression(s) ({} in all), {} suspect(s) ({}); same input -> \
         {} regression(s), {} suspect(s) ({})",
        slowed_time,
        slowed.regressions,
        slowed.suspects,
        if caught {
            "ok"
        } else {
            "FAIL: expected at least 1 time regression"
        },
        same.regressions,
        same.suspects,
        if quiet { "ok" } else { "FAIL: expected 0" },
    );
    Ok(u8::from(!(caught && quiet)))
}

/// 時間の値の戻りの数。`--selftest` が「遅くなった」と言えたかは、これで見る（入力を大きくするとメモリーも増える
/// ので、メモリーの戻りまで数えると、時間の境目が効いていなくても通ってしまう）
fn time_regressions(findings: &[Finding]) -> usize {
    findings
        .iter()
        .filter(|finding| finding.kind == Kind::Time && finding.verdict == Verdict::Regression)
        .count()
}

/// 測って、表と 1 枚を書き、（`--table` があれば）基準と比べる。終了コードを返す
fn measure_and_judge(options: &Options) -> Result<u8, String> {
    let root = crate::root();
    let profile = options.profile();
    let runs = options.runs.unwrap_or(DEFAULT_RUNS);
    let (cases, baseline) = before_measuring(options, &root, runs, profile)?;
    let target = shot::target_dir(&root);
    let generated = input::root_dir(&target);
    make_inputs(&cases, &generated, None)?;
    let runner = Runner {
        binary: shot::build_zz(&root, profile)?,
        generated,
        shots: target.join("perf").join("shots"),
        waits: !options.no_wait,
    };
    let started = Instant::now();
    let mut measured = Measured::default();
    let all: Vec<&Case> = cases.iter().collect();
    runner.measure(&all, runs, &mut measured);
    let header = header(&root, runs, profile);
    let mut now = Table {
        header,
        rows: measured.rows(&cases),
    };

    let compared = baseline
        .as_ref()
        .map(|baseline| judge(&runner, &cases, runs, &mut measured, &mut now, baseline));
    let (mut findings, incomparable) = match compared {
        Some(Ok(findings)) => (findings, None),
        Some(Err(incomparable)) => (Vec::new(), Some(incomparable)),
        None => (Vec::new(), None),
    };

    // 基準を丸ごと動かす流し（`--accept`。場面を選んでいない）では確かめない。
    // 表の値はこれから置き換わるので、その commit を建てて比べても決めるものがない
    let rebuilt = baseline
        .as_ref()
        .filter(|_| incomparable.is_none() && !replacing_the_baseline(options))
        .and_then(|baseline| {
            confirm_or_explain(
                &Confirm {
                    root: &root,
                    target: &target,
                    profile,
                    runs,
                    runner: &runner,
                    cases: &cases,
                    baseline,
                    now: &now,
                },
                &mut findings,
            )
        });

    let elapsed_secs = started.elapsed().as_secs();
    let table_name = options
        .keep
        .as_ref()
        .and_then(|keep| keep.dir.file_name()?.to_str())
        .unwrap_or("-");
    let written = Written {
        table_name,
        now: &now,
        baseline: baseline.as_ref().filter(|_| incomparable.is_none()),
        findings: &findings,
        measured: &measured,
        rebuilt: rebuilt.as_ref(),
        elapsed_secs,
    }
    .write_to(&target)?;
    let (rendered, report, report_file) = (written.table, written.report, written.report_file);

    let code = match &options.keep {
        None => exit_code(&findings, &measured.failed),
        Some(keep) => {
            let against = match (&baseline, &incomparable) {
                (None, _) => Against::Nothing,
                (Some(baseline), None) => Against::Compared(baseline),
                (Some(baseline), Some(why)) => Against::Incomparable(baseline, why),
            };
            let run = Run {
                now: &now,
                against,
                scope: options.scope(),
                findings: &findings,
                failed: &measured.failed,
            };
            keep_and_settle(keep, &run, &rendered, &report)?
        }
    };
    println!(
        "{} -> {}",
        Summary::of(&findings).line(runs, elapsed_secs),
        report_file.display()
    );
    Ok(code)
}

/// 基準の表を読む。まだなければ `None`。読めない・表でないときは誤り
fn read_baseline(path: &Path) -> Result<Option<Table>, String> {
    match table::read_file(path) {
        Ok(table) => Ok(Some(table)),
        Err(table::FileError::Io(_, error)) if error.kind() == std::io::ErrorKind::NotFound => {
            Ok(None)
        }
        Err(error) => Err(error.to_string()),
    }
}

/// 流す前に止めるわけ（止めないなら `None`）。基準と今の測り方（入力の版・OS・ビルド・描画）が違うと、比べても
/// 戻りを言えないので、流さない。全部の場面を流して基準をまるごと置き換える（`--accept`）ときだけは流す
fn refusal(keep: &Keep, baseline: &Table, now: &Header, scope: Scope) -> Option<String> {
    let why = table::comparable(&baseline.header, now).err()?;
    match (&keep.accept, scope) {
        (Some(_), Scope::All) => None,
        (None, _) => Some(format!(
            "{why}; nothing was measured (run all scenes with --accept --reason <text> to replace the \
             baseline)"
        )),
        (Some(_), Scope::Chosen) => Some(format!(
            "{why}; nothing was measured (the chosen scenes cannot go into a baseline measured another \
             way: run all scenes with --accept --reason <text> to replace it)"
        )),
    }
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

/// この流しで基準を丸ごと動かすか（`--accept` で、場面を選んでいない）
fn replacing_the_baseline(options: &Options) -> bool {
    options
        .keep
        .as_ref()
        .is_some_and(|keep| keep.accept.is_some())
        && options.scope() == Scope::All
}

/// 流す前に、場面を読んで基準を用意する。**基準は流す前に読み、使えなければ流さずに止める**
/// （測り終えてから気づくと、流した時間がむだになる）
fn before_measuring(
    options: &Options,
    root: &Path,
    runs: u32,
    profile: Profile,
) -> Result<(Vec<Case>, Option<Table>), String> {
    let dir = options.dir.clone().unwrap_or_else(|| cases_dir(root));
    let cases = load_cases(&dir, &options.names)?;
    let baseline = match &options.keep {
        Some(keep) => read_baseline(&keep.dir.join(BASELINE))?,
        None => None,
    };
    if let (Some(keep), Some(baseline)) = (&options.keep, &baseline)
        && let Some(why) = refusal(
            keep,
            baseline,
            &header(root, runs, profile),
            options.scope(),
        )
    {
        return Err(why);
    }
    Ok((cases, baseline))
}

/// 置き場に記録して、終了コードを決める（`--table` を渡したとき）
fn keep_and_settle(keep: &Keep, run: &Run, rendered: &str, report: &str) -> Result<u8, String> {
    let settled = settle(keep, run);
    record(keep, run.now, rendered, report, &settled)?;
    Ok(settled.code)
}

/// 1 枚と表を作って `target/perf/` に書くのに要るもの
struct Written<'a> {
    table_name: &'a str,
    now: &'a Table,
    baseline: Option<&'a Table>,
    findings: &'a [Finding],
    measured: &'a Measured,
    rebuilt: Option<&'a table::Rebuilt>,
    elapsed_secs: u64,
}

/// 書いたもの（置き場と、同じ中身の文字列）
struct Outputs {
    /// 表（TSV）の文
    table: String,
    /// 1 枚（Markdown）の文
    report: String,
    /// 1 枚を書いた所
    report_file: PathBuf,
}

impl Written<'_> {
    /// `target/perf/last.tsv` と `target/perf/report.md` に書く
    fn write_to(&self, target: &Path) -> Result<Outputs, String> {
        let slow: Vec<(String, u64)> = self.measured.slow.clone().into_iter().collect();
        let report = Report {
            table_name: self.table_name,
            now: self.now,
            baseline: self.baseline,
            findings: self.findings,
            not_measured: &self.measured.failed,
            rounds: &self.measured.rounds,
            slow: &slow,
            rebuilt: self.rebuilt,
            elapsed_secs: self.elapsed_secs,
        }
        .render();
        let table = self.now.render().map_err(|problem| problem.to_string())?;
        let report_file = target.join("perf").join("report.md");
        write(&target.join("perf").join("last.tsv"), &table)?;
        write(&report_file, &report)?;
        Ok(Outputs {
            table,
            report,
            report_file,
        })
    }
}

/// 戻りが残っていれば [`confirm`] で確かめる。建てられなかったときは、わけを言って、表と比べた判定のまま
/// 続ける（戻りを見落とす側ではなく、環境の違いを戻りと言ってしまう側に倒れるだけ）
fn confirm_or_explain(ctx: &Confirm, findings: &mut Vec<Finding>) -> Option<table::Rebuilt> {
    match confirm(ctx, findings) {
        Ok(rebuilt) => rebuilt,
        Err(why) => {
            println!("perf: could not confirm against the baseline commit: {why}");
            None
        }
    }
}

/// [`confirm`] に渡すもの
struct Confirm<'a> {
    /// リポジトリの根
    root: &'a Path,
    /// ビルドの置き場（`target`）
    target: &'a Path,
    /// ビルドの種類（基準も同じ種類で建てる）
    profile: Profile,
    /// 1 場面あたりの回数（今の流しと同じ）
    runs: u32,
    /// 今の流し方（入力の置き場と、機械が空くのを待つかを借りる）
    runner: &'a Runner,
    /// 全部の場面（名前で選ぶために渡す）
    cases: &'a [Case],
    /// 受け入れた基準の表（頭にある commit を建てる）
    baseline: &'a Table,
    /// 今の表
    now: &'a Table,
}

/// 戻りが残った場面を、**基準の表を取った commit を建てて測り直し**、同じ実行の中の比で決め直す。
/// `findings` のうち、その場面の行を新しい判定で置き換える
///
/// 建てないのは、戻りがない／基準と今が同じ commit／基準の commit が分からない（`-`）とき。
/// 建てられなかった（古いコードが今の rustc で通らないなど）ときは `Err`。呼ぶ側は、表と比べた判定のまま続ける
fn confirm(ctx: &Confirm, findings: &mut Vec<Finding>) -> Result<Option<table::Rebuilt>, String> {
    let commit = ctx.baseline.header.commit.clone();
    let still = to_confirm(findings, &commit, &ctx.now.header.commit);
    if still.is_empty() {
        return Ok(None);
    }
    println!(
        "confirming against the baseline commit {commit}: {}",
        still.iter().cloned().collect::<Vec<_>>().join(", ")
    );
    let base_root = ctx.target.join("perf").join("base").join(&commit);
    let binary = build_baseline(ctx.root, &commit, &base_root, ctx.profile)?;
    let chosen: Vec<&Case> = ctx
        .cases
        .iter()
        .filter(|case| still.contains(&case.name))
        .collect();
    let runner = Runner {
        binary,
        generated: ctx.runner.generated.clone(),
        shots: ctx.target.join("perf").join("base-shots"),
        waits: ctx.runner.waits,
    };
    let mut measured = Measured::default();
    runner.measure(&chosen, ctx.runs, &mut measured);
    // 頭は「基準の commit を、今の環境で測った」もの（比べられるかを決める項目は今と同じ）
    let fresh = Table {
        header: Header {
            commit: commit.clone(),
            ..ctx.now.header.clone()
        },
        rows: measured.rows(ctx.cases),
    };
    let judged = table::compare(
        &only_cases(&fresh, &still),
        &only_cases(ctx.now, &still),
        &Thresholds::default(),
    )
    .map_err(|incomparable| incomparable.to_string())?;
    let before = std::mem::take(findings);
    let missing = only_in_the_table(&before, &judged, &still);
    if !missing.is_empty() {
        println!(
            "the rebuilt baseline has no value for {}: keeping the judgement against the table",
            missing.join(", ")
        );
    }
    let after = replace_cases(&before, judged, &still);
    let (settled, kept) = settled_and_kept(&before, &after, &still);
    *findings = after;
    Ok(Some(table::Rebuilt {
        commit,
        cases: still.into_iter().collect(),
        settled,
        kept,
    }))
}

/// `dir` の下にある、今の基準（`keep`）でない基準の作業木（これは消してよい。要るときに建て直せる）
fn stale_baselines(dir: &Path, keep: &str) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.is_dir()
                && path
                    .file_name()
                    .is_some_and(|name| name != OsStr::new(keep))
        })
        .collect()
}

/// 建て直して確かめる場面（戻りが残っている場面の名前）。次のときは確かめない（空を返す）:
/// 戻りがない／基準と今が同じ commit（建てても同じものを測る）／基準の commit が分からない（`-`）
fn to_confirm(findings: &[Finding], baseline_commit: &str, now_commit: &str) -> BTreeSet<String> {
    if baseline_commit == now_commit || baseline_commit == "-" {
        return BTreeSet::new();
    }
    regressed_cases(findings)
        .into_iter()
        .map(str::to_string)
        .collect()
}

/// 基準の commit を一時の作業木に建てて、場面を流せるバイナリを返す（置き場は今のビルドと分ける）
fn build_baseline(
    root: &Path,
    commit: &str,
    base_root: &Path,
    profile: Profile,
) -> Result<PathBuf, String> {
    let git = |args: &[&str]| -> Result<(), String> {
        let output = Command::new("git")
            .args(args)
            .current_dir(root)
            .output()
            .map_err(|error| format!("git: {error}"))?;
        if output.status.success() {
            Ok(())
        } else {
            Err(String::from_utf8_lossy(&output.stderr).trim().to_string())
        }
    };
    // 前の流しが残した登録（置き場ごと消されていることがある）を片づけてから建てる。
    // 基準が動いたら、前の基準の作業木（置き場は 2 GB を超える）も片づける
    let _ = git(&["worktree", "prune"]);
    if let Some(parent) = base_root.parent() {
        for stale in stale_baselines(parent, commit) {
            let path = stale.to_string_lossy().to_string();
            let _ = git(&["worktree", "remove", "--force", &path]);
            let _ = fs::remove_dir_all(&stale);
        }
    }
    if !base_root.join(".git").exists() {
        let path = base_root.to_string_lossy().to_string();
        git(&["worktree", "add", "--detach", "--force", &path, commit])
            .map_err(|why| format!("git worktree add {commit}: {why}"))?;
    }
    shot::build_zz_in(base_root, profile, &base_root.join("target"))
}

/// 建て直して確かめた結果の数（落ち着いた数、残った数）。
/// 「落ち着いた」= 表と比べると戻りだったが、確かめたあとは戻りでなくなった値の数。
/// 建て直した基準に値がなく表の判定を残したものは、戻りのまま「残った数」に入る
fn settled_and_kept(
    before: &[Finding],
    after: &[Finding],
    cases: &BTreeSet<String>,
) -> (usize, usize) {
    let regressions = |findings: &[Finding]| {
        findings
            .iter()
            .filter(|finding| {
                finding.verdict == Verdict::Regression && cases.contains(&finding.case)
            })
            .count()
    };
    let was = regressions(before);
    let kept = regressions(after);
    (was.saturating_sub(kept), kept)
}

/// 表と比べた判定はあるが、建て直した基準では比べられなかった値（`<場面> <値の名前>`）
fn only_in_the_table(
    before: &[Finding],
    fresh: &[Finding],
    cases: &BTreeSet<String>,
) -> Vec<String> {
    let decided: BTreeSet<(&str, &str)> = fresh
        .iter()
        .filter(|finding| finding.verdict != Verdict::New)
        .map(|finding| (finding.case.as_str(), finding.metric.as_str()))
        .collect();
    before
        .iter()
        .filter(|finding| {
            cases.contains(&finding.case)
                && !decided.contains(&(finding.case.as_str(), finding.metric.as_str()))
        })
        .map(|finding| format!("{} {}", finding.case, finding.metric))
        .collect()
}

/// `cases` の場面の行だけを取り出した表（頭はそのまま）
fn only_cases(table: &Table, cases: &BTreeSet<String>) -> Table {
    Table {
        header: table.header.clone(),
        rows: table
            .rows
            .iter()
            .filter(|row| cases.contains(&row.case))
            .cloned()
            .collect(),
    }
}

/// `cases` の場面の判定を `fresh` のものに差し替える（ほかの場面はそのまま。並びは場面・値の名前の順）
fn replace_cases(
    findings: &[Finding],
    fresh: Vec<Finding>,
    cases: &BTreeSet<String>,
) -> Vec<Finding> {
    // 建て直した基準に値がないもの（`New`。場面や区切りの名前が変わった・古い binary が流せなかった）は、
    // 比で言えることがないので**表と比べた判定を残す**（戻りを消さない側に倒す）
    let decided: BTreeSet<(&str, &str)> = fresh
        .iter()
        .filter(|finding| finding.verdict != Verdict::New)
        .map(|finding| (finding.case.as_str(), finding.metric.as_str()))
        .collect();
    let mut kept: Vec<Finding> = findings
        .iter()
        .filter(|finding| {
            !cases.contains(&finding.case)
                || !decided.contains(&(finding.case.as_str(), finding.metric.as_str()))
        })
        .cloned()
        .collect();
    kept.extend(
        fresh
            .into_iter()
            .filter(|finding| finding.verdict != Verdict::New),
    );
    kept.sort_by(|a, b| {
        a.case
            .cmp(&b.case)
            .then_with(|| a.metric.cmp(&b.metric))
            .then_with(|| a.kind.cmp(&b.kind))
    });
    kept
}

/// どの場面を流したか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Scope {
    /// 全部（名前を選ばなかった）。基準にするときは、基準をまるごと置き換える（なくなった場面の行も消える）
    All,
    /// 名前を選んだ場面だけ。基準にするときは、流した場面の行だけを置き換え、ほかの場面の行は残す
    Chosen,
}

/// 基準と比べた様子（基準の置き場を渡したとき）
#[derive(Debug, Clone, Copy)]
enum Against<'a> {
    /// 置き場に基準がない
    Nothing,
    /// 比べた
    Compared(&'a Table),
    /// 頭の行が違って比べられなかった
    Incomparable(&'a Table, &'a table::Incomparable),
}

/// 流して比べた結果（[`settle`] に渡すもの）
struct Run<'a> {
    /// 今の表
    now: &'a Table,
    against: Against<'a>,
    scope: Scope,
    findings: &'a [Finding],
    /// 測れなかった場面
    failed: &'a [NotMeasured],
}

/// 基準の置き場について決めたこと
#[derive(Debug, PartialEq, Eq)]
struct Settled {
    /// 終了コード
    code: u8,
    /// 置き換える基準（置き換えないなら `None`）
    baseline: Option<Table>,
    /// 標準出力に出す行（頭に `perf: ` を付けて出す）
    notes: Vec<String>,
}

/// 流した結果の終了コード: 測れなかった場面があれば 2、なければ戻りがあれば 1、なければ 0（疑いだけなら 0）
fn exit_code(findings: &[Finding], failed: &[NotMeasured]) -> u8 {
    if failed.is_empty() {
        Summary::of(findings).exit_code()
    } else {
        NOT_MEASURED
    }
}

/// 基準の置き場について決める（値を受けて値を返すだけ。書くのは [`record`]）。終了コードは [`exit_code`] から、
/// 比べられなかった・基準がないときは 2 に、基準にしたら 0 にする。基準にするのは全部の場面を測れたときだけ。
/// 場面を選んで流したときは、流した場面の行だけを置き換える（比べられない基準とは混ぜずに断る）
fn settle(keep: &Keep, run: &Run<'_>) -> Settled {
    let mut code = exit_code(run.findings, run.failed);
    let mut notes = Vec::new();
    if let Against::Incomparable(_, why) = run.against {
        notes.push(why.to_string());
        code = NOT_MEASURED;
    }
    let dir = keep.dir.display();
    if keep.accept.is_none() {
        if matches!(run.against, Against::Nothing) {
            notes.push(format!(
                "no baseline in {dir} (run with --accept --reason <text> to make one)"
            ));
            code = NOT_MEASURED;
        }
        return Settled {
            code,
            baseline: None,
            notes,
        };
    }
    if !run.failed.is_empty() {
        notes.push("not accepted (some scenes were not measured)".to_string());
        return Settled {
            code,
            baseline: None,
            notes,
        };
    }
    let accepted = match (run.against, run.scope) {
        (Against::Compared(old) | Against::Incomparable(old, _), Scope::Chosen) => {
            table::with_cases_replaced(old, run.now)
        }
        _ => Ok(run.now.clone()),
    };
    let Ok(baseline) = accepted else {
        notes.push(
            "not accepted: only the chosen scenes were measured, and the rest of the baseline is not \
             comparable with them (accept all scenes to replace it)"
                .to_string(),
        );
        return Settled {
            code: NOT_MEASURED,
            baseline: None,
            notes,
        };
    };
    notes.push(match run.scope {
        Scope::All => format!("accepted as the baseline in {dir}"),
        Scope::Chosen => format!(
            "accepted the chosen scenes into the baseline in {dir} (the other scenes keep their values)"
        ),
    });
    let judged = run.now.rows.iter().filter(|row| row.kind != Kind::Span);
    let (noisy, values) = judged.fold((0, 0), |(noisy, values), row| {
        (noisy + usize::from(row.noisy), values + 1)
    });
    if noisy > 0 {
        notes.push(format!(
            "{noisy} of the {values} values put into the baseline are marked noisy (measured while the \
             machine was busy, or spread widely; the `noisy` column)"
        ));
    }
    Settled {
        code: 0,
        baseline: Some(baseline),
        notes,
    }
}

/// 基準の置き場に、今の表・1 枚・履歴を書き、決めたとおりに基準を置き換え（履歴に、いつ・どの commit で・なぜを
/// 残す）、決めたことを出す
fn record(
    keep: &Keep,
    now: &Table,
    rendered: &str,
    report: &str,
    settled: &Settled,
) -> Result<(), String> {
    let history = keep.dir.join("history.tsv");
    write(&keep.dir.join("last.tsv"), rendered)?;
    write(&keep.dir.join("last.md"), report)?;
    append_history(&history, &table::history_rows(now))?;
    if let (Some(baseline), Some(reason)) = (&settled.baseline, &keep.accept) {
        let text = baseline.render().map_err(|problem| problem.to_string())?;
        write(&keep.dir.join(BASELINE), &text)?;
        append_history(&history, &table::accepted_note(&now.header, reason))?;
    }
    for note in &settled.notes {
        println!("perf: {note}");
    }
    Ok(())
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
        assert_eq!(default.runs, None);
        assert_eq!(default.profile(), Profile::Release);
        assert!(default.keep.is_none() && default.names.is_empty());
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
        assert_eq!(options.runs, Some(3));
        assert_eq!(
            options.keep,
            Some(Keep {
                dir: PathBuf::from("t/x"),
                accept: Some("faster find".to_string()),
            })
        );
        assert_eq!(options.profile(), Profile::Debug);
        assert_eq!(options.dir, Some(PathBuf::from("drafts")));
        assert_eq!(options.names, ["text-10m", "md-20m"]);
        // 比べるだけ（基準は動かさない）
        assert_eq!(
            parsed(&["--table", "t"]).unwrap().keep,
            Some(Keep {
                dir: PathBuf::from("t"),
                accept: None,
            })
        );
        // 使い方の誤り
        assert!(parsed(&["--runs"]).is_err());
        assert!(parsed(&["--runs", "0"]).is_err());
        assert!(parsed(&["--runs", "many"]).is_err());
        assert!(parsed(&["--accept", "--reason", "x"]).is_err());
        assert!(parsed(&["--fast"]).is_err());
        // 基準を動かすわけは必ず書く（空白だけも断る）。わけだけを書くのも誤り
        let no_reason = parsed(&["--table", "t", "--accept"]).unwrap_err();
        assert!(no_reason.contains("--accept needs --reason"), "{no_reason}");
        assert!(parsed(&["--table", "t", "--accept", "--reason", " "]).is_err());
        assert!(parsed(&["--table", "t", "--reason", "x"]).is_err());
        // 流さない・比べない道
        assert_eq!(parsed(&["--smoke", "text-10m"]).unwrap().mode, Mode::Smoke);
        let selftest = parsed(&["--selftest", "--debug", "--no-wait"]).unwrap();
        assert!(selftest.mode == Mode::Selftest && selftest.debug && selftest.no_wait);
        assert_eq!(
            parsed(&["--compare", "now.tsv", "base.tsv"]).unwrap().mode,
            Mode::Compare(PathBuf::from("now.tsv"), PathBuf::from("base.tsv"))
        );
        assert!(parsed(&["--compare", "now.tsv"]).is_err());
        assert!(parsed(&["--smoke", "--selftest"]).is_err());
        assert!(parsed(&["--smoke", "--table", "t"]).is_err());
    }

    #[test]
    fn the_load_is_read_in_hundredths() {
        assert_eq!(parse_load("2.10 1.50 1.20 3/900 12345\n"), Some(210));
        assert_eq!(parse_load("0.00 0.01 0.05 1/100 1\n"), Some(0));
        assert_eq!(parse_load("12.00 8.00 4.00 2/300 9\n"), Some(1_200));
        assert_eq!(parse_load(""), None);
        assert_eq!(parse_load("busy"), None);
    }

    /// macOS の `sysctl -n vm.loadavg` は、3 つの値を波括弧で囲んで出す
    #[test]
    fn the_load_on_macos_is_read_in_hundredths() {
        assert_eq!(parse_sysctl_load("{ 2.10 1.50 1.20 }\n"), Some(210));
        assert_eq!(parse_sysctl_load("{ 15.11 8.40 5.48 }\n"), Some(1_511));
        assert_eq!(parse_sysctl_load("{ 0.00 0.01 0.05 }"), Some(0));
        assert_eq!(parse_sysctl_load(""), None);
        assert_eq!(parse_sysctl_load("{ }\n"), None);
        // 囲みのない形（Linux の形）は読まない
        assert_eq!(parse_sysctl_load("2.10 1.50 1.20 3/900 12345\n"), None);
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

    /// 判定を作るための小さな助け（テストの中だけ）
    fn judged(case: &str, metric: &str, verdict: Verdict) -> Finding {
        Finding {
            case: case.to_string(),
            metric: metric.to_string(),
            kind: table::Kind::Time,
            verdict,
            baseline: None,
            now: None,
        }
    }

    /// 基準を丸ごと動かす流しでは確かめない（場面を選んだ `--accept` では確かめる）
    #[test]
    fn a_run_that_replaces_the_whole_baseline_does_not_confirm() {
        let options = |accept: Option<&str>, names: &[&str]| Options {
            runs: None,
            keep: Some(Keep {
                dir: PathBuf::from("/tmp/table"),
                accept: accept.map(str::to_string),
            }),
            debug: false,
            dir: None,
            no_wait: false,
            mode: Mode::Measure,
            names: names.iter().map(|name| (*name).to_string()).collect(),
        };
        assert!(replacing_the_baseline(&options(Some("faster now"), &[])));
        // 場面を選んだときは、ほかの場面の値が表に残るので確かめる
        assert!(!replacing_the_baseline(&options(
            Some("faster now"),
            &["text"]
        )));
        assert!(!replacing_the_baseline(&options(None, &[])));
        // 置き場を渡していなければ、比べてもいない
        let mut without_a_table = options(Some("faster now"), &[]);
        without_a_table.keep = None;
        assert!(!replacing_the_baseline(&without_a_table));
    }

    /// 建て直して確かめるのは、戻りが残っていて、基準が別の commit のときだけ
    #[test]
    fn the_baseline_commit_is_rebuilt_only_when_a_regression_is_left() {
        let regressed = [
            judged("a", "open", Verdict::Same),
            judged("b", "open", Verdict::Regression),
        ];
        assert_eq!(
            to_confirm(&regressed, "abc1234", "def5678"),
            BTreeSet::from(["b".to_string()])
        );
        // 戻りがない
        let calm = [judged("a", "open", Verdict::Suspect(Vec::new()))];
        assert!(to_confirm(&calm, "abc1234", "def5678").is_empty());
        // 基準が今と同じ commit（建てても同じものを測る）
        assert!(to_confirm(&regressed, "abc1234", "abc1234").is_empty());
        // 基準の commit が分からない
        assert!(to_confirm(&regressed, "-", "def5678").is_empty());
    }

    /// 今の基準でない作業木だけを「片づけてよい」と数える（名前が commit のフォルダ）
    #[test]
    fn only_the_other_baselines_are_stale() {
        let dir = std::env::temp_dir().join(format!("zz-stale-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        for name in ["abc1234", "def5678", "ghi9012"] {
            fs::create_dir_all(dir.join(name)).unwrap();
        }
        fs::write(dir.join("note.txt"), b"x").unwrap();
        let mut stale: Vec<String> = stale_baselines(&dir, "def5678")
            .iter()
            .filter_map(|path| path.file_name()?.to_str().map(str::to_string))
            .collect();
        stale.sort();
        assert_eq!(stale, ["abc1234", "ghi9012"]);
        // フォルダがなければ、片づけるものもない
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!(stale_baselines(&dir, "def5678"), Vec::<PathBuf>::new());
    }

    /// 建て直した基準に値がない値（`New`）は、表と比べた判定のまま残る（戻りを消さない）
    #[test]
    fn a_value_the_rebuilt_baseline_lacks_keeps_its_judgement() {
        let cases = BTreeSet::from(["text".to_string()]);
        let before = vec![
            judged("text", "open", Verdict::Regression),
            // 区切りの名前が変わった・古い binary が流せなかった値
            judged("text", "vim.key", Verdict::Regression),
        ];
        let fresh = vec![
            judged("text", "open", Verdict::Same),
            judged("text", "vim.key", Verdict::New),
        ];
        assert_eq!(only_in_the_table(&before, &fresh, &cases), ["text vim.key"]);
        let after = replace_cases(&before, fresh, &cases);
        assert_eq!(
            after
                .iter()
                .map(|finding| (finding.metric.as_str(), finding.verdict.clone()))
                .collect::<Vec<_>>(),
            [("open", Verdict::Same), ("vim.key", Verdict::Regression)]
        );
        // 残った戻り 1 件。落ち着いたのは 1 件
        assert_eq!(settled_and_kept(&before, &after, &cases), (1, 1));
    }

    /// 落ち着いた数と残った数は、表と比べた戻りから、建て直して比べても残った戻りを引いたもの
    #[test]
    fn the_rebuilt_judgement_counts_what_settled_and_what_stayed() {
        let cases = BTreeSet::from(["b".to_string()]);
        let against_table = [
            judged("a", "open", Verdict::Regression),
            judged("b", "open", Verdict::Regression),
            judged("b", "save", Verdict::Regression),
            judged("b", "rss_peak", Verdict::Regression),
        ];
        let against_rebuilt = [
            judged("b", "open", Verdict::Same),
            judged("b", "save", Verdict::Regression),
            judged("b", "rss_peak", Verdict::Faster),
        ];
        // 場面 `a` の戻りは数えない（建て直して比べていないので）
        assert_eq!(
            settled_and_kept(&against_table, &against_rebuilt, &cases),
            (2, 1)
        );
        // 全部残れば、落ち着いた数は 0
        let all_kept = [
            judged("b", "open", Verdict::Regression),
            judged("b", "save", Verdict::Regression),
            judged("b", "rss_peak", Verdict::Regression),
        ];
        assert_eq!(settled_and_kept(&against_table, &all_kept, &cases), (0, 3));
    }

    /// 建て直した基準の判定で、その場面の行だけが置き換わる（ほかの場面はそのまま）
    #[test]
    fn rejudged_cases_replace_only_their_own_rows() {
        let findings = vec![
            judged("a", "open", Verdict::Same),
            judged("b", "open", Verdict::Regression),
            judged("b", "save", Verdict::Regression),
            judged("c", "open", Verdict::Faster),
        ];
        let fresh = vec![
            judged("b", "open", Verdict::Same),
            judged("b", "save", Verdict::Regression),
        ];
        let cases = BTreeSet::from(["b".to_string()]);
        let after = replace_cases(&findings, fresh, &cases);
        let shown: Vec<(&str, &str, &Verdict)> = after
            .iter()
            .map(|finding| {
                (
                    finding.case.as_str(),
                    finding.metric.as_str(),
                    &finding.verdict,
                )
            })
            .collect();
        assert_eq!(
            shown,
            [
                ("a", "open", &Verdict::Same),
                ("b", "open", &Verdict::Same),
                ("b", "save", &Verdict::Regression),
                ("c", "open", &Verdict::Faster),
            ]
        );
    }

    /// 場面を絞った表は、その場面の行だけを持つ（頭はそのまま）
    #[test]
    fn a_table_can_be_narrowed_to_some_cases() {
        let row = |case: &str, metric: &str| table::Row {
            case: case.to_string(),
            metric: metric.to_string(),
            kind: table::Kind::Time,
            stats: table::Stats {
                median: 10,
                min: 10,
                max: 10,
                n: 1,
            },
            noisy: false,
        };
        let table = Table {
            header: header_for_test(),
            rows: vec![row("a", "open"), row("b", "open"), row("b", "save")],
        };
        let narrowed = only_cases(&table, &BTreeSet::from(["b".to_string()]));
        assert_eq!(narrowed.header, table.header);
        assert_eq!(
            narrowed
                .rows
                .iter()
                .map(|row| (row.case.as_str(), row.metric.as_str()))
                .collect::<Vec<_>>(),
            [("b", "open"), ("b", "save")]
        );
    }

    /// リポジトリの時間を測る場面は、全部読めて、測る場面として使える（区切りがある・作る入力の名前が読める）。
    /// 名前を渡さなければ、道具の確かめの場面は入らない
    #[test]
    fn every_case_in_the_repository_can_be_measured() {
        let dir = cases_dir(&crate::root());
        let cases = load_cases(&dir, &[]).unwrap();
        let names: Vec<&str> = cases.iter().map(|case| case.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "blink-100m",
                "csv-10m",
                "diff-10m",
                "line-10m",
                "line-256k",
                "line-ja-1m",
                "marks-1m",
                "md-20m",
                "md-500k",
                "ruler-10m",
                "rust-500k",
                "text-100m",
                "text-10m",
            ]
        );
        for case in &cases {
            // 測った操作が走ったことを終わりの絵のあとでログで確かめるので、細かさは debug（操作の名前の行が
            // debug に出る）。debug で増えるのは zz の操作ごとに数行で（ほかのクレートは warn から。こまごとの行は
            // ない）、入力の大きさでは増えない
            assert_eq!(case.scene.log_level, "debug", "{}", case.name);
            // 入力はどれも作るもの（リポジトリに大きいファイルを置かない）で、縮めた大きさでも読める名前
            let inputs = collect::generated(&case.scene).unwrap();
            assert!(!inputs.is_empty(), "{}", case.name);
            for spec in inputs {
                assert!(spec.capped(SMOKE_BYTES).is_ok(), "{}", case.name);
            }
        }
    }

    /// 道具の確かめの場面は、入力が 1 つで、遅いほうの入力はその 4 倍の同じ種類
    #[test]
    fn the_selftest_scene_has_one_input_a_quarter_of_the_slow_one() {
        let cases = load_cases(&cases_dir(&crate::root()), &[SELFTEST.to_string()]).unwrap();
        let [case] = cases.as_slice() else {
            unreachable!("one scene was asked for");
        };
        let inputs = collect::generated(&case.scene).unwrap();
        let slow = input::GenSpec::parse(SELFTEST_SLOW_INPUT).unwrap();
        assert_eq!(inputs.len(), 1);
        assert_eq!(inputs[0].kind(), slow.kind());
        assert_eq!(inputs[0].bytes() * 4, slow.bytes());
    }

    /// 表の頭の行（作り話）
    fn header_for_test() -> Header {
        Header {
            commit: "abc1234".to_string(),
            date: "2000-01-02".to_string(),
            runs: 5,
            input_version: "v1".to_string(),
            os: "linux".to_string(),
            build: "release".to_string(),
            renderer: "-".to_string(),
            kernel: "6.12.121".to_string(),
            gpu: "-".to_string(),
            rustc: "1.100.1".to_string(),
        }
    }

    /// 場面ごとに `open` の値を 1 つ持つ表（値は作った数）
    fn table_of(cases: &[(&str, u64)]) -> Table {
        Table {
            header: header_for_test(),
            rows: cases
                .iter()
                .filter_map(|(case, micros)| {
                    table::Row::from_samples(case, "open", table::Kind::Time, &[*micros], false)
                })
                .collect(),
        }
    }

    /// 終了コードと、基準を置き換えるかの分かれ道。場面を選んで基準にしたときは、流さなかった場面の行が残る
    #[test]
    fn the_exit_code_and_the_new_baseline_after_a_run() {
        let old = table_of(&[("a", 100_000), ("b", 200_000), ("c", 300_000)]);
        let now = table_of(&[("a", 110_000), ("b", 190_000), ("c", 310_000)]);
        let only_b = table_of(&[("b", 150_000)]);
        let debug = Table {
            header: Header {
                build: "debug".to_string(),
                ..header_for_test()
            },
            ..old.clone()
        };
        let why = table::comparable(&debug.header, &now.header).unwrap_err();
        let regressed = [Finding {
            case: "a".to_string(),
            metric: "open".to_string(),
            kind: table::Kind::Time,
            verdict: Verdict::Regression,
            baseline: None,
            now: None,
        }];
        let failed = [NotMeasured {
            case: "b".to_string(),
            detail: "zz did not finish in 360 s".to_string(),
        }];
        let settled = |accept: Option<&str>,
                       against: Against<'_>,
                       scope: Scope,
                       now: &Table,
                       findings: &[Finding],
                       failed: &[NotMeasured]| {
            let keep = Keep {
                dir: PathBuf::from("table"),
                accept: accept.map(str::to_string),
            };
            let run = Run {
                now,
                against,
                scope,
                findings,
                failed,
            };
            let settled = settle(&keep, &run);
            (settled.code, settled.baseline)
        };
        let (compared, nothing) = (Against::Compared(&old), Against::Nothing);
        let incomparable = Against::Incomparable(&debug, &why);
        let reason = Some("first baseline");
        let all = Scope::All;
        // 比べるだけ: 戻りがあれば 1、測れなかった場面・基準がない・比べられないなら 2
        assert_eq!(settled(None, compared, all, &now, &[], &[]), (0, None));
        assert_eq!(
            settled(None, compared, all, &now, &regressed, &[]),
            (1, None)
        );
        assert_eq!(
            settled(None, compared, all, &now, &regressed, &failed),
            (2, None)
        );
        assert_eq!(settled(None, nothing, all, &now, &[], &[]), (2, None));
        assert_eq!(settled(None, incomparable, all, &now, &[], &[]), (2, None));
        let chosen = Scope::Chosen;
        assert_eq!(
            settled(None, compared, chosen, &only_b, &[], &[]),
            (0, None)
        );
        // 基準にする: 全部の場面を測れたときだけ。戻りがあっても、比べられない基準でも、まるごと置き換えて 0
        let whole = Some(now.clone());
        assert_eq!(
            settled(reason, nothing, all, &now, &[], &[]),
            (0, whole.clone())
        );
        assert_eq!(
            settled(reason, compared, all, &now, &regressed, &[]),
            (0, whole.clone())
        );
        assert_eq!(
            settled(reason, incomparable, all, &now, &[], &[]),
            (0, whole)
        );
        assert_eq!(
            settled(reason, compared, all, &now, &[], &failed),
            (2, None)
        );
        // 場面を選んで基準にする: 流した場面の行だけを置き換え、ほかの場面の行は残す。比べられない基準とは混ぜない
        let merged = table_of(&[("a", 100_000), ("b", 150_000), ("c", 300_000)]);
        assert_eq!(
            settled(reason, compared, chosen, &only_b, &[], &[]),
            (0, Some(merged))
        );
        assert_eq!(
            settled(reason, nothing, chosen, &only_b, &[], &[]),
            (0, Some(only_b.clone()))
        );
        assert_eq!(
            settled(reason, incomparable, chosen, &only_b, &[], &[]),
            (2, None)
        );
    }

    /// 印の付いた値（込んだ機械で測った・幅が広い）を基準にするときは、黙らずに数を言う（印は基準の表にも残る）
    #[test]
    fn noisy_values_put_into_the_baseline_are_told() {
        let mut now = table_of(&[("a", 100_000), ("b", 200_000)]);
        now.rows[1].noisy = true;
        now.rows.extend(table::Row::from_samples(
            "a",
            "vim.key",
            table::Kind::Span,
            &[1, 1_000],
            false,
        ));
        let keep = Keep {
            dir: PathBuf::from("table"),
            accept: Some("x".to_string()),
        };
        let run = Run {
            now: &now,
            against: Against::Nothing,
            scope: Scope::All,
            findings: &[],
            failed: &[],
        };
        let settled = settle(&keep, &run);
        assert_eq!(settled.code, 0);
        assert!(
            settled
                .notes
                .iter()
                .any(|note| note
                    .starts_with("1 of the 2 values put into the baseline are marked noisy")),
            "{:?}",
            settled.notes
        );
        assert_eq!(
            settled.baseline.map(|table| table.rows),
            Some(now.rows.clone())
        );
        // 印がなければ言わない
        let quiet = table_of(&[("a", 100_000), ("b", 200_000)]);
        let run = Run {
            now: &quiet,
            against: Against::Nothing,
            scope: Scope::All,
            findings: &[],
            failed: &[],
        };
        assert!(
            !settle(&keep, &run)
                .notes
                .iter()
                .any(|note| note.contains("noisy"))
        );
    }

    /// 待たない（上限 0）ときも、込んでいれば印を付ける。待つときは、load が下がるか上限までで終える
    #[test]
    fn a_busy_machine_marks_the_run_even_without_waiting() {
        let (zero, ten) = (Duration::ZERO, Duration::from_secs(10));
        let crowded =
            |load, waited, limit| calm_after(load, 800, waited, limit).map(|calm| calm.crowded);
        assert_eq!(crowded(900, zero, zero), Some(true));
        assert_eq!(crowded(800, zero, zero), Some(true));
        assert_eq!(crowded(799, zero, zero), Some(false));
        assert_eq!(crowded(900, ten, CALM_LIMIT), None);
        assert_eq!(crowded(100, ten, CALM_LIMIT), Some(false));
        assert_eq!(crowded(900, CALM_LIMIT, CALM_LIMIT), Some(true));
        assert_eq!(
            calm_after(900, 800, ten, CALM_LIMIT.min(ten)),
            Some(Calm {
                load_hundredths: 900,
                waited: ten,
                crowded: true
            })
        );
        // 込んでいるとみなすのは、論理コアの半分から
        assert_eq!(calm_threshold(16), 800);
        assert_eq!(calm_threshold(1), 50);
    }

    /// 基準の表がなければ「まだない」、読めない・表でなければ誤り（流す前に止める）
    #[test]
    fn a_baseline_that_cannot_be_read_is_an_error() {
        let dir =
            std::env::temp_dir().join(format!("zz-perf-baseline-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("folder.tsv")).unwrap();
        fs::write(dir.join("broken.tsv"), "not a table\n").unwrap();
        let table = table_of(&[("a", 100_000)]);
        fs::write(dir.join(BASELINE), table.render().unwrap()).unwrap();
        assert_eq!(read_baseline(&dir.join("missing.tsv")), Ok(None));
        assert_eq!(read_baseline(&dir.join(BASELINE)), Ok(Some(table)));
        assert!(read_baseline(&dir.join("broken.tsv")).is_err());
        assert!(read_baseline(&dir.join("folder.tsv")).is_err());
        fs::remove_dir_all(&dir).unwrap();
    }

    /// 測り方の違う基準とは、流す前に断る。全部の場面で基準を置き換えるときだけは流す
    #[test]
    fn a_baseline_measured_another_way_stops_before_measuring() {
        let baseline = table_of(&[("a", 100_000)]);
        let same = header_for_test();
        let debug = Header {
            build: "debug".to_string(),
            ..header_for_test()
        };
        let keep = |accept: Option<&str>| Keep {
            dir: PathBuf::from("table"),
            accept: accept.map(str::to_string),
        };
        let stops =
            |accept, now: &Header, scope| refusal(&keep(accept), &baseline, now, scope).is_some();
        let reason = Some("x");
        assert!(!stops(None, &same, Scope::All));
        assert!(!stops(reason, &same, Scope::Chosen));
        assert!(stops(None, &debug, Scope::All));
        assert!(stops(None, &debug, Scope::Chosen));
        assert!(stops(reason, &debug, Scope::Chosen));
        assert!(!stops(reason, &debug, Scope::All));
        // 日付と commit は違っていてよい
        let later = Header {
            commit: "def5678".to_string(),
            date: "2000-02-03".to_string(),
            ..header_for_test()
        };
        assert!(!stops(None, &later, Scope::All));
    }

    /// `--selftest` が「遅くなった」と言えたかは、時間の戻りで見る。時間の境目が効かなくなると（ここでは倍率を
    /// ゆるめて作る）、メモリーの戻りが残っていても、時間の戻りは 0 になり、selftest は落ちる
    #[test]
    fn the_selftest_counts_only_time_regressions() {
        let of = |scale: u64| Table {
            header: header_for_test(),
            rows: [
                ("substitute", table::Kind::Time),
                ("rss_peak", table::Kind::Mem),
            ]
            .into_iter()
            .filter_map(|(metric, kind)| {
                let value = 100_000 * scale;
                table::Row::from_samples("selftest", metric, kind, &[value, value, value], false)
            })
            .collect(),
        };
        let (baseline, slowed) = (of(1), of(4));
        let findings = table::compare(&baseline, &slowed, &Thresholds::default()).unwrap();
        assert_eq!(time_regressions(&findings), 1);
        let loose = Thresholds {
            time: table::Limit {
                ratio_percent: 1_000,
                floor: 10_000,
            },
            ..Thresholds::default()
        };
        let findings = table::compare(&baseline, &slowed, &loose).unwrap();
        assert_eq!(Summary::of(&findings).regressions, 1);
        assert_eq!(time_regressions(&findings), 0);
    }

    /// 待つ上限は 1 回ごとに [`CALM_LIMIT`] までで、合計が [`CALM_BUDGET`] に届いたら 0（待たずに流す）
    #[test]
    fn the_waits_for_the_load_add_up_to_a_budget() {
        let minutes = Duration::from_mins;
        assert_eq!(wait_limit(true, Duration::ZERO), CALM_LIMIT);
        assert_eq!(wait_limit(true, minutes(27)), minutes(3));
        assert_eq!(wait_limit(true, CALM_BUDGET), Duration::ZERO);
        assert_eq!(wait_limit(true, minutes(90)), Duration::ZERO);
        assert_eq!(wait_limit(false, Duration::ZERO), Duration::ZERO);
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
