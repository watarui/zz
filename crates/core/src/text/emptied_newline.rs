//! 改行で終わっていたテキストを空にしてから入れ直したものに、保存で終わりの改行を戻すか

use super::TextSource;

/// 改行で終わっていたテキストをすべて消して空にしてから、中身を入れ直したか（[`Self::note`] でテキストの変化を
/// 追う）。
///
/// Neovim は空でないバッファを書くとき、最後の行に改行を付ける（既定の 'fixendofline'。すべて消して空にした
/// バッファに入れ直したものでも）。zz は改行で終わらないファイルを改行なしのまま書く（設定の
/// `files.final_newline = "keep"`）が、改行で終わっていたテキストを空にしてから入れ直したものには、空にした
/// ことで落ちた改行を戻して書く（Neovim と同じ。Vim を使うときだけ）。空のままなら何も足さない。読んだ・保存した・
/// 元に戻して読んだ・保存した版に戻ったら忘れる
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct EmptiedNewline {
    /// 最後に知ったテキストが改行で終わっていたか
    ended_with_newline: bool,
    /// 改行で終わっていたテキストが空になった（そのあと中身を入れても、読んだ・保存したまで覚えている）
    emptied: bool,
}

impl EmptiedNewline {
    /// 読んだ・作ったときのテキスト
    #[must_use]
    pub fn new<T: TextSource + ?Sized>(text: &T) -> Self {
        Self {
            ended_with_newline: ends_with_newline(text),
            emptied: false,
        }
    }

    /// テキストが変わった
    pub fn note<T: TextSource + ?Sized>(&mut self, text: &T) {
        if text.len() == 0 && self.ended_with_newline {
            self.emptied = true;
        }
        self.ended_with_newline = ends_with_newline(text);
    }

    /// 読んだ・保存した・読んだ・保存した版に戻った: 空にしたことを忘れる（テキストの終わりは [`Self::note`] で
    /// 知ったまま）
    pub fn forget(&mut self) {
        self.emptied = false;
    }

    /// 保存するときに、末尾に改行を足して書くか。`open_last_line` は、テキストが空でなく、最後の行に自分の改行が
    /// ないか（改行で終わらないか、Vim が終わりの空の行を行として数えている。Neovim はその行にも改行を付ける）
    #[must_use]
    pub const fn restores(self, open_last_line: bool) -> bool {
        self.emptied && open_last_line
    }
}

/// 改行で終わるか（空のテキストは終わらない）
fn ends_with_newline<T: TextSource + ?Sized>(text: &T) -> bool {
    let last = text.line_count() - 1;
    last > 0 && text.line_start(last) == text.len()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::StringText;

    fn after(texts: &[&str]) -> EmptiedNewline {
        let mut memory = EmptiedNewline::new(&StringText::new(texts[0].to_string()));
        for text in &texts[1..] {
            memory.note(&StringText::new((*text).to_string()));
        }
        memory
    }

    #[test]
    fn restores_the_newline_of_a_text_emptied_and_filled_again() {
        assert!(after(&["ab\n", "", "x"]).restores(true));
        // 空にしたあと何度変えても
        assert!(after(&["ab\n", "", "x", "", "y"]).restores(true));
        // 最後の行に改行があれば足さない
        assert!(!after(&["ab\n", "", "x\n"]).restores(false));
    }

    #[test]
    fn keeps_a_text_that_did_not_end_with_a_newline() {
        assert!(!after(&["ab", "", "x"]).restores(true));
        assert!(!after(&["ab\n", "ab", "", "x"]).restores(true));
        assert!(!after(&["ab\n", "abc\n"]).restores(true));
        let mut memory = after(&["ab\n", "", "x"]);
        memory.forget();
        assert!(!memory.restores(true));
    }
}
