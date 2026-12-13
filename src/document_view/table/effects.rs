//! 表の状態機械（`Table`）に起きたことを渡し、返った依頼のうち表の中で済むものを済ませて、残りを
//! タブの画面に頼むこと（[`Outcome`]）にする。頼まれたことを当てるのはタブの画面（`in_document` の解釈器）。
//!
//! 状態機械に渡すところ・索引を作り直すところ・セルの入力欄を開くところは表の中で済むので [`TablePane`] のメソッド。

use std::sync::Arc;

use gpui_kit::component::input::EditorState;
use gpui_kit::{App, ClipboardItem, Context, Focusable as _, Window};
use zz_core::app::table::{
    Caret, Draft, Reaction, SortJob, TableEffect, TableEvent, TableUse, View,
};
use zz_core::config::KeyStyle;
use zz_core::sheet::follow::followed_row;
use zz_core::text::{common_prefix, floor_char_boundary};
use zz_core::transform::edit::TextEdit;
use zz_core::vim::{VimUse, clamp_normal};

use super::{Outcome, TableData, TablePane, TablePaneEffect};
use crate::rope_text::RopeText;

impl TablePane {
    /// 起きたことを状態機械に渡し、返った依頼のうち表の中で済むものを済ませて、残りを返す。受け取らなかったら `None`。
    /// 走った割り当ての表の行（テキストの Vim と同じ鍵）と、表の Ex コマンドの一覧の行は、使用回数に数える。
    ///
    /// テキストの置き換えを頼まなかったら、描くための写しを入れ直し、カーソルを見える位置に保って、
    /// 最後に [`TablePaneEffect::Settled`] を足す（頼んだら、テキストが変わった知らせのあとで同じことをする）
    pub(super) fn handle(
        &mut self,
        event: TableEvent<'_>,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Outcome> {
        let before = self.table.cursor();
        // Event と反応は別々に上限で切る（長いセルを貼る・消す置き換えでも行が伸びない）
        let logged = crate::logger::shape_at(log::Level::Trace, &event);
        let reaction = {
            let editor = self.cell_editor.read(cx);
            let draft = editor.value();
            let view = View {
                sheet: &self.data.sheet,
                text: &self.data.text,
                shown: &self.shown,
                page_rows: self.data_table.read(cx).visible_range().rows().len().max(1),
                // 見出しの行（固定して描いている行）までは、並べ替えで動かさない。見出しなしと、見出しにする行が
                // 表の外のとき（固定していない）は、すべて並べ替える
                header_row: self.header_row(),
                access: self.access,
                draft: Draft {
                    text: &draft,
                    caret: editor.cursor(),
                },
            };
            let _span = crate::instrument::span("table.key");
            self.table.handle(event, &view)
        };
        match self.table.used() {
            Some(TableUse::Key { lead, chord, place }) => {
                crate::usage::tally(cx).count_vim(VimUse::Key { lead, chord, place });
            }
            // 走った表のコマンドの一覧の行の名前は、テキストの Ex と同じ `ex.ran` の行に `in=table` を付けて書く
            // （一覧にある決まった名前なので debug に。打った文字と着いたセルは `table.ex_read` の行に）
            Some(TableUse::TableEx(name)) => {
                crate::usage::tally(cx).count_table_ex(name);
                log::debug!("ex.ran name={} in=table", crate::logger::value(name));
            }
            None => {}
        }
        if let Some(shown) = logged {
            log::trace!(
                "table.handled {shown} -> {:?} {:?} {}",
                self.table.mode(),
                self.table.cursor(),
                crate::logger::shape(&reaction)
            );
        }
        let Reaction::Handled(effects) = reaction else {
            return None;
        };
        let mut outcome = Outcome::default();
        for effect in effects {
            match effect {
                TableEffect::Replace(replacement) => {
                    outcome.push(TablePaneEffect::Replace(replacement));
                }
                TableEffect::Sort(job) => {
                    self.sort_in_background(job, window, cx);
                    outcome.push(TablePaneEffect::SortStarted);
                }
                TableEffect::OpenCellEditor { text, caret } => {
                    self.open_cell_editor(text.into_inner(), caret, window, cx);
                }
                // フォーカスは、表の状態が落ち着いたとき（`TablePaneEffect::Settled`）に表へ戻す
                TableEffect::CloseCellEditor => {}
                TableEffect::Copy(text) => {
                    cx.write_to_clipboard(ClipboardItem::new_string(text.into_inner()));
                    outcome.push(TablePaneEffect::ClipboardWritten);
                }
                TableEffect::Undo => outcome.push(TablePaneEffect::Undo),
                TableEffect::Redo => outcome.push(TablePaneEffect::Redo),
                TableEffect::Find(request) => outcome.push(TablePaneEffect::Find(request)),
                TableEffect::OpenCommandLine => outcome.push(TablePaneEffect::OpenCommandLine),
                TableEffect::Tabs(request) => outcome.push(TablePaneEffect::Tabs(request)),
                TableEffect::RunApp(command) => outcome.push(TablePaneEffect::RunApp(command)),
                TableEffect::Notify(notice) => outcome.push(TablePaneEffect::Notify(notice)),
                // 並べ替えバーの並べ替えが通った（止められたときは、この依頼は来ない）
                TableEffect::NotifySorted(sorted) => {
                    outcome.push(TablePaneEffect::NotifySorted(sorted));
                }
            }
        }
        // 置き換えを頼んだら、テキストが変わった知らせ（`text_changed`）のあとでまとめて合わせる。
        // それまでは索引が古い
        if !outcome.replaces() {
            self.sync_view(cx);
            let cursor = self.table.cursor();
            self.reveal_cursor(cursor.row != before.row, cursor.column != before.column, cx);
            outcome.push(TablePaneEffect::Settled);
        }
        Some(outcome)
    }

