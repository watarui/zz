//! 同じファイル名のタブの見分け: 名前に添える、違いが分かる最小の親フォルダ。
//!
//! `src/a/mod.rs` と `src/b/mod.rs` を開くと、タブの名前はどちらも `mod.rs` になる。それぞれに、ほかの同じ名前の
//! タブと違いが出るところまでの親フォルダ（`a` と `b`）を添えて見分けられるようにする。
//! 名前が 1 つしかないタブと、ファイルでないタブ（スクラッチパッド・差分）には何も添えない。
//! 状態を持たない純粋関数（total function）。

use std::collections::HashMap;
use std::ffi::OsStr;
use std::path::{Component, Path, PathBuf};

/// タブごとの、名前に添える親フォルダ（`paths` と同じ並び・同じ長さ。添えないタブは `None`）。
///
/// `paths` はタブのファイル（ファイルでないタブは `None`）。同じファイル名のタブが 2 つ以上あるとき、
/// それぞれに、親フォルダを近いほうから「同じ名前のほかのどのタブとも違う」ところまで添える
/// （`x/a/mod.rs`・`y/a/mod.rs`・`z/b/mod.rs` なら `x/a`・`y/a`・`b`）。
/// パスが違うかぎり、同じ名前のタブに添えるものは互いに異なる
#[must_use]
pub fn distinguishing_parents(paths: &[Option<&Path>]) -> Vec<Option<String>> {
    // ファイル名ごとの、その名前のタブの親フォルダ（近いほうから）
    let mut groups: HashMap<&OsStr, Vec<Vec<Component<'_>>>> = HashMap::new();
    for path in paths.iter().flatten() {
        if let Some(name) = path.file_name() {
            groups.entry(name).or_default().push(ancestors(path));
        }
    }
    paths
        .iter()
        .map(|path| {
            let path = (*path)?;
            let others = groups.get(path.file_name()?)?;
            if others.len() < 2 {
                return None;
            }
            let own = ancestors(path);
            // 同じ深さまで取った親フォルダが、自分（と同じパス）のほかにないところまで。
            // 同じパスのタブどうし（見分けようがない）は互いを数えないので、ほかのパスと違いが出る深さで止まる
            // （同じパスのタブしかなければ、いちばん近い親フォルダ 1 つ）。添えるものは互いに同じになる
            let depth = (1..=own.len())
                .find(|&depth| {
                    let same =
                        |other: &&Vec<Component<'_>>| nearest(other, depth) == nearest(&own, depth);
                    others.iter().filter(same).count()
                        == others.iter().filter(|other| **other == own).count()
                })
                .unwrap_or(own.len());
            // 遠いほうから並べ直して、パスの書き方にする
            let shown: PathBuf = nearest(&own, depth).iter().rev().collect();
            let shown = shown.to_string_lossy().into_owned();
            (!shown.is_empty()).then_some(shown)
        })
        .collect()
}

/// 親フォルダの並び（近いほうから。ルートも 1 つに数える）
fn ancestors(path: &Path) -> Vec<Component<'_>> {
    let parent = path.parent().unwrap_or_else(|| Path::new(""));
    parent.components().rev().collect()
}

