//! 場面を 1 回流して取れたものを、表の値にする（純粋関数）。
//!
//! - 区切りの時間: 絵を撮る手順（`shot = "名前"`）が区切りで、前の絵（か頭）のあとからその絵の前までの手順の時間の
//!   合計が、その名前の値（[`super::table::segments`]）。場面の再生が書く時間の表には手順の番号しかないので、
//!   場面の手順と番号で突き合わせて、絵の名前を引く
//! - `open`: 起動から最初の手順の前まで
//! - `rss_peak`: zz のプロセスの最大メモリー（取れたときだけ）
//! - スパン: 合計（内訳として出すだけで、判定しない）

use std::collections::{BTreeMap, BTreeSet};

use zz_scene::perf::Timing;
use zz_scene::scene::FileContent;
use zz_scene::{Scene, Step};

use super::input::GenSpec;
use super::table::{Kind, Row, StepTime, segments};

/// 起動から最初の手順の前までの値の名前
pub const OPEN: &str = "open";

/// 最大メモリーの値の名前
pub const RSS_PEAK: &str = "rss_peak";

/// 1 つの値（名前・種類・値）
pub type Value = (String, Kind, u64);

/// 場面の区切りの名前（絵を撮る手順の名前。手順の順）
fn marks(scene: &Scene) -> Vec<&str> {
    scene
        .steps
        .iter()
        .filter_map(|step| match step {
            Step::Shot(name) => Some(name.as_str()),
            _ => None,
        })
        .collect()
}

/// 場面が指す、作る入力（`gen/` で始まる `source`）。名前を読めなければ失敗
pub fn generated(scene: &Scene) -> Result<Vec<GenSpec>, String> {
    scene
        .files
        .iter()
        .filter_map(|file| match &file.content {
            FileContent::Source(source) => GenSpec::from_source(source),
            FileContent::Text(_) | FileContent::Fifo => None,
        })
        .collect()
}

/// 測る場面として使えるか: 区切り（絵）が 1 つ以上あり、区切りの名前がどれも違い、`open` でなく、作る入力の名前が
/// 読める。さらに、測った操作が走ったことをログで確かめる手順（`log`・`wait_log`）が終わりの絵のあとにあり、ログを
/// 確かめる手順（`log`・`no_log`）は終わりの絵の前にない（区切りの時間に入れない）。確かめがないと、操作が走らずに
/// 終わった（コマンドの名前が変わった・キーが効かなくなった）回が「速くなった」と読める。`wait_log` は終わりの絵の
/// 前にも置ける。裏のスレッドの仕事（読み直し・保存）が終わるのを待つ手順で、待つ間も区切りの時間に入れたいため
pub fn check_case(scene: &Scene) -> Result<(), String> {
    let marks = marks(scene);
    if marks.is_empty() {
        return Err("no `shot` step (a shot marks the end of a measured segment)".to_string());
    }
    let mut seen = BTreeSet::new();
    for mark in marks {
        if mark == OPEN {
            return Err(format!("a shot cannot be named {OPEN:?}"));
        }
        if !seen.insert(mark) {
            return Err(format!("two shots are named {mark:?}"));
        }
    }
    let last_shot = scene
        .steps
        .iter()
        .rposition(|step| matches!(step, Step::Shot(_)))
        .map_or(0, |index| index + 1);
    let (measured, after) = scene.steps.split_at(last_shot);
    if measured
        .iter()
        .any(|step| matches!(step, Step::Log(_) | Step::NoLog(_)))
    {
        return Err(
            "a log check before the last shot (it would be timed into a segment; check after the last shot)"
                .to_string(),
        );
    }
    if !after
        .iter()
        .any(|step| matches!(step, Step::Log(_) | Step::WaitLog { .. }))
    {
        return Err(
            "no `log` or `wait_log` step after the last shot (check in the log that the measured work ran)"
                .to_string(),
        );
    }
    generated(scene).map(drop)
}

