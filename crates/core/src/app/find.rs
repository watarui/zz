//! 検索・置換バー（Vim を使わないときの検索）の状態機械。
//!
//! 設計:
//! - sans-IO: [`FindBar::handle`] はテキストを [`TextSource`] で読み、選択や置換を [`FindEffect`] で返す。
//! - 入力中のパターンは不正なこともあるので、文字列はそのまま持ち、組み立てた結果を `Compiled` にまとめる。
//!   一致の一覧は組み立てられたときにしかないので、`Result` と一覧を並べずに 1 つの enum にした
//!   （Make Illegal States Unrepresentable）。
//! - バーは 1 本で、開いていれば検索欄と置換欄の 2 つをいつも出す。検索で開くか置換で開くかの違いは、
//!   どちらの欄にフォーカスするか（[`Field`]）だけ。
//! - 開いているかは `bool` でなく [`BarState`]。すべて置換した結果を当てる前に見せている（プレビュー）のも、その 1 つ。
//!
//! プレビュー（[`BarState::Previewing`]）: すべて置換したあとの全文と置き換える数を Shell に渡し
//! （[`FindEffect::ShowPreview`]）、Shell が今の全文と比べて見せる。検索語・置換文字列・大文字小文字・正規表現・
//! テキストが変わるたびに作り直す。置き換えるものがなくなっても閉じず、0 件のプレビューにする
//! （[`FindEffect::ShowEmptyPreview`]。一致が戻れば差分を出し直す）。
//! 当てる（[`FindEvent::Apply`]）ときは、見せた文字列でなく、そのときのテキストで置き換え直す
//! （返す依頼は [`FindEvent::ReplaceAll`] と同じ。置き換えるものがなければ知らせるだけで、プレビューは出したまま）。

use std::ops::Range;

use crate::i18n::Message;

use crate::pattern::match_marks::{self, MatchMark};
use crate::pattern::{
    CaseSensitivity, Direction, Pattern, PatternError, PatternKind, ReplaceAllResult,
};
use crate::text::{StringText, TextSource};

/// バーを開いているか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BarState {
    /// 閉じている
    Hidden,
    /// 検索欄と置換欄を出している
    Open,
    /// 開いていて、すべて置換した結果との差分（プレビュー）もバーの下に出している
    Previewing,
}

/// バーの入力欄
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    /// 検索語
    Pattern,
    /// 置換文字列
    Replacement,
}

/// バーへの入力
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FindEvent<'a> {
    /// バーを開いて、その欄にフォーカスする。1 行の選択があれば、それを検索語にする
    Show(Field),
    Hide,
    PatternChanged(&'a str),
    ReplacementChanged(&'a str),
    ToggleCaseSensitivity,
    ToggleRegex,
    /// 次（前）の一致を選ぶ
    Next(Direction),
    /// 選んでいる一致を置き換えて、次の一致を選ぶ
    ReplaceCurrent,
    /// すべて置換し、最後に置き換えた所の行へカーソルを置く（プレビュー中なら、プレビューも閉じる。
    /// 置き換えるものがなければ知らせるだけ）
    ReplaceAll,
    /// すべて置換した結果を、当てる前に見せる（プレビュー。もう見せていれば作り直す）。
    /// 置き換えるものがなければ知らせる（プレビューを出していなければ出さない。出していれば 0 件のまま）
    Preview,
    /// プレビュー中: すべて置換して、プレビューを閉じる（見せた文字列でなく、そのときのテキストで置き換える）。
    /// 置き換えるものがなければ（0 件のプレビュー）知らせるだけで、プレビューは出したまま。
    /// プレビュー中でなければ何もしない
    Apply,
    /// プレビューだけを閉じる（バーは開いたまま。プレビュー中でなければ何もしない）
    HidePreview,
    /// 選択中の文字列を検索語にする
    UseSelection,
    /// テキストが変わった（一致を数え直す）
    TextChanged,
    /// 選択が変わった（何番目の一致かを合わせる）
    SelectionChanged,
}

/// バーが Shell にしてほしいこと
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FindEffect {
    /// 範囲を選んで、見える位置までスクロールする
    Select(Range<usize>),
    /// テキストを置き換える（元に戻す履歴に積む）
    Replace {
        range: Range<usize>,
        text: String,
    },
    /// 入力欄にフォーカスを置いて、中身を全部選ぶ（検索欄の中身は今の検索語にそろえる）
    FocusField(Field),
    FocusEditor,
    /// すべて置換した結果との差分を見せる（もう見せていれば作り直す）。`text` は置き換えたあとの全文、
    /// `count` は置き換える数。比べる元（今の全文）は Shell が持っている
    ShowPreview {
        text: String,
        count: usize,
    },
    /// 置き換えるものがない（0 件の）プレビューにする（一致がない・正規表現が読めない。差分の行は出さない）
    ShowEmptyPreview,
    /// プレビューを閉じる
    HidePreview,
    Notify(FindNotice),
    /// できない操作だったことを知らせる
    Beep,
}

/// ステータスバーに出す知らせ
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FindNotice {
    NotFound,
    Replaced(usize),
}

impl FindNotice {
    /// 利用者に見せる文（Shell が今の言語にする）
    #[must_use]
    pub fn message(self) -> Message {
        match self {
            Self::NotFound => Message::new("Not found"),
            Self::Replaced(count) => crate::message!("{} replaced", count),
        }
    }
}

/// 英語の文
impl std::fmt::Display for FindNotice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.message())
    }
}

/// 組み立てたクエリと一致の一覧
#[derive(Debug, Clone)]
enum Compiled {
    Ready {
        query: Pattern,
        matches: Vec<Range<usize>>,
        /// 選んでいる一致の番号
        current: Option<usize>,
    },
    Invalid(PatternError),
}

#[derive(Debug, Clone)]
pub struct FindBar {
    state: BarState,
    pattern: String,
    replacement: String,
    pattern_kind: PatternKind,
    case: CaseSensitivity,
    query: Compiled,
}

impl Default for FindBar {
    fn default() -> Self {
        Self::new()
    }
}

