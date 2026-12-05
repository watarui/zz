//! 差分ビューア（タブの 1 つ）。
//!
//! 状態は `zz-core` の [`Diff`]。差分は読み取り専用の文書の画面（[`DocumentView::listing`]）に入れて見せるので、
//! カーソル・選択・コピー・Vim の移動・検索・ステータスバーがふつうのタブと同じに使える。
//! ここは上のバー（比べる向き・並べ方・変更箇所だけ・折り返し）と、画面の組み立てを持つ:
//! 上下なら画面 1 つ、左右なら 2 つを並べてスクロールをそろえる。
//! 並べ方などを切り替えたら、差分を作り直して画面ごと入れ替える。

use std::sync::Arc;

use crate::i18n::t;
use gpui_kit::assets::IconName;
use gpui_kit::component::{
    ActiveTheme, Disableable as _, Selectable as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex, v_flex,
};
use gpui_kit::{
    AnyElement, AppContext as _, Context, Entity, EventEmitter, InteractiveElement as _,
    IntoElement, ParentElement, Pixels, Render, Styled, Subscription, Window, div, px,
};
use zz_core::app::diff::{Diff, Direction, Layout, Listings, Scope};
use zz_core::app::document::Override;
use zz_core::config::AppConfig;
use zz_core::vim::TabRequest;

use crate::document_view::{DocumentView, ViewEvent};
use crate::host::Host;

#[cfg(test)]
mod ui_tests;

gpui_kit::actions!(
    zz,
    [
        /// 差分の並べ方（上下 / 左右）を切り替える
        ToggleDiffLayout,
        /// 差分を変更箇所だけにするか全行にするかを切り替える
        ToggleDiffScope,
    ]
);

/// 差分ビューアのキーの文脈
pub const CONTEXT: &str = "DiffView";

/// 差分ビューアから Workspace へ（中の画面の Vim からの頼みを中継する）
pub enum DiffEvent {
    /// `:q` などでタブを閉じたい
    CloseRequested,
    /// `:ls` `:bn` `:e` `:wa` `:qa` など、タブの並びへの頼み
    Tabs(TabRequest),
}

/// 差分を見せている画面
enum Panes {
    Unified(Entity<DocumentView>),
    Split {
        left: Entity<DocumentView>,
        right: Entity<DocumentView>,
    },
}

impl Panes {
    /// フォーカスを置く画面（左右なら左）
    fn first(&self) -> &Entity<DocumentView> {
        match self {
            Self::Unified(view) | Self::Split { left: view, .. } => view,
        }
    }
}

pub struct DiffView {
    diff: Diff,
    config: AppConfig,
    /// 一覧の画面に渡す外界（一覧は保存しないが、画面の作りは文書と同じ）
    host: Arc<dyn Host>,
    panes: Panes,
    /// 画面からの知らせと、左右のスクロールの連動（画面を入れ替えるたびに付け直す）
    subscriptions: Vec<Subscription>,
    /// 左右それぞれの、反映を待っているスクロール位置
    awaited: [Option<Awaited>; 2],
    /// 左右に並べているとき、最後にフォーカスがあった側（その側のステータスバーを出す）
    active: Half,
    /// 上下に並べているときの折り返し。ボタンで選ぶまでは設定に従う。
    /// 一覧は切り替えるたびに作り直すので、選んだものはここに覚えておき、作り直した一覧に当てる
    wrap: Override,
}

impl EventEmitter<DiffEvent> for DiffView {}

impl DiffView {
    pub fn new(
        diff: Diff,
        config: AppConfig,
        host: Arc<dyn Host>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let wrap = Override::FollowConfig;
        let (panes, subscriptions) = build(&diff, &config, &host, wrap, window, cx);
        Self {
            diff,
            config,
            host,
            panes,
            subscriptions,
            awaited: [None; 2],
            active: Half::Left,
            wrap,
        }
    }

    pub fn title(&self) -> String {
        self.diff.title()
    }

    pub fn activate(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.panes
            .first()
            .update(cx, |view, cx| view.activate(window, cx));
    }

    /// 比べている差分（ウインドウの画面を出さないテストで確かめる）
    #[cfg(test)]
    pub fn diff(&self) -> &Diff {
        &self.diff
    }

