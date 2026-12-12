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
//! - 見ていた所を保つ: 開くときは、カーソルの行のブロックを、エディタでその行が見えていた高さに見せる。閉じるときは、
//!   プレビューで見えている所の上端のブロックに当たる行へカーソルを置き、エディタの上の方に見せる（末尾まで送って
//!   いたら最後の行、先頭なら先頭の行。開いたときから動かしていなければカーソルは動かさない）。行とブロックの対応は
//!   Core の [`BlockLines`] で、解析が大きさの 2 乗になりうるので裏で数える（スパン `preview.blocks`）。開いたときの
//!   位置へ送るのは届いてから。届く前に閉じた・テキストが [`MAX_COUNTED_BYTES`] を超えて数えないときは、対応が
//!   分からないのでカーソルを動かさない
//! - 検索: いつもの検索バー（`/`・`n` `N`・Cmd-F / Ctrl-F）で、描いた文字を探す（[`find_bar`]）
//! - 2 文字で跳ぶ（`gs`）: 見えている描いた文字に札を出し、札を打つとその所を画面の上の端へ送る（[`jump`]）

mod find_bar;
mod jump;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use data_url::DataUrl;
use gpui_kit::base::{TextView, TextViewStyle};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::highlighter::HighlightTheme;
use gpui_kit::component::text::TextViewState;
use gpui_kit::{
    AnyElement, App, AppContext as _, ClipboardItem, Context, Entity, ExternalPaths, FontWeight,
    HighlightStyle, Image, ImageFormat, ImageSource, InteractiveElement as _, IntoElement,
    Keystroke, KeystrokeEvent, ListOffset, ParentElement, Pixels, Rems, Render, Resource,
    ScrollEvent, SharedUri, StyleRefinement, Styled, Task, Window, canvas, div, px, rems,
};
use percent_encoding::percent_decode_str;
use zz_core::app::document::DocumentEvent;
use zz_core::app::find::FindEvent;
use zz_core::app::preview::blocks::{BlockLines, MAX_COUNTED_BYTES, Spot};
use zz_core::app::preview::{PreviewEffect, PreviewKeys, Scroll, Step};
use zz_core::i18n::Message;
use zz_core::key::Reaction;
use zz_core::syntax::Languages;
use zz_core::text::TextSource as _;
use zz_core::vim::{Event, ScreenPosition, Toggle, VimOption};

use super::key_input::key_input;
use super::notices::Shown;
use super::{Body, DocumentView, DocumentViewEvent};
use crate::actions::TogglePreview;
use crate::highlight::editor_background;
use crate::highlight::{self, CodeBlockHighlighter, ColumnColors};
use crate::rope_text::RopeText;
use find_bar::PreviewMatches;
use jump::{JumpOutcome, Jumping};

/// 読みやすい本文の幅。これより広いときは、左右の余白を広げて真ん中に置く
const READING_WIDTH: Pixels = px(820.);
/// 左右の余白の最小
const SIDE_MARGIN: Pixels = px(24.);
/// 上下の余白（本文の頭と終わりが、タブバーとステータスバーに付かないように）
const VERTICAL_MARGIN: Pixels = px(16.);
/// 開いたときの位置へ送るのに、ブロックを読んで測り終えるのを待つ描画の数の上限（大きいテキストは裏で読む）
const SETTLE_FRAMES: u32 = 600;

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
    /// テキストの行とブロックの対応（開いた・閉じたときに、見ていた所を保つ）
    blocks: Blocks,
    /// 開いたときに見せる所と、そのあと動かしたか
    anchor: Anchor,
    /// 検索バーで探した一致（描いた文字で探す）
    matches: PreviewMatches,
    /// 2 文字で跳ぶ途中（`gs` のあと。跳んだ・やめたら `None`）
    jump: Option<Jumping>,
}

