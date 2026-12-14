//! テストで使う: テキストのタブの Core の状態（テキスト・モード・選択・知らせ）を読むヘルパーと、テキストのタブで
//! 開くウインドウ

use std::ops::Range;
use std::sync::Arc;

use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::cli::Launch;
use zz_core::config::{AppConfig, KeyStyle};
use zz_core::vim::ModeKind;

use super::{TextPane, TextTab};
use crate::host::Session;
use crate::host::memory::MemoryHost;
use crate::workspace::{Remembered, Workspace};

impl TextTab {
    /// 今のテキスト
    pub(crate) fn text(&self) -> String {
        self.editor.text().rope().to_string()
    }

    pub(crate) fn mode(&self) -> ModeKind {
        self.editor.mode()
    }

    /// 主の選択の範囲（空ならカーソルの位置）
    pub(crate) fn selected(&self) -> Range<usize> {
        self.editor.selection()
    }

    /// 描くカーソルの位置（テキストの頭からのバイト）
    pub(crate) fn text_cursor(&self) -> usize {
        self.editor.shown_cursor()
    }

    /// 画面の下の 1 行に出している文（コマンドラインか知らせ）
    pub(crate) fn message(&self) -> Option<String> {
        self.message_text().map(|(text, _)| text)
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

/// 失敗したときに読む要約（モード・カーソル・選択・知らせ・テキスト）
pub(crate) fn summary(tab: &Entity<TextTab>, cx: &mut VisualTestContext) -> String {
    cx.update(|_, cx| {
        let tab = tab.read(cx);
        format!(
            "mode={:?} cursor={} selected={:?} message={:?} text={:?}",
            tab.mode(),
            tab.text_cursor(),
            tab.selected(),
            tab.message(),
            tab.text()
        )
    })
}