    /// 一覧を見せている画面（ウインドウの画面を出さないテストで確かめる）
    #[cfg(test)]
    pub fn listing_views(&self) -> Vec<Entity<DocumentView>> {
        self.views()
    }

    /// 一覧を見せている画面（上下なら 1 つ、左右なら左・右の順）
    fn views(&self) -> Vec<Entity<DocumentView>> {
        match &self.panes {
            Panes::Unified(view) => vec![view.clone()],
            Panes::Split { left, right } => vec![left.clone(), right.clone()],
        }
    }

    /// 設定が変わった
    pub fn set_config(&mut self, config: AppConfig, window: &mut Window, cx: &mut Context<Self>) {
        self.config = config;
        for view in self.views() {
            let config = self.config.clone();
            view.update(cx, |view, cx| view.set_config(config, window, cx));
        }
    }

    /// 差分を作り直したあと、画面を入れ替える
    fn rebuild(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (panes, subscriptions) =
            build(&self.diff, &self.config, &self.host, self.wrap, window, cx);
        self.panes = panes;
        self.subscriptions = subscriptions;
        self.awaited = [None; 2];
        self.active = Half::Left;
        self.activate(window, cx);
        cx.notify();
    }

    fn toggle_layout(&mut self, _: &ToggleDiffLayout, window: &mut Window, cx: &mut Context<Self>) {
        {
            let _span = crate::telemetry::span("diff.build");
            self.diff.toggle_layout();
        }
        self.rebuild(window, cx);
    }

    fn toggle_scope(&mut self, _: &ToggleDiffScope, window: &mut Window, cx: &mut Context<Self>) {
        {
            let _span = crate::telemetry::span("diff.build");
            self.diff.toggle_scope();
        }
        self.rebuild(window, cx);
    }

    /// 比べる向きを逆にする（名前の並びはそのままで、矢印が逆を向く）
    fn reverse(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        {
            let _span = crate::telemetry::span("diff.build");
            self.diff.reverse();
        }
        self.rebuild(window, cx);
    }

    /// 折り返しを切り替える（上下に並べているときだけ。左右では行の高さをそろえるために折り返さない）
    fn toggle_wrap(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Panes::Unified(view) = &self.panes {
            let wrap = !view.read(cx).wraps();
            self.wrap = if wrap { Override::On } else { Override::Off };
            view.update(cx, |view, cx| view.set_wrap(wrap, window, cx));
            cx.notify();
        }
    }

    /// 並べ方（上下 / 左右）を選ぶボタン。今の並べ方のものは選ばれた見た目にする
    fn layout_button(
        &self,
        id: &'static str,
        icon: IconName,
        tooltip: &'static str,
        layout: Layout,
        cx: &mut Context<Self>,
    ) -> Button {
        Button::new(id)
            .ghost()
            .xsmall()
            .icon(icon)
            .tooltip(tooltip)
            .selected(self.diff.layout() == layout)
            .on_click(cx.listener(move |this, _, window, cx| {
                if this.diff.layout() != layout {
                    this.toggle_layout(&ToggleDiffLayout, window, cx);
                }
            }))
    }

