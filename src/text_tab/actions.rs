//! アプリの編集のコマンド（メニュー・パレット・ショートカットから来るアクション）: 元に戻す・やり直す・コピー・
//! 切り取り・貼り付け・全部を選ぶ・次の同じ語を選ぶを、Core の画面のないエディタの入口につなぐ（プレビューの間の
//! コピーと全部を選ぶは、プレビューの文字に当てる。切り取り・貼り付けは Core が止める。表を出している間の
//! コピー・切り取り・貼り付け・全部を選ぶは、表のセルに当てる）。検索と置換
//! （開く・閉じる・次・前・選択を検索語にする）は、検索バー（[`super::find`]）につなぐ。
//!
//! キーの割り当ては今のまま（コピーなどは文脈なしにも割り当ててあるので、本文の画面にフォーカスがあれば届く）。

use gpui_kit::base::input::{Copy, Cut, Paste, Redo, SelectAll, Undo};
use gpui_kit::{ClipboardItem, Context, Div, InteractiveElement as _, Window};
use zz_core::i18n::Message;
use zz_core::pattern::occurrence;
use zz_core::text::{Selection, Selections, TextSource as _};
use zz_core::vim::Taken;

use super::{ClipboardState, MessageLine, TextTab};
use crate::actions::SelectNextOccurrence;
use crate::preview_pane::PreviewClip;
use crate::table_pane::{self, Clip, TableOp};

impl TextTab {
    /// 編集のアクションを受ける（変更箇所の印からの操作も）
    pub(super) fn with_edit_actions(element: Div, cx: &mut Context<Self>) -> Div {
        Self::with_change_mark_actions(element, cx)
            .on_action(cx.listener(|this, _: &Undo, window, cx| {
                this.rewind(true, window, cx);
            }))
            .on_action(cx.listener(|this, _: &Redo, window, cx| {
                this.rewind(false, window, cx);
            }))
            .on_action(cx.listener(|this, _: &Copy, window, cx| {
                if !table_pane::table_op(this, TableOp::Clip(Clip::Copy), window, cx)
                    && !this.preview_clip(PreviewClip::Copy, cx)
                {
                    this.copy(cx);
                }
            }))
            .on_action(cx.listener(|this, _: &Cut, window, cx| {
                if !table_pane::table_op(this, TableOp::Clip(Clip::Cut), window, cx) {
                    this.cut(window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &Paste, window, cx| {
                if !table_pane::table_op(this, TableOp::Clip(Clip::Paste), window, cx) {
                    this.paste(window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &SelectAll, window, cx| {
                if table_pane::table_op(this, TableOp::Clip(Clip::SelectAll), window, cx)
                    || this.preview_clip(PreviewClip::SelectAll, cx)
                {
                    return;
                }
                let all = Selection::new(0, this.editor.text().len());
                this.select(&Selections::single(all), window, cx);
            }))
            .on_action(cx.listener(|this, _: &SelectNextOccurrence, window, cx| {
                this.select_next_occurrence(window, cx);
            }))
            .on_action(cx.listener(Self::open_find))
            .on_action(cx.listener(Self::open_replace))
            .on_action(cx.listener(Self::close_find))
            .on_action(cx.listener(Self::find_next))
            .on_action(cx.listener(Self::find_previous))
            .on_action(cx.listener(Self::use_selection_for_find))
    }

    /// コピー: 空でない選択の中身を、テキストの順に改行でつないで OS のクリップボードに写す（どれも空なら何もしない）。
    /// Vim の Visual モードなら、写す前に Vim に知らせる（次のキーの前に読み戻したとき、Vim のキーで写したときの
    /// 種類でレジスタに入れる）
    fn copy(&mut self, cx: &mut Context<Self>) {
        let Some(text) = self.copied_text() else {
            return;
        };
        self.editor.selection_copied();
        self.write_clipboard(text, cx);
    }

    /// 切り取り: コピーと同じく写し、全部の選択を消す（元に戻す 1 回分）。テキストを変える操作を止めていれば、
    /// 写さずに知らせる
    fn cut(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.message = MessageLine::Empty;
        self.prepare(cx);
        let text = self.editor.copied_text();
        if text.is_some() && !self.document.blocks_edits() {
            self.editor.selection_copied();
        }
        let pressed = self.editor.replace_selections("");
        if let (Taken::Editor, Some(text)) = (pressed.taken, text) {
            self.write_clipboard(text, cx);
        }
        self.finish(pressed, window, cx);
    }

    /// 貼り付け: OS のクリップボードの文字列を貼る（Vim の Normal モードならカーソルの文字の後ろに、ほかは全部の
    /// 選択を入れ替える。Core の [`zz_core::vim::HeadlessEditor::paste`]）
    fn paste(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.message = MessageLine::Empty;
        self.prepare(cx);
        let text = cx
            .read_from_clipboard()
            .and_then(|item| item.text())
            .unwrap_or_default();
        let pressed = self.editor.paste(&text);
        self.finish(pressed, window, cx);
    }

    /// OS のクリップボードに写し、次のキーの前に読み戻す（Vim のレジスタに入れる）
    fn write_clipboard(&mut self, text: String, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.clipboard = ClipboardState::Unread;
    }

    /// 次の同じ語を選ぶ（文書の画面と同じ）: 主の選択が空ならカーソルのある語を選び、空でなければ主の選択の文字列の
    /// 次の出現（主の選択の後ろから探し、端で頭へ回る。どの選択とも重ならないもの）を選択に足す。Vim の Normal・
    /// Visual モードでは使えない（Vim は選択を 1 つとして扱う）と知らせる
    fn select_next_occurrence(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.message = MessageLine::Empty;
        if self.refuses_find_in_preview(cx) {
            return;
        }
        if !self.editor.typing_directly() {
            let message =
                Message::new("Select Next Occurrence works only in Insert mode or with Vim off");
            self.set_notice(
                message.to_string(),
                zz_core::app::status_notice::Severity::Error,
            );
            cx.notify();
            return;
        }
        let text = self.whole_text();
        let current = self.editor.buffer().selections().clone();
        let primary = current.primary();
        let selections = if primary.is_empty() {
            let Some(word) = occurrence::word_at(&text, primary.start()) else {
                return;
            };
            Selections::single(Selection::new(word.start, word.end))
        } else {
            let ranges: Vec<_> = current.as_slice().iter().map(|s| s.range()).collect();
            let next = text.get(primary.range()).and_then(|needle| {
                occurrence::next_occurrence(&text, needle, primary.end(), &ranges)
            });
            let Some(next) = next else {
                let message = Message::new("No other occurrences");
                self.set_notice(
                    message.to_string(),
                    zz_core::app::status_notice::Severity::Info,
                );
                cx.notify();
                return;
            };
            let mut all = current.as_slice().to_vec();
            all.push(Selection::new(next.start, next.end));
            // 主の選択はそのまま（足した出現は、主の選択の後ろへ順に並ぶ）
            Selections::new(all, current.primary_index()).unwrap_or(current)
        };
        self.select(&selections, window, cx);
        // 主のカーソルでなく、足した選択が見えるようにスクロールする
        if let Some(added) = selections.as_slice().last() {
            let head = added.head();
            self.pane.update(cx, |pane, cx| pane.reveal(head, cx));
        }
    }
}