impl FindBar {
    #[must_use]
    pub fn new() -> Self {
        let kind = PatternKind::default();
        let case = CaseSensitivity::default();
        Self {
            state: BarState::Hidden,
            pattern: String::new(),
            replacement: String::new(),
            pattern_kind: kind,
            case,
            query: build("", kind, case),
        }
    }

    /// 開いているか
    #[must_use]
    pub fn state(&self) -> BarState {
        self.state
    }

    #[must_use]
    pub fn pattern(&self) -> &str {
        &self.pattern
    }

    #[must_use]
    pub fn replacement(&self) -> &str {
        &self.replacement
    }

    #[must_use]
    pub fn pattern_kind(&self) -> PatternKind {
        self.pattern_kind
    }

    #[must_use]
    pub fn case_sensitivity(&self) -> CaseSensitivity {
        self.case
    }

    /// 今のテキストでの一致
    #[must_use]
    pub fn matches(&self) -> &[Range<usize>] {
        match &self.query {
            Compiled::Ready { matches, .. } => matches,
            Compiled::Invalid(_) => &[],
        }
    }

    /// 選んでいる一致の番号（0 始まり）
    #[must_use]
    pub fn current(&self) -> Option<usize> {
        match &self.query {
            Compiled::Ready { current, .. } => *current,
            Compiled::Invalid(_) => None,
        }
    }

    /// Tab・Shift-Tab で `from` の欄から移る先。開いていれば、いつももう一方の欄（欄は 2 つなので、どちらのキーでも
    /// 2 つの欄の間をめぐる）。閉じていれば移らない（`None`）
    #[must_use]
    pub fn next_field(&self, from: Field) -> Option<Field> {
        match self.state {
            BarState::Hidden => None,
            BarState::Open | BarState::Previewing => Some(match from {
                Field::Pattern => Field::Replacement,
                Field::Replacement => Field::Pattern,
            }),
        }
    }

    /// 開いていれば、見えている行（`lines`。0 始まりで終わりを含まない）にかかる一致を前から多くても `limit` 個、
    /// 選んでいる一致を今いる一致にして返す（画面が塗る。閉じていれば空）。
    ///
    /// 一致はテキスト全体で数えたもの（バーの「1/3」と同じ）から二分探索で取り出すので、手間は見えている一致の
    /// 数で決まる。範囲は重ならず昇順
    #[must_use]
    pub fn marks<T: TextSource + ?Sized>(
        &self,
        text: &T,
        lines: Range<usize>,
        limit: usize,
    ) -> Vec<MatchMark> {
        self.marks_within(text, lines, &(0..usize::MAX), limit)
    }

    /// [`Self::marks`] のうち、`bytes`（テキスト全体のバイトオフセット）にかかる一致だけ（前から `limit` 個）。
    /// 1 行がとても長いテキストで、画面が見えている所の近くだけを頼む
    #[must_use]
    pub fn marks_within<T: TextSource + ?Sized>(
        &self,
        text: &T,
        lines: Range<usize>,
        bytes: &Range<usize>,
        limit: usize,
    ) -> Vec<MatchMark> {
        if self.state == BarState::Hidden {
            return Vec::new();
        }
        let Compiled::Ready {
            matches, current, ..
        } = &self.query
        else {
            return Vec::new();
        };
        let Some(span) = match_marks::line_span(text, lines) else {
            return Vec::new();
        };
        let span = span.start.max(bytes.start)..span.end.min(bytes.end);
        let first = matches.partition_point(|range| range.end <= span.start);
        let end = matches
            .partition_point(|range| range.start < span.end)
            .max(first)
            .min(first.saturating_add(limit));
        let current = current
            .filter(|index| (first..end).contains(index))
            .and_then(|index| matches.get(index).cloned());
        match_marks::marks(&matches[first..end], current)
    }

    /// パターンが正規表現として読めないときのエラー
    #[must_use]
    pub fn error(&self) -> Option<&PatternError> {
        match &self.query {
            Compiled::Ready { .. } => None,
            Compiled::Invalid(error) => Some(error),
        }
    }

    pub fn handle<T: TextSource + ?Sized>(
        &mut self,
        event: FindEvent<'_>,
        text: &T,
        selection: Range<usize>,
    ) -> Vec<FindEffect> {
        match event {
            FindEvent::Show(field) => {
                // プレビュー中に開き直したなら、プレビューは出したまま（選択から検索語が変われば作り直す）
                if self.state == BarState::Hidden {
                    self.state = BarState::Open;
                }
                if let Some(selected) = single_line(text, &selection) {
                    self.pattern = self.escape(&selected);
                }
                self.rebuild();
                self.refresh(text, &selection);
                let mut effects = vec![FindEffect::FocusField(field)];
                effects.extend(self.refresh_preview(text));
                effects
            }
            FindEvent::Hide => {
                let mut effects: Vec<FindEffect> = self.close_preview().into_iter().collect();
                self.state = BarState::Hidden;
                self.rebuild();
                effects.push(FindEffect::FocusEditor);
                effects
            }
            FindEvent::PatternChanged(pattern) => {
                pattern.clone_into(&mut self.pattern);
                self.incremental(text, &selection)
            }
            FindEvent::ReplacementChanged(replacement) => {
                replacement.clone_into(&mut self.replacement);
                self.refresh_preview(text).into_iter().collect()
            }
            FindEvent::ToggleCaseSensitivity => {
                self.case = match self.case {
                    CaseSensitivity::Insensitive => CaseSensitivity::Sensitive,
                    CaseSensitivity::Sensitive => CaseSensitivity::Insensitive,
                };
                self.incremental(text, &selection)
            }
            FindEvent::ToggleRegex => {
                self.pattern_kind = match self.pattern_kind {
                    PatternKind::Literal => PatternKind::Regex,
                    PatternKind::Regex => PatternKind::Literal,
                };
                self.incremental(text, &selection)
            }
            FindEvent::Next(direction) => self.next(text, &selection, direction),
            FindEvent::ReplaceCurrent => self.replace_current(text, selection),
            FindEvent::ReplaceAll => self.replace_all(text),
            FindEvent::Preview => self.preview(text),
            FindEvent::Apply => match self.state {
                BarState::Previewing => self.replace_all(text),
                BarState::Hidden | BarState::Open => Vec::new(),
            },
            FindEvent::HidePreview => self.close_preview().into_iter().collect(),
            FindEvent::UseSelection => {
                let Some(selected) = single_line(text, &selection) else {
                    return vec![FindEffect::Beep];
                };
                self.pattern = self.escape(&selected);
                self.rebuild();
                self.refresh(text, &selection);
                self.refresh_preview(text).into_iter().collect()
            }
            FindEvent::TextChanged => {
                if self.state != BarState::Hidden {
                    self.refresh(text, &selection);
                }
                self.refresh_preview(text).into_iter().collect()
            }
            FindEvent::SelectionChanged => {
                if let Compiled::Ready {
                    matches, current, ..
                } = &mut self.query
                {
                    *current = matches.iter().position(|range| *range == selection);
                }
                Vec::new()
            }
        }
    }

