//! 設定と付帯情報（[`Document`](zz_core::app::document::Document)）を画面に反映する。
//!
//! 付帯情報の状態機械に起きたことを渡し、返った依頼（[`DocumentCommand`]）を当てる。
//! 言語・折り返し・行番号・不可視文字・表表示は、付帯情報と設定から決めてエディタコンポーネントに合わせる。

use gpui_kit::{Context, Window};
use zz_core::app::document::{Access, DocumentCommand, DocumentEvent};
use zz_core::config::AppConfig;
use zz_core::vim::{Event, Settings};

use super::editor::{tab_size, tab_width};
use super::vim_commands::vim_settings;
use super::{DocumentView, ViewEvent};
use crate::highlight::{self, ColumnColors};

impl DocumentView {
    /// 設定ファイルが変わった: 折り返し・行番号・タブ幅・Vim の設定を合わせる
    /// （`:set ts` でこのタブだけ決めたタブの幅は、設定ファイルの値より優先する）
    pub fn set_config(&mut self, config: AppConfig, window: &mut Window, cx: &mut Context<Self>) {
        let width = self.tab_width.unwrap_or_else(|| tab_width(&config));
        self.vim.set_settings(Settings {
            shift_width: width,
            ..vim_settings(&config)
        });
        let tab = tab_size(width);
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
        // 列の色（`theme.csv_palette`）が変わったかもしれない
        self.sync_language(cx);
        self.sync_view_options(window, cx);
        // 種類ごとの ON / OFF や色が変わったかもしれない
        self.invisibles
            .mark(&self.state, &self.config.invisibles, cx);
        // 画面の言語（`[ui] language`）が変わったかもしれない
        self.label_inputs(crate::i18n::t, window, cx);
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
                    self.notify(&notice);
                }
            }
        }
        self.sync_view_options(window, cx);
        cx.notify();
    }

    /// エディタコンポーネントのハイライトの言語を付帯情報に合わせる（名前を付けて保存したとき・
    /// 定義ファイルを読み直したときなど）。名前が同じでも、定義が新しくなっていれば差し込み直す。
    /// 列の色の決め手（配色の明るい / 暗い・設定の `theme.csv_palette`）が変わったときも、差し込む言語なら差し込み直す。
    ///
    /// CSV / TSV やルールの言語にしたときはハイライトを差し込む。エディタコンポーネントの Tree-sitter のハイライトは
    /// 外から作り直せないので、差し込んだあとで Tree-sitter の言語にしたときは色が付かない（開き直すと付く）
    pub(super) fn sync_language(&mut self, cx: &mut Context<Self>) {
        let language = self.document.language();
        let plugs_in = highlight::plugs_in(language);
        let colors = ColumnColors::current(&self.config, cx);
        // 差し込まない言語では列の色を使わないので、色が変わっても作り直さない（差し込むと Tree-sitter の色が消える）
        let same_colors = !plugs_in || colors == self.column_colors;
        if language.same_definition(&self.highlighted) && same_colors {
            return;
        }
        self.highlighted = language.clone();
        let name = highlight::editor_language(language);
        self.state.update(cx, |state, cx| {
            if plugs_in {
                state.set_highlighter_factory(highlight::factory(&colors), cx);
            }
            state.set_highlighter(name, cx);
        });
        if plugs_in {
            self.column_colors = colors;
        }
    }

    /// 折り返し・行番号・不可視文字・読み取り専用を付帯情報に合わせる
    pub(super) fn sync_view_options(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // 読み取り専用は、Vim を通らずエディタに直接届く入力（Vim を使わないときや Insert モードの文字・
        // 日本語入力・貼り付け）も止める。エディタコンポーネントが止めるのは利用者の編集だけで、Shell の置き換え
        // （`replace`。Vim・表・AI・置換・読み直し）は通す。通すかの判断は付帯情報（`judge_vim` `judge_edit`）がする。
        // エディタ本体（`render_editor`）も描くたびに同じ値を入れるが、次に描く前に届く入力にも効くよう、ここでも入れる
        let read_only = self.document.access() == Access::ReadOnly;
        let wrap = self.document.wraps(&self.config);
        // 差分の一覧では行番号を自分で描くので、エディタコンポーネントの行番号は出さない
        let line_numbers = !self.is_listing() && self.document.shows_line_numbers(&self.config);
        let invisibles = self.document.shows_invisibles(&self.config);
        let kinds = &self.config.invisibles;
        // エディタコンポーネントはスペースとタブを一緒に描く（片方だけは選べない）
        let whitespaces = invisibles && (kinds.space || kinds.tab);
        self.state.update(cx, |state, cx| {
            state.set_readonly(read_only, cx);
            state.set_soft_wrap(wrap, window, cx);
            state.set_line_number(line_numbers, window, cx);
            state.set_show_whitespaces(whitespaces, window, cx);
        });
        self.invisibles
            .set_shown(invisibles, &self.state, &self.config.invisibles, cx);
        self.sync_table(window, cx);
    }
}
