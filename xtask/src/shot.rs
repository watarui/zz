//! `cargo xtask shot`: 場面（`scenes/*.toml`）を、ウインドウを出さずに zz のプロセスの中で流して絵を撮る（Linux と macOS）。
//!
//! ```sh
//! cargo xtask shot                    # scenes/ の場面を全部
//! cargo xtask shot key-guide-top      # 名前を選んで
//! cargo xtask shot --keep …           # 一時フォルダを消さずに残す（場所を出す）
//! cargo xtask shot --dir <フォルダ> …   # scenes/ でなく、そのフォルダの場面を流す（書きかけの場面を試す）
//! cargo xtask shot --replay record-replay  # 場面の中で記録した入力の場面を 2 本目として流し、ファイルを比べる
//! cargo xtask shot --jobs 8          # 8 本ずつ同時に流す（既定は 1 本ずつ。lavapipe で同時に流すと描き遅れが増える）
//! cargo xtask shot --accept …        # 要素のツリーを比べずに、通ったシナリオの今のツリーを書く（Linux は基準、macOS は macOS の違い）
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
//! 出力は `target/shots/<場面>/`: `NN-<名前>.png`（倍率 2）、`zz.log`、`result.txt`、`zz.stderr.txt`、要素のツリー
//! `elements.tree`。ログの確かめが 1 つでも落ちた・ログに ERROR の行があった・途中で止まった・並びの確かめ（窓からの
//! はみ出しと、役割のある要素どうしの重なり。zz の `scene_player` が画像ごとに行う）に合わなかった・要素のツリーが
//! 基準と違った場面があれば、終了コードは 0 以外。落ちた場面は、`result.txt` の落ちた手順の行を端末にも出す。画面のスレッドが止まった回数（`perf.stall`）は場面を落とさず、終わりに
//! 全部の場面の分を足して出す。
//!
//! 要素のツリー（[`zz_scene::element_tree`]）は、シナリオのフォルダの `trees/<シナリオ>.tree` と比べる（どの OS も
//! 同じ基準。Linux で devShell のフォントで作る）。違えば、違う行を `target/shots/<シナリオ>/tree-diff.txt` に書いて、
//! そのシナリオを落とす。
//! - 基準とフォントが同じなら、構造（場所と大きさを除いた行）と場所と大きさを比べる。場所か大きさだけが違う要素は
//!   `~` の 1 行、構造の違う行は `-`・`+` で出す
//! - 基準とフォントが違えば（devShell の外）、構造だけを比べる。要素の場所と大きさはフォントで変わるので、
//!   基準を作った機械とフォントが違う機械では比べられない。Linux では、場所と大きさを比べなかったシナリオの数と
//!   名前を終わりに出す
//! - macOS では、基準の構造に macOS の違い（`trees/mac/<シナリオ>.tree`。macOS の構造が基準の構造と違う所だけを
//!   `-`・`+` の構造の行で持つ）を当てたものと、構造だけを比べる。基準に合わなくなった macOS の違いの行は当てずに、
//!   `tree-diff.txt` と終わりに数を出す（合否は当てた行だけで決める）
//! - シナリオの基準がなければ、Linux では落とす（足したシナリオの基準を作り忘れた）。macOS では基準を作れないので、
//!   落とさずに終わりに名前を出す。基準のフォルダそのものがなければ（`--dir` の書きかけのシナリオ）、Linux でも
//!   落とさずに名前を出す
//! - `--accept` は、通ったシナリオの今の要素のツリーを書く。Linux では基準として書き（devShell のフォントを使って
//!   いるときだけ受ける。手元のフォントの場所と大きさを基準に書かない）、新しい基準に合わなくなった macOS の違いの
//!   行を消す。macOS では、基準の構造との違いを macOS の違いとして書き（違いがなければファイルを消す）、基準は
//!   書かない
//! - 画像は比べない（人と作業エージェントが目で見るために撮る）
//!
//! シナリオの `os`（`os = ["linux"]`）にこの OS がなければ、そのシナリオは実行せず、`skip <シナリオ>: …` の行と、
//! 終わりに数と名前を出す（落とさない）
//!
//! Linux では、シナリオの zz は手元に入っているフォントでなく、devShell が渡すフォルダ（[`SCENE_FONTS_ENV`]）の
//! フォントだけで描く（fontconfig の設定を一時フォルダに書いて渡す）。どの機械でも同じフォントになるので、同じ
//! 基準と比べられる。基準にも、手元の機械のフォントは書かれない。`cargo xtask perf` は、利用者と同じ描き方の時間を
//! 測るので、手元のフォントのまま。
//!
//! `--replay` を付けると、場面が通ったあと、その場面の中で入力の記録（`zz: record a scene`）が書き出した場面
//! （一時フォルダの `recordings*/<日時>/scene.toml`）を 2 本目として流す（出力は `target/shots/<場面>.replay/`）。
//! 2 本目も通り、2 本の終わりの作業フォルダで、記録した場面の `[[file]]` のファイルがバイト単位で同じなら通る。

use std::fmt::Write as _;
use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread::sleep;
use std::time::{Duration, Instant};

use zz_scene::Scene;
use zz_scene::element_tree::{self, Places, Side};
use zz_scene::log_check::STALLS_IN_RESULT;
use zz_scene::scene::{FileContent, Os};

/// 使い方
pub const USAGE: &str = "usage: cargo xtask shot [--keep] [--replay] [--accept] [--shard <i/n>] [--jobs <n>] [--dir <folder>] [scene…]";

/// 実行している OS（基準のないシナリオを落とすか・`--accept` を受けるか）
const OS: Os = if cfg!(target_os = "macos") {
    Os::Mac
} else {
    Os::Linux
};

/// シナリオの zz が使うフォントのフォルダ（`:` 区切り）を渡す環境変数（devShell が nixpkgs のフォントを指す。Linux だけ）
const SCENE_FONTS_ENV: &str = "ZZ_SCENE_FONTS";

/// フォントを [`SCENE_FONTS_ENV`] のフォルダに限ったときの、等幅（`monospace`）と UI（`sans-serif`）のフォント
const SCENE_FONT_FAMILIES: [(&str, &str); 2] = [
    ("monospace", "Noto Sans Mono CJK JP"),
    ("sans-serif", "Noto Sans CJK JP"),
];

/// 要素のツリーが基準と違ったときに、違う行を書くファイル（シナリオの出力のフォルダの中）
const TREE_DIFF: &str = "tree-diff.txt";

/// 要素のツリーが基準と違ったとき、端末に出す違う行の数の上限（全部は [`TREE_DIFF`] にある）
const TREE_DIFF_SHOWN: usize = 20;

