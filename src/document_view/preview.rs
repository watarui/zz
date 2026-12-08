//! Markdown のプレビュー（`Body::Preview`）。
//!
//! テキストを `TextView` で描き、キー（[`zz_core::app::preview`]）で読み進める。表と同じく、プレビューはフォーカスの
//! 置き場所を持たない（キーは `handle_key` が本文の種類で回し、アクションは根の要素で受ける）。エディタコンポーネントは
//! プレビューの下に隠して描き、プレビューの間はテキストを変えない。
//!
//! - 画像: ファイルのフォルダからの相対パスと、絶対パスのローカルの画像だけ描く。`http(s)` の画像は読み込まない
//!   （開いただけで外へ通信しないため）
//! - リンク: `http(s)` と `mailto:` は OS に開いてもらう。ほか（相対パスの `.md` など）は何もしない
//! - `q`: 使い捨てのタブ（キーの台帳）なら閉じ、ほかはテキストに戻す

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui_kit::component::text::{TextView, TextViewState};
use gpui_kit::{
    AnyElement, App, AppContext as _, ClipboardItem, Context, Entity, ExternalPaths, ImageSource,
    InteractiveElement as _, IntoElement, KeystrokeEvent, ListOffset, ParentElement, Pixels,
    Render, Resource, SharedUri, Styled, Window, div, px,
};
use zz_core::app::document::DocumentEvent;
use zz_core::app::preview::{PreviewEffect, PreviewKeys, Scroll};
use zz_core::key::Reaction;
use zz_core::vim::{Event, Toggle, VimOption};

use super::editor::editor_background;
use super::key_input::key_input;
use super::notices::Severity;
use super::{Body, DocumentView, DocumentViewEvent};
use crate::actions::TogglePreview;
use crate::i18n::t;

/// 読みやすい本文の幅。これより広いときは、左右の余白を広げて真ん中に置く
const READING_WIDTH: Pixels = px(820.);
/// 左右の余白の最小
const SIDE_MARGIN: Pixels = px(24.);

/// 本文の場所に出す Markdown のプレビュー
pub(super) struct PreviewPane {
    state: Entity<TextViewState>,
    keys: PreviewKeys,
    /// 相対パスの画像を探すフォルダ（ファイルのあるフォルダ。無題のタブなら `None`）
    folder: Option<Arc<Path>>,
}

impl PreviewPane {
    fn new(text: &str, folder: Option<Arc<Path>>, cx: &mut Context<Self>) -> Self {
        let state = cx.new(|cx| TextViewState::markdown(text, cx));
        Self {
            state,
            keys: PreviewKeys::default(),
            folder,
        }
    }

    /// テキストが変わった（ファイルを読み直したときなど）
    fn set_text(&self, text: &str, cx: &mut App) {
        self.state.update(cx, |state, cx| state.set_text(text, cx));
    }

    /// プレビューの中で選んでいる文字（選んでいなければ空）
    pub(super) fn selected_text(&self, cx: &App) -> String {
        self.state.read(cx).selected_text()
    }

    /// プレビューの中のテキストをすべて選ぶ
    fn select_all(&self, cx: &mut App) {
        self.state.update(cx, TextViewState::select_all);
    }

    /// マウスで選んで、プレビューの中にフォーカスがあるか
    fn focused(&self, window: &Window, cx: &App) -> bool {
        self.state.read(cx).focus_handle().is_focused(window)
    }

    /// 動かす
    fn scroll(&self, scroll: Scroll, window: &Window, cx: &App) {
        let list = self.state.read(cx).list_state();
        let page = list.viewport_bounds().size.height;
        let line = window.line_height();
        let by = |unit: Pixels, count: i32| {
            // 数は 1 か -1（キー 1 つで動かす量）なので、`f32` で表せる
            #[expect(clippy::cast_precision_loss, reason = "数はキー 1 つぶん（±1）")]
            let count = count as f32;
            list.scroll_by(unit * count);
        };
        match scroll {
            Scroll::Lines(count) => by(line, count),
            Scroll::HalfPages(count) => by(page / 2., count),
            // 1 画面送るときは、前の画面の最後の 2 行を残して、どこから続くかを分かるようにする
            Scroll::Pages(count) => by((page - line * 2.).max(line), count),
            Scroll::Top => list.scroll_to(ListOffset::default()),
            Scroll::Bottom => list.scroll_to_end(),
        }
    }