    /// 正規表現のときは、選択した文字列を文字どおりに探せるように逃がす
    fn escape(&self, selected: &str) -> String {
        match self.pattern_kind {
            PatternKind::Literal => selected.to_string(),
            PatternKind::Regex => regex::escape(selected),
        }
    }

    /// パターンと設定からクエリを組み立て直す（一致は空にする）
    fn rebuild(&mut self) {
        self.query = build(&self.pattern, self.pattern_kind, self.case);
    }

    /// 一致を数え直し、選択と同じ一致を選んでいることにする
    fn refresh<T: TextSource + ?Sized>(&mut self, text: &T, selection: &Range<usize>) {
        if let Compiled::Ready {
            query,
            matches,
            current,
        } = &mut self.query
        {
            *matches = query.find_all(&text.whole());
            *current = matches.iter().position(|range| range == selection);
        }
    }

    /// 入力に合わせて、選択の位置から後ろの最初の一致を選ぶ（なければ先頭の一致）。プレビュー中なら作り直す
    fn incremental<T: TextSource + ?Sized>(
        &mut self,
        text: &T,
        selection: &Range<usize>,
    ) -> Vec<FindEffect> {
        self.rebuild();
        self.refresh(text, selection);
        let select = self.select_from(selection);
        select
            .into_iter()
            .chain(self.refresh_preview(text))
            .collect()
    }

    /// 選択の位置から後ろの最初の一致（なければ先頭の一致）を選ぶ（一致がなければ `None`）
    fn select_from(&mut self, selection: &Range<usize>) -> Option<FindEffect> {
        let Compiled::Ready {
            matches, current, ..
        } = &mut self.query
        else {
            return None;
        };
        let index = matches
            .iter()
            .position(|range| range.start >= selection.start)
            .unwrap_or(0);
        let found = matches.get(index)?;
        *current = Some(index);
        Some(FindEffect::Select(found.clone()))
    }

    fn next<T: TextSource + ?Sized>(
        &mut self,
        text: &T,
        selection: &Range<usize>,
        direction: Direction,
    ) -> Vec<FindEffect> {
        let Compiled::Ready { query, .. } = &self.query else {
            return vec![FindEffect::Beep];
        };
        let origin = match direction {
            Direction::Forward => selection.start + selection.len().max(1),
            Direction::Backward => selection.start,
        };
        let all = text.whole();
        let Some(found) = query.find_next(&all, origin.min(all.len()), direction) else {
            return vec![FindEffect::Notify(FindNotice::NotFound)];
        };
        self.refresh(text, &found);
        vec![FindEffect::Select(found)]
    }

    fn replace_current<T: TextSource + ?Sized>(
        &mut self,
        text: &T,
        selection: Range<usize>,
    ) -> Vec<FindEffect> {
        let Compiled::Ready { query, .. } = &self.query else {
            return vec![FindEffect::Beep];
        };
        let all = text.whole();
        let replacement = query.replacement(&self.replacement);
        let Some(replaced) = query.replace_at(&all, selection.clone(), &replacement) else {
            // 一致を選んでいなければ、まず次の一致を選ぶ
            return self.next(text, &selection, Direction::Forward);
        };
        let inserted = replaced
            .text
            .get(replaced.replaced_range.clone())
            .unwrap_or_default()
            .to_string();
        // 置き換えたあとのテキストで、置き換えた箇所の後ろから次を探す
        let next = query
            .find_next(
                &replaced.text,
                replaced.replaced_range.end,
                Direction::Forward,
            )
            .map(FindEffect::Select);
        std::iter::once(FindEffect::Replace {
            range: selection,
            text: inserted,
        })
        .chain(next)
        .collect()
    }

    /// すべて置換する（全文を 1 回で置き換えるので、元に戻すのも 1 回）。プレビュー中なら、置き換える前に閉じる。
    /// カーソルは、最後に置き換えた所の行の最初の空白でない文字へ（Neovim の `:%s` と同じ。置換文字列に改行が
    /// あれば、その後ろの行。[`crate::vim::first_non_blank_at`]）。
    /// 置き換えるものがなければ知らせるだけ（プレビュー中なら、0 件のプレビューを出したまま）
    fn replace_all<T: TextSource + ?Sized>(&mut self, text: &T) -> Vec<FindEffect> {
        match self.replaced_all(text) {
            Ok(result) => {
                let replaced = StringText::new(result.text);
                let last_end = result.last_replaced.map_or(0, |last| last.end);
                let cursor = crate::vim::first_non_blank_at(&replaced, last_end);
                self.close_preview()
                    .into_iter()
                    .chain([
                        FindEffect::Replace {
                            range: 0..text.len(),
                            text: replaced.into_string(),
                        },
                        FindEffect::Select(cursor..cursor),
                        FindEffect::Notify(FindNotice::Replaced(result.count)),
                    ])
                    .collect()
            }
            Err(nothing) => vec![nothing],
        }
    }

    /// すべて置換した結果を見せる。置き換えるものがなければ知らせる（見せていなければ見せない。見せていれば、
    /// 作り直すたびに 0 件のプレビューにしているので、そのまま）。閉じていれば何もしない
    fn preview<T: TextSource + ?Sized>(&mut self, text: &T) -> Vec<FindEffect> {
        if self.state == BarState::Hidden {
            return Vec::new();
        }
        match self.replaced_all(text) {
            Ok(result) => {
                self.state = BarState::Previewing;
                vec![show_preview(result)]
            }
            Err(nothing) => vec![nothing],
        }
    }

