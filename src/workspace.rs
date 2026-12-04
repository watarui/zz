//! 1 つのウインドウ（タイトルバーのタブと、選んでいるタブの画面）。
//!
//! タブの並びは `zz-core` の状態機械（[`Tabs`]）。ここは返った依頼（[`TabsCommand`]）を解釈して、
//! タブごとの画面（[`Pane`]: 文書の [`DocumentView`] か、差分の [`DiffView`]）を出し入れする。
//!
//! タブの並びとスクラッチパッドは、変わってから少し待って `session.json` に書き出す（[`crate::session`]）。
//! 終了するとき・ウインドウを閉じるときにも書き出すので、終了の確認はしない。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::component::{
    ActiveTheme, Disableable as _, Icon, Sizable as _, TitleBar,
    button::{Button, ButtonVariants as _},
    command::{Command, CommandItem, CommandState},
    h_flex,
    kbd::Kbd,
    native_menu::NativeMenu,
    tab::{Tab, TabBar},
    tooltip::Tooltip,
    v_flex, window_border,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Action, AnyElement, App, AppContext, ClipboardItem, Context, Entity, ExternalPaths,
    Focusable as _, InteractiveElement as _, IntoElement, MouseButton, MouseDownEvent,
    ParentElement, PathPromptOptions, Pixels, Point, PromptLevel, Render, ScrollHandle,
    SharedString, StatefulInteractiveElement as _, Styled, Subscription, Task, Window, div, px,
};
use zz_core::app::diff::{self, Diff};
use zz_core::app::document::{CloseCheck, Document, Location, Loss};
use zz_core::app::recent::Recent;
use zz_core::app::tabs::{CloseMode, DocumentId, Pin, Tabs, TabsCommand, TabsEvent};
use zz_core::config::AppConfig;
use zz_core::encoding::DecodedDocument;
use zz_core::vim::TabRequest;

use crate::diff_view::{DiffEvent, DiffView};
use crate::document_view::{DocumentView, ViewEvent};
use crate::i18n::{t, tf};
use crate::palette::{self, Compare};
use crate::pane::Pane;

mod ex_palette;
mod pickers;
use crate::session::{self, SavedTab, Session};

/// 変わってから書き出すまでの待ち時間（続けて変わる間は書き出さない）
const PERSIST_DELAY: Duration = Duration::from_millis(500);

/// 設定ファイルが変わったかを見る間隔
const CONFIG_POLL: Duration = Duration::from_secs(1);

gpui_kit::actions!(
    zz,
    [
        NewTab,
        CloseTab,
        NextTab,
        PreviousTab,
        TogglePin,
        Save,
        SaveAs,
        OpenFile,
        /// コマンドパレットを開く / 閉じる
        TogglePalette,
        /// ファイルの検索（開いているタブ・最近使ったファイル・同じフォルダ）を開く / 閉じる
        ToggleFileFinder,
        /// テーマの選択を開く / 閉じる
        SelectTheme,
        /// 終了する（開いているものはセッションに書き出してから）
        Quit,
        /// 設定ファイルをタブで開く（なければひな形を作る）
        OpenSettings,
        /// ログファイルをタブで開く（開く前に、処理時間の集計を書き足す）
        OpenLog,
        /// 保存されているファイルと比べる
        CompareWithSaved,
        /// 最後のコミット（git の HEAD）と比べる
        CompareWithHead,
        /// クリップボードと比べる
        CompareWithClipboard,
        /// 選んだファイルと比べる
        CompareWithFile,
        /// Vim の操作を ON / OFF にする（すべてのタブ。設定ファイルは書き換えない）
        ToggleVim,
        /// 選んでいるタブ以外（ピン留めしたものを除く）を閉じる
        CloseOtherTabs,
        /// 選んでいるタブより右（ピン留めしたものを除く）を閉じる
        CloseTabsToRight,
        /// 選んでいるタブのファイルのパスをクリップボードに入れる
        CopyPath,
        /// 選んでいるタブのファイルを Finder（ファイルマネージャ）で見せる
        RevealInFileManager,
        SelectTab1,
        SelectTab2,
        SelectTab3,
        SelectTab4,
        SelectTab5,
        SelectTab6,
        SelectTab7,
        SelectTab8,
        SelectLastTab,
    ]
);

/// 最近使ったファイルを開く（メニューの項目ごとにパスを持つ）
#[derive(Debug, Clone, PartialEq, gpui_kit::Action)]
#[action(namespace = zz, no_json)]
pub struct OpenRecent {
    pub path: PathBuf,
}

pub struct Workspace {
    config: AppConfig,
    tabs: Tabs,
    views: HashMap<DocumentId, Pane>,
    subscriptions: HashMap<DocumentId, Vec<Subscription>>,
    /// 最後に作った ID（同じ ID を作らないように）
    last_id: u128,
    /// 書き出しを待っている処理
    persisting: Option<Task<()>>,
    /// 開いているコマンドパレット
    palette: Option<Palette>,
    /// タブの並びの横スクロール（右端の矢印で送る）
    tab_scroll: ScrollHandle,
    /// 最後に見える位置まで送ったタブ（描くときに比べるので、描画中に書き換えられる Cell）
    revealed_tab: std::cell::Cell<Option<DocumentId>>,
    /// 最近使ったファイル（パレットから開き直す）
    recent: Recent,
    _lifecycle: [Subscription; 5],
    /// 設定ファイルが変わったら読み直す処理
    _watching_config: Task<()>,
}

/// 開くもの
pub enum Open {
    Scratch,
    File(PathBuf, DecodedDocument),
    /// 保存しておいたタブ
    Restored {
        document: Document,
        text: String,
        cursor: usize,
    },
}

impl Workspace {
    /// 保存しておいたセッションがあれば戻し、なければ空のスクラッチパッドで始める。
    /// `problems` は選んでいるタブのステータスバーに出す
    pub fn new(
        config: AppConfig,
        saved: Option<Session>,
        problems: &[String],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (tabs, opens) = restore(saved);
        let weak = cx.entity().downgrade();
        crate::theme::apply(&config, window, cx);
        let lifecycle = [
            // OS の外観（ライト / ダーク）が変わったら合わせる
            cx.observe_window_appearance(window, |this, window, cx| {
                crate::theme::apply(&this.config, window, cx);
            }),
            // ウインドウが前に来たら、選んでいるタブを選び直したことにする（git の状態を読み直す）
            cx.observe_window_activation(window, |this, window, cx| {
                if window.is_window_active()
                    && let Some(view) = this.active().cloned()
                {
                    view.update(cx, |view, cx| view.returned(window, cx));
                }
            }),
            // ウインドウを閉じたとき（Workspace が消えるとき）と終了するときに書き出す
            cx.on_release(|this, cx| this.persist_now(cx)),
            // パレットの検索欄は Esc を自分で受けて親に流さないので、開いている間は先に受けて閉じる
            cx.intercept_keystrokes({
                let this = weak.clone();
                move |event, window, cx| {
                    let keystroke = &event.keystroke;
                    if keystroke.key != "escape" || keystroke.modifiers.modified() {
                        return;
                    }
                    let closed = this.update(cx, |this, cx| {
                        this.palette.is_some() && {
                            this.close_palette(window, cx);
                            true
                        }
                    });
                    if closed.unwrap_or(false) {
                        cx.stop_propagation();
                    }
                }
            }),
            cx.on_app_quit(|this, cx| {
                this.persist_now(cx);
                async {}
            }),
        ];
        let last_id = tabs
            .tabs()
            .iter()
            .map(|tab| tab.id.get())
            .max()
            .unwrap_or(0);
        let recent_limit = recent_limit(&config);
        let mut this = Self {
            config,
            tabs,
            views: HashMap::new(),
            subscriptions: HashMap::new(),
            last_id,
            persisting: None,
            palette: None,
            tab_scroll: ScrollHandle::new(),
            revealed_tab: std::cell::Cell::new(None),
            recent: crate::recent_file::load(recent_limit),
            _lifecycle: lifecycle,
            _watching_config: watch_config(window, cx),
        };
        for (id, open) in opens {
            this.insert_view(id, open, window, cx);
        }
        this.remember_open_files(cx);
        crate::menus::set(cx, this.recent.paths());
        if !problems.is_empty()
            && let Some(view) = this.active().cloned()
        {
            let text = problems.join(" / ");
            view.update(cx, |view, cx| view.show_message(text, true, cx));
        }
        this.activate(window, cx);
        this
    }

