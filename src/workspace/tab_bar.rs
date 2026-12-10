//! タイトルバー: 左にタブの並び、右端に常に見えるボタンの組。タブの右クリックメニューもここ
//! （項目はコマンドの表 [`crate::registry`] に書き、ここではまとまりの順と区切りだけを決める）。
//! Linux では、タブの並びの左に ≡ ボタンを置き、アプリのメニュー（macOS のメニューバーと同じもの）を出す。
//!
//! タブが多くて収まらないときは、タブの並びだけを横にスクロールする（右端のボタンは隠れない）。
//! 並びの上でマウスのホイールを縦に回すと、選ぶタブを左右に移す（トラックパッドの送りは並びを横に送る）。
//! スクロールの状態は [`TabBarState`] が持ち、[`Workspace`] のほかの所からは触らない。
//! タブの操作そのもの（選ぶ・閉じる・動かす）は `Workspace::send` と `request_close` に頼む。
//!
//! 選んでいないタブの名前をどこまで出すかは、タブバーのスタイル（設定の `window.tab_style`）で決まる。
//! 名前の切り詰め方は Core（[`TabStyle::label`]）が決め、ここは決まった名前を描くだけ（どのタブも 40 桁まで。
//! 長い名前 1 つで、ほかのタブが押し出されないように）。
//! パレットで切り替えたスタイルは [`TabBarState`] が覚える（このウインドウの間だけ。設定ファイルは書き換えない）。
//! 同じファイル名のタブが 2 つ以上あるときは、名前の後ろに、違いが分かる最小の親フォルダを控えめな色で添える
//! （`mod.rs — a`。どこまで添えるかは Core の [`tab_names::distinguishing_parents`]）。切り詰めるのは名前だけで、
//! 添えた親フォルダは切り詰めず、スタイルの幅にも数えない（見分けるためのものなので、短くすると意味がなくなる）。
//! マウスを載せてもタブの幅は変えない（並びが動くと、押そうとしたタブがずれる）。全部の名前はツールチップで読む。
//!
//! 保存していない変更・ピン留め・読み取り専用・機微なタブは、タブの隅の小さな三角で示す（[`corner_marks`]。
//! 名前の横に印を置かないので、幅が変わらない）。ピン留めの三角は押せて、押すとピンを外す。機微なタブは、
//! ツールチップにも、セッション・最近開いたファイル・ログに残さないことを 1 行添える。

use gpui_kit::assets::IconName;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, TitleBar,
    button::{Button, ButtonVariants as _},
    h_flex,
    native_menu::NativeMenu,
    tab::{Tab, TabBar},
    tooltip::Tooltip,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Action, AppContext as _, Context, DispatchPhase, HitboxBehavior, InteractiveElement as _,
    IntoElement, MouseButton, MouseDownEvent, ParentElement as _, Pixels, Point, Render,
    ScrollDelta, ScrollEvent, ScrollHandle, SharedString, StatefulInteractiveElement as _,
    Styled as _, TestSupportExt as _, Window, canvas, div, px,
};
use zz_core::app::tabs::{Pin, TabId, TabsEvent};
use zz_core::app::{tab_names, tab_queries};
use zz_core::config::TabStyle;
use zz_core::message;

use crate::actions::ChooseTabStyle;

use super::tab_slot::TabSlot;
use super::{Open, Workspace};
use crate::i18n::t;
use crate::registry::{self, TabMenuGroup, TabMenuState};
use corner_marks::{CornerMarks, MarkColors};

mod corner_marks;

/// タイトルバーの高さ（タブの高さ 32px と下の線 1px）
pub(super) const TITLE_BAR_HEIGHT: Pixels = px(33.);

/// 左右の矢印で、タブの並びを送る幅
const SCROLL_STEP: Pixels = px(240.);

/// タブの並びの横スクロール
pub(super) struct TabBarState {
    /// 右端の矢印とホイールで送る位置
    scroll: ScrollHandle,
    /// 最後に見える位置まで送ったタブ（選んでいるタブが変わったときだけ送るため）
    revealed: Option<TabId>,
    /// パレットやキーで切り替えたスタイル。切り替えていなければ `None`（設定に従う）。
    /// 設定を読み直しても残す（設定ファイルのスタイルを書き換えたときだけ忘れる）
    style: Option<TabStyle>,
}

impl TabBarState {
    pub(super) fn new() -> Self {
        Self {
            scroll: ScrollHandle::new(),
            revealed: None,
            style: None,
        }
    }

    /// 選んでいるタブが変わっていたら（新しいタブ・設定を開いたときなど）、見える位置まで送る
    fn reveal(&mut self, selected: TabId, index: usize) {
        if self.revealed != Some(selected) {
            self.revealed = Some(selected);
            self.scroll.scroll_to_item(index);
        }
    }

