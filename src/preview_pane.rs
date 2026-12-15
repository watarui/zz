//! Markdown のプレビュー（[`PreviewPane`]）。文書の画面とテキストのタブが共に使う。
//!
//! テキストを `TextView` で描き、キー（[`zz_core::app::preview`]）で読み進める。持ち主（タブの画面）は、テキストの
//! 写しを渡して作り、キー・クリップボードの操作・検索バーをここへ回し、返った依頼（[`PreviewEffect`]・
//! [`PreviewFindEffect`]）を当てる。プレビューの間はテキストを変えない（Core の付帯情報が、読み取り専用のタブと
//! 同じく止める）。
//!
//! - 画像: ファイルのフォルダからの相対パスと、絶対パスのローカルの画像だけ描く。`http(s)` の画像は読み込まない
//!   （開いただけで外へ通信しないため）
//! - リンク: `http(s)` と `mailto:` は OS に開いてもらう。ほか（相対パスの `.md` など）は何もしない
//! - コードブロック: 書いた言語（```` ```rust ````）を zz の言語に当て、エディタと同じ色を付ける
//!   （[`highlight::code_block_highlighter`]）。色付けを差し込めるのは gpui-base の `TextView` だけなので、
//!   gpui-component の包みでなくそちらで描く
//! - 見ていた所を保つ: 開くときは、カーソルの行のブロックを、エディタでその行が見えていた高さに見せる。閉じるときは、
//!   プレビューで見えている所の上端のブロックに当たる行（[`PreviewPane::seen_line`]）へ、持ち主がカーソルを置く
//!   （末尾まで送っていたら最後の行、先頭なら先頭の行。開いたときから動かしていなければカーソルは動かさない）。
//!   行とブロックの対応は Core の [`BlockLines`] で、解析が大きさの 2 乗になりうるので裏で数える（スパン
//!   `preview.blocks`）。開いたときの位置へ送るのは届いてから。届く前に閉じた・テキストが [`MAX_COUNTED_BYTES`] を
//!   超えて数えないときは、対応が分からないのでカーソルを動かさない
//! - 検索: いつもの検索バーで、描いた文字を探す（[`find`]）

mod find;

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};

use data_url::DataUrl;
use gpui_kit::base::{TextView, TextViewStyle};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::highlighter::HighlightTheme;
use gpui_kit::component::text::TextViewState;
use gpui_kit::{
    App, AppContext as _, ClipboardItem, Context, Entity, FontWeight, HighlightStyle, Image,
    ImageFormat, ImageSource, InteractiveElement as _, IntoElement, ListOffset, ParentElement,
    Pixels, Rems, Render, Resource, ScrollEvent, SharedUri, StyleRefinement, Styled, Task, Window,
    canvas, div, px, rems,
};
use zz_core::app::preview::blocks::{BlockLines, MAX_COUNTED_BYTES, Spot};
use zz_core::app::preview::location::{ImageLocation, locate_image, outside_scheme};
use zz_core::app::preview::{PreviewEffect, PreviewKeys, Scroll, Step};
use zz_core::i18n::Message;
use zz_core::key::{KeyInput, Reaction};
use zz_core::syntax::Languages;
use zz_core::vim::ScreenPosition;
use zz_core::vim::keymap::Leader;

use crate::highlight::editor_background;
use crate::highlight::{self, CodeBlockHighlighter, ColumnColors};
use find::PreviewMatches;
pub use find::{PreviewFindEffect, run_find, watch_rendered};

/// 読みやすい本文の幅。これより広いときは、左右の余白を広げて真ん中に置く
const READING_WIDTH: Pixels = px(820.);
/// 左右の余白の最小
const SIDE_MARGIN: Pixels = px(24.);
/// 上下の余白（本文の頭と終わりが、タブバーとステータスバーに付かないように）
const VERTICAL_MARGIN: Pixels = px(16.);
/// 開いたときの位置へ送るのに、ブロックを読んで測り終えるのを待つ描画の数の上限（大きいテキストは裏で読む）
const SETTLE_FRAMES: u32 = 600;

