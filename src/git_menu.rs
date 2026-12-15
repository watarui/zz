//! ステータスバーの git の表示（モードの右。文書の画面とテキストのタブが共に使う）。
//!
//! git で管理されているファイルなら、ブランチのアイコンとブランチ名を出す。押すとメニューが開き、
//! リポジトリ・ブランチ・ファイルの状態・最後のコミットを見せ、`HEAD` と比べられる。
//! 情報は、タブの画面が読み直しを頼む（開いたとき・保存したとき・タブやウインドウを選び直したとき。`git` は裏で
//! 動かす）。読み終えたら、変わっていなくても持ち主に渡す（[`GitOwner::git_read`]。変更箇所の印の比べる相手を
//! 決める）。

use std::future::Future;

use gpui_kit::assets::IconName;
use gpui_kit::component::{
    ActiveTheme as _, Icon, Sizable as _,
    button::{Button, ButtonVariants as _},
    menu::{DropdownMenu as _, PopupMenu},
};
use gpui_kit::{
    AnyElement, App, Context, FocusHandle, IntoElement as _, ParentElement as _, Styled as _, Task,
    Window, div,
};
use zz_core::app::change_marks::Tracking;
use zz_core::git::{GitInfo, Head};

use crate::actions::CompareWithHead;

/// メニューに出すコミットの見出しの長さの上限（文字）
const SUBJECT_MAX: usize = 60;

/// git の表示を出すタブの画面
pub trait GitOwner: Sized + 'static {
    /// git の情報と、それを読んでいる途中の仕事
    fn git(&mut self) -> &mut GitStatus;

    /// git の情報を読み終えた（変わっていなくても呼ぶ。リポジトリの外では値が変わらないが、比べる相手はこれで
    /// 決まる）。変更箇所の印に渡す
    fn git_read(&mut self, tracking: Tracking, cx: &mut Context<Self>);
}

/// git の情報と、それを読んでいる途中の処理
#[derive(Default)]
pub struct GitStatus {
    /// git で管理されているファイルなら、その情報（ステータスバーに出す）
    info: Option<GitInfo>,
    /// 読んでいる途中（捨てると止まる）
    reading: Option<Task<()>>,
}

impl GitStatus {
    /// git の情報を裏で読み直す（`reading` がなければ忘れる。ファイルのないタブ）。読み終えて変わっていたら描き
    /// 直し、持ち主に渡す（[`GitOwner::git_read`]）
    pub fn refresh<T: GitOwner>(
        &mut self,
        reading: Option<impl Future<Output = Option<GitInfo>> + 'static>,
        window: &mut Window,
        cx: &mut Context<T>,
    ) {
        let Some(reading) = reading else {
            self.info = None;
            self.reading = None;
            return;
        };
        self.reading = Some(cx.spawn_in(window, async move |this, cx| {
            let info = reading.await;
            let _ = this.update_in(cx, |this, _, cx| {
                let git = this.git();
                if git.info != info {
                    git.info = info;
                    cx.notify();
                }
                // 変わっていなくても渡す（同じ値は変更箇所の印の状態機械が捨てる）
                let tracking = Tracking::of(git.info.as_ref());
                this.git_read(tracking, cx);
            });
        }));
    }

    /// ステータスバーの git の表示。押すとメニューを開く（`focus`: メニューのアクションを送る先）。git で管理されて
    /// いないファイル・ファイルのないタブでは出さない
    pub fn render(&self, focus: &FocusHandle, cx: &App) -> Option<AnyElement> {
        let info = self.info.clone()?;
        let theme = cx.theme();
        // 無視されている・追加前のファイルは、管理の外なので薄く出す
        let color = if info.file.is_tracked() {
            theme.foreground
        } else {
            theme.muted_foreground
        };
        let focus = focus.clone();
        let button = Button::new("git")
            .ghost()
            .xsmall()
            .text_color(color)
            .icon(Icon::new(IconName::GitBranch).text_color(color))
            .label(info.head.label().to_string())
            .tooltip(format!("git: {}", info.file.label()))
            .dropdown_menu(move |menu: PopupMenu, _, _| {
                // 「HEAD と比べる」は Workspace が受ける。このタブにフォーカスを戻してから送る
                git_menu(menu.action_context(focus.clone()), &info)
            });
        Some(div().flex().items_center().child(button).into_any_element())
    }
}

fn git_menu(menu: PopupMenu, info: &GitInfo) -> PopupMenu {
    let head = match &info.head {
        Head::Branch(name) => format!("Branch: {name}"),
        Head::Detached(hash) => format!("Commit: {hash} (detached)"),
    };
    let menu = menu
        .label(format!(
            "Repository: {}",
            crate::paths::abbreviate_home(&info.root)
        ))
        .label(head)
        .label(format!("This file: {}", info.file.label()));
    let menu = match &info.last_commit {
        Some(commit) => menu
            .separator()
            .label(format!(
                "Last commit: {} {}",
                commit.hash,
                shorten(&commit.subject)
            ))
            .label(format!("{} · {}", commit.author, commit.when)),
        None => menu,
    };
    menu.separator().menu_with_disabled(
        "Compare with HEAD",
        Box::new(CompareWithHead),
        !comparable_with_head(info),
    )
}

/// `HEAD` と比べられるか: このファイルを変えたコミットがあるか（なければ `HEAD` にこの名前のファイルはない。
/// 追加しただけのファイルのほか、名前を変えてステージしただけのファイルも）
fn comparable_with_head(info: &GitInfo) -> bool {
    info.last_commit.is_some()
}

fn shorten(text: &str) -> String {
    if text.chars().count() <= SUBJECT_MAX {
        return text.to_string();
    }
    let mut short: String = text.chars().take(SUBJECT_MAX - 1).collect();
    short.push('…');
    short
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use zz_core::git::{Commit, FileStatus};

    fn info(file: FileStatus, last_commit: Option<Commit>) -> GitInfo {
        GitInfo {
            root: PathBuf::from("/w"),
            head: Head::Branch("main".to_string()),
            file,
            last_commit,
        }
    }

    fn commit() -> Commit {
        Commit {
            hash: "abc1234".to_string(),
            author: "Alice".to_string(),
            when: "2 days ago".to_string(),
            subject: "Fix typo".to_string(),
        }
    }

    #[test]
    fn committed_files_can_be_compared_with_head() {
        for file in [
            FileStatus::Unmodified,
            FileStatus::Modified,
            FileStatus::Staged,
            FileStatus::Conflicted,
        ] {
            assert!(
                comparable_with_head(&info(file, Some(commit()))),
                "{file:?}"
            );
        }
    }

    #[test]
    fn files_outside_head_cannot_be_compared_with_head() {
        assert!(!comparable_with_head(&info(FileStatus::Untracked, None)));
        assert!(!comparable_with_head(&info(FileStatus::Ignored, None)));
        assert!(!comparable_with_head(&info(FileStatus::Added, None)));
        // 名前を変えてステージしただけのファイルは、ステージ済みと読めるが、`HEAD` に今の名前のファイルはない
        assert!(!comparable_with_head(&info(FileStatus::Staged, None)));
    }

    #[test]
    fn long_subjects_are_cut_with_ellipsis() {
        assert_eq!(shorten("Fix typo"), "Fix typo");
        let exact = "a".repeat(SUBJECT_MAX);
        assert_eq!(shorten(&exact), exact);
        let long = "あ".repeat(SUBJECT_MAX + 1);
        let short = shorten(&long);
        assert_eq!(short.chars().count(), SUBJECT_MAX);
        assert!(short.ends_with('…'));
    }
}