    /// 新しいタブで開く。同じファイルを開いていれば、そのタブを選ぶ
    pub fn open(&mut self, open: Open, window: &mut Window, cx: &mut Context<Self>) {
        if let Open::File(path, _) = &open {
            self.remember(path, cx);
        }
        if let Open::File(path, _) = &open
            && let Some(id) = self.find_file(path, cx)
        {
            self.send(TabsEvent::Select(id), window, cx);
            return;
        }
        self.last_id += 1;
        let id = DocumentId::new(self.last_id);
        self.insert_view(id, open, window, cx);
        self.send(TabsEvent::Open(id), window, cx);
    }

    /// 最近使ったファイルに足して書き出す（書けなくても開くのは続ける）
    fn remember(&mut self, path: &Path, cx: &mut Context<Self>) {
        if !self.recent.touch(path) {
            return;
        }
        self.recent_changed(cx);
    }

    /// 開いているファイルで、まだ一覧にないものを足す（前回から開いたままのタブ・名前を付けて保存したもの）
    fn remember_open_files(&mut self, cx: &mut Context<Self>) {
        let paths: Vec<PathBuf> = self
            .tabs
            .tabs()
            .iter()
            .filter_map(|tab| self.views.get(&tab.id)?.document())
            .filter_map(|view| view.read(cx).path().map(Path::to_path_buf))
            .collect();
        let mut added = false;
        for path in &paths {
            added |= self.recent.include(path);
        }
        if added {
            self.recent_changed(cx);
        }
    }

    /// 最近使ったファイルが変わった: 書き出して、メニューを作り直す
    fn recent_changed(&mut self, cx: &mut Context<Self>) {
        log::debug!("recent files: {}", self.recent.paths().len());
        if let Err(error) = crate::recent_file::save(&self.recent) {
            log::warn!("cannot save the recent files: {error}");
        }
        // メニューの「最近使ったファイル」を作り直す
        crate::menus::set(cx, self.recent.paths());
    }

    fn find_file(&self, path: &Path, cx: &App) -> Option<DocumentId> {
        self.views
            .iter()
            .find(|(_, pane)| {
                pane.document()
                    .is_some_and(|view| view.read(cx).path() == Some(path))
            })
            .map(|(id, _)| *id)
    }

    fn insert_view(
        &mut self,
        id: DocumentId,
        open: Open,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let config = self.config.clone();
        let view = cx.new(|cx| match open {
            Open::Scratch => DocumentView::scratch(config, String::new(), window, cx),
            Open::File(path, loaded) => DocumentView::file(config, path, loaded, window, cx),
            Open::Restored {
                document,
                text,
                cursor,
            } => DocumentView::restored(config, document, text, cursor, window, cx),
        });
        view.update(cx, |view, _| view.use_ex_palette());
        let subscriptions = vec![
            // タイトルや未保存の印を描き直す
            cx.observe(&view, |_, _, cx| cx.notify()),
            cx.subscribe_in(
                &view,
                window,
                move |this, emitter, event: &ViewEvent, window, cx| match event {
                    ViewEvent::CloseRequested => this.request_close(id, window, cx),
                    ViewEvent::Tabs(request) => {
                        let request = request.clone();
                        // Vim の処理の途中なので、終わってから動かす（タブを移るとフォーカスも移る）
                        let this = cx.entity().downgrade();
                        window.defer(cx, move |window, cx| {
                            let _ =
                                this.update(cx, |this, cx| this.tab_request(request, window, cx));
                        });
                    }
                    ViewEvent::PersistRequested => this.schedule_persist(cx),
                    ViewEvent::ExPalette(text) => {
                        let text = text.clone();
                        let view = emitter.clone();
                        let this = cx.entity().downgrade();
                        window.defer(cx, move |window, cx| {
                            let _ = this.update(cx, |this, cx| {
                                this.open_ex_palette(view, &text, window, cx);
                            });
                        });
                    }
                },
            ),
        ];
        self.views.insert(id, Pane::Document(view));
        self.subscriptions.insert(id, subscriptions);
    }

    /// 差分ビューアを新しいタブで開く
    fn open_diff(&mut self, diff: Diff, window: &mut Window, cx: &mut Context<Self>) {
        self.last_id += 1;
        let id = DocumentId::new(self.last_id);
        let config = self.config.clone();
        let view = cx.new(|cx| DiffView::new(diff, config, window, cx));
        let subscriptions = vec![
            cx.observe(&view, |_, _, cx| cx.notify()),
            cx.subscribe_in(
                &view,
                window,
                move |this, _, event: &DiffEvent, window, cx| match event {
                    DiffEvent::CloseRequested => this.request_close(id, window, cx),
                },
            ),
        ];
        self.views.insert(id, Pane::Diff(view));
        self.subscriptions.insert(id, subscriptions);
        self.send(TabsEvent::Open(id), window, cx);
    }

    fn send(&mut self, event: TabsEvent, window: &mut Window, cx: &mut Context<Self>) {
        let commands = self.tabs.handle(event);
        log::debug!("tabs {event:?} -> {commands:?}");
        self.apply(commands, window, cx);
        self.schedule_persist(cx);
    }

    /// タブの並びの依頼を当てる
    fn apply(&mut self, commands: Vec<TabsCommand>, window: &mut Window, cx: &mut Context<Self>) {
        for command in commands {
            match command {
                TabsCommand::Show(_) => self.activate(window, cx),
                TabsCommand::Discard(id) => {
                    self.views.remove(&id);
                    self.subscriptions.remove(&id);
                }
                TabsCommand::CloseWindow => {
                    // 最後のタブを閉じた。空のセッションを書いてから閉じる
                    self.persist_now(cx);
                    window.remove_window();
                }
                TabsCommand::PinnedNotClosed => {}
            }
        }
        cx.notify();
    }

