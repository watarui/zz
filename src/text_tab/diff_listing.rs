//! 差分の一覧を見せるテキストのタブ（[`TextTab::diff_listing`]）。
//!
//! 一覧のテキストを、読み取り専用の無題のタブ（付帯情報は `Document::diff_listing`）として見せるので、カーソル・
//! 選択・Vim の移動・検索・ステータスバーはふつうのタブと同じに使える。差分らしさ（行の背景・変更前 / 変更後の
//! 行番号・`+` `−`・変わった文字の塗り）は、本文の画面が行の飾り（Core の `ListingLabels`）を読んで描く。
//!
//! 一覧だけの決まり（役目が差分の一覧のとき。[`Role`]）:
//!
//! - ステータスバーの位置は、一覧の行が指すファイルの行（`LineInfo::file_line`）。ファイルの行でなければ出さない。
//!   言語・改行コード・文字コードのメニューは出さない（保存するファイルではない）
//! - `]c` `[c` とパレットの「次の変更」「前の変更」は、一覧の変更の始まり（`change_starts`）へ動く
//! - コピーとヤンクは、省略の行・空き行・最後の改行がない印を除いて写す（`copy_text`・`copy_yanked`）
//! - 保存・表・プレビューは、入口で止める。変更箇所の印の帯とルーラーの変更箇所のマークは出さない
//! - 左右に並べた一覧の片方なら、ステータスバーは差分のタブが 1 本にまとめて描き、カーソルと現在行はフォーカスの
//!   ある間だけ描く

use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::{App, Context, Window};
use zz_core::app::change_marks::Setting;
use zz_core::app::diff::{
    DiffLayout, LineInfo, Listing, ListingLabels, change_starts, copy_text, copy_yanked,
};
use zz_core::app::document::{Document, DocumentEvent, DocumentNotice};
use zz_core::config::AppConfig;
use zz_core::layout::gutter::LineNumbers;
use zz_core::layout::row_labels::RowLabels as _;
use zz_core::layout::view::{CursorDisplay, EmptyLastLine};
use zz_core::pattern::Direction;
use zz_core::text::{RopeText, Selections, TextSource as _};
use zz_core::vim::{Toggle, VimOption};

use super::{Opened, TextTab};
use crate::host::Host;
use crate::text_pane::PaneOptions;

/// テキストのタブの役目
pub(super) enum Role {
    /// ファイル（無題のタブを含む）
    File,
    /// 差分の一覧
    DiffListing(ListingRole),
}

/// 差分の一覧の役目の中身
pub(super) struct ListingRole {
    /// 行ごとの情報と、行の飾りの答え（本文の画面と共に持つ）
    labels: Rc<ListingLabels>,
    /// 上下の一覧か、左右に並べた一覧の片方か
    layout: DiffLayout,
}

impl TextTab {
    /// 差分の一覧を見せるタブ（読み取り専用。保存も復元もしない）。折り返すか（`wrap`）は作るときに決める。
    ///
    /// 一覧は受け取って、行ごとの情報をそのまま持つ（写さない。全行の一覧は 100 万行を超える）
    pub fn diff_listing(
        config: AppConfig,
        host: Arc<dyn Host>,
        listing: Listing,
        wrap: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (text, lines) = listing.into_parts();
        let opened = Opened {
            document: Document::diff_listing(wrap, &text),
            text: RopeText::new(&text),
            cursor: 0,
            top_line: 0,
        };
        drop(text);
        let mut this = Self::new(config, host, opened, window, cx);
        // 行ごとの情報と変更の始まり（行の数に比例する）
        let _span = crate::instrument::span("diff.marks");
        this.editor.set_change_starts(change_starts(&lines));
        let labels = Rc::new(ListingLabels::new(lines.into()));
        this.role = Role::DiffListing(ListingRole {
            labels: labels.clone(),
            layout: DiffLayout::Unified,
        });
        let (options, empty_last_line) = (this.pane_options(), this.drawn_empty_last_line());
        this.text_screen.pane().update(cx, |pane, cx| {
            pane.label_rows(Some(labels), cx);
            pane.set_options(options, cx);
            pane.count_empty_last_line(empty_last_line, cx);
        });
        this
    }

    /// 差分の一覧の役目（ファイルなら `None`）
    fn listing(&self) -> Option<&ListingRole> {
        match &self.role {
            Role::File => None,
            Role::DiffListing(listing) => Some(listing),
        }
    }

    /// 差分の一覧を見せているか
    pub(super) fn is_diff_listing(&self) -> bool {
        self.listing().is_some()
    }

    /// 差分の一覧の行の情報（ファイルなら `None`）
    pub fn listing_lines(&self) -> Option<Rc<[LineInfo]>> {
        Some(self.listing()?.labels.lines().clone())
    }

    /// 本文の画面の見せ方（[`super::pane_options`]）。差分の一覧なら、行番号の代わりに行の飾りの欄を出し、変更箇所の
    /// 印は出さない
    pub(super) fn pane_options(&self) -> PaneOptions {
        let options = super::pane_options(&self.document, &self.config);
        match self.listing() {
            None => options,
            Some(listing) => PaneOptions {
                line_numbers: LineNumbers::Labeled(listing.labels.digits()),
                change_marks: Setting::Off,
                ..options
            },
        }
    }