    fn render_toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let counts = self.diff.counts();
        let summary = if self.diff.is_identical() {
            t("No differences").to_string()
        } else {
            format!("+{} −{}", counts.added, counts.removed)
        };
        let (arrow, hint) = match self.diff.direction() {
            Direction::LeftToRight => (
                IconName::ArrowRight,
                t("The left side is the original. Click to swap sides"),
            ),
            Direction::RightToLeft => (
                IconName::ArrowLeft,
                t("The right side is the original. Click to swap sides"),
            ),
        };
        let name = |title: &str| {
            div()
                .flex_shrink(1.)
                .min_w_0()
                .truncate()
                .child(title.to_string())
        };
        let wrapped = match &self.panes {
            Panes::Unified(view) => Some(view.read(cx).wraps()),
            Panes::Split { .. } => None,
        };
        h_flex()
            .flex_none()
            .px_2()
            .py_1()
            .gap_2()
            .border_b_1()
            .border_color(theme.border)
            .bg(theme.tab_bar)
            .text_size(px(12.5))
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    .text_color(theme.muted_foreground)
                    .child(name(&self.diff.left().title))
                    .child(
                        Button::new("diff-reverse")
                            .ghost()
                            .xsmall()
                            .icon(arrow)
                            .tooltip(hint)
                            .on_click(cx.listener(|this, _, window, cx| this.reverse(window, cx))),
                    )
                    .child(name(&self.diff.right().title)),
            )
            .child(div().text_color(theme.muted_foreground).child(summary))
            .child(
                Button::new("diff-wrap")
                    .ghost()
                    .xsmall()
                    .icon(IconName::TextWrap)
                    .tooltip(t("Wrap Lines (Unified Only)"))
                    .selected(wrapped == Some(true))
                    .disabled(wrapped.is_none())
                    .on_click(cx.listener(|this, _, window, cx| this.toggle_wrap(window, cx))),
            )
            .child(self.layout_button(
                "diff-unified",
                IconName::Rows2,
                t("Unified View"),
                Layout::Unified,
                cx,
            ))
            .child(self.layout_button(
                "diff-split",
                IconName::Columns2,
                t("Split View"),
                Layout::Split,
                cx,
            ))
            .child(
                Button::new("diff-scope")
                    .ghost()
                    .xsmall()
                    .icon(IconName::ListFilter)
                    .tooltip(t("Show Changes Only"))
                    .selected(self.diff.scope() == Scope::Changes)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.toggle_scope(&ToggleDiffScope, window, cx);
                    })),
            )
    }
}

/// 差分から画面を作る。上下なら選んである折り返し（`wrap`）を当て、左右なら折り返しを止めて、
/// スクロールを連動させる
fn build(
    diff: &Diff,
    config: &AppConfig,
    host: &Arc<dyn Host>,
    wrap: Override,
    window: &mut Window,
    cx: &mut Context<DiffView>,
) -> (Panes, Vec<Subscription>) {
    let mut listing_view = |listing: &zz_core::app::diff::Listing, cx: &mut Context<DiffView>| {
        let (config, host) = (config.clone(), host.clone());
        cx.new(|cx| DocumentView::listing(config, host, listing, window, cx))
    };
    // 一覧は保存せず、`:` はパレットにしないので、残りの知らせ（書き出し・パレット）は来ても捨てる
    let relay = |view: &Entity<DocumentView>, cx: &mut Context<DiffView>| {
        cx.subscribe(view, |_, _, event: &ViewEvent, cx| match event {
            ViewEvent::CloseRequested => cx.emit(DiffEvent::CloseRequested),
            ViewEvent::Tabs(request) => cx.emit(DiffEvent::Tabs(request.clone())),
            ViewEvent::PersistRequested | ViewEvent::ExPalette(_) => {}
        })
    };
    let listings = {
        let _span = crate::telemetry::span("diff.listings");
        diff.listings(crate::i18n::language())
    };
    match listings {
        Listings::Unified(listing) => {
            let view = listing_view(&listing, cx);
            // 選んでいなければ、一覧の画面が設定に従う（設定を読み直したら合わせる）
            if wrap != Override::FollowConfig {
                let wrap = wrap.resolve(config.editor.soft_wrap);
                view.update(cx, |view, cx| view.set_wrap(wrap, window, cx));
            }
            let subscriptions = vec![relay(&view, cx)];
            (Panes::Unified(view), subscriptions)
        }
        Listings::Split { left, right } => {
            let left = listing_view(&left, cx);
            let right = listing_view(&right, cx);
            // ステータスバーは左右で 1 本にして、フォーカスのある側のものを下に出す
            for view in [&left, &right] {
                view.update(cx, |view, cx| {
                    view.set_wrap(false, window, cx);
                    view.host_status_bar(cx);
                });
            }
            let subscriptions = vec![
                relay(&left, cx),
                relay(&right, cx),
                // モードやカーソルの位置が変わったら、ステータスバーを描き直す
                cx.observe(&left, |_, _, cx| cx.notify()),
                cx.observe(&right, |_, _, cx| cx.notify()),
                follow_scroll(Half::Left, &left, cx),
                follow_scroll(Half::Right, &right, cx),
            ];
            (Panes::Split { left, right }, subscriptions)
        }
    }
}

