//! プレビューの中の検索（いつもの検索バーで、描いた文字を探す）。
//!
//! 検索バー（状態機械・入力欄・見た目）はテキストのときと同じものを使い、探す相手だけを描いた文字
//! （`TextViewState::rendered_text`。`**bold**` なら `bold`）に替える。大文字小文字・正規表現の切り替えもバーのまま。
//!
//! - 一致: すべての一致をテーマの `warning` で薄く、今の一致を濃く塗る（上流の `TextViewState::set_range_highlights`。
//!   レイアウトを変えずに文字の後ろを塗る）。今の一致へは `reveal_range` でプレビューを送る
//! - 選択: 状態機械が「選んでいる所」として読むのは、今の一致（`PreviewMatches::found`）か、マウスで選んだ文字
//!   （開くときと「選択で検索」が検索語にする）。一致を選んだら、マウスで選んだ文字の選択は消す（エディタで一致を
//!   選ぶと前の選択が一致に替わるのと同じく、選んでいる所を今の一致にする）。下に隠したエディタの選択は動かさない
//! - 置換: 欄とボタンはいつものまま見せて打てるが、置き換えは断って「プレビューはテキストを変えない」と知らせる
//!   （貼り付けや元に戻すと同じ知らせ）
//! - 描いた文字が変わったら（大きいテキストは裏で読む・読み直した）探し直す

use std::ops::Range;
use std::sync::Arc;

use gpui_kit::base::{RangeHighlight, RenderedText};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::text::TextViewState;
use gpui_kit::{App, Context, Entity, Subscription, Window};
use zz_core::app::document::Verdict;
use zz_core::app::find::FindEvent;
use zz_core::text::StringText;

use super::super::find_bar::FindBarEffect;
use super::super::match_marks::{CURRENT_FOUND_ALPHA, FOUND_ALPHA};
use super::super::{Body, DocumentView};
use super::PreviewPane;

/// プレビューの中の検索の覚え書き（[`PreviewPane`] が持つ）
#[derive(Default)]
pub(super) struct PreviewMatches {
    /// 今の一致（描いた文字の範囲）。状態機械が「選んでいる所」として読む
    found: Option<Range<usize>>,
    /// 最後に探した描いた文字と、その写し（同じ描いた文字なら写し直さない）
    searched: Option<(RenderedText, Arc<StringText>)>,
    /// 描いた文字が変わったのを見張る（タブの画面が作る）
    watch: Option<Subscription>,
}

impl PreviewMatches {
    /// テキストが変わった: 今の一致を忘れる（描いた文字が変わったら探し直す）
    pub(super) fn forget_found(&mut self) {
        self.found = None;
    }
}

impl PreviewPane {
    /// 今の描いた文字の写し（前に写したものと同じなら、それを使う）
    fn rendered_source(&mut self, cx: &App) -> Arc<StringText> {
        let rendered = self.state.read(cx).rendered_text();
        if let Some((searched, source)) = &self.matches.searched
            && *searched == rendered
        {
            return source.clone();
        }
        let source = Arc::new(StringText::new(rendered.as_str().to_string()));
        self.matches.searched = Some((rendered, source.clone()));
        source
    }

    /// 描いた文字が、最後に探したときから変わったか
    fn rendered_changed(&self, cx: &App) -> bool {
        self.matches
            .searched
            .as_ref()
            .is_none_or(|(searched, _)| *searched != self.state.read(cx).rendered_text())
    }

    /// 状態機械が選んだ一致を、今の一致にする。マウスで選んだ文字の選択は消す（エディタで一致を選ぶと、前の選択が
    /// 一致に替わるのと同じ。残すと [`Self::find_selection`] がいつも選んだ所を渡し、Enter・`n` `N` が選んだ所から
    /// 探し直して、同じ一致から動かない）
    fn choose_match(&mut self, found: Range<usize>, cx: &mut App) {
        self.matches.found = Some(found);
        self.state.update(cx, TextViewState::clear_selection);
    }

    /// 状態機械に渡す選択: マウスで選んだ文字があればそれ（描いた文字の範囲）、なければ今の一致
    fn find_selection(&self, cx: &App) -> Range<usize> {
        let state = self.state.read(cx);
        let selected = state
            .selected_source_range()
            .and_then(|source| state.rendered_text().range_for_source(source));
        selected
            .or_else(|| self.matches.found.clone())
            .unwrap_or_default()
    }