/// 1 回流して取れた値。`timing` は場面の再生が書いた時間の表、`peak_kib` は最大メモリー。
/// 手順の数が場面と合わなければ（途中で止まった）失敗
pub fn values(scene: &Scene, timing: &Timing, peak_kib: Option<u64>) -> Result<Vec<Value>, String> {
    if timing.steps_us.len() != scene.steps.len() {
        return Err(format!(
            "timed {} of {} steps",
            timing.steps_us.len(),
            scene.steps.len()
        ));
    }
    let open = timing.open_us.ok_or("no `open` row in the timing")?;
    let steps: Vec<StepTime> = scene
        .steps
        .iter()
        .zip(&timing.steps_us)
        .map(|(step, &micros)| StepTime {
            micros,
            shot: match step {
                Step::Shot(name) => Some(name.clone()),
                _ => None,
            },
        })
        .collect();
    let mut values = vec![(OPEN.to_string(), Kind::Time, open)];
    values.extend(
        segments(&steps)
            .into_iter()
            .map(|(name, micros)| (name, Kind::Time, micros)),
    );
    values.extend(peak_kib.map(|kib| (RSS_PEAK.to_string(), Kind::Mem, kib)));
    values.extend(
        timing
            .spans
            .iter()
            .map(|span| (span.name.clone(), Kind::Span, span.total_us)),
    );
    Ok(values)
}

/// 値を指すもの（場面・値の名前・種類）
type Key = (String, String, Kind);

/// 流した回ごとの値を、値ごとに貯めたもの
#[derive(Debug, Default)]
pub struct Samples {
    /// 値が初めて出た順（表の行の順）
    order: Vec<Key>,
    values: BTreeMap<Key, Vec<u64>>,
}

impl Samples {
    /// 場面 `case` を 1 回流して取れた値を足す
    pub fn add(&mut self, case: &str, values: Vec<Value>) {
        for (metric, kind, value) in values {
            let key = (case.to_string(), metric, kind);
            if !self.values.contains_key(&key) {
                self.order.push(key.clone());
            }
            self.values.entry(key).or_default().push(value);
        }
    }