/// 本文の場所に出す Markdown のプレビュー
pub struct PreviewPane {
    state: Entity<TextViewState>,
    keys: PreviewKeys,
    /// 相対パスの画像を探すフォルダ（ファイルのあるフォルダ。無題のタブなら `None`）
    folder: Option<Arc<Path>>,
    /// CSV / TSV のコードブロックの列の色（エディタと同じ。配色が変わったら持ち主が入れ直す: [`PreviewPane::sync`]）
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
    /// 送ったあとの位置か、送るのをあきらめたとき（ブロックの数が合わない・待ちきれなかった）の位置。ここから
    /// 動いていなければ、閉じてもカーソルを動かさない
    Rest(ListOffset),
    /// 開いたときの位置を覚えていない（テキストが変わった・対応を数えない）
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
    pub fn new(
        text: Arc<str>,
        folder: Option<Arc<Path>>,
        columns: ColumnColors,
        cursor: (usize, Pixels),
        cx: &mut Context<Self>,
    ) -> Self {
        let state = cx.new(|cx| TextViewState::markdown(&text, cx));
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
                // ブロックがない・上流のブロックと数が合わなければ、対応が取れないのであきらめる（今の位置から
                // 動かさずに閉じたら、カーソルを動かさない）
                let spot = blocks
                    .spot_of(line)
                    .filter(|_| count == 0 || count == blocks.len());
                let Some(spot) = spot else {
                    self.anchor = Anchor::Rest(list.logical_scroll_top());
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
                        Anchor::Rest(list.logical_scroll_top())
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
    pub fn seen_line(&self, cx: &App) -> Option<(usize, ScreenPosition)> {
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
    pub fn set_text(&mut self, text: Arc<str>, cx: &mut Context<Self>) {
        self.embedded = EmbeddedImages::default();
        self.state.update(cx, |state, cx| state.set_text(&text, cx));
        self.blocks = Self::count_blocks(text, cx);
        self.anchor = Anchor::Unknown;
        self.matches.forget_found();
    }

    /// プレビューの中で選んでいる文字（選んでいなければ空）
    pub fn selected_text(&self, cx: &App) -> String {
        self.state.read(cx).selected_text()
    }

    /// プレビューの中のテキストをすべて選ぶ
    pub fn select_all(&self, cx: &mut App) {
        self.state.update(cx, TextViewState::select_all);
    }

    /// プレビューの中で選んでいる文字を、OS のクリップボードに写す。`TextView` が自分で受けるコピー（中にフォーカスが
    /// あるとき）と同じく、前後の空白を落とす。選んでいなければ何もしない
    pub fn copy_selection(this: &Entity<Self>, cx: &mut App) {
        let text = this.read(cx).selected_text(cx);
        let text = text.trim();
        if !text.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(text.to_string()));
        }
    }

    /// 持ち主の付帯情報と配色に合わせる: 相対パスの画像を探すフォルダ（名前を付けて保存したら変わる）と、コード
    /// ブロックの列の色（配色が変わったら変わる。変わったときだけ描き直す）
    pub fn sync(
        &mut self,
        folder: Option<Arc<Path>>,
        columns: ColumnColors,
        cx: &mut Context<Self>,
    ) {
        if self.columns != columns {
            self.columns = columns;
            cx.notify();
        }
        self.folder = folder;
    }

    /// マウスで選んで、プレビューの中にフォーカスがあるか
    pub fn focused(&self, window: &Window, cx: &App) -> bool {
        self.state.read(cx).focus_handle().is_focused(window)
    }

    /// プレビューのキーの状態（`g` を待っているか。写し）
    pub const fn keys(&self) -> PreviewKeys {
        self.keys
    }

    /// 動かす
    pub fn scroll(&self, scroll: Scroll, window: &Window, cx: &App) {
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

    /// 画像の在りか（どこから読むかは Core の [`locate_image`] が決める）。埋め込みの画像（`data:`）は中身を読む
    /// （読んだものは `embedded` に覚えておく）。ネットの画像・探さない相対パス・読めない埋め込みの画像は、読めない
    /// 在りかにする
    fn image_source(
        folder: Option<&Path>,
        embedded: &EmbeddedImages,
        shared: &SharedUri,
    ) -> ImageSource {
        let nowhere = || ImageSource::Resource(Resource::Path(Arc::from(Path::new(""))));
        match locate_image(shared.as_ref(), folder) {
            Some(ImageLocation::Path(path)) => {
                ImageSource::Resource(Resource::Path(Arc::from(path)))
            }
            Some(ImageLocation::Embedded) => embedded
                .get(shared)
                .map_or_else(nowhere, ImageSource::Image),
            Some(ImageLocation::Web) | None => nowhere(),
        }
    }

    /// プレビューの中のフォーカス（マウスで文字を選ぶと移る所。テストで移す）
    #[cfg(test)]
    pub(crate) fn inner_focus_handle(&self, cx: &App) -> gpui_kit::FocusHandle {
        self.state.read(cx).focus_handle().clone()
    }

    /// 数え終えた、行と対応を取ったブロックの数（数えている途中・数えないなら `None`。テストで確かめる）
    #[cfg(test)]
    pub(crate) fn counted_blocks(&self) -> Option<usize> {
        match &self.blocks {
            Blocks::Counted(blocks) => Some(blocks.len()),
            Blocks::Counting { .. } | Blocks::Skipped => None,
        }
    }

    /// 今のスクロールの位置（テストで確かめる）
    #[cfg(test)]
    pub(crate) fn scroll_top(&self, cx: &App) -> ListOffset {
        self.state.read(cx).list_state().logical_scroll_top()
    }

    /// ブロック `ix` の頭が、一覧の見えている所の上からどれだけ下にあるか（測っていない・上に隠れていれば `None`）と、
    /// 一覧の項目の数（テストで確かめる）
    #[cfg(test)]
    pub(crate) fn item_top(&self, ix: usize, cx: &App) -> (Option<Pixels>, usize) {
        let list = self.state.read(cx).list_state();
        let top = list
            .bounds_for_item(ix)
            .map(|bounds| bounds.top() - list.viewport_bounds().top());
        (top, list.item_count())
    }

    /// 覚えている埋め込みの画像の数
    #[cfg(test)]
    pub(crate) fn remembered_images(&self) -> usize {
        self.embedded
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .len()
    }

    /// 最後に作ったコードブロックの色付け（まだ描いていなければ `None`）
    #[cfg(test)]
    pub(crate) fn made_code_highlighter(&self) -> Option<Arc<CodeBlockHighlighter>> {
        self.code_colors
            .as_ref()
            .map(|made| made.highlighter.clone())
    }
}

/// 埋め込みの画像（`data:image/png;base64,…`）。画像でない・読めなければ `None`
fn embedded_image(uri: &str) -> Option<Arc<Image>> {
    let data = DataUrl::process(uri.trim_start()).ok()?;
    let mime = data.mime_type();
    let format = ImageFormat::from_mime_type(&format!("{}/{}", mime.type_, mime.subtype))?;
    let (bytes, _) = data.decode_to_vec().ok()?;
    Some(Arc::new(Image::from_bytes(format, bytes)))
}

/// プレビューのリンクを押した: `http(s)` と `mailto:` は OS に開いてもらい、ほかは何もしない。ログには scheme の
/// 名前だけを書く（リンクの先は利用者の文字なので書かない。知らない scheme の名前も書かない）
pub fn open_link(url: &str, cx: &mut App) {
    match outside_scheme(url) {
        Some(scheme) => {
            log::debug!("preview.link_opened scheme={scheme}");
            cx.open_url(url);
        }
        None => log::debug!("preview.link_ignored scheme=other"),
    }
}

/// プレビューの間に「次の同じ語を選ぶ」を選んだときの知らせ: 下に隠した本文の選択は動かさず、テキストに戻る道を
/// 案内する。`q` でタブが閉じる使い捨てのタブ（`disposable`。キーの一覧）では、切り替えのコマンドを案内する
pub fn find_in_text_notice(disposable: bool) -> Message {
    if disposable {
        Message::new("Find works in the text: use Toggle Markdown Preview to leave the preview")
    } else {
        Message::new("Find works in the text: press q to leave the preview")
    }
}

/// プレビューのキー `input` を受ける（`leader` はテキストと同じ `<Leader>` の設定）。受けたら、持ち主が当てる依頼を
/// 返す。受けなければ `None`（アプリのショートカットに任せる）。
///
/// Event → Effect の行（`preview.handled`）: 打ったキーは trace の行にだけ書く。debug には、スクロール以外の依頼が
/// 返ったときだけ、キーを書かずに依頼を書く（読み進めるキーは打つたびに来る）
pub fn press_key(
    pane: &Entity<PreviewPane>,
    input: KeyInput,
    leader: &Leader,
    cx: &mut App,
) -> Option<Vec<PreviewEffect>> {
    let reaction = pane.update(cx, |pane, _| pane.keys.handle(input, leader));
    if let Some(key) = crate::logger::shape_at(log::Level::Trace, &input) {
        log::trace!(
            "preview.handled {key} -> {}",
            crate::logger::shape(&reaction)
        );
    }
    let effects = match reaction {
        Reaction::Handled(effects) => effects,
        Reaction::PassThrough => return None,
    };
    if effects
        .iter()
        .any(|effect| !matches!(effect, PreviewEffect::Scroll(_)))
    {
        log::debug!("preview.handled key -> {}", crate::logger::shape(&effects));
    }
    Some(effects)
}

/// 本文の場所の上に重ねるプレビュー（`pane`）。下に描いた本文へのマウスを遮る。落とされたファイルは `dropped` に
/// 渡す（遮ると、ウインドウの受け口まで届かないため）
pub fn overlay(
    pane: &Entity<PreviewPane>,
    dropped: impl Fn(Vec<std::path::PathBuf>, &mut App) + 'static,
) -> gpui_kit::Div {
    div()
        .absolute()
        .inset_0()
        .occlude()
        .on_drop(move |paths: &gpui_kit::ExternalPaths, _, cx| {
            dropped(paths.paths().to_vec(), cx);
        })
        .child(pane.clone())
}

/// 下に線を引く見出しの段（この段まで。H1・H2）
const UNDERLINED_HEADING: u8 = 2;
/// 見出しの下の線と、次のブロックの間
const HEADING_RULE_GAP: Rems = rems(0.6);

/// プレビューの見出しの太さ: テーマの `title` の太さと太字の太い方（上流の既定のセミボールドや、`title` が
/// セミボールドのテーマでも、本文と見分けやすいよう少なくとも太字にする）
pub fn heading_weight(title: Option<FontWeight>) -> FontWeight {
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
pub fn preview_style(cx: &App) -> TextViewStyle {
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
    }
}

/// プレビューを閉じうる操作（閉じたときのログの `preview.closed by=`）。言語が変わって閉じたときの `by=language` は、
/// 持ち主が付帯情報に合わせるときに書く
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreviewCloser {
    /// 切り替え（ショートカット・`<Leader>m`・パレット・メニュー・`:set nopreview`）
    Toggle,
    /// プレビューのキー（`q`）
    Key,
}

impl PreviewCloser {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Toggle => "toggle",
            Self::Key => "key",
        }
    }
}