    /// 今の中身（開いているタブだけ）
    fn session(&self, cx: &App) -> Session {
        let tabs = self
            .tabs
            .tabs()
            .iter()
            .filter_map(|tab| {
                let view = self.views.get(&tab.id)?.document()?;
                let (snapshot, text, cursor) = view.read(cx).saved_parts(cx);
                Some(SavedTab {
                    tab: *tab,
                    snapshot,
                    text,
                    cursor,
                })
            })
            .collect();
        Session {
            tabs,
            selected: Some(self.tabs.selected()),
        }
    }

    /// 少し待ってから書き出す（待っている間に変わっても、まとめて 1 回）
    fn schedule_persist(&mut self, cx: &mut Context<Self>) {
        if self.persisting.is_some() {
            return;
        }
        self.persisting = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(PERSIST_DELAY).await;
            let Ok(session) = this.update(cx, |this, cx| {
                this.persisting = None;
                this.remember_open_files(cx);
                this.session(cx)
            }) else {
                return;
            };
            cx.background_executor()
                .spawn(async move { write(&session) })
                .await;
        }));
    }

    /// すぐに書き出す（終了するとき）
    fn persist_now(&mut self, cx: &App) {
        self.persisting = None;
        write(&self.session(cx));
    }

    fn active_pane(&self) -> Option<&Pane> {
        self.views.get(&self.tabs.selected())
    }

    /// 選んでいるタブが文書なら、その画面
    fn active(&self) -> Option<&Entity<DocumentView>> {
        self.active_pane()?.document()
    }

    /// 選んでいるタブにフォーカスを置く
    fn activate(&self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(pane) = self.active_pane() {
            pane.activate(window, cx);
        }
    }

    /// タブを閉じる。失うものがあれば確かめる
    fn request_close(&mut self, id: DocumentId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(pane) = self.views.get(&id) else {
            return;
        };
        let pinned = self
            .tabs
            .tabs()
            .iter()
            .any(|tab| tab.id == id && tab.pin == Pin::Pinned);
        if pinned {
            return;
        }
        let (check, title) = (pane.close_check(cx), pane.title(cx));
        let loss = match check {
            CloseCheck::Close => {
                self.send(TabsEvent::Close(id, CloseMode::Normal), window, cx);
                return;
            }
            CloseCheck::Confirm(loss) => loss,
        };
        let detail = match loss {
            Loss::UnsavedChanges => t("Unsaved changes will be lost."),
            Loss::ScratchContent => t("The contents of this scratchpad will be lost."),
        };
        let answer = window.prompt(
            PromptLevel::Warning,
            &tf!("Close \"{}\"?", title),
            Some(detail),
            &[t("Close"), t("Cancel")],
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            if answer.await == Ok(0) {
                let _ = this.update_in(cx, |this, window, cx| {
                    this.send(TabsEvent::Close(id, CloseMode::Normal), window, cx);
                });
            }
        })
        .detach();
    }

    /// タイトルバー（左にタブ、右端に常に見えるボタンの組）。
    ///
    /// タブが多くて収まらないときは、タブの並びだけを横にスクロールする。右端のボタンは隠れない
    fn render_title_bar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        TitleBar::new()
            // タブの高さ（32px）と下の線（1px）に合わせる
            .h(TITLE_BAR_HEIGHT)
            // タイトルバーの下の線は消し、タブバーの下の線だけを残す。選んでいるタブはその線を
            // 自分の地で覆うので、タブと本文がつながって見える（Zed と同じ）
            .border_b_0()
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
                    // ホイールで並びが動いたら、左右の矢印の押せる / 押せないを描き直す
                    .on_scroll(cx.listener(|_, _, _, cx| cx.notify()))
                    .child(self.render_tabs(cx)),
            )
            .child(self.render_tab_tools(cx))
    }

    /// 右端のボタン: タブの並びを左右に送る・新しいタブ。
    /// ファイルの検索とコマンドパレットはキー（とパレット・メニュー）から開く。
    /// 右端に少し空きを残し、そこを掴んでウインドウを動かせるようにする
    fn render_tab_tools(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let offset = self.tab_scroll.offset().x;
        let max = self.tab_scroll.max_offset().x;
        let can_left = offset < px(0.);
        let can_right = -offset < max - px(1.);
        let scroll_button =
            |id: &'static str, icon: IconName, tooltip: &'static str, enabled: bool, step: f32| {
                Button::new(id)
                    .ghost()
                    .xsmall()
                    .icon(icon)
                    .tooltip(tooltip)
                    .disabled(!enabled)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.scroll_tabs(step);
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
                can_left,
                TAB_SCROLL_STEP,
            ))
            .child(scroll_button(
                "tabs-right",
                IconName::ChevronRight,
                t("Scroll Tabs Right"),
                can_right,
                -TAB_SCROLL_STEP,
            ))
            .child(
                Button::new("new-tab")
                    .ghost()
                    .xsmall()
                    .icon(IconName::Plus)
                    .tooltip(t("New Tab"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.open(Open::Scratch, window, cx);
                    })),
            )
    }

    /// タブの並びを横に送る（正なら左へ戻る）
    fn scroll_tabs(&self, step: f32) {
        let offset = self.tab_scroll.offset();
        let max = self.tab_scroll.max_offset().x;
        let x = (offset.x + px(step)).min(px(0.)).max(-max);
        self.tab_scroll.set_offset(Point::new(x, offset.y));
    }

    fn render_tabs(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let pin_color = theme.blue;
        let unsaved_color = theme.muted_foreground;
        let drop_target = theme.drop_target;
        let tabs = self
            .tabs
            .tabs()
            .iter()
            .enumerate()
            .filter_map(|(index, tab)| {
                let pane = self.views.get(&tab.id)?;
                let id = tab.id;
                let label = pane.title(cx);
                let unsaved = pane.has_unsaved_changes(cx);
                // ドラッグして別のタブの上に落とすと、その位置へ動かす
                let dragged = DraggedTab {
                    id,
                    label: label.clone(),
                };
                // タブの文字は本文より小さくして、上下に余裕を持たせる
                // 保存していない変更は、名前の右の小さな丸で示す
                let item = Tab::new()
                    .child(
                        h_flex()
                            .gap(px(6.))
                            .px_1()
                            .text_size(px(12.5))
                            .child(label)
                            .when(unsaved, |this| {
                                this.child(div().size(px(6.)).rounded_full().bg(unsaved_color))
                            }),
                    )
                    // 右クリックでそのタブを選び、タブの操作のメニューを出す
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                            cx.stop_propagation();
                            this.send(TabsEvent::Select(id), window, cx);
                            this.show_tab_menu(event.position, window, cx);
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
                let item = with_path_tooltip(item, pane.path(cx));
                // ピン留めしたタブは閉じるボタンの代わりにピンを出す（はっきり見えるよう強調色で）
                let item = match tab.pin {
                    Pin::Pinned => item.prefix(
                        div()
                            .pl_3()
                            .child(Icon::new(IconName::Pin).xsmall().text_color(pin_color)),
                    ),
                    Pin::Unpinned => item.suffix(
                        Button::new(("close", id.get().try_into().unwrap_or(u64::MAX)))
                            .ghost()
                            .xsmall()
                            .icon(IconName::X)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.request_close(id, window, cx);
                            })),
                    ),
                };
                Some(item)
            });
        let selected = self
            .tabs
            .tabs()
            .iter()
            .position(|tab| tab.id == self.tabs.selected())
            .unwrap_or(0);
        // 選んでいるタブが変わったら（新しいタブ・設定を開いたときなど）、見える位置まで送る
        if self.revealed_tab.get() != Some(self.tabs.selected()) {
            self.revealed_tab.set(Some(self.tabs.selected()));
            self.tab_scroll.scroll_to_item(selected);
        }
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
            .selected_index(selected)
            .track_scroll(&self.tab_scroll)
            .on_click(cx.listener(|this, index: &usize, window, cx| {
                this.send(TabsEvent::SelectIndex(*index), window, cx);
            }))
    }
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(pane) = self.active_pane() {
            let title = pane.title(cx);
            window.set_window_title(&format!("{title} — zz"));
        }
        let active = self.active_pane().map(Pane::view);
        let palette = self.render_palette(window, cx);
        let command_bar = self.render_command_bar(cx);
        let title_bar = self.render_title_bar(cx);
        let theme = cx.theme();
        let content = v_flex()
            .size_full()
            .relative()
            .bg(theme.background)
            // Finder などからファイルを落としたら、それぞれタブで開く
            .on_drop(cx.listener(Self::open_dropped))
            .map(|root| Self::with_palette_actions(root, cx))
            .on_action(cx.listener(|this, _: &NewTab, window, cx| {
                this.open(Open::Scratch, window, cx);
            }))
            .on_action(cx.listener(|this, _: &CloseTab, window, cx| {
                let id = this.tabs.selected();
                this.request_close(id, window, cx);
            }))
            .on_action(cx.listener(|this, _: &NextTab, window, cx| {
                this.send(TabsEvent::SelectNext, window, cx);
            }))
            .on_action(cx.listener(|this, _: &PreviousTab, window, cx| {
                this.send(TabsEvent::SelectPrevious, window, cx);
            }))
            .on_action(cx.listener(|this, _: &TogglePin, window, cx| {
                let id = this.tabs.selected();
                this.send(TabsEvent::TogglePin(id), window, cx);
            }))
            .on_action(cx.listener(|this, _: &Save, window, cx| {
                if let Some(view) = this.active().cloned() {
                    view.update(cx, |view, cx| view.save(window, cx));
                }
            }))
            .on_action(cx.listener(|this, _: &SaveAs, window, cx| {
                if let Some(view) = this.active().cloned() {
                    view.update(cx, |view, cx| view.save_as(window, cx));
                }
            }))
            .on_action(cx.listener(|_, _: &OpenFile, window, cx| Self::prompt_open(window, cx)))
            .on_action(cx.listener(|this, _: &OpenSettings, window, cx| {
                match crate::config_file::ensure() {
                    Ok(path) => this.open_path(&path, window, cx),
                    Err(message) => this.tell(&message, cx),
                }
            }))
            .on_action(cx.listener(|this, _: &CompareWithSaved, window, cx| {
                this.compare(Compare::Saved, window, cx);
            }))
            .on_action(cx.listener(|this, _: &CompareWithHead, window, cx| {
                this.compare(Compare::Head, window, cx);
            }))
            .on_action(cx.listener(|this, _: &CompareWithClipboard, window, cx| {
                this.compare(Compare::Clipboard, window, cx);
            }))
            .on_action(cx.listener(|this, _: &CompareWithFile, window, cx| {
                this.compare(Compare::File, window, cx);
            }))
            .on_action(cx.listener(|this, action: &OpenRecent, window, cx| {
                this.open_path(&action.path, window, cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleVim, window, cx| {
                this.config.vim.enabled = !this.config.vim.enabled;
                this.push_config(window, cx);
            }))
            .on_action(cx.listener(|this, _: &CloseOtherTabs, window, cx| {
                let ids = this.closable_others(false);
                this.close_many(ids, window, cx);
            }))
            .on_action(cx.listener(|this, _: &CloseTabsToRight, window, cx| {
                let ids = this.closable_others(true);
                this.close_many(ids, window, cx);
            }))
            .on_action(cx.listener(|this, _: &CopyPath, _, cx| this.copy_path(cx)))
            .on_action(cx.listener(|this, _: &RevealInFileManager, _, cx| {
                if let Some(path) = this.active_path(cx) {
                    cx.reveal_path(&path);
                }
            }))
            .on_action(cx.listener(|this, _: &SelectTab1, w, cx| this.select_index(0, w, cx)))
            .on_action(cx.listener(|this, _: &SelectTab2, w, cx| this.select_index(1, w, cx)))
            .on_action(cx.listener(|this, _: &SelectTab3, w, cx| this.select_index(2, w, cx)))
            .on_action(cx.listener(|this, _: &SelectTab4, w, cx| this.select_index(3, w, cx)))
            .on_action(cx.listener(|this, _: &SelectTab5, w, cx| this.select_index(4, w, cx)))
            .on_action(cx.listener(|this, _: &SelectTab6, w, cx| this.select_index(5, w, cx)))
            .on_action(cx.listener(|this, _: &SelectTab7, w, cx| this.select_index(6, w, cx)))
            .on_action(cx.listener(|this, _: &SelectTab8, w, cx| this.select_index(7, w, cx)))
            .on_action(cx.listener(|this, _: &SelectLastTab, window, cx| {
                this.send(TabsEvent::SelectLast, window, cx);
            }))
            .child(title_bar)
            .children(command_bar)
            .child(div().flex_1().min_h_0().children(active))
            .children(palette);
        // Linux ではウインドウの枠を自分で描く（デスクトップのタイトルバーを出さない）ので、影とリサイズの縁を付ける。
        // 枠をデスクトップが描くとき（macOS など）は、包むだけで何もしない
        window_border().child(content)
    }
}

