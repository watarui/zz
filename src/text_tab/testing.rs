//! テストで使う: テキストのタブの Core の状態（テキスト・モード・選択・知らせ）を読むヘルパーと、テキストのタブで
//! 開くウインドウ

use std::ops::Range;
use std::sync::Arc;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use zz_core::cli::Launch;
use zz_core::config::{AppConfig, KeyStyle};
use zz_core::vim::ModeKind;

use zz_core::app::document::{Document, KnownDisk};
use zz_core::text::RopeText;

use super::{Opened, TextTab};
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

    /// ステータスバーに出している文（コマンドラインか知らせ）
    pub(crate) fn message(&self) -> Option<String> {
        self.message_text().map(|(text, _)| text)
    }

    /// Vim の打ちかけのキー（テキストの Vim の。表のものではない）
    pub(crate) fn pending_keys(&self) -> String {
        self.editor
            .vim()
            .map_or_default(zz_core::vim::state::Vim::pending_keys)
    }

    /// 表で見せているか
    pub(crate) fn shows_table(&self) -> bool {
        self.body.table().is_some()
    }

    /// プレビューで見せているか
    pub(crate) fn shows_preview(&self) -> bool {
        self.body.preview().is_some()
    }

    /// 色を付けるか（付帯情報の `Document::highlights`）
    pub(crate) fn highlights(&self) -> bool {
        self.document.highlights()
    }

    /// 付帯情報の言語の名前
    pub(crate) fn language_name(&self) -> String {
        self.document.language().name().to_string()
    }

    /// 新しいファイルとして開いたタブで、まだ保存していないか（付帯情報の `Document::is_new_file`）
    pub(crate) fn is_new_file(&self) -> bool {
        self.document.is_new_file()
    }
}

/// Vim のキーを使う設定（ほかは既定）
pub(crate) fn vim_config() -> AppConfig {
    AppConfig {
        keymap: KeyStyle::Vim,
        ..AppConfig::default()
    }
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

/// 外界 `host` の `path` のファイルを、テキストのタブ 1 つだけのウインドウ（タブの並びを持たない）に設定 `config` で
/// 開く。タブがウインドウに頼むこと（`TextTabEvent`）はどこへも届かないので、テストが受けて確かめる
pub(crate) fn open_file_alone<'a>(
    cx: &'a mut TestAppContext,
    host: &Arc<MemoryHost>,
    path: &str,
    config: AppConfig,
) -> (Entity<TextTab>, &'a mut VisualTestContext) {
    // 本物の開き方と同じく、ディスクの印は読む前に取る
    let disk = KnownDisk::from(host.stamp(path));
    let (path, loaded) = host.decoded(path).expect("the file is in the memory host");
    let language = crate::languages::detect(&path, &loaded.text);
    let opened = Opened {
        text: RopeText::new(&loaded.text),
        document: Document::from_file(path, &loaded, language, disk),
        cursor: 0,
        top_line: 0,
    };
    open_alone(cx, host, opened, config)
}

/// 作るときの中身 `opened` のテキストのタブ 1 つだけのウインドウを、設定 `config` で開く（[`open_file_alone`]）
pub(crate) fn open_alone<'a>(
    cx: &'a mut TestAppContext,
    host: &Arc<MemoryHost>,
    opened: Opened,
    config: AppConfig,
) -> (Entity<TextTab>, &'a mut VisualTestContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::shortcuts::bind(cx);
        crate::theme::load(cx);
    });
    let host: Arc<dyn crate::host::Host> = host.clone();
    let (tab, cx) = cx.add_window_view(|window, cx| {
        crate::theme::apply(&config, window, cx);
        TextTab::new(config, host, opened, window, cx)
    });
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    cx.update(|window, cx| {
        tab.update(cx, |tab, cx| tab.on_selected(window, cx));
        window.render_frame(cx);
    });
    cx.run_until_parked();
    (tab, cx)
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