    /// [`Self::handle`] と同じ。受け取らなかったら、頼むことはない
    pub(super) fn handled(
        &mut self,
        event: TableEvent<'_>,
        window: &mut Window,
        cx: &mut App,
    ) -> Outcome {
        self.handle(event, window, cx).unwrap_or_default()
    }

    /// 並べ替えを裏のスレッドで計算し、済んだら状態機械に返す（[`Self::sorted`]）。前に頼んだ計算はやめる。
    /// 計算は今の索引とテキストで行う（頼んだときの状態機械が見ていたもの）
    fn sort_in_background(&mut self, job: SortJob, window: &mut Window, cx: &mut App) {
        let data = self.data.clone();
        let this = self.this.clone();
        self.sorting = Some(window.spawn(cx, async move |cx| {
            let generation = job.generation;
            let replacement = cx
                .background_executor()
                .spawn(async move {
                    let _span = crate::instrument::span("table.sort");
                    job.run(&data.sheet, &data.text)
                })
                .await;
            let _ = this.update_in(cx, |pane, window, cx| {
                pane.sorted(generation, replacement, window, cx);
            });
        }));
    }

    /// 裏で計算した並べ替えを状態機械に返し（当てるかは状態機械が決める）、計算中の知らせを消す
    fn sorted(
        &mut self,
        generation: u64,
        replacement: Option<TextEdit>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.sorting = None;
        let mut outcome = Outcome::from(TablePaneEffect::SortFinished);
        let sorted = TableEvent::Sorted {
            generation,
            replacement,
        };
        outcome.extend(self.handled(sorted, window, cx));
        Self::report(outcome, cx);
    }

    /// テキストが変わった:索引を作り直し、見出しの行を付いていかせて、見せる行を決め直し、状態機械に知らせる。
    /// 見出しの行が動いたら、付帯情報に入れ直す頼み（[`TablePaneEffect::SetHeaderRow`]）を先頭に置く。
    /// 裏で並べ替えを計算していたらやめる（前のテキストで計算したものなので、状態機械も結果を捨てる）
    pub(super) fn text_changed(
        &mut self,
        text: Arc<str>,
        window: &mut Window,
        cx: &mut App,
    ) -> Outcome {
        let (offset, header_moved) = self.reindex(text);
        let mut outcome = Outcome::default();
        if self.sorting.take().is_some() {
            outcome.push(TablePaneEffect::SortFinished);
        }
        if let Some(row) = header_moved {
            outcome.push(TablePaneEffect::SetHeaderRow(Some(row)));
        }
        if let Some(handled) = self.handle(TableEvent::TextChanged { offset }, window, cx) {
            outcome.extend(handled);
        }
        outcome
    }