    /// プレビュー中なら、今の検索語・置換文字列・テキストで作り直す。置き換えるものがなくなっていれば、閉じずに
    /// 0 件のプレビューにする（一致が戻れば差分を出し直す。打っている途中で一致がなくなるたびに知らせはしない。
    /// 数は検索欄に、読めない正規表現は誤りとしてバーに出ている）
    fn refresh_preview<T: TextSource + ?Sized>(&mut self, text: &T) -> Option<FindEffect> {
        if self.state != BarState::Previewing {
            return None;
        }
        Some(match self.replaced_all(text) {
            Ok(result) => show_preview(result),
            Err(_) => FindEffect::ShowEmptyPreview,
        })
    }

    /// プレビュー中なら閉じる（バーは開いたまま）
    fn close_preview(&mut self) -> Option<FindEffect> {
        (self.state == BarState::Previewing).then(|| {
            self.state = BarState::Open;
            FindEffect::HidePreview
        })
    }

    /// 今のテキストをすべて置換した結果。置き換えるものがなければ、そのことの知らせ方
    /// （読めない正規表現なら [`FindEffect::Beep`]、一致がなければ「見つからない」）
    fn replaced_all<T: TextSource + ?Sized>(
        &self,
        text: &T,
    ) -> Result<ReplaceAllResult, FindEffect> {
        let Compiled::Ready { query, .. } = &self.query else {
            return Err(FindEffect::Beep);
        };
        let result = query.replace_all(&text.whole(), &query.replacement(&self.replacement));
        if result.count == 0 {
            return Err(FindEffect::Notify(FindNotice::NotFound));
        }
        Ok(result)
    }
}

/// すべて置換した結果を見せる依頼
fn show_preview(result: ReplaceAllResult) -> FindEffect {
    FindEffect::ShowPreview {
        text: result.text,
        count: result.count,
    }
}

fn build(pattern: &str, kind: PatternKind, case: CaseSensitivity) -> Compiled {
    match Pattern::new(pattern, kind, case) {
        Ok(query) => Compiled::Ready {
            query,
            matches: Vec::new(),
            current: None,
        },
        Err(error) => Compiled::Invalid(error),
    }
}

/// 選択が空でなく 1 行に収まっていれば、その文字列
fn single_line<T: TextSource + ?Sized>(text: &T, selection: &Range<usize>) -> Option<String> {
    if selection.is_empty() {
        return None;
    }
    let selected = text.slice(selection.clone());
    (!selected.is_empty() && !selected.contains('\n')).then_some(selected)
}

#[cfg(test)]
#[expect(
    clippy::single_range_in_vec_init,
    reason = "一致する範囲が 1 つだけの期待値を書く"
)]
mod tests {
    use super::*;
    use crate::pattern::match_marks::MatchMarkKind;

    /// テキストと選択を持ち、バーの `FindEffect` を当てていく
    struct Harness {
        bar: FindBar,
        text: StringText,
        selection: Range<usize>,
    }

    impl Harness {
        fn new(text: &str) -> Self {
            Self {
                bar: FindBar::new(),
                text: StringText::new(text),
                selection: 0..0,
            }
        }

        fn send(&mut self, event: FindEvent<'_>) -> Vec<FindEffect> {
            self.bar.handle(event, &self.text, self.selection.clone())
        }

        /// 選択を変えて、バーに知らせる
        fn select(&mut self, range: Range<usize>) {
            self.selection = range;
            self.send(FindEvent::SelectionChanged);
        }
    }

    #[test]
    fn selects_first_match_while_typing() {
        let mut h = Harness::new("a1 a2 a3");
        assert_eq!(
            h.send(FindEvent::Show(Field::Pattern)),
            [FindEffect::FocusField(Field::Pattern)]
        );
        assert_eq!(
            h.send(FindEvent::PatternChanged("a")),
            [FindEffect::Select(0..1)]
        );
        assert_eq!(h.bar.matches().len(), 3);
        assert_eq!(h.bar.current(), Some(0));
    }

    #[test]
    fn typing_selects_match_after_cursor() {
        let mut h = Harness::new("ab ab ab");
        h.select(4..4);
        assert_eq!(
            h.send(FindEvent::PatternChanged("ab")),
            [FindEffect::Select(6..8)]
        );
        h.select(7..7);
        // 後ろになければ先頭に戻る
        assert_eq!(
            h.send(FindEvent::PatternChanged("ab")),
            [FindEffect::Select(0..2)]
        );
    }

    #[test]
    fn next_and_previous() {
        let mut h = Harness::new("a1 a2 a3");
        h.send(FindEvent::Show(Field::Pattern));
        h.send(FindEvent::PatternChanged("a"));
        h.select(0..1);
        assert_eq!(
            h.send(FindEvent::Next(Direction::Forward)),
            [FindEffect::Select(3..4)]
        );
        h.select(3..4);
        assert_eq!(h.bar.current(), Some(1));
        assert_eq!(
            h.send(FindEvent::Next(Direction::Backward)),
            [FindEffect::Select(0..1)]
        );
    }

    #[test]
    fn notifies_when_not_found() {
        let mut h = Harness::new("abc");
        h.send(FindEvent::PatternChanged("x"));
        assert_eq!(
            h.send(FindEvent::Next(Direction::Forward)),
            [FindEffect::Notify(FindNotice::NotFound)]
        );
    }

    /// 置換で開いても、1 行の選択を検索語にする。フォーカスは置換欄に頼む
    #[test]
    fn opens_with_selected_text() {
        let mut h = Harness::new("x.y x.y");
        h.selection = 0..3;
        h.send(FindEvent::ToggleRegex);
        assert_eq!(
            h.send(FindEvent::Show(Field::Replacement)),
            [FindEffect::FocusField(Field::Replacement)]
        );
        // 正規表現なら記号を逃がす
        assert_eq!(h.bar.pattern(), r"x\.y");
        assert_eq!(h.bar.matches(), [0..3, 4..7]);
        assert_eq!(h.bar.current(), Some(0));
        assert_eq!(h.bar.state(), BarState::Open);
    }

