//! 検索・置換バー（エディタの上に出す）。
//!
//! 状態は `zz-core` の状態機械（`zz_core::app::find::FindBar`）。[`FindBarView`] がそれと入力欄をまとめて持つ。
//! 入力欄・ボタンからの入力を [`FindEvent`] にして渡し、返った依頼（[`FindEffect`]）のうちバーの中で
//! 済むものは [`FindBarView::handle`] が当て、エディタや知らせに触れるものは [`FindBarEffect`] として
//! [`DocumentView`] に返す。
//!
//! バーは 1 本で、開いていればいつも 2 行（1 行目が検索欄、2 行目が置換欄）。置換は検索の別名で、どちらで開いても
//! 検索欄にフォーカスする（置換欄へは Tab で移る。表表示の `/` も同じバー）。ウインドウが狭いときは入力欄が縮む
//! （ボタンは縮めない）。
//!
//! 置換の行は、置換欄と `Replace`（今の一致を置き換えて次の一致を選ぶ。置換欄の Enter も同じ）・`Replace All` の
//! ボタン。置換欄の Cmd-Enter（Linux は Ctrl-Enter）は何もしない。Esc でバーを閉じる。置き換えても（最後の一致を
//! 置き換えて、次に選ぶ一致がなくても）フォーカスは置換欄のままで、続けて打てる。
//!
//! 一致の数（「2/5」）は、状態機械が頼んだら（[`FindEffect::Count`]）裏で数えて返す（[`FindBarView::count`]）。
//! 頼み直したら前の数えは捨てる。大きいテキストでは少し待ってから数え始める（打っている間は数えない）。
//! 数えるのは上限（[`COUNT_LIMIT`]）までで、それより多ければ `20000+` と出す。
//!
//! 数えた一致は、スクロールバーの溝（ルーラー。overview ruler）の真ん中の 3 分の 1（レーン `Center`）にも、
//! 本文の一致の塗りと同じ色のマークとして出す（[`FindBarView::sync_ruler`]。描くのは gpui-kit）。出すのは、数えた
//! 上限までの一致だけ。近い一致は、Core が数えるときに 1 つのマークにまとめておく（まとめた一致の間はルーラーの上で
//! 1 ピクセルに満たない。[`zz_core::app::find::RULER_RESOLUTION`]）。数え直しを待っている間は、前のマーク（上流が編集に追従させたもの）のまま。バーを閉じたら
//! 放す。プレビューの一致（描いた文字の位置）は出さない。
//!
//! 開いた・閉じた・一致を選んだ・すべて置換した・ボタンを押した（断らなかったか断ったか）は、`find_bar.` で始まる debug の
//! ログに 1 行ずつ書く（画面のない動作確認がログで確かめる）。書くのは件数・行と列・欄やボタンの名前だけで、
//! 検索語・置換文字列・テキストの中身は書かない。打つたびに検索語が変わって一致を選び直すときは書かない。
//! 状態機械に渡した Event と返った Effect は `find_bar.handled` の行に書く（検索語・置換文字列は伏せた形。打つたびに
//! 来るものは trace だけ。[`FindBarView::handle_logged`]）

use std::collections::VecDeque;
use std::ops::Range;
use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::base::input::{
    OverviewRulerDecoration, OverviewRulerDecorationCollection, OverviewRulerLane, RopeExt as _,
};
use gpui_kit::component::{
    ActiveTheme, Disableable as _, Selectable as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{EditorState, Input, InputEvent, InputState},
    v_flex,
};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, Hsla, InteractiveElement as _,
    IntoElement as _, ParentElement, Pixels, Styled, Subscription, Task, TestSupportExt as _,
    Window, div, px,
};
use zz_core::app::document::{LARGE_TEXT_BYTES, Verdict};
use zz_core::app::find::{
    BarState, COUNT_LIMIT, Field, FindBar, FindEffect, FindEvent, FindNotice, count,
};
use zz_core::i18n::Message;
use zz_core::pattern::match_marks::MatchMark;
use zz_core::pattern::{CaseSensitivity, Direction, Pattern, PatternKind};
use zz_core::text::TextSource;
use zz_core::user_text::UserText;
use zz_core::vim::{ModeKind, Vim};

use super::editor::TextChange;
use super::notices::Shown;
use super::shared_text::{SharedSource, TextCopy};
use super::{DocumentView, Translate};
use crate::actions::{
    CloseFind, FIND_BAR_CONTEXT, FindNext, FindPrevious, FocusNextFindField,
    FocusPreviousFindField, OpenFind, OpenReplace, UseSelectionForFind,
};
use crate::i18n::{t, tf};
use crate::registry::OnCommand as _;
use crate::rope_text::RopeText;

/// 検索語・置換文字列の入力欄を包む要素の ID（押してフォーカスを移すテストに使う）
pub(super) const PATTERN_ID: &str = "find-pattern";
pub(super) const REPLACEMENT_ID: &str = "find-replacement";

/// 入力欄の幅（ウインドウが狭いときは、これより縮む）
const FIELD_WIDTH: Pixels = px(320.);

/// 大きい（[`LARGE_TEXT_BYTES`] を超える）テキストで、一致を数え始めるまで待つ時間。続けて打っている間は、
/// 頼み直すたびに前の数えを捨てるので、打ち終わってから 1 回だけ数える
pub(super) const COUNT_DELAY: Duration = Duration::from_millis(150);

