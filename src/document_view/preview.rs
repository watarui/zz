//! 文書の画面の Markdown のプレビュー（`Body::Preview`）。プレビューそのもの（[`PreviewPane`]）は、テキストのタブと
//! 共に使う [`crate::preview_pane`] にある。
//!
//! 表と同じく、フォーカスはふだんタブの置き場所に置く。マウスで文字を選ぶと `TextView` が自分の中にフォーカスを取るが、
//! キーはどちらにあっても `route_key` が本文の種類で回し、アクションは根の要素で受ける。エディタコンポーネントは
//! プレビューの下に隠して描き、プレビューの間はテキストを変えない（Core の `Document::judge_vim`・`judge_edit` が、
//! 読み取り専用のタブと同じく止める）。
//!
//! - `q`: 使い捨てのタブ（キーの一覧）なら閉じ、ほかはテキストに戻す
//! - `?`（と F1）: プレビューのキーの一覧を、テキストと同じキーガイドの帯に出す（`key_guide`）
//! - 見ていた所を保つ: 開くときは、カーソルの行と、エディタでその行が見えていた高さを渡す。閉じるときは、
//!   プレビューで見ていた所の行（[`PreviewPane::seen_line`]）へカーソルを置いて見せる
//! - 検索: いつもの検索バー（`/`・`n` `N`・Cmd-F / Ctrl-F）で、描いた文字を探す（[`find_bar`]）

mod find_bar;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui_kit::{
    AnyElement, App, AppContext as _, Context, IntoElement, Keystroke, KeystrokeEvent,
    ParentElement, Styled, Window, div,
};
use zz_core::app::document::DocumentEvent;
use zz_core::app::find::FindEvent;
use zz_core::app::preview::PreviewEffect;
use zz_core::i18n::Message;
use zz_core::key::Reaction;
use zz_core::text::{RopeText, TextSource as _};
use zz_core::vim::{Event, ScreenPosition, Toggle, VimOption};

use super::notices::Shown;
use super::{Body, DocumentView, DocumentViewEvent};
use crate::actions::TogglePreview;
use crate::highlight::ColumnColors;
use crate::key_route::key_input;
use crate::preview_pane::{self, PreviewClip, PreviewCloser, PreviewPane};

impl DocumentView {
    /// プレビューで見せているか
    pub(crate) fn shows_preview(&self) -> bool {
        matches!(self.body, Body::Preview(_))
    }

