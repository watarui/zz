//! Markdown のプレビュー（`Body::Preview`）。
//!
//! テキストを `TextView` で描き、キー（[`zz_core::app::preview`]）で読み進める。表と同じく、フォーカスはふだんタブの
//! 置き場所に置く。マウスで文字を選ぶと `TextView` が自分の中にフォーカスを取るが、キーはどちらにあっても `route_key` が
//! 本文の種類で回し、アクションは根の要素で受ける。エディタコンポーネントはプレビューの下に隠して描き、プレビューの間は
//! テキストを変えない（Core の `Document::judge_vim`・`judge_edit` が、読み取り専用のタブと同じく止める）。
//!
//! - 画像: ファイルのフォルダからの相対パスと、絶対パスのローカルの画像だけ描く。`http(s)` の画像は読み込まない
//!   （開いただけで外へ通信しないため）
//! - リンク: `http(s)` と `mailto:` は OS に開いてもらう。ほか（相対パスの `.md` など）は何もしない
//! - コードブロック: 書いた言語（```` ```rust ````）を zz の言語に当て、エディタと同じ色を付ける
//!   （[`highlight::code_block_highlighter`]）。色付けを差し込めるのは gpui-base の `TextView` だけなので、
//!   gpui-component の包みでなくそちらで描く
//! - `q`: 使い捨てのタブ（キーの台帳）なら閉じ、ほかはテキストに戻す
//! - `?`（と F1）: プレビューのキーの一覧を、テキストと同じキーガイドの帯に出す（`key_guide`）

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use data_url::DataUrl;
use gpui_kit::base::TextView;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::highlighter::HighlightTheme;
use gpui_kit::component::text::TextViewState;
use gpui_kit::{
    AnyElement, App, AppContext as _, ClipboardItem, Context, Entity, ExternalPaths, Image,
    ImageFormat, ImageSource, InteractiveElement as _, IntoElement, Keystroke, KeystrokeEvent,
    ListOffset, ParentElement, Pixels, Render, Resource, ScrollEvent, SharedUri, Styled, Window,
    div, px,
};
use percent_encoding::percent_decode_str;
use zz_core::app::document::DocumentEvent;
use zz_core::app::find::FindEvent;
use zz_core::app::preview::{PreviewEffect, PreviewKeys, Scroll, Step};
use zz_core::key::Reaction;
use zz_core::syntax::Languages;
use zz_core::vim::{Event, Toggle, VimOption};

use super::editor::editor_background;
use super::key_input::key_input;
use super::notices::Severity;
use super::{Body, DocumentView, DocumentViewEvent};
use crate::actions::TogglePreview;
use crate::highlight::{self, CodeBlockHighlighter, ColumnColors};
use crate::i18n::t;

/// 読みやすい本文の幅。これより広いときは、左右の余白を広げて真ん中に置く
const READING_WIDTH: Pixels = px(820.);
/// 左右の余白の最小
const SIDE_MARGIN: Pixels = px(24.);
/// 上下の余白（本文の頭と終わりが、タブバーとステータスバーに付かないように）
const VERTICAL_MARGIN: Pixels = px(16.);

/// 本文の場所に出す Markdown のプレビュー
pub(super) struct PreviewPane {
    state: Entity<TextViewState>,
    keys: PreviewKeys,
    /// 相対パスの画像を探すフォルダ（ファイルのあるフォルダ。無題のタブなら `None`）
    folder: Option<Arc<Path>>,
    /// CSV / TSV のコードブロックの列の色（エディタと同じ。設定と配色が変わったら文書の画面が入れ直す）
    columns: ColumnColors,
    /// 最後に作ったコードブロックの色付け
    code_colors: Option<CodeColors>,
    /// 読んだ埋め込みの画像
    embedded: EmbeddedImages,
}

/// 埋め込みの画像（`data:`）を読んだものの覚え書き（在りか → 画像。画像でなければ `None`）。`TextView` は描くたびと
/// 大きさを測るたびに在りかを尋ねるので、base64 を読み直さないよう覚えておく。テキストが変わったら捨てる。鍵は
/// `TextView` が渡す在りかそのもの（写しは `Arc` を増やすだけで、大きな `data:` を写さない）
#[derive(Clone, Default)]
struct EmbeddedImages(Arc<Mutex<HashMap<SharedUri, Option<Arc<Image>>>>>);

