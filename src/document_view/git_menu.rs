//! ステータスバーの git の表示（モードの右。[`crate::git_menu`] をこの画面につなぐ）。
//!
//! 情報は開いたとき・保存したとき・タブやウインドウを選び直したときに読み直す（`git` は裏で動かす）。読み終えたら、
//! 変更箇所の印に渡す。

use gpui_kit::{AnyElement, Context, Window};
use zz_core::app::change_marks::{ChangeMarksEvent, Tracking};

use super::DocumentView;
use crate::git_menu::{GitOwner, GitStatus};

impl GitOwner for DocumentView {
    fn git(&mut self) -> &mut GitStatus {
        &mut self.git
    }

    fn git_read(&mut self, tracking: Tracking, cx: &mut Context<Self>) {
        self.change_marks
            .send(ChangeMarksEvent::GitRead(tracking), &self.document, cx);
    }
}

impl DocumentView {
    /// 開いているファイルの git の情報を読み直す（`git` は [`Host`](crate::host::Host) 越しに動かす）
    pub(super) fn refresh_git(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let reading = self.document.path().map(|path| self.host.git_status(path));
        self.git.refresh(reading, window, cx);
    }

    /// git の表示（差分の一覧では出さない）
    pub(super) fn render_git_menu(&self, cx: &Context<Self>) -> Option<AnyElement> {
        if self.is_diff_listing() {
            return None;
        }
        self.git.render(&self.focus.holder, cx)
    }
}
