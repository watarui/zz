//! zz の配布物を作る。場面を流す動作確認（`shot`）も。
//!
//! ```sh
//! cargo xtask dist    # 今の OS 向けの配布物を target/dist/ に作り、できたファイルのパスを出す
//! cargo xtask app     # macOS: target/dist/zz.app だけ作る（手元で試すとき）
//! cargo xtask shot    # scenes/ の場面を zz のプロセスの中で、ウインドウを出さずに流し、絵とログを target/shots/ に出す（shot.rs）
//! cargo xtask perf    # scenes/perf/ の重い操作の場面を流して時間を取り、受け入れた基準と比べる（perf.rs）
//! cargo xtask glossary <用語の表>  # 用語の表とコードを照合する（glossary.rs）
//! ```
//!
//! - macOS（Apple Silicon）: `zz-<版>-aarch64-apple-darwin.dmg`（アドホック署名の `zz.app` 入り）
//! - Linux（NixOS）: flake のパッケージ（`nix build`）。配布物は Nix が作るので、ここでは `nix build` を呼ぶだけ
//!
//! 版は `Cargo.toml` の `version` だけを見る（`Info.plist` も flake もここから取る）。
//! アイコンは `bundle/zz.svg` だけを持ち、macOS の `.icns` はここで作る（絵を二重に持たない）。
//!
//! シェルスクリプトにしない理由: 版の取り出しや失敗の扱いを型で書け、依存は cargo だけで済む。

#![expect(clippy::disallowed_methods, reason = "開発のツール")]

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

mod glossary;
#[cfg(test)]
mod log_text;
mod perf;
mod plist;
mod shot;

/// 配布物を作る途中の失敗（どの手順で何が起きたか）
#[derive(Debug)]
enum Failure {
    /// 使い方の間違い
    Usage(String),
    /// 外部コマンドが動かなかった・失敗した
    Command { program: String, detail: String },
    /// ファイルの読み書き
    Io {
        path: PathBuf,
        error: std::io::Error,
    },
    /// `Cargo.toml` から版を読めない
    Version,
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Usage(message) => write!(f, "{message}"),
            Self::Command { program, detail } => write!(f, "{program}: {detail}"),
            Self::Io { path, error } => write!(f, "{}: {error}", path.display()),
            Self::Version => write!(f, "Cargo.toml has no package version"),
        }
    }
}

type Outcome<T> = Result<T, Failure>;

const USAGE: &str = "usage: cargo xtask <dist|app|shot|perf|glossary>";

/// アイコンの大きさ（iconset の決まり。それぞれ 1 倍と 2 倍を作る）
const ICON_SIZES: [u32; 5] = [16, 32, 128, 256, 512];

fn main() -> ExitCode {
    let task = std::env::args().nth(1);
    if task.as_deref() == Some("shot") {
        return shot();
    }
    if task.as_deref() == Some("perf") {
        return perf();
    }
    if task.as_deref() == Some("glossary") {
        return glossary();
    }
    let result = match task.as_deref() {
        Some("dist") => dist(),
        Some("app") => app().map(|path| vec![path]),
        _ => Err(Failure::Usage(USAGE.to_string())),
    };
    match result {
        Ok(paths) => {
            for path in paths {
                println!("{}", path.display());
            }
            ExitCode::SUCCESS
        }
        Err(failure) => {
            eprintln!("xtask: {failure}");
            ExitCode::FAILURE
        }
    }
}

/// ウインドウを出さずに zz のプロセスの中で場面を流す。場面が全部通れば成功
fn shot() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(2).collect();
    match shot::run(&args) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(error) => {
            eprintln!("xtask: {error}");
            ExitCode::FAILURE
        }
    }
}

/// 重い操作の場面を流して時間を取り、基準と比べる。終了コードは 0 = 戻りなし・1 = 戻りあり・2 = 測れなかった
fn perf() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(2).collect();
    match perf::run(&args) {
        Ok(code) => ExitCode::from(code),
        Err(error) => {
            eprintln!("xtask: {error}");
            ExitCode::from(2)
        }
    }
}

/// 用語の表とコードを照合する。食い違いがなければ成功
fn glossary() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(2).collect();
    match glossary::run(&args) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(error) => {
            eprintln!("xtask: {error}");
            ExitCode::FAILURE
        }
    }
}

/// リポジトリの根（この crate の 1 つ上）
fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .map_or_else(|| PathBuf::from("."), Path::to_path_buf)
}

fn dist_dir() -> PathBuf {
    root().join("target").join("dist")
}

/// 今の OS 向けの配布物
fn dist() -> Outcome<Vec<PathBuf>> {
    if cfg!(target_os = "macos") {
        let app = app()?;
        Ok(vec![dmg(&app)?])
    } else {
        // Linux の配布物は flake のパッケージ（./result）
        run(Command::new("nix")
            .args(["build", "--print-build-logs"])
            .current_dir(root()))?;
        Ok(vec![root().join("result")])
    }
}