/// テキストの行とブロックの対応（[`BlockLines`]）。数える解析は大きさの 2 乗になりうるので、画面のスレッドでは
/// 数えない（[`PreviewPane::count_blocks`]）
enum Blocks {
    /// 裏で数えている。届いたら [`Blocks::Counted`] にする（持ち替える・捨てると、前の仕事の結果は受け取らない）
    Counting { _work: Task<()> },
    /// 数え終えた
    Counted(BlockLines),
    /// 数えない（テキストが [`MAX_COUNTED_BYTES`] を超える）。対応は分からない
    Skipped,
}

/// 開いたときに見せる所（[`PreviewPane::settle`]）と、そのあと動かしたか（[`PreviewPane::seen_line`]）
#[derive(Debug, Clone, Copy, PartialEq)]
enum Anchor {
    /// まだ送っていない: 行 `line` に当たるブロックの中の位置を、一覧の上から `y` の高さに見せる。対応（[`Blocks`]）が
    /// 届くのを待ち、届いたら上流がブロックを読んで測り終えるのを待つ（`frames` は上流を待った描画の数）
    Pending { line: usize, y: Pixels, frames: u32 },
    /// 送った（次の配置で、送ったあとの位置を覚える）
    Sent,
    /// 送ったあとの位置。ここから動いていなければ、閉じてもカーソルを動かさない
    Rest(ListOffset),
    /// 開いたときの位置を覚えていない（ブロックの数が合わない・待ちきれなかった・テキストが変わった・対応を数えない）
    Unknown,
}

impl Anchor {
    /// まだ送り終えていないか（送っている間はカーソルを動かさない）
    const fn settling(self) -> bool {
        matches!(self, Self::Pending { .. } | Self::Sent)
    }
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
    /// `cursor` はカーソルの行と、エディタでその行が見えていた高さ（本文の枠の上から）
    fn new(
        text: Arc<str>,
        folder: Option<Arc<Path>>,
        columns: ColumnColors,
        cursor: (usize, Pixels),
        cx: &mut Context<Self>,
    ) -> Self {
        // 描いた文字の所を覚えさせる（2 文字で跳ぶ `gs` が、見えている文字と札の所を求める）
        let state = cx.new(|cx| TextViewState::markdown(&text, cx).hit_testable(true));
        let blocks = Self::count_blocks(text, cx);
        let (line, y) = cursor;
        let anchor = match blocks {
            Blocks::Skipped => Anchor::Unknown,
            Blocks::Counting { .. } | Blocks::Counted(_) => Anchor::Pending { line, y, frames: 0 },
        };
        Self {
            state,
            keys: PreviewKeys::default(),
            folder,
            columns,
            code_colors: None,
            embedded: EmbeddedImages::default(),
            blocks,
            anchor,
            matches: PreviewMatches::default(),
            jump: None,
        }
    }

    /// テキストの行とブロックの対応を、裏で数え始める（大きいテキストは数えない）。届いたら覚えて描き直す
    fn count_blocks(text: Arc<str>, cx: &mut Context<Self>) -> Blocks {
        if text.len() > MAX_COUNTED_BYTES {
            log::debug!(
                "preview.blocks_skipped reason=large_text bytes={}",
                text.len()
            );
            return Blocks::Skipped;
        }
        let counting = cx.background_spawn(async move {
            let _span = crate::instrument::span("preview.blocks");
            BlockLines::of(&text)
        });
        let work = cx.spawn(async move |this, cx| {
            let blocks = counting.await;
            let _ = this.update(cx, |pane, cx| {
                log::debug!("preview.blocks_counted blocks={}", blocks.len());
                pane.blocks = Blocks::Counted(blocks);
                cx.notify();
            });
        });
        Blocks::Counting { _work: work }
    }

