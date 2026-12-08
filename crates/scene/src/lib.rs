//! 動作確認の場面（`scenes/<名前>.toml`）を読む。
//!
//! 1 場面 = zz の 1 回の起動。起動の前に作るファイルと設定、起動したあとに順に行う手順を書く。
//! 場面の書き方は [`scene`]、キーの書き方は [`keys`]。
//!
//! 流し方は 2 つある（[`scene::Runner`]）:
//!
//! - ふだんの場面（`scenes/*.toml`）は、zz のプロセスの中でウインドウを出さずに描いて撮る（`cargo xtask shot`。
//!   Linux と macOS）。押す所は部品の名前で指す
//! - OS 越しの場面（`scenes/os/*.toml`。本物のキーボードの道を確かめるものだけ）は、画面のない sway の中で本物の zz に
//!   OS 越しにキーとクリックを送る（`cargo xtask shot-os`。Linux だけ）。押す所は座標で指す

pub mod keys;
pub mod scene;

use std::fs;
use std::path::Path;

pub use scene::{Runner, Scene, Step};

/// OS 越しに流す場面を置く、`scenes/` の下のフォルダの名前
pub const OS_SCENES_DIR: &str = "os";

/// zz のプロセスの中で流すときに、流す場面のファイルのパスを zz に渡す環境変数。
/// これがあると、zz（`scene-player` の feature 付きで作ったもの）はウインドウを出さずに場面を流して終わる
pub const PLAY_SCENE_ENV: &str = "ZZ_PLAY_SCENE";

/// zz のプロセスの中で流すときに、絵と `result.txt` を書くフォルダを渡す環境変数
pub const PLAY_OUT_ENV: &str = "ZZ_PLAY_OUT";

/// `dir` の場面（`*.toml`）を名前の順に読む（`names` が空なら全部。`.toml` を除いた名前で選ぶ）
///
/// # Errors
///
/// フォルダを読めない・`names` にない名前がある・読めない場面があるときは、その説明
pub fn load_dir(dir: &Path, names: &[String]) -> Result<Vec<(String, Scene)>, String> {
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
            load_file(&path).map(|scene| (name, scene))
        })
        .collect()
}

/// 場面のファイルを 1 つ読む
///
/// # Errors
///
/// ファイルを読めない・場面として読めないときは、パスを添えた説明
pub fn load_file(path: &Path) -> Result<Scene, String> {
    let source =
        fs::read_to_string(path).map_err(|error| format!("{}: {error}", path.display()))?;
    scene::parse(&source).map_err(|error| format!("{}: {error}", path.display()))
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

#[cfg(test)]
mod tests {
    use super::*;

    fn scenes_dir() -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scenes")
    }

    /// リポジトリの場面は全部読めて、置いたフォルダの流し方で流せる手順だけでできていること
    /// （書き間違いと置き場所の間違いを CI で見つける）
    #[test]
    fn every_scene_in_the_repository_parses_and_fits_its_runner() {
        let in_app = load_dir(&scenes_dir(), &[]).unwrap();
        let os = load_dir(&scenes_dir().join(OS_SCENES_DIR), &[]).unwrap();
        assert_ne!(in_app.len(), 0);
        assert_ne!(os.len(), 0);
        for (runner, scenes) in [(Runner::InApp, &in_app), (Runner::Os, &os)] {
            for (name, scene) in scenes {
                assert!(!scene.about.is_empty(), "{name}: about is empty");
                for (index, step) in scene.steps.iter().enumerate() {
                    let fits = step.check_runner(runner);
                    assert!(fits.is_ok(), "{name}: step {}: {fits:?}", index + 1);
                }
            }
        }
    }

    #[test]
    fn unknown_scene_names_are_errors() {
        let error = load_dir(&scenes_dir(), &["no-such-scene".to_string()]).unwrap_err();
        assert!(error.contains("no-such-scene"), "{error}");
    }
}