impl Workspace {
    fn open_dropped(
        &mut self,
        dropped: &ExternalPaths,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        for path in dropped.paths() {
            self.open_path(path, window, cx);
        }
    }

    /// 開くファイルを尋ねて、それぞれタブで開く
    fn prompt_open(window: &mut Window, cx: &mut Context<Self>) {
        let answer = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = answer.await else {
                return;
            };
            let _ = this.update_in(cx, |this, window, cx| {
                for path in paths {
                    this.open_path(&path, window, cx);
                }
            });
        })
        .detach();
    }

    /// ファイルを読んでタブで開く。読めなければ選んでいるタブで知らせる
    pub fn open_path(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        match crate::file::load(path) {
            Ok((path, loaded)) => self.open(Open::File(path, loaded), window, cx),
            Err(error) => {
                if let Some(view) = self.active().cloned() {
                    let text = tf!("Cannot open {}: {}", path.display(), error);
                    view.update(cx, |view, cx| view.show_message(text, true, cx));
                }
            }
        }
    }

    /// ログファイルをタブで開く。開く前に、ここまでの処理時間の集計を書き足しておく
    fn open_log(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        crate::telemetry::log_report();
        log::logger().flush();
        match crate::logger::current_file() {
            Some(path) => self.open_path(&path, window, cx),
            None => self.tell(t("Logging is not available"), cx),
        }
    }

    fn select_index(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.send(TabsEvent::SelectIndex(index), window, cx);
    }
}