    #[test]
    fn multiline_selection_is_not_used_as_pattern() {
        let mut h = Harness::new("ab\ncd");
        h.selection = 1..4;
        h.send(FindEvent::Show(Field::Pattern));
        assert_eq!(h.bar.pattern(), "");
        assert_eq!(h.send(FindEvent::UseSelection), [FindEffect::Beep]);
        h.selection = 3..5;
        assert_eq!(h.send(FindEvent::UseSelection), []);
        assert_eq!(h.bar.pattern(), "cd");
    }

    #[test]
    fn replace_then_select_next() {
        let mut h = Harness::new("cat cat");
        h.send(FindEvent::Show(Field::Replacement));
        h.send(FindEvent::PatternChanged("cat"));
        h.send(FindEvent::ReplacementChanged("dog"));
        h.select(0..3);
        assert_eq!(
            h.send(FindEvent::ReplaceCurrent),
            [
                FindEffect::Replace {
                    range: 0..3,
                    text: "dog".to_string()
                },
                FindEffect::Select(4..7),
            ]
        );
    }

    #[test]
    fn selects_next_without_replacing_if_no_match_selected() {
        let mut h = Harness::new("cat cat");
        h.send(FindEvent::PatternChanged("cat"));
        h.select(1..1);
        assert_eq!(
            h.send(FindEvent::ReplaceCurrent),
            [FindEffect::Select(4..7)]
        );
    }

    #[test]
    fn replace_with_regex_references() {
        let mut h = Harness::new("a@b");
        h.send(FindEvent::ToggleRegex);
        h.send(FindEvent::PatternChanged(r"(\w)@(\w)"));
        h.send(FindEvent::ReplacementChanged("$2 at $1"));
        h.select(0..3);
        assert_eq!(
            h.send(FindEvent::ReplaceCurrent),
            [FindEffect::Replace {
                range: 0..3,
                text: "b at a".to_string()
            }]
        );
    }

    #[test]
    fn replace_all_matches() {
        let mut h = Harness::new("a-a-a");
        h.send(FindEvent::PatternChanged("a"));
        h.send(FindEvent::ReplacementChanged("b"));
        let effects = h.send(FindEvent::ReplaceAll);
        assert_eq!(
            effects,
            [
                FindEffect::Replace {
                    range: 0..5,
                    text: "b-b-b".to_string()
                },
                FindEffect::Select(0..0),
                FindEffect::Notify(FindNotice::Replaced(3)),
            ]
        );
        assert_eq!(FindNotice::Replaced(3).to_string(), "3 replaced");
        h.send(FindEvent::PatternChanged("z"));
        assert_eq!(
            h.send(FindEvent::ReplaceAll),
            [FindEffect::Notify(FindNotice::NotFound)]
        );
    }

    /// すべて置換したあとのカーソルは、最後に置き換えた所の行の最初の空白でない文字（Neovim の `:%s` と同じ。
    /// 期待値は `nvim --clean --headless` で確かめた）: 空白だけの行なら最後の空白、置換文字列や一致に改行があれば
    /// 置き換えた所の終わりの行、改行で終わるテキストの後ろの空の行になるなら 1 つ上の行
    #[test]
    fn replace_all_puts_the_cursor_on_the_first_non_blank_of_the_last_replaced_line() {
        let cursor = |text: &str, pattern: &str, replacement: &str| {
            let mut h = Harness::new(text);
            h.send(FindEvent::ToggleRegex);
            h.send(FindEvent::PatternChanged(pattern));
            h.send(FindEvent::ReplacementChanged(replacement));
            let effects = h.send(FindEvent::ReplaceAll);
            let replaced = effects.iter().find_map(|effect| match effect {
                FindEffect::Replace { text, .. } => Some(text.clone()),
                _ => None,
            });
            let selected = effects.iter().find_map(|effect| match effect {
                FindEffect::Select(range) => Some(range.clone()),
                _ => None,
            });
            (replaced.unwrap_or_default(), selected)
        };
        // 最後に置き換えた行の字下げの後ろ（前の行・カーソルの前後によらない）
        assert_eq!(
            cursor("xx mark\nl2\n   mark here\nl4\n", "mark", "done"),
            ("xx done\nl2\n   done here\nl4\n".into(), Some(14..14))
        );
        assert_eq!(
            cursor("mark\nl2\n\tmark\n", "mark", "done"),
            ("done\nl2\n\tdone\n".into(), Some(9..9))
        );
        // 空白だけの行になったら最後の空白
        assert_eq!(
            cursor("a\n  mark\n", "mark", ""),
            ("a\n  \n".into(), Some(3..3))
        );
        // 置換文字列の改行の後ろの行
        assert_eq!(
            cursor("a mark\nb\n", "mark", "x\n  y"),
            ("a x\n  y\nb\n".into(), Some(6..6))
        );
        // 行をまたぐ一致は、置き換えた所の終わりの行（つないだ行）
        assert_eq!(
            cursor("a mark\nl2\n   b mark\nl4\n", "mark\nl", "Z"),
            ("a Z2\n   b Z4\n".into(), Some(8..8))
        );
        // 改行で終わるテキストの後ろの空の行になるなら、1 つ上の行
        assert_eq!(
            cursor("  a\nmark\n", "mark\n", ""),
            ("  a\n".into(), Some(2..2))
        );
    }

    #[test]
    fn invalid_regex_holds_error() {
        let mut h = Harness::new("a(");
        h.send(FindEvent::ToggleRegex);
        assert_eq!(h.send(FindEvent::PatternChanged("(")), []);
        assert!(matches!(
            h.bar.error(),
            Some(PatternError::InvalidPattern { pattern, .. }) if pattern == "("
        ));
        assert_eq!(h.bar.matches(), [] as [Range<usize>; 0]);
        assert_eq!(
            h.send(FindEvent::Next(Direction::Forward)),
            [FindEffect::Beep]
        );
        // 文字どおりに戻せば探せる
        assert_eq!(h.send(FindEvent::ToggleRegex), [FindEffect::Select(1..2)]);
        assert!(h.bar.error().is_none());
    }

