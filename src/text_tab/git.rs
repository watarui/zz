//! git: ステータスバーの git の表示とメニュー（[`crate::git_menu`]）と、変更箇所の印の比べる
//! 相手（HEAD の中身）を、テキストのタブにつなぐ。
//!
//! git の情報は、次の時に読み直す: 開いたとき（`TextTab::new`）・保存したあと（`saving`）・タブに
//! 戻ったとき（[`TextTab::returned`]。タブを選んだ・ウインドウにフォーカスが戻った）。`git` は
//! [`Host`](crate::host::Host) 越しに裏で動かす。
//!
//! 読んだ git の情報は本文の画面に渡し（[`TextPane::git_read`](crate::text_pane::TextPane::git_read)）、
//! 比べる相手（HEAD か保存済みの中身か）は、本文の画面の状態機械が決める。HEAD と比べるなら、本文の画面が HEAD の
//! 中身を頼むので（`PaneEvent::ReadHead`）、git から読み、タブの今の文字コードとして解いて返す（読めなければ判定し
//! 直す）。読めなかったときは、知らせを出さずに印を出さない。

use gpui_kit::{AnyElement, App, Context, Task, Window};
use zz_core::app::change_marks::Tracking;
use zz_core::text::{RopeText, TextSource as _};

use super::TextTab;
use crate::git_menu::{GitOwner, GitStatus};
use crate::host::LoadError;

/// テキストのタブの git の状態
#[derive(Default)]
pub(super) struct Git {
    /// ステータスバーに出す git の情報と、それを読んでいる途中の仕事
    status: GitStatus,
    /// 変更箇所の印の比べる相手（HEAD の中身）を読んでいる途中の仕事（捨てると止まる。git も止まる）
    head: Option<Task<()>>,
}

/// 変更箇所の印の比べる相手（HEAD の中身・ディスクの保存済みの中身）を読めなかったわけ（ログの `reason=` の値。
/// git の答えの文やパスは書かない）
#[derive(Debug, Clone, Copy)]
pub(super) enum Unreadable {
    Git,
    Encoding,
    Io,
    NoFile,
}

impl Unreadable {
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Git => "git",
            Self::Encoding => "encoding",
            Self::Io => "io",
            Self::NoFile => "no_file",
        }
    }
}

impl From<LoadError> for Unreadable {
    fn from(error: LoadError) -> Self {
        match error {
            LoadError::Io(_) => Self::Io,
            LoadError::UnknownEncoding | LoadError::NotEncoding(_) => Self::Encoding,
        }
    }
}

impl GitOwner for TextTab {
    fn git(&mut self) -> &mut GitStatus {
        &mut self.git.status
    }

    /// 変更箇所の印に渡す（比べる相手が HEAD か保存済みの中身かが決まる）
    fn git_read(&mut self, tracking: Tracking, cx: &mut Context<Self>) {
        self.text_view
            .pane()
            .update(cx, |pane, cx| pane.git_read(tracking, cx));
    }
}

impl TextTab {
    /// 開いているファイルの git の情報を読み直す（無題のタブ・差分の一覧はファイルがないので、出さない）
    pub(super) fn refresh_git(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let reading = self.document.path().map(|path| self.host.git_status(path));
        self.git.status.refresh(reading, window, cx);
    }

    /// ステータスバーの git の表示（メニューのアクションは、本文の画面のフォーカスから送る）
    pub(super) fn render_git_menu(&self, cx: &App) -> Option<AnyElement> {
        let focus = self.text_view.focus_handle(cx)?;
        self.git.status.render(&focus, cx)
    }

    /// 本文の画面が、変更箇所の印の比べる相手（HEAD の中身）を頼んだ（番号 `ticket`）: git から読み、タブの今の
    /// 文字コードとして解いて（読めなければ判定し直す）返す。前に頼まれた読みは捨てる
    pub(super) fn read_head(&mut self, ticket: u64, window: &mut Window, cx: &mut Context<Self>) {
        let encoding = self.document.encoding();
        let head = self
            .document
            .path()
            .map(|path| self.host.git_head_contents(path));
        self.git.head = Some(cx.spawn_in(window, async move |this, cx| {
            let read = match head {
                None => Err(Unreadable::NoFile),
                Some(head) => match head.await {
                    // 文字コードの判定と Rope を作るのは中身の長さに比例するので、画面のスレッドでしない
                    Ok(bytes) => {
                        cx.background_executor()
                            .spawn(async move {
                                zz_core::encoding::decode_like(&bytes, encoding)
                                    .map(|file| RopeText::new(&file.text))
                                    .map_err(|_| Unreadable::Encoding)
                            })
                            .await
                    }
                    Err(_) => Err(Unreadable::Git),
                },
            };
            let _ = this.update(cx, |this, cx| {
                let head = match read {
                    Ok(text) => {
                        log::debug!("change_marks.base_read source=head bytes={}", text.len());
                        Some(text)
                    }
                    Err(reason) => {
                        log::warn!(
                            "change_marks.base_unreadable source=head reason={}",
                            reason.name()
                        );
                        None
                    }
                };
                this.text_view
                    .pane()
                    .update(cx, |pane, cx| pane.base_read(ticket, head, cx));
            });
        }));
    }
}