    /// 横に送る（正なら左へ戻る）
    fn scroll_by(&self, step: Pixels) {
        let offset = self.scroll.offset();
        let x = scrolled(offset.x, step, self.scroll.max_offset().x);
        self.scroll.set_offset(Point::new(x, offset.y));
    }

    /// 左右の矢印が押せるか
    fn arrows(&self) -> Arrows {
        arrows(self.scroll.offset().x, self.scroll.max_offset().x)
    }
}

/// 左右の矢印が押せるか（まだ送れる向き）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Arrows {
    left: bool,
    right: bool,
}

/// 送ったあとの位置。位置は 0（左端）から `-max`（右端）までの負の値で、その範囲に収める
fn scrolled(offset: Pixels, step: Pixels, max: Pixels) -> Pixels {
    (offset + step).min(px(0.)).max(-max)
}

/// ホイールで選ぶタブを移す向き
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WheelStep {
    Previous,
    Next,
}

/// タブの並びの上のホイール 1 回で、選ぶタブを移す向き。移さない（並びを横に送る）なら `None`。
///
/// 移すのは、マウスのホイールの目盛り（[`ScrollDelta::Lines`]）で、縦に回したときだけ: 下へ回すと右のタブ、上へ回すと
/// 左のタブ。1 回に何行ぶん回っても 1 つだけ移す。トラックパッドなどの細かい送り（[`ScrollDelta::Pixels`]。指を
/// 離したあとも惰性で続くので、タブが次々に変わってしまう）・横のホイール・Shift を押しながらのホイールは、
/// 今までどおり並びに渡す（横の送りは並びを横に送る）
fn wheel_step(delta: &ScrollDelta, shift: bool) -> Option<WheelStep> {
    let ScrollDelta::Lines(lines) = delta else {
        return None;
    };
    if shift || !lines.y.is_finite() || lines.y == 0. || lines.y.abs() < lines.x.abs() {
        return None;
    }
    // 下へ回すと負（並びを右へ送るのと同じ向き）
    Some(if lines.y < 0. {
        WheelStep::Next
    } else {
        WheelStep::Previous
    })
}

/// 位置から、左右にまだ送れるかを決める（右端は 1px 未満の端数を送れる扱いにしない）
fn arrows(offset: Pixels, max: Pixels) -> Arrows {
    Arrows {
        left: offset < px(0.),
        right: -offset < max - px(1.),
    }
}

impl Workspace {
    /// 今のタブバーのスタイル（切り替えていればその値、いなければ設定の値）
    fn tab_style(&self) -> TabStyle {
        self.tab_bar.style.unwrap_or(self.config.window.tab_style)
    }

    /// タブバーのスタイルを次のものにする（full → flexible → minimal → full。このウインドウの間だけ）
    pub(super) fn cycle_tab_style(&mut self, cx: &mut Context<Self>) {
        self.choose_tab_style(self.tab_style().next(), cx);
    }

    /// タブバーのスタイルを `style` にする（`:tabstyle minimal`。このウインドウの間だけ）
    pub(super) fn choose_tab_style(&mut self, style: TabStyle, cx: &mut Context<Self>) {
        log::debug!("tabs.style_changed style={} by=command", style.name());
        self.tab_bar.style = Some(style);
        self.show_info(&message!("Tab bar style: {}", style.name()), cx);
        cx.notify();
    }

    /// 読み直した設定のスタイルが今の設定と違うなら、切り替えていたスタイルを忘れて設定に従う
    /// （設定ファイルを書き換えたのに何も変わらない、とならないように。ほかの項目だけを変えたときは残す）
    pub(super) fn follow_tab_style(&mut self, reloaded: TabStyle) {
        if reloaded != self.config.window.tab_style {
            if self.tab_style() != reloaded {
                log::debug!("tabs.style_changed style={} by=config", reloaded.name());
            }
            self.tab_bar.style = None;
        }
    }

    /// タブに出す名前（スタイルに合わせて切り詰めたもの。選んでいるタブは全部）
    fn tab_label(&self, id: TabId, slot: &TabSlot, cx: &gpui_kit::App) -> String {
        slot.label(self.tab_style(), id == self.tabs.selected(), cx)
    }