    #[test]
    fn toggle_case_sensitivity() {
        let mut h = Harness::new("A a");
        h.send(FindEvent::PatternChanged("a"));
        assert_eq!(h.bar.matches().len(), 2);
        h.send(FindEvent::ToggleCaseSensitivity);
        assert_eq!(h.bar.matches(), [2..3]);
    }

    /// バーの切り替えと入力は、画面に出すために読み出せる
    #[test]
    fn bar_state_can_be_read_back() {
        let mut h = Harness::new("a");
        assert_eq!(h.bar.case_sensitivity(), CaseSensitivity::Insensitive);
        assert_eq!(h.bar.pattern_kind(), PatternKind::Literal);
        h.send(FindEvent::ToggleCaseSensitivity);
        h.send(FindEvent::ToggleRegex);
        h.send(FindEvent::ReplacementChanged("b"));
        assert_eq!(h.bar.case_sensitivity(), CaseSensitivity::Sensitive);
        assert_eq!(h.bar.pattern_kind(), PatternKind::Regex);
        assert_eq!(h.bar.replacement(), "b");
    }

    #[test]
    fn recounts_on_text_change_while_open() {
        let mut h = Harness::new("a");
        h.send(FindEvent::Show(Field::Pattern));
        h.send(FindEvent::PatternChanged("a"));
        h.text = StringText::new("aaa");
        h.send(FindEvent::TextChanged);
        assert_eq!(h.bar.matches().len(), 3);
        assert_eq!(h.send(FindEvent::Hide), [FindEffect::FocusEditor]);
        assert_eq!(h.bar.state(), BarState::Hidden);
        assert_eq!(h.bar.matches(), [] as [Range<usize>; 0]);
        // 閉じている間は数えない
        h.text = StringText::new("aaaa");
        h.send(FindEvent::TextChanged);
        assert_eq!(h.bar.matches(), [] as [Range<usize>; 0]);
        assert_eq!(h.bar.pattern(), "a");
    }

    /// 開いていれば（検索で開いても置換で開いても）、Tab・Shift-Tab でいつも 2 つの欄の間をめぐる
    /// （もう一方の欄へ移る）。閉じていれば移らない
    #[test]
    fn tab_cycles_through_the_two_fields_whenever_open() {
        let mut h = Harness::new("a");
        let moves =
            |bar: &FindBar| [Field::Pattern, Field::Replacement].map(|from| bar.next_field(from));
        let cycle = [Some(Field::Replacement), Some(Field::Pattern)];
        assert_eq!(moves(&h.bar), [None; 2], "閉じている");
        h.send(FindEvent::Show(Field::Pattern));
        assert_eq!(moves(&h.bar), cycle, "検索で開いた");
        h.send(FindEvent::Hide);
        assert_eq!(moves(&h.bar), [None; 2], "閉じた");
        h.send(FindEvent::Show(Field::Replacement));
        assert_eq!(moves(&h.bar), cycle, "置換で開いた");
    }

    // MARK: プレビュー

    /// 置換で開いて、検索語 `cat` と置換文字列 `dog` を打ったバー
    fn replacing(text: &str) -> Harness {
        let mut h = Harness::new(text);
        h.send(FindEvent::Show(Field::Replacement));
        h.send(FindEvent::PatternChanged("cat"));
        h.send(FindEvent::ReplacementChanged("dog"));
        h
    }

    /// すべて置換した結果（全文と数）を見せる依頼
    fn shown(text: &str, count: usize) -> FindEffect {
        FindEffect::ShowPreview {
            text: text.to_string(),
            count,
        }
    }

    /// すべて置換したあとの全文と置き換える数を見せる（テキストは変えない）。もう一度頼めば作り直す。
    /// プレビュー中もバーは開いている扱い（Tab で 2 つの欄をめぐり、一致を塗る）
    #[test]
    fn preview_shows_the_text_after_replacing_all() {
        let mut h = replacing("cat x cat");
        assert_eq!(h.send(FindEvent::Preview), [shown("dog x dog", 2)]);
        assert_eq!(h.bar.state(), BarState::Previewing);
        assert_eq!(h.send(FindEvent::Preview), [shown("dog x dog", 2)]);
        assert_eq!(h.bar.next_field(Field::Replacement), Some(Field::Pattern));
        assert_eq!(h.bar.next_field(Field::Pattern), Some(Field::Replacement));
        assert_eq!(marked(&h, 0..1).len(), 2);
    }

    /// 置き換えるものがなければ見せずに知らせる（一致がない・読めない正規表現）。閉じていれば何もしない
    #[test]
    fn preview_without_anything_to_replace_only_notifies() {
        let mut h = replacing("dog");
        assert_eq!(
            h.send(FindEvent::Preview),
            [FindEffect::Notify(FindNotice::NotFound)]
        );
        assert_eq!(h.bar.state(), BarState::Open);
        h.send(FindEvent::ToggleRegex);
        h.send(FindEvent::PatternChanged("("));
        assert_eq!(h.send(FindEvent::Preview), [FindEffect::Beep]);
        assert_eq!(h.bar.state(), BarState::Open);
        h.send(FindEvent::Hide);
        assert_eq!(h.send(FindEvent::Preview), []);
        assert_eq!(h.bar.state(), BarState::Hidden);
    }

    /// プレビュー中に置換文字列・大文字小文字・検索語・正規表現・テキストが変わったら、作り直す
    /// （検索語などは、今までどおり一致を選んでから）
    #[test]
    fn preview_is_rebuilt_when_the_inputs_or_the_text_change() {
        let mut h = replacing("cat Cat");
        h.send(FindEvent::Preview);
        assert_eq!(
            h.send(FindEvent::ReplacementChanged("cow")),
            [shown("cow cow", 2)]
        );
        assert_eq!(
            h.send(FindEvent::ToggleCaseSensitivity),
            [FindEffect::Select(0..3), shown("cow Cat", 1)]
        );
        assert_eq!(
            h.send(FindEvent::PatternChanged("C.t")),
            [FindEffect::ShowEmptyPreview],
            "文字どおりの `C.t` はない"
        );
        assert_eq!(
            h.send(FindEvent::PatternChanged("Cat")),
            [FindEffect::Select(4..7), shown("cat cow", 1)]
        );
        assert_eq!(
            h.send(FindEvent::ToggleRegex),
            [FindEffect::Select(4..7), shown("cat cow", 1)]
        );
        assert_eq!(
            h.send(FindEvent::PatternChanged("C.t")),
            [FindEffect::Select(4..7), shown("cat cow", 1)]
        );
        h.text = StringText::new("Cat Cut Cat");
        assert_eq!(h.send(FindEvent::TextChanged), [shown("cow cow cow", 3)]);
        assert_eq!(h.bar.state(), BarState::Previewing);
    }

