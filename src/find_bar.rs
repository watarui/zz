//! 検索・置換バー（本文の上に出す）。文書の画面とテキストのタブが共に使う。
//!
//! 状態は `zz-core` の状態機械（`zz_core::app::find::FindBar`）。[`FindBarView`] がそれと入力欄をまとめて持つ。
//! 入力欄・ボタンからの入力を [`FindEvent`] にして渡し、返った依頼（[`FindEffect`]）のうちバーの中で
//! 済むものは [`FindBarView::handle`] が当て、本文や知らせに触れるものは [`FindBarEffect`] として持ち主（バーを
//! 持つタブの画面。[`FindBarOwner`]）に返す。依頼を当てる順序（1 つ置換のあとに次の一致を選ぶ・止めたら残りを
//! 当てない）とログは [`run`] が決め、持ち主は 1 つずつの当て方だけを持つ。
//!
//! バーは 1 本で、開いていればいつも 2 行（1 行目が検索欄、2 行目が置換欄）。置換は検索の別名で、どちらで開いても
//! 検索欄にフォーカスする（置換欄へは Tab で移る）。ウインドウが狭いときは入力欄が縮む（ボタンは縮めない）。
//!
//! 置換の行は、置換欄と `Replace`（今の一致を置き換えて次の一致を選ぶ。置換欄の Enter も同じ）・`Replace All` の
//! ボタン。置換欄の Cmd-Enter（Linux は Ctrl-Enter）は何もしない。Esc でバーを閉じる。置き換えても（最後の一致を
//! 置き換えて、次に選ぶ一致がなくても）フォーカスは置換欄のままで、続けて打てる。
//!
//! 一致の数（「2/5」）は、状態機械が頼んだら（[`FindEffect::Count`]）裏で数えて返す（[`FindBarView::count`]）。
//! 頼み直したら前の数えは捨てる。大きいテキストでは少し待ってから数え始める（打っている間は数えない）。
//! 数えるのは上限（[`COUNT_LIMIT`]）までで、それより多ければ `20000+` と出す。
//!
//! 数えた一致は、スクロールバーの溝（ルーラー）の真ん中の 3 分の 1 にも、本文の一致の塗りと同じ色のマークとして
//! 出す（描くのは持ち主）。出すのは、数えた上限までの一致だけ。近い一致は、Core が数えるときに 1 つのマークに
//! まとめておく（[`zz_core::app::find::RULER_RESOLUTION`]）。数え直しを待っている間は、前に数えたマークのまま。
//! バーを閉じたら消す。
//!
//! 開いた・閉じた・一致を選んだ・すべて置換した・ボタンを押した（断らなかったか断ったか）は、`find_bar.` で始まる
//! debug のログに 1 行ずつ書く（画面のない動作確認がログで確かめる）。書くのは件数・行と列・欄やボタンの名前だけで、
//! 検索語・置換文字列・テキストの中身は書かない。打つたびに検索語が変わって一致を選び直すときは書かない。
//! 状態機械に渡した Event と返った Effect は `find_bar.handled` の行に書く（検索語・置換文字列は伏せた形。打つたびに
//! 来るものは trace だけ。[`FindBarView::handle_logged`]）

use std::collections::VecDeque;
use std::ops::Range;
use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::base::input::{Rope, RopeExt as _};
use gpui_kit::component::{
    ActiveTheme, Disableable as _, Selectable as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Input, InputEvent, InputState},
    v_flex,
};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement as _,
    ParentElement, Pixels, Styled, Subscription, Task, TestSupportExt as _, Window, div, px,
};
use zz_core::app::document::{LARGE_TEXT_BYTES, Verdict};
use zz_core::app::find::{
    BarState, COUNT_LIMIT, Field, FindBar, FindBarHighlight, FindEffect, FindEvent, FindNotice,
    VimSearchStep, count,
};
use zz_core::pattern::match_marks::MatchMark;
use zz_core::pattern::{CaseSensitivity, Direction, Pattern, PatternKind};
use zz_core::text::TextSource;
use zz_core::user_text::UserText;