    /// 索引を作り直し、見出しの行を付いていかせて、見せる行を決め直す。どこから変わったか（表のカーソルが、
    /// そのセルへ付いていく）と、見出しの行が付いていって動いた先（動いていなければ `None`）を返す
    fn reindex(&mut self, text: Arc<str>) -> (usize, Option<usize>) {
        // どこから変わったか。元に戻したときなど、表が頼んでいない変化では、そのセルへ付いていく
        // （エディタコンポーネントは、元に戻してもカーソルを変えた場所へ動かさない）
        let offset = common_prefix(&self.data.text, &text);
        let data = TableData::new(text, self.data.sheet.delimiter());
        // 見出しの行は番号で覚えているので、それより上で行が足された・消されたら、同じ行に付いていかせる
        // （元に戻す・やり直すでも、テキストの前後だけで決まるので合う）
        let header = self.header_row.map(|row| {
            let (old, new) = (&self.data, &data);
            followed_row(&old.sheet, &old.text, &new.sheet, &new.text, row)
        });
        let header_moved = header.filter(|_| header != self.header_row);
        self.data = Arc::new(data);
        self.header_row = header;
        self.refresh_shown();
        (offset, header_moved)
    }

    /// エディタのカーソルを置き直す先: 表のカーソルがあるセルの先頭（エディタのカーソルがもうそのセルにあれば、
    /// その位置のまま）。Vim のキーなら、Normal モードの Vim が置ける所に丸める（表を見せている間は Vim に知らせない
    /// ので、表の側で Vim と同じ所にしておく。[`zz_core::vim::clamp_normal`]）。丸めるとセルの外へ出る（行の終わりの
    /// 空のセル）なら丸めない。そのセルの中を選んでいれば（検索バーの一致）、選んだまま。今のカーソルから動かさなくて
    /// よければ `None`
    pub(super) fn editor_offset(&self, editor: &EditorState, keys: KeyStyle) -> Option<usize> {
        let sheet = &self.data.sheet;
        let cursor = self.table.cursor();
        let text = RopeText(editor.text());
        let current = editor.cursor();
        let offset = if sheet.locate(current) != cursor {
            floor_char_boundary(&text, sheet.offset_of(cursor))
        } else if editor.selected_range().is_empty() {
            current
        } else {
            return None;
        };
        let offset = match keys {
            KeyStyle::Vim => Some(clamp_normal(&text, offset))
                .filter(|&clamped| sheet.locate(clamped) == cursor)
                .unwrap_or(offset),
            KeyStyle::Plain => offset,
        };
        (offset != current).then_some(offset)
    }

    /// セルの入力欄に中身を入れて、フォーカスを置く
    fn open_cell_editor(&self, text: String, caret: Caret, window: &mut Window, cx: &mut App) {
        self.cell_editor.update(cx, |editor, cx| {
            let end = text.len();
            editor.set_value(text, window, cx);
            match caret {
                Caret::Start => editor.set_selected_range(0..0, cx),
                Caret::End => editor.set_selected_range(end..end, cx),
                Caret::SelectAll => editor.set_selected_range(0..end, cx),
            }
            editor.focus(window, cx);
        });
    }

    /// 表の中（`DataTable` か、セルの入力欄）にフォーカスがあるか
    pub(super) fn has_focus(&self, window: &Window, cx: &App) -> bool {
        self.data_table.read(cx).focus_handle(cx).is_focused(window)
            || self
                .cell_editor
                .read(cx)
                .focus_handle(cx)
                .is_focused(window)
    }
}
