//! テキストのタブのステータスバー（文書の画面と同じ並び）。
//!
//! 左: モード表示（押すと Vim を ON / OFF）・新しいファイルの印・読み書きの印・打ちかけのキーとマクロの記録と、
//! 打っているコマンドライン（`:` `/` `?`）か最後の知らせ。右: 選択の要約・位置（`行:列`）と、読み取り専用・
//! 折り返しの切り替えと言語・改行コード・文字コードのメニュー（[`crate::status_parts`]。文字コードを指定して
//! 開き直す項目は、この画面ではまだ並べない）。
//!
//! 出す中身は Core が決める（位置は [`line_and_column`]、選択の要約は
//! [`zz_core::text::selection_summary::summarize`]）。数える手間は行頭からの長さ・選択の広さに比例するので、
//! テキストの版とカーソル・選択の範囲が同じなら数え直さない（[`Counted`]）。キーガイドの案内と git のメニューは、この画面にはまだない。

use std::ops::Range;

use gpui_kit::component::{ActiveTheme as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Styled as _,
    TestSupportExt as _, div, px, rems,
};
use zz_core::app::document::FileWork;
use zz_core::app::selection_summary::Summary;
use zz_core::app::status_notice::Severity;
use zz_core::config::KeyStyle;
use zz_core::layout::status_column::line_and_column;
use zz_core::text::TextSource as _;
use zz_core::vim::ModeKind;

use super::TextTab;
use crate::status_parts::{CountedAt, Memo, Reopen, StatusBody};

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
}

impl TextTab {
    /// モード表示に出すモード（Vim を使わないときは `None`。表示はキーボードのアイコン）
    fn badge_mode(&self) -> Option<ModeKind> {
        match self.editor.key_style() {
            KeyStyle::Vim => Some(self.editor.mode()),
            KeyStyle::Plain => None,
        }
    }

    /// モード表示の右に出す文字と、その重さ（打ちかけのキーとマクロの記録のあとに、コマンドラインか知らせ）
    pub(super) fn status_line(&self) -> (String, Severity) {
        let (pending, recording) = match self.editor.key_style() {
            KeyStyle::Vim => (
                self.editor.vim().pending_keys(),
                self.editor.vim().recording_macro(),
            ),
            KeyStyle::Plain => (String::new(), None),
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

    /// ステータスバーに出す位置（`行:列`。描いているカーソルの所で数える）
    pub(super) fn position(&self) -> String {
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
        format!("{line}:{column}")
    }

    /// ステータスバーに出す選択の要約（選んでいなければ `None`）。Vim の矩形選択の間は出さない（主の選択は矩形の
    /// 1 行分なので、数えると矩形より少ない数になる）
    pub(super) fn selection_summary(&self) -> Option<String> {
        if self.badge_mode() == Some(ModeKind::VisualBlock) {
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

    /// ステータスバー
    pub(super) fn render_status_bar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let summary = self.selection_summary().map(|summary| {
            div()
                .id(SUMMARY_ID)
                .min_w_0()
                .truncate()
                .child(summary)
                .test_support()
        });
        let position = div().id(POSITION_ID).child(self.position()).test_support();
        let items = crate::status_parts::document_items(
            &self.document,
            &self.config,
            StatusBody::Text,
            Reopen::Unavailable,
            Self::send_document,
            cx,
        );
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
    }

    /// ステータスバーの左（モード・新しいファイル・読み書きの印・打ちかけのキーと知らせ）。知らせは、幅が足りな
    /// ければ折り返さずに切り詰める
    fn render_status_left(&self, cx: &Context<Self>) -> AnyElement {
        let mode_badge = crate::status_parts::mode_badge(self.badge_mode(), cx);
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
        let (text, severity) = self.status_line();
        let color = match severity {
            Severity::Info => theme.foreground,
            Severity::Error => theme.danger,
        };
        h_flex()
            .min_w_0()
            .items_stretch()
            .gap_2()
            .child(mode_badge)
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
