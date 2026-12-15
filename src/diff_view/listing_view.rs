//! 一覧の画面（`ListingView`）: 差分の一覧を見せる画面を、文書の画面（`DocumentView`）かテキストのタブ（`TextTab`）の
//! どちらかで持つ。差分のタブが一覧の画面に頼むこと（行の情報・今の行・行へ動く・フォーカス・スクロール・折り返し・
//! ステータスバーを任せる・閉じる依頼を受ける）は、ここのメソッドにまとめる。
//!
//! どちらで作るかは、差分のタブを作るときに設定 `[editor] text_pane` で決める（[`ListingKind`]。途中では替えない）。

use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, IntoElement as _, Subscription, Window,
};
use zz_core::app::diff::{LineInfo, Listing};
use zz_core::config::AppConfig;
use zz_core::pattern::Direction;

use super::{DiffEvent, DiffView};
use crate::document_view::{DocumentView, DocumentViewEvent, Shown};
use crate::host::Host;
use crate::text_pane::PaneEvent;
use crate::text_tab::{TextTab, TextTabEvent};

/// 一覧の画面をどちらで作るか（差分のタブを作るときに決める）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ListingKind {
    /// 文書の画面（上流のエディタコンポーネント）
    Document,
    /// テキストのタブ（本文の画面）
    Text,
}

impl ListingKind {
    /// 設定 `[editor] text_pane` から
    pub(super) const fn of(config: &AppConfig) -> Self {
        if config.editor.text_pane {
            Self::Text
        } else {
            Self::Document
        }
    }
}

/// 一覧の画面
#[derive(Clone)]
pub(crate) enum ListingView {
    Document(Entity<DocumentView>),
    Text(Entity<TextTab>),
}

impl ListingView {
    /// 一覧 `listing` を見せる画面を、`kind` で作る（折り返すかは `wrap`。作るときに渡す）
    pub(super) fn new(
        kind: ListingKind,
        config: AppConfig,
        host: Arc<dyn Host>,
        listing: Listing,
        wrap: bool,
        window: &mut Window,
        cx: &mut Context<DiffView>,
    ) -> Self {
        match kind {
            ListingKind::Document => Self::Document(
                cx.new(|cx| DocumentView::diff_listing(config, host, listing, wrap, window, cx)),
            ),
            ListingKind::Text => Self::Text(
                cx.new(|cx| TextTab::diff_listing(config, host, listing, wrap, window, cx)),
            ),
        }
    }

    /// 選ばれた: フォーカスを置く
    pub(super) fn on_selected(&self, window: &mut Window, cx: &mut App) {
        match self {
            Self::Document(view) => view.update(cx, |view, cx| view.on_selected(window, cx)),
            Self::Text(tab) => tab.update(cx, |tab, cx| tab.on_selected(window, cx)),
        }
    }

    /// ほかのタブを選んで離れた: Visual モードなら抜ける
    pub(super) fn on_left(&self, window: &mut Window, cx: &mut App) {
        match self {
            Self::Document(view) => view.update(cx, |view, cx| view.on_left(window, cx)),
            Self::Text(tab) => tab.update(cx, |tab, cx| tab.on_left(window, cx)),
        }
    }

    /// ウインドウからの知らせを、ステータスバーに出す
    pub(super) fn post_notice(&self, shown: Shown, cx: &mut App) {
        match self {
            Self::Document(view) => view.update(cx, |view, cx| view.post_notice(shown, cx)),
            Self::Text(tab) => {
                let (text, severity) = (shown.text().to_string(), shown.severity());
                tab.update(cx, |tab, cx| tab.post_notice(text, severity, cx));
            }
        }
    }

    /// 入力欄（検索バーなど）のどれかが、フォーカスを持って変換中か
    pub(super) fn is_composing(&self, window: &Window, cx: &App) -> bool {
        match self {
            Self::Document(view) => view.read(cx).is_composing(window, cx),
            Self::Text(tab) => tab.read(cx).is_composing(window, cx),
        }
    }

    /// 設定が変わった
    pub(super) fn set_config(&self, config: AppConfig, window: &mut Window, cx: &mut App) {
        match self {
            Self::Document(view) => view.update(cx, |view, cx| view.set_config(config, window, cx)),
            Self::Text(tab) => tab.update(cx, |tab, cx| tab.set_config(config, window, cx)),
        }
    }

    /// 折り返しているか
    pub(super) fn soft_wraps(&self, cx: &App) -> bool {
        match self {
            Self::Document(view) => view.read(cx).soft_wraps(),
            Self::Text(tab) => tab.read(cx).soft_wraps(),
        }
    }

    /// 折り返しを決める
    pub(super) fn set_soft_wrap(&self, wrap: bool, window: &mut Window, cx: &mut App) {
        match self {
            Self::Document(view) => {
                view.update(cx, |view, cx| view.set_soft_wrap(wrap, window, cx));
            }
            Self::Text(tab) => tab.update(cx, |tab, cx| tab.set_soft_wrap(wrap, window, cx)),
        }
    }

    /// 一覧の行の情報
    pub(super) fn listing_lines(&self, cx: &App) -> Option<Rc<[LineInfo]>> {
        match self {
            Self::Document(view) => view.read(cx).listing_lines(),
            Self::Text(tab) => tab.read(cx).listing_lines(),
        }
    }

    /// カーソルのある行（0 始まり）
    pub(super) fn cursor_row(&self, cx: &App) -> usize {
        match self {
            Self::Document(view) => view.read(cx).cursor_row(cx),
            Self::Text(tab) => tab.read(cx).cursor_row(cx),
        }
    }

