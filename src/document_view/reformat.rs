//! JSON の整形（Format JSON）と詰め（Compact JSON）: パレットから呼ぶコマンドの受け口。
//!
//! 1 行がとても長い JSON は、上流が見えている行を丸ごと組版するので重い。行の多い形に整形すれば、ふつうの
//! テキストと同じ速さで扱える。
//!
//! 全文を借りて Core の [`reformat`] で文字列とコメントの外の空白を置き直し、全体の置き換え 1 回
//! （[`DocumentView::change_text_outside_vim`]）で当てる。元に戻す 1 回で前のテキストに戻り、保存していない
//! 変更になる。全体を頼んでも、エディタコンポーネントに当てるのは本当に変わる所だけ（置き換えの道が前後の
//! 同じ所を削る）。
//!
//! - 読み取り専用のタブとプレビューの間は、ほかの編集と同じく止めて知らせる（変換もしない）
//! - 置き直しても同じなら、テキストに触れずにそう知らせる（変更の印も、元に戻す段も増えない）
//! - タブの言語は見ない（JSON と分かっていないタブでも、頼まれたら置き直す。元に戻せる）
//! - 選択があっても全体を置き直す（Visual モードは抜ける）
//! - カーソルは置き直す前と同じ字に置き（[`same_char`]）、そこが見えるようにスクロールする

use gpui_kit::{Context, Window};
use zz_core::app::document::Verdict;
use zz_core::transform::json::{JsonLayout, reformat, same_char};
use zz_core::vim::Event;

use super::DocumentView;
use super::editor::TextChange;
use super::notices::Severity;
use crate::actions::{CompactJson, FormatJson};
use crate::i18n::t;
use crate::rope_text::RopeText;

/// 整形しても変わらなかったときの知らせ（英語。対訳表のキー）
const ALREADY_FORMATTED: &str = zz_core::text!("Already formatted");

/// 詰めても変わらなかったときの知らせ（英語。対訳表のキー）
const ALREADY_COMPACT: &str = zz_core::text!("Already compact");

impl DocumentView {
    /// 整形する。字下げはこのタブのタブの幅のスペース（`:set ts` で変えていれば、その幅）
    pub(super) fn format_json(
        &mut self,
        _: &FormatJson,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let layout = JsonLayout::Pretty(self.document.tab_width(&self.config));
        self.reformat_json(layout, window, cx);
    }

    pub(super) fn compact_json(
        &mut self,
        _: &CompactJson,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.reformat_json(JsonLayout::Compact, window, cx);
    }

    /// テキストの全体を `layout` の形に置き直す
    fn reformat_json(&mut self, layout: JsonLayout, window: &mut Window, cx: &mut Context<Self>) {
        // 当てられないなら、大きいテキストを変換する前に止める
        if self.admit_edit(cx) == Verdict::Block {
            return;
        }
        let before = self.text(cx);
        let after = {
            let _span = crate::instrument::span("transform.json");
            reformat(&before, layout)
        };
        if *after == *before {
            let unchanged = match layout {
                JsonLayout::Pretty(_) => ALREADY_FORMATTED,
                JsonLayout::Compact => ALREADY_COMPACT,
            };
            self.show_notice_text(t(unchanged), Severity::Info);
            cx.notify();
            return;
        }
        let cursor = self.shown_cursor(cx);
        let change = TextChange::Replace {
            range: 0..before.len(),
            text: &after,
        };
        // Insert モードで打っている途中なら、打った分と別の段にする
        if self.change_text_outside_vim(change, window, cx) == Verdict::Block {
            return;
        }
        let mut cursor = same_char(&before, cursor, &after);
        // 置き方は元に戻したときと同じ: Vim のキーで動かしているなら、Vim に置ける所へ直してもらう（Visual モードは
        // 選択が空になったので抜ける）。終わりの改行の後ろの空の行には置かない（Vim はそこを行に数えない）
        let vim_places = !self.typing_directly() && !self.shows_table();
        if vim_places {
            cursor = self
                .vim
                .machine
                .off_trailing_line(&RopeText(self.editor.read(cx).text()), cursor);
        }
        self.place_cursor(cursor, cx);
        if vim_places {
            self.send_to_vim(Event::SelectionChanged, window, cx);
        }
        self.reveal_cursor(cx);
        cx.notify();
    }
}