    /// 表の行にする（場面は `cases` の順、値は初めて出た順）。`crowded` の場面の値には印を付け、`skipped` の場面
    /// （測れなかった）は入れない
    pub fn rows(
        &self,
        cases: &[&str],
        crowded: &BTreeSet<String>,
        skipped: &BTreeSet<String>,
    ) -> Vec<Row> {
        cases
            .iter()
            .filter(|case| !skipped.contains(**case))
            .flat_map(|case| self.order.iter().filter(move |key| key.0 == **case))
            .filter_map(|key| {
                let (case, metric, kind) = key;
                let samples = self.values.get(key)?;
                Row::from_samples(case, metric, *kind, samples, crowded.contains(case))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zz_scene::perf::Span;

    fn scene(steps: &str) -> Scene {
        zz_scene::scene::parse(&format!("about = \"x\"\n{steps}")).unwrap()
    }

    const STEPS: &str = "[[step]]\nkeys = \"G\"\n[[step]]\nwait = 100\n[[step]]\nshot = \"end\"\n\
                         [[step]]\nkeys = \"x\"\n[[step]]\nshot = \"char\"\n[[step]]\nkeys = \"u\"\n";

    fn timing(steps_us: &[u64]) -> Timing {
        Timing {
            open_us: Some(900),
            steps_us: steps_us.to_vec(),
            spans: vec![Span {
                name: "vim.key".to_string(),
                count: 3,
                total_us: 70,
                max_us: 40,
            }],
        }
    }

    /// 絵と絵のあいだの手順の合計が区切りの値。絵を撮る時間は足さず、終わりの絵のあとの手順は数えない
    #[test]
    fn segments_end_at_shots_and_leave_out_the_shots_themselves() {
        let values = values(
            &scene(STEPS),
            &timing(&[10, 20, 5_000, 40, 6_000, 80]),
            Some(2_048),
        )
        .unwrap();
        assert_eq!(
            values,
            [
                ("open".to_string(), Kind::Time, 900),
                ("end".to_string(), Kind::Time, 30),
                ("char".to_string(), Kind::Time, 40),
                ("rss_peak".to_string(), Kind::Mem, 2_048),
                ("vim.key".to_string(), Kind::Span, 70),
            ]
        );
    }

    /// 最大メモリーが取れなければ、その値だけない。途中で止まった場面（手順の数が合わない）は値にしない
    #[test]
    fn a_run_that_stopped_early_gives_no_values() {
        let scene = scene(STEPS);
        let full = values(&scene, &timing(&[1, 1, 1, 1, 1, 1]), None).unwrap();
        assert!(full.iter().all(|(name, _, _)| name != RSS_PEAK));
        assert!(values(&scene, &timing(&[1, 1, 1]), None).is_err());
        let mut unopened = timing(&[1, 1, 1, 1, 1, 1]);
        unopened.open_us = None;
        assert!(values(&scene, &unopened, None).is_err());
    }

    /// 終わりの絵のあとの、ログの確かめ
    const CHECK: &str = "[[step]]\nlog = \"file.opened\"\n";

    #[test]
    fn a_case_needs_shots_with_distinct_names_and_readable_inputs() {
        assert!(check_case(&scene(&format!("{STEPS}{CHECK}"))).is_ok());
        assert!(check_case(&scene("[[step]]\nkeys = \"G\"\n")).is_err());
        let twice = format!("[[step]]\nshot = \"a\"\n[[step]]\nshot = \"a\"\n{CHECK}");
        assert!(
            check_case(&scene(&twice))
                .unwrap_err()
                .contains("two shots")
        );
        assert!(check_case(&scene(&format!("[[step]]\nshot = \"open\"\n{CHECK}"))).is_err());
        let input = |source: &str| {
            scene(&format!(
                "[[file]]\nname = \"big.txt\"\nsource = \"{source}\"\n[[step]]\nshot = \"a\"\n{CHECK}"
            ))
        };
        assert!(check_case(&input("gen/log-10m.txt")).is_ok());
        assert!(check_case(&input("files/note.txt")).is_ok());
        assert!(check_case(&input("gen/log-2048k.txt")).is_err());
        assert_eq!(
            generated(&input("gen/log-10m.txt")).unwrap(),
            [GenSpec::parse("log-10m.txt").unwrap()]
        );
    }

    /// 測った操作が走ったことを、終わりの絵のあとでログで確かめる（ない・`no_log` だけ・終わりの絵の前にあるのは誤り。
    /// 裏の仕事を待つ `wait_log` は、終わりの絵の前にも置ける）
    #[test]
    fn a_case_checks_the_log_after_its_last_shot() {
        let case = |steps: &str| check_case(&scene(&format!("[[step]]\nshot = \"a\"\n{steps}")));
        assert!(case(CHECK).is_ok());
        assert!(case("[[step]]\nwait_log = \"file.saved\"\n").is_ok());
        assert!(
            case("[[step]]\nshot = \"b\"\n[[step]]\nallow_log = \"x\"\n[[step]]\nlog = \"a\"\n")
                .is_ok()
        );
        assert!(case("").unwrap_err().contains("no `log`"));
        assert!(
            case("[[step]]\nno_log = \"notice.shown\"\n")
                .unwrap_err()
                .contains("no `log`")
        );
        let before = format!("{CHECK}[[step]]\nshot = \"b\"\n{CHECK}");
        assert!(case(&before).unwrap_err().contains("before the last shot"));
        let no_log_before = format!("[[step]]\nno_log = \"x\"\n[[step]]\nshot = \"b\"\n{CHECK}");
        assert!(
            case(&no_log_before)
                .unwrap_err()
                .contains("before the last shot")
        );
        let wait_before = format!("[[step]]\nwait_log = \"x\"\n[[step]]\nshot = \"b\"\n{CHECK}");
        assert!(case(&wait_before).is_ok());
    }

    /// 回ごとの値は値ごとに貯まり、行は場面の順・初めて出た順。込んでいた場面に印、測れなかった場面は入れない
    #[test]
    fn samples_become_rows_in_the_order_they_first_appeared() {
        let mut samples = Samples::default();
        for value in [100, 300, 200] {
            samples.add(
                "b",
                vec![
                    ("open".to_string(), Kind::Time, value),
                    ("end".to_string(), Kind::Time, 1_000),
                ],
            );
        }
        samples.add("a", vec![("open".to_string(), Kind::Time, 7)]);
        samples.add("c", vec![("open".to_string(), Kind::Time, 9)]);
        let crowded = BTreeSet::from(["a".to_string()]);
        let skipped = BTreeSet::from(["c".to_string()]);
        let rows = samples.rows(&["a", "b", "c"], &crowded, &skipped);
        let shown: Vec<_> = rows
            .iter()
            .map(|row| {
                (
                    row.case.as_str(),
                    row.metric.as_str(),
                    row.stats.median,
                    row.stats.n,
                    row.noisy,
                )
            })
            .collect();
        assert_eq!(
            shown,
            [
                ("a", "open", 7, 1, true),
                // 幅が広い（100〜300）ので印
                ("b", "open", 200, 3, true),
                ("b", "end", 1_000, 3, false),
            ]
        );
    }
}