/// `target/dist/zz.app` を作る（macOS）
fn app() -> Outcome<PathBuf> {
    if !cfg!(target_os = "macos") {
        return Err(Failure::Usage(
            "app is for macOS; on Linux use `nix build`".to_string(),
        ));
    }
    let root = root();
    let version = version(&root)?;
    run(Command::new(env!("CARGO"))
        .args(["build", "--release", "--package", "zz"])
        .current_dir(&root))?;

    let app = dist_dir().join("zz.app");
    remove_dir(&app)?;
    let contents = app.join("Contents");
    let macos = contents.join("MacOS");
    let resources = contents.join("Resources");
    create_dir(&macos)?;
    create_dir(&resources)?;
    copy(&root.join("target/release/zz"), &macos.join("zz"))?;

    let template = read(&root.join("bundle/Info.plist"))?;
    write(
        &contents.join("Info.plist"),
        &plist::with_version(&template, &version),
    )?;
    icns(&root.join("bundle/zz.svg"), &resources.join("zz.icns"))?;

    // 自分の Mac で動かすためのアドホック署名（公証はしない）
    run(Command::new("codesign")
        .args(["--force", "--sign", "-"])
        .arg(&app))?;
    Ok(app)
}

/// `.app` と Applications へのリンクを入れた dmg を作る
fn dmg(app: &Path) -> Outcome<PathBuf> {
    let version = version(&root())?;
    let staging = dist_dir().join("dmg");
    remove_dir(&staging)?;
    create_dir(&staging)?;
    // 署名やリンクを保ったまま写す
    run(Command::new("cp").arg("-R").arg(app).arg(&staging))?;
    run(Command::new("ln")
        .args(["-s", "/Applications"])
        .arg(staging.join("Applications")))?;

    let dmg = dist_dir().join(format!("zz-{version}-aarch64-apple-darwin.dmg"));
    run(Command::new("hdiutil")
        .args(["create", "-quiet", "-ov", "-fs", "HFS+", "-format", "UDZO"])
        .args(["-volname", &format!("zz {version}")])
        .arg("-srcfolder")
        .arg(&staging)
        .arg(&dmg))?;
    remove_dir(&staging)?;
    Ok(dmg)
}

/// SVG から macOS のアイコン（.icns）を作る。OS に入っている `sips` と `iconutil` を使う
fn icns(svg: &Path, output: &Path) -> Outcome<()> {
    let iconset = dist_dir().join("zz.iconset");
    remove_dir(&iconset)?;
    create_dir(&iconset)?;
    for size in ICON_SIZES {
        for (scale, suffix) in [(1, ""), (2, "@2x")] {
            let pixels = (size * scale).to_string();
            let png = iconset.join(format!("icon_{size}x{size}{suffix}.png"));
            run(Command::new("sips")
                .args(["-s", "format", "png", "-z", &pixels, &pixels])
                .arg(svg)
                .arg("--out")
                .arg(&png))?;
        }
    }
    run(Command::new("iconutil")
        .args(["-c", "icns"])
        .arg(&iconset)
        .arg("-o")
        .arg(output))?;
    remove_dir(&iconset)
}

/// `Cargo.toml` の `[package]` の `version`
fn version(root: &Path) -> Outcome<String> {
    plist::package_version(&read(&root.join("Cargo.toml"))?).ok_or(Failure::Version)
}

/// 外部コマンドを動かす。出力は捨て（標準出力にはできたファイルのパスだけを出すため）、失敗したら標準エラーを返す
fn run(command: &mut Command) -> Outcome<()> {
    let program = command.get_program().to_string_lossy().into_owned();
    let failed = |detail: String| Failure::Command {
        program: program.clone(),
        detail,
    };
    let output = command
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .output()
        .map_err(|error| failed(error.to_string()))?;
    if output.status.success() {
        Ok(())
    } else {
        Err(failed(format!(
            "{}\n{}",
            output.status,
            String::from_utf8_lossy(&output.stderr).trim_end()
        )))
    }
}

fn io_failure(path: &Path) -> impl FnOnce(std::io::Error) -> Failure + '_ {
    move |error| Failure::Io {
        path: path.to_path_buf(),
        error,
    }
}

fn read(path: &Path) -> Outcome<String> {
    std::fs::read_to_string(path).map_err(io_failure(path))
}

fn write(path: &Path, text: &str) -> Outcome<()> {
    std::fs::write(path, text).map_err(io_failure(path))
}

fn copy(from: &Path, to: &Path) -> Outcome<()> {
    std::fs::copy(from, to).map(drop).map_err(io_failure(from))
}

fn create_dir(path: &Path) -> Outcome<()> {
    std::fs::create_dir_all(path).map_err(io_failure(path))
}

/// フォルダを消す（なければ何もしない）
fn remove_dir(path: &Path) -> Outcome<()> {
    match std::fs::remove_dir_all(path) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(io_failure(path)(error)),
        _ => Ok(()),
    }
}