/// 検索バーが [`DocumentView`] に頼むこと（effects as data）。
///
/// バーの中で済むこと（入力欄に検索語を入れてフォーカスを置く）は [`FindBarView::handle`] が済ませ、
/// エディタ・フォーカスの置き場所・知らせに触れることだけを返す
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum FindBarEffect {
    /// 範囲を選んで、見える位置までスクロールする
    Select(Range<usize>),
    /// テキストを置き換える（読み取り専用なら止める）
    Replace {
        range: Range<usize>,
        text: UserText,
    },
    /// フォーカスをエディタ側へ戻す
    FocusEditor,
    Notify(FindNotice),
}

/// 検索・置換バー: 状態機械と、検索語・置換文字列の入力欄
pub(super) struct FindBarView {
    machine: FindBar,
    pattern: Entity<InputState>,
    replacement: Entity<InputState>,
    /// 裏で一致を数えている仕事（持ち替える・捨てると、前の仕事はやめる）
    counting: Option<Task<()>>,
    /// ルーラーに出している一致のマーク（出していなければ `None`）
    ruler: Option<MatchRuler>,
}

/// ルーラー（スクロールバーの溝）に出している一致のマーク
struct MatchRuler {
    marks: OverviewRulerDecorationCollection,
    /// 出したときの色（配色が変わったら出し直す）
    color: Hsla,
}

impl FindBarView {
    /// 入力欄を作る（中身が変わったら状態機械に渡し、Enter で次を探す・置き換える）
    pub(super) fn new(
        window: &mut Window,
        cx: &mut Context<DocumentView>,
    ) -> (Self, [Subscription; 2]) {
        let pattern = cx.new(|cx| InputState::new(window, cx));
        let replacement = cx.new(|cx| InputState::new(window, cx));
        let subscriptions = [
            cx.subscribe_in(
                &pattern,
                window,
                |this, input, event: &InputEvent, window, cx| match event {
                    InputEvent::Change => {
                        let pattern = input.read(cx).value();
                        this.send_find(
                            FindEvent::PatternChanged(UserText::new(&pattern)),
                            window,
                            cx,
                        );
                    }
                    InputEvent::PressEnter { shift, .. } => {
                        let direction = if *shift {
                            Direction::Backward
                        } else {
                            Direction::Forward
                        };
                        this.send_find(FindEvent::Enter(direction), window, cx);
                    }
                    _ => {}
                },
            ),
            cx.subscribe_in(
                &replacement,
                window,
                |this, input, event: &InputEvent, window, cx| match event {
                    InputEvent::Change => {
                        let replacement = input.read(cx).value();
                        this.send_find(
                            FindEvent::ReplacementChanged(UserText::new(&replacement)),
                            window,
                            cx,
                        );
                    }
                    // Enter・Shift-Enter は 1 つ置換
                    InputEvent::PressEnter {
                        secondary: false, ..
                    } => {
                        this.send_find(FindEvent::ReplaceCurrent, window, cx);
                    }
                    // Cmd-Enter（Linux は Ctrl-Enter。入力欄が `secondary` で知らせる）は何もしない（置き換えない）
                    InputEvent::PressEnter {
                        secondary: true, ..
                    }
                    | InputEvent::Focus
                    | InputEvent::Blur => {}
                },
            ),
        ];
        let bar = Self {
            machine: FindBar::new(),
            pattern,
            replacement,
            counting: None,
            ruler: None,
        };
        bar.label_inputs(t, window, cx);
        (bar, subscriptions)
    }

    /// 入力欄の案内を入れる（`label` は英語の文を今の言語にする関数。設定を読み直して言語が変わったときにも呼ぶ）
    pub(super) fn label_inputs(&self, label: Translate, window: &mut Window, cx: &mut App) {
        self.pattern.update(cx, |input, cx| {
            input.set_placeholder(label(zz_core::text!("Find")), window, cx);
        });
        self.replacement.update(cx, |input, cx| {
            input.set_placeholder(label(zz_core::text!("Replace")), window, cx);
        });
    }

    /// 入力欄の案内（テストで確かめる）
    #[cfg(test)]
    pub(super) fn placeholders(&self, cx: &App) -> Vec<gpui_kit::SharedString> {
        [&self.pattern, &self.replacement]
            .into_iter()
            .map(|input| input.read(cx).presentation().placeholder().clone())
            .collect()
    }

    /// 開いているか（[`BarState`]）
    pub(super) fn state(&self) -> BarState {
        self.machine.state()
    }

    /// 開いているか
    pub(super) fn is_open(&self) -> bool {
        self.state() != BarState::Hidden
    }

    /// 開いていれば、見えている行（`lines`）の一致のうち `bytes` にかかるもの。選んでいる一致を今いる一致にする
    /// （検索の一致の塗りが読む）
    pub(super) fn marks<T: TextSource + ?Sized>(
        &self,
        text: &T,
        lines: Range<usize>,
        bytes: &Range<usize>,
        limit: usize,
    ) -> Vec<MatchMark> {
        self.machine.marks_within(text, lines, bytes, limit)
    }

    /// 検索語・置換文字列の入力欄のどちらかが、フォーカスを持って変換中か（日本語入力などで確定前の文字がある）
    pub(super) fn is_composing(&self, window: &Window, cx: &App) -> bool {
        [&self.pattern, &self.replacement].into_iter().any(|input| {
            let input = input.read(cx);
            input.is_composing() && gpui_kit::Focusable::focus_handle(input, cx).is_focused(window)
        })
    }

    /// フォーカスのある入力欄の中身（場面が日本語入力の文字を入れる）
    #[cfg(feature = "scene-player")]
    pub(super) fn focused_input(&self, window: &Window, cx: &App) -> Option<&Entity<InputState>> {
        self.focused_field(window, cx).map(|field| match field {
            Field::Pattern => &self.pattern,
            Field::Replacement => &self.replacement,
        })
    }