use crate::actions::{FIND_BAR_CONTEXT, FocusNextFindField, FocusPreviousFindField};

/// 検索語・置換文字列の入力欄を包む要素の ID（押してフォーカスを移すテストに使う）
pub const PATTERN_ID: &str = "find-pattern";
pub const REPLACEMENT_ID: &str = "find-replacement";

/// 検索の一致に重ねる色（テーマの `warning`）の濃さ。テキストの検索（Vim の検索・検索バー）・表の検索・
/// プレビューの検索で共通
pub const FOUND_ALPHA: f32 = 0.35;
/// 今いる一致に重ねる色の濃さ（ほかの一致より濃くする）
pub const CURRENT_FOUND_ALPHA: f32 = 0.6;

/// 入力欄の幅（ウインドウが狭いときは、これより縮む）
const FIELD_WIDTH: Pixels = px(320.);

/// 大きい（[`LARGE_TEXT_BYTES`] を超える）テキストで、一致を数え始めるまで待つ時間。続けて打っている間は、
/// 頼み直すたびに前の数えを捨てるので、打ち終わってから 1 回だけ数える
pub const COUNT_DELAY: Duration = Duration::from_millis(150);

/// 検索バーが持ち主に頼むこと（effects as data）。
///
/// バーの中で済むこと（入力欄に検索語を入れてフォーカスを置く）は [`FindBarView::handle`] が済ませ、
/// 本文・フォーカスの置き場所・知らせに触れることだけを返す
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FindBarEffect {
    /// 範囲を選んで、見える位置までスクロールする
    Select(Range<usize>),
    /// テキストを置き換える（読み取り専用なら止める）
    Replace {
        range: Range<usize>,
        text: UserText,
    },
    /// フォーカスを本文の側へ戻す
    FocusEditor,
    Notify(FindNotice),
    /// 検索欄で打つ Vim の `/` `?` を、Vim のコマンドラインに渡す（本文の `/` `?` で開いたバー）
    VimSearch(VimSearchStep),
}

/// 検索バーを持つタブの画面。依頼を 1 つずつ当てる方法を持ち、当てる順序は [`run`] に任せる
pub trait FindBarOwner: Sized + 'static {
    fn find_bar(&self) -> &FindBarView;

    /// 起きたことを渡し、返った依頼を当てる（[`run`] を呼び、そのあとの見せ方は持ち主が決める）。置き換えを
    /// 読み取り専用で止めたら [`Verdict::Block`]（ボタンのログに出す）
    fn run_find(
        &mut self,
        event: FindEvent<'_>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Verdict;

    /// 状態機械に起きたことを渡す（今のテキストと選択を添えて [`FindBarView::handle`] を呼ぶ）
    fn handle_find(
        &mut self,
        event: FindEvent<'_>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<FindBarEffect>;

    /// 今のテキスト（ログの `行:列` を数える。Rope の写しは中身を共有するので安い）
    fn find_text(&self, cx: &App) -> Rope;

    /// 一致を選ぶ（[`FindBarEffect::Select`]）
    fn select_found(&mut self, range: Range<usize>, window: &mut Window, cx: &mut Context<Self>);

    /// 一致を置き換える（[`FindBarEffect::Replace`]）。読み取り専用なら置き換えずに [`Verdict::Block`]
    fn replace_found(
        &mut self,
        range: Range<usize>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Verdict;

    /// フォーカスを本文の側へ戻す（[`FindBarEffect::FocusEditor`]）
    fn focus_text(&mut self, window: &mut Window, cx: &mut Context<Self>);

    /// 知らせる（[`FindBarEffect::Notify`]）
    fn show_find_notice(&mut self, notice: &FindNotice, cx: &mut Context<Self>);

    /// 検索欄で打つ Vim の `/` `?` を、Vim のコマンドラインに渡す（[`FindBarEffect::VimSearch`]。打った文字列を
    /// 渡す・確定する・取り消す。パターンは、渡す読み方で読んでもらう）
    fn vim_search(&mut self, step: VimSearchStep, window: &mut Window, cx: &mut Context<Self>);
}

/// [`run`] の結果
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ran {
    /// 置き換えを読み取り専用で止めたら [`Verdict::Block`]
    pub verdict: Verdict,
    /// 一致へ動いたか置き換えたか（動いたら、カーソルの上下に余白を空けて見せる）
    pub moved: Moved,
    /// バーを開いた・閉じた（本文の高さが次の配置で変わる）
    pub state: StateChange,
}

/// 一致へ動いたか・置き換えたか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Moved {
    Stayed,
    /// 動いた。選んだ所の頭（一致の頭か、すべて置換したあとのカーソル。置き換えて選び直さなければ `None`）
    To(Option<usize>),
}

/// バーを開いた・閉じたか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StateChange {
    Same,
    Changed,
}

