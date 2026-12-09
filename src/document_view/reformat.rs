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
use zz_core::transform::json::{JsonLayout, reformat};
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

/// 置き直しが足し引きする空白（Core の [`reformat`] が字句の間に見る 4 つ）
const fn is_blank(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\n' | b'\r')
}

/// 置き直す前の `before` の `offset` にあった字が、置き直したあとの `after` のどこにあるか。
///
/// 置き直しは字句の間の空白だけを足し引きし、字句（文字列・コメントを含む）には触らない。だから空白を除いた
/// バイトの並びは前後で同じになる。`offset` より前にある空白でないバイトを数え、`after` で同じ数だけ数えた
/// 次の空白でないバイトの所を返す（同じ字の頭なので、文字の境界）。`offset` が空白の上なら、その後ろの最初の
/// 字へ寄る（文字列の中の空白も数えないので、そこにあったカーソルも後ろの字へ寄る）。後ろに字がなければ
/// `after` の終わり
pub(super) fn same_char(before: &str, offset: usize, after: &str) -> usize {
    let head = before.as_bytes().get(..offset).unwrap_or(before.as_bytes());
    let preceding = head.iter().filter(|&&byte| !is_blank(byte)).count();
    after
        .bytes()
        .enumerate()
        .filter(|&(_, byte)| !is_blank(byte))
        .nth(preceding)
        .map_or(after.len(), |(at, _)| at)
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use zz_core::config::TabWidth;

    fn pretty() -> JsonLayout {
        JsonLayout::Pretty(TabWidth::new(2).expect("2 is a tab width"))
    }

    fn blank_char(ch: char) -> bool {
        matches!(ch, ' ' | '\t' | '\n' | '\r')
    }

    /// 字の上のカーソルは、整形したあとも同じ字の上
    #[test]
    fn cursor_on_a_character_stays_on_it() {
        let before = r#"{"a":[1,2],"b":"x"}"#;
        let after = reformat(before, pretty());
        assert_eq!(
            after,
            "{\n  \"a\": [\n    1,\n    2\n  ],\n  \"b\": \"x\"\n}"
        );
        for (offset, ch) in before.char_indices() {
            let mapped = same_char(before, offset, &after);
            assert_eq!(after[mapped..].chars().next(), Some(ch), "{offset}");
        }
    }

    /// 空白の上のカーソルは、その後ろの最初の字へ。後ろに字がなければ終わりへ
    #[test]
    fn cursor_on_blanks_moves_to_the_next_character() {
        let before = "[1,   2]\n\n";
        let after = reformat(before, JsonLayout::Compact);
        assert_eq!(after, "[1,2]\n");
        assert_eq!(same_char(before, 4, &after), 3);
        assert_eq!(same_char(before, 9, &after), after.len());
        assert_eq!(same_char(before, before.len(), &after), after.len());
        // 範囲の外は終わりへ
        assert_eq!(same_char(before, before.len() + 5, &after), after.len());
    }

    /// 文字列とコメントの中の字も、同じ字の上（中の空白は数えない）
    #[test]
    fn cursor_inside_strings_and_comments_stays_on_the_same_character() {
        let before = "{\"k\" : \"a b\", // c d\n \"z\":[ ]}";
        let after = reformat(before, pretty());
        for (offset, ch) in before.char_indices().filter(|&(_, ch)| !blank_char(ch)) {
            let mapped = same_char(before, offset, &after);
            assert_eq!(after[mapped..].chars().next(), Some(ch), "{offset}");
        }
    }

    proptest! {
        /// どの文字の境界のカーソルも、置き直したあとの文字の境界へ移り、そこにある字は、前のカーソルから後ろの
        /// 最初の空白でない字（なければ終わり）
        #[test]
        fn cursor_lands_on_the_first_character_at_or_after_it(
            before in r#"[\[\]{}:,"\\/* \t\r\na-c0-9あ]{0,40}"#,
            at in any::<prop::sample::Index>(),
            compact in any::<bool>(),
        ) {
            let boundaries: Vec<usize> = before
                .char_indices()
                .map(|(offset, _)| offset)
                .chain([before.len()])
                .collect();
            let offset = boundaries[at.index(boundaries.len())];
            let layout = if compact { JsonLayout::Compact } else { pretty() };
            let after = reformat(&before, layout);
            let mapped = same_char(&before, offset, &after);
            prop_assert!(after.is_char_boundary(mapped));
            let expected = before[offset..].chars().find(|&ch| !blank_char(ch));
            prop_assert_eq!(after[mapped..].chars().next(), expected);
        }
    }
}