    /// フォーカスのある入力欄
    fn focused_field(&self, window: &Window, cx: &App) -> Option<Field> {
        let focused = |input: &Entity<InputState>| {
            gpui_kit::Focusable::focus_handle(input.read(cx), cx).is_focused(window)
        };
        if focused(&self.pattern) {
            Some(Field::Pattern)
        } else if focused(&self.replacement) {
            Some(Field::Replacement)
        } else {
            None
        }
    }

    /// Tab・Shift-Tab: 検索の欄と置換の欄の間をめぐる（欄は 2 つなので、どちらのキーでももう一方の欄へ）
    fn move_field(&self, window: &mut Window, cx: &mut App) {
        let next = self
            .focused_field(window, cx)
            .and_then(|from| self.machine.next_field(from));
        let input = match next {
            Some(Field::Pattern) => &self.pattern,
            Some(Field::Replacement) => &self.replacement,
            None => return,
        };
        input.update(cx, |input, cx| input.focus(window, cx));
    }

    /// 開いていれば、今のテキストでの一致（昇順）と選んでいる一致の番号（表の検索の色付けが読む）。
    /// 数え直しを待っている間は空（前の検索語・テキストの一致で、違う所を塗らない）
    pub(super) fn open_matches(&self) -> Option<(&[Range<usize>], Option<usize>)> {
        self.is_open().then(|| {
            if self.machine.is_counted() {
                (self.machine.matches(), self.machine.current())
            } else {
                (&[][..], None)
            }
        })
    }

    /// ルーラーの一致のマークを、今の状態にそろえる（`color` は本文の一致の塗りの色）。閉じていれば放す。開いていて、
    /// 今の検索語とテキストで数えた一覧があれば、そのマーク（近い一致をまとめたもの）を出す（今のマークと範囲も色も同じなら出し直さない。上流が
    /// テキストを入れ替えてマークを空にしたときも、範囲が違うので出し直す）。数え直しを待っている間は触らない
    pub(super) fn sync_ruler(&mut self, editor: &Entity<EditorState>, color: Hsla, cx: &mut App) {
        if !self.is_open() {
            self.release_ruler(cx);
            return;
        }
        if !self.machine.is_counted() {
            return;
        }
        let ranges = self.machine.ruler_marks();
        if let Some(ruler) = &self.ruler
            && ruler.color == color
            && ruler.marks.get_ranges(cx) == ranges
        {
            return;
        }
        let marks = ranges
            .iter()
            .map(|range| {
                // 色を渡さないと本文の文字の色になる
                OverviewRulerDecoration::new(range.clone())
                    .with_lane(OverviewRulerLane::Center)
                    .with_color(color)
            })
            .collect();
        let count = ranges.len();
        if let Some(ruler) = &mut self.ruler {
            ruler.marks.set(marks, cx);
            ruler.color = color;
        } else {
            let marks = editor.update(cx, |state, cx| {
                state.create_overview_ruler_decorations_collection(marks, cx)
            });
            self.ruler = Some(MatchRuler { marks, color });
        }
        log::debug!("find_bar.ruler marks={count}");
    }

    /// ルーラーの一致のマークを放す（放さないと、collection を捨ててもマークが残る）
    pub(super) fn release_ruler(&mut self, cx: &mut App) {
        if let Some(ruler) = self.ruler.take() {
            ruler.marks.dispose(cx);
        }
    }

    /// ルーラーの一致のマークの collection の写し（放したあとも上流にマークが残っていないかを読むため。テストで
    /// 確かめる）
    #[cfg(test)]
    pub(super) fn ruler(&self) -> Option<OverviewRulerDecorationCollection> {
        self.ruler.as_ref().map(|ruler| ruler.marks.clone())
    }

    /// ルーラーの一致のマークの色（テストで確かめる）
    #[cfg(test)]
    pub(super) fn ruler_color(&self) -> Option<Hsla> {
        self.ruler.as_ref().map(|ruler| ruler.color)
    }

    /// 状態機械（テストで確かめる）
    #[cfg(test)]
    pub(super) fn machine(&self) -> &FindBar {
        &self.machine
    }

    /// フォーカスのある欄（`"pattern"` か `"replacement"`）と、検索語・置換文字列の入力欄の中身（テストで確かめる）
    #[cfg(test)]
    pub(super) fn fields(
        &self,
        window: &Window,
        cx: &App,
    ) -> (Option<&'static str>, String, String) {
        let focused = self.focused_field(window, cx).map(|field| match field {
            Field::Pattern => "pattern",
            Field::Replacement => "replacement",
        });
        let value = |input: &Entity<InputState>| input.read(cx).value().to_string();
        (focused, value(&self.pattern), value(&self.replacement))
    }

    /// 置換文字列の入力欄（入力欄が知らせることを、テストで聞く）
    #[cfg(test)]
    pub(super) fn replacement_input(&self) -> &Entity<InputState> {
        &self.replacement
    }

    /// 検索語の入力欄の中身と、そこにフォーカスがあるか（テストで確かめる）
    #[cfg(test)]
    pub(super) fn pattern_field(&self, window: &Window, cx: &App) -> (String, bool) {
        let input = self.pattern.read(cx);
        (
            input.value().to_string(),
            gpui_kit::Focusable::focus_handle(input, cx).is_focused(window),
        )
    }

