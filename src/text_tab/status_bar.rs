//! テキストのタブのステータスバー（文書の画面と同じ並び）。
//!
//! 左: モード表示（押すと Vim を ON / OFF）・git の表示（[`crate::git_menu`]。押すとメニュー）・新しいファイルの
//! 印・読み書きの印・打ちかけのキーとマクロの記録と、打っているコマンドライン（`:` `/` `?`）か最後の知らせ。右: 選択の要約・位置（`行:列`）と、読み取り専用・
//! 折り返しの切り替えと言語・改行コード・文字コードのメニュー（[`crate::status_parts`]。文字コードのメニューで
//! 開き直す項目を選ぶと、文書の画面と同じく [`TextTab::file_op`] に渡す）。
//!
//! 表を出している間は、文書の画面と同じく、表のモード（コマンドラインを打っている間は COMMAND）・表の打ちかけの
//! キー・セルの名前の位置（`B11`）・選んでいるセルの要約を出し、折り返しの切り替えは出さない（`StatusBody::Table`）。
//!
//! 出す中身は Core が決める（位置は [`line_and_column`]、選択の要約は
//! [`zz_core::text::selection_summary::summarize`] と、表は `zz_core::sheet::summary`）。数える手間は行頭からの長さ・
//! 選択の広さに比例するので、テキストの版とカーソル・選択の範囲（表は選んでいるセル）が同じなら数え直さない
//! （[`Counted`]）。

use std::ops::Range;

use gpui_kit::component::{ActiveTheme as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, InteractiveElement as _, IntoElement, ParentElement as _,
    Styled as _, TestSupportExt as _, div, px, rems,
};
use zz_core::app::document::FileWork;
use zz_core::app::selection_summary::Summary;
use zz_core::app::status_notice::Severity;
use zz_core::config::KeyStyle;
use zz_core::layout::status_column::line_and_column;
use zz_core::text::TextSource as _;
use zz_core::vim::ModeKind;

use super::TextTab;
use crate::status_parts::{CountedAt, FileOp, Memo, Reopen, StatusBody};
use crate::table_pane::{SelectedCells, TableOwner as _};

/// ステータスバー全体（場面が `status-bar.<中の名前>` で押す所を探すときの、コンポーネントの名前）
const STATUS_BAR_ID: &str = "status-bar";
/// 選択の要約（位置の左。選んでいる間だけ描く）
pub(super) const SUMMARY_ID: &str = "selection-summary";
/// 位置（`行:列`）
pub(super) const POSITION_ID: &str = "position";
/// 新しいファイル（まだファイルのないタブ）の印
pub(super) const NEW_FILE_ID: &str = "new-file";
/// 裏のスレッドで書いている間の印
pub(super) const FILE_WORK_ID: &str = "file-work";

/// 最後に数えた位置と選択の要約（テキストの版と、カーソル・選択の範囲が同じなら数え直さない）
#[derive(Default)]
pub(super) struct Counted {
    pub(super) position: Memo<CountedAt, (usize, usize)>,
    pub(super) summary: Memo<(u64, Range<usize>), Summary>,
    /// 表で選んでいるセルの要約（選んでいない間は覚えも持たない。表の索引を、表を閉じたあとまで抱えない）
    pub(super) cells: Memo<SelectedCells, Summary>,
}

impl TextTab {
    /// モード表示に出すモード（Vim を使わないときは `None`。表示はキーボードのアイコン）。表を出していれば表の
    /// モード（コマンドラインを打っている間は COMMAND）
    pub(super) fn badge_mode(&self, cx: &App) -> Option<ModeKind> {
        match (self.editor.key_style(), self.table()) {
            (KeyStyle::Plain, _) => None,
            (KeyStyle::Vim, Some(pane)) if self.editor.mode() != ModeKind::CommandLine => {
                Some(pane.read(cx).mode())
            }
            (KeyStyle::Vim, _) => Some(self.editor.mode()),
        }
    }

    /// モード表示の右に出す文字と、その重さ（打ちかけのキー（表を出していれば表の）とマクロの記録のあとに、
    /// コマンドラインか知らせ）
    pub(super) fn status_line(&self, cx: &App) -> (String, Severity) {
        let (pending, recording) = match (self.editor.key_style(), self.table()) {
            (KeyStyle::Vim, Some(pane)) => (
                pane.read(cx).pending_keys(),
                self.editor.vim().recording_macro(),
            ),
            (KeyStyle::Vim, None) => (
                self.editor.vim().pending_keys(),
                self.editor.vim().recording_macro(),
            ),
            (KeyStyle::Plain, _) => (String::new(), None),
        };
        let message = self.message_text();
        let severity = message
            .as_ref()
            .map_or(Severity::Info, |(_, severity)| *severity);
        let text = crate::status_parts::status_text(
            pending,
            recording,
            message.as_ref().map(|(text, _)| text.as_str()),
        );
        (text, severity)
    }

