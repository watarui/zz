//! git: ステータスバーの git の表示とメニュー（[`crate::git_menu`]。文書の画面と同じ部品）を、テキストのタブに
//! つなぐ。
//!
//! git の情報は、文書の画面と同じ時に読み直す: 開いたとき（`TextTab::new`）・保存したあと（`saving`）・タブに
//! 戻ったとき（[`TextTab::returned`]。タブを選んだ・ウインドウにフォーカスが戻った）。`git` は
//! [`Host`](crate::host::Host) 越しに裏で動かす。

use gpui_kit::{AnyElement, App, Context, Window};
use zz_core::app::change_marks::Tracking;

use super::TextTab;
use crate::git_menu::{GitOwner, GitStatus};

/// テキストのタブの git の状態
#[derive(Default)]
pub(super) struct Git {
    /// ステータスバーに出す git の情報と、それを読んでいる途中の仕事
    status: GitStatus,
}

impl GitOwner for TextTab {
    fn git(&mut self) -> &mut GitStatus {
        &mut self.git.status
    }

    /// 変更箇所の印は、まだ git の情報を使わない（開いた時点・保存した時点の中身と比べる）
    fn git_read(&mut self, _: Tracking, _: &mut Context<Self>) {}
}

impl TextTab {
    /// 開いているファイルの git の情報を読み直す（無題のタブ・差分の一覧はファイルがないので、出さない）
    pub(super) fn refresh_git(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let reading = self.document.path().map(|path| self.host.git_status(path));
        self.git.status.refresh(reading, window, cx);
    }

    /// ステータスバーの git の表示（メニューのアクションは、本文の画面のフォーカスから送る）
    pub(super) fn render_git_menu(&self, cx: &App) -> Option<AnyElement> {
        let focus = self.pane.read(cx).focus_handle()?;
        self.git.status.render(focus, cx)
    }
}