    /// 起きたことを状態機械に渡す（テキストと選択はエディタコンポーネントから読む。全体を 1 つの文字列で探すときは、
    /// `text`（タブの写しと今の版）から版の写しを借りる）。
    /// バーの中で済む依頼は当て、[`DocumentView`] に頼むことを返す
    pub(super) fn handle(
        &mut self,
        event: FindEvent<'_>,
        editor: &Entity<EditorState>,
        text: (&TextCopy, u64),
        selection: SelectionSeed,
        window: &mut Window,
        cx: &mut Context<DocumentView>,
    ) -> Vec<FindBarEffect> {
        let (copy, generation) = text;
        let effects = {
            let state = editor.read(cx);
            let source = SharedSource::new(state.text(), copy, generation);
            let selected = state.selected_range();
            let selected = match selection {
                SelectionSeed::Use => selected,
                SelectionSeed::Withhold => selected.start..selected.start,
            };
            self.handle_logged(event, &source, selected)
        };
        let mut bar_effects = Vec::new();
        for effect in effects {
            match effect {
                FindEffect::FocusField(field) => self.focus_field(field, window, cx),
                FindEffect::Beep => {}
                FindEffect::Select(range) => bar_effects.push(FindBarEffect::Select(range)),
                FindEffect::Replace { range, text } => {
                    bar_effects.push(FindBarEffect::Replace { range, text });
                }
                FindEffect::FocusEditor => bar_effects.push(FindBarEffect::FocusEditor),
                FindEffect::Notify(notice) => bar_effects.push(FindBarEffect::Notify(notice)),
                FindEffect::Count { generation, query } => {
                    self.count(generation, query, editor, window, cx);
                }
            }
        }
        // 閉じたら、数えている途中のものはやめる（届いても状態機械が捨てる）
        if !self.is_open() {
            self.counting = None;
        }
        bar_effects
    }

    /// [`Self::handle`] の、探す相手（`text`）と選択（`selection`）を渡す版（プレビューは描いた文字で探す）。
    /// 一致は裏で数えず、その場で `text` を数える（相手は描いた文字で、エディタのテキストではない）
    pub(super) fn handle_in<T: TextSource + ?Sized>(
        &mut self,
        event: FindEvent<'_>,
        text: &T,
        selection: Range<usize>,
        window: &mut Window,
        cx: &mut Context<DocumentView>,
    ) -> Vec<FindBarEffect> {
        let mut bar_effects = Vec::new();
        // 選んだ所（数えた結果を渡すときの選択。一致を選んだら、その一致）
        let mut selected = selection.clone();
        for effect in self.handle_logged(event, text, selection) {
            match effect {
                FindEffect::FocusField(field) => self.focus_field(field, window, cx),
                FindEffect::Beep => {}
                FindEffect::Select(range) => {
                    selected = range.clone();
                    bar_effects.push(FindBarEffect::Select(range));
                }
                FindEffect::Replace { range, text } => {
                    bar_effects.push(FindBarEffect::Replace { range, text });
                }
                FindEffect::FocusEditor => bar_effects.push(FindBarEffect::FocusEditor),
                FindEffect::Notify(notice) => bar_effects.push(FindBarEffect::Notify(notice)),
                // 探す相手（プレビューの描いた文字）は手元にあるので、その場で数える（裏で数えるのはエディタの
                // テキストだけ）。数えていたエディタのテキストの一致は、もう要らない
                FindEffect::Count { generation, query } => {
                    self.counting = None;
                    let matches = count(&query, &text.whole(), text.line_count(), COUNT_LIMIT);
                    let counted = FindEvent::Counted {
                        generation,
                        matches,
                    };
                    let _none = self.handle_logged(counted, text, selected.clone());
                }
            }
        }
        bar_effects
    }

    /// 状態機械に起きたことを渡し、Event → Effect の行（`find_bar.handled`）を書く。打つたび・テキストや選択が
    /// 変わるたび・数え終わったときに来るもの（[`LoggedEvent::Quiet`]）は trace だけ、ほかは debug。Event は渡すと
    /// 無くなるので、形は渡す前に取る（書かない細かさなら作らない）
    fn handle_logged<T: TextSource + ?Sized>(
        &mut self,
        event: FindEvent<'_>,
        text: &T,
        selection: Range<usize>,
    ) -> Vec<FindEffect> {
        let quiet = LoggedEvent::of(&event) == LoggedEvent::Quiet;
        let level = if quiet {
            log::Level::Trace
        } else {
            log::Level::Debug
        };
        let shown = crate::logger::shape_at(level, &event);
        let effects = self.machine.handle(event, text, selection);
        match shown {
            Some(event) if quiet => log::trace!(
                "find_bar.handled {event} -> {}",
                crate::logger::shape(&effects)
            ),
            Some(event) => log::debug!(
                "find_bar.handled {event} -> {}",
                crate::logger::shape(&effects)
            ),
            None => {}
        }
        effects
    }

    /// 検索語（プレビューの `n` が、まだ何も探していないときにバーを開くのに読む）
    pub(super) fn pattern(&self) -> &str {
        self.machine.pattern()
    }