/// 起きたことを状態機械に渡し、返った依頼を持ち主に当てさせる（[`FindBarOwner::run_find`] の中身）。
///
/// 1 つ置換なら、置き換えを当てたあとに状態機械へ知らせ（[`FindEvent::Replaced`]）、新しいテキストで次の一致を
/// 選んでもらう。置き換えを読み取り専用で止めたら、続く依頼（すべて置換のあとのカーソル・置き換えた数の知らせ・
/// 1 つ置換の次の一致）は、置き換えなかったテキストには合わないので当てない
pub fn run<T: FindBarOwner>(
    this: &mut T,
    event: FindEvent<'_>,
    window: &mut Window,
    cx: &mut Context<T>,
) -> Ran {
    let state_before = this.find_bar().state();
    let logged = LoggedEvent::of(&event);
    let replacing_one = event == FindEvent::ReplaceCurrent;
    let mut moved = Moved::Stayed;
    let mut verdict = Verdict::Allow;
    // 選んだ所の頭（一致の頭か、すべて置換したあとのカーソル。すべて置換したあとはログにも書く）
    let mut cursor = None;
    // 置き換えたか（置き換えたあとの一致の数は、テキストが変わった知らせが届いてから数え直すので、まだ古い）
    let mut replaced = false;
    let mut effects = VecDeque::from(this.handle_find(event, window, cx));
    while let Some(effect) = effects.pop_front() {
        match effect {
            FindBarEffect::Select(range) => {
                if logged.logs_selection() {
                    log_selected_match(this, range.start, replaced, cx);
                }
                cursor = Some(range.start);
                this.select_found(range, window, cx);
                moved = Moved::To(cursor);
            }
            FindBarEffect::Replace { range, text } => {
                let end = range.start + text.len();
                if this.replace_found(range, &text, window, cx) == Verdict::Block {
                    log::debug!("find_bar.replace_refused reason=read_only");
                    verdict = Verdict::Block;
                    break;
                }
                replaced = true;
                moved = Moved::To(cursor);
                if replacing_one {
                    let event = FindEvent::Replaced { end };
                    effects.extend(this.handle_find(event, window, cx));
                }
            }
            FindBarEffect::FocusEditor => this.focus_text(window, cx),
            FindBarEffect::Notify(notice) => {
                // `行:列` を数えるのは、debug のログを書くときだけ
                if let FindNotice::Replaced(count) = notice
                    && log::log_enabled!(log::Level::Debug)
                {
                    let at = cursor.map_or_else(
                        || "none".to_string(),
                        |at| position_of(&this.find_text(cx), at),
                    );
                    log::debug!("find_bar.replaced_all count={count} cursor={at}");
                }
                this.show_find_notice(&notice, cx);
            }
            FindBarEffect::VimSearch(step) => this.vim_search(step, window, cx),
        }
    }
    let state = this.find_bar().state();
    logged.log_state_change(state_before, state);
    Ran {
        verdict,
        moved,
        state: if state == state_before {
            StateChange::Same
        } else {
            StateChange::Changed
        },
    }
}

