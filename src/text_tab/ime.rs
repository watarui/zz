//! 日本語入力（IME）の受け口: GPUI の `EntityInputHandler` を、Core の画面のないエディタの変換の入口
//! （`compose`・`commit`・`cancel_composition`）につなぐ。
//!
//! 受け口は、文字を打てるモード（Insert・置換）のときだけ登録する（[`TextTab::takes_text_input`]）。Normal・Visual
//! では登録しないので、日本語入力がオンでも、キーは IME を通らずに Vim に届く。文字を打てるモードの間は、打った
//! 文字（修飾キーなしの印字できる文字）を、キーとしては Vim に渡さず、ここで確定した文字として受ける。
//!
//! IME とやりとりする位置は UTF-16。バイトの位置との変換は、Core の `layout::utf16` だけで行う。

use std::ops::Range;

use gpui_kit::{Bounds, Context, EntityInputHandler, Pixels, Point, UTF16Selection, Window};
use zz_core::layout::utf16;
use zz_core::text::TextSource as _;

use super::{MessageLine, TextTab};

impl TextTab {
    /// IME の受け口を登録するか: 文字を打てるモードか Vim を切っていて、テキストを変える操作を止めていないとき
    pub(super) fn takes_text_input(&self) -> bool {
        self.editor.accepts_composition() && !self.document.blocks_edits()
    }

    /// 日本語の変換中か（本文か、フォーカスのある検索バー・表の入力欄で）
    pub fn is_composing(&self, window: &Window, cx: &gpui_kit::App) -> bool {
        self.editor.composition().is_some()
            || self.find.is_composing(window, cx)
            || self.table_is_composing(window, cx)
    }

    /// 確定した文字 `text` を、打った文字として Core に渡す
    fn commit_text(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.message = MessageLine::Empty;
        self.prepare(cx);
        let requests = self.editor.commit(text, self.clock.now());
        self.after_press(requests, window, cx);
    }
}

impl EntityInputHandler for TextTab {
    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        adjusted_range: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let rope = self.editor.text().rope();
        let range = utf16::offset_range(rope, &range_utf16);
        *adjusted_range = Some(utf16::utf16_range(rope, &range));
        Some(self.editor.text().slice(range))
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let primary = self.editor.buffer().selections().primary();
        Some(UTF16Selection {
            range: utf16::utf16_range(self.editor.text().rope(), &primary.range()),
            reversed: primary.head() < primary.anchor(),
        })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        let composition = self.editor.composition()?;
        Some(utf16::utf16_range(
            self.editor.text().rope(),
            &composition.primary_range(),
        ))
    }

    /// 変換中の文字を、そのまま確定する
    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(text) = self.editor.composition().map(|c| c.text().to_string()) else {
            return;
        };
        self.commit_text(&text, window, cx);
    }

    /// 確定した文字。置き換える範囲は見ず、選択ごとに入れる（変換中なら、変換を始めた所に入れる）
    fn replace_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.commit_text(text, window, cx);
    }

    /// 変換中の文字を入れ替える。置き換える範囲と、変換中の文字の中の選択は見ない
    fn replace_and_mark_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        new_text: &str,
        _: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if new_text.is_empty() {
            self.editor.cancel_composition();
        } else {
            self.editor.compose(new_text);
        }
        self.after_press(Vec::new(), window, cx);
    }

    /// 候補の窓を置く所: 主のカーソルの四角（範囲によらない）
    fn bounds_for_range(
        &mut self,
        _: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        self.pane.read(cx).cursor_bounds()
    }

    fn character_index_for_point(
        &mut self,
        _: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        None
    }

    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        let rope = self.editor.text().rope();
        Some(utf16::utf16_of(rope, rope.len()))
    }
}