    /// 同じファイル名のタブを見分けるために添える親フォルダ（タブの並びの順。添えないタブは `None`。
    /// 無題のタブと差分のタブには添えない）
    pub(super) fn tab_parents(&self, cx: &gpui_kit::App) -> Vec<Option<String>> {
        let tabs = self.tabs.tabs();
        // 描くたびに呼ばれる。同じ名前のファイルが 1 組もなければ（ふつうはこちら）、パスを写さずに終える
        let mut names = tabs
            .iter()
            .filter_map(|tab| self.slots.get(&tab.id)?.file_name(cx));
        let mut seen = std::collections::HashSet::new();
        if names.all(|name| seen.insert(name)) {
            return vec![None; tabs.len()];
        }
        let tabs = tabs.iter();
        let paths: Vec<_> = tabs.map(|tab| self.slots.get(&tab.id)?.path(cx)).collect();
        let paths: Vec<_> = paths.iter().map(Option::as_deref).collect();
        tab_names::distinguishing_parents(&paths)
    }

    /// タブバーの隅の印の並び（タブごとに、左上・右上・左下・右下の色。描くときと同じ所から引く）
    #[cfg(test)]
    pub(super) fn tab_corner_marks(&self, cx: &gpui_kit::App) -> Vec<[Option<gpui_kit::Hsla>; 4]> {
        let colors = MarkColors::of(cx.theme());
        let tabs = self.tabs.tabs().iter();
        tabs.filter_map(|tab| {
            let marks = self.marks_of(tab, self.slots.get(&tab.id)?, colors, cx);
            Some([
                marks.top_left,
                marks.top_right,
                marks.bottom_left,
                marks.bottom_right,
            ])
        })
        .collect()
    }

    /// タブバーに出ている名前の並び
    #[cfg(test)]
    pub(super) fn tab_labels(&self, cx: &gpui_kit::App) -> Vec<String> {
        let tabs = self.tabs.tabs().iter();
        tabs.filter_map(|tab| Some(self.tab_label(tab.id, self.slots.get(&tab.id)?, cx)))
            .collect()
    }

    /// タイトルバー（左にタブ、右端に常に見えるボタンの組）
    pub(super) fn render_title_bar(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let selected = self.tabs.selected();
        let selected_index = tab_queries::position(self.tabs.tabs(), selected).unwrap_or(0);
        self.tab_bar.reveal(selected, selected_index);
        TitleBar::new()
            // タブの高さ（32px）と下の線（1px）に合わせる
            .h(TITLE_BAR_HEIGHT)
            // タイトルバーの下の線は消し、タブバーの下の線だけを残す。選んでいるタブはその線を
            // 自分の地で覆うので、タブと本文がつながって見える（Zed と同じ）
            .border_b_0()
            // Linux で自分で描く閉じるボタン。失うものがあれば確かめてから閉じる
            .on_close_window(cx.listener(|this, _, window, cx| this.close_window(window, cx)))
            // macOS は OS のメニューバーがあるので置かない
            .when(cfg!(not(target_os = "macos")), |this| {
                this.child(Self::render_app_menu_button(cx))
            })
            .child(
                h_flex()
                    .id("tab-strip")
                    // gpui-component のタイトルバーの中身は縮まないので、元の幅を 0 にして空いた分だけ広げる
                    // （タブ全部の幅で押し広げて、右端のボタンを窓の外に出さないため）
                    .w_0()
                    .flex_grow(1.)
                    .min_w_0()
                    .h_full()
                    .overflow_hidden()
                    .relative()
                    // ホイールで並びが動いたら、左右の矢印の押せる / 押せないを描き直す
                    .on_scroll(cx.listener(|_, _, _, cx| cx.notify()))
                    .child(self.render_tabs(selected_index, cx))
                    .child(Self::wheel_switches_tabs(cx)),
            )
            .child(self.render_tab_tools(cx))
    }