    /// 左右に並べた一覧の片方にする: ステータスバーは外側（差分のタブ）に任せ（2 つの一覧で 1 本にする）、カーソルと
    /// 現在行はフォーカスのある間だけ描く
    pub fn place_in_split(&mut self, cx: &mut Context<Self>) {
        if let Role::DiffListing(listing) = &mut self.role {
            listing.layout = DiffLayout::Split;
            cx.notify();
        }
    }

    /// ステータスバーを自分で描くか（左右に並べた一覧の片方なら描かない）
    pub(super) fn owns_status_bar(&self) -> bool {
        self.listing()
            .is_none_or(|listing| listing.layout == DiffLayout::Unified)
    }

    /// カーソルと現在行を描くか。左右に並べた一覧の片方は、フォーカス（本文か検索バー）のある間だけ描く。
    /// ほかはいつも描く
    pub(super) fn cursor_display(&self, window: &Window, cx: &App) -> CursorDisplay {
        let split = self
            .listing()
            .is_some_and(|listing| listing.layout == DiffLayout::Split);
        if split && !self.has_focus(window, cx) && !self.find.has_focus(window, cx) {
            CursorDisplay::Hidden
        } else {
            CursorDisplay::Shown
        }
    }

    /// 改行で終わるテキストの後ろの空の行を、行として描くか。差分の一覧ならいつも描く（一覧の行の 1 つ。左右に並べた
    /// 一覧の行がそろうように）。ほかは描かない（Neovim と同じく、行に数えない）
    pub(super) fn drawn_empty_last_line(&self) -> EmptyLastLine {
        match self.role {
            Role::File => EmptyLastLine::Uncounted,
            Role::DiffListing(_) => EmptyLastLine::Counted,
        }
    }

    /// ステータスバーに出す行（1 始まり）。差分の一覧なら、一覧の `line` 行目が指すファイルの行（ファイルの行で
    /// なければ `None`）
    pub(super) fn shown_line(&self, line: usize) -> Option<usize> {
        match self.listing() {
            None => Some(line),
            Some(listing) => listing
                .labels
                .lines()
                .get(line.checked_sub(1)?)?
                .file_line(),
        }
    }

    /// アプリのコピーで写す文字列（空でない選択の中身。どれも空なら `None`）。差分の一覧なら、写さない行を除く
    pub(super) fn copied_text(&self) -> Option<String> {
        let Some(listing) = self.listing() else {
            return self.editor.copied_text();
        };
        let pieces: Vec<Range<usize>> = self
            .editor
            .block_selections()
            .into_iter()
            .filter(|range| !range.is_empty())
            .collect();
        (!pieces.is_empty()).then(|| copy_text(self.editor.text(), listing.labels.lines(), &pieces))
    }

    /// Vim でヤンクした文字列（`from` はヤンクした範囲）を、クリップボードに写す形にする。差分の一覧なら、写さない
    /// 行を除く
    pub(super) fn yanked_text(&self, yanked: String, from: &[Range<usize>]) -> String {
        match self.listing() {
            None => yanked,
            Some(listing) => copy_yanked(self.editor.text(), listing.labels.lines(), &yanked, from),
        }
    }

    /// 差分の一覧なら、保存を止めて知らせる（止めたら true）
    pub(super) fn refuses_to_save(&mut self) -> bool {
        if !self.is_diff_listing() {
            return false;
        }
        self.notice(DocumentNotice::SaveBlocked);
        true
    }

    /// カーソルのある行（0 始まり）
    pub fn cursor_row(&self, _: &App) -> usize {
        self.editor.text().line_of(self.editor.shown_cursor())
    }

    /// `row` 行目の先頭にカーソルを置き（Vim にも知らせる）、上下に余白を空けて見せる
    pub fn go_to_row(&mut self, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        let offset = {
            let text = self.editor.text();
            text.line_start(row.min(text.line_of(text.len())))
        };
        self.select(&Selections::cursor(offset), window, cx);
        cx.notify();
    }

    /// 次 / 前の変更の始まりへ（パレットから。Vim の `]c` `[c` と同じ行へ）。尽きたら動かない
    pub fn jump_to_change(
        &mut self,
        direction: Direction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let line = self.cursor_row(cx);
        let row =
            zz_core::vim::motion::change_line(self.editor.change_starts(), line, direction, 1);
        if let Some(row) = row {
            self.go_to_row(row, window, cx);
        }
    }

    /// 折り返しているか
    pub fn soft_wraps(&self) -> bool {
        self.document.soft_wraps(&self.config)
    }

    /// 折り返しを決める（差分を左右に並べるときは、行の高さをそろえるために折り返さない）
    pub fn set_soft_wrap(&mut self, wrap: bool, window: &mut Window, cx: &mut Context<Self>) {
        let toggle = if wrap { Toggle::On } else { Toggle::Off };
        self.send_document(
            DocumentEvent::SetOption(VimOption::Wrap, toggle),
            window,
            cx,
        );
    }

    /// いちばん上に見えている行が `line` になるようにスクロールする（左右に並べた一覧をそろえる）
    pub fn scroll_to_line(&mut self, line: usize, cx: &mut Context<Self>) {
        self.text_screen
            .pane()
            .update(cx, |pane, cx| pane.scroll_to_line(line, cx));
    }
}
