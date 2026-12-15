//! Markdown のプレビュー（[`crate::preview_pane`]。文書の画面と同じ部品）を、本文の画面の上に重ねて出す。
//!
//! プレビューで見せるかは付帯情報（`Document::previews`。言語が Markdown で、表示の切り替えが ON）が決め、付帯情報に
//! 起きたことのあとで合わせる（[`TextTab::sync_preview`]）。切り替えの入口は、アプリのコマンド（`TogglePreview`。
//! メニュー・パレット・ショートカット・`<Leader>m`）と `:set preview`。Markdown でなければ知らせるだけ。
//!
//! - 本文の画面はプレビューの下に描いたままにし、フォーカスもそこに置く（キーはテキストのタブが横取りして、
//!   プレビューのキーに回す。マウスで文字を選ぶと `TextView` が自分の中にフォーカスを取るが、どちらでも回す）。
//!   Vim のコマンドライン（`:`）を打っている間だけ、キーを Core に渡す
//! - プレビューの間は、Core の付帯情報がテキストを変える操作を止める（読み取り専用のタブと同じ `Editing::Blocked`）
//! - コピーとすべてを選ぶは、プレビューの文字に当てる
//! - 検索バーは、プレビューの間は描いた文字を探す（[`crate::preview_pane::run_find`]）
//! - 見ていた所を保つ: 開くときは、カーソルの行と、本文の画面でその行が見えていた高さを渡す。閉じるときは、
//!   プレビューで見ていた所の行へカーソルを置いて見せる

use std::path::Path;
use std::sync::Arc;

use gpui_kit::{
    AnyElement, AppContext as _, Context, Entity, IntoElement as _, KeystrokeEvent, Window,
};
use zz_core::app::document::{DocumentEvent, Verdict};
use zz_core::app::find::FindEvent;
use zz_core::app::preview::PreviewEffect;
use zz_core::app::status_notice::Severity;
use zz_core::i18n::Message;
use zz_core::layout::scroll::Placement;
use zz_core::text::{Selections, TextSource as _};
use zz_core::vim::{Event, ScreenPosition, Toggle, VimOption};

use super::{TextTab, TextTabEvent};
use crate::actions::TogglePreview;
use crate::highlight::ColumnColors;
use crate::key_route::key_input;
use crate::preview_pane::{self, PreviewClip, PreviewCloser, PreviewFindEffect, PreviewPane};
use crate::table_pane::OpenTable;

/// 本文の場所に出すもの
pub(super) enum Body {
    /// 本文の画面
    Text,
    /// 本文の画面の上に重ねた Markdown のプレビュー
    Preview(Entity<PreviewPane>),
    /// 表（CSV / TSV。本文の画面は描かない。[`super::table`]）
    Table(OpenTable),
}

impl TextTab {
    /// プレビューで見せているか
    pub(crate) fn shows_preview(&self) -> bool {
        matches!(self.body, Body::Preview(_))
    }

    /// 見せているプレビュー
    fn preview(&self) -> Option<&Entity<PreviewPane>> {
        match &self.body {
            Body::Preview(pane) => Some(pane),
            Body::Text | Body::Table(_) => None,
        }
    }

    /// キーを受ける所にフォーカスがあるか（本文の画面か、マウスで文字を選んだプレビューの中か、表の中）
    pub(super) fn on_body(&self, window: &Window, cx: &gpui_kit::App) -> bool {
        self.has_focus(window, cx)
            || self
                .preview()
                .is_some_and(|pane| pane.read(cx).focused(window, cx))
            || self.table_has_focus(window, cx)
    }