    /// 開いたときの位置へ送る（一覧を配置したあとに呼ぶ）。行とブロックの対応が届き、上流がブロックを読んで測り
    /// 終えるまでは待ち、測れたら、カーソルの行のブロックの中の位置が、エディタでその行が見えていた高さに来るように
    /// スクロールする。送った次の配置で、送ったあとの位置を覚える。もう 1 度描いてほしければ true
    fn settle(&mut self, cx: &App) -> bool {
        let list = self.state.read(cx).list_state().clone();
        match self.anchor {
            Anchor::Pending { line, y, frames } => {
                let blocks = match &self.blocks {
                    // 届いたら描き直す（`count_blocks`）ので、それまでは描くのを頼まずに待つ
                    Blocks::Counting { .. } => return false,
                    Blocks::Counted(blocks) => blocks,
                    Blocks::Skipped => {
                        self.anchor = Anchor::Unknown;
                        return false;
                    }
                };
                let count = list.item_count();
                // ブロックがない・上流のブロックと数が合わなければ、対応が取れないのであきらめる
                let spot = blocks
                    .spot_of(line)
                    .filter(|_| count == 0 || count == blocks.len());
                let Some(spot) = spot else {
                    self.anchor = Anchor::Unknown;
                    return false;
                };
                let height = (count != 0)
                    .then(|| list.bounds_for_item(spot.block()))
                    .flatten()
                    .map(|bounds| bounds.size.height);
                let Some(height) = height else {
                    self.anchor = if frames < SETTLE_FRAMES {
                        Anchor::Pending {
                            line,
                            y,
                            frames: frames + 1,
                        }
                    } else {
                        Anchor::Unknown
                    };
                    return self.anchor.settling();
                };
                #[expect(clippy::cast_possible_truncation, reason = "0 から 1 の割合")]
                let within = height * spot.fraction() as f32;
                list.scroll_to(ListOffset {
                    item_ix: spot.block(),
                    offset_in_item: within,
                });
                list.scroll_by(-y);
                self.anchor = Anchor::Sent;
                true
            }
            Anchor::Sent => {
                self.anchor = Anchor::Rest(list.logical_scroll_top());
                false
            }
            Anchor::Rest(_) | Anchor::Unknown => false,
        }
    }

