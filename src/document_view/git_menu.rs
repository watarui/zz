//! ステータスバーの git の表示（モードの右）。
//!
//! git で管理されているファイルなら、ブランチのアイコンとブランチ名を出す。押すとメニューが開き、
//! リポジトリ・ブランチ・ファイルの状態・最後のコミットを見せ、`HEAD` と比べられる。
//! 情報は開いたとき・保存したとき・タブやウインドウを選び直したときに読み直す（`git` は裏で動かす）。

use gpui_kit::assets::IconName;
use gpui_kit::component::{
    ActiveTheme as _, Icon, Sizable as _,
    button::{Button, ButtonVariants as _},
    menu::{DropdownMenu as _, PopupMenu},
};
use gpui_kit::{AnyElement, Context, IntoElement as _, ParentElement as _, Styled as _, div};
use zz_core::git::{GitInfo, Head};

use super::DocumentView;
use crate::workspace::CompareWithHead;

/// メニューに出すコミットの見出しの長さの上限（文字）
const SUBJECT_MAX: usize = 60;

impl DocumentView {
    /// git の情報を裏で読み直す。読み終えたら描き直す
    pub(super) fn refresh_git(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.document.path().map(std::path::Path::to_path_buf) else {
            self.git = None;
            self.git_reading = None;
            return;
        };
        self.git_reading = Some(cx.spawn(async move |this, cx| {
            let info = crate::git::read(&path).await;
            let _ = this.update(cx, |this, cx| {
                if this.git != info {
                    this.git = info;
                    cx.notify();
                }
            });
        }));
    }

    /// ウインドウに戻ってきた（ほかのところでコミットしたかもしれない）
    pub fn refresh_on_return(&mut self, cx: &mut Context<Self>) {
        self.refresh_git(cx);
    }

    pub(super) fn render_git_menu(&self, cx: &Context<Self>) -> Option<AnyElement> {
        if self.is_listing() {
            return None;
        }
        let info = self.git.clone()?;
        let theme = cx.theme();
        // 無視されている・追加前のファイルは、管理の外なので薄く出す
        let color = if info.file.in_head() {
            theme.foreground
        } else {
            theme.muted_foreground
        };
        let focus = self.focus.clone();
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
        Head::Branch(name) => format!("ブランチ: {name}"),
        Head::Detached(hash) => format!("コミット: {hash}（ブランチにいない）"),
    };
    let menu = menu
        .label(format!(
            "リポジトリ: {}",
            crate::paths::abbreviate_home(&info.root)
        ))
        .label(head)
        .label(format!("このファイル: {}", info.file.label()));
    let menu = match &info.last_commit {
        Some(commit) => menu
            .separator()
            .label(format!(
                "最後のコミット: {} {}",
                commit.hash,
                shorten(&commit.subject)
            ))
            .label(format!("{}・{}", commit.author, commit.when)),
        None => menu,
    };
    menu.separator().menu_with_disabled(
        "HEAD と比べる",
        Box::new(CompareWithHead),
        !info.file.in_head(),
    )
}

fn shorten(text: &str) -> String {
    if text.chars().count() <= SUBJECT_MAX {
        return text.to_string();
    }
    let mut short: String = text.chars().take(SUBJECT_MAX - 1).collect();
    short.push('…');
    short
}