/// 設定ファイルの更新日時を 1 秒ごとに見て、変わったら読み直してすべてのタブに反映する
fn watch_config(window: &mut Window, cx: &mut Context<Workspace>) -> Task<()> {
    cx.spawn_in(window, async move |this, cx| {
        let mut last = crate::config_file::modified();
        loop {
            cx.background_executor().timer(CONFIG_POLL).await;
            let now = crate::config_file::modified();
            if now == last {
                continue;
            }
            last = now;
            let loaded = crate::config_file::load();
            let applied =
                this.update_in(cx, |this, window, cx| this.apply_config(loaded, window, cx));
            if applied.is_err() {
                break;
            }
        }
    })
}

impl Workspace {
    /// 今の設定を配色とすべてのタブに当てる
    fn push_config(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        crate::theme::apply(&self.config, window, cx);
        for pane in self.views.values() {
            let config = self.config.clone();
            match pane {
                Pane::Document(view) => {
                    view.update(cx, |view, cx| view.set_config(config, window, cx));
                }
                Pane::Diff(view) => {
                    view.update(cx, |view, cx| view.set_config(config, window, cx));
                }
            }
        }
        cx.notify();
    }

    fn apply_config(
        &mut self,
        loaded: crate::config_file::Loaded,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.config = loaded.config;
        crate::logger::set_level(self.config.log.level);
        crate::i18n::set_language(self.config.ui.language);
        // 言語が変わったかもしれないので、メニューを作り直す
        crate::menus::set(cx, self.recent.paths());
        // 置いたばかりのテーマファイルも使えるように読み直す
        let mut problems = loaded.problems;
        problems.extend(crate::theme::load(cx));
        // 言語の定義ファイルも読み直す（開いているタブの言語は、開き直すか選び直すと新しい定義になる）
        problems.extend(crate::languages::load());
        if self.recent.set_limit(recent_limit(&self.config)) {
            self.recent_changed(cx);
        }
        self.push_config(window, cx);
        if let Some(view) = self.active().cloned() {
            let (text, error) = if problems.is_empty() {
                (t("Settings reloaded").to_string(), false)
            } else {
                (problems.join(" / "), true)
            };
            view.update(cx, |view, cx| view.show_message(text, error, cx));
        }
    }
}

impl Workspace {
    /// 選んでいるタブ（変更後）を、ほかのもの（変更前）と比べて差分ビューアを開く
    fn compare(&mut self, with: Compare, window: &mut Window, cx: &mut Context<Self>) {
        let Some(view) = self.active().cloned() else {
            return;
        };
        let new = {
            let view = view.read(cx);
            diff::Side {
                title: view.title(cx),
                text: view.text(cx),
            }
        };
        let old = match with {
            Compare::Saved => {
                let Some(path) = view.read(cx).path().map(Path::to_path_buf) else {
                    self.tell(t("Cannot compare: the tab has not been saved"), cx);
                    return;
                };
                match crate::file::load(&path) {
                    Ok((_, loaded)) => diff::Side {
                        title: tf!("{} (saved)", file_name(&path)),
                        text: loaded.text,
                    },
                    Err(error) => {
                        self.tell(&tf!("Cannot read {}: {}", path.display(), error), cx);
                        return;
                    }
                }
            }
            Compare::Head => {
                let Some(path) = view.read(cx).path().map(Path::to_path_buf) else {
                    self.tell(t("Cannot compare: the tab has not been saved"), cx);
                    return;
                };
                Self::compare_with_head(path, new, window, cx);
                return;
            }
            Compare::Clipboard => {
                let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) else {
                    self.tell(t("No text on the clipboard"), cx);
                    return;
                };
                diff::Side {
                    title: t("Clipboard").to_string(),
                    text: text.replace("\r\n", "\n").replace('\r', "\n"),
                }
            }
            Compare::Tab(id) => {
                let Some(other) = self.views.get(&id).and_then(Pane::document) else {
                    return;
                };
                let other = other.read(cx);
                diff::Side {
                    title: other.title(cx),
                    text: other.text(cx),
                }
            }
            Compare::File => {
                Self::prompt_compare_file(new, window, cx);
                return;
            }
        };
        self.open_diff(Diff::new(old, new), window, cx);
    }

    /// 最後のコミットに入っている中身を git から読んでから差分ビューアを開く
    fn compare_with_head(
        path: PathBuf,
        new: diff::Side,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.spawn_in(window, async move |this, cx| {
            let old = crate::git::head_contents(&path).await.and_then(|bytes| {
                zz_core::encoding::decode(&bytes)
                    .map(|document| document.text)
                    .map_err(|_| t("Unknown encoding").to_string())
            });
            let _ = this.update_in(cx, |this, window, cx| match old {
                Ok(text) => {
                    let old = diff::Side {
                        title: format!("{}（HEAD）", file_name(&path)),
                        text,
                    };
                    this.open_diff(Diff::new(old, new), window, cx);
                }
                Err(error) => this.tell(&tf!("Cannot compare with HEAD: {}", error), cx),
            });
        })
        .detach();
    }

    /// 比べるファイルを尋ねてから差分ビューアを開く
    fn prompt_compare_file(new: diff::Side, window: &mut Window, cx: &mut Context<Self>) {
        let answer = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = answer.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let _ = this.update_in(cx, |this, window, cx| match crate::file::load(&path) {
                Ok((_, loaded)) => {
                    let old = diff::Side {
                        title: file_name(&path),
                        text: loaded.text,
                    };
                    this.open_diff(Diff::new(old, new), window, cx);
                }
                Err(error) => this.tell(&tf!("Cannot read {}: {}", path.display(), error), cx),
            });
        })
        .detach();
    }

    /// 選んでいるタブのステータスバーに知らせる
    fn tell(&self, text: &str, cx: &mut Context<Self>) {
        if let Some(view) = self.active().cloned() {
            let text = text.to_string();
            view.update(cx, |view, cx| view.show_message(text, true, cx));
        }
    }

    /// 比べる相手にできるほかの文書のタブ（ID と名前）
    fn other_documents(&self, cx: &App) -> Vec<(DocumentId, String)> {
        let selected = self.tabs.selected();
        self.tabs
            .tabs()
            .iter()
            .filter(|tab| tab.id != selected)
            .filter_map(|tab| {
                let view = self.views.get(&tab.id)?.document()?;
                Some((tab.id, view.read(cx).title(cx)))
            })
            .collect()
    }
}

fn file_name(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}

/// コマンドパレットを開くキーの表記
const PALETTE_KEYS: &str = if cfg!(target_os = "macos") {
    "⇧⌘P"
} else {
    "Ctrl+Shift+P"
};