    /// プレビューで見せるかどうかを、付帯情報（言語と表示の切り替え）に合わせる
    pub(super) fn sync_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let wanted = self.document.previews();
        match (&self.body, wanted) {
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
            _ => return,
        }
        cx.notify();
    }

    /// 相対パスの画像を探すフォルダ（ファイルのあるフォルダ。無題のタブなら `None`）
    fn preview_folder(&self) -> Option<Arc<Path>> {
        self.document
            .path()
            .and_then(Path::parent)
            .map(|folder| Arc::from(PathBuf::from(folder)))
    }

    fn open_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let _span = crate::instrument::span("preview.open");
        // テキストの側は Normal モードにしておく（戻ったときに、書きかけの状態が残らないように）
        self.reset_vim_to_normal(window, cx);
        let text = self.text(cx);
        log::debug!("preview.opened bytes={}", text.len());
        let folder = self.preview_folder();
        let columns = ColumnColors::current(cx);
        // カーソルの行を、エディタで見えていた高さに見せる（まだ描いていなければ一番上に）
        let (line, height) = self.cursor_line_and_height(cx);
        let cursor = (line, height.unwrap_or_default());
        let pane = cx.new(|cx| PreviewPane::new(text, folder, columns, cursor, cx));
        self.body = Body::Preview(pane.clone());
        // 開いている検索バーは閉じず、描いた文字で探し直す（キーガイドは、表示を替えた所でまとめて作り直す:
        // `body_switched`）
        self.start_preview_find(&pane, window, cx);
        if self.has_focus(window, cx) {
            self.sync_focus(window, cx);
        }
    }

    fn close_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let focused = self.has_focus(window, cx);
        let seen = match &self.body {
            Body::Preview(pane) => pane.read(cx).seen_line(cx),
            _ => None,
        };
        self.body = Body::Text;
        self.reset_vim_to_normal(window, cx);
        // 開いている検索バーは、テキストで探し直す
        if self.find.is_open() {
            self.send_find(FindEvent::TextChanged, window, cx);
        }
        // プレビューで見ていた所の行へカーソルを置いて見せる
        if let Some((line, position)) = seen {
            self.place_cursor_at_line(line, position, window, cx);
        }
        if focused {
            self.sync_focus(window, cx);
        }
    }

    /// 行 `line`（範囲の外は最後の行）の頭にカーソルを置き（Vim にも知らせる）、エディタの `position` に見せる
    fn place_cursor_at_line(
        &mut self,
        line: usize,
        position: ScreenPosition,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let offset = {
            let text = RopeText(self.editor.read(cx).text());
            text.line_start(line.min(text.line_of(text.len())))
        };
        self.place_cursor_outside_vim(offset, window, cx);
        self.scroll_cursor_to(position, cx);
    }

    /// テキストが変わったら、プレビューも描き直す
    pub(super) fn preview_text_changed(&self, cx: &mut Context<Self>) {
        if let Body::Preview(pane) = &self.body {
            let text = self.text(cx);
            pane.update(cx, |pane, cx| pane.set_text(text, cx));
        }
    }

    /// プレビューの切り替え（キー・`<Leader>m`・パレット・メニュー）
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
            self.show_notice(Shown::error(&Message::new(
                "Only Markdown files can be previewed",
            )));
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

    /// プレビューのときのキー。処理した（ほかに渡さない）なら true
    pub(super) fn preview_key(
        &mut self,
        event: &KeystrokeEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Body::Preview(pane) = &self.body else {
            return false;
        };
        let pane = pane.clone();
        // 置き場所かプレビューの中にフォーカスがあるときだけ（検索バーなど、ほかの入力欄にあるときは渡さない）
        let on_body = self.focus.holder.is_focused(window) || pane.read(cx).focused(window, cx);
        if !on_body {
            return false;
        }
        let Some(input) = key_input(&event.keystroke, self.vim.now()) else {
            return false;
        };
        let leader = crate::registry::leader(&self.config);
        let Some(effects) = preview_pane::press_key(&pane, input, &leader, cx) else {
            return false;
        };
        self.clear_notice();
        for effect in effects {
            match effect {
                PreviewEffect::Scroll(scroll) => {
                    pane.read(cx).scroll(scroll, window, cx);
                    pane.update(cx, |_, cx| cx.notify());
                }
                PreviewEffect::Find => self.open_bar_as_vim_search(window, cx),
                PreviewEffect::FindNext(direction) => {
                    self.send_find(FindEvent::Next(direction), window, cx);
                }
                PreviewEffect::Leave if self.is_disposable() => {
                    cx.emit(DocumentViewEvent::CloseRequested);
                }
                PreviewEffect::Leave => {
                    self.set_preview(Toggle::Off, PreviewCloser::Key, window, cx);
                }
                // Vim を使わないときはコマンドラインがない
                PreviewEffect::CommandLine if self.active_vim().is_none() => return false,
                PreviewEffect::CommandLine => {
                    self.send_to_vim(Event::Key(input), window, cx);
                }
                PreviewEffect::KeyGuide => self.toggle_overview("preview_key", window, cx),
                PreviewEffect::RunApp(command) => self.run_app(command, window, cx),
            }
        }
        cx.notify();
        true
    }

    /// プレビューで、`keystroke` がキーガイドを開く / 閉じるキー（`?`）か。プレビューのキーの状態は変えずに、
    /// 写しで確かめる（基本のキーの一覧を出している間に打ったとき、一覧を閉じてから開き直さないため）
    pub(super) fn preview_toggles_key_guide(&self, keystroke: &Keystroke, cx: &App) -> bool {
        let Body::Preview(pane) = &self.body else {
            return false;
        };
        let Some(input) = key_input(keystroke, self.vim.now()) else {
            return false;
        };
        let mut keys = pane.read(cx).keys();
        let leader = crate::registry::leader(&self.config);
        keys.handle(input, &leader) == Reaction::Handled(vec![PreviewEffect::KeyGuide])
    }

    /// メニュー・ショートカットのコピーとすべてを選ぶを、プレビューに当てる。プレビューでなければ false
    /// （プレビューの下に隠したエディタには回さない。切り取りと貼り付けは何もしない）
    pub(super) fn preview_clip(&mut self, clip: PreviewClip, cx: &mut Context<Self>) -> bool {
        let Body::Preview(pane) = &self.body else {
            return false;
        };
        let pane = pane.clone();
        match clip {
            PreviewClip::Copy => PreviewPane::copy_selection(&pane, cx),
            PreviewClip::SelectAll => pane.update(cx, |pane, cx| pane.select_all(cx)),
            PreviewClip::Refuse => {
                self.show_edit_blocked();
                cx.notify();
            }
        }
        true
    }

    /// 本文の場所にプレビューを出す（エディタはプレビューの下に隠して描く）
    pub(super) fn render_preview(
        &self,
        editor: impl IntoElement,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let Body::Preview(pane) = &self.body else {
            return None;
        };
        Some(
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .w_full()
                .child(div().absolute().inset_0().child(editor))
                // 下に隠したエディタへのマウスを遮る。落とされたファイルはここで受けてウインドウへ渡す
                .child({
                    let view = cx.entity().downgrade();
                    preview_pane::overlay(pane, move |paths, cx| {
                        let _ = view.update(cx, |_, cx| {
                            cx.emit(DocumentViewEvent::FilesDropped(paths));
                        });
                    })
                })
                .into_any_element(),
        )
    }
}