    /// プレビュー中に置き換えるものがなくなっても（検索語・テキストが変わった・正規表現が読めなくなった）、
    /// 知らせず、閉じずに 0 件のプレビューにする。一致が戻れば差分を出し直す
    #[test]
    fn preview_stays_empty_while_nothing_is_left_to_replace() {
        let mut h = replacing("cat");
        h.send(FindEvent::Preview);
        assert_eq!(
            h.send(FindEvent::PatternChanged("cow")),
            [FindEffect::ShowEmptyPreview]
        );
        assert_eq!(h.bar.state(), BarState::Previewing);
        assert_eq!(
            h.send(FindEvent::PatternChanged("cat")),
            [FindEffect::Select(0..3), shown("dog", 1)],
            "一致が戻った"
        );
        h.text = StringText::new("dog");
        assert_eq!(
            h.send(FindEvent::TextChanged),
            [FindEffect::ShowEmptyPreview]
        );
        h.text = StringText::new("cat");
        assert_eq!(h.send(FindEvent::TextChanged), [shown("dog", 1)]);
        h.send(FindEvent::ToggleRegex);
        assert_eq!(
            h.send(FindEvent::PatternChanged("(")),
            [FindEffect::ShowEmptyPreview],
            "読めない正規表現（誤りはバーに出ている）"
        );
        assert_eq!(h.bar.state(), BarState::Previewing);
        assert_eq!(
            h.send(FindEvent::PatternChanged("(c)at")),
            [FindEffect::Select(0..3), shown("dog", 1)]
        );
    }

    /// 0 件のプレビューの間: 当てる・すべて置換・もう一度見せるは、置き換えずに知らせるだけ（一致なしのときの
    /// すべて置換と同じ）。プレビューは出したまま
    #[test]
    fn nothing_to_apply_in_an_empty_preview_only_notifies() {
        let mut h = replacing("cat");
        h.send(FindEvent::Preview);
        h.send(FindEvent::PatternChanged("cow"));
        let not_found = [FindEffect::Notify(FindNotice::NotFound)];
        assert_eq!(h.send(FindEvent::Apply), not_found);
        assert_eq!(h.send(FindEvent::ReplaceAll), not_found);
        assert_eq!(h.send(FindEvent::Preview), not_found);
        assert_eq!(h.bar.state(), BarState::Previewing);
        h.send(FindEvent::ToggleRegex);
        h.send(FindEvent::PatternChanged("("));
        assert_eq!(h.send(FindEvent::Apply), [FindEffect::Beep]);
        assert_eq!(h.bar.state(), BarState::Previewing);
    }

    /// Esc（`HidePreview`）はプレビューだけを閉じ、バーは開いたまま。もう 1 回の Esc（`Hide`）でバーを閉じる。
    /// プレビュー中にバーを閉じれば（閉じるボタン）、プレビューも閉じる
    #[test]
    fn hiding_the_preview_keeps_the_bar_open() {
        let mut h = replacing("cat");
        h.send(FindEvent::Preview);
        assert_eq!(h.send(FindEvent::HidePreview), [FindEffect::HidePreview]);
        assert_eq!(h.bar.state(), BarState::Open);
        assert_eq!(
            h.send(FindEvent::HidePreview),
            [],
            "プレビュー中でなければ何もしない"
        );
        assert_eq!(h.send(FindEvent::Hide), [FindEffect::FocusEditor]);
        assert_eq!(h.bar.state(), BarState::Hidden);
        h.send(FindEvent::Show(Field::Replacement));
        h.send(FindEvent::Preview);
        assert_eq!(
            h.send(FindEvent::Hide),
            [FindEffect::HidePreview, FindEffect::FocusEditor]
        );
        assert_eq!(h.bar.state(), BarState::Hidden);
    }

    /// 当てる（Enter・Apply のボタン）: プレビューを閉じて、すべて置換する（置き換えと知らせは `ReplaceAll` と同じ）。
    /// 見せた文字列でなく、そのときのテキストで置き換え直す。プレビュー中でなければ何もしない
    #[test]
    fn apply_replaces_all_in_the_current_text_and_closes_the_preview() {
        let mut h = replacing("cat cat");
        assert_eq!(h.send(FindEvent::Apply), [], "プレビュー中でない");
        h.send(FindEvent::Preview);
        // 見せたあとでテキストが変わった（変わった知らせが届く前でも、当てるのはそのときのテキスト）
        h.text = StringText::new("cat cat cat");
        assert_eq!(
            h.send(FindEvent::Apply),
            [
                FindEffect::HidePreview,
                FindEffect::Replace {
                    range: 0..11,
                    text: "dog dog dog".to_string()
                },
                FindEffect::Select(0..0),
                FindEffect::Notify(FindNotice::Replaced(3)),
            ]
        );
        assert_eq!(h.bar.state(), BarState::Open);
        assert_eq!(h.send(FindEvent::Apply), [], "閉じたあと");
    }

    /// プレビュー中のすべて置換（ボタン）も、当てるのと同じ（プレビューを閉じて置き換える）
    #[test]
    fn replace_all_while_previewing_also_closes_the_preview() {
        let mut h = replacing("cat");
        h.send(FindEvent::Preview);
        assert_eq!(
            h.send(FindEvent::ReplaceAll),
            [
                FindEffect::HidePreview,
                FindEffect::Replace {
                    range: 0..3,
                    text: "dog".to_string()
                },
                FindEffect::Select(0..0),
                FindEffect::Notify(FindNotice::Replaced(1)),
            ]
        );
        assert_eq!(h.bar.state(), BarState::Open);
    }