impl Workspace {
    /// 設定の `window.command_bar` が ON のときの、タブバーの下の入力欄の形の入口。
    ///
    /// パレットの検索欄が開く位置に重ねて置くので、押すとその場で打ち始められる
    fn render_command_bar(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.config.window.command_bar {
            return None;
        }
        let theme = cx.theme();
        // 見た目はパレットの検索欄と同じにする（同じ位置・幅・背景・枠・文字の大きさ）。
        // 開いたときに、その場で入力欄に変わったように見える
        Some(
            h_flex()
                .flex_none()
                .h(COMMAND_BAR_HEIGHT)
                .px_2()
                .items_start()
                .justify_center()
                .bg(theme.background)
                .child(
                    h_flex()
                        .id("command-bar")
                        // パレットは枠の分だけ 1px 下に出るので合わせる
                        .mt(PALETTE_TOP - TITLE_BAR_HEIGHT + px(1.))
                        .w(PALETTE_WIDTH)
                        .max_w_full()
                        // パレットの検索欄と文字の位置が重なるように合わせた値
                        .h(px(34.))
                        .pl(px(13.))
                        .pr_3()
                        .gap(px(6.))
                        .rounded_md()
                        .bg(theme.popover)
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .cursor_text()
                        .child(Icon::new(IconName::Search).small())
                        .child(div().flex_1().child(t("Search commands")))
                        .child(div().text_xs().child(PALETTE_KEYS))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.toggle_palette(window, cx);
                        })),
                )
                .into_any_element(),
        )
    }
}

/// パレット（コマンド・ファイルの検索・テーマの選択）の幅。どれも検索欄が同じ位置に来るようそろえる
const PALETTE_WIDTH: Pixels = px(720.);

/// 左右の矢印で、タブの並びを送る幅
const TAB_SCROLL_STEP: f32 = 240.;

/// タイトルバーの高さ（タブの高さ 32px と下の線 1px）
const TITLE_BAR_HEIGHT: Pixels = px(33.);

/// 常に出す入力欄があるときの、パレット（と入力欄）の上端。タイトルバーのすぐ下
const PALETTE_TOP: Pixels = px(38.);

/// タブバーの下に常に出す入力欄の行の高さ
const COMMAND_BAR_HEIGHT: Pixels = px(44.);

/// ファイルマネージャで見せる操作の名前
const REVEAL_LABEL: &str = if cfg!(target_os = "macos") {
    zz_core::text!("Reveal in Finder")
} else {
    zz_core::text!("Reveal in File Manager")
};

impl Workspace {
    /// タブを右クリックしたときのメニュー（選んでいるタブが対象）
    fn show_tab_menu(&self, position: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let pinned = self.selected_pin() == Pin::Pinned;
        let no_path = self.active_path(cx).is_none();
        NativeMenu::new()
            .menu_with_check(t("Pin"), pinned, Box::new(TogglePin))
            .separator()
            .menu_with_disabled(t("Close Tab"), pinned, Box::new(CloseTab))
            .menu(t("Close Other Tabs"), Box::new(CloseOtherTabs))
            .menu(t("Close Tabs to the Right"), Box::new(CloseTabsToRight))
            .separator()
            .menu_with_disabled(t("Copy Path"), no_path, Box::new(CopyPath))
            .menu_with_disabled(t(REVEAL_LABEL), no_path, Box::new(RevealInFileManager))
            .show(position, window, cx);
    }

    fn selected_pin(&self) -> Pin {
        let selected = self.tabs.selected();
        self.tabs
            .tabs()
            .iter()
            .find(|tab| tab.id == selected)
            .map_or(Pin::Unpinned, |tab| tab.pin)
    }

    /// 選んでいるタブのファイルの場所（スクラッチパッドや差分なら `None`）
    fn active_path(&self, cx: &App) -> Option<PathBuf> {
        self.active()?.read(cx).path().map(Path::to_path_buf)
    }

    /// 選んでいるタブより右（`right_only`）か、選んでいるタブ以外の、ピン留めしていないタブ
    fn closable_others(&self, right_only: bool) -> Vec<DocumentId> {
        let tabs = self.tabs.tabs();
        let selected = self.tabs.selected();
        let start = if right_only {
            tabs.iter()
                .position(|tab| tab.id == selected)
                .map_or(0, |at| at + 1)
        } else {
            0
        };
        tabs.iter()
            .skip(start)
            .filter(|tab| tab.id != selected && tab.pin == Pin::Unpinned)
            .map(|tab| tab.id)
            .collect()
    }

    /// まとめて閉じる。失うものがあるタブがあれば、1 回だけ確かめる
    fn close_many(&mut self, ids: Vec<DocumentId>, window: &mut Window, cx: &mut Context<Self>) {
        let (confirm, close): (Vec<_>, Vec<_>) = ids.into_iter().partition(|id| {
            self.views
                .get(id)
                .is_some_and(|pane| matches!(pane.close_check(cx), CloseCheck::Confirm(_)))
        });
        for id in close {
            self.send(TabsEvent::Close(id, CloseMode::Normal), window, cx);
        }
        if confirm.is_empty() {
            return;
        }
        let answer = window.prompt(
            PromptLevel::Warning,
            &tf!("{} tabs have unsaved changes. Close them?", confirm.len()),
            Some(t("Unsaved changes and scratchpad contents will be lost.")),
            &[t("Close"), t("Cancel")],
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            if answer.await == Ok(0) {
                let _ = this.update_in(cx, |this, window, cx| {
                    for id in confirm {
                        this.send(TabsEvent::Close(id, CloseMode::Normal), window, cx);
                    }
                });
            }
        })
        .detach();
    }

    fn copy_path(&self, cx: &mut Context<Self>) {
        if let Some(path) = self.active_path(cx) {
            let text = path.display().to_string();
            cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
            if let Some(view) = self.active().cloned() {
                view.update(cx, |view, cx| {
                    view.show_message(tf!("Copied path: {}", text), false, cx);
                });
            }
        }
    }
}

/// ドラッグしているタブ（ドラッグ中はこれを描いて見せる）
#[derive(Clone)]
struct DraggedTab {
    id: DocumentId,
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

/// 開いているパレット（コマンド・ファイルの検索・テーマの選択。検索欄と一覧は同じコンポーネントを使う）
struct Palette {
    state: Entity<CommandState>,
    kind: PaletteKind,
    /// 一覧の絞り込みが変わったら描き直す（候補が 0 件になったらファイルのプレビューを隠すため）
    _watching: Option<Subscription>,
}

enum PaletteKind {
    Commands(Vec<palette::Entry>),
    Files(pickers::Files),
    Themes(pickers::Themes),
    /// Vim の `:`（Ex コマンドとふつうのコマンドをまとめて探す）
    Ex(ex_palette::Ex),
}

impl Workspace {
    fn toggle_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(open) = &self.palette {
            let again = matches!(open.kind, PaletteKind::Commands(_));
            self.close_palette(window, cx);
            if again {
                return;
            }
        }
        let state = cx.new(|cx| CommandState::new(window, cx));
        let focus = state.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        self.palette = Some(Palette {
            state,
            kind: PaletteKind::Commands(palette::entries(&self.other_documents(cx))),
            _watching: None,
        });
        cx.notify();
    }

