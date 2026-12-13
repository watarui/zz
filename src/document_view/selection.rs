//! 選択とカーソルの見張り。
//!
//! Vim の状態機械は、エディタコンポーネントの選択を自分が頼んだとおりだと思っている。マウスなど Vim の外で
//! 選択が変わったら、頼んだもの（[`SelectionWatch`]）と比べて見つけ、Vim・検索バー・付帯情報に知らせる。

use std::ops::Range;

use gpui_kit::{App, Context, Window};
use zz_core::app::document::DocumentEvent;
use zz_core::app::find::FindEvent;
use zz_core::vim::{Event, ModeKind};

use super::DocumentView;
use crate::rope_text::RopeText;

/// 最後に見た選択とカーソル
#[derive(Default)]
pub(super) struct SelectionWatch {
    /// 自分で（Vim の依頼などで）置いた選択範囲。これと違えば、外（マウスなど）で変わった
    expected: Range<usize>,
    /// 次に見る選択は、置いた範囲と同じでも外で選んだもの（すべてを選択。[`Self::choose_outside`]）
    chosen_outside: bool,
    /// 付帯情報に最後に知らせたカーソルの位置
    reported_cursor: usize,
}

impl SelectionWatch {
    /// 自分で置いた選択として覚える
    fn expect(&mut self, selection: Range<usize>) {
        self.expected = selection;
    }

    /// 保存しておいたカーソルの位置に戻した（付帯情報にも、もう知らせたものとして覚える）
    #[cfg(test)]
    fn restore(&mut self, offset: usize) {
        self.expected = offset..offset;
        self.reported_cursor = offset;
    }

    /// 今のカーソルを見る。最後に知らせた位置から動いていれば、その位置（付帯情報に知らせる）
    fn cursor_moved(&mut self, cursor: usize) -> Option<usize> {
        (cursor != std::mem::replace(&mut self.reported_cursor, cursor)).then_some(cursor)
    }

    /// 次に見る選択は、置いた範囲と同じでも外で選んだものとする。すべてを選択は利用者が選び直したもので、Vim が
    /// 最後の行の終わりまで選んでいて範囲が変わらなくても、最後の改行まで届く選択として Vim に知らせる
    pub(super) fn choose_outside(&mut self) {
        self.chosen_outside = true;
    }

    /// `selection` は自分で置いたものか（覚えたものは変えない）
    pub(super) fn placed(&self, selection: &Range<usize>) -> bool {
        !self.chosen_outside && *selection == self.expected
    }

    /// 今の選択を見る。自分で置いたものと違えば（外で選び直したなら同じでも）、置いたはずだった範囲（Vim の外で
    /// 変わった）。見た選択は、次から自分で置いたものとして扱う
    fn changed_from(&mut self, selection: Range<usize>) -> Option<Range<usize>> {
        let outside = std::mem::take(&mut self.chosen_outside);
        (outside || selection != self.expected)
            .then(|| std::mem::replace(&mut self.expected, selection))
    }
}

impl DocumentView {
    /// カーソルを置く（自分で置いたものとして覚える。Vim には知らせない）
    pub(super) fn place_cursor(&mut self, offset: usize, cx: &mut Context<Self>) {
        self.select(offset..offset, cx);
        self.selection.expect(offset..offset);
    }

    /// Vim の外でカーソルを置く（行と桁へ跳ぶ・差分の一覧の行へ・元に戻したあと・プレビューの行から）。Vim が置き場所を
    /// 決めるとき（[`Self::vim_places_cursor`]）は Vim に知らせ、置ける所（Normal モードなら行の最後の文字まで）に
    /// 直させる。表表示では表の側が Vim の置ける所にそろえる。Insert・置換モードでは、そのまま置いて、矢印やマウスで
    /// 動いたときと同じく入力を区切る（[`Self::moved_while_typing`]）
    pub(super) fn place_cursor_outside_vim(
        &mut self,
        offset: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let from = self.editor.read(cx).cursor();
        self.place_cursor(offset, cx);
        if self.vim_places_cursor() {
            self.send_to_vim(Event::SelectionChanged, window, cx);
        } else if offset != from {
            self.moved_while_typing(from, cx);
        }
    }

