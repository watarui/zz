//! 設定と付帯情報（[`Document`](zz_core::app::document::Document)）を画面に反映する。
//!
//! 付帯情報の状態機械に起きたことを渡し、返った依頼（[`DocumentCommand`]）を当てる。
//! 言語・折り返し・行番号・不可視文字・表表示は、付帯情報と設定から決めてエディタコンポーネントに合わせる。

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{Context, Window};
use zz_core::app::document::{DocumentCommand, DocumentEvent, DocumentNotice};
use zz_core::config::AppConfig;
use zz_core::vim::Event;

use super::editor::{tab_size, tab_width};
use super::vim_input::vim_settings;
use super::{DocumentView, ViewEvent};
use crate::highlight;

impl DocumentView {
    /// 設定ファイルが変わった: 折り返し・行番号・タブ幅・Vim の設定を合わせる
    pub fn set_config(&mut self, config: AppConfig, window: &mut Window, cx: &mut Context<Self>) {
        self.vim.set_settings(vim_settings(&config));
        let tab = tab_size(tab_width(&config));
        let vim_switched = self.config.vim.enabled != config.vim.enabled;
        self.config = config;
        if vim_switched {
            self.vim_switched(window, cx);
        }
        self.sync_grid_settings(cx);
        self.state
            .update(cx, |state, cx| state.set_tab_size(tab, cx));
        // 言語の定義ファイルを読み直していれば、同じ名前の新しい定義に差し替えて色を付け直す
        if let Some(language) = crate::languages::current().by_name(self.document.language().name())
        {
            self.send_document(DocumentEvent::DefinitionReloaded(language), window, cx);
        }
        self.sync_view_options(window, cx);
        // 種類ごとの ON / OFF や色が変わったかもしれない
        self.mark_invisibles(cx);
        cx.notify();
    }

    /// Vim を ON / OFF にした。ON なら Normal モードから始め、フォーカスとカーソルの形を合わせる
    fn vim_switched(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.vim_enabled() {
            self.send(Event::Activated, window, cx);
        }
        self.cursor.forget();
        self.sync_cursor(cx);
        if self.is_active(window, cx) {
            self.sync_focus(window, cx);
        }
    }

    /// 付帯情報の状態機械に起きたことを渡し、返った依頼を当てる
    pub fn send_document(
        &mut self,
        event: DocumentEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        for command in self.document.handle(event, &self.config) {
            match command {
                DocumentCommand::Replace { range, text } => self.replace(range, &text, window, cx),
                DocumentCommand::MoveCursor(offset) => self.select(offset..offset, cx),
                // 言語が変わった: エディタコンポーネントのハイライトを合わせる
                DocumentCommand::Highlight => self.sync_language(cx),
                DocumentCommand::Persist => cx.emit(ViewEvent::PersistRequested),
                DocumentCommand::Notify(notice) => {
                    self.notify_message(
                        crate::i18n::render(&notice.message()),
                        notice == DocumentNotice::EditBlocked,
                    );
                }
            }
        }
        self.sync_view_options(window, cx);
        cx.notify();
    }

    /// エディタコンポーネントのハイライトの言語を付帯情報に合わせる（名前を付けて保存したとき・
    /// 定義ファイルを読み直したときなど）。名前が同じでも、定義が新しくなっていれば差し込み直す。
    ///
    /// CSV / TSV やルールの言語にしたときはハイライトを差し込む。エディタコンポーネントの Tree-sitter のハイライトは
    /// 外から作り直せないので、差し込んだあとで Tree-sitter の言語にしたときは色が付かない（開き直すと付く）
    fn sync_language(&mut self, cx: &mut Context<Self>) {
        let language = self.document.language();
        if language.same_definition(&self.highlighted) {
            return;
        }
        self.highlighted = language.clone();
        let name = highlight::editor_language(language);
        let plugs_in = highlight::plugs_in(language);
        let dark = cx.theme().mode.is_dark();
        let palette = self.config.theme.csv_palette.as_ref();
        self.state.update(cx, |state, cx| {
            if plugs_in {
                state.set_highlighter_factory(highlight::factory(dark, palette), cx);
            }
            state.set_highlighter(name, cx);
        });
    }

    /// 折り返し・行番号・不可視文字を付帯情報に合わせる
    pub(super) fn sync_view_options(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let wrap = self.document.wraps(&self.config);
        // 差分の一覧では行番号を自分で描くので、エディタコンポーネントの行番号は出さない
        let line_numbers = !self.is_listing() && self.document.shows_line_numbers(&self.config);
        let invisibles = self.document.shows_invisibles(&self.config);
        let kinds = &self.config.invisibles;
        // エディタコンポーネントはスペースとタブを一緒に描く（片方だけは選べない）
        let whitespaces = invisibles && (kinds.space || kinds.tab);
        self.state.update(cx, |state, cx| {
            state.set_soft_wrap(wrap, window, cx);
            state.set_line_number(line_numbers, window, cx);
            state.set_show_whitespaces(whitespaces, window, cx);
        });
        self.set_invisibles_shown(invisibles, cx);
        self.sync_table(window, cx);
    }
}
