//! テストで使う: テキストのタブの Core の状態を読むヘルパーと、テキストのタブで開くウインドウ

use std::sync::Arc;

use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::cli::Launch;
use zz_core::config::{AppConfig, KeyStyle};

use super::{TextPane, TextTab};
use crate::host::Session;
use crate::host::memory::MemoryHost;
use crate::workspace::{Remembered, Workspace};

impl TextTab {
    /// 今のテキスト
    pub(crate) fn text(&self) -> String {
        self.editor.text().rope().to_string()
    }

    pub(crate) fn pane(&self) -> &Entity<TextPane> {
        &self.pane
    }
}

/// テキストのタブで開く設定（Vim のキー）
pub(crate) fn text_pane_config() -> AppConfig {
    let mut config = AppConfig {
        keymap: KeyStyle::Vim,
        ..AppConfig::default()
    };
    config.editor.text_pane = true;
    config
}

/// 設定 `config` と外界 `host` とセッション `session` で、ウインドウを見えない画面に出す
pub(crate) fn open_window<'a>(
    cx: &'a mut TestAppContext,
    host: &Arc<MemoryHost>,
    session: Option<Session>,
    config: AppConfig,
) -> (Entity<Workspace>, &'a mut VisualTestContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::shortcuts::bind(cx);
        crate::theme::load(cx);
    });
    let host: Arc<dyn crate::host::Host> = host.clone();
    let remembered = Remembered::read(session, host.as_ref());
    let (workspace, cx) = cx.add_window_view(|window, cx| {
        Workspace::new(config, remembered, Launch::Normal, &[], host, window, cx)
    });
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    (workspace, cx)
}

/// 選んでいるテキストのタブ（テキストのタブでなければ落ちる）
pub(crate) fn selected_tab(
    workspace: &Entity<Workspace>,
    cx: &mut VisualTestContext,
) -> Entity<TextTab> {
    cx.update(|_, cx| workspace.read(cx).selected_text_tab().cloned())
        .expect("the selected tab is a text tab")
}