    /// 画像の在りか: 相対パスはファイルのフォルダから探す。`http(s)` は読み込まない（読めない在りかにする）
    fn image_source(folder: Option<&Path>, uri: &str) -> ImageSource {
        let nowhere = || ImageSource::Resource(Resource::Path(Arc::from(Path::new(""))));
        if is_web(uri) {
            return nowhere();
        }
        let path = Path::new(uri.strip_prefix("file://").unwrap_or(uri));
        if path.is_absolute() {
            return ImageSource::Resource(Resource::Path(Arc::from(path)));
        }
        match folder {
            Some(folder) => ImageSource::Resource(Resource::Path(Arc::from(folder.join(path)))),
            None => nowhere(),
        }
    }

    /// 今のスクロールの位置（テストで確かめる）
    #[cfg(test)]
    pub(super) fn scroll_top(&self, cx: &App) -> ListOffset {
        self.state.read(cx).list_state().logical_scroll_top()
    }
}

/// 外（ネット）の在りかか
fn is_web(uri: &str) -> bool {
    let lower = uri.trim_start().to_ascii_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("//")
}

/// OS に開いてもらうリンクか（`http(s)` と `mailto:`）
fn opens_outside(url: &str) -> bool {
    let lower = url.trim_start().to_ascii_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("mailto:")
}

impl Render for PreviewPane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let width = window.viewport_size().width;
        let side = ((width - READING_WIDTH) / 2.).max(SIDE_MARGIN);
        let folder = self.folder.clone();
        div().size_full().bg(editor_background(cx)).child(
            TextView::new(&self.state)
                .scrollable(true)
                .selectable(true)
                .image_source(move |uri: &SharedUri| {
                    Self::image_source(folder.as_deref(), &uri.to_string())
                })
                .on_link_click(|url, _, _, cx| {
                    if opens_outside(url) {
                        cx.open_url(url);
                    }
                })
                .px(side)
                .pt_2(),
        )
    }
}

impl DocumentView {
    /// プレビューで見せているか
    pub(super) fn shows_preview(&self) -> bool {
        matches!(self.body, Body::Preview(_))
    }