    /// 閉じるとき、カーソルを置く行と、エディタのどこに見せるか。見えている所の上端のブロックに当たる行を上の方に
    /// 見せる。末尾まで送っていたら最後の行を下の方に、先頭なら先頭の行を見せる。開いたときから動かしていない・
    /// 対応が取れない（数えている途中・数えないも）なら `None`（カーソルを動かさない）
    fn seen_line(&self, cx: &App) -> Option<(usize, ScreenPosition)> {
        let list = self.state.read(cx).list_state();
        let top = list.logical_scroll_top();
        match self.anchor {
            Anchor::Pending { .. } | Anchor::Sent => return None,
            Anchor::Rest(rest) if rest == top => return None,
            Anchor::Rest(_) | Anchor::Unknown => {}
        }
        let Blocks::Counted(blocks) = &self.blocks else {
            return None;
        };
        if list.is_scrolled_to_end() == Some(true) {
            return Some((blocks.last_line(), ScreenPosition::Bottom));
        }
        if top == ListOffset::default() {
            return Some((0, ScreenPosition::Top));
        }
        if list.item_count() != blocks.len() {
            return None;
        }
        let height = list.bounds_for_item(top.item_ix)?.size.height;
        let fraction = if height > px(0.) {
            f64::from(top.offset_in_item / height)
        } else {
            0.0
        };
        let line = blocks.line_at(Spot::new(top.item_ix, fraction));
        Some((line, ScreenPosition::Top))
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

    /// テキストが変わった（ファイルを読み直したときなど）。読んだ埋め込みの画像は捨て、行とブロックの対応は数え直す
    /// （前のテキストを数えている途中なら、その結果は受け取らない）
    fn set_text(&mut self, text: Arc<str>, cx: &mut Context<Self>) {
        self.embedded = EmbeddedImages::default();
        self.state.update(cx, |state, cx| state.set_text(&text, cx));
        self.blocks = Self::count_blocks(text, cx);
        self.anchor = Anchor::Unknown;
        self.matches.forget_found();
        // 描いた文字が変わるので、跳ぶ途中はやめる（札の所が古くなる）
        self.jump = None;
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

    /// 数え終えた、行と対応を取ったブロックの数（数えている途中・数えないなら `None`。テストで確かめる）
    #[cfg(test)]
    pub(super) fn counted_blocks(&self) -> Option<usize> {
        match &self.blocks {
            Blocks::Counted(blocks) => Some(blocks.len()),
            Blocks::Counting { .. } | Blocks::Skipped => None,
        }
    }

    /// 今のスクロールの位置（テストで確かめる）
    #[cfg(test)]
    pub(super) fn scroll_top(&self, cx: &App) -> ListOffset {
        self.state.read(cx).list_state().logical_scroll_top()
    }

    /// ブロック `ix` の頭が、一覧の見えている所の上からどれだけ下にあるか（測っていない・上に隠れていれば `None`）と、
    /// 一覧の項目の数（テストで確かめる）
    #[cfg(test)]
    pub(super) fn item_top(&self, ix: usize, cx: &App) -> (Option<Pixels>, usize) {
        let list = self.state.read(cx).list_state();
        let top = list
            .bounds_for_item(ix)
            .map(|bounds| bounds.top() - list.viewport_bounds().top());
        (top, list.item_count())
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

/// OS に開いてもらうリンクなら、その scheme の名前（`http(s)` と `mailto:`）。ほかは `None`
fn outside_scheme(url: &str) -> Option<&'static str> {
    let lower = url.trim_start().to_ascii_lowercase();
    [
        ("http", "http://"),
        ("https", "https://"),
        ("mailto", "mailto:"),
    ]
    .into_iter()
    .find(|(_, head)| lower.starts_with(head))
    .map(|(scheme, _)| scheme)
}

/// プレビューのリンクを押した: `http(s)` と `mailto:` は OS に開いてもらい、ほかは何もしない。ログには scheme の
/// 名前だけを書く（リンクの先は利用者の文字なので書かない。知らない scheme の名前も書かない）
pub(super) fn open_link(url: &str, cx: &mut App) {
    match outside_scheme(url) {
        Some(scheme) => {
            log::debug!("preview.link_opened scheme={scheme}");
            cx.open_url(url);
        }
        None => log::debug!("preview.link_ignored scheme=other"),
    }
}

/// 下に線を引く見出しの段（この段まで。H1・H2）
const UNDERLINED_HEADING: u8 = 2;
/// 見出しの下の線と、次のブロックの間
const HEADING_RULE_GAP: Rems = rems(0.6);

/// プレビューの見出しの太さ: テーマの `title` の太さと太字の太い方（上流の既定のセミボールドや、`title` が
/// セミボールドのテーマでも、本文と見分けやすいよう少なくとも太字にする）
pub(super) fn heading_weight(title: Option<FontWeight>) -> FontWeight {
    title.map_or(FontWeight::BOLD, |title| {
        if title.0 > FontWeight::BOLD.0 {
            title
        } else {
            FontWeight::BOLD
        }
    })
}

/// プレビューの装い。gpui-component が全部の `TextView` に配る既定（テーマの色・表と枠の角の丸み）と同じものに、
/// 見出しの装いを足す: どの段の見出しも、エディタで Markdown の見出しを塗る色付けのキー `title`（色と太さ。テーマに
/// なければ本文の色）で描き、太さは [`heading_weight`]。
/// H1・H2 は下に線を引く（GitHub と同じく、線の色はテーマの枠の色）。大きさと上の間は上流のまま。
///
/// 上流の既定は外から読めない（`TextViewDefaults` の装いは crate の中だけ）ので、gpui-component の
/// `base_text_view_style` と同じ形でここで作る。`.style` を渡すと、入れ物の文字の色に合わせる働きは効かなくなるが、
/// プレビューは自分の地（エディタの地）で描くので要らない
pub(super) fn preview_style(cx: &App) -> TextViewStyle {
    let theme = cx.theme();
    let radius = theme.semantic_tokens().radius.md;
    let table = StyleRefinement::default().rounded(radius);
    let code_block = StyleRefinement::default().rounded(radius);
    let table_head = StyleRefinement::default()
        .bg(theme.table_head)
        .text_color(theme.table_head_foreground);
    let title = theme.highlight_theme.style.syntax.style("title");
    let color = title
        .and_then(|title| title.color)
        .unwrap_or(theme.foreground);
    let rule = theme.border;
    let weight = heading_weight(title.and_then(|title| title.font_weight));
    TextViewStyle::default()
        .with_foreground(theme.foreground)
        .with_muted_foreground(theme.muted_foreground)
        .with_link(theme.link)
        .with_link_hover(theme.link_hover)
        .with_selection(theme.selection)
        .with_code_background(theme.muted)
        .with_border(theme.border)
        .with_code_block(code_block)
        .with_table(table)
        .with_table_head(table_head)
        .with_table_row_hover(theme.table_hover)
        .with_inline_code(HighlightStyle {
            background_color: Some(theme.accent),
            ..HighlightStyle::default()
        })
        .with_dark(theme.is_dark())
        .with_heading(move |level| {
            let heading = StyleRefinement::default()
                .text_color(color)
                .font_weight(weight);
            if level <= UNDERLINED_HEADING {
                // 見出しの下の間（上流の下の余白）のあとに線を引き、線と次のブロックの間を空ける
                heading.border_b_1().border_color(rule).mb(HEADING_RULE_GAP)
            } else {
                heading
            }
        })
}

impl Render for PreviewPane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let width = window.viewport_size().width;
        let side = ((width - READING_WIDTH) / 2.).max(SIDE_MARGIN);
        let folder = self.folder.clone();
        let embedded = self.embedded.clone();
        let highlighter = self.code_highlighter(cx);
        // 開いたときの位置へ、一覧を配置したあと（prepaint）に送る
        let settling = self.anchor.settling().then(|| {
            let pane = cx.entity().downgrade();
            canvas(
                move |_, window, cx| {
                    let again = pane.update(cx, |pane, cx| pane.settle(cx)).unwrap_or(false);
                    if again {
                        window.request_animation_frame();
                    }
                },
                |_, (), _, _| {},
            )
            .absolute()
            .size_0()
        });
        div()
            .relative()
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
                    .style(preview_style(cx))
                    .scrollable(true)
                    .selectable(true)
                    .shared_code_block_highlighter(highlighter)
                    .image_source(move |uri: &SharedUri| {
                        Self::image_source(folder.as_deref(), &embedded, uri)
                    })
                    .on_link_click(|url, _, _, cx| open_link(url, cx))
                    .px(side)
                    .py(VERTICAL_MARGIN),
            )
            .children(settling)
            .children(self.render_jump(window, cx))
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
            (Body::Preview(_), false) => {
                self.close_preview(window, cx);
                // 切り替えで閉じたときは、切り替えた側（`set_preview`）が書く
                if !self.document.language().is_markdown() {
                    log::debug!("preview.closed by=language");
                }
            }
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
        let text = self.text(cx);
        log::debug!("preview.opened bytes={}", text.len());
        let folder = self.preview_folder();
        let columns = ColumnColors::current(&self.config, cx);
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
        self.place_cursor(offset, cx);
        if !self.typing_directly() {
            self.send_to_vim(Event::SelectionChanged, window, cx);
        }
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
        if pane.read(cx).is_jumping() {
            return self.preview_jump_key(&pane, input, cx);
        }
        let leader = crate::registry::leader(&self.config);
        let reaction = pane.update(cx, |pane, _| pane.keys.handle(input, &leader));
        // Event → Effect の行（`preview.handled`）: 打ったキーは trace の行にだけ書く。debug には、スクロール
        // 以外の依頼が返ったときだけ、キーを書かずに依頼を書く（読み進めるキーは打つたびに来る）
        if let Some(key) = crate::logger::shape_at(log::Level::Trace, &input) {
            log::trace!(
                "preview.handled {key} -> {}",
                crate::logger::shape(&reaction)
            );
        }
        let effects = match reaction {
            Reaction::Handled(effects) => effects,
            Reaction::PassThrough => return false,
        };
        if effects
            .iter()
            .any(|effect| !matches!(effect, PreviewEffect::Scroll(_)))
        {
            log::debug!("preview.handled key -> {}", crate::logger::shape(&effects));
        }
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
                // 設定で切っていれば何もしない（テキストの `gs` と同じ）
                PreviewEffect::LabelJump if !self.config.vim.label_jump => {}
                PreviewEffect::LabelJump => {
                    let refused = pane.update(cx, |pane, cx| {
                        let refused = pane.start_jump(cx);
                        cx.notify();
                        refused
                    });
                    if let Some(notice) = refused {
                        self.show_notice(Shown::of(&notice));
                    }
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

    /// プレビューの 2 文字で跳ぶ途中のキー。処理した（ほかに渡さない）なら true
    fn preview_jump_key(
        &mut self,
        pane: &Entity<PreviewPane>,
        input: zz_core::key::KeyInput,
        cx: &mut Context<Self>,
    ) -> bool {
        let reaction = pane.update(cx, |pane, cx| {
            let reaction = pane.jump_key(input, cx);
            cx.notify();
            reaction
        });
        let outcomes = match reaction {
            Reaction::Handled(outcomes) => outcomes,
            Reaction::PassThrough => return false,
        };
        self.clear_notice();
        for outcome in outcomes {
            match outcome {
                JumpOutcome::Redraw => {}
                JumpOutcome::Notify(notice) => self.show_notice(Shown::of(&notice)),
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
            // `TextView` が自分で受けるコピー（中にフォーカスがあるとき）と同じく、前後の空白を落とす
            PreviewClip::Copy => {
                let text = pane.read(cx).selected_text(cx);
                let text = text.trim();
                if !text.is_empty() {
                    cx.write_to_clipboard(ClipboardItem::new_string(text.to_string()));
                    cx.emit(DocumentViewEvent::ClipboardWritten);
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

/// プレビューを閉じうる操作（閉じたときのログの `preview.closed by=`）。言語が変わって閉じたときの `by=language` は、
/// 付帯情報に合わせるとき（[`DocumentView::sync_preview`]）に書く
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PreviewCloser {
    /// 切り替え（ショートカット・`<Leader>m`・パレット・メニュー・`:set nopreview`）
    Toggle,
    /// プレビューのキー（`q`）
    Key,
}

impl PreviewCloser {
    const fn name(self) -> &'static str {
        match self {
            Self::Toggle => "toggle",
            Self::Key => "key",
        }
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
    fn headings_are_at_least_bold() {
        assert_eq!(heading_weight(None), FontWeight::BOLD);
        assert_eq!(heading_weight(Some(FontWeight::SEMIBOLD)), FontWeight::BOLD);
        assert_eq!(heading_weight(Some(FontWeight::BLACK)), FontWeight::BLACK);
    }

    #[test]
    fn only_web_and_mail_links_open_outside() {
        assert_eq!(outside_scheme("https://example.com"), Some("https"));
        assert_eq!(outside_scheme(" HTTP://example.com"), Some("http"));
        assert_eq!(outside_scheme("mailto:someone@example.com"), Some("mailto"));
        assert_eq!(outside_scheme("other.md"), None);
        assert_eq!(outside_scheme("httpx://example.com"), None);
        assert_eq!(outside_scheme("file:///etc/passwd"), None);
        assert_eq!(outside_scheme("javascript:alert(1)"), None);
    }
}
