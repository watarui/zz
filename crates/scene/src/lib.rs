//! 動作確認の場面（`scenes/<名前>.toml`）を読む。
//!
//! 1 場面 = zz の 1 回の起動。起動の前に作るファイルと設定、起動したあとに順に行う手順を書く。
//! 場面の書き方は [`scene`]、キーの書き方は [`keys`]、流したあとのログの確かめは [`log_check`]、
//! 流したときの時間の表は [`perf`]、画面の要素のツリーと基準との比べ方は [`element_tree`]。
//! 場面を TOML に書き出すのは [`mod@write`]、記録した入力を場面の手順に畳むのは [`record`]（入力の記録が使う）。
//!
//! 流すのは `cargo xtask shot`（Linux と macOS）。zz のプロセスの中でウインドウを出さずに描いて撮り、押す所は
//! コンポーネントの名前で指す（zz の `scene_player`）。

#![expect(
    clippy::disallowed_methods,
    reason = "開発のツール（シナリオのファイルを読む）"
)]

pub mod element_tree;
pub mod keys;
pub mod log_check;
pub mod perf;
pub mod record;
pub mod scene;
pub mod write;

use std::fs;
use std::path::Path;

pub use scene::{Scene, Step};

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
    use std::collections::BTreeSet;

    use super::*;

    fn scenes_dir() -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scenes")
    }

    /// リポジトリの場面は全部読めること（書き間違いを CI で見つける。流すのは手元だけ）
    #[test]
    fn every_scene_in_the_repository_parses() {
        let scenes = load_dir(&scenes_dir(), &[]).unwrap();
        assert_ne!(scenes.len(), 0);
        for (name, scene) in &scenes {
            assert!(!scene.about.is_empty(), "{name}: about is empty");
        }
    }

    /// リポジトリのシナリオは、実行する OS（`os`）のどれでも、どの手順 `keys` にもキーがあること（片方の OS の
    /// キーだけを書いたシナリオは、`os` でその OS だけを書く。ほかの OS で「no keys for …」で落ちるのを、その OS で
    /// 実行する前に見つける）
    #[test]
    fn every_scene_has_keys_for_each_os_it_runs_on() {
        for (name, scene) in load_dir(&scenes_dir(), &[]).unwrap() {
            for os in &scene.os {
                for (index, step) in scene.steps.iter().enumerate() {
                    if let Step::Keys { keys, .. } = step {
                        let found = keys.for_os(*os);
                        assert!(
                            found.is_ok(),
                            "{name}: step {}: {} (or run the scene only on the other OS with `os`)",
                            index + 1,
                            found.unwrap_err()
                        );
                    }
                }
            }
        }
    }

    /// 要素のツリーの基準（`scenes/trees/<シナリオ>.tree`）は、どれもリポジトリのシナリオのもので、画像の名前が
    /// そのシナリオの手順 `shot` と同じ並びであること（消したシナリオの基準が残る・名前を変えた画像を、シナリオを
    /// 実行せずに見つける）。基準のフォルダには、基準のファイルと、macOS の違いのフォルダ（`mac/`）のほかは置かない
    #[test]
    fn every_element_tree_baseline_matches_its_scene() {
        let dir = scenes_dir().join(element_tree::BASELINE_DIR);
        let scenes = load_dir(&scenes_dir(), &[]).unwrap();
        for file in fs::read_dir(&dir).unwrap() {
            let path = file.unwrap().path();
            if path.is_dir() {
                assert_eq!(
                    path.file_name().and_then(|name| name.to_str()),
                    Some(element_tree::MAC_DIR),
                    "{}: no other folder in {}",
                    path.display(),
                    dir.display()
                );
                continue;
            }
            assert_eq!(
                path.extension().and_then(|extension| extension.to_str()),
                Some(element_tree::BASELINE_EXTENSION),
                "{}",
                path.display()
            );
            let name = path.file_stem().unwrap().to_str().unwrap();
            let found = scenes.iter().find(|(scene, _)| scene == name);
            assert!(found.is_some(), "{}: no scene {name}", path.display());
            let (_, scene) = found.unwrap();
            let expected: Vec<String> = scene
                .steps
                .iter()
                .enumerate()
                .filter_map(|(index, step)| match step {
                    Step::Shot(shot) => Some(scene::shot_stem(index + 1, shot)),
                    _ => None,
                })
                .collect();
            let text = fs::read_to_string(&path).unwrap();
            let shots = element_tree::shots(&text)
                .map_err(|error| format!("{}: {error}", path.display()))
                .unwrap();
            assert_eq!(shots, expected, "{}", path.display());
        }
    }

    /// macOS の違いのファイル（`scenes/trees/mac/<シナリオ>.tree`）は、どれも基準のあるシナリオのもので、どの行も基準に
    /// 当てられる（画像の名前が基準にある・`-` の行が基準の構造にある・`+` の行が基準の構造にない）
    #[test]
    fn every_macos_deviation_fits_its_baseline() {
        let dir = scenes_dir().join(element_tree::BASELINE_DIR);
        let Ok(files) = fs::read_dir(dir.join(element_tree::MAC_DIR)) else {
            return;
        };
        for file in files {
            let path = file.unwrap().path();
            assert_eq!(
                path.extension().and_then(|extension| extension.to_str()),
                Some(element_tree::BASELINE_EXTENSION),
                "{}",
                path.display()
            );
            let baseline_path = dir.join(path.file_name().unwrap());
            let baseline = fs::read_to_string(&baseline_path)
                .map_err(|error| format!("{}: no baseline ({error})", path.display()))
                .unwrap();
            let deviations = fs::read_to_string(&path).unwrap();
            let stale = element_tree::stale_deviations(&baseline, &deviations)
                .map_err(|error| format!("{}: {error}", path.display()))
                .unwrap();
            assert_eq!(stale, Vec::<String>::new(), "{}", path.display());
        }
    }

    /// Linux だけにある要素の表（`element_tree::LINUX_ONLY_ELEMENTS`）の頭は、どれも要素のツリーの基準の、見えている
    /// 要素に当たる（製品で ID を変えたのに表を直し忘れると、macOS の違いがその要素の行で埋まる。それを macOS で
    /// 実行する前に見つける）
    #[test]
    fn every_linux_only_element_is_in_a_baseline() {
        let dir = scenes_dir().join(element_tree::BASELINE_DIR);
        let mut found = BTreeSet::new();
        for file in fs::read_dir(&dir).unwrap() {
            let path = file.unwrap().path();
            if path.is_dir() {
                continue;
            }
            let text = fs::read_to_string(&path).unwrap();
            found.extend(
                text.lines()
                    .filter_map(element_tree::structure_line)
                    .filter_map(|line| element_tree::linux_only_head(&line)),
            );
        }
        let missing: Vec<&str> = element_tree::LINUX_ONLY_ELEMENTS
            .iter()
            .copied()
            .filter(|head| !found.contains(head))
            .collect();
        assert_eq!(
            missing,
            Vec::<&str>::new(),
            "no visible element in {} (fix the table)",
            dir.display()
        );
    }

    #[test]
    fn unknown_scene_names_are_errors() {
        let error = load_dir(&scenes_dir(), &["no-such-scene".to_string()]).unwrap_err();
        assert!(error.contains("no-such-scene"), "{error}");
    }
}
