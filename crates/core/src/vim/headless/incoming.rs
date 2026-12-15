//! 外から届く行（`:r` で読んだファイル・外部コマンドの出力と、`:{範囲}!` の出力）を、テキストに当てる。
//!
//! ファイルを読むのと外部コマンドを動かすのは呼ぶ側（Shell）。呼ぶ側は、Vim の依頼（[`VimEffect::InsertLines`]・
//! [`VimEffect::FilterThroughExternal`]）を受けたら、[`HeadlessEditor::incoming_insertion`]・
//! [`HeadlessEditor::incoming_filter`] で頼みを作って持っておき、届いた中身と一緒に [`HeadlessEditor::receive_lines`]
//! に渡す。待っている間に打てるので、届いたときに、まだ同じ所に当てられるかを確かめる。

use std::ops::Range;

use crate::config::KeyStyle;
use crate::text::history::SavedLines;
use crate::text::{RopeText, TextSource as _};
use crate::transform::command_output::{
    fit_filter_output, inserted_lines, moved_through, still_insertable,
};
use crate::vim::VimEffect;

use super::{Editing, HeadlessEditor};

/// 外から届く行を当てる頼み（[`HeadlessEditor::receive_lines`]）。頼んだときのテキストを覚えておき、届いたときに、
/// 待っている間にテキストが変わっていないかを確かめる
pub struct IncomingLines(Incoming);

/// 何を当てるか
enum Incoming {
    /// `:r`: 届いた中身を `at`（行の境目）に行として差し込む（`newline_before` なら、改行で終わらない最後の行の
    /// 後ろなので前に改行を足す）。`before` は頼んだときのテキスト（Rope の写し）
    Insert {
        before: RopeText,
        at: usize,
        newline_before: bool,
    },
    /// `:{範囲}!`: `range` の行（頼んだときの中身は `input`）を、届いた出力で置き換える
    Filter { range: Range<usize>, input: String },
}

impl IncomingLines {
    /// 外部コマンドの標準入力に渡すもの（`:{範囲}!` は範囲の行。`:r` は空）
    #[must_use]
    pub fn input(&self) -> &str {
        match &self.0 {
            Incoming::Insert { .. } => "",
            Incoming::Filter { input, .. } => input,
        }
    }
}

/// 届いた行を当てた結果（[`HeadlessEditor::receive_lines`]）
pub enum Received {
    /// 当てた（入力と同じ出力のフィルタは、テキストを変えずに、やり直せる段だけを捨てた）。中身は当てなかった依頼
    Applied(Vec<VimEffect>),
    /// 待っている間にテキストが変わった（日本語入力で変換している途中も）ので、当てなかった。呼ぶ側が知らせる
    Stale,
    /// テキストを変える操作を止めている（[`Editing::Blocked`]）ので、当てなかった。呼ぶ側が知らせる
    Blocked,
}

impl HeadlessEditor {
    /// `:r` の依頼（[`VimEffect::InsertLines`] の `at` と `newline_before`）を受けた: 届いた中身を `at` に行として
    /// 差し込む頼みを作る（今のテキストを覚える）
    #[must_use]
    pub fn incoming_insertion(&self, at: usize, newline_before: bool) -> IncomingLines {
        IncomingLines(Incoming::Insert {
            before: self.buffer.text().clone(),
            at,
            newline_before,
        })
    }

    /// `:{範囲}!` の依頼（[`VimEffect::FilterThroughExternal`] の `range`）を受けた: 範囲の行を、届いた出力で置き換える
    /// 頼みを作る（範囲の今の中身を覚える。外部コマンドの標準入力に渡すのも、この中身: [`IncomingLines::input`]）
    #[must_use]
    pub fn incoming_filter(&self, range: Range<usize>) -> IncomingLines {
        let input = self.buffer.text().slice(range.clone());
        IncomingLines(Incoming::Filter { range, input })
    }