impl EmbeddedImages {
    fn get(&self, uri: &SharedUri) -> Option<Arc<Image>> {
        let mut images = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(image) = images.get(uri) {
            return image.clone();
        }
        let image = embedded_image(uri.as_ref());
        images.insert(uri.clone(), image.clone());
        image
    }
}

/// コードブロックの色付けと、作ったときの決め手。決め手が変わったときだけ作り直す（`TextView` は塗った色を、
/// 色付けが同じ `Arc` の間だけ覚えておく）
struct CodeColors {
    theme: Arc<HighlightTheme>,
    languages: Arc<Languages>,
    columns: ColumnColors,
    highlighter: Arc<CodeBlockHighlighter>,
}

impl PreviewPane {
    fn new(
        text: &str,
        folder: Option<Arc<Path>>,
        columns: ColumnColors,
        cx: &mut Context<Self>,
    ) -> Self {
        let state = cx.new(|cx| TextViewState::markdown(text, cx));
        Self {
            state,
            keys: PreviewKeys::default(),
            folder,
            columns,
            code_colors: None,
            embedded: EmbeddedImages::default(),
        }
    }

    /// コードブロックの色付け（テーマ・言語の一覧・列の色が前と同じなら、前に作ったもの）
    fn code_highlighter(&mut self, cx: &App) -> Arc<CodeBlockHighlighter> {
        let theme = &cx.theme().highlight_theme;
        let languages = crate::languages::current();
        if let Some(made) = &self.code_colors
            && Arc::ptr_eq(&made.theme, theme)
            && Arc::ptr_eq(&made.languages, &languages)
            && made.columns == self.columns
        {
            return made.highlighter.clone();
        }
        let highlighter =
            highlight::code_block_highlighter(theme.clone(), languages.clone(), &self.columns);
        self.code_colors = Some(CodeColors {
            theme: theme.clone(),
            languages,
            columns: self.columns.clone(),
            highlighter: highlighter.clone(),
        });
        highlighter
    }

