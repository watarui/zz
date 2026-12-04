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
use gpui_kit::{AnyElement, Context, IntoElement as _, ParentElement as _, Styled as _, Task, div};
use zz_core::git::{GitInfo, Head};

use super::DocumentView;
use crate::i18n::{t, tf};
use crate::workspace::CompareWithHead;

/// メニューに出すコミットの見出しの長さの上限（文字）
const SUBJECT_MAX: usize = 60;

/// git の情報と、それを読んでいる途中の処理
#[derive(Default)]
pub(super) struct GitStatus {
    /// git で管理されているファイルなら、その情報（ステータスバーに出す）
    info: Option<GitInfo>,
    /// 読んでいる途中（捨てると止まる）
    reading: Option<Task<()>>,
}

impl DocumentView {
    /// git の情報を裏で読み直す。読み終えたら描き直す
    pub(super) fn refresh_git(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.document.path().map(std::path::Path::to_path_buf) else {
            self.git.info = None;
            self.git.reading = None;
            return;
        };
        self.git.reading = Some(cx.spawn(async move |this, cx| {
            let info = crate::git::read(&path).await;
            let _ = this.update(cx, |this, cx| {
                if this.git.info != info {
                    this.git.info = info;
                    cx.notify();
                }
            });
        }));
    }

    pub(super) fn render_git_menu(&self, cx: &Context<Self>) -> Option<AnyElement> {
        if self.is_listing() {
            return None;
        }
        let info = self.git.info.clone()?;
        let theme = cx.theme();
        // 無視されている・追加前のファイルは、管理の外なので薄く出す
        let color = if info.file.in_head() {
            theme.foreground
        } else {
            theme.muted_foreground
        };
        let focus = self.focus.holder.clone();
        let button = Button::new("git")
            .ghost()
            .xsmall()
            .text_color(color)
            .icon(Icon::new(IconName::GitBranch).text_color(color))
            .label(info.head.label().to_string())
            .tooltip(format!("git: {}", t(info.file.label())))
            .dropdown_menu(move |menu: PopupMenu, _, _| {
                // 「HEAD と比べる」は Workspace が受ける。このタブにフォーカスを戻してから送る
                git_menu(menu.action_context(focus.clone()), &info)
            });
        Some(div().flex().items_center().child(button).into_any_element())
    }
}

fn git_menu(menu: PopupMenu, info: &GitInfo) -> PopupMenu {
    let head = match &info.head {
        Head::Branch(name) => tf!("Branch: {}", name),
        Head::Detached(hash) => tf!("Commit: {} (detached)", hash),
    };
    let menu = menu
        .label(tf!(
            "Repository: {}",
            crate::paths::abbreviate_home(&info.root)
        ))
        .label(head)
        .label(tf!("This file: {}", t(info.file.label())));
    let menu = match &info.last_commit {
        Some(commit) => menu
            .separator()
            .label(tf!(
                "Last commit: {} {}",
                commit.hash,
                shorten(&commit.subject)
            ))
            .label(tf!("{} · {}", commit.author, commit.when)),
        None => menu,
    };
    menu.separator().menu_with_disabled(
        t("Compare with HEAD"),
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