    /// 一致を塗り直す（`matches` のすべてを薄く、`current` を濃く）。`reveal` なら今の一致へ送る
    fn paint_matches(
        &mut self,
        matches: &[Range<usize>],
        current: Option<Range<usize>>,
        reveal: bool,
        cx: &mut Context<Self>,
    ) {
        let warning = cx.theme().warning;
        let (found, now) = (
            warning.opacity(FOUND_ALPHA),
            warning.opacity(CURRENT_FOUND_ALPHA),
        );
        let highlights: Vec<RangeHighlight> = matches
            .iter()
            .filter(|range| Some(*range) != current.as_ref())
            .map(|range| RangeHighlight::new(range.clone(), found))
            .chain(current.clone().map(|range| RangeHighlight::new(range, now)))
            .collect();
        self.state.update(cx, |state, cx| {
            // 描いた文字の範囲でないものは塗らない（描いた文字が変わる途中。探し直したら塗り直す）
            if state.set_range_highlights(highlights, cx).is_err() {
                state.clear_range_highlights(cx);
            }
            if reveal && let Some(range) = current {
                let _taken = state.reveal_range(range, cx);
            }
        });
    }

    /// 今の一致の、描いた文字（テストで確かめる）
    #[cfg(test)]
    pub(in super::super) fn found_text(&self, cx: &App) -> Option<String> {
        let range = self.matches.found.clone()?;
        let rendered = self.state.read(cx).rendered_text();
        rendered.as_str().get(range).map(str::to_string)
    }
}

impl DocumentView {
    /// プレビューで、検索バーに起きたことを渡す（探す相手は描いた文字）。置き換えは断って知らせ、
    /// [`Verdict::Block`] を返す（ボタンのログに出す）
    pub(in super::super) fn run_find_in_preview(
        &mut self,
        event: FindEvent<'_>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Verdict {
        let Body::Preview(pane) = &self.body else {
            return Verdict::Allow;
        };
        let pane = pane.clone();
        if matches!(event, FindEvent::ReplaceCurrent | FindEvent::ReplaceAll) {
            log::debug!("find bar: replacing refused in the preview");
            self.show_edit_blocked();
            cx.notify();
            return Verdict::Block;
        }
        // まだ何も探していないのに `n` `N`（`Next`）を打ったら、バーを開く
        if matches!(event, FindEvent::Next(_)) && self.find.pattern().is_empty() {
            return self.run_find_in_preview(FindEvent::Show, window, cx);
        }
        let (source, selection) = pane.update(cx, |pane, cx| {
            (pane.rendered_source(cx), pane.find_selection(cx))
        });
        let mut moved = false;
        let mut verdict = Verdict::Allow;
        for effect in self
            .find
            .handle_in(event, source.as_ref(), selection, window, cx)
        {
            match effect {
                FindBarEffect::Select(range) => {
                    pane.update(cx, |pane, cx| pane.choose_match(range, cx));
                    moved = true;
                }
                FindBarEffect::Replace { .. } => {
                    self.show_edit_blocked();
                    verdict = Verdict::Block;
                    break;
                }
                FindBarEffect::FocusEditor => self.sync_focus(window, cx),
                FindBarEffect::Notify(notice) => self.show_notice(&notice),
            }
        }
        self.paint_preview_matches(&pane, moved, cx);
        cx.notify();
        verdict
    }

    /// プレビューの一致を、検索バーの今の一致に合わせて塗り直す。バーを閉じていれば、閉じたまま `n` `N` で動いた
    /// （`moved`）ときは今の一致だけを塗り、ほかは消す（今の一致は覚えておき、`n` `N` はそこから探す）
    fn paint_preview_matches(&self, pane: &Entity<PreviewPane>, moved: bool, cx: &mut App) {
        pane.update(cx, |pane, cx| {
            let (matches, current) = match self.find.open_matches() {
                Some((matches, current)) => (
                    matches.to_vec(),
                    current.and_then(|index| matches.get(index).cloned()),
                ),
                None if moved => (Vec::new(), pane.matches.found.clone()),
                None => (Vec::new(), None),
            };
            pane.paint_matches(&matches, current, moved, cx);
        });
    }

    /// プレビューを開いたとき: 描いた文字が変わったら探し直すよう見張り、開いている検索バーを描いた文字で探し直す
    pub(super) fn start_preview_find(
        &mut self,
        pane: &Entity<PreviewPane>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let state = pane.read(cx).state.clone();
        let watch = cx.observe_in(&state, window, |this, _, window, cx| {
            this.preview_rendered_changed(window, cx);
        });
        pane.update(cx, |pane, _| pane.matches.watch = Some(watch));
        if self.find.is_open() {
            self.run_find_in_preview(FindEvent::TextChanged, window, cx);
        }
    }

    /// プレビューの描いた文字が変わったかもしれない（`TextViewState` が描き直しを頼んだ）: 変わっていて、検索バーを
    /// 開いていれば探し直す（塗るだけの描き直しでは探さない）
    fn preview_rendered_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Body::Preview(pane) = &self.body else {
            return;
        };
        if self.find.is_open() && pane.read(cx).rendered_changed(cx) {
            self.run_find_in_preview(FindEvent::TextChanged, window, cx);
        }
    }
}