    /// テキストが変わった（ファイルを読み直したときなど）。読んだ埋め込みの画像は捨てる
    fn set_text(&mut self, text: &str, cx: &mut App) {
        self.embedded = EmbeddedImages::default();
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
    pub(super) fn focused(&self, window: &Window, cx: &App) -> bool {
        self.state.read(cx).focus_handle().is_focused(window)
    }

    /// プレビューのキーの状態（`g` を待っているか。写し）
    pub(super) const fn keys(&self) -> PreviewKeys {
        self.keys
    }

    /// 動かす
    fn scroll(&self, scroll: Scroll, window: &Window, cx: &App) {
        let list = self.state.read(cx).list_state();
        let page = list.viewport_bounds().size.height;
        let line = window.line_height();
        let distance = |step| match step {
            Step::Line => line,
            Step::HalfPage => page / 2.,
            // 1 画面送るときは、前の画面の最後の 2 行を残して、どこから続くかを分かるようにする
            Step::Page => (page - line * 2.).max(line),
        };
        match scroll {
            Scroll::Down(step) => list.scroll_by(distance(step)),
            Scroll::Up(step) => list.scroll_by(-distance(step)),
            Scroll::Top => list.scroll_to(ListOffset::default()),
            Scroll::Bottom => list.scroll_to_end(),
        }
    }

    /// 画像の在りか: 相対パスはファイルのフォルダから探す。埋め込みの画像（`data:`）は中身を読む（読んだものは
    /// `embedded` に覚えておく）。`http(s)` は読み込まない（読めない在りかにする）
    fn image_source(
        folder: Option<&Path>,
        embedded: &EmbeddedImages,
        shared: &SharedUri,
    ) -> ImageSource {
        let uri: &str = shared.as_ref();
        let nowhere = || ImageSource::Resource(Resource::Path(Arc::from(Path::new(""))));
        if is_web(uri) {
            return nowhere();
        }
        if has_scheme(uri, "data:") {
            return embedded
                .get(shared)
                .map_or_else(nowhere, ImageSource::Image);
        }
        // Markdown の在りかは URL の書き方なので、`%20` などは戻す
        let decoded =
            percent_decode_str(uri.strip_prefix("file://").unwrap_or(uri)).decode_utf8_lossy();
        let path = Path::new(decoded.as_ref());
        if path.is_absolute() {
            return ImageSource::Resource(Resource::Path(Arc::from(path)));
        }
        match folder {
            Some(folder) => ImageSource::Resource(Resource::Path(Arc::from(folder.join(path)))),
            None => nowhere(),
        }
    }

    /// プレビューの中のフォーカス（マウスで文字を選ぶと移る所。テストで移す）
    #[cfg(test)]
    pub(super) fn inner_focus_handle(&self, cx: &App) -> gpui_kit::FocusHandle {
        self.state.read(cx).focus_handle().clone()
    }

    /// 今のスクロールの位置（テストで確かめる）
    #[cfg(test)]
    pub(super) fn scroll_top(&self, cx: &App) -> ListOffset {
        self.state.read(cx).list_state().logical_scroll_top()
    }

    /// 覚えている埋め込みの画像の数
    #[cfg(test)]
    pub(super) fn remembered_images(&self) -> usize {
        self.embedded
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .len()
    }

    /// 最後に作ったコードブロックの色付け（まだ描いていなければ `None`）
    #[cfg(test)]
    pub(super) fn made_code_highlighter(&self) -> Option<Arc<CodeBlockHighlighter>> {
        self.code_colors
            .as_ref()
            .map(|made| made.highlighter.clone())
    }
}

/// `scheme`（小文字で `:` まで）で始まる在りかか（大文字小文字は問わない）
fn has_scheme(uri: &str, scheme: &str) -> bool {
    uri.trim_start()
        .get(..scheme.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(scheme))
}

/// 埋め込みの画像（`data:image/png;base64,…`）。画像でない・読めなければ `None`
fn embedded_image(uri: &str) -> Option<Arc<Image>> {
    let data = DataUrl::process(uri.trim_start()).ok()?;
    let mime = data.mime_type();
    let format = ImageFormat::from_mime_type(&format!("{}/{}", mime.type_, mime.subtype))?;
    let (bytes, _) = data.decode_to_vec().ok()?;
    Some(Arc::new(Image::from_bytes(format, bytes)))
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
        let embedded = self.embedded.clone();
        let highlighter = self.code_highlighter(cx);
        div()
            .size_full()
            .bg(editor_background(cx))
            // 余白は `TextView` の外側の箱にあり、流れる一覧の外なので、余白の上のホイールもここで一覧に渡す。
            // 一覧の上のホイールは一覧が自分で受ける（ここで受けると 2 倍流れる）
            .on_scroll(cx.listener(|this, event: &ScrollEvent, window, cx| {
                let list = this.state.read(cx).list_state();
                if list.viewport_bounds().contains(&event.position) {
                    return;
                }
                // 1 段はウインドウの行の高さ（本文の上と同じ量。UI テストで文字を大きくして確かめている）
                list.scroll_by(-event.delta.pixel_delta(window.line_height()).y);
                cx.notify();
            }))
            .child(
                TextView::new(&self.state)
                    .scrollable(true)
                    .selectable(true)
                    .shared_code_block_highlighter(highlighter)
                    .image_source(move |uri: &SharedUri| {
                        Self::image_source(folder.as_deref(), &embedded, uri)
                    })
                    .on_link_click(|url, _, _, cx| {
                        if opens_outside(url) {
                            cx.open_url(url);
                        }
                    })
                    .px(side)
                    .py(VERTICAL_MARGIN),
            )
    }
}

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
            (Body::Preview(_), false) => self.close_preview(window, cx),
            // 名前を付けて保存したら、相対パスの画像を探すフォルダが変わる。設定と配色が変わったら、列の色も変わる
            (Body::Preview(pane), true) => {
                let folder = self.preview_folder();
                let columns = ColumnColors::current(&self.config, cx);
                pane.update(cx, |pane, cx| {
                    if pane.columns != columns {
                        pane.columns = columns;
                        cx.notify();
                    }
                    pane.folder = folder;
                });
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
        // 検索・置換のバーは閉じる（一致を見せる所がなく、置換はテキストを変える）。フォーカスは下で合わせ直す
        if self.find.is_open() {
            self.send_find(FindEvent::Hide, window, cx);
        }
        let text = self.text(cx);
        let folder = self.preview_folder();
        let columns = ColumnColors::current(&self.config, cx);
        let pane = cx.new(|cx| PreviewPane::new(&text, folder, columns, cx));
        self.body = Body::Preview(pane);
        // キーガイドはテキストのキーのものなので、作り直す（キーを通らないメニューからの切り替えでも、一覧を
        // テキストでの置き場所のまま残さない）
        self.restart_key_guide();
        if self.has_focus(window, cx) {
            self.sync_focus(window, cx);
        }
    }

    fn close_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let active = self.has_focus(window, cx);
        self.body = Body::Text;
        // キーガイドはプレビューのキーのものなので、作り直す（開くときと同じ）
        self.restart_key_guide();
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
                PreviewEffect::KeyGuide => self.toggle_overview("the preview key", window, cx),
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
        keys.handle(input) == Reaction::Handled(vec![PreviewEffect::KeyGuide])
    }

    /// メニュー・ショートカットのコピーとすべてを選ぶを、プレビューに当てる。プレビューでなければ false
    /// （プレビューの下に隠したエディタには回さない。切り取りと貼り付けは何もしない）
    pub(super) fn preview_clip(&mut self, clip: PreviewClip, cx: &mut Context<Self>) -> bool {
        let Body::Preview(pane) = &self.body else {
            return false;
        };
        let pane = pane.clone();
        match clip {
            // `TextView` が自分で受けるコピー（中にフォーカスがあるとき）と同じく、前後の空白を落とす
            PreviewClip::Copy => {
                let text = pane.read(cx).selected_text(cx);
                let text = text.trim();
                if !text.is_empty() {
                    cx.write_to_clipboard(ClipboardItem::new_string(text.to_string()));
                }
            }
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
    /// 切り取り・貼り付け（プレビューではテキストを変えないので、元に戻すや `:s` と同じく止めて知らせる）
    Refuse,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 覚え書きのない画像の在りか
    fn image_source(folder: Option<&Path>, uri: &'static str) -> ImageSource {
        PreviewPane::image_source(folder, &EmbeddedImages::default(), &SharedUri::from(uri))
    }

    #[test]
    fn images_come_from_the_file_folder_and_never_from_the_web() {
        let folder = Path::new("/docs");
        let path = |source: ImageSource| match source {
            ImageSource::Resource(Resource::Path(path)) => Some(path.to_path_buf()),
            _ => None,
        };
        let source = |uri| path(image_source(Some(folder), uri));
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
        assert_eq!(path(image_source(None, "a.png")), Some(PathBuf::new()));
    }

    /// 在りかの `%20` などは戻してから探す
    #[test]
    fn percent_escapes_in_image_paths_are_decoded() {
        let folder = Path::new("/docs");
        let path = |uri| match image_source(Some(folder), uri) {
            ImageSource::Resource(Resource::Path(path)) => Some(path.to_path_buf()),
            _ => None,
        };
        assert_eq!(
            path("my%20pics/%E7%94%BB%E5%83%8F.png"),
            Some(PathBuf::from("/docs/my pics/画像.png"))
        );
        assert_eq!(
            path("file:///a%20b/c.png"),
            Some(PathBuf::from("/a b/c.png"))
        );
    }

    /// 埋め込みの画像（`data:`）は、中身をそのまま読む。画像でなければ描かない
    #[test]
    fn embedded_images_are_read_from_the_url() {
        let image = |uri| match image_source(None, uri) {
            ImageSource::Image(image) => Some((image.format(), image.bytes().to_vec())),
            _ => None,
        };
        assert_eq!(
            image("data:image/png;base64,iVBORw0KGgo="),
            Some((ImageFormat::Png, b"\x89PNG\r\n\x1a\n".to_vec()))
        );
        assert_eq!(
            image("DATA:image/svg+xml,%3Csvg%3E%3C/svg%3E"),
            Some((ImageFormat::Svg, b"<svg></svg>".to_vec()))
        );
        assert_eq!(image("data:text/plain;base64,aGVsbG8="), None);
        assert_eq!(image("data:image/png;base64,not*base64"), None);
    }

    /// 埋め込みの画像は 1 度だけ読み、次からは覚えておいた同じ画像を返す（読めないものも覚えておく）
    #[test]
    fn embedded_images_are_read_once() {
        let embedded = EmbeddedImages::default();
        let png = SharedUri::from("data:image/png;base64,iVBORw0KGgo=");
        let first = embedded.get(&png).unwrap();
        let second = embedded.get(&png).unwrap();
        assert!(Arc::ptr_eq(&first, &second));
        assert!(
            embedded
                .get(&SharedUri::from("data:text/plain,x"))
                .is_none()
        );
        let remembered = embedded.0.lock().unwrap().len();
        assert_eq!(remembered, 2);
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