/// 左右のどちらか
#[derive(Clone, Copy)]
enum Half {
    Left,
    Right,
}

impl Half {
    fn index(self) -> usize {
        match self {
            Self::Left => 0,
            Self::Right => 1,
        }
    }

    fn other(self) -> Self {
        match self {
            Self::Left => Self::Right,
            Self::Right => Self::Left,
        }
    }
}

/// 相手に設定したスクロール位置が反映されるのを待っている状態
#[derive(Clone, Copy)]
struct Awaited {
    /// 設定した位置
    target: Pixels,
    /// 設定する前の位置（反映されるまで、読むとこれが返る）
    before: Pixels,
}

/// `half` の画面がスクロールしたら、相手も同じ位置にする（左右は同じ行数なので行がそろう）
fn follow_scroll(
    half: Half,
    view: &Entity<DocumentView>,
    cx: &mut Context<DiffView>,
) -> Subscription {
    let editor = view.read(cx).editor().clone();
    cx.observe(&editor, move |this, _, cx| this.scrolled(half, cx))
}

impl DiffView {
    /// `half` の画面の状態が変わった。自分でスクロールしたのなら、相手を同じ位置にする。
    ///
    /// エディタコンポーネントのスクロール位置の設定は次の描画で反映され、それまでは読むと前の位置が返る。
    /// 相手に設定した直後の「変わった」という知らせで前の位置を書き戻すと、互いに追いかけ合って
    /// 止まらなくなるので、設定した位置が反映されるまでの知らせは無視する
    fn scrolled(&mut self, half: Half, cx: &mut Context<Self>) {
        let Panes::Split { left, right } = &self.panes else {
            return;
        };
        let (source, target) = match half {
            Half::Left => (left, right),
            Half::Right => (right, left),
        };
        let y = source.read(cx).editor().read(cx).scroll_offset().y;
        if let Some(awaited) = self.awaited[half.index()] {
            if y == awaited.target {
                self.awaited[half.index()] = None;
                return;
            }
            if y == awaited.before {
                return;
            }
            // 待っている間に自分でスクロールした
            self.awaited[half.index()] = None;
        }
        let target = target.read(cx).editor().clone();
        let current = target.read(cx).scroll_offset();
        if current.y == y {
            return;
        }
        self.awaited[half.other().index()] = Some(Awaited {
            target: y,
            before: current.y,
        });
        target.update(cx, |target, cx| {
            let mut next = current;
            next.y = y;
            target.set_scroll_offset(next, cx);
        });
    }
}

impl Render for DiffView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let border = cx.theme().border;
        // 左右に並べているときのステータスバー: フォーカスのある側（なければ最後にあった側）のもの
        let status_bar = match &self.panes {
            Panes::Unified(_) => None,
            Panes::Split { left, right } => {
                if right.read(cx).is_active(window, cx) {
                    self.active = Half::Right;
                } else if left.read(cx).is_active(window, cx) {
                    self.active = Half::Left;
                }
                let view = match self.active {
                    Half::Left => left,
                    Half::Right => right,
                };
                Some(view.update(cx, |view, cx| view.render_status_bar(cx).into_any_element()))
            }
        };
        let body: AnyElement = match &self.panes {
            Panes::Unified(view) => view.clone().into_any_element(),
            Panes::Split { left, right } => h_flex()
                .size_full()
                .items_stretch()
                // 左右それぞれの中を、画面を出さないテストで探せるように名前を付ける
                .child(div().id("diff-left").flex_1().min_w_0().child(left.clone()))
                .child(
                    div()
                        .id("diff-right")
                        .flex_1()
                        .min_w_0()
                        .border_l_1()
                        .border_color(border)
                        .child(right.clone()),
                )
                .into_any_element(),
        };
        v_flex()
            .key_context(CONTEXT)
            .size_full()
            .on_action(cx.listener(Self::toggle_layout))
            .on_action(cx.listener(Self::toggle_scope))
            .child(self.render_toolbar(cx))
            .child(div().flex_1().min_h_0().child(body))
            .children(status_bar)
    }
}