    /// パレットを開く（開いているものと同じ種類なら閉じる）。`kind` は開くときにだけ作る
    fn open_palette(
        &mut self,
        same: impl Fn(&PaletteKind) -> bool,
        kind: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) -> PaletteKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(open) = &self.palette {
            let again = same(&open.kind);
            self.close_palette(window, cx);
            if again {
                return;
            }
        }
        let kind = kind(self, window, cx);
        let state = cx.new(|cx| CommandState::new(window, cx));
        let focus = state.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        let watching = matches!(kind, PaletteKind::Files(_))
            .then(|| cx.observe(&state, |_, _, cx| cx.notify()));
        self.palette = Some(Palette {
            state,
            kind,
            _watching: watching,
        });
        cx.notify();
    }

    /// パレットを閉じて、選んでいるタブにフォーカスを戻す
    fn close_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<Palette> {
        let palette = self.palette.take();
        log::debug!("palette closed");
        // Vim の `:` を開いていたら、Vim のコマンドラインも閉じる（実行するときは先に取り出してある）
        if let Some(Palette {
            kind: PaletteKind::Ex(ex),
            ..
        }) = &palette
        {
            ex.cancel(window, cx);
        }
        // テーマを試しに当てていたら、設定のテーマに戻す（選んだときは、設定を変えてから閉じる）
        if matches!(
            &palette,
            Some(Palette {
                kind: PaletteKind::Themes(_),
                ..
            })
        ) {
            crate::theme::apply(&self.config, window, cx);
        }
        self.activate(window, cx);
        cx.notify();
        palette
    }

    /// パレットで選ばれた操作を、タブにフォーカスを戻してから実行する
    fn run_palette(&mut self, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(
            &self.palette,
            Some(Palette {
                kind: PaletteKind::Ex(_),
                ..
            })
        ) {
            self.run_ex(row, window, cx);
            return;
        }
        let Some(palette) = self.close_palette(window, cx) else {
            return;
        };
        let entries = match palette.kind {
            PaletteKind::Commands(entries) => entries,
            PaletteKind::Files(files) => return self.run_file(files, row, window, cx),
            PaletteKind::Themes(themes) => return self.run_theme(&themes, row, window, cx),
            PaletteKind::Ex(_) => return,
        };
        let Some(entry) = entries.into_iter().nth(row) else {
            return;
        };
        self.run_entry(entry, window, cx);
    }

    /// パレットの項目を実行する（パレットはもう閉じている）
    fn run_entry(&mut self, entry: palette::Entry, window: &mut Window, cx: &mut Context<Self>) {
        match entry.run {
            // フォーカスが移ってから送る（タブの中の操作にも届くように）
            palette::Run::Action(action) => {
                window.defer(cx, move |window, cx| window.dispatch_action(action, cx));
            }
            palette::Run::Document(event) => {
                if let Some(view) = self.active().cloned() {
                    view.update(cx, |view, cx| view.send_document(event, window, cx));
                }
            }
            palette::Run::Compare(with) => self.compare(with, window, cx),
            palette::Run::File(action) => {
                if let Some(view) = self.active().cloned() {
                    view.update(cx, |view, cx| view.file_action(action, window, cx));
                }
            }
        }
    }

    fn render_palette(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let palette = self.palette.as_ref()?;
        let (command, preview, width) = match &palette.kind {
            PaletteKind::Commands(entries) => (
                Self::command_list(&palette.state, entries, cx),
                None,
                PALETTE_WIDTH,
            ),
            PaletteKind::Files(files) => (
                Self::file_list(&palette.state, files, cx),
                // 候補がないときは、前に選んでいた候補のプレビューを残さない
                (palette.state.read(cx).matched_count() > 0).then(|| {
                    pickers::render_preview(
                        files,
                        pickers::preview_height(window.viewport_size().height, self.palette_top()),
                        cx,
                    )
                }),
                PALETTE_WIDTH,
            ),
            PaletteKind::Ex(ex) => (Self::ex_list(&palette.state, ex, cx), None, PALETTE_WIDTH),
            PaletteKind::Themes(themes) => (
                Self::theme_list(&palette.state, themes, cx),
                None,
                PALETTE_WIDTH,
            ),
        };
        let theme = cx.theme();
        let top = self.palette_top();
        // ファイルの検索は、一覧の下にプレビューを出す（検索欄はコマンドパレットと同じ位置）
        let body = v_flex().child(command).children(preview);
        // 画面いっぱいの透明な層に載せ、パレットの外を押したら閉じる
        Some(
            div()
                .id("palette-backdrop")
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .occlude()
                .flex()
                .items_start()
                .justify_center()
                .on_any_mouse_down(cx.listener(|this, _, window, cx| {
                    this.close_palette(window, cx);
                }))
                .child(
                    div()
                        .mt(top)
                        .w(width)
                        .max_w_full()
                        .bg(theme.popover)
                        .rounded_md()
                        // 枠線は引かず、影だけで浮かせる（線があると野暮ったく見える）
                        .shadow_lg()
                        .overflow_hidden()
                        // パレットの中を押しても閉じない
                        .on_any_mouse_down(|_, _, cx| cx.stop_propagation())
                        .child(body),
                )
                .into_any_element(),
        )
    }

    /// Vim の `:ls` `:bn` `:b 3` `:enew` `:e ファイル`
    fn tab_request(&mut self, request: TabRequest, window: &mut Window, cx: &mut Context<Self>) {
        match request {
            TabRequest::List => self.toggle_file_finder(window, cx),
            TabRequest::Next => self.send(TabsEvent::SelectNext, window, cx),
            TabRequest::Previous => self.send(TabsEvent::SelectPrevious, window, cx),
            TabRequest::Go(n) => self.select_index(n - 1, window, cx),
            TabRequest::New => self.open(Open::Scratch, window, cx),
            TabRequest::Edit(name) => {
                let base = self
                    .active()
                    .and_then(|view| view.read(cx).path()?.parent().map(Path::to_path_buf));
                let path = crate::paths::resolve(&name, base.as_deref());
                self.open_path(&path, window, cx);
            }
            TabRequest::WriteAll => self.write_all(window, cx),
            TabRequest::CloseAll => {
                let ids = self
                    .tabs
                    .tabs()
                    .iter()
                    .filter(|tab| tab.pin != Pin::Pinned)
                    .map(|tab| tab.id)
                    .collect();
                self.close_many(ids, window, cx);
            }
        }
    }

    /// `:wa`。保存先のあるタブのうち、変更のあるものを保存する（スクラッチパッドは尋ねないので除く）
    fn write_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let views: Vec<_> = self
            .views
            .values()
            .filter_map(|pane| pane.document().cloned())
            .collect();
        for view in views {
            view.update(cx, |view, cx| {
                if view.has_unsaved_changes() && view.path().is_some() {
                    view.save(window, cx);
                }
            });
        }
    }

    /// パレットの上端。常に出す入力欄があるときは、その上に重ねて開く
    fn palette_top(&self) -> Pixels {
        if self.config.window.command_bar {
            PALETTE_TOP
        } else {
            px(44.)
        }
    }

    /// パレット（コマンド・ファイルの検索・テーマの選択）とログを開く操作
    fn with_palette_actions(root: gpui_kit::Div, cx: &mut Context<Self>) -> gpui_kit::Div {
        root.on_action(cx.listener(|this, _: &TogglePalette, window, cx| {
            this.toggle_palette(window, cx);
        }))
        .on_action(cx.listener(|this, _: &ToggleFileFinder, window, cx| {
            this.toggle_file_finder(window, cx);
        }))
        .on_action(cx.listener(|this, _: &SelectTheme, window, cx| {
            this.toggle_theme_picker(window, cx);
        }))
        .on_action(cx.listener(|this, _: &OpenLog, window, cx| {
            this.open_log(window, cx);
        }))
    }

    /// 選んだ行で決める・Esc で閉じる、をつないだ一覧
    fn palette_command(state: &Entity<CommandState>, cx: &mut Context<Self>) -> Command {
        let confirm = cx.entity().downgrade();
        let cancel = confirm.clone();
        Command::new(state)
            // 外側の枠も線を引かない（パレットの入れ物が影だけで浮かせる）
            .bordered(false)
            .on_confirm(move |index, window, cx| {
                let _ = confirm.update(cx, |this, cx| this.run_palette(index.row, window, cx));
            })
            .on_cancel(move |window, cx| {
                let _ = cancel.update(cx, |this, cx| {
                    this.close_palette(window, cx);
                });
            })
    }

    fn command_list(
        state: &Entity<CommandState>,
        entries: &[palette::Entry],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let items = entries.iter().map(|entry| {
            palette_row(
                entry.english.clone(),
                entry.label.clone(),
                entry_action(entry),
                muted,
            )
            .keywords(entry.search_terms())
        });
        Self::palette_command(state, cx)
            .items(items)
            .placeholder(t("Search commands"))
            .into_any_element()
    }
}

