//! 改行で終わっていたテキストを空にしてから入れ直したものに、保存で終わりの改行を戻すか

use super::TextSource;
use super::history::Revision;

/// 改行で終わっていたテキストをすべて消して空にしてから、中身を入れ直したか（[`Self::note`] でテキストの変化を
/// 追う）。
///
/// Neovim は空でないバッファを書くとき、最後の行に改行を付ける（既定の 'fixendofline'。すべて消して空にした
/// バッファに入れ直したものでも）。zz は改行で終わらないファイルを改行なしのまま書く（設定の
/// `files.final_newline = "keep"`）が、改行で終わっていたテキストを空にしてから入れ直したものには、空にした
/// ことで落ちた改行を戻して書く（Neovim と同じ。Vim を使うときだけ）。空のままなら何も足さない。読んだ・保存した・
/// 元に戻して読んだ・保存した版に戻ったら忘れる。
///
/// 版を知らせてもらえば（[`Self::revise`]）、空にした版を覚え、元に戻してそれより前の版にいる間は戻さず、やり直して
/// その版以後に戻ったらまた戻す。元に戻してから新しく編集したら、空にした段はもうやり直せないので忘れる
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct EmptiedNewline {
    /// 最後に知ったテキストが改行で終わっていたか
    ended_with_newline: bool,
    /// 改行で終わっていたテキストを空にしたか（そのあと中身を入れても、読んだ・保存したまで覚えている）
    emptied: Emptied,
    /// 今の版（[`Self::revise`] で知る）
    current: Revision,
    /// これまでに知った中でいちばん新しい版（新しい編集と、やり直しを見分ける）
    latest: Revision,
}

/// 改行で終わっていたテキストを空にしたか
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Emptied {
    /// 空にしていない（忘れた）
    #[default]
    Never,
    /// 空にした。その版はまだ知らない（[`EmptiedNewline::note`] のあと [`EmptiedNewline::revise`] の前。版を
    /// 知らせない使い方では、このまま）
    Now,
    /// この版で空にした。今の版がこれより前（元に戻した）なら止める
    At(Revision),
}

impl EmptiedNewline {
    /// 読んだ・作ったときのテキスト
    #[must_use]
    pub fn new<T: TextSource + ?Sized>(text: &T) -> Self {
        Self {
            ended_with_newline: ends_with_newline(text),
            ..Self::default()
        }
    }

    /// テキストが変わった（版を知らせるなら、このあとで [`Self::revise`]）
    pub fn note<T: TextSource + ?Sized>(&mut self, text: &T) {
        if text.len() == 0 && self.ended_with_newline && !self.emptied() {
            self.emptied = Emptied::Now;
        }
        self.ended_with_newline = ends_with_newline(text);
    }

    /// テキストが版 `revision` になった（[`Self::note`] のあと）。空にしたばかりなら、その版を覚える。空にした版を
    /// 元に戻している間に新しく編集したら（いちばん新しい版より新しい版）、空にしたことを忘れる
    pub fn revise(&mut self, revision: Revision) {
        let edited = revision > self.latest;
        self.emptied = match self.emptied {
            Emptied::Now => Emptied::At(revision),
            Emptied::At(emptied) if edited && self.current < emptied => Emptied::Never,
            other => other,
        };
        self.current = revision;
        self.latest = self.latest.max(revision);
    }

    /// 読んだ・保存した・読んだ・保存した版に戻った: 空にしたことを忘れる（テキストの終わりと版は知ったまま）
    pub fn forget(&mut self) {
        self.emptied = Emptied::Never;
    }

    /// 保存するときに、末尾に改行を足して書くか。`open_last_line` は、テキストが空でなく、最後の行に自分の改行が
    /// ないか（改行で終わらないか、Vim が終わりの空の行を行として数えている。Neovim はその行にも改行を付ける）
    #[must_use]
    pub fn restores(self, open_last_line: bool) -> bool {
        self.emptied() && open_last_line
    }

    /// 空にしたことが効いているか（空にした版を元に戻していない）
    fn emptied(self) -> bool {
        match self.emptied {
            Emptied::Never => false,
            Emptied::Now => true,
            Emptied::At(emptied) => self.current >= emptied,
        }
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
    use crate::text::history::{EditHistory, TextPatch};
    use crate::text::{Selections, StringText};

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

    /// `edits` 回編集したテキストの版（空の履歴から。回数が多いほど新しい版）
    fn revision(edits: usize) -> Revision {
        let mut history = EditHistory::new();
        for _ in 0..edits {
            let patch = TextPatch::new(&StringText::new(String::new()), 0..0, "x");
            history.record_edit(
                vec![patch.unwrap()],
                &Selections::cursor(0),
                &Selections::cursor(1),
            );
            history.seal();
        }
        history.revision()
    }

    /// `first` のテキストから、`changes` のテキストと版（[`revision`] の回数）を順に知らせた
    fn revised(first: &str, changes: &[(&str, usize)]) -> EmptiedNewline {
        let mut memory = EmptiedNewline::new(&StringText::new(first.to_string()));
        for (text, edits) in changes {
            memory.note(&StringText::new((*text).to_string()));
            memory.revise(revision(*edits));
        }
        memory
    }

    /// 空にした版を元に戻している間は戻さず、やり直してその版以後に戻ったら（空を通らずに、入れ直したあとの版へ
    /// 戻っても）また戻す
    #[test]
    fn undoing_the_emptying_stops_restoring_until_it_is_redone() {
        assert!(revised("ab\n", &[("", 1), ("x", 2)]).restores(true));
        assert!(!revised("ab\n", &[("", 1), ("x", 2), ("ab\n", 0)]).restores(true));
        assert!(revised("ab\n", &[("", 1), ("x", 2), ("ab\n", 0), ("x", 2)]).restores(true));
        assert!(revised("ab\n", &[("", 1), ("x", 2), ("ab\n", 0), ("", 1)]).restores(true));
    }

    /// 元に戻してから新しく編集したら、空にした段はもうやり直せないので忘れる。新しく空にしたら、また覚える
    #[test]
    fn a_new_edit_after_undoing_the_emptying_forgets_it() {
        let changes = [("", 1), ("x", 2), ("ab\n", 0), ("ab", 3)];
        assert!(!revised("ab\n", &changes).restores(true));
        let mut memory = revised("ab\n", &changes);
        memory.note(&StringText::new("x".to_string()));
        memory.revise(revision(2));
        assert!(!memory.restores(true));
        assert!(revised("ab\n", &[("", 1), ("ab\n", 0), ("", 2), ("y", 3)]).restores(true));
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