    /// 今のテキストで `query` の一致を裏で数え、済んだら `generation` を添えて状態機械に返す
    /// （[`FindEvent::Counted`]）。前の数えはやめる。大きいテキストでは [`COUNT_DELAY`] 待ってから始める。
    /// テキストは Rope を持って行き（写さない）、裏で 1 つの文字列にしてから数える
    fn count(
        &mut self,
        generation: u64,
        query: Pattern,
        editor: &Entity<EditorState>,
        window: &mut Window,
        cx: &mut Context<DocumentView>,
    ) {
        let rope = editor.read(cx).text().clone();
        let delay = (rope.len() > LARGE_TEXT_BYTES).then_some(COUNT_DELAY);
        self.counting = Some(cx.spawn_in(window, async move |this, cx| {
            if let Some(delay) = delay {
                cx.background_executor().timer(delay).await;
            }
            let matches = cx
                .background_executor()
                .spawn(async move {
                    let _span = crate::instrument::span("find.count");
                    let text = crate::rope_text::whole(&rope);
                    count(&query, &text, rope.lines_len(), COUNT_LIMIT)
                })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                let counted = FindEvent::Counted {
                    generation,
                    matches,
                };
                this.send_find(counted, window, cx);
            });
        }));
    }

    /// 検索語の入力欄に今の検索語を入れ（開くときに選択から検索語を決めたことがある）、`field` の欄に
    /// フォーカスを置いて全体を選ぶ
    fn focus_field(&self, field: Field, window: &mut Window, cx: &mut App) {
        let pattern = self.machine.pattern().to_string();
        self.pattern.update(cx, |input, cx| {
            if input.value() != pattern {
                input.set_value(pattern, window, cx);
            }
        });
        let input = match field {
            Field::Pattern => &self.pattern,
            Field::Replacement => &self.replacement,
        };
        input.update(cx, |input, cx| {
            input.focus(window, cx);
            input.select_all(window, cx);
        });
    }

    /// 検索語の入力欄を、状態機械の検索語にそろえる（選択から検索語を決めたとき）
    fn fill_pattern(&self, window: &mut Window, cx: &mut App) {
        let pattern = self.machine.pattern().to_string();
        self.pattern
            .update(cx, |input, cx| input.set_value(pattern, window, cx));
    }
}

/// 状態機械に今の選択を渡すか（開くとき・「選択を検索語に」で、選択が検索欄に入る）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SelectionSeed {
    /// 今の選択のまま渡す
    Use,
    /// 伏せている項目に重なる選択なので、選択の頭のカーソルだけを渡す（検索欄に入れない）
    Withhold,
}

impl DocumentView {
    /// 検索バーに起きたことを渡し、返った依頼（選択・置き換え・フォーカス・知らせ）を当てる。
    ///
    /// 一致へ動いた・置き換えた（1 つ置換なら次の一致へ、なければ置き換えた文字の後ろへ。すべて置換なら最後に
    /// 置き換えた所の行へ）なら、Vim のキーで動かしたときと同じく、カーソルの上下に余白を空けて見せる
    /// （キーでもボタンでも。[`DocumentView::reveal_later`]）。バーを閉じて本文が高くなったら、動いていなくても、
    /// 最後の行より下の余分な空きを詰める（[`DocumentView::fit_after_next_layout`]）
    pub(super) fn send_find(
        &mut self,
        event: FindEvent<'_>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let _verdict = self.run_find(event, window, cx);
    }

    /// [`Self::send_find`] の中身。置き換えを読み取り専用で止めたら [`Verdict::Block`]（ボタンのログに出す）
    fn run_find(
        &mut self,
        event: FindEvent<'_>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Verdict {
        // プレビューでは描いた文字を探す（`preview/find_bar.rs`）
        if self.shows_preview() {
            let verdict = self.run_find_in_preview(event, window, cx);
            self.sync_find_ruler(cx);
            return verdict;
        }
        let _span = crate::instrument::span("find.handle");
        let text = (&self.text_copy, self.document.generation());
        let state_before = self.find.state();
        let logged = LoggedEvent::of(&event);
        // 1 つ置換なら、置き換えを当てたあとに状態機械へ知らせ、新しいテキストで次の一致を選んでもらう
        let replacing_one = event == FindEvent::ReplaceCurrent;
        let mut moved = false;
        let mut verdict = Verdict::Allow;
        // 選んだ所の頭（一致の頭か、すべて置換したあとのカーソル。そこを見せる。すべて置換したあとはログにも書く）
        let mut cursor = None;
        // 置き換えたか（置き換えたあとの一致の数は、テキストが変わった知らせが届いてから数え直すので、まだ古い）
        let mut replaced = false;
        // 伏せている項目に重なる選択は、開くときも「選択を検索語に」でも、検索欄に入れない（値が欄に出る）
        let selection = match event {
            FindEvent::Show | FindEvent::ShowAsVimSearch | FindEvent::UseSelection
                if self.records.masks_part_of(
                    &self.editor.read(cx).selected_range(),
                    &self.document,
                    cx,
                ) =>
            {
                SelectionSeed::Withhold
            }
            _ => SelectionSeed::Use,
        };
        let mut effects =
            VecDeque::from(
                self.find
                    .handle(event, &self.editor, text, selection, window, cx),
            );
        while let Some(effect) = effects.pop_front() {
            match effect {
                FindBarEffect::Select(range) => {
                    // Vim の Visual モードから使ったなら、Visual モードの選択は捨てて Normal モードへ（一致を選ぶ。
                    // 残すと、見えていない Visual モードの選択にキーが効く。Insert モードの `Ctrl-O` から入った
                    // Visual モードなら Insert モードへ）
                    if self.active_vim().is_some() {
                        self.drop_visual_outside_vim(Vim::drop_visual, cx);
                    }
                    if logged.logs_selection() {
                        self.log_selected_match(range.start, replaced, cx);
                    }
                    cursor = Some(range.start);
                    self.select(range, cx);
                    // 検索が選んだ範囲を、マウスでの選択と取り違えて Vim に渡さない
                    // （渡すと Vim がフォーカスをエディタ側へ戻し、入力欄から外れる）
                    self.expect_current_selection(cx);
                    // 表表示なら、見つかった場所のセルへ動く
                    self.table_follow_editor(window, cx);
                    moved = true;
                }
                FindBarEffect::Replace { range, text } => {
                    // 読み取り専用なら置き換えない。置き換えのあとに続く依頼（すべて置換のあとのカーソル・置き換えた
                    // 数の知らせ）は、置き換えなかったテキストには合わないので当てない（1 つ置換なら次の一致も探さない）
                    let end = range.start + text.len();
                    let change = TextChange::Replace { range, text: &text };
                    // Vim の Insert・置換モードで打っている途中なら、置き換えは打った分とも、あとで打つ分とも別の段
                    if self.change_text_outside_vim(change, window, cx) == Verdict::Block {
                        log::debug!("find_bar.replace_refused reason=read_only");
                        verdict = Verdict::Block;
                        break;
                    }
                    self.expect_replaced_selection(cx);
                    replaced = true;
                    moved = true;
                    if replacing_one {
                        let text = (&self.text_copy, self.document.generation());
                        let event = FindEvent::Replaced { end };
                        effects.extend(self.find.handle(
                            event,
                            &self.editor,
                            text,
                            SelectionSeed::Use,
                            window,
                            cx,
                        ));
                    }
                }
                FindBarEffect::FocusEditor => self.sync_focus(window, cx),
                FindBarEffect::Notify(notice) => {
                    // `行:列` を数えるのは、debug のログを書くときだけ
                    if let FindNotice::Replaced(count) = notice
                        && log::log_enabled!(log::Level::Debug)
                    {
                        let at = cursor
                            .map_or_else(|| "none".to_string(), |at| self.position_of(at, cx));
                        log::debug!("find_bar.replaced_all count={count} cursor={at}");
                    }
                    self.show_notice(&notice);
                }
            }
        }
        let state = self.find.state();
        logged.log_state_change(state_before, state);
        if moved {
            Self::reveal_later(cursor, window, cx);
        }
        // バーを開いた・閉じたなら、本文の高さが次の配置で変わる。高くなったら、最後の行より下の余分な空きを詰める
        // （開く・閉じるだけでは一致へ動かないので、動いたかどうかによらない）。低くなってカーソルの下の余白が
        // 欠けたら、見せ直す（ウインドウの大きさを変えたときと同じ）
        if state != state_before {
            self.fit_after_next_layout(cx);
        }
        self.sync_find_ruler(cx);
        cx.notify();
        verdict
    }