    /// タブの並びの上で回したマウスのホイールで、選ぶタブを左右に移す（[`wheel_step`]）。並びの上に重ねた箱で、
    /// 並びより先に（capture で）受け、移したら並びには渡さない（並びは縦のホイールを横の送りにするので、渡すと
    /// タブも並びも動く）。トラックパッドなどの細かい送りは、今までどおり並びを横に送る
    fn wheel_switches_tabs(cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let workspace = cx.weak_entity();
        canvas(
            |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
            move |_, hitbox, window, _| {
                window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
                    if phase != DispatchPhase::Capture || !hitbox.should_handle_scroll(window) {
                        return;
                    }
                    let Some(step) = wheel_step(&event.delta, event.modifiers.shift) else {
                        return;
                    };
                    let switched = workspace.update(cx, |this, cx| {
                        this.step_tab_by_wheel(step, window, cx);
                    });
                    if switched.is_ok() {
                        cx.stop_propagation();
                    }
                });
            },
        )
        .absolute()
        .size_full()
    }

    /// ホイールで、選ぶタブを 1 つ左右に移す（端では止まる。キーの「次のタブ」と違い、端から反対の端へ回らない）
    fn step_tab_by_wheel(&mut self, step: WheelStep, window: &mut Window, cx: &mut Context<Self>) {
        let tabs = self.tabs.tabs();
        let Some(current) = tab_queries::position(tabs, self.tabs.selected()) else {
            return;
        };
        let target = match step {
            WheelStep::Previous => current.checked_sub(1),
            WheelStep::Next => Some(current + 1).filter(|&next| next < tabs.len()),
        };
        if let Some(target) = target {
            self.send(TabsEvent::SelectIndex(target), window, cx);
        }
    }

    /// タブの並びの左の ≡ ボタン（Linux だけ）。押すと、アプリのメニューを出す
    fn render_app_menu_button(cx: &mut Context<Self>) -> impl IntoElement + use<> {
        div().flex_none().pl_1().child(
            Button::new("app-menu")
                .ghost()
                .xsmall()
                .icon(IconName::Menu)
                .tooltip(t("Menu"))
                .on_click(cx.listener(|this, _, window, cx| this.show_app_menu(window, cx))),
        )
    }

    /// アプリのメニューを、≡ ボタンの下（タイトルバーの左下）に出す（Linux だけ。≡ ボタンと F10）。
    /// 選んだ項目の Action は、出す前にフォーカスのあった所へ送る（キーを押したときと同じ）。
    /// 閉じるとフォーカスはそこへ戻る
    pub(super) fn show_app_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        crate::menu_bar::app_menu(self.recent.paths()).show(
            Point::new(px(4.), TITLE_BAR_HEIGHT),
            window,
            cx,
        );
    }

    /// 右端のボタン: タブの並びを左右に送る・新しいタブ。
    /// ファイルの検索とコマンドパレットはキー（とパレット・メニュー）から開く。
    /// 右端に少し空きを残し、そこを掴んでウインドウを動かせるようにする
    fn render_tab_tools(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let arrows = self.tab_bar.arrows();
        let scroll_button = |id: &'static str,
                             icon: IconName,
                             tooltip: &'static str,
                             enabled: bool,
                             step: Pixels| {
            Button::new(id)
                .ghost()
                .xsmall()
                .icon(icon)
                .tooltip(tooltip)
                .disabled(!enabled)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.tab_bar.scroll_by(step);
                    cx.notify();
                }))
        };
        h_flex()
            .flex_none()
            .h_full()
            .gap_0p5()
            .pl_1()
            .pr(px(14.))
            .border_l_1()
            // タイトルバーの下の線を消したので、タブバーの下の線をここまで延ばす
            .border_b_1()
            .border_color(cx.theme().border)
            .child(scroll_button(
                "tabs-left",
                IconName::ChevronLeft,
                t("Scroll Tabs Left"),
                arrows.left,
                SCROLL_STEP,
            ))
            .child(scroll_button(
                "tabs-right",
                IconName::ChevronRight,
                t("Scroll Tabs Right"),
                arrows.right,
                -SCROLL_STEP,
            ))
            .child(
                Button::new("new-tab")
                    .ghost()
                    .xsmall()
                    .icon(IconName::Plus)
                    .tooltip(t("New Tab"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.open(Open::Untitled, window, cx);
                    })),
            )
    }

    fn render_tabs(&self, selected_index: usize, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let mark_colors = MarkColors::of(theme);
        let drop_target = theme.drop_target;
        let parents = self.tab_parents(cx);
        let tabs = self
            .tabs
            .tabs()
            .iter()
            .enumerate()
            .filter_map(|(index, tab)| {
                let slot = self.slots.get(&tab.id)?;
                // 同じ名前のタブを見分ける親フォルダ（名前の後ろに控えめな色で）
                let parent = parents
                    .get(index)
                    .cloned()
                    .flatten()
                    .map(|parent| div().text_color(muted).child(format!("— {parent}")));
                let id = tab.id;
                let title = slot.title(cx);
                let label = self.tab_label(id, slot, cx);
                let shortened = label != title;
                let marks = self.marks_of(tab, slot, mark_colors, cx);
                // ドラッグして別のタブの上に落とすと、その位置へ動かす
                let dragged = DraggedTab {
                    id,
                    label: title.clone(),
                };
                // タブの文字は本文より小さくして、上下に余裕を持たせる。
                // 名前の外の余白（4px）は、閉じるボタンのある側だけに付ける。ほかの端は、隅の印の箱との間に
                // タブが空ける 4px が代わりになる（[`Self::with_unpin_or_close`]）
                let item = Tab::new()
                    .child(
                        h_flex()
                            .gap(px(6.))
                            .map(|this| match tab.pin {
                                Pin::Pinned => this,
                                Pin::Unpinned => this.pr_1(),
                            })
                            .text_size(px(12.5))
                            .child(label)
                            .children(parent),
                    )
                    // 右クリックでそのタブを選び、選んだタブを描いてから、タブの操作のメニューを出す。
                    // macOS と Windows のメニュー（OS のメニュー）は、出ている間は画面を描かず、選んだ
                    // 項目の Action を、最後に描いた画面の中のフォーカスへ送る。選び直したタブを描く前に
                    // 出すと、フォーカスが画面に見つからず、Action が `Workspace` に届かない
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                            cx.stop_propagation();
                            this.send(TabsEvent::Select(id), window, cx);
                            let position = event.position;
                            cx.on_next_frame(window, move |this, window, cx| {
                                this.show_tab_menu(position, window, cx);
                            });
                        }),
                    )
                    // ホイール（中ボタン）のクリックで閉じる（ピン留めしたタブは閉じない）
                    .on_mouse_down(
                        MouseButton::Middle,
                        cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                            cx.stop_propagation();
                            this.request_close(id, window, cx);
                        }),
                    )
                    .on_drag(dragged, |dragged, _, _, cx| cx.new(|_| dragged.clone()))
                    .drag_over::<DraggedTab>(move |style, _, _, _| style.bg(drop_target))
                    .on_drop(cx.listener(move |this, dragged: &DraggedTab, window, cx| {
                        this.send(
                            TabsEvent::Move {
                                id: dragged.id,
                                to: index,
                            },
                            window,
                            cx,
                        );
                    }));
                // 名前を切り詰めたファイルでないタブ（無題のタブ・差分）は、ツールチップで全部の名前を出す
                let full_name = slot
                    .path(cx)
                    .map(|path| crate::paths::abbreviate_home(&path))
                    .or_else(|| shortened.then_some(title));
                let sensitive = self.is_sensitive_tab(id, cx);
                let item = with_tooltip(item, tooltip_text(full_name, sensitive));
                Some(Self::with_unpin_or_close(item, id, tab.pin, marks, cx))
            });
        // タブは中くらいの大きさ（高さ 32px）にして、タイトルバーの上端から下端まで埋める。
        // 上に隙間を残さない（ウインドウを掴むのは右端の空き）
        TabBar::new("tabs")
            // 並びの枠の幅に収め、はみ出したタブはタブバーの中で横にスクロールさせる
            // （収めないと、タブバーがタブ全部の幅になって外側で切れるだけになり、端のタブまで送れない）
            .w_full()
            .min_w_0()
            // タイトルバーの高さいっぱいに広げ、タブを下端にそろえる。
            // タブバーのほうが低いと、タブバーの下の線とタイトルバーの下端で線が 2 本に見える
            .h_full()
            .items_end()
            .children(tabs)
            .selected_index(selected_index)
            .track_scroll(&self.tab_bar.scroll)
            .on_click(cx.listener(|this, index: &usize, window, cx| {
                this.send(TabsEvent::SelectIndex(*index), window, cx);
            }))
    }

    /// ピン留めしたタブには閉じるボタンを出さず、左上の隅の三角（[`CornerMarks`]）を押せるようにする。押すと、
    /// そのタブのピンを外す（選んでいるタブは変えない）。
    ///
    /// どのタブも、左右の端に隅の印の箱（幅 0）を置く。印がなくても置くので、タブの幅は印で変わらない
    fn with_unpin_or_close(
        item: Tab,
        id: TabId,
        pin: Pin,
        marks: CornerMarks,
        cx: &mut Context<Self>,
    ) -> Tab {
        let number = id.get().try_into().unwrap_or(u64::MAX);
        match pin {
            Pin::Pinned => item
                .prefix(
                    marks.start_edge().child(
                        div()
                            .id(("unpin", number))
                            .absolute()
                            .top_0()
                            .left_0()
                            .size(corner_marks::HIT_SIZE)
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.send(TabsEvent::TogglePin(id), window, cx);
                            }))
                            .test_support(),
                    ),
                )
                .suffix(marks.end_edge()),
            Pin::Unpinned => item.prefix(marks.start_edge()).suffix(
                h_flex()
                    .child(
                        Button::new(("close", number))
                            .ghost()
                            .xsmall()
                            .icon(IconName::X)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.request_close(id, window, cx);
                            })),
                    )
                    .child(marks.end_edge()),
            ),
        }
    }

    /// タブを右クリックしたときのメニュー（選んでいるタブが対象）
    fn show_tab_menu(&self, position: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let clicked = Clicked {
            pinned: tab_queries::pin_of(self.tabs.tabs(), self.tabs.selected()) == Pin::Pinned,
            has_path: self.selected_path(cx).is_some(),
        };
        native_menu(tab_menu(clicked, self.tab_style())).show(position, window, cx);
    }
}