/// 近いほうから `depth` 個まで（足りなければ全部）
fn nearest<'a, 'p>(ancestors: &'a [Component<'p>], depth: usize) -> &'a [Component<'p>] {
    ancestors.get(..depth).unwrap_or(ancestors)
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    /// 添える親フォルダの並び（添えないタブは `-`）
    fn parents(paths: &[Option<&str>]) -> Vec<String> {
        let paths: Vec<Option<&Path>> = paths.iter().map(|path| path.map(Path::new)).collect();
        let shown = distinguishing_parents(&paths).into_iter();
        shown
            .map(|parent| parent.unwrap_or_else(|| "-".to_string()))
            .collect()
    }

    #[test]
    fn tabs_of_the_same_name_get_their_nearest_differing_folder() {
        assert_eq!(
            parents(&[Some("/w/src/a/mod.rs"), Some("/w/src/b/mod.rs")]),
            ["a", "b"]
        );
    }

    #[test]
    fn a_name_that_appears_once_gets_nothing() {
        assert_eq!(
            parents(&[
                Some("/w/src/a/mod.rs"),
                Some("/w/src/a/lib.rs"),
                Some("/w/src/b/mod.rs")
            ]),
            ["a", "-", "b"]
        );
        assert_eq!(parents(&[Some("/w/a.txt")]), ["-"]);
        assert_eq!(parents(&[]), Vec::<String>::new());
    }

    /// ファイルでないタブ（スクラッチパッド・差分）は対象外
    #[test]
    fn tabs_without_a_file_get_nothing() {
        assert_eq!(
            parents(&[None, Some("/a/x.txt"), None, Some("/b/x.txt")]),
            ["-", "a", "-", "b"]
        );
    }

    /// 近い親フォルダが同じなら、違いが出るところまでさかのぼる。近くで違いが出るタブは短いまま
    #[test]
    fn deeper_folders_are_added_only_where_needed() {
        assert_eq!(
            parents(&[
                Some("/x/a/mod.rs"),
                Some("/y/a/mod.rs"),
                Some("/z/b/mod.rs")
            ]),
            ["x/a", "y/a", "b"]
        );
    }

    /// 片方がもう片方の親フォルダの中にあるとき（深さが違う）も見分ける
    #[test]
    fn paths_of_different_depths_are_told_apart() {
        assert_eq!(
            parents(&[Some("/mod.rs"), Some("/a/mod.rs"), Some("/a/a/mod.rs")]),
            ["/", "/a", "a/a"]
        );
    }

    /// 同じパスのタブどうしは見分けようがないので、同じものを添える（ほかのパスと違いが出る深さまで。
    /// 同じパスしかなければ、いちばん近い親フォルダ）
    #[test]
    fn tabs_of_the_same_path_get_the_same_parent() {
        assert_eq!(
            parents(&[Some("/w/a/mod.rs"), Some("/w/a/mod.rs")]),
            ["a", "a"]
        );
        assert_eq!(
            parents(&[
                Some("/x/a/mod.rs"),
                Some("/x/a/mod.rs"),
                Some("/y/a/mod.rs")
            ]),
            ["x/a", "x/a", "y/a"]
        );
    }

    /// パスの並び: 少ない種類のフォルダとファイルの名前から作る（同じ名前がよく重なるように）
    fn path_list() -> impl Strategy<Value = Vec<Option<String>>> {
        let path = (
            proptest::collection::vec("[abc]/", 0..4),
            "(mod|lib|あ)\\.rs",
        )
            .prop_map(|(folders, name)| format!("/{}{name}", folders.concat()));
        proptest::collection::vec(proptest::option::weighted(0.85, path), 0..10)
    }

    proptest! {
        /// 同じ名前どうしは、パスが違うかぎり添えたものが互いに異なる。名前が 1 つしかないタブと
        /// ファイルでないタブには添えない。添えるものは、そのパスの親フォルダの末尾
        #[test]
        fn parents_tell_tabs_of_the_same_name_apart(list in path_list()) {
            let paths: Vec<Option<&Path>> =
                list.iter().map(|path| path.as_deref().map(Path::new)).collect();
            let shown = distinguishing_parents(&paths);
            prop_assert_eq!(shown.len(), paths.len());
            for (at, path) in paths.iter().enumerate() {
                let Some(path) = path else {
                    prop_assert_eq!(&shown[at], &None);
                    continue;
                };
                let same_name = |other: Option<&Path>| {
                    other.is_some_and(|other| other.file_name() == path.file_name())
                };
                if paths.iter().filter(|other| same_name(**other)).count() < 2 {
                    prop_assert_eq!(&shown[at], &None);
                    continue;
                }
                let own = shown[at].as_deref().expect("a parent is shown");
                prop_assert!(path.parent().is_some_and(|parent| parent.ends_with(own)), "{own:?}");
                for (other_at, other) in paths.iter().enumerate() {
                    if same_name(*other) && *other != Some(*path) {
                        prop_assert_ne!(&shown[at], &shown[other_at], "{:?} {:?}", path, other);
                    }
                }
            }
        }
    }
}