    /// 置き換えで動いたエディタの選択（置き換えた文字の後ろ）を、検索が置いたものとして覚える。
    ///
    /// 次の一致があれば、続く依頼がそれを選び直す。最後の一致だったときは続かないので、この選択が残る。覚えないと
    /// Vim の外で変わったと取り違えて Vim に知らせ、Vim がフォーカスを本文へ戻す（置換欄から外れ、続けて打てない）。
    /// 知らせない代わりに、知らせたときに Vim が置くのと同じ所へ、ここで直す（[`Self::check_selection`] と同じく、
    /// 表表示・Vim を使わないとき・Insert モードでは直さない）: Visual モードを抜け、改行で終わるテキストの後ろの
    /// 空の行には入らず、Normal モードで置ける所（行末なら行の最後の文字）へ（Insert モードの `Ctrl-O` から入った
    /// Visual モードなら、Insert モードへ戻るので直さない）
    fn expect_replaced_selection(&mut self, cx: &mut Context<Self>) {
        if self.vim_places_cursor() {
            self.drop_visual_outside_vim(Vim::drop_visual, cx);
            if self.vim.mode() == ModeKind::Normal {
                let (start, placed) = {
                    let state = self.editor.read(cx);
                    let text = RopeText(state.text());
                    let start = state.selected_range().start;
                    let off_trailing = self.vim.machine.off_trailing_line(&text, start);
                    (start, zz_core::vim::clamp_normal(&text, off_trailing))
                };
                if placed != start {
                    self.place_cursor(placed, cx);
                }
            }
        }
        self.expect_current_selection(cx);
    }

    /// 選んだ一致が何件中何件目か、どの行と列か（1 始まり。ステータスバーの `行:列` と同じ数え方）をログに書く。
    /// 1 つ置き換えて次を選んだ（`replaced`）なら、一致の数はまだ数え直す前なので、行と列だけを書く。
    /// 閉じている・数え直しを待っているときも、一覧が古いかもしれないので行と列だけを書く
    fn log_selected_match(&self, start: usize, replaced: bool, cx: &App) {
        // `行:列` を数えるのは、debug のログを書くときだけ
        if !log::log_enabled!(log::Level::Debug) {
            return;
        }
        let at = self.position_of(start, cx);
        if replaced {
            log::debug!("find_bar.replaced_one next={at}");
            return;
        }
        let bar = &self.find.machine;
        if !bar.is_counted() {
            log::debug!("find_bar.match_selected at={at}");
            return;
        }
        log::debug!(
            "find_bar.match_selected current={} total={}{} at={at}",
            bar.current().map_or(0, |current| current + 1),
            bar.matches().len(),
            if bar.more() { "+" } else { "" }
        );
    }

    /// テキストの `offset` の `行:列`（1 始まりで、列は文字で数える。ステータスバーと同じ形）
    fn position_of(&self, offset: usize, cx: &App) -> String {
        let at = self.editor.read(cx).text().offset_to_position(offset);
        format!("{}:{}", at.line + 1, at.character + 1)
    }