/// 右クリックしたタブの様子（メニューの項目の見せ方を決める）
#[derive(Debug, Clone, Copy)]
struct Clicked {
    pinned: bool,
    has_path: bool,
}

/// タブの右クリックメニューの項目。メニュー（`NativeMenu`）は中を読めないので、並びをデータにしてテストで確かめる
enum MenuEntry {
    Item {
        label: &'static str,
        action: Box<dyn Action>,
        look: Look,
    },
    /// 入れ子のメニュー（タブバーのスタイル）
    Submenu {
        label: &'static str,
        entries: Vec<MenuEntry>,
    },
    Separator,
}

/// 並びを OS のメニューにする
fn native_menu(entries: Vec<MenuEntry>) -> NativeMenu {
    entries
        .into_iter()
        .fold(NativeMenu::new(), |menu, entry| match entry {
            MenuEntry::Item {
                label,
                action,
                look,
            } => match look {
                Look::Plain => menu.menu(label, action),
                Look::Checked => menu.menu_with_check(label, true, action),
                Look::Disabled => menu.menu_with_disabled(label, true, action),
            },
            MenuEntry::Submenu { label, entries } => menu.submenu(label, native_menu(entries)),
            MenuEntry::Separator => menu.separator(),
        })
}

/// 項目の見せ方
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Look {
    Plain,
    /// 印を付ける
    Checked,
    /// 選べない
    Disabled,
}