/// この OS で実行しないシナリオ（シナリオの `os`）の、端末の行の頭（`skip app-menu: not run on mac …`）
const SKIPPED_PREFIX: &str = "skip ";

/// シナリオが落ちたとき、端末に出す落ちた手順の行（`result.txt` の `FAIL` の行）の数の上限
const FAILED_STEPS_SHOWN: usize = 5;

/// 場面の上限（`timeout`）に足す、起動と後始末の分
const STARTUP_ALLOWANCE: Duration = Duration::from_secs(60);

/// zz が終わったかを見直す間
const POLL: Duration = Duration::from_millis(50);

/// macOS で zz を包むコマンド。zz が終わると、最大メモリーを含む rusage を `-o` のファイルに書く（[`max_rss_kib`]）。
/// PATH にある別の `time`（GNU の time は `-l` を知らない）を拾わないよう、場所で指す
const MAC_TIME: &str = "/usr/bin/time";

/// [`MAC_TIME`] が rusage を書くファイル（シナリオの出力のフォルダの中）
const TIME_REPORT: &str = "zz.time.txt";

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
    let (all, skipped) = for_os(zz_scene::load_dir(&scenes_dir, &options.names)?, OS);
    let skipped_note = skipped_note(&skipped, OS);
    if all.is_empty() && options.shard.is_none() {
        if let Some(note) = &skipped_note {
            println!("{note}");
        }
        return Ok(true);
    }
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
    let trees = Trees::new(&scenes_dir, OS, options.accept);
    let fonts_dir = scene_fonts();
    let fonts = fonts_dir.as_deref().map_or(Fonts::System, Fonts::Only);
    trees.check_accept(fonts)?;
    let binary = build_zz(&root, Profile::Debug)?;
    let temp_base = std::env::temp_dir();
    let jobs = options.jobs.min(scenes.len()).max(1);
    if jobs > 1 {
        println!("{} scene(s) with {jobs} jobs", scenes.len());
    }
    // 次に流すシナリオの番号。手の空いた働き手が 1 つずつ取る
    let next = AtomicUsize::new(0);
    // シナリオごとの結果。番号の順に並べ直すため、番号の所に入れる
    let results: Mutex<Vec<Option<Finished>>> = Mutex::new(vec![None; scenes.len()]);
    let shared = Shared {
        scenes_dir: &scenes_dir,
        binary: &binary,
        root: &root,
        temp_base: &temp_base,
        options: &options,
        trees: &trees,
        fonts,
    };
    let run_next = || {
        loop {
            let index = next.fetch_add(1, Ordering::Relaxed);
            let Some((name, scene)) = scenes.get(index) else {
                return;
            };
            let (line, finished) = run_one(name, scene, index, &shared);
            // 終わった順に 1 行ずつ出す（並列でも行は混ざらない）
            println!("{line}");
            if let Ok(mut results) = results.lock() {
                results[index] = Some(finished);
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
    // シナリオごとの要素のツリーの比べのあらまし（名前の順）
    let mut tree_notes = Vec::new();
    for ((name, _), result) in scenes.iter().zip(&results) {
        // 結果のないシナリオ（働き手が途中で落ちた）は落ちたことにする
        let finished = result.unwrap_or(Finished {
            passed: false,
            stalls: 0,
            tree: TreeNote::Nothing,
        });
        all_passed &= finished.passed;
        if finished.stalls > 0 {
            stalls.0 += finished.stalls;
            stalls.1.push(name.as_str());
        }
        tree_notes.push((name.as_str(), finished.tree));
    }
    for note in trees.notes(&tree_notes) {
        println!("{note}");
    }
    if let Some(note) = &skipped_note {
        println!("{note}");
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

/// シナリオ `scenes` を、OS `os` で実行するものと、実行しないもの（シナリオの `os`）の名前に分ける。実行しない
/// ものは、1 本ずつ `skip <シナリオ>: …` の行を出す
fn for_os(scenes: Vec<(String, Scene)>, os: Os) -> (Vec<(String, Scene)>, Vec<String>) {
    let (run, skipped): (Vec<_>, Vec<_>) =
        scenes.into_iter().partition(|(_, scene)| scene.runs_on(os));
    let skipped: Vec<String> = skipped.into_iter().map(|(name, _)| name).collect();
    for name in &skipped {
        println!(
            "{SKIPPED_PREFIX}{name}: not run on {} (see the scene's `os`)",
            os.name()
        );
    }
    (run, skipped)
}

/// OS `os` で実行しなかったシナリオ `skipped` の、終わりに出す 1 行（なければ `None`）
fn skipped_note(skipped: &[String], os: Os) -> Option<String> {
    (!skipped.is_empty()).then(|| {
        format!(
            "skipped {} scene(s) that do not run on {}: {}",
            skipped.len(),
            os.name(),
            skipped.join(", ")
        )
    })
}

/// シナリオを流す働き手が分け合うもの
struct Shared<'a> {
    scenes_dir: &'a Path,
    binary: &'a Path,
    root: &'a Path,
    temp_base: &'a Path,
    options: &'a Options,
    trees: &'a Trees,
    fonts: Fonts<'a>,
}

/// 1 本のシナリオの結果
#[derive(Debug, Clone, Copy)]
struct Finished {
    /// 通ったか
    passed: bool,
    /// 画面のスレッドが止まり始めた回数
    stalls: usize,
    /// 要素のツリーの比べのあらまし（終わりに名前を出すもの）
    tree: TreeNote,
}

/// シナリオを 1 本流し（`--replay` なら 2 本目も）、（出す行、結果）を返す。
/// 一時フォルダは番号 `index` で分けるので、並列に流しても重ならない
fn run_one(name: &str, scene: &Scene, index: usize, shared: &Shared<'_>) -> (String, Finished) {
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
        shared.fonts,
    )
    .map(|ran| (ran.passed, ran.summary));
    // 要素のツリーは 1 本目だけ（記録から作った 2 本目には基準がない）
    let mut tree = None;
    let outcome = outcome.map(|(passed, summary)| {
        let checked = shared.trees.check(name, passed, &out);
        let joined = format!("{summary}; {}", checked.summary());
        let passed = passed && !checked.is_failure();
        tree = Some(checked);
        (passed, joined)
    });
    let outcome = match outcome {
        Ok((true, summary)) if shared.options.replay => {
            let second = shared
                .temp_base
                .join(format!("zz-shot-replay-{}-{index}", std::process::id()));
            let replayed = replay(name, &temp, shared, &second);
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
    let mut line = format!(
        "{} {name}: {summary} ({:.1} s) -> {}",
        if passed { "ok  " } else { "FAIL" },
        started.elapsed().as_secs_f64(),
        out.display()
    );
    if !passed {
        line.push_str(&failed_steps(&out));
    }
    if let Some(TreeCheck::Differs { report, .. }) = &tree {
        for shown in report.lines().take(TREE_DIFF_SHOWN) {
            line.push_str("\n      ");
            line.push_str(shown);
        }
    }
    let finished = Finished {
        passed,
        stalls: stalls_in(&out),
        tree: tree.as_ref().map_or(TreeNote::Nothing, TreeCheck::note),
    };
    (line, finished)
}

/// 出力のフォルダ `out` の `result.txt` の、落ちた手順の行（頭の [`FAILED_STEPS_SHOWN`] 行。1 行ずつ字下げした改行の
/// あとに置く）。並びの確かめ・実行するたびに変わる値の監視・ログの確かめのどれで落ちたかを、端末で読めるようにする
fn failed_steps(out: &Path) -> String {
    let result = fs::read_to_string(out.join("result.txt")).unwrap_or_default();
    let mut shown = String::new();
    for line in result
        .lines()
        .filter(|line| line.starts_with("FAIL "))
        .take(FAILED_STEPS_SHOWN)
    {
        let _ = write!(shown, "\n      {line}");
    }
    shown
}

/// 要素のツリーの基準（シナリオのフォルダの `trees/`。どの OS も同じ基準と比べる）と、macOS の違い（`trees/mac/`）の扱い
struct Trees {
    /// 基準のフォルダ
    dir: PathBuf,
    /// macOS の違いのフォルダ
    mac_dir: PathBuf,
    /// 実行している OS（基準のないシナリオを落とすか）
    os: Os,
    /// 比べ方
    mode: TreeMode,
}

/// 要素のツリーの比べ方
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TreeMode {
    /// 基準と比べる
    Compare,
    /// 比べずに、通ったシナリオの今のツリーを書く（`--accept`）。Linux（devShell のフォントのときだけ）では基準として
    /// 書き、新しい基準に合わなくなった macOS の違いの行を消す。macOS では、基準の構造との違いを macOS の違いとして書く
    Accept,
}

/// 1 本のシナリオの要素のツリーの結果
#[derive(Debug, PartialEq, Eq)]
enum TreeCheck {
    /// 基準と同じ（場所と大きさも比べた）
    Same,
    /// 構造は基準と同じ（Linux で基準とフォントが違うか、macOS なので、場所と大きさは比べなかった。macOS では、
    /// 基準の構造に macOS の違いを当てて比べた）。`stale` は、当てられなかった macOS の違いの行の数（[`TREE_DIFF`]
    /// に書いた）
    SameStructure {
        /// 当てられなかった macOS の違いの行の数
        stale: usize,
    },
    /// 基準と違う（違う行。[`TREE_DIFF`] にも書いた）
    Differs {
        /// 違う行（[`element_tree::Comparison::report`]）
        report: String,
        /// 当てられなかった macOS の違いの行の数
        stale: usize,
    },
    /// シナリオの基準がない（Linux。足したシナリオの基準の作り忘れなので落とす）
    NoBaseline,
    /// シナリオの基準がないので、比べなかった（macOS では基準を作れないので落とさない。Linux でも、基準のフォルダ
    /// そのものがなければ落とさない: `--dir` で実行した書きかけのシナリオ）
    NotCompared,
    /// 今のツリーを基準として書いた（Linux の `--accept`）。`dropped` は、新しい基準に合わなくなって消した macOS の
    /// 違いの行の数
    Accepted {
        /// 消した macOS の違いの行の数
        dropped: usize,
    },
    /// 基準の構造との違いを macOS の違いとして書いた（macOS の `--accept`。違いの行の数。0 ならファイルを置かない）
    Deviated(usize),
    /// シナリオの基準がないので、macOS の違いを書かなかった（macOS の `--accept`。基準は Linux で書く）
    NotDeviated,
    /// シナリオが落ちたので、基準として書かなかった（`--accept`）
    NotAccepted,
    /// 読み書きできなかった（わけ）
    Broken(String),
}

/// 終わりに名前を出すための、要素のツリーの比べのあらまし
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TreeNote {
    /// 出すことはない
    Nothing,
    /// 場所と大きさを比べなかった（基準とフォントが違う）
    PlacesSkipped,
    /// 基準がなく、比べなかった（macOS の `--accept` では、macOS の違いを書かなかった）
    NoBaseline,
    /// 当てられなかった macOS の違いの行がある（行の数）
    StaleDeviations(usize),
    /// Linux の `--accept` が、新しい基準に合わなくなった macOS の違いの行を消した（行の数）
    DroppedDeviations(usize),
}

impl Trees {
    /// シナリオのフォルダ `scenes_dir` の基準を、OS `os` で使う（`accept` なら書く）
    fn new(scenes_dir: &Path, os: Os, accept: bool) -> Self {
        let dir = scenes_dir.join(element_tree::BASELINE_DIR);
        Self {
            mac_dir: dir.join(element_tree::MAC_DIR),
            dir,
            os,
            mode: if accept {
                TreeMode::Accept
            } else {
                TreeMode::Compare
            },
        }
    }

    /// `--accept` を受けられるか。Linux の基準には場所と大きさを書くので、Linux では devShell のフォント（`fonts`）を
    /// 使っているときだけ受ける（手元のフォントの場所と大きさを書かない）。macOS は構造の違いだけを書くので受ける
    fn check_accept(&self, fonts: Fonts<'_>) -> Result<(), String> {
        match (self.mode, self.os, fonts) {
            (TreeMode::Compare, _, _)
            | (TreeMode::Accept, Os::Linux, Fonts::Only(_))
            | (TreeMode::Accept, Os::Mac, _) => Ok(()),
            (TreeMode::Accept, Os::Linux, Fonts::System) => Err(format!(
                "`--accept` writes the places and sizes of the elements, which depend on the fonts, so it \
                 needs the devShell's fonts ({SCENE_FONTS_ENV}): run it through `./x`"
            )),
        }
    }

    /// シナリオ `name` の macOS の違いのファイル
    fn deviations(&self, name: &str) -> PathBuf {
        self.mac_dir
            .join(format!("{name}.{}", element_tree::BASELINE_EXTENSION))
    }

    /// Linux の `--accept`: 出力のフォルダの今のツリー `now_path` を基準として書き、そのシナリオ `name` の macOS の
    /// 違いのうち、新しい基準に合わなくなった行を消す（行が残らなければファイルを消す）
    fn accept_baseline(&self, name: &str, now_path: &Path) -> TreeCheck {
        let baseline_path = self.baseline(name);
        if let Err(error) =
            fs::create_dir_all(&self.dir).and_then(|()| fs::copy(now_path, &baseline_path))
        {
            return TreeCheck::Broken(format!("cannot accept the element tree: {error}"));
        }
        let deviations_path = self.deviations(name);
        let Ok(deviations) = fs::read_to_string(&deviations_path) else {
            return TreeCheck::Accepted { dropped: 0 };
        };
        let dropped = fs::read_to_string(&baseline_path)
            .map_err(|error| format!("{}: {error}", baseline_path.display()))
            .and_then(|baseline| element_tree::drop_stale_deviations(&baseline, &deviations))
            .and_then(|(kept, dropped)| {
                if dropped.is_empty() {
                    return Ok(0);
                }
                match kept {
                    Some(kept) => fs::write(&deviations_path, kept),
                    None => fs::remove_file(&deviations_path),
                }
                .map(|()| dropped.len())
                .map_err(|error| format!("{}: {error}", deviations_path.display()))
            });
        match dropped {
            Ok(dropped) => TreeCheck::Accepted { dropped },
            Err(error) => TreeCheck::Broken(format!("the macOS deviations: {error}")),
        }
    }

    /// macOS の `--accept`: 出力のフォルダの今のツリー `now_path` の構造が、シナリオ `name` の基準の構造と違う所を、
    /// macOS の違いとして書く（違いがなければファイルを消す）。基準は書かない
    fn accept_deviations(&self, name: &str, now_path: &Path) -> TreeCheck {
        let Ok(baseline) = fs::read_to_string(self.baseline(name)) else {
            return TreeCheck::NotDeviated;
        };
        let deviations_path = self.deviations(name);
        let written = fs::read_to_string(now_path)
            .map_err(|error| format!("{}: {error}", now_path.display()))
            .and_then(|now| element_tree::mac_deviations(&baseline, &now))
            .and_then(|(text, count)| {
                match text {
                    Some(text) => fs::create_dir_all(&self.mac_dir)
                        .and_then(|()| fs::write(&deviations_path, text)),
                    None => match fs::remove_file(&deviations_path) {
                        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
                        removed => removed,
                    },
                }
                .map(|()| count)
                .map_err(|error| format!("{}: {error}", deviations_path.display()))
            });
        match written {
            Ok(count) => TreeCheck::Deviated(count),
            Err(error) => TreeCheck::Broken(format!("cannot write the macOS deviations: {error}")),
        }
    }

    /// シナリオ `name` の基準のファイル
    fn baseline(&self, name: &str) -> PathBuf {
        self.dir
            .join(format!("{name}.{}", element_tree::BASELINE_EXTENSION))
    }

    /// シナリオ `name`（通ったかは `passed`）の、出力のフォルダ `out` の要素のツリーを、基準と比べる（`--accept` なら
    /// 基準として書く）
    fn check(&self, name: &str, passed: bool, out: &Path) -> TreeCheck {
        let now_path = out.join(element_tree::FILE);
        let baseline_path = self.baseline(name);
        match (self.mode, self.os) {
            (TreeMode::Accept, _) if !passed => TreeCheck::NotAccepted,
            (TreeMode::Accept, Os::Linux) => self.accept_baseline(name, &now_path),
            (TreeMode::Accept, Os::Mac) => self.accept_deviations(name, &now_path),
            (TreeMode::Compare, _) => {
                let Ok(baseline) = fs::read_to_string(&baseline_path) else {
                    // 基準のフォルダそのものがないのは、`--dir` で書きかけのシナリオを実行したとき
                    return match self.os {
                        Os::Linux if self.dir.is_dir() => TreeCheck::NoBaseline,
                        Os::Linux | Os::Mac => TreeCheck::NotCompared,
                    };
                };
                let now = match fs::read_to_string(&now_path) {
                    Ok(now) => now,
                    Err(error) => {
                        return TreeCheck::Broken(format!("{}: {error}", now_path.display()));
                    }
                };
                let deviations = match self.os {
                    Os::Linux => None,
                    Os::Mac => fs::read_to_string(self.deviations(name)).ok(),
                };
                let side = match self.os {
                    Os::Linux => Side::Linux,
                    Os::Mac => Side::Mac(deviations.as_deref()),
                };
                let compared = match element_tree::compare(&baseline, &now, side) {
                    Ok(compared) => compared,
                    Err(error) => return TreeCheck::Broken(error),
                };
                let report = compared.report();
                if !report.is_empty() {
                    let diff = out.join(TREE_DIFF);
                    if let Err(error) = fs::write(&diff, &report) {
                        return TreeCheck::Broken(format!("{}: {error}", diff.display()));
                    }
                }
                let stale = compared.stale.len();
                match (compared.is_same(), compared.places) {
                    (false, _) => TreeCheck::Differs { report, stale },
                    (true, Places::Compared) => TreeCheck::Same,
                    (true, Places::FontsDiffer { .. } | Places::Mac) => {
                        TreeCheck::SameStructure { stale }
                    }
                }
            }
        }
    }

    /// 終わりに出す行（比べなかったものがあるとき）。`notes` はシナリオの名前と、その要素のツリーのあらまし。
    /// macOS は、どのシナリオも場所と大きさを比べないので、そのことを 1 行で出す
    fn notes(&self, notes: &[(&str, TreeNote)]) -> Vec<String> {
        let named = |wanted: TreeNote| -> Vec<&str> {
            notes
                .iter()
                .filter(|(_, note)| *note == wanted)
                .map(|(name, _)| *name)
                .collect()
        };
        let mut lines = Vec::new();
        let skipped = named(TreeNote::PlacesSkipped);
        match self.os {
            Os::Linux if !skipped.is_empty() => lines.push(format!(
                "element trees: places and sizes not compared in {} scene(s), as the fonts differ from \
                 the baselines' (only the structure; see {TREE_DIFF} in each): {}",
                skipped.len(),
                skipped.join(", ")
            )),
            Os::Linux => {}
            Os::Mac => lines.push(
                "element trees: only the structure is compared on macOS (not the places and sizes)"
                    .to_string(),
            ),
        }
        let missing = named(TreeNote::NoBaseline);
        if !missing.is_empty() {
            lines.push(format!(
                "element trees: no baselines for {} scene(s) in {}; {}: {}",
                missing.len(),
                self.dir.display(),
                match self.mode {
                    TreeMode::Compare => "not compared",
                    TreeMode::Accept => "no macOS deviations written",
                },
                missing.join(", ")
            ));
        }
        let counted = |pick: fn(TreeNote) -> Option<usize>| -> (usize, Vec<&str>) {
            notes
                .iter()
                .filter_map(|(name, note)| pick(*note).map(|count| (*name, count)))
                .fold((0, Vec::new()), |(total, mut names), (name, count)| {
                    names.push(name);
                    (total + count, names)
                })
        };
        let (stale, stale_scenes) = counted(|note| match note {
            TreeNote::StaleDeviations(count) => Some(count),
            _ => None,
        });
        if !stale_scenes.is_empty() {
            lines.push(format!(
                "element trees: {stale} macOS deviation line(s) no longer fit the baselines and are not \
                 applied (see {TREE_DIFF} in each; retake them with `cargo xtask shot --accept <scene>` on \
                 macOS): {}",
                stale_scenes.join(", ")
            ));
        }
        let (dropped, dropping_scenes) = counted(|note| match note {
            TreeNote::DroppedDeviations(count) => Some(count),
            _ => None,
        });
        if !dropping_scenes.is_empty() {
            lines.push(format!(
                "element trees: dropped {dropped} macOS deviation line(s) that no longer fit the new \
                 baselines (check them with `cargo xtask shot` on macOS): {}",
                dropping_scenes.join(", ")
            ));
        }
        lines
    }
}

impl TreeCheck {
    /// シナリオを落とすか
    fn is_failure(&self) -> bool {
        matches!(
            self,
            Self::Differs { .. } | Self::NoBaseline | Self::Broken(_)
        )
    }

    /// 終わりに名前を出すための、あらまし
    fn note(&self) -> TreeNote {
        match self {
            Self::SameStructure { stale } | Self::Differs { stale, .. } if *stale > 0 => {
                TreeNote::StaleDeviations(*stale)
            }
            Self::SameStructure { .. } => TreeNote::PlacesSkipped,
            Self::Accepted { dropped } if *dropped > 0 => TreeNote::DroppedDeviations(*dropped),
            Self::NotCompared | Self::NotDeviated => TreeNote::NoBaseline,
            Self::Same
            | Self::Differs { .. }
            | Self::NoBaseline
            | Self::Accepted { .. }
            | Self::Deviated(_)
            | Self::NotAccepted
            | Self::Broken(_) => TreeNote::Nothing,
        }
    }

    /// 1 行のまとめに足す言葉
    fn summary(&self) -> String {
        match self {
            Self::Same => "the same element tree".to_string(),
            Self::SameStructure { .. } => {
                "the same element structure (places and sizes not compared)".to_string()
            }
            Self::Differs { .. } => format!(
                "the element tree differs from the baseline (see {TREE_DIFF}; to take this one, \
                 run `cargo xtask shot --accept <scene>`)"
            ),
            Self::NoBaseline => {
                "no element-tree baseline (write it with `cargo xtask shot --accept <scene>`)"
                    .to_string()
            }
            Self::NotCompared => "no element-tree baseline; not compared".to_string(),
            Self::Accepted { dropped: 0 } => "element tree accepted as the baseline".to_string(),
            Self::Accepted { dropped } => format!(
                "element tree accepted as the baseline; dropped {dropped} macOS deviation line(s) that \
                 no longer fit it"
            ),
            Self::Deviated(0) => "no macOS deviations from the baseline".to_string(),
            Self::Deviated(count) => {
                format!("{count} macOS deviation line(s) from the baseline written")
            }
            Self::NotDeviated => {
                "no element-tree baseline, so no macOS deviations written (the baselines are written \
                 on Linux)"
                    .to_string()
            }
            Self::NotAccepted => "element tree not accepted (the scene failed)".to_string(),
            Self::Broken(reason) => format!("element tree: {reason}"),
        }
    }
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
    shared: &Shared<'_>,
    second: &Path,
) -> Result<(bool, String), String> {
    let scene_file = find_recording(first)?;
    let source = fs::read_to_string(&scene_file)
        .map_err(|error| format!("{}: {error}", scene_file.display()))?;
    let scene =
        zz_scene::scene::parse(&source).map_err(|error| format!("the recorded scene: {error}"))?;
    let out = shared
        .root
        .join("target")
        .join("shots")
        .join(format!("{name}.replay"));
    let Ran {
        passed, summary, ..
    } = run_scene(
        &scene,
        &scene_file,
        None,
        shared.binary,
        &out,
        second,
        shared.fonts,
    )?;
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
    /// 要素のツリーを比べずに、通ったシナリオの今のツリーを基準として書く
    accept: bool,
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
            accept: false,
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
                "--accept" => options.accept = true,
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
    /// zz のプロセスの最大メモリー（KiB。Linux は動いている間に、macOS は終わったあとに [`MAC_TIME`] の報告から
    /// 読む。取れない OS・読めなかったときは `None`）
    pub peak_kib: Option<u64>,
}

/// シナリオの zz が使うフォント
#[derive(Debug, Clone, Copy)]
pub enum Fonts<'a> {
    /// 手元に入っているフォント
    System,
    /// これらのフォルダのフォントだけ（fontconfig の設定を一時フォルダに書いて、`FONTCONFIG_FILE` で渡す）
    Only(&'a [PathBuf]),
}

/// シナリオの zz が使うフォントのフォルダ（Linux で [`SCENE_FONTS_ENV`] があるときだけ）。Linux でないときは、
/// 手元のフォントで描くことと、そのわけを出す
fn scene_fonts() -> Option<Vec<PathBuf>> {
    if OS != Os::Linux {
        return None;
    }
    let dirs = std::env::var_os(SCENE_FONTS_ENV).filter(|dirs| !dirs.is_empty());
    if dirs.is_none() {
        println!(
            "{SCENE_FONTS_ENV} is not set: the scenes use this machine's fonts, so only the structure \
             of the element trees is compared, not the places and sizes (run through the devShell)"
        );
    }
    dirs.map(|dirs| std::env::split_paths(&dirs).collect())
}

/// フォントをフォルダ `dirs` に限る fontconfig の設定（手元の設定は読まない。等幅と UI のフォントを決める）。
/// 読んだフォントの控えは `cache` に置く
fn fontconfig_file(dirs: &[PathBuf], cache: &Path) -> String {
    let escape = |path: &Path| {
        path.display()
            .to_string()
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
    };
    let mut text = String::from(
        "<?xml version=\"1.0\"?>\n<!DOCTYPE fontconfig SYSTEM \"urn:fontconfig:fonts.dtd\">\n<fontconfig>\n",
    );
    for dir in dirs {
        let _ = writeln!(text, "  <dir>{}</dir>", escape(dir));
    }
    let _ = writeln!(text, "  <cachedir>{}</cachedir>", escape(cache));
    for (generic, family) in SCENE_FONT_FAMILIES {
        let _ = writeln!(
            text,
            "  <alias binding=\"same\"><family>{generic}</family><prefer><family>{family}</family></prefer></alias>"
        );
    }
    text.push_str("</fontconfig>\n");
    text
}

/// 1 場面を流す。`generated` があれば、`gen/` で始まる `source` はそのフォルダから探す（作った入力の置き場）
pub fn run_scene(
    scene: &Scene,
    scene_file: &Path,
    generated: Option<&Path>,
    binary: &Path,
    out: &Path,
    temp: &Path,
    fonts: Fonts<'_>,
) -> Result<Ran, String> {
    remove_dir(out)?;
    fs::create_dir_all(out).map_err(|error| format!("{}: {error}", out.display()))?;
    let scene_dir = scene_file.parent().unwrap_or_else(|| Path::new("."));
    let work = prepare(scene, scene_dir, generated, temp)?;
    let stderr_path = out.join("zz.stderr.txt");
    let stderr = fs::File::create(&stderr_path)
        .map_err(|error| format!("{}: {error}", stderr_path.display()))?;
    // macOS には、動いているプロセスの最大メモリーを読む口（Linux の `/proc/<pid>/status`）がないので、
    // `/usr/bin/time -l` で包んで、終わったときにカーネルが数えた最大値を書かせる
    let time_report = (OS == Os::Mac).then(|| out.join(TIME_REPORT));
    let mut command = match &time_report {
        Some(report) => {
            let mut command = Command::new(MAC_TIME);
            command.args(["-l", "-o"]).arg(report).arg(binary);
            command
        }
        None => Command::new(binary),
    };
    for name in CLEARED_ENV {
        command.env_remove(name);
    }
    if let Fonts::Only(dir) = fonts {
        let config = temp.join("fonts.conf");
        fs::write(
            &config,
            fontconfig_file(dir, &temp.join(".cache/fontconfig")),
        )
        .map_err(|error| format!("{}: {error}", config.display()))?;
        command.env("FONTCONFIG_FILE", &config);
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
    let (status, polled_kib) =
        waited.map_err(|error| format!("{error} (see {})", out.display()))?;
    let peak_kib = polled_kib.or_else(|| max_rss_kib(&fs::read_to_string(time_report?).ok()?));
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

/// 子が終わるのを待つ。上限を過ぎたら、子の子から止める。見直すたびに子の最大メモリーを読み、最後に読めた値も返す
/// （Linux だけ。山の値なので、最後に読めた値が最大。終わる直前の見直しの間 1 つぶんは取りこぼしうる）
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
            // macOS の子は zz を包んだ `/usr/bin/time` で、time だけを止めると、zz は親を失って動き続ける
            kill_children(child.id());
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!("zz did not finish in {} s", limit.as_secs()));
        }
        sleep(POLL);
    }
}

/// プロセス `parent` の子を止める（`pgrep -P` で探して `kill -KILL`）。探せなければ何もしない
fn kill_children(parent: u32) {
    let Ok(found) = Command::new("pgrep")
        .args(["-P", &parent.to_string()])
        .stderr(Stdio::null())
        .output()
    else {
        return;
    };
    for pid in String::from_utf8_lossy(&found.stdout).split_whitespace() {
        let _ = Command::new("kill")
            .args(["-KILL", pid])
            .stderr(Stdio::null())
            .status();
    }
}

/// `/usr/bin/time -l`（macOS）が書いた rusage から、最大の常駐メモリー（`maximum resident set size`。バイト）を
/// KiB で読む
fn max_rss_kib(report: &str) -> Option<u64> {
    let bytes: u64 = report
        .lines()
        .find_map(|line| line.trim().strip_suffix("maximum resident set size"))?
        .trim()
        .parse()
        .ok()?;
    Some(bytes / 1024)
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
/// `scene_dir` から、バイト列をそのまま写す（`generated` があれば、`gen/` で始まるものはそこから）。`fifo` の
/// ファイルは、`mkfifo` で名前付きパイプにする。作業フォルダを返す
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
            FileContent::Fifo => {
                make_fifo(&path)?;
                continue;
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

/// `path` に名前付きパイプを作る（`mkfifo`。macOS にも Linux にもある）
fn make_fifo(path: &Path) -> Result<(), String> {
    let status = Command::new("mkfifo")
        .arg(path)
        .status()
        .map_err(|error| format!("mkfifo {}: {error}", path.display()))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("mkfifo {}: {status}", path.display()))
    }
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

    /// 要素のツリーは、どの OS も同じ基準と比べる。違えば違う行を書いて落とす。基準がなければ Linux では落とし、
    /// macOS では比べずに名前を出す。フォントが違えば構造だけを比べる。`--accept` なら、通ったシナリオだけ基準に書く
    #[test]
    fn element_trees_are_compared_with_the_baseline() {
        let base = std::env::temp_dir().join(format!("zz-xtask-trees-{}", std::process::id()));
        remove_dir(&base).unwrap();
        let (scenes, out) = (base.join("scenes"), base.join("out"));
        fs::create_dir_all(&scenes).unwrap();
        fs::create_dir_all(&out).unwrap();
        let tree = |fonts: &str, lines: &str| format!("fonts: {fonts}\n== 01-a 100x50\n{lines}");
        fs::write(out.join(element_tree::FILE), tree("A", "a @0,0 1x1\n")).unwrap();
        // 書くのは通ったシナリオだけ
        let accepting = Trees::new(&scenes, Os::Linux, true);
        assert_eq!(accepting.check("s", false, &out), TreeCheck::NotAccepted);
        assert!(!accepting.baseline("s").exists());
        assert_eq!(
            accepting.check("s", true, &out),
            TreeCheck::Accepted { dropped: 0 }
        );
        assert!(scenes.join("trees").join("s.tree").exists());
        let trees = Trees::new(&scenes, Os::Linux, false);
        assert_eq!(trees.check("s", true, &out), TreeCheck::Same);
        // 基準がなければ、Linux では落とし、macOS では落とさずに名前を出す。基準のフォルダそのものがなければ
        // （`--dir` の書きかけのシナリオ）、Linux でも落とさない
        let drafts = Trees::new(&base.join("drafts"), Os::Linux, false);
        assert_eq!(drafts.check("s", true, &out), TreeCheck::NotCompared);
        assert_eq!(trees.check("t", true, &out), TreeCheck::NoBaseline);
        assert!(trees.check("t", true, &out).is_failure());
        let mac = Trees::new(&scenes, Os::Mac, false);
        let not_compared = mac.check("t", true, &out);
        assert_eq!(not_compared, TreeCheck::NotCompared);
        assert!(!not_compared.is_failure());
        assert_eq!(
            trees.notes(&[("s", TreeNote::Nothing)]),
            Vec::<String>::new()
        );
        let notes = mac.notes(&[("t", not_compared.note())]);
        assert!(notes[0].contains("only the structure"), "{notes:?}");
        assert!(
            notes[1].contains("no baselines for 1 scene(s)"),
            "{notes:?}"
        );
        // 要素が 1 つ消えたら落ちる
        fs::write(out.join(element_tree::FILE), tree("A", "")).unwrap();
        let differs = trees.check("s", true, &out);
        assert!(differs.is_failure());
        let diff = fs::read_to_string(out.join(TREE_DIFF)).unwrap();
        assert!(diff.contains("- a @0,0 1x1"), "{diff}");
        // 1 px 動いたら、場所と大きさの違いとして落ちる
        fs::write(out.join(element_tree::FILE), tree("A", "a @0,1 1x1\n")).unwrap();
        assert!(trees.check("s", true, &out).is_failure());
        let diff = fs::read_to_string(out.join(TREE_DIFF)).unwrap();
        assert!(diff.contains("~ a @0,0 1x1 -> @0,1 1x1"), "{diff}");
        // フォントが違えば、動いても構造が同じなら落とさない（構造が違えば落とす）
        fs::write(out.join(element_tree::FILE), tree("B", "a @5,5 2x2\n")).unwrap();
        let other = trees.check("s", true, &out);
        assert_eq!(other, TreeCheck::SameStructure { stale: 0 });
        assert!(!other.is_failure());
        assert!(
            trees.notes(&[("s", other.note())])[0].contains("not compared in 1 scene(s)"),
            "{:?}",
            trees.notes(&[("s", other.note())])
        );
        fs::write(out.join(element_tree::FILE), tree("B", "")).unwrap();
        assert!(trees.check("s", true, &out).is_failure());
        let diff = fs::read_to_string(out.join(TREE_DIFF)).unwrap();
        assert!(diff.contains("\n- a\n"), "{diff}");
        remove_dir(&base).unwrap();
    }

    /// macOS の `--accept` は、基準の構造との違いを `trees/mac/` に書き（違いがなければ消し）、macOS の比べはそれを
    /// 当てる。Linux の `--accept` は、新しい基準に合わなくなった macOS の違いの行を消す
    #[test]
    fn macos_deviations_are_written_on_macos_and_trimmed_on_linux() {
        let base = std::env::temp_dir().join(format!("zz-xtask-mac-{}", std::process::id()));
        remove_dir(&base).unwrap();
        let (scenes, out) = (base.join("scenes"), base.join("out"));
        fs::create_dir_all(scenes.join("trees")).unwrap();
        fs::create_dir_all(&out).unwrap();
        let tree = |fonts: &str, lines: &str| format!("fonts: {fonts}\n== 01-a 100x50\n{lines}");
        let write_now = |text: String| fs::write(out.join(element_tree::FILE), text).unwrap();
        let linux_tree = tree("A", "menu @0,0 9x9 role=Button\na @0,9 1x1\n");
        fs::write(scenes.join("trees").join("s.tree"), &linux_tree).unwrap();
        let mac_accept = Trees::new(&scenes, Os::Mac, true);
        let mac = Trees::new(&scenes, Os::Mac, false);
        let deviations = mac.deviations("s");
        // macOS にメニューのボタンがなく、ほかの要素がある
        write_now(tree("M", "a @0,0 1x1\nb @0,2 1x1\n"));
        assert_eq!(
            mac.check("s", true, &out),
            TreeCheck::Differs {
                report: fs::read_to_string(out.join(TREE_DIFF)).unwrap(),
                stale: 0
            }
        );
        assert_eq!(mac_accept.check("s", false, &out), TreeCheck::NotAccepted);
        assert!(!deviations.exists());
        assert_eq!(mac_accept.check("s", true, &out), TreeCheck::Deviated(2));
        assert_eq!(
            fs::read_to_string(&deviations).unwrap(),
            "== 01-a\n- menu role=Button\n+ b\n"
        );
        assert_eq!(
            mac.check("s", true, &out),
            TreeCheck::SameStructure { stale: 0 }
        );
        // 基準のないシナリオは、macOS の違いを書かずに名前を出す
        let not_deviated = mac_accept.check("t", true, &out);
        assert_eq!(not_deviated, TreeCheck::NotDeviated);
        assert!(!not_deviated.is_failure());
        assert!(
            mac_accept.notes(&[("t", not_deviated.note())])[1]
                .contains("no macOS deviations written"),
            "{:?}",
            mac_accept.notes(&[("t", not_deviated.note())])
        );
        // Linux で基準を取り直して `+ b` が基準に入れば、Linux の `--accept` がその行を消す
        write_now(tree(
            "A",
            "menu @0,0 9x9 role=Button\na @0,9 1x1\nb @0,2 1x1\n",
        ));
        let linux_accept = Trees::new(&scenes, Os::Linux, true);
        let accepted = linux_accept.check("s", true, &out);
        assert_eq!(accepted, TreeCheck::Accepted { dropped: 1 });
        assert!(
            linux_accept.notes(&[("s", accepted.note())])[0]
                .contains("dropped 1 macOS deviation line(s)"),
            "{:?}",
            linux_accept.notes(&[("s", accepted.note())])
        );
        assert_eq!(
            fs::read_to_string(&deviations).unwrap(),
            "== 01-a\n- menu role=Button\n"
        );
        // 合わなくなった行が macOS の違いに残っていれば、当てずに数を出し、合否は当てた行だけで決める
        fs::write(&deviations, "== 01-a\n- menu role=Button\n+ b\n").unwrap();
        write_now(tree("M", "a @0,0 1x1\nb @0,2 1x1\n"));
        let stale = mac.check("s", true, &out);
        assert_eq!(stale, TreeCheck::SameStructure { stale: 1 });
        assert!(
            fs::read_to_string(out.join(TREE_DIFF))
                .unwrap()
                .contains("? 01-a + b")
        );
        assert!(
            mac.notes(&[("s", stale.note())])[1]
                .contains("1 macOS deviation line(s) no longer fit"),
            "{:?}",
            mac.notes(&[("s", stale.note())])
        );
        // macOS の違いがなくなれば、macOS の `--accept` がファイルを消す。Linux の `--accept` も、行が残らなければ消す
        write_now(tree(
            "M",
            "menu @0,0 9x9 role=Button\na @0,0 1x1\nb @0,2 1x1\n",
        ));
        assert_eq!(mac_accept.check("s", true, &out), TreeCheck::Deviated(0));
        assert!(!deviations.exists());
        fs::write(&deviations, "== 01-a\n+ b\n").unwrap();
        assert_eq!(
            linux_accept.check("s", true, &out),
            TreeCheck::Accepted { dropped: 1 }
        );
        assert!(!deviations.exists());
        remove_dir(&base).unwrap();
    }

    /// シナリオの `os` にこの OS がないシナリオは、実行せずに、終わりに数と名前を出す
    #[test]
    fn scenes_for_another_os_are_skipped() {
        let scene = |os: &str| zz_scene::scene::parse(&format!("about = \"x\"\n{os}")).unwrap();
        let scenes = vec![
            ("both".to_string(), scene("")),
            ("linux-only".to_string(), scene("os = [\"linux\"]")),
        ];
        let (run, skipped) = for_os(scenes.clone(), Os::Mac);
        let run: Vec<&str> = run.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(
            (run, skipped.clone()),
            (vec!["both"], vec!["linux-only".to_string()])
        );
        assert_eq!(
            skipped_note(&skipped, Os::Mac).as_deref(),
            Some("skipped 1 scene(s) that do not run on mac: linux-only")
        );
        let (run, skipped) = for_os(scenes, Os::Linux);
        assert_eq!(run.len(), 2);
        assert_eq!(skipped_note(&skipped, Os::Linux), None);
    }

    /// 落ちたシナリオの端末の行には、`result.txt` の `FAIL` の行を頭から 5 行まで足す
    #[test]
    fn failed_steps_are_shown_from_the_result() {
        let out = std::env::temp_dir().join(format!("zz-xtask-failed-{}", std::process::id()));
        remove_dir(&out).unwrap();
        fs::create_dir_all(&out).unwrap();
        assert_eq!(failed_steps(&out), "");
        let mut result = "ok    01 keys \"j\"\n".to_string();
        for number in 2..9 {
            let _ = writeln!(result, "FAIL  {number:02} shot \"a\": layout");
        }
        result.push_str("result: FAIL (7 of 8 steps failed)\n");
        fs::write(out.join("result.txt"), result).unwrap();
        let shown = failed_steps(&out);
        assert_eq!(shown.lines().count(), 1 + FAILED_STEPS_SHOWN, "{shown}");
        assert!(shown.starts_with("\n      FAIL  02 shot"), "{shown}");
        assert!(!shown.contains("result:"), "{shown}");
        remove_dir(&out).unwrap();
    }

    /// Linux の `--accept` は、devShell のフォントを使っているときだけ受ける
    #[test]
    fn accepting_needs_the_scene_fonts_on_linux() {
        let scenes = Path::new("/scenes");
        let dirs = [PathBuf::from("/fonts")];
        assert_eq!(
            Trees::new(scenes, Os::Linux, true).check_accept(Fonts::Only(&dirs)),
            Ok(())
        );
        let error = Trees::new(scenes, Os::Linux, true)
            .check_accept(Fonts::System)
            .unwrap_err();
        assert!(error.contains(SCENE_FONTS_ENV), "{error}");
        // macOS は構造の違いだけを書くので、フォントによらず受ける
        assert_eq!(
            Trees::new(scenes, Os::Mac, true).check_accept(Fonts::System),
            Ok(())
        );
        assert_eq!(
            Trees::new(scenes, Os::Linux, false).check_accept(Fonts::System),
            Ok(())
        );
    }

    /// フォントを限る設定は、フォルダと控えの置き場と、等幅・UI のフォントだけを書く（パスの記号は XML の書き方にする）
    #[test]
    fn the_fontconfig_file_lists_only_the_scene_fonts() {
        let dirs = [PathBuf::from("/fonts/a&b"), PathBuf::from("/fonts/c")];
        let text = fontconfig_file(&dirs, Path::new("/tmp/cache"));
        assert!(
            text.contains("<dir>/fonts/a&amp;b</dir>\n  <dir>/fonts/c</dir>"),
            "{text}"
        );
        assert!(text.contains("<cachedir>/tmp/cache</cachedir>"), "{text}");
        assert!(
            text.contains(
                "<family>monospace</family><prefer><family>Noto Sans Mono CJK JP</family>"
            ),
            "{text}"
        );
        assert!(!text.contains("<include"), "{text}");
    }

    #[test]
    fn options() {
        let args = ["--keep", "a.toml", "--replay", "b", "--accept"].map(String::from);
        let options = Options::parse(&args).unwrap();
        assert!(options.keep && options.replay && options.accept);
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

    /// macOS の `/usr/bin/time -l` は、最大の常駐メモリーをバイトで書く
    #[test]
    fn reads_the_peak_memory_that_time_reports() {
        let report = "        0.31 real         0.20 user         0.08 sys\n\
                      \x20          177664000  maximum resident set size\n\
                      \x20                  0  average shared memory size\n\
                      \x20          242642944  peak memory footprint\n";
        assert_eq!(max_rss_kib(report), Some(173_500));
        assert_eq!(
            max_rss_kib("        0.31 real         0.20 user         0.08 sys\n"),
            None
        );
        assert_eq!(max_rss_kib("  many  maximum resident set size\n"), None);
    }

    /// 上限で止めるときは、子の子（macOS では、`/usr/bin/time` が包んだ zz）も残さない
    #[test]
    fn stopping_at_the_limit_leaves_no_grandchild() {
        let alive = |pid: &str| {
            Command::new("ps")
                .args(["-o", "stat=", "-p", pid])
                .output()
                .is_ok_and(|found| {
                    // 止めたあと、親が拾うまでのゾンビ（`Z`）は数えない
                    let stat = String::from_utf8_lossy(&found.stdout);
                    found.status.success() && !stat.trim().starts_with('Z')
                })
        };
        // 最後のコマンドでないので、sh は sleep を exec せず、子として起こす
        let child = Command::new("sh")
            .args(["-c", "sleep 30; true"])
            .spawn()
            .unwrap();
        let parent = child.id().to_string();
        let started = Instant::now();
        let grandchild = loop {
            let found = Command::new("pgrep")
                .args(["-P", &parent])
                .output()
                .unwrap();
            let found = String::from_utf8_lossy(&found.stdout).trim().to_string();
            if !found.is_empty() {
                break found;
            }
            assert!(
                started.elapsed() < Duration::from_secs(5),
                "sleep did not start"
            );
            sleep(POLL);
        };
        assert!(wait_with_limit(child, Duration::from_millis(200)).is_err());
        let stopped = Instant::now();
        while alive(&grandchild) {
            assert!(
                stopped.elapsed() < Duration::from_secs(5),
                "the grandchild {grandchild} is left running"
            );
            sleep(POLL);
        }
    }

    /// `fifo = true` のファイルは、作業フォルダに名前付きパイプとして作る（途中のフォルダも作る）
    #[test]
    fn prepare_makes_fifo_files_named_pipes() {
        use std::os::unix::fs::FileTypeExt as _;
        let base = std::env::temp_dir().join(format!("zz-xtask-fifo-{}", std::process::id()));
        let scene = zz_scene::scene::parse(
            "about = \"x\"\n[[file]]\nname = \"dir/stuck.txt\"\nfifo = true",
        )
        .unwrap();
        let work = prepare(&scene, &base, None, &base.join("home")).unwrap();
        let kind = fs::symlink_metadata(work.join("dir/stuck.txt"))
            .unwrap()
            .file_type();
        assert!(kind.is_fifo());
        remove_dir(&base).unwrap();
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