    /// ステータスバーに出す位置（`行:列`。描いているカーソルの所で数える）。表を出していればセルの名前（`B11`）。
    /// 差分の一覧なら、行は一覧の行が指すファイルの行（ファイルの行でなければ何も出さない）
    pub(crate) fn position(&self, cx: &App) -> String {
        if let Some(pane) = self.table() {
            return pane.read(cx).position();
        }
        let text = self.editor.text();
        let at = CountedAt {
            generation: self.editor.buffer().generation(),
            len: text.len(),
            offset: self.editor.shown_cursor(),
            tab_width: self.document.tab_width(&self.config),
        };
        let (line, column) = self
            .status
            .position
            .get(at, |at| line_and_column(text, at.offset, at.tab_width));
        self.shown_line(line)
            .map_or_else(String::new, |line| format!("{line}:{column}"))
    }

    /// ステータスバーに出す選択の要約（選んでいなければ `None`）。Vim の矩形選択の間は出さない（主の選択は矩形の
    /// 1 行分なので、数えると矩形より少ない数になる）。表を出していれば、選んでいるセルのうち絞り込みで隠れていない
    /// 行のものを数える
    pub(super) fn selection_summary(&self, cx: &App) -> Option<String> {
        if let Some(pane) = self.table() {
            let Some(cells) = pane.read(cx).selected_cells() else {
                self.status.cells.forget();
                return None;
            };
            let summary = self.status.cells.get(cells, |cells| {
                let _span = crate::instrument::span("selection.summary");
                Summary::Cells(cells.summarize())
            });
            return summary.message().map(|message| message.to_string());
        }
        if self.badge_mode(cx) == Some(ModeKind::VisualBlock) {
            return None;
        }
        let range = self.editor.selection();
        if range.is_empty() {
            return None;
        }
        let generation = self.editor.buffer().generation();
        let summary = self.status.summary.get((generation, range), |(_, range)| {
            let _span = crate::instrument::span("selection.summary");
            Summary::Text(zz_core::text::selection_summary::summarize(
                self.editor.text(),
                range.clone(),
            ))
        });
        summary.message().map(|message| message.to_string())
    }

    /// ステータスバー（差分を左右に並べるときは、差分のタブがフォーカスのある側のものを描く）
    pub fn render_status_bar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let summary = self.selection_summary(cx).map(|summary| {
            div()
                .id(SUMMARY_ID)
                .min_w_0()
                .truncate()
                .child(summary)
                .test_support()
        });
        let position = div()
            .id(POSITION_ID)
            .child(self.position(cx))
            .test_support();
        let body = if self.shows_table() {
            StatusBody::Table
        } else {
            StatusBody::Text
        };
        // 差分の一覧は保存するファイルではないので、言語・改行コード・文字コードなどのメニューは出さない
        let items = if self.is_diff_listing() {
            Vec::new()
        } else {
            let reopen = Reopen::Offered(|tab: &mut Self, encoding, window, cx| {
                tab.file_op(FileOp::Reopen(encoding), window, cx);
            });
            crate::status_parts::document_items(
                &self.document,
                &self.config,
                body,
                reopen,
                Self::send_document,
                cx,
            )
        };
        let left = self.render_status_left(cx);
        let theme = cx.theme();
        // 右側は、要約の分だけ縮められる。位置とメニューは縮めない
        let right = h_flex()
            .min_w_0()
            .gap(rems(0.5))
            .pr(rems(0.75))
            .items_center()
            .text_color(theme.muted_foreground)
            .children(summary)
            .child(
                h_flex()
                    .flex_none()
                    .gap_2()
                    .items_center()
                    .child(position)
                    .children(items),
            );
        h_flex()
            .id(STATUS_BAR_ID)
            .relative()
            .h(px(28.))
            .flex_none()
            .overflow_hidden()
            .items_stretch()
            .justify_between()
            .gap(rems(1.))
            .text_xs()
            .border_t_1()
            .border_color(theme.border)
            .bg(theme.status_bar)
            .child(left)
            .child(right)
            .test_support()
    }

    /// ステータスバーの左（モード・git・新しいファイル・読み書きの印・打ちかけのキーと知らせ）。知らせは、幅が
    /// 足りなければ折り返さずに切り詰める
    fn render_status_left(&self, cx: &Context<Self>) -> AnyElement {
        let mode_badge = crate::status_parts::mode_badge(self.badge_mode(cx), cx);
        let git = self.render_git_menu(cx);
        let theme = cx.theme();
        // 新しいファイルとして開いたタブは、保存するまで「新しいファイル」と出す
        let new_file = self.document.is_new_file().then(|| {
            div()
                .id(NEW_FILE_ID)
                .flex()
                .items_center()
                .text_color(theme.muted_foreground)
                .child("New File")
                .test_support()
        });
        let file_work = self.document.file_work().map(|work| {
            let label = match work {
                FileWork::Reading => "Loading",
                FileWork::Writing => "Saving",
            };
            div()
                .id(FILE_WORK_ID)
                .flex()
                .items_center()
                .text_color(theme.muted_foreground)
                .child(label)
                .test_support()
        });
        let (text, severity) = self.status_line(cx);
        let color = match severity {
            Severity::Info => theme.foreground,
            Severity::Error => theme.danger,
        };
        h_flex()
            .min_w_0()
            .items_stretch()
            .gap_2()
            .child(mode_badge)
            .children(git)
            .children(new_file)
            .children(file_work)
            .child(
                h_flex()
                    .min_w_0()
                    .text_color(color)
                    .when(!text.is_empty(), |this| {
                        this.child(div().min_w_0().truncate().child(text))
                    }),
            )
            .into_any_element()
    }
}
