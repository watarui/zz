//! 1 つのウインドウ（タイトルバーのタブと、選んでいるタブの画面）。
//!
//! タブの並びは `zz-core` の状態機械（[`Tabs`]）。ここは返った依頼（[`TabsCommand`]）を解釈して、
//! タブごとの画面（[`DocumentView`]）を出し入れする。

use std::collections::HashMap;
use std::path::PathBuf;

use gpui_kit::assets::IconName;
use gpui_kit::component::{
    ActiveTheme, Icon, Sizable as _, TitleBar,
    button::{Button, ButtonVariants as _},
    tab::{Tab, TabBar},
    v_flex,
};
use gpui_kit::{
    AppContext, Context, Entity, InteractiveElement as _, IntoElement, ParentElement, PromptLevel,
    Render, Styled, Subscription, Window, div,
};
use zz_core::app::document::{CloseCheck, Loss};
use zz_core::app::tabs::{CloseMode, DocumentId, Pin, Tabs, TabsCommand, TabsEvent};
use zz_core::config::AppConfig;
use zz_core::encoding::DecodedDocument;

use crate::document_view::{DocumentView, ViewEvent};

gpui_kit::actions!(
    zz,
    [
        NewTab,
        CloseTab,
        NextTab,
        PreviousTab,
        TogglePin,
        Save,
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

pub struct Workspace {
    config: AppConfig,
    tabs: Tabs,
    views: HashMap<DocumentId, Entity<DocumentView>>,
    subscriptions: HashMap<DocumentId, [Subscription; 2]>,
    /// 最後に作った ID（同じ ID を作らないように）
    last_id: u128,
}

/// 開くもの
pub enum Open {
    Scratch,
    File(PathBuf, DecodedDocument),
}

impl Workspace {
    /// `first` を開いたウインドウ
    pub fn new(
        config: AppConfig,
        first: Open,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let id = DocumentId::new(1);
        let mut this = Self {
            config,
            tabs: Tabs::new(id),
            views: HashMap::new(),
            subscriptions: HashMap::new(),
            last_id: 1,
        };
        this.insert_view(id, first, window, cx);
        this.activate(window, cx);
        this
    }

    /// 新しいタブで開く
    pub fn open(&mut self, open: Open, window: &mut Window, cx: &mut Context<Self>) {
        self.last_id += 1;
        let id = DocumentId::new(self.last_id);
        self.insert_view(id, open, window, cx);
        let commands = self.tabs.handle(TabsEvent::Open(id));
        self.apply(commands, window, cx);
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
        });
        let subscriptions = [
            // タイトルや未保存の印を描き直す
            cx.observe(&view, |_, _, cx| cx.notify()),
            cx.subscribe_in(
                &view,
                window,
                move |this, _, event: &ViewEvent, window, cx| match event {
                    ViewEvent::CloseRequested => this.request_close(id, window, cx),
                },
            ),
        ];
        self.views.insert(id, view);
        self.subscriptions.insert(id, subscriptions);
    }

    fn send(&mut self, event: TabsEvent, window: &mut Window, cx: &mut Context<Self>) {
        let commands = self.tabs.handle(event);
        self.apply(commands, window, cx);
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
                TabsCommand::CloseWindow => window.remove_window(),
                TabsCommand::PinnedNotClosed => {}
            }
        }
        cx.notify();
    }

    fn active(&self) -> Option<&Entity<DocumentView>> {
        self.views.get(&self.tabs.selected())
    }

    /// 選んでいるタブにフォーカスを置く
    fn activate(&self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(view) = self.active() {
            view.update(cx, |view, cx| view.activate(window, cx));
        }
    }

    /// タブを閉じる。失うものがあれば確かめる
    fn request_close(&mut self, id: DocumentId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(view) = self.views.get(&id) else {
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
        let (check, title) = {
            let view = view.read(cx);
            (view.close_check(cx), view.title(cx))
        };
        let loss = match check {
            CloseCheck::Close => {
                self.send(TabsEvent::Close(id, CloseMode::Normal), window, cx);
                return;
            }
            CloseCheck::Confirm(loss) => loss,
        };
        let detail = match loss {
            Loss::UnsavedChanges => "保存していない変更は失われます。",
            Loss::ScratchContent => "このスクラッチパッドの中身は失われます。",
        };
        let answer = window.prompt(
            PromptLevel::Warning,
            &format!("「{title}」を閉じますか？"),
            Some(detail),
            &["閉じる", "キャンセル"],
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

    fn render_tabs(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let tabs = self.tabs.tabs().iter().filter_map(|tab| {
            let view = self.views.get(&tab.id)?.read(cx);
            let id = tab.id;
            let mut label = view.title(cx);
            if view.has_unsaved_changes() {
                label.push_str(" ●");
            }
            let item = Tab::new().label(label);
            let item = match tab.pin {
                Pin::Pinned => item.prefix(
                    div()
                        .pl_2()
                        .child(Icon::new(IconName::Pin).xsmall().text_color(muted)),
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
        TabBar::new("tabs")
            .children(tabs)
            .selected_index(selected)
            .on_click(cx.listener(|this, index: &usize, window, cx| {
                this.send(TabsEvent::SelectIndex(*index), window, cx);
            }))
    }
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(view) = self.active() {
            let title = view.read(cx).title(cx);
            window.set_window_title(&format!("{title} — zz"));
        }
        let active = self.active().cloned();
        let theme = cx.theme();
        v_flex()
            .size_full()
            .bg(theme.background)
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
            .child(TitleBar::new().child(self.render_tabs(cx)))
            .child(div().flex_1().min_h_0().children(active))
    }
}

impl Workspace {
    fn select_index(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.send(TabsEvent::SelectIndex(index), window, cx);
    }
}