    /// 検索バーのボタン（名前は `button`）を押した: `event` を渡し、どのボタンか、断らなかったか断ったかをログに書く
    fn press_find_button(
        &mut self,
        button: &'static str,
        event: FindEvent<'static>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.run_find(event, window, cx) {
            Verdict::Allow => {
                log::debug!("find_bar.button_pressed button={button} outcome=accepted");
            }
            Verdict::Block => log::debug!(
                "find_bar.button_pressed button={button} outcome=refused reason=read_only"
            ),
        }
    }

    /// バーを開いて、検索欄にフォーカスする
    pub(super) fn open_find(&mut self, _: &OpenFind, window: &mut Window, cx: &mut Context<Self>) {
        self.open_bar(window, cx);
    }

    /// 置換は検索の別名: 同じバーを開いて、検索欄にフォーカスする（置換欄はいつも見えていて、Tab で移る）
    pub(super) fn open_replace(
        &mut self,
        _: &OpenReplace,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_bar(window, cx);
    }

    /// バーを開いて検索欄にフォーカスする（プレビューでも開き、描いた文字を探す）。ラベルジャンプの途中ならやめる
    /// （フォーカスはタブの中で動くだけなので、バーを閉じて戻るとラベルが残ったまま、次の 1 打で跳んでしまう）
    fn open_bar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.vim.machine.stop_label_jump();
        self.send_find(FindEvent::Show, window, cx);
    }

    /// バーを Vim の `/` のように開く（プレビューの `/`）: 検索欄の Enter で一致へ移ったら閉じて、本文に戻る
    /// （あとは `n` `N` で一致を送る）。ほかは [`Self::open_bar`] と同じ
    pub(super) fn open_bar_as_vim_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.vim.machine.stop_label_jump();
        self.send_find(FindEvent::ShowAsVimSearch, window, cx);
    }

    /// プレビューで見せているなら、次の同じ語を選ばずにテキストに戻る道を知らせる（下に隠したエディタの
    /// 選択を黙って動かさない）。知らせたら true。`q` でタブが閉じる使い捨てのタブ（キーの台帳）では、切り替えの
    /// コマンドを案内する
    pub(super) fn refuses_find_in_preview(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.shows_preview() {
            return false;
        }
        let notice = if self.is_disposable() {
            Message::new("Find works in the text: use Toggle Markdown Preview to leave the preview")
        } else {
            Message::new("Find works in the text: press q to leave the preview")
        };
        self.show_notice(Shown::error(&notice));
        cx.notify();
        true
    }

    /// Esc: バーを閉じる
    pub(super) fn close_find(
        &mut self,
        _: &CloseFind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.send_find(FindEvent::Hide, window, cx);
    }

    pub(super) fn find_next(&mut self, _: &FindNext, window: &mut Window, cx: &mut Context<Self>) {
        self.send_find(FindEvent::Next(Direction::Forward), window, cx);
    }

    pub(super) fn find_previous(
        &mut self,
        _: &FindPrevious,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.send_find(FindEvent::Next(Direction::Backward), window, cx);
    }

    pub(super) fn use_selection_for_find(
        &mut self,
        _: &UseSelectionForFind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.send_find(FindEvent::UseSelection, window, cx);
        self.find.fill_pattern(window, cx);
    }
}

/// 描き方
impl FindBarView {
    /// 開いていれば検索バー（2 行）
    pub(super) fn render(&self, cx: &mut Context<DocumentView>) -> Option<AnyElement> {
        if !self.is_open() {
            return None;
        }
        let bar = &self.machine;
        // 数え直しを待っている間は押せる（押して見つからなければ、そう知らせる）
        let no_matches = bar.has_no_matches();
        let toggle = |id: &'static str, label: &'static str, tooltip: &'static str, on: bool| {
            Button::new(id)
                .ghost()
                .xsmall()
                .label(label)
                .tooltip(tooltip)
                .selected(on)
        };
        // 閉じるボタンを右端に置き、残りの幅を検索欄とボタンで分ける（検索欄だけが縮む）
        let find_controls = h_flex()
            .flex_1()
            .min_w_0()
            .gap_1()
            .child(self.render_pattern(cx))
            .child(
                toggle(
                    "case",
                    "Aa",
                    t("Match case"),
                    bar.case_sensitivity() == CaseSensitivity::Sensitive,
                )
                .on_click(cx.listener(|this, _, window, cx| {
                    this.press_find_button("case", FindEvent::ToggleCaseSensitivity, window, cx);
                })),
            )
            .child(
                toggle(
                    "regex",
                    ".*",
                    t("Regular expression"),
                    bar.pattern_kind() == PatternKind::Regex,
                )
                .on_click(cx.listener(|this, _, window, cx| {
                    this.press_find_button("regex", FindEvent::ToggleRegex, window, cx);
                })),
            )
            .child(
                Button::new("previous")
                    .ghost()
                    .xsmall()
                    .icon(IconName::ChevronUp)
                    .disabled(no_matches)
                    .on_click(cx.listener(|this, _, window, cx| {
                        let event = FindEvent::Next(Direction::Backward);
                        this.press_find_button("previous", event, window, cx);
                    })),
            )
            .child(
                Button::new("next")
                    .ghost()
                    .xsmall()
                    .icon(IconName::ChevronDown)
                    .disabled(no_matches)
                    .on_click(cx.listener(|this, _, window, cx| {
                        let event = FindEvent::Next(Direction::Forward);
                        this.press_find_button("next", event, window, cx);
                    })),
            );
        let find_row = h_flex().gap_1().child(find_controls).child(
            Button::new("hide")
                .ghost()
                .xsmall()
                .icon(IconName::X)
                .on_click(cx.listener(|this, _, window, cx| {
                    this.press_find_button("hide", FindEvent::Hide, window, cx);
                })),
        );
        let replace_row = self.render_replace_row(no_matches, cx);
        let theme = cx.theme();
        Some(
            v_flex()
                // 場面が `find-bar.<ボタンの id>`（`find-bar.replace-all` など）で押す所を探すときの、コンポーネントの名前
                .id("find-bar")
                .key_context(FIND_BAR_CONTEXT)
                .on_command(cx.listener(|this, _: &FocusNextFindField, window, cx| {
                    this.find.move_field(window, cx);
                }))
                .on_command(cx.listener(|this, _: &FocusPreviousFindField, window, cx| {
                    this.find.move_field(window, cx);
                }))
                .flex_none()
                .gap_1()
                .px_3()
                .py_1()
                .border_b_1()
                .border_color(theme.border)
                .bg(theme.tab_bar)
                .child(find_row)
                .child(replace_row)
                .into_any_element(),
        )
    }

    /// 検索語の入力欄の右端に出す、一致の数（`2/5`・`5 matches`）。上限まで数えてまだあれば `+` を付ける
    /// （`2/20000+`・`20000+ matches`）。正規表現が正しくなければ、そのこと。
    /// 数え直しが届くまでは、前に数えた一覧で数える
    fn count_label(&self) -> String {
        let bar = &self.machine;
        let total = bar.matches().len();
        match (bar.error(), bar.current(), bar.more()) {
            (Some(_), _, _) => t("Invalid regular expression").to_string(),
            (None, Some(current), false) => format!("{}/{total}", current + 1),
            (None, Some(current), true) => format!("{}/{total}+", current + 1),
            (None, None, false) => tf!("{} matches", total),
            (None, None, true) => tf!("{}+ matches", total),
        }
    }

    /// 一致の数の表示（テストで確かめる）
    #[cfg(test)]
    pub(super) fn shown_count(&self) -> String {
        self.count_label()
    }

    /// 検索語の入力欄。右端に一致の数（正規表現が正しくなければ、そのことを赤で）を出す
    fn render_pattern(&self, cx: &App) -> impl gpui_kit::IntoElement {
        let bar = &self.machine;
        let theme = cx.theme();
        let count = self.count_label();
        let count_color = if bar.error().is_some() {
            theme.danger
        } else {
            theme.muted_foreground
        };
        field_slot(
            PATTERN_ID,
            Input::new(&self.pattern)
                .small()
                .suffix(div().text_xs().text_color(count_color).child(count)),
        )
    }

    /// 2 行目: 置換文字列の入力欄と、置換・すべて置換のボタン（読み取り専用でも押せて、断られる）
    fn render_replace_row(&self, no_matches: bool, cx: &mut Context<DocumentView>) -> AnyElement {
        h_flex()
            .gap_1()
            .child(field_slot(
                REPLACEMENT_ID,
                Input::new(&self.replacement).small(),
            ))
            .child(
                Button::new("replace")
                    .ghost()
                    .xsmall()
                    .label(t("Replace"))
                    .disabled(no_matches)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.press_find_button("replace", FindEvent::ReplaceCurrent, window, cx);
                    })),
            )
            .child(
                Button::new("replace-all")
                    .ghost()
                    .xsmall()
                    .label(t("Replace All"))
                    .disabled(no_matches)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.press_find_button("replace-all", FindEvent::ReplaceAll, window, cx);
                    })),
            )
            .into_any_element()
    }
}