/// プレビューに当てるクリップボードの操作
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreviewClip {
    Copy,
    SelectAll,
    /// 切り取り・貼り付け（プレビューではテキストを変えないので、元に戻すや `:s` と同じく止めて知らせる）
    Refuse,
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    /// 覚え書きのない画像の在りか
    fn image_source(folder: Option<&Path>, uri: &'static str) -> ImageSource {
        PreviewPane::image_source(folder, &EmbeddedImages::default(), &SharedUri::from(uri))
    }

    /// Core が決めた在りかを、GPUI の画像の在りかにする: ファイルはそのパス、ネットの画像と探さない相対パスは
    /// 読めない在りか（空のパス）。どこから探すかの判断は Core（`app::preview::location`）のテストで確かめている
    #[test]
    fn image_locations_become_image_sources() {
        let folder = Path::new("/docs");
        let path = |source: ImageSource| match source {
            ImageSource::Resource(Resource::Path(path)) => Some(path.to_path_buf()),
            _ => None,
        };
        assert_eq!(
            path(image_source(Some(folder), "my%20pics/a.png")),
            Some(PathBuf::from("/docs/my pics/a.png"))
        );
        assert_eq!(
            path(image_source(Some(folder), "https://example.com/a.png")),
            Some(PathBuf::new())
        );
        assert_eq!(path(image_source(None, "a.png")), Some(PathBuf::new()));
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
}