    /// 外から届いた中身 `content` を、頼み `incoming` のとおりに当てる（元に戻す 1 回分）。
    ///
    /// - 当てないとき: 日本語入力で変換している途中（変換中の文字は、まだ履歴に入っていない）と、待っている間に
    ///   差し込む所より前が変わった・置き換える行が変わったとき（[`Received::Stale`]）。止めているとき
    ///   （[`Received::Blocked`]）
    /// - `:r` は、中身の末尾の改行 1 つを行の区切りとみなして、行として差し込む（[`inserted_lines`]）。`:{範囲}!` は、
    ///   出力の末尾を範囲の末尾に合わせて置き換える（[`fit_filter_output`]）。入力と同じ出力なら、テキストを変えずに
    ///   やり直せる段を捨てる（Neovim は何も変えなくても段を作り、やり直せる段を捨てる）
    /// - Vim の Insert・置換モードで打っている途中なら、打った分とも、あとで打つ分とも別の段にし、カーソルは打っている
    ///   所のまま（前に入れた分だけずらす）。ほかは、差し込んだ最初の行・置き換えた範囲の頭
    pub fn receive_lines(&mut self, incoming: IncomingLines, content: &str) -> Received {
        if self.buffer.composition().is_some() {
            return Received::Stale;
        }
        let from = self.selection();
        let typing = self.typing_cursor();
        let mut requests = Vec::new();
        let cursor = match incoming.0 {
            Incoming::Insert {
                before,
                at,
                newline_before,
            } => {
                if !still_insertable(&before, self.buffer.text(), at, newline_before) {
                    return Received::Stale;
                }
                if self.editing == Editing::Blocked {
                    return Received::Blocked;
                }
                let insertion = inserted_lines(content, at, newline_before);
                self.write_outside_vim(at..at, &insertion.text, &mut requests);
                typing.map_or(insertion.cursor, |typing| {
                    moved_through(typing, &(at..at), insertion.text.len())
                })
            }
            Incoming::Filter { range, input } => {
                if self.buffer.text().slice(range.clone()) != input {
                    return Received::Stale;
                }
                if self.editing == Editing::Blocked {
                    return Received::Blocked;
                }
                let output = fit_filter_output(content.to_string(), input.ends_with('\n'));
                if output == input {
                    self.buffer.history_mut().drop_redo();
                } else {
                    self.write_outside_vim(range.clone(), &output, &mut requests);
                }
                typing.map_or(range.start, |typing| {
                    moved_through(typing, &range, output.len())
                })
            }
        };
        self.set_cursor(cursor);
        // 選択が変わったら、Vim の外で動いたと知らせる（GUI の選択の見張りと同じ）
        if self.selection() != from {
            requests.extend(self.tell_selection_changed());
        }
        Received::Applied(requests)
    }

    /// Vim の Insert・置換モードで打っている途中なら、打っている所（主の選択の動く側の端）
    fn typing_cursor(&self) -> Option<usize> {
        (self.keys == KeyStyle::Vim && self.mode().types_text())
            .then(|| self.buffer.selections().primary().head())
    }

    /// Vim の外から届いた行で、`range` を `text` に置き換える（元に戻す 1 回分）。Vim の Insert・置換モードで打って
    /// いる途中なら、打った分とも、あとで打つ分とも別の段にし、Vim には入力がここで切れたと知らせる（知らせないと、
    /// Vim が覚えている入力の始まりが置き換えでずれて、`.` が置き換えた所まで繰り返す）。当てなかった依頼は
    /// `requests` に足す
    fn write_outside_vim(
        &mut self,
        range: Range<usize>,
        text: &str,
        requests: &mut Vec<VimEffect>,
    ) {
        let from = self.buffer.selections().primary().head();
        self.buffer.seal();
        self.cut_typing_step(from, requests);
        self.write(range, text, SavedLines::Changed);
        self.buffer.seal();
        self.groups.cut(self.buffer.history_mut());
    }
}
