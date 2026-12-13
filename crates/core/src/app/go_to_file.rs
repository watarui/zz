//! ファイルの検索（Cmd-P）の候補とプレビュー。
//!
//! 候補は「開いているタブ」「最近使ったファイル」「同じフォルダのファイル」の順に並べ、
//! 同じファイルは最初に出てきたもの（開いているタブが最優先）だけを残す。
//! ディスクを読むのは Shell。ここは読んだ結果から並びと見せ方を決める。

use std::path::{Path, PathBuf};

use super::tabs::TabId;

/// 候補の出どころ（選んだときにすることと、右端の印が変わる）
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    /// 開いているタブ（選ぶとそのタブに移る）
    Tab(TabId),
    /// 最近使ったファイル（選ぶと新しいタブで開く）
    Recent,
    /// 同じフォルダのファイル（選ぶと新しいタブで開く）
    Directory,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    /// 太字で出す名前（ファイル名・保存していないタブの名前）
    pub name: String,
    /// 名前に添えるフォルダ。保存していないタブは `None`
    pub path: Option<PathBuf>,
    pub source: Source,
}

/// 開いているタブ（ID・ファイルのパス・タブの名前）
pub struct OpenTab<'a> {
    pub id: TabId,
    pub path: Option<&'a Path>,
    pub title: &'a str,
}

/// 候補を並べる。`directory` は同じフォルダのファイル（並びは問わない。名前順にする）
#[must_use]
pub fn candidates(
    tabs: &[OpenTab<'_>],
    recent: &[PathBuf],
    directory: &[PathBuf],
) -> Vec<Candidate> {
    let mut out: Vec<Candidate> = tabs
        .iter()
        .map(|tab| Candidate {
            name: tab
                .path
                .and_then(file_name)
                .unwrap_or_else(|| tab.title.to_string()),
            path: tab.path.map(Path::to_path_buf),
            source: Source::Tab(tab.id),
        })
        .collect();
    for path in recent {
        push_new(&mut out, path, Source::Recent);
    }
    add_directory(&mut out, directory);
    out
}

/// 並べた候補の後ろに、同じフォルダのファイル（並びは問わない。名前順にする）を足す（もう候補にあるファイルは
/// 足さない）。フォルダの一覧があとから届いたときに使う。足す前の候補の並びと番号は変わらない
pub fn add_directory(candidates: &mut Vec<Candidate>, directory: &[PathBuf]) {
    let mut sorted: Vec<&PathBuf> = directory.iter().collect();
    sorted.sort_by_key(|path| file_name(path).map(|name| name.to_lowercase()));
    for path in sorted {
        push_new(candidates, path, Source::Directory);
    }
}

/// まだ候補にないファイルなら、後ろに足す
fn push_new(candidates: &mut Vec<Candidate>, path: &Path, source: Source) {
    if candidates
        .iter()
        .any(|known| known.path.as_deref() == Some(path))
    {
        return;
    }
    candidates.push(Candidate {
        name: file_name(path).unwrap_or_else(|| path.display().to_string()),
        path: Some(path.to_path_buf()),
        source,
    });
}

fn file_name(path: &Path) -> Option<String> {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
}

/// プレビューに出す中身
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Preview {
    /// 先頭の行（多すぎる分は捨てる）
    Text(Vec<String>),
    /// 文字ではない（NUL を含む）ので出さない
    Binary,
}

/// プレビューに出す行の数
pub(crate) const PREVIEW_LINES: usize = 200;

/// 読んだ先頭のバイト列からプレビューを作る。UTF-8 として読めない文字は置き換える
#[must_use]
pub fn preview(bytes: &[u8]) -> Preview {
    if bytes.contains(&0) {
        return Preview::Binary;
    }
    let text = String::from_utf8_lossy(bytes);
    Preview::Text(text_lines(&text))
}

/// テキスト（開いているタブの中身など）からプレビューを作る
#[must_use]
pub fn preview_text(text: &str) -> Preview {
    Preview::Text(text_lines(text))
}

fn text_lines(text: &str) -> Vec<String> {
    text.lines()
        .take(PREVIEW_LINES)
        .map(|line| line.trim_end_matches('\r').replace('\t', "    "))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn path(name: &str) -> PathBuf {
        PathBuf::from(name)
    }

    #[test]
    fn orders_tabs_recent_then_siblings_without_duplicates() {
        let a = path("/w/a.txt");
        let tabs = [
            OpenTab {
                id: TabId::new(1),
                path: Some(&a),
                title: "a.txt",
            },
            OpenTab {
                id: TabId::new(2),
                path: None,
                title: "untitled",
            },
        ];
        let recent = [path("/x/r.md"), a.clone()];
        let directory = [path("/w/b.txt"), a.clone(), path("/w/R.md")];
        let got: Vec<_> = candidates(&tabs, &recent, &directory)
            .into_iter()
            .map(|c| (c.name, c.source))
            .collect();
        assert_eq!(
            got,
            [
                ("a.txt".to_string(), Source::Tab(TabId::new(1))),
                ("untitled".to_string(), Source::Tab(TabId::new(2))),
                ("r.md".to_string(), Source::Recent),
                ("b.txt".to_string(), Source::Directory),
                ("R.md".to_string(), Source::Directory),
            ]
        );
    }

    #[test]
    fn binary_is_not_previewed() {
        assert_eq!(preview(b"ab\0c"), Preview::Binary);
        assert_eq!(
            preview(b"a\tb\r\nc"),
            Preview::Text(vec!["a    b".to_string(), "c".to_string()])
        );
    }

    proptest! {
        /// 同じフォルダのファイルをあとから足しても、一度に並べたのと同じ（足す前の候補の番号は変わらない）
        #[test]
        fn adding_the_folder_later_gives_the_same_candidates(
            recent in prop::collection::vec(0u8..10, 0..10),
            directory in prop::collection::vec(0u8..10, 0..10),
        ) {
            let recent: Vec<PathBuf> = recent.iter().map(|n| path(&format!("/d/{n}"))).collect();
            let directory: Vec<PathBuf> = directory.iter().map(|n| path(&format!("/d/{n}"))).collect();
            let mut later = candidates(&[], &recent, &[]);
            add_directory(&mut later, &directory);
            prop_assert_eq!(later, candidates(&[], &recent, &directory));
        }

        /// 候補のパスに重複がなく、プレビューの行は上限まで
        #[test]
        fn no_duplicates_and_preview_lines_capped(names in prop::collection::vec(0u8..10, 0..30), lines in 0usize..400) {
            let paths: Vec<PathBuf> = names.iter().map(|n| path(&format!("/d/{n}"))).collect();
            let found = candidates(&[], &paths, &paths);
            let unique: std::collections::HashSet<_> = found.iter().map(|c| c.path.clone()).collect();
            prop_assert_eq!(unique.len(), found.len());
            let text = "x\n".repeat(lines);
            let Preview::Text(shown) = preview_text(&text) else { unreachable!() };
            prop_assert_eq!(shown.len(), lines.min(PREVIEW_LINES));
        }
    }
}