    /// プレビューで見せるかどうかを、付帯情報（言語と表示の切り替え）に合わせる
    pub(super) fn sync_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match (&self.body, self.document.previews()) {
            (Body::Text, true) => self.open_preview(window, cx),
            (Body::Preview(_), false) => {
                self.close_preview(window, cx);
                // 切り替えで閉じたときは、切り替えた側（`set_preview`）が書く
                if !self.document.language().is_markdown() {
                    log::debug!("preview.closed by=language");
                }
            }
            // 名前を付けて保存したら、相対パスの画像を探すフォルダが変わる。配色が変わったら、列の色も変わる
            (Body::Preview(pane), true) => {
                let folder = self.preview_folder();
                let columns = ColumnColors::current(cx);
                pane.update(cx, |pane, cx| pane.sync(folder, columns, cx));
                return;
            }
            // 表はプレビューにしない（言語が Markdown に変わったら、表をしまってから合わせ直す）
            (Body::Text, false) | (Body::Table(_), _) => return,
        }
        cx.notify();
    }

    /// 相対パスの画像を探すフォルダ（ファイルのあるフォルダ。無題のタブなら `None`）
    fn preview_folder(&self) -> Option<Arc<Path>> {
        self.document.path().and_then(Path::parent).map(Arc::from)
    }

    fn open_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let _span = crate::instrument::span("preview.open");
        // 検索バーで Vim の `/` `?` を打っている途中なら、ほかの入口でバーを開いたときと同じく、Vim の検索を取り消して
        // （Vim は打つ前の所へ戻る）、ふつうの検索バーにする。プレビューの検索は Vim に渡さないので、残すと Enter が
        // 一致を選ばずに閉じる
        if self.find.types_vim_search() {
            self.send_find(FindEvent::Show, window, cx);
        }
        // テキストの側は Normal モードにしておく（戻ったときに、書きかけの状態が残らないように）
        self.reset_vim_to_normal(window, cx);
        let text = self.whole_text();
        log::debug!("preview.opened bytes={}", text.len());
        let folder = self.preview_folder();
        let columns = ColumnColors::current(cx);
        // カーソルの行を、本文の画面で見えていた高さに見せる（まだ描いていなければ一番上に）
        let line = self.editor.text().line_of(self.editor.shown_cursor());
        let height = self.pane.read(cx).cursor_top().unwrap_or_default();
        let pane = cx.new(|cx| PreviewPane::new(text, folder, columns, (line, height), cx));
        self.body = Body::Preview(pane.clone());
        // 開いている検索バーは閉じず、描いた文字で探し直す
        preview_pane::watch_rendered(&pane, window, cx, Self::preview_rendered_changed);
        if self.find.is_open() {
            self.run_find_in_preview(FindEvent::TextChanged, window, cx);
        }
    }

    fn close_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let focused = self.on_body(window, cx);
        let seen = self.preview().and_then(|pane| pane.read(cx).seen_line(cx));
        self.body = Body::Text;
        self.reset_vim_to_normal(window, cx);
        // 開いている検索バーは、テキストで探し直す。閉じていれば、プレビューの間に消さなかったルーラーの一致を消す
        if self.find.is_open() {
            self.send_find(FindEvent::TextChanged, window, cx);
        } else {
            self.show_selections(cx);
            self.sync_find_ruler(cx);
        }
        // プレビューで見ていた所の行へカーソルを置いて見せる
        if let Some((line, position)) = seen {
            self.place_cursor_at_line(line, position, window, cx);
        }
        // プレビューの中にフォーカスがあったら（マウスで選んでいた）、本文の画面に戻す
        if focused && let Some(focus) = self.pane.read(cx).focus_handle().cloned() {
            window.focus(&focus, cx);
        }
    }

    /// Vim を使うときは、Normal モードに戻す（Insert モードや Visual モードの途中を残さない）
    pub(super) fn reset_vim_to_normal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.editor.key_style() != zz_core::config::KeyStyle::Vim {
            return;
        }
        self.prepare(cx);
        let handled = self.editor.handle(Event::Activated);
        self.after_press(handled.requests, window, cx);
    }

    /// 行 `line`（範囲の外は最後の行）の頭にカーソルを置き（Vim にも知らせる）、本文の画面の `position` に見せる
    fn place_cursor_at_line(
        &mut self,
        line: usize,
        position: ScreenPosition,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let text = self.editor.text();
        let offset = text.line_start(line.min(text.line_of(text.len())));
        self.prepare(cx);
        let requests = self.editor.select(&Selections::cursor(offset));
        self.show_changes(cx);
        self.run_requests(requests, window, cx);
        let placement = match position {
            ScreenPosition::Top => Placement::Top,
            ScreenPosition::Center => Placement::Center,
            ScreenPosition::Bottom => Placement::Bottom,
        };
        self.pane
            .update(cx, |pane, cx| pane.place_cursor_line(placement, cx));
    }

    /// テキストが変わったら（読み直したときなど）、プレビューも描き直す
    pub(super) fn preview_text_changed(&self, cx: &mut Context<Self>) {
        if let Some(pane) = self.preview() {
            let text = self.whole_text();
            pane.update(cx, |pane, cx| pane.set_text(text, cx));
        }
    }

    /// プレビューの切り替え（メニュー・パレット・ショートカット・`<Leader>m`）
    pub(super) fn toggle_preview(
        &mut self,
        _: &TogglePreview,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_preview(Toggle::Flip, PreviewCloser::Toggle, window, cx);
    }

    /// プレビューで見せるかを変える（`:set preview` も）。Markdown でなければ知らせるだけ。閉じたら、閉じた操作
    /// （`by`）をログに書く
    pub(super) fn set_preview(
        &mut self,
        toggle: Toggle,
        by: PreviewCloser,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.document.language().is_markdown() {
            let message = Message::new("Only Markdown files can be previewed");
            self.set_notice(message.to_string(), Severity::Error);
            cx.notify();
            return;
        }
        let shown = self.shows_preview();
        self.send_document(
            DocumentEvent::SetOption(VimOption::Preview, toggle),
            window,
            cx,
        );
        if shown && !self.shows_preview() {
            log::debug!("preview.closed by={}", by.name());
        }
    }

    /// プレビューのときのキー（Vim のコマンドラインを打っている間を除く）。処理した（ほかに渡さない）なら true
    pub(super) fn preview_key(
        &mut self,
        event: &KeystrokeEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(pane) = self.preview().cloned() else {
            return false;
        };
        let Some(input) = key_input(&event.keystroke, self.clock.now()) else {
            return false;
        };
        let leader = crate::registry::leader(&self.config);
        let Some(effects) = preview_pane::press_key(&pane, input, &leader, cx) else {
            return false;
        };
        self.notices.clear();
        for effect in effects {
            match effect {
                PreviewEffect::Scroll(scroll) => {
                    pane.read(cx).scroll(scroll, window, cx);
                    pane.update(cx, |_, cx| cx.notify());
                }
                PreviewEffect::Find => self.send_find(FindEvent::ShowAsVimSearch, window, cx),
                PreviewEffect::FindNext(direction) => {
                    self.send_find(FindEvent::Next(direction), window, cx);
                }
                PreviewEffect::Leave if self.document.is_disposable() => {
                    cx.emit(TextTabEvent::CloseRequested);
                }
                PreviewEffect::Leave => {
                    self.set_preview(Toggle::Off, PreviewCloser::Key, window, cx);
                }
                // Vim を使わないときはコマンドラインがない
                PreviewEffect::CommandLine
                    if self.editor.key_style() != zz_core::config::KeyStyle::Vim =>
                {
                    return false;
                }
                PreviewEffect::CommandLine => {
                    self.press(input, window, cx);
                }
                PreviewEffect::RunApp(command) => match crate::registry::action(command) {
                    Some(action) => window.dispatch_action(action, cx),
                    None => {
                        log::error!(
                            "preview.command_without_action command={}",
                            command.as_str()
                        );
                    }
                },
            }
        }
        cx.notify();
        true
    }

    /// メニュー・ショートカットのコピーとすべてを選ぶを、プレビューに当てる。プレビューでなければ false（切り取りと
    /// 貼り付けは、Core がテキストを変える操作として止める）
    pub(super) fn preview_clip(&mut self, clip: PreviewClip, cx: &mut Context<Self>) -> bool {
        let Some(pane) = self.preview().cloned() else {
            return false;
        };
        match clip {
            PreviewClip::Copy => PreviewPane::copy_selection(&pane, cx),
            PreviewClip::SelectAll => pane.update(cx, |pane, cx| pane.select_all(cx)),
            PreviewClip::Refuse => {
                let notice = self.document.blocked_edit_notice();
                self.set_notice(
                    notice.message().to_string(),
                    Severity::of_error(notice.is_error()),
                );
                cx.notify();
            }
        }
        true
    }

    /// プレビューで見せているなら、次の同じ語を選ばずにテキストに戻る道を知らせる（下に隠した本文の選択を黙って
    /// 動かさない）。知らせたら true
    pub(super) fn refuses_find_in_preview(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.shows_preview() {
            return false;
        }
        let notice = preview_pane::find_in_text_notice(self.document.is_disposable());
        self.set_notice(notice.to_string(), Severity::Error);
        cx.notify();
        true
    }

    /// プレビューで、検索バーに起きたことを渡す（探す相手は描いた文字）。置き換えは断って知らせ、
    /// [`Verdict::Block`] を返す（ボタンのログに出す）
    pub(super) fn run_find_in_preview(
        &mut self,
        event: FindEvent<'_>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Verdict {
        let Some(pane) = self.preview().cloned() else {
            return Verdict::Allow;
        };
        let found = preview_pane::run_find(&pane, &mut self.find, event, window, cx);
        for effect in found.effects {
            match effect {
                PreviewFindEffect::EditRefused => {
                    self.preview_clip(PreviewClip::Refuse, cx);
                }
                PreviewFindEffect::FocusText => {
                    if let Some(focus) = self.pane.read(cx).focus_handle().cloned() {
                        window.focus(&focus, cx);
                    }
                }
                PreviewFindEffect::Notify(notice) => {
                    self.set_notice(notice.to_string(), Severity::of_error(notice.is_error()));
                }
            }
        }
        // ルーラーには、プレビューの一致（描いた文字の位置）を出さない。閉じたら、前に出したマークを消す
        if !self.find.is_open() {
            self.sync_find_ruler(cx);
        }
        cx.notify();
        found.verdict
    }

    /// プレビューの描いた文字が変わったかもしれない（`TextViewState` が描き直しを頼んだ）: 変わっていて、検索バーを
    /// 開いていれば探し直す（塗るだけの描き直しでは探さない）
    fn preview_rendered_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(pane) = self.preview() else {
            return;
        };
        if self.find.is_open() && pane.read(cx).rendered_changed(cx) {
            self.run_find_in_preview(FindEvent::TextChanged, window, cx);
        }
    }

    /// 本文の画面の上に重ねるプレビュー（見せていなければ `None`）。下の本文の画面へのマウスを遮り、落とされた
    /// ファイルはウインドウに渡す
    pub(super) fn render_preview(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let pane = self.preview()?;
        let tab = cx.entity().downgrade();
        Some(
            preview_pane::overlay(pane, move |paths, cx| {
                let _ = tab.update(cx, |_, cx| cx.emit(TextTabEvent::FilesDropped(paths)));
            })
            .into_any_element(),
        )
    }
}

/// テストが読む、プレビュー
#[cfg(test)]
impl TextTab {
    pub(crate) fn preview_pane(&self) -> Option<&Entity<PreviewPane>> {
        self.preview()
    }
}