    /// 保存しておいたカーソルの位置に戻す（付帯情報にも、もう知らせたものとして覚える。テストが、開いたあとに
    /// カーソルを置くのに使う）
    #[cfg(test)]
    pub(super) fn restore_cursor(&mut self, offset: usize, cx: &mut Context<Self>) {
        self.select(offset..offset, cx);
        self.selection.restore(offset);
    }

    /// 今の選択を、自分で置いたものとして覚える（Vim の外で変わったと取り違えないように）
    pub(super) fn expect_current_selection(&mut self, cx: &App) {
        self.selection.expect(self.editor.read(cx).selected_range());
    }

    /// Vim の外（マウスなど）で選択が変わったら Vim に知らせる
    pub(super) fn check_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // ドラッグの途中では Vim に伝えない（選択を置き直すとドラッグの向きが狂う）。離したときにまとめて見る
        if self.focus.mouse_pressed() {
            return;
        }
        let (selection, cursor) = {
            let state = self.editor.read(cx);
            (state.selected_range(), state.cursor())
        };
        if let Some(cursor) = self.selection.cursor_moved(cursor) {
            self.send_document(DocumentEvent::CursorMoved(cursor), window, cx);
        }
        let Some(expected) = self.selection.changed_from(selection.clone()) else {
            return;
        };
        log::debug!("selection.changed_outside_vim from={expected:?} to={selection:?}");
        self.send_find(FindEvent::SelectionChanged, window, cx);
        // 表表示では、エディタの選択は表のカーソルを写したものなので Vim には渡さない（[`Self::vim_places_cursor`]）。
        // 置換モードは、次のキーでカーソルが動いたのに気づく
        if !self.vim_places_cursor()
            || matches!(self.vim.mode(), ModeKind::CommandLine | ModeKind::Replace)
        {
            return;
        }
        // 改行で終わるテキストの後ろの空の行（エディタコンポーネントは行として描く）へ動いても、Vim がその行を
        // 覚えていなければ（ファイルから開いただけ）、そこには入れず最後の行へ置き直す（Vim は行として数えず、`j` `G`
        // も行かない。入れると Vim が覚えて、開いた直後と動きが変わる）。
        // Insert モードでは、打って足した行かもしれないので置き直さない
        if selection.is_empty() && self.vim.mode() != ModeKind::Insert {
            let placed = {
                let text = RopeText(self.editor.read(cx).text());
                self.vim.machine.off_trailing_line(&text, selection.start)
            };
            if placed != selection.start {
                self.place_cursor(placed, cx);
            }
        }
        self.send_to_vim(Event::SelectionChanged, window, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cursor_move_is_reported_once() {
        let mut watch = SelectionWatch::default();
        assert_eq!(watch.cursor_moved(0), None);
        assert_eq!(watch.cursor_moved(5), Some(5));
        assert_eq!(watch.cursor_moved(5), None);
    }

    #[test]
    fn selection_placed_by_us_is_not_reported() {
        let mut watch = SelectionWatch::default();
        watch.expect(2..4);
        assert_eq!(watch.changed_from(2..4), None);
    }

    #[test]
    fn selection_changed_elsewhere_is_reported_once_with_expected_range() {
        let mut watch = SelectionWatch::default();
        watch.expect(2..4);
        assert_eq!(watch.changed_from(1..6), Some(2..4));
        // 見た選択は覚えるので、同じ選択のままなら 2 度は知らせない
        assert_eq!(watch.changed_from(1..6), None);
    }

    /// 外で選び直したら、範囲が置いたものと同じでも 1 度だけ知らせる
    #[test]
    fn selection_chosen_outside_is_reported_once_even_if_unchanged() {
        let mut watch = SelectionWatch::default();
        watch.expect(0..8);
        watch.choose_outside();
        assert!(!watch.placed(&(0..8)));
        assert_eq!(watch.changed_from(0..8), Some(0..8));
        assert_eq!(watch.changed_from(0..8), None);
    }

    #[test]
    fn restored_cursor_counts_as_reported() {
        let mut watch = SelectionWatch::default();
        watch.restore(7);
        assert_eq!(watch.cursor_moved(7), None);
        assert_eq!(watch.changed_from(7..7), None);
    }
}