    /// `row` 行目の先頭にカーソルを置き、上下に 3 段を空けて見せる
    pub(super) fn go_to_row(&self, row: usize, window: &mut Window, cx: &mut App) {
        match self {
            Self::Document(view) => view.update(cx, |view, cx| view.go_to_row(row, window, cx)),
            Self::Text(tab) => tab.update(cx, |tab, cx| tab.go_to_row(row, window, cx)),
        }
    }

    /// 次 / 前の変更の始まりへ
    pub(super) fn jump_to_change(&self, direction: Direction, window: &mut Window, cx: &mut App) {
        match self {
            Self::Document(view) => {
                view.update(cx, |view, cx| view.jump_to_change(direction, window, cx));
            }
            Self::Text(tab) => tab.update(cx, |tab, cx| tab.jump_to_change(direction, window, cx)),
        }
    }

    /// フォーカスがあるか
    pub(super) fn has_focus(&self, window: &Window, cx: &App) -> bool {
        match self {
            Self::Document(view) => view.read(cx).has_focus(window, cx),
            Self::Text(tab) => tab.read(cx).has_focus(window, cx),
        }
    }

    /// 左右に並べた一覧の片方にする: ステータスバーは差分のタブに任せる（2 つの一覧で 1 本にする）。カーソルは
    /// フォーカスのある側にだけ描く（文書の画面は、もとからフォーカスのない間は描かない）
    pub(super) fn place_in_split(&self, cx: &mut App) {
        match self {
            Self::Document(view) => view.update(cx, DocumentView::delegate_status_bar),
            Self::Text(tab) => tab.update(cx, TextTab::place_in_split),
        }
    }

    /// 任された（[`Self::place_in_split`]）ステータスバー
    pub(super) fn render_status_bar(&self, window: &Window, cx: &mut App) -> AnyElement {
        match self {
            Self::Document(view) => view.update(cx, |view, cx| {
                view.render_status_bar(window, cx).into_any_element()
            }),
            Self::Text(tab) => {
                tab.update(cx, |tab, cx| tab.render_status_bar(cx).into_any_element())
            }
        }
    }

    /// 描く要素
    pub(super) fn element(&self) -> AnyElement {
        match self {
            Self::Document(view) => view.clone().into_any_element(),
            Self::Text(tab) => tab.clone().into_any_element(),
        }
    }

    /// 画面からの頼みを差分のタブの頼みにして中継する。一覧は保存せず、`:` はパレットにせず、表にもせず（落とした
    /// ファイルはウインドウの受け口に届く）、変更箇所の帯も持たないので、残りの知らせ（書き出し・パレット・表に
    /// 落としたファイル・帯の印を押した）は来ても捨てる。差分の一覧には捨てる変更がないので、閉じる頼みはどれも
    /// 閉じる
    pub(super) fn relay(&self, cx: &mut Context<DiffView>) -> Subscription {
        match self {
            Self::Document(view) => {
                cx.subscribe(view, |_, _, event: &DocumentViewEvent, cx| match event {
                    DocumentViewEvent::CloseRequested
                    | DocumentViewEvent::DiscardRequested
                    | DocumentViewEvent::CloseWithNotice(_) => {
                        cx.emit(DiffEvent::CloseRequested);
                    }
                    DocumentViewEvent::Tabs(request) => cx.emit(DiffEvent::Tabs(request.clone())),
                    DocumentViewEvent::PersistRequested
                    | DocumentViewEvent::ExPalette(_)
                    | DocumentViewEvent::FilesDropped(_)
                    | DocumentViewEvent::CompareAt { .. } => {}
                })
            }
            Self::Text(tab) => cx.subscribe(tab, |_, _, event: &TextTabEvent, cx| match event {
                TextTabEvent::CloseRequested
                | TextTabEvent::DiscardRequested
                | TextTabEvent::CloseWithNotice(_) => cx.emit(DiffEvent::CloseRequested),
                TextTabEvent::Tabs(request) => cx.emit(DiffEvent::Tabs(request.clone())),
                // 一覧には変更箇所の印の帯がないので、印を押したことは来ない。`:` はパレットにせず、一覧の Vim が
                // 打った文字を持つ（ステータスバーに出す）
                TextTabEvent::PersistRequested
                | TextTabEvent::FilesDropped(_)
                | TextTabEvent::ExPalette(_)
                | TextTabEvent::CompareAt { .. } => {}
            }),
        }
    }

    /// 画面が変わったら（モードやカーソルの位置）、差分のタブを描き直す（任されたステータスバー）
    pub(super) fn observe(&self, cx: &mut Context<DiffView>) -> Subscription {
        match self {
            Self::Document(view) => cx.observe(view, |_, _, cx| cx.notify()),
            Self::Text(tab) => cx.observe(tab, |_, _, cx| cx.notify()),
        }
    }

    /// スクロールしたら `scrolled` を呼ぶ。文書の画面はエディタコンポーネントが変わったとき（スクロール位置を読んで
    /// 確かめる）、テキストのタブは本文の画面がいちばん上の行が変わったと知らせたとき
    pub(super) fn watch_scroll(
        &self,
        scrolled: impl Fn(&mut DiffView, &mut Context<DiffView>) + 'static,
        cx: &mut Context<DiffView>,
    ) -> Subscription {
        match self {
            Self::Document(view) => {
                let editor = view.read(cx).editor().clone();
                cx.observe(&editor, move |this, _, cx| scrolled(this, cx))
            }
            Self::Text(tab) => {
                let pane = tab.read(cx).pane().clone();
                cx.subscribe(&pane, move |this, _, event: &PaneEvent, cx| {
                    if *event == PaneEvent::Scrolled {
                        scrolled(this, cx);
                    }
                })
            }
        }
    }
}
