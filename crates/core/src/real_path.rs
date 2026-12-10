//! 本当のパス（シンボリックリンクを解いたパス）の組み立て。
//!
//! ファイルシステムに問うのは呼ぶ側（`std::fs::canonicalize`）で、ここは「どこまで問うか」の決め方だけ。
//! `canonicalize` はまだ無いファイルを解けないので、あるところまで祖先をさかのぼって解き、残りの成分を
//! 継ぎ足す。リンクのフォルダの下の、まだ無いファイル（`~/link/new.dat`）も、本当の置き場で言語の定義に
//! 当てるため（機微な定義に当たるファイルの名前を、ログ・セッション・最近使ったファイルに残さない）。

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

/// `path` の本当のパス。`canonicalize` は、あるファイル・フォルダの本当のパスを返す外界の口
/// （`std::fs::canonicalize`。無いファイル・読む許しのないフォルダなら `None`）。
///
/// まるごと解ければそれを返す。解けなければ、解ける祖先を下から順に探して、残りの成分を継ぎ足す
/// （`~/link/new.dat` → `~/secrets/new.dat`）。どの祖先も解けなければ `None` で、呼ぶ側は字面のまま当てる。
///
/// 継ぎ足すのは名前の成分だけで、末尾が `..`（か根）のパスは `None`: 字の上で継ぎ足すと、リンクをまたぐ
/// `..` が違う置き場を指しうるため（途中の `..` は、解ける祖先の側に入れば `canonicalize` が正しく解く）。
/// 相対パスも、`canonicalize` が今のフォルダから解く。
///
/// 問う回数は、まるごと解ければ 1 回。解けなければ成分の数まで増えるので、そのファイルに触る所と、
/// 機微な定義があって字面で当たらないときだけに使う
#[must_use]
pub fn resolved(path: &Path, canonicalize: impl Fn(&Path) -> Option<PathBuf>) -> Option<PathBuf> {
    if let Some(real) = canonicalize(path) {
        return Some(real);
    }
    // 下から順に、解ける祖先を探す（`parent` は必ず短くなるので、根で止まる）
    let mut rest: Vec<&OsStr> = Vec::new();
    let mut current = path;
    while let Some(parent) = current.parent() {
        rest.push(current.file_name()?);
        if let Some(mut real) = canonicalize(parent) {
            real.extend(rest.iter().rev());
            return Some(real);
        }
        current = parent;
    }
    None
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use super::*;

    /// 問われたパスを覚える控え
    type Asked = Rc<RefCell<Vec<String>>>;

    /// `/w/link` が `/w/real` を指し、`/w/real` と `/w` だけがあるファイルシステム
    fn fake() -> (impl Fn(&Path) -> Option<PathBuf>, Asked) {
        let asked: Asked = Rc::new(RefCell::new(Vec::new()));
        let seen = asked.clone();
        let canonicalize = move |path: &Path| {
            seen.borrow_mut().push(path.display().to_string());
            match path.to_str()? {
                "/w/link" => Some(PathBuf::from("/w/real")),
                "/w/real" | "/w" => Some(PathBuf::from(path)),
                _ => None,
            }
        };
        (canonicalize, asked)
    }

    /// あるファイル・フォルダは、1 回問うだけで解ける
    #[test]
    fn an_existing_path_is_resolved_at_once() {
        let (canonicalize, asked) = fake();
        assert_eq!(
            resolved(Path::new("/w/link"), &canonicalize),
            Some(PathBuf::from("/w/real"))
        );
        assert_eq!(*asked.borrow(), ["/w/link"]);
    }

    /// リンクのフォルダの下の、まだ無いファイルは、解ける祖先（リンク）まで解いて残りを継ぎ足す
    #[test]
    fn a_missing_file_under_a_link_takes_the_resolved_ancestor() {
        let (canonicalize, asked) = fake();
        assert_eq!(
            resolved(Path::new("/w/link/new.dat"), &canonicalize),
            Some(PathBuf::from("/w/real/new.dat"))
        );
        assert_eq!(*asked.borrow(), ["/w/link/new.dat", "/w/link"]);
    }

    /// まだ無いフォルダが重なっていても、あるところまでさかのぼる（残りは順を保って継ぎ足す）
    #[test]
    fn missing_folders_are_appended_in_order() {
        let (canonicalize, asked) = fake();
        assert_eq!(
            resolved(Path::new("/w/link/a/b/new.dat"), &canonicalize),
            Some(PathBuf::from("/w/real/a/b/new.dat"))
        );
        assert_eq!(
            *asked.borrow(),
            ["/w/link/a/b/new.dat", "/w/link/a/b", "/w/link/a", "/w/link"]
        );
    }

    /// どの祖先も解けなければ `None`（呼ぶ側は字面のまま当てる）。根まで問うて止まる
    #[test]
    fn nothing_is_resolved_when_no_ancestor_exists() {
        let (canonicalize, asked) = fake();
        assert_eq!(resolved(Path::new("/gone/a.dat"), &canonicalize), None);
        assert_eq!(*asked.borrow(), ["/gone/a.dat", "/gone", "/"]);
        assert_eq!(resolved(Path::new("/"), &canonicalize), None);
    }

    /// 末尾が `..` のパスは継ぎ足さない（字の上で継ぎ足すと、リンクをまたぐ `..` が違う置き場を指しうる）。
    /// 途中の `..` は、解ける祖先の側に入れば `canonicalize` が解く
    #[test]
    fn a_path_ending_in_a_parent_component_is_not_appended() {
        let (canonicalize, _) = fake();
        assert_eq!(resolved(Path::new("/w/link/.."), &canonicalize), None);
        let inside = |path: &Path| match path.to_str()? {
            "/w/link/../real" => Some(PathBuf::from("/w/real")),
            _ => None,
        };
        assert_eq!(
            resolved(Path::new("/w/link/../real/new.dat"), inside),
            Some(PathBuf::from("/w/real/new.dat"))
        );
    }

    /// 相対パスも解ける（`canonicalize` が今のフォルダから解く）。空のパスは `None`
    #[test]
    fn a_relative_path_is_resolved_by_the_given_hook() {
        let canonicalize = |path: &Path| match path.to_str()? {
            "link" => Some(PathBuf::from("/w/real")),
            _ => None,
        };
        assert_eq!(
            resolved(Path::new("link/new.dat"), canonicalize),
            Some(PathBuf::from("/w/real/new.dat"))
        );
        assert_eq!(resolved(Path::new(""), canonicalize), None);
    }
}