/// 選んだ一致が何件中何件目か、どの行と列か（1 始まり。ステータスバーの `行:列` と同じ数え方）をログに書く。
/// 1 つ置き換えて次を選んだ（`replaced`）なら、一致の数はまだ数え直す前なので、行と列だけを書く。
/// 閉じている・数え直しを待っているときも、一覧が古いかもしれないので行と列だけを書く
fn log_selected_match<T: FindBarOwner>(this: &T, start: usize, replaced: bool, cx: &App) {
    // `行:列` を数えるのは、debug のログを書くときだけ
    if !log::log_enabled!(log::Level::Debug) {
        return;
    }
    let at = position_of(&this.find_text(cx), start);
    if replaced {
        log::debug!("find_bar.replaced_one next={at}");
        return;
    }
    let bar = this.find_bar().machine();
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
fn position_of(text: &Rope, offset: usize) -> String {
    let at = text.offset_to_position(offset);
    format!("{}:{}", at.line + 1, at.character + 1)
}

/// 検索バーのボタン（名前は `button`）を押した: `event` を渡し、どのボタンか、断らなかったか断ったかをログに書く
fn press_button<T: FindBarOwner>(
    this: &mut T,
    button: &'static str,
    event: FindEvent<'static>,
    window: &mut Window,
    cx: &mut Context<T>,
) {
    match this.run_find(event, window, cx) {
        Verdict::Allow => {
            log::debug!("find_bar.button_pressed button={button} outcome=accepted");
        }
        Verdict::Block => {
            log::debug!("find_bar.button_pressed button={button} outcome=refused reason=read_only");
        }
    }
}

/// 検索・置換バー: 状態機械と、検索語・置換文字列の入力欄
pub struct FindBarView {
    machine: FindBar,
    pattern: Entity<InputState>,
    replacement: Entity<InputState>,
    /// 裏で一致を数えている仕事（持ち替える・捨てると、前の仕事はやめる）
    counting: Option<Task<()>>,
}

impl FindBarView {
    /// 入力欄を作る（中身が変わったら状態機械に渡し、Enter で次を探す・置き換える）
    pub fn new<T: FindBarOwner>(
        window: &mut Window,
        cx: &mut Context<T>,
    ) -> (Self, [Subscription; 2]) {
        let pattern = cx.new(|cx| InputState::new(window, cx));
        let replacement = cx.new(|cx| InputState::new(window, cx));
        let subscriptions = [
            cx.subscribe_in(
                &pattern,
                window,
                |this: &mut T, input, event: &InputEvent, window, cx| match event {
                    InputEvent::Change => {
                        let pattern = input.read(cx).value();
                        let event = FindEvent::PatternChanged(UserText::new(&pattern));
                        let _verdict = this.run_find(event, window, cx);
                    }
                    InputEvent::PressEnter { shift, .. } => {
                        let direction = if *shift {
                            Direction::Backward
                        } else {
                            Direction::Forward
                        };
                        let _verdict = this.run_find(FindEvent::Enter(direction), window, cx);
                    }
                    _ => {}
                },
            ),
            cx.subscribe_in(
                &replacement,
                window,
                |this: &mut T, input, event: &InputEvent, window, cx| match event {
                    InputEvent::Change => {
                        let replacement = input.read(cx).value();
                        let event = FindEvent::ReplacementChanged(UserText::new(&replacement));
                        let _verdict = this.run_find(event, window, cx);
                    }
                    // Enter・Shift-Enter は 1 つ置換
                    InputEvent::PressEnter {
                        secondary: false, ..
                    } => {
                        let _verdict = this.run_find(FindEvent::ReplaceCurrent, window, cx);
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
        };
        bar.pattern.update(cx, |input, cx| {
            input.set_placeholder("Find", window, cx);
        });
        bar.replacement.update(cx, |input, cx| {
            input.set_placeholder("Replace", window, cx);
        });
        (bar, subscriptions)
    }

    /// 入力欄の案内（テストで確かめる）
    #[cfg(test)]
    pub fn placeholders(&self, cx: &App) -> Vec<gpui_kit::SharedString> {
        [&self.pattern, &self.replacement]
            .into_iter()
            .map(|input| input.read(cx).presentation().placeholder().clone())
            .collect()
    }

    /// 開いているか（[`BarState`]）
    pub fn state(&self) -> BarState {
        self.machine.state()
    }

    /// 開いているか
    pub fn is_open(&self) -> bool {
        self.state() != BarState::Hidden
    }

    /// 検索欄を、Vim の `/` `?` を打つ欄として開いているか（本文の `/` `?` で開いた）
    pub fn types_vim_search(&self) -> bool {
        self.machine.types_vim_search()
    }

    /// 検索欄にフォーカスを置き直す（打ってある文字と、その中のカーソルはそのまま）
    pub fn refocus_pattern(&self, window: &mut Window, cx: &mut App) {
        self.pattern.update(cx, |input, cx| input.focus(window, cx));
    }

    /// 状態機械（数えた一致・選んでいる一致を読む）
    pub fn machine(&self) -> &FindBar {
        &self.machine
    }

    /// 開いていれば、見えている行（`lines`）の一致。選んでいる一致を今いる一致にする（検索の一致の塗りが読む）
    pub fn marks<T: TextSource + ?Sized>(
        &self,
        text: &T,
        lines: Range<usize>,
        limit: usize,
    ) -> Vec<MatchMark> {
        self.machine.marks(text, lines, limit)
    }

    /// 開いていて読める空でない検索語なら、一致の塗りを求める値（描くたびにバーを読まない画面が持つ）
    pub fn highlight(&self) -> Option<FindBarHighlight> {
        self.machine.highlight()
    }

    /// 開いていて、今の検索語とテキストで数えた一覧があれば、ルーラーに出す一致（近い一致をまとめた範囲）。
    /// 閉じていれば [`RulerMatches::Hidden`]、数え直しを待っている間は [`RulerMatches::Waiting`]（前に出したまま）
    pub fn ruler_matches(&self) -> RulerMatches<'_> {
        if !self.is_open() {
            RulerMatches::Hidden
        } else if self.machine.is_counted() {
            RulerMatches::Counted(self.machine.ruler_marks())
        } else {
            RulerMatches::Waiting
        }
    }

    /// 検索語・置換文字列の入力欄のどちらかが、フォーカスを持って変換中か（日本語入力などで確定前の文字がある）
    pub fn is_composing(&self, window: &Window, cx: &App) -> bool {
        [&self.pattern, &self.replacement].into_iter().any(|input| {
            let input = input.read(cx);
            input.is_composing() && gpui_kit::Focusable::focus_handle(input, cx).is_focused(window)
        })
    }

    /// フォーカスのある入力欄の中身（場面が日本語入力の文字を入れる）
    #[cfg(feature = "scene-player")]
    pub fn focused_input(&self, window: &Window, cx: &App) -> Option<&Entity<InputState>> {
        self.focused_field(window, cx).map(|field| match field {
            Field::Pattern => &self.pattern,
            Field::Replacement => &self.replacement,
        })
    }

    /// 検索語・置換文字列の入力欄のどちらかにフォーカスがあるか
    pub fn has_focus(&self, window: &Window, cx: &App) -> bool {
        self.focused_field(window, cx).is_some()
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
    pub fn open_matches(&self) -> Option<(&[Range<usize>], Option<usize>)> {
        self.is_open().then(|| {
            if self.machine.is_counted() {
                (self.machine.matches(), self.machine.current())
            } else {
                (&[][..], None)
            }
        })
    }

    /// フォーカスのある欄（`"pattern"` か `"replacement"`）と、検索語・置換文字列の入力欄の中身（テストで確かめる）
    #[cfg(test)]
    pub fn fields(&self, window: &Window, cx: &App) -> (Option<&'static str>, String, String) {
        let focused = self.focused_field(window, cx).map(|field| match field {
            Field::Pattern => "pattern",
            Field::Replacement => "replacement",
        });
        let value = |input: &Entity<InputState>| input.read(cx).value().to_string();
        (focused, value(&self.pattern), value(&self.replacement))
    }

    /// 置換文字列の入力欄（入力欄が知らせることを、テストで聞く）
    #[cfg(test)]
    pub fn replacement_input(&self) -> &Entity<InputState> {
        &self.replacement
    }

    /// 検索語の入力欄の中身と、そこにフォーカスがあるか（テストで確かめる）
    #[cfg(test)]
    pub fn pattern_field(&self, window: &Window, cx: &App) -> (String, bool) {
        let input = self.pattern.read(cx);
        (
            input.value().to_string(),
            gpui_kit::Focusable::focus_handle(input, cx).is_focused(window),
        )
    }

    /// 起きたことを状態機械に渡す。テキストは `text`（全体を 1 つの文字列で探すときに写す）、選択は `selection`、
    /// 一致を裏で数えるときは `rope` を持って行く（写さない）。バーの中で済む依頼は当て、持ち主に頼むことを返す
    pub fn handle<T: FindBarOwner, S: TextSource + ?Sized>(
        &mut self,
        event: FindEvent<'_>,
        text: &S,
        rope: &Rope,
        selection: Range<usize>,
        window: &mut Window,
        cx: &mut Context<T>,
    ) -> Vec<FindBarEffect> {
        let effects = self.handle_logged(event, text, selection);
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
                FindEffect::VimSearch(step) => bar_effects.push(FindBarEffect::VimSearch(step)),
                FindEffect::Count { generation, query } => {
                    self.count(generation, query, rope.clone(), window, cx);
                }
            }
        }
        // 閉じたら、数えている途中のものはやめる（届いても状態機械が捨てる）
        if !self.is_open() {
            self.counting = None;
        }
        bar_effects
    }

    /// [`Self::handle`] の、探す相手（`text`）が本文のテキストでない版（プレビューは描いた文字で探す）。
    /// 一致は裏で数えず、その場で `text` を数える
    pub fn handle_in<T: 'static, S: TextSource + ?Sized>(
        &mut self,
        event: FindEvent<'_>,
        text: &S,
        selection: Range<usize>,
        window: &mut Window,
        cx: &mut Context<T>,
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
                FindEffect::VimSearch(step) => bar_effects.push(FindBarEffect::VimSearch(step)),
                // 探す相手は手元にあるので、その場で数える（裏で数えるのは本文のテキストだけ）。数えていた本文の
                // テキストの一致は、もう要らない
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

    /// 選択が変わったことを状態機械に渡す（選んでいる一致を決め直す。依頼は返らない）
    pub fn selection_changed<T: TextSource + ?Sized>(&mut self, text: &T, selection: Range<usize>) {
        let _none = self.handle_logged(FindEvent::SelectionChanged, text, selection);
    }

    /// 検索語（プレビューの `n` が、まだ何も探していないときにバーを開くのに読む）
    pub fn pattern(&self) -> &str {
        self.machine.pattern()
    }

    /// `rope` のテキストで `query` の一致を裏で数え、済んだら `generation` を添えて持ち主に返す
    /// （[`FindEvent::Counted`]）。前の数えはやめる。大きいテキストでは [`COUNT_DELAY`] 待ってから始める。
    /// テキストは Rope を持って行き（写さない）、裏で 1 つの文字列にしてから数える
    fn count<T: FindBarOwner>(
        &mut self,
        generation: u64,
        query: Pattern,
        rope: Rope,
        window: &mut Window,
        cx: &mut Context<T>,
    ) {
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
                let _verdict = this.run_find(counted, window, cx);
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
    pub fn fill_pattern(&self, window: &mut Window, cx: &mut App) {
        let pattern = self.machine.pattern().to_string();
        self.pattern
            .update(cx, |input, cx| input.set_value(pattern, window, cx));
    }
}

/// ルーラーに出す一致（[`FindBarView::ruler_matches`]）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RulerMatches<'a> {
    /// バーを閉じている: 出さない
    Hidden,
    /// 数え直しを待っている: 前に出したまま
    Waiting,
    /// 今の検索語とテキストで数えた一致（近い一致をまとめた範囲）
    Counted(&'a [Range<usize>]),
}

/// 描き方
impl FindBarView {
    /// 開いていれば検索バー（2 行）
    pub fn render<T: FindBarOwner>(&self, cx: &mut Context<T>) -> Option<AnyElement> {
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
                    "Match case",
                    bar.case_sensitivity() == CaseSensitivity::Sensitive,
                )
                .on_click(cx.listener(|this, _, window, cx| {
                    press_button(this, "case", FindEvent::ToggleCaseSensitivity, window, cx);
                })),
            )
            .child(
                toggle(
                    "regex",
                    ".*",
                    "Regular expression",
                    bar.pattern_kind() == PatternKind::Regex,
                )
                .on_click(cx.listener(|this, _, window, cx| {
                    press_button(this, "regex", FindEvent::ToggleRegex, window, cx);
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
                        press_button(this, "previous", event, window, cx);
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
                        press_button(this, "next", event, window, cx);
                    })),
            );
        let find_row = h_flex().gap_1().child(find_controls).child(
            Button::new("hide")
                .ghost()
                .xsmall()
                .icon(IconName::X)
                .on_click(cx.listener(|this, _, window, cx| {
                    press_button(this, "hide", FindEvent::Hide, window, cx);
                })),
        );
        let replace_row = self.render_replace_row(no_matches, cx);
        let theme = cx.theme();
        Some(
            v_flex()
                // 場面が `find-bar.<ボタンの id>`（`find-bar.replace-all` など）で押す所を探すときの、コンポーネントの名前
                .id("find-bar")
                .key_context(FIND_BAR_CONTEXT)
                .on_action(
                    cx.listener(|this: &mut T, _: &FocusNextFindField, window, cx| {
                        this.find_bar().move_field(window, cx);
                    }),
                )
                .on_action(
                    cx.listener(|this: &mut T, _: &FocusPreviousFindField, window, cx| {
                        this.find_bar().move_field(window, cx);
                    }),
                )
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
            (Some(_), _, _) => "Invalid regular expression".to_string(),
            (None, Some(current), false) => format!("{}/{total}", current + 1),
            (None, Some(current), true) => format!("{}/{total}+", current + 1),
            (None, None, false) => format!("{total} matches"),
            (None, None, true) => format!("{total}+ matches"),
        }
    }

    /// 一致の数の表示（テストで確かめる）
    #[cfg(test)]
    pub fn shown_count(&self) -> String {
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
    fn render_replace_row<T: FindBarOwner>(
        &self,
        no_matches: bool,
        cx: &mut Context<T>,
    ) -> AnyElement {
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
                    .label("Replace")
                    .disabled(no_matches)
                    .on_click(cx.listener(|this, _, window, cx| {
                        press_button(this, "replace", FindEvent::ReplaceCurrent, window, cx);
                    })),
            )
            .child(
                Button::new("replace-all")
                    .ghost()
                    .xsmall()
                    .label("Replace All")
                    .disabled(no_matches)
                    .on_click(cx.listener(|this, _, window, cx| {
                        press_button(this, "replace-all", FindEvent::ReplaceAll, window, cx);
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
            FindEvent::Show | FindEvent::ShowAsVimSearch | FindEvent::ShowForVimSearch { .. } => {
                Self::Show
            }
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