impl Clicked {
    fn look(self, state: TabMenuState) -> Look {
        match state {
            TabMenuState::CheckedWhenPinned if self.pinned => Look::Checked,
            TabMenuState::DisabledWhenPinned if self.pinned => Look::Disabled,
            TabMenuState::DisabledWithoutPath if !self.has_path => Look::Disabled,
            _ => Look::Plain,
        }
    }
}

/// タブの右クリックメニューの並び: まとまり（ピン留め・閉じる・ファイル）の順に、間に区切りを入れ、
/// まとまりの中はコマンドの表の順。終わりに、タブバーのスタイル（今の `style` に印）の入れ子のメニュー
fn tab_menu(clicked: Clicked, style: TabStyle) -> Vec<MenuEntry> {
    let commands = registry::commands();
    let mut entries = Vec::new();
    for group in [TabMenuGroup::Pin, TabMenuGroup::Close, TabMenuGroup::File] {
        if !entries.is_empty() {
            entries.push(MenuEntry::Separator);
        }
        entries.extend(commands.iter().filter_map(|command| {
            let place = command
                .tab_menu
                .as_ref()
                .filter(|place| place.group == group)?;
            Some(MenuEntry::Item {
                label: t(place.label),
                action: command.action.boxed_clone(),
                look: clicked.look(place.state),
            })
        }));
    }
    entries.push(MenuEntry::Separator);
    entries.push(MenuEntry::Submenu {
        label: t(zz_core::text!("Tab Bar Style")),
        entries: style_menu(style),
    });
    entries
}

/// タブバーのスタイルを選ぶ項目（名前は設定の値と同じ。今のスタイルに印）
fn style_menu(current: TabStyle) -> Vec<MenuEntry> {
    [
        (TabStyle::Full, zz_core::text!("Full")),
        (TabStyle::Flexible, zz_core::text!("Flexible")),
        (TabStyle::Minimal, zz_core::text!("Minimal")),
    ]
    .into_iter()
    .map(|(style, label)| MenuEntry::Item {
        label: t(label),
        action: Box::new(ChooseTabStyle { style }),
        look: if style == current {
            Look::Checked
        } else {
            Look::Plain
        },
    })
    .collect()
}

impl Workspace {
    /// タブの隅の印（保存していない変更・ピン留め・読み取り専用・機微なタブ。機微は、機微な文書のタブにも
    /// 機微な差分のタブにも: [`Workspace::is_sensitive_tab`]）
    fn marks_of(
        &self,
        tab: &zz_core::app::tabs::Tab,
        slot: &TabSlot,
        colors: MarkColors,
        cx: &gpui_kit::App,
    ) -> CornerMarks {
        CornerMarks::of(
            slot.has_unsaved_changes(cx),
            tab.pin,
            slot.is_read_only(cx),
            self.is_sensitive_tab(tab.id, cx),
            colors,
        )
    }
}

/// タブのツールチップの文: 全部の名前（ファイルならフルパス。ホームフォルダの下は `~/…`。名前がそのまま出ている
/// ファイルでないタブは `None`）と、機微なタブなら、その下に残さないことの 1 行
fn tooltip_text(full_name: Option<String>, sensitive: bool) -> Option<String> {
    let note = sensitive.then(|| t("Not kept in the session, recent files, or logs"));
    match (full_name, note) {
        (Some(full_name), Some(note)) => Some(format!("{full_name}\n{note}")),
        (Some(full_name), None) => Some(full_name),
        (None, note) => note.map(str::to_string),
    }
}

