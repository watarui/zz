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
//!
//! 置き直して重い行ができるときは、開くときと同じ決まりにする（決めるのは Core。境目をまたいだときだけ）:
//!
//! - とても長い行（[`HugeLine`]）が初めてできるなら、当てる前に尋ねる（開くときと同じ種類のダイアログ）。やめたら
//!   テキストに触れない。答えるまでにテキストが変わっていたら、置き直したものは古いので当てない
//! - 重くなる（長い行ができる・大きくなる）なら、置き換えの前に重さを決め直し、このタブが折り返さなくなるなら先に
//!   折り返しを切る（エディタコンポーネントは、折り返したまま置き換えると、新しい全文をその場で折り返す）。置き換えた
//!   あとで、開いたときと同じ知らせとログ（`document.heavy_text`）を出す。元に戻しても重さは決め直さない（編集と同じ。
//!   切ったものは切ったまま）

use std::sync::Arc;

use gpui_kit::{Context, Window};
use zz_core::app::document::{HugeLine, Verdict};
use zz_core::i18n::Message;
use zz_core::prompt::Choices;
use zz_core::transform::json::{JsonLayout, reformat, same_char};
use zz_core::vim::Event;

use super::DocumentView;
use super::editor::TextChange;
use super::notices::Shown;
use crate::actions::{CompactJson, FormatJson};
use crate::i18n::t;
use crate::prompt;
use crate::rope_text::RopeText;

/// 整形しても変わらなかったときの知らせ（英語。対訳表のキー）
const ALREADY_FORMATTED: &str = zz_core::text!("Already formatted");

/// 詰めても変わらなかったときの知らせ（英語。対訳表のキー）
const ALREADY_COMPACT: &str = zz_core::text!("Already compact");

/// とても長い行ができる前に尋ねるダイアログの題（英語。対訳表のキー。説明は [`HugeLine::reformat_detail`]）
const MAKE_A_HUGE_LINE: &str = zz_core::text!("Make a very long line?");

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

    /// テキストの全体を `layout` の形に置き直す。とても長い行が初めてできるなら、当てる前に尋ねる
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
            self.show_notice(Shown::info(&Message::new(unchanged)));
            cx.notify();
            return;
        }
        match HugeLine::after_reformat(&before, &after) {
            Some(huge) => self.ask_before_reformatting(huge, before, after, window, cx),
            None => self.apply_reformatted(&before, &after, window, cx),
        }
    }

    /// とても長い行ができるので、置き直した `after` を当てる前に尋ねる（開くときと同じ種類のダイアログ）。続けると
    /// 答えたら当てる
    fn ask_before_reformatting(
        &mut self,
        huge: HugeLine,
        before: Arc<str>,
        after: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        log::debug!(
            "document.reformat_asked longest_line_bytes={}",
            huge.bytes()
        );
        let detail = huge.reformat_detail().render(crate::i18n::language());
        let answer = prompt::ask(
            t(MAKE_A_HUGE_LINE),
            Some(&detail),
            &Choices::affirm_or_cancel(zz_core::text!("Continue")),
            window,
            cx,
        );
        let generation = self.document.generation();
        cx.spawn_in(window, async move |this, cx| {
            let go_on = answer.await.affirms();
            // タブを閉じていれば何もしない
            let _ = this.update_in(cx, |this, window, cx| {
                log::debug!("document.reformat_answered continue={go_on}");
                if !go_on {
                    return;
                }
                // 尋ねている間に打った・読み直したなら、置き直したものは古い（当てると、その変更が消える）
                if this.document.generation() != generation {
                    log::debug!("document.reformat_dropped reason=text_changed");
                    return;
                }
                // 尋ねている間に読み取り専用にした・プレビューにしたなら、ほかの編集と同じく止めて知らせる
                if this.admit_edit(cx) == Verdict::Block {
                    return;
                }
                this.apply_reformatted(&before, &after, window, cx);
            });
        })
        .detach();
    }

    /// 置き直したテキスト `after` を、`before` の全体の置き換え 1 回で当てる。重くなるなら、置き換えの前に重さを
    /// 決め直して折り返しを切り、置き換えたあとで開いたときと同じ知らせとログを出す
    fn apply_reformatted(
        &mut self,
        before: &str,
        after: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let cursor = self.shown_cursor(cx);
        let heavier = self.document.weight().after_reformat(after);
        if let Some(weight) = heavier {
            self.document.reweigh(weight);
            if !self.document.soft_wraps(&self.config) {
                self.turn_off_soft_wrap(window, cx);
            }
        }
        let change = TextChange::Replace {
            range: 0..before.len(),
            text: after,
        };
        // Insert モードで打っている途中なら、打った分と別の段にする
        if self.change_text_outside_vim(change, window, cx) == Verdict::Block {
            return;
        }
        #[cfg(test)]
        self.applied.record_reload(self.editor.read(cx));
        let mut cursor = same_char(before, cursor, after);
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
        if heavier.is_some() {
            // 色付けと不可視文字も決め直した重さに合わせ、開いたときと同じく知らせてログに書く
            self.sync_language(cx);
            self.sync_view_options(window, cx);
            self.tell_weight(cx);
        }
        cx.notify();
    }
}