/// 項目が送る Action（キーの割り当てを出すため。Action を送る項目だけ）
pub(super) fn entry_action(entry: &palette::Entry) -> Option<Rc<dyn Action>> {
    match &entry.run {
        palette::Run::Action(action) => Some(Rc::from(action.boxed_clone())),
        _ => None,
    }
}

/// パレットの 1 行: 左に名前、そのすぐ右に添え書き（小さく薄く）、右端にキーの割り当て。
///
/// 行を 2 段にしないため、添え書きは名前と同じ行に置き、幅が足りなければ添え書きのほうを切る。
/// 右端はキーの割り当てだけに使う（Zed と同じ）
pub(super) fn palette_row(
    title: String,
    detail: String,
    action: Option<Rc<dyn Action>>,
    muted: gpui_kit::Hsla,
) -> CommandItem {
    CommandItem::new()
        .label(title.clone())
        .child(move |window, _| {
            let keys = action
                .as_ref()
                .and_then(|action| Kbd::binding_for_action(action.as_ref(), None, window));
            h_flex()
                .w_full()
                .gap_4()
                .child(
                    h_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_3()
                        .items_baseline()
                        .child(div().flex_shrink_0().child(title.clone()))
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_xs()
                                .text_color(muted)
                                .child(detail.clone()),
                        ),
                )
                .children(keys.map(|keys| div().flex_shrink_0().child(keys)))
        })
}

fn write(session: &Session) {
    if let Err(error) = session::save(session) {
        log::warn!("cannot save the session: {error}");
    }
}

/// 保存しておいたセッションからタブを戻す。保存済みのファイルは開き直し、読めなくなったものは飛ばす。
/// 1 つも戻せなければ空のスクラッチパッド
fn restore(saved: Option<Session>) -> (Tabs, Vec<(DocumentId, Open)>) {
    let (saved_tabs, selected) = saved.map_or((Vec::new(), None), |s| (s.tabs, s.selected));
    let mut kept = Vec::new();
    let mut opens: Vec<(DocumentId, Open)> = Vec::new();
    for saved in saved_tabs {
        // 同じ ID は最初のものだけ
        if opens.iter().any(|(id, _)| *id == saved.tab.id) {
            continue;
        }
        let text = match (saved.text, &saved.snapshot.location) {
            (Some(text), _) => text,
            (None, Location::File(path)) => match crate::file::load(path) {
                Ok((_, loaded)) => loaded.text,
                Err(error) => {
                    log::warn!("cannot reopen {}: {error}", path.display());
                    continue;
                }
            },
            (None, Location::Scratch) => String::new(),
        };
        kept.push(saved.tab);
        opens.push((
            saved.tab.id,
            Open::Restored {
                document: Document::restore(saved.snapshot),
                text,
                cursor: saved.cursor,
            },
        ));
    }
    if let Some(tabs) = Tabs::restore(&kept, selected) {
        return (tabs, opens);
    }
    let first = DocumentId::new(1);
    (Tabs::new(first), vec![(first, Open::Scratch)])
}

/// 最近使ったファイルを覚えておく数（設定の `files.recent`）
fn recent_limit(config: &AppConfig) -> usize {
    usize::try_from(config.files.recent).unwrap_or(Recent::DEFAULT_LIMIT)
}

/// マウスを載せると、ファイルのフルパス（ホームフォルダの下は `~/…`）を出す。ファイルでないタブには出さない
fn with_path_tooltip(tab: Tab, path: Option<std::path::PathBuf>) -> Tab {
    let Some(path) = path else {
        return tab;
    };
    let full_path = SharedString::from(crate::paths::abbreviate_home(&path));
    tab.tooltip(move |window, cx| Tooltip::new(full_path.clone()).build(window, cx))
}

#[cfg(test)]
mod tests {
    use super::*;
    use zz_core::app::tabs;

    #[test]
    fn no_session_gives_one_scratchpad() {
        let (tabs, opens) = restore(None);
        assert_eq!(tabs.tabs().len(), 1);
        assert!(matches!(opens.as_slice(), [(_, Open::Scratch)]));
    }

    #[test]
    fn skips_tabs_for_unreadable_files() {
        let mut gone = Document::scratch().snapshot();
        gone.location = Location::File(PathBuf::from("/nonexistent/zz/gone.txt"));
        let tab = |n| tabs::Tab {
            id: DocumentId::new(n),
            pin: Pin::Unpinned,
        };
        let session = Session {
            tabs: vec![
                SavedTab {
                    tab: tab(1),
                    snapshot: gone,
                    text: None,
                    cursor: 0,
                },
                SavedTab {
                    tab: tab(2),
                    snapshot: Document::scratch().snapshot(),
                    text: Some("memo".to_string()),
                    cursor: 2,
                },
            ],
            selected: Some(DocumentId::new(1)),
        };
        let (tabs, opens) = restore(Some(session));
        assert_eq!(tabs.tabs(), [tab(2)]);
        assert_eq!(tabs.selected(), DocumentId::new(2));
        assert!(matches!(
            opens.as_slice(),
            [(_, Open::Restored { text, cursor: 2, .. })] if text == "memo"
        ));
    }
}