/// マウスを載せると、[`tooltip_text`] の文を出す（文がなければ出さない）
fn with_tooltip(tab: Tab, text: Option<String>) -> Tab {
    let Some(text) = text else {
        return tab;
    };
    let text = SharedString::from(text);
    tab.tooltip(move |window, cx| Tooltip::new(text.clone()).build(window, cx))
}

/// ドラッグしているタブ（ドラッグ中はこれを描いて見せる）
#[derive(Clone)]
struct DraggedTab {
    id: TabId,
    label: String,
}

impl Render for DraggedTab {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        div()
            .px_3()
            .py_1()
            .text_sm()
            .bg(theme.tab_active)
            .border_1()
            .border_color(theme.border)
            .rounded_md()
            .shadow_md()
            .child(self.label.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 右クリックしたタブの様子の 4 通り（ピン留め・ファイルの有無）
    fn every_clicked() -> [Clicked; 4] {
        [(false, true), (true, true), (false, false), (true, false)]
            .map(|(pinned, has_path)| Clicked { pinned, has_path })
    }

    /// 項目の見せ方は、表に書いた見せ方と右クリックしたタブ（ピン留め・ファイルの有無）で決まる
    #[test]
    fn looks_follow_the_clicked_tab() {
        use Look::{Checked, Disabled, Plain};
        let states = [
            TabMenuState::Plain,
            TabMenuState::CheckedWhenPinned,
            TabMenuState::DisabledWhenPinned,
            TabMenuState::DisabledWithoutPath,
        ];
        let looks = every_clicked().map(|clicked| states.map(|state| clicked.look(state)));
        assert_eq!(
            looks,
            [
                [Plain, Plain, Plain, Plain],
                [Plain, Checked, Disabled, Plain],
                [Plain, Plain, Plain, Disabled],
                [Plain, Checked, Disabled, Disabled],
            ]
        );
    }

    /// コマンドの表でタブのメニューに置くとしたものは、どのタブでもちょうど 1 回出る。区切りは項目の間だけで、
    /// 同じ名前の項目が 2 つない（まとまりを足したのに [`tab_menu`] に並べ忘れる・まとまりが空になると見つかる）
    #[test]
    fn every_command_for_the_tab_menu_is_placed_once_between_separators() {
        let mut placed: Vec<&str> = registry::commands()
            .iter()
            .filter(|command| command.tab_menu.is_some())
            .map(|command| command.action.name())
            .collect();
        placed.sort_unstable();
        for clicked in every_clicked() {
            let entries = tab_menu(clicked, TabStyle::Full);
            let mut shown: Vec<&str> = Vec::new();
            let mut labels = std::collections::BTreeSet::new();
            for entry in &entries {
                if let MenuEntry::Item { label, action, .. } = entry {
                    shown.push(action.name());
                    assert!(labels.insert(*label), "{label} が 2 つある");
                }
            }
            shown.sort_unstable();
            assert_eq!(shown, placed, "{clicked:?}");
            let separators: Vec<bool> = entries
                .iter()
                .map(|entry| matches!(entry, MenuEntry::Separator))
                .collect();
            assert!(
                separators.first() != Some(&true)
                    && separators.last() != Some(&true)
                    && !separators.windows(2).any(|pair| pair[0] && pair[1]),
                "{clicked:?}: {separators:?}"
            );
        }
    }

    /// どのタブのメニューでも、閉じるのまとまりの終わりで閉じたタブを戻せる（戻すものがなければ、選んだときに
    /// そう知らせる）
    #[test]
    fn the_tab_menu_reopens_a_closed_tab() {
        for clicked in every_clicked() {
            let close_group: Vec<(&str, &str, Look)> = tab_menu(clicked, TabStyle::Full)
                .iter()
                .skip_while(|entry| !matches!(entry, MenuEntry::Separator))
                .skip(1)
                .take_while(|entry| !matches!(entry, MenuEntry::Separator))
                .filter_map(|entry| match entry {
                    MenuEntry::Item {
                        label,
                        action,
                        look,
                    } => Some((*label, action.name(), *look)),
                    MenuEntry::Submenu { .. } | MenuEntry::Separator => None,
                })
                .collect();
            assert_eq!(
                close_group.last(),
                Some(&(
                    "Reopen Closed Tab",
                    crate::actions::ReopenClosedTab.name(),
                    Look::Plain
                )),
                "{clicked:?}: {close_group:?}"
            );
        }
    }

    /// どのタブのメニューでも、終わりにタブバーのスタイルの入れ子のメニューがあり、3 つのスタイルを選べる
    /// （今のスタイルに印）
    #[test]
    fn the_tab_menu_ends_with_the_tab_bar_styles() {
        for style in [TabStyle::Full, TabStyle::Flexible, TabStyle::Minimal] {
            for clicked in every_clicked() {
                let entries = tab_menu(clicked, style);
                let submenu = match entries.last() {
                    Some(MenuEntry::Submenu { label, entries }) => Some((*label, entries)),
                    _ => None,
                };
                let (label, entries) = submenu.expect("the last entry is a submenu");
                assert_eq!(label, "Tab Bar Style");
                let choices: Vec<Option<(&str, Option<TabStyle>, Look)>> = entries
                    .iter()
                    .map(|entry| match entry {
                        MenuEntry::Item {
                            label,
                            action,
                            look,
                        } => Some((
                            *label,
                            action
                                .as_any()
                                .downcast_ref::<ChooseTabStyle>()
                                .map(|action| action.style),
                            *look,
                        )),
                        MenuEntry::Submenu { .. } | MenuEntry::Separator => None,
                    })
                    .collect();
                let look = |choice| {
                    if choice == style {
                        Look::Checked
                    } else {
                        Look::Plain
                    }
                };
                assert_eq!(
                    choices,
                    [
                        Some(("Full", Some(TabStyle::Full), look(TabStyle::Full))),
                        Some((
                            "Flexible",
                            Some(TabStyle::Flexible),
                            look(TabStyle::Flexible)
                        )),
                        Some(("Minimal", Some(TabStyle::Minimal), look(TabStyle::Minimal))),
                    ],
                    "{clicked:?}"
                );
            }
        }
    }

    #[test]
    fn scrolling_stays_between_both_ends() {
        // 左端からは左へ戻れない
        assert_eq!(scrolled(px(0.), px(240.), px(500.)), px(0.));
        assert_eq!(scrolled(px(0.), px(-240.), px(500.)), px(-240.));
        // 右端（-max）で止まる
        assert_eq!(scrolled(px(-400.), px(-240.), px(500.)), px(-500.));
        assert_eq!(scrolled(px(-100.), px(240.), px(500.)), px(0.));
    }

    #[test]
    fn only_vertical_wheel_notches_switch_tabs() {
        let lines = |x, y| ScrollDelta::Lines(gpui_kit::point(x, y));
        assert_eq!(wheel_step(&lines(0., -1.), false), Some(WheelStep::Next));
        assert_eq!(wheel_step(&lines(0., 3.), false), Some(WheelStep::Previous));
        // 斜めでも縦が勝てば縦
        assert_eq!(wheel_step(&lines(0.5, -1.), false), Some(WheelStep::Next));
        // 横のホイール・Shift・動かない・トラックパッドは並びを送る
        assert_eq!(wheel_step(&lines(-1., 0.), false), None);
        assert_eq!(wheel_step(&lines(-2., 1.), false), None);
        assert_eq!(wheel_step(&lines(0., -1.), true), None);
        assert_eq!(wheel_step(&lines(0., 0.), false), None);
        assert_eq!(wheel_step(&lines(0., f32::NAN), false), None);
        let pixels = ScrollDelta::Pixels(gpui_kit::point(px(0.), px(-30.)));
        assert_eq!(wheel_step(&pixels, false), None);
    }

    #[test]
    fn tabs_that_fit_do_not_scroll() {
        assert_eq!(scrolled(px(0.), px(-240.), px(0.)), px(0.));
        assert_eq!(
            arrows(px(0.), px(0.)),
            Arrows {
                left: false,
                right: false
            }
        );
    }

    #[test]
    fn arrows_follow_the_position() {
        let at = |offset: f32| arrows(px(offset), px(500.));
        assert_eq!(
            at(0.),
            Arrows {
                left: false,
                right: true
            }
        );
        assert_eq!(
            at(-240.),
            Arrows {
                left: true,
                right: true
            }
        );
        assert_eq!(
            at(-500.),
            Arrows {
                left: true,
                right: false
            }
        );
        // 端数が残っているだけなら、右へは送れない扱い
        assert_eq!(
            at(-499.5),
            Arrows {
                left: true,
                right: false
            }
        );
    }

    /// 機微なタブのツールチップは、全部の名前の下に、残さないことの 1 行を添える（名前を出さないタブは、その
    /// 1 行だけ）。機微でないタブは今までどおり
    #[test]
    fn a_sensitive_tab_adds_a_line_to_its_tooltip() {
        let note = "Not kept in the session, recent files, or logs";
        let path = || Some("~/w/sample.zzsecret".to_string());
        assert_eq!(tooltip_text(path(), false), path());
        assert_eq!(
            tooltip_text(path(), true),
            Some(format!("~/w/sample.zzsecret\n{note}"))
        );
        assert_eq!(tooltip_text(None, false), None);
        assert_eq!(tooltip_text(None, true).as_deref(), Some(note));
    }
}