    /// プレビュー中に開き直しても（Cmd-F）、プレビューは出したまま。選択から検索語が変われば作り直す
    /// （選択を検索語にする Cmd-E も同じ）
    #[test]
    fn reopening_while_previewing_keeps_the_preview() {
        let mut h = replacing("cat cow");
        h.send(FindEvent::Preview);
        h.selection = 4..7;
        assert_eq!(
            h.send(FindEvent::Show(Field::Pattern)),
            [FindEffect::FocusField(Field::Pattern), shown("cat dog", 1)]
        );
        assert_eq!(h.bar.state(), BarState::Previewing);
        h.selection = 0..3;
        assert_eq!(h.send(FindEvent::UseSelection), [shown("dog cow", 1)]);
    }

    /// 塗る一致を（範囲, 種類）で
    fn marked(h: &Harness, lines: Range<usize>) -> Vec<(Range<usize>, MatchMarkKind)> {
        h.bar
            .marks(&h.text, lines, 100)
            .into_iter()
            .map(|mark| (mark.range, mark.kind))
            .collect()
    }

    /// 開いて語があれば、見えている行の一致を塗り、選んでいる一致を濃くする。選択が一致から離れたら、どれも同じ色。
    /// 閉じたら塗らない
    #[test]
    fn marks_the_visible_matches_and_the_selected_one() {
        use MatchMarkKind::{Current, Match};
        let mut h = Harness::new("a1 a2\na3\na4\n");
        assert_eq!(marked(&h, 0..9), [], "開いていない");
        h.send(FindEvent::Show(Field::Pattern));
        assert_eq!(marked(&h, 0..9), [], "語がない");
        h.send(FindEvent::PatternChanged("a"));
        assert_eq!(
            marked(&h, 0..9),
            [
                (0..1, Current),
                (3..4, Match),
                (6..7, Match),
                (9..10, Match)
            ]
        );
        assert_eq!(marked(&h, 1..2), [(6..7, Match)], "見えている行だけ");
        assert_eq!(marked(&h, 4..9), [], "テキストの外");
        h.select(6..7);
        assert_eq!(
            marked(&h, 1..3),
            [(6..7, Current), (9..10, Match)],
            "選んだ一致"
        );
        h.select(7..7);
        assert_eq!(marked(&h, 1..2), [(6..7, Match)], "選択が一致から離れた");
        assert_eq!(h.bar.marks(&h.text, 0..9, 2).len(), 2, "多くても limit 個");
        let within = |bytes: Range<usize>| -> Vec<Range<usize>> {
            let marks = h.bar.marks_within(&h.text, 0..9, &bytes, 100);
            marks.into_iter().map(|mark| mark.range).collect()
        };
        assert_eq!(within(4..7), [6..7], "バイトの範囲にかかる一致だけ");
        assert_eq!(within(3..10), [3..4, 6..7, 9..10]);
        assert!(within(4..6).is_empty(), "かかる一致がない");
        h.send(FindEvent::Hide);
        assert_eq!(marked(&h, 0..9), [], "閉じた");
    }

    /// 大文字小文字と正規表現の切り替えに従う。読めない正規表現なら塗らない
    #[test]
    fn marks_follow_the_case_and_regex_toggles() {
        use MatchMarkKind::{Current, Match};
        let mut h = Harness::new("A a.b ab");
        h.send(FindEvent::Show(Field::Pattern));
        h.send(FindEvent::PatternChanged("a"));
        assert_eq!(
            marked(&h, 0..1),
            [(0..1, Current), (2..3, Match), (6..7, Match)]
        );
        h.send(FindEvent::ToggleCaseSensitivity);
        assert_eq!(marked(&h, 0..1), [(2..3, Current), (6..7, Match)]);
        h.send(FindEvent::PatternChanged("a."));
        assert_eq!(marked(&h, 0..1), [(2..4, Current)]);
        h.send(FindEvent::ToggleRegex);
        assert_eq!(marked(&h, 0..1), [(2..4, Current), (6..8, Match)]);
        h.send(FindEvent::PatternChanged("a("));
        assert_eq!(marked(&h, 0..1), []);
    }

    proptest::proptest! {
        /// 塗るのは、見えている行にかかる一致（バーが数えた一致のうち）そのままで、今いる一致は、選択が見えている
        /// 一致のどれかと同じときだけ、その一致 1 つ
        #[test]
        fn marks_are_the_visible_matches_with_the_selected_one_current(
            text in "[ab\\n]{0,30}",
            pattern in "[ab]{1,2}",
            first in 0usize..6,
            len in 0usize..6,
            pick in 0usize..10,
        ) {
            let mut h = Harness::new(&text);
            h.send(FindEvent::Show(Field::Pattern));
            h.send(FindEvent::PatternChanged(&pattern));
            let all = h.bar.matches().to_vec();
            if let Some(chosen) = all.get(pick) {
                h.select(chosen.clone());
            } else {
                h.select(pick..pick);
            }
            let lines = first..first + len;
            let marked = h.bar.marks(&h.text, lines.clone(), 100);
            let expected: Vec<Range<usize>> = match_marks::line_span(&h.text, lines)
                .map_or_else(Vec::new, |span| {
                    all.iter()
                        .filter(|range| range.end > span.start && range.start < span.end)
                        .cloned()
                        .collect()
                });
            let painted: Vec<Range<usize>> = marked.iter().map(|mark| mark.range.clone()).collect();
            proptest::prop_assert_eq!(&painted, &expected);
            let current: Vec<Range<usize>> = marked
                .iter()
                .filter(|mark| mark.kind == MatchMarkKind::Current)
                .map(|mark| mark.range.clone())
                .collect();
            let selected: Vec<Range<usize>> =
                expected.iter().filter(|range| **range == h.selection).cloned().collect();
            proptest::prop_assert_eq!(current, selected);
        }
    }

    #[test]
    fn ranges_are_byte_offsets() {
        let mut h = Harness::new("あい😀い");
        assert_eq!(
            h.send(FindEvent::PatternChanged("い")),
            [FindEffect::Select(3..6)]
        );
        h.select(3..6);
        assert_eq!(
            h.send(FindEvent::Next(Direction::Forward)),
            [FindEffect::Select(10..13)]
        );
    }
}