    /// プレビューで見せるかどうかを、付帯情報（言語と表示の切り替え）に合わせる
    pub(super) fn sync_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let wanted = self.document.previews();
        match (&self.body, wanted) {
            (Body::Text, true) => self.open_preview(window, cx),
            (Body::Preview(_), false) => self.close_preview(window, cx),
            _ => return,
        }
        cx.notify();
    }

    fn open_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let _span = crate::instrument::span("preview.open");
        // テキストの側は Normal モードにしておく（戻ったときに、書きかけの状態が残らないように）
        self.reset_vim_to_normal(window, cx);
        let text = self.text(cx);
        let folder = self
            .document
            .path()
            .and_then(Path::parent)
            .map(|folder| Arc::from(PathBuf::from(folder)));
        let pane = cx.new(|cx| PreviewPane::new(&text, folder, cx));
        self.body = Body::Preview(pane);
        if self.has_focus(window, cx) {
            self.sync_focus(window, cx);
        }
    }

    fn close_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let active = self.has_focus(window, cx);
        self.body = Body::Text;
        self.reset_vim_to_normal(window, cx);
        if active {
            self.sync_focus(window, cx);
        }
    }

    /// テキストが変わったら、プレビューも描き直す
    pub(super) fn preview_text_changed(&self, cx: &mut Context<Self>) {
        if let Body::Preview(pane) = &self.body {
            let text = self.text(cx);
            pane.update(cx, |pane, cx| pane.set_text(&text, cx));
        }
    }

    /// プレビューの切り替え（キー・`<Leader>m`・パレット・メニュー）
    pub(super) fn toggle_preview(
        &mut self,
        _: &TogglePreview,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_preview(Toggle::Flip, window, cx);
    }

    /// プレビューで見せるかを変える（`:set preview` も）。Markdown でなければ知らせるだけ
    pub(super) fn set_preview(
        &mut self,
        toggle: Toggle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.document.language().is_markdown() {
            self.show_notice_text(t("Only Markdown files can be previewed"), Severity::Error);
            cx.notify();
            return;
        }
        self.send_document(
            DocumentEvent::SetOption(VimOption::Preview, toggle),
            window,
            cx,
        );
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
        let effects = match pane.update(cx, |pane, _| pane.keys.handle(input)) {
            Reaction::Handled(effects) => effects,
            Reaction::PassThrough => return false,
        };
        self.clear_notice();
        for effect in effects {
            match effect {
                PreviewEffect::Scroll(scroll) => {
                    pane.read(cx).scroll(scroll, window, cx);
                    pane.update(cx, |_, cx| cx.notify());
                }
                PreviewEffect::Leave if self.is_disposable() => {
                    cx.emit(DocumentViewEvent::CloseRequested);
                }
                PreviewEffect::Leave => self.set_preview(Toggle::Off, window, cx),
                // Vim を使わないときはコマンドラインがない
                PreviewEffect::CommandLine if self.active_vim().is_none() => return false,
                PreviewEffect::CommandLine => {
                    self.send_to_vim(Event::Key(input), window, cx);
                }
            }
        }
        cx.notify();
        true
    }

    /// メニュー・ショートカットのコピーとすべてを選ぶを、プレビューに当てる。プレビューでなければ false
    /// （プレビューの下に隠したエディタには回さない。切り取りと貼り付けは何もしない）
    pub(super) fn preview_clip(&mut self, clip: PreviewClip, cx: &mut Context<Self>) -> bool {
        let Body::Preview(pane) = &self.body else {
            return false;
        };
        let pane = pane.clone();
        match clip {
            PreviewClip::Copy => {
                let text = pane.read(cx).selected_text(cx);
                if !text.is_empty() {
                    cx.write_to_clipboard(ClipboardItem::new_string(text));
                }
            }
            PreviewClip::SelectAll => pane.update(cx, |pane, cx| pane.select_all(cx)),
            PreviewClip::Ignore => {}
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
                .child(
                    div()
                        .absolute()
                        .inset_0()
                        // 下に隠したエディタへのマウスを遮る。落とされたファイルはここで受けてウインドウへ渡す
                        .occlude()
                        .on_drop(cx.listener(|_, dropped: &ExternalPaths, _, cx| {
                            cx.emit(DocumentViewEvent::FilesDropped(dropped.paths().to_vec()));
                        }))
                        .child(pane.clone()),
                )
                .into_any_element(),
        )
    }
}

/// プレビューに当てるクリップボードの操作
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PreviewClip {
    Copy,
    SelectAll,
    /// 切り取り・貼り付け（プレビューではテキストを変えない）
    Ignore,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn images_come_from_the_file_folder_and_never_from_the_web() {
        let folder = Path::new("/docs");
        let path = |source: ImageSource| match source {
            ImageSource::Resource(Resource::Path(path)) => Some(path.to_path_buf()),
            _ => None,
        };
        let source = |uri| path(PreviewPane::image_source(Some(folder), uri));
        assert_eq!(source("img/a.png"), Some(PathBuf::from("/docs/img/a.png")));
        assert_eq!(source("/abs/b.png"), Some(PathBuf::from("/abs/b.png")));
        assert_eq!(
            source("file:///abs/c.png"),
            Some(PathBuf::from("/abs/c.png"))
        );
        for web in ["https://example.com/a.png", "HTTP://x/y.png", "//cdn/z.png"] {
            assert_eq!(source(web), Some(PathBuf::new()), "{web}");
        }
        // 無題のタブでは、相対パスの画像は探さない
        assert_eq!(
            path(PreviewPane::image_source(None, "a.png")),
            Some(PathBuf::new())
        );
    }

    #[test]
    fn only_web_and_mail_links_open_outside() {
        assert!(opens_outside("https://example.com"));
        assert!(opens_outside("mailto:someone@example.com"));
        assert!(!opens_outside("other.md"));
        assert!(!opens_outside("file:///etc/passwd"));
        assert!(!opens_outside("javascript:alert(1)"));
    }
}