/// ログに書くための、検索バーに起きたことの見分け（検索語・置換文字列は持たない）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LoggedEvent {
    /// バーを開いて、検索欄にフォーカスする
    Show,
    ReplaceAll,
    /// 打つたび・テキストや選択が変わるたび・数え終わったときに来るもの（一致を選び直してもログに書かない）
    Quiet,
    Other,
}

impl LoggedEvent {
    fn of(event: &FindEvent<'_>) -> Self {
        match event {
            FindEvent::Show | FindEvent::ShowAsVimSearch => Self::Show,
            FindEvent::ReplaceAll => Self::ReplaceAll,
            FindEvent::PatternChanged(_)
            | FindEvent::ReplacementChanged(_)
            | FindEvent::TextChanged
            | FindEvent::TextPopulated
            | FindEvent::SelectionChanged
            | FindEvent::Counted { .. }
            | FindEvent::Replaced { .. } => Self::Quiet,
            FindEvent::Hide
            | FindEvent::ToggleCaseSensitivity
            | FindEvent::ToggleRegex
            | FindEvent::Next(_)
            | FindEvent::Enter(_)
            | FindEvent::ReplaceCurrent
            | FindEvent::UseSelection => Self::Other,
        }
    }

    /// 選んだ一致をログに書くか（すべて置換のあとのカーソルは一致ではないので、置き換えた数の行に書く）
    fn logs_selection(self) -> bool {
        matches!(self, Self::Show | Self::Other)
    }

    /// バーを開いた・閉じたをログに書く
    fn log_state_change(self, before: BarState, after: BarState) {
        match (before, after) {
            (BarState::Hidden, BarState::Open) => {
                // 開くのは `Show` だけ（ほかで開いたら、欄を書かない）
                match self {
                    Self::Show => {
                        log::debug!("find_bar.opened focus=search");
                    }
                    // フォーカスは動かさない
                    Self::ReplaceAll | Self::Quiet | Self::Other => {
                        log::debug!("find_bar.opened focus=unchanged");
                    }
                }
            }
            (BarState::Open, BarState::Hidden) => {
                log::debug!("find_bar.closed");
            }
            (BarState::Hidden, BarState::Hidden) | (BarState::Open, BarState::Open) => {}
        }
    }
}

/// 入力欄を包む要素（押してフォーカスを移すテストが `id` で探す）。幅は [`FIELD_WIDTH`] まで広がり、
/// ウインドウが狭いときは縮む（並ぶボタンは縮まないので、ボタンが右端で切れない）
fn field_slot(id: &'static str, input: Input) -> impl gpui_kit::IntoElement {
    div()
        .id(id)
        .flex_1()
        .min_w_0()
        .max_w(FIELD_WIDTH)
        .child(input)
        .test_support()
}
