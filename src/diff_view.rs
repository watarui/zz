//! 差分ビューア（タブの 1 つ）。
//!
//! 状態は `zz-core` の [`Diff`]。差分は読み取り専用の文書として、一覧の画面（[`ListingView`]。文書の画面
//! [`DocumentView::diff_listing`] か、設定 `[editor] text_pane` が既定のまま（`true`）ならテキストのタブ
//! [`TextTab::diff_listing`](crate::text_tab::TextTab::diff_listing)）に入れて見せるので、カーソル・選択・コピー・
//! Vim の移動・検索・ステータスバーがふつうのタブと同じに使える。
//! ここは上のバー（比べる向き・並べ方・変更箇所だけ・折り返し）と、画面の組み立てを持つ:
//! 上下なら画面 1 つ、左右なら 2 つを並べてスクロールをそろえる。
//! 並べ方などを切り替えたら、差分を作り直して画面ごと入れ替える。
//!
//! 差分の計算（[`Job::run`]）は大きなテキストでは時間がかかるので、裏のスレッドで動かす。タブは先に開いて
//! 「計算中」を出し、済んだら一覧の画面を作る。起動の引数の 2 つのファイルは、読み終える前に「読み込み中」で開き、
//! 読み終えたら計算を始める（[`DiffView::reading`]・[`DiffView::load`]）。一覧（全行なら比べたテキストと同じくらいの長さ）も、計算と一緒に裏で作る
//! （[`Job::listed`]）。計算中に向きや範囲を切り替えたら、前の計算の結果は当てない
//! （[`Diff::finish`] が世代で見分ける）。タブを閉じたら、待っている仕事（`Task`）ごと捨てる。
//!
//! 並べ方と折り返しの切り替えは、押されたらすぐ状態（[`Diff`] の並べ方・選んだ折り返し）だけを変え、一覧に当てるのは
//! 画面のスレッドの次の仕事にする（[`DiffView::settle`]）。並べ方が変わったら、一覧を裏で作り直し（[`DiffView::reshape`]）、
//! 済むまでは前の一覧を見せておく。大きい差分で画面を作り直している間（画面のスレッドが止まっている間）に押されたものは、
//! 止まっていた間にたまったまま一度に届くので、最後の状態にまとめて 1 回だけ当てる
//! （行って戻っただけなら作り直さない）。1 回ごとに作り直すと、押した数だけ止まり直す。

use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::component::{ActiveTheme, h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, EventEmitter, FocusHandle,
    InteractiveElement as _, IntoElement, ParentElement, Pixels, Render, Styled, Subscription,
    Task, TestSupportExt as _, Window, div,
};
use zz_core::app::diff::{
    self, Anchor, Diff, DiffLayout, DiffProgress, Granularity, Job, LineInfo, Listings,
};
use zz_core::app::document::{Override, TextSize};
use zz_core::app::tab_title::{SideTitle, TabTitle};
use zz_core::config::AppConfig;
use zz_core::pattern::Direction;
use zz_core::transform::line_diff::Precision;
use zz_core::vim::TabRequest;

use crate::actions::{NextDiffChange, PreviousDiffChange, ToggleDiffLayout, ToggleDiffScope};
use crate::document_view::DocumentView;
use crate::host::Host;
use crate::notices::Shown;

mod listing_view;
mod toolbar;

#[cfg(test)]
mod ui_tests;

use self::listing_view::ListingKind;
pub(crate) use self::listing_view::ListingView;
use self::toolbar::{DiffToolbar, SoftWrapButton, toolbar};

/// 差分ビューアのキーの文脈
pub const CONTEXT: &str = "DiffView";

/// 差分ビューアから Workspace へ（中の画面の Vim からの頼みを中継する）
pub enum DiffEvent {
    /// `:q` などでタブを閉じたい
    CloseRequested,
    /// `:ls` `:bn` `:e` `:wa` `:qa` など、タブの並びへの頼み
    Tabs(TabRequest),
}

/// 差分を見せている画面
enum DiffBody {
    /// 比べるファイルを読んでいる（読むのはウインドウ。読み終えたら [`DiffView::load`]）
    Reading,
    /// 計算を待っている（仕事を捨てると、結果を受け取らない）
    Computing { _work: Task<()> },
    /// 上下に並べた一覧。`size` は一覧のテキストの大きさ（作るたびに決める。大きければ、作るときは選んだものにも
    /// 設定にもかかわらず折り返さない。[`Diff::soft_wraps`]）
    Unified { view: ListingView, size: TextSize },
    Split {
        left: ListingView,
        right: ListingView,
    },
}

impl DiffBody {
    /// フォーカスを置く画面（左右なら左。読み込み中・計算中はない）
    fn first(&self) -> Option<&ListingView> {
        match self {
            Self::Unified { view, .. } | Self::Split { left: view, .. } => Some(view),
            Self::Reading | Self::Computing { .. } => None,
        }
    }
}

pub struct DiffView {
    diff: Diff,
    config: AppConfig,
    /// 一覧の画面に渡す外界（一覧は保存しないが、画面の作りは文書と同じ）
    host: Arc<dyn Host>,
    /// 一覧の画面をどちらで作るか（作るときの設定で決め、設定を読み直しても替えない）
    kind: ListingKind,
    /// ビューア全体のフォーカス（計算中はここに置く。一覧の画面はこの中にある）
    focus: FocusHandle,
    body: DiffBody,
    /// 画面からの知らせと、左右のスクロールの連動（画面を入れ替えるたびに付け直す）
    subscriptions: Vec<Subscription>,
    /// 左右それぞれの、反映を待っているスクロール位置
    awaited: [Option<Awaited>; 2],
    /// 左右に並べているとき、最後にフォーカスがあった側（その側のステータスバーを出す）
    focused_half: Half,
    /// 上下に並べているときの折り返し。ボタンで選ぶまでは設定に従う。
    /// 一覧は切り替えるたびに作り直すので、選んだものはここに覚えておき、作り直した普通の大きさの一覧に当てる
    /// （大きい一覧は作るときは折り返さない）
    soft_wrap: Override,
    /// 折り返しのボタンで選んで、まだ一覧に当てていない折り返し（当てるのは [`Self::settle`]）
    pending_soft_wrap: Option<bool>,
    /// 並べ方・折り返しの切り替えを一覧に当てる仕事（[`Self::settle`]。待っている間に来た切り替えはここにまとめる）
    settling: Option<Task<()>>,
    /// 並べ方を切り替えたあと、裏で一覧を作っている仕事（[`Self::reshape`]。捨てると受け取らない）
    reshaping: Option<Task<()>>,
    /// 画面を作り直したら、カーソルを置く行（並べ方・範囲・向きを切り替える前にカーソルのいた行）
    keep: Option<Anchor>,
    /// 初めて一覧を作ったら、この行の変更の頭にカーソルを置く（変更箇所の印を押して開いたとき）。`keep` と違い、
    /// 同じ行でなく変更の頭へ寄せる
    open_at: Option<Anchor>,
}

impl EventEmitter<DiffEvent> for DiffView {}

impl DiffView {
    /// 行の中の変わった所を文字ごとに比べる差分ビューア（ほかは `with_granularity` と同じ。テストで使う）
    #[cfg(test)]
    pub fn new(
        old: diff::DiffInput,
        new: diff::DiffInput,
        config: AppConfig,
        host: Arc<dyn Host>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let diff = Diff::new(old, new);
        Self::start(diff, config, host, window, cx)
    }

    /// `old`（変更前）と `new`（変更後）を比べる。計算中の画面で作り、裏で計算を始める。
    /// 行の中の変わった所は、`granularity` の細かさ（CSV / TSV どうしならセルごと）で比べる
    pub fn with_granularity(
        old: diff::DiffInput,
        new: diff::DiffInput,
        granularity: Granularity,
        config: AppConfig,
        host: Arc<dyn Host>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let diff = Diff::with_granularity(old, new, granularity);
        Self::start(diff, config, host, window, cx)
    }

    /// 比べる 2 つのファイル（見出しが `old`・`new`）を読み込み中の差分ビューア。読み終えたら [`Self::load`] で
    /// 比べ始める。それまでは、並べ方などの切り替えを受け付けない
    pub fn reading(
        old: SideTitle,
        new: SideTitle,
        config: AppConfig,
        host: Arc<dyn Host>,
        cx: &mut Context<Self>,
    ) -> Self {
        let empty = |title| diff::DiffInput {
            title,
            text: Arc::from(""),
        };
        // 見出しだけの差分（計算はしない）
        let (diff, _) = Diff::new(empty(old), empty(new));
        Self::with_body(diff, DiffBody::Reading, config, host, cx)
    }

    /// 読み込み中の差分ビューア（[`Self::reading`]）に、読み終えた 2 つを入れて計算を始める。フォーカスは動かさない
    /// （ほかのタブを選んでいるかもしれない。このビューアにあれば、計算が済んだときに一覧へ移す）
    pub fn load(
        &mut self,
        old: diff::DiffInput,
        new: diff::DiffInput,
        granularity: Granularity,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (diff, job) = Diff::with_granularity(old, new, granularity);
        self.diff = diff;
        self.body = DiffBody::Computing {
            _work: compute(job, window, cx),
        };
        cx.notify();
    }

    /// 作ったばかりの差分（計算中）と、その計算から作る
    fn start(
        (diff, job): (Diff, Job),
        config: AppConfig,
        host: Arc<dyn Host>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let body = DiffBody::Computing {
            _work: compute(job, window, cx),
        };
        Self::with_body(diff, body, config, host, cx)
    }

    fn with_body(
        diff: Diff,
        body: DiffBody,
        config: AppConfig,
        host: Arc<dyn Host>,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            diff,
            kind: ListingKind::of(&config),
            config,
            host,
            focus: cx.focus_handle(),
            body,
            subscriptions: Vec::new(),
            awaited: [None; 2],
            focused_half: Half::Left,
            soft_wrap: Override::FollowConfig,
            pending_soft_wrap: None,
            settling: None,
            reshaping: None,
            keep: None,
            open_at: None,
        }
    }

    /// 初めて一覧を作ったら、`anchor` の行の変更の頭にカーソルを置く（計算が済む前に頼む）
    pub fn opening_at(&mut self, anchor: Anchor) {
        self.open_at = Some(anchor);
    }

    pub fn title(&self) -> String {
        self.diff.title()
    }

    /// タブの名前を左右に分けたまま（タブバーで切り詰めるときは左右を別々に切る）
    pub fn tab_title(&self) -> TabTitle<'_> {
        self.diff.tab_title()
    }

    pub fn on_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.body.first().cloned() {
            Some(view) => {
                // 左右なら左にフォーカスを置くので、ステータスバーを出す側も左にする（描き直す前に届いたウインドウからの
                // 知らせも、このあと見える左に出す: [`Self::post_notice`]）
                self.focused_half = Half::Left;
                view.on_selected(window, cx);
            }
            None => window.focus(&self.focus, cx),
        }
    }

    /// ほかのタブを選んで離れた: 一覧の画面のどれも、Visual モードなら抜ける
    pub fn on_left(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for view in self.views() {
            view.on_left(window, cx);
        }
    }

    /// ウインドウからの知らせを、一覧の画面のステータスバーに出す（ログは一覧の画面の口が書く）。上下なら一覧の画面、
    /// 左右ならステータスバーを出している側（フォーカスのある側。なければ最後にあった側）。ウインドウを持たずに
    /// 呼ばれるので、今のフォーカスは読まず、最後に描いたとき（か選び直したとき）に決めた側に出す。
    /// 読み込み中・計算中で一覧の画面がなければ、出さずにそのまま返す
    pub fn post_notice(&mut self, shown: Shown, cx: &mut Context<Self>) -> Result<(), Shown> {
        let view = match &self.body {
            DiffBody::Reading | DiffBody::Computing { .. } => return Err(shown),
            DiffBody::Unified { view, .. } => view,
            DiffBody::Split { left, right } => match self.focused_half {
                Half::Left => left,
                Half::Right => right,
            },
        };
        view.post_notice(shown, cx);
        Ok(())
    }

    /// 比べている差分（ウインドウの画面を出さないテストで確かめる）
    #[cfg(test)]
    pub fn diff(&self) -> &Diff {
        &self.diff
    }

    /// 一覧を見せている文書の画面（ウインドウの画面を出さないテストで確かめる。テキストのタブで見せていれば空）
    #[cfg(test)]
    pub fn listing_views(&self) -> Vec<Entity<DocumentView>> {
        self.views()
            .into_iter()
            .filter_map(|view| match view {
                ListingView::Document(view) => Some(view),
                ListingView::Text(_) => None,
            })
            .collect()
    }

    /// 一覧を見せているテキストのタブ（ウインドウの画面を出さないテストで確かめる。文書の画面で見せていれば空）
    #[cfg(test)]
    pub fn text_listings(&self) -> Vec<Entity<crate::text_tab::TextTab>> {
        self.views()
            .into_iter()
            .filter_map(|view| match view {
                ListingView::Document(_) => None,
                ListingView::Text(tab) => Some(tab),
            })
            .collect()
    }

    /// 一覧を見せている画面の入力欄（検索バーなど）のどれかが、フォーカスを持って変換中か
    pub fn is_composing(&self, window: &Window, cx: &App) -> bool {
        self.views()
            .iter()
            .any(|view| view.is_composing(window, cx))
    }

    /// 一覧を見せている画面（上下なら 1 つ、左右なら左・右の順）
    fn views(&self) -> Vec<ListingView> {
        match &self.body {
            DiffBody::Reading | DiffBody::Computing { .. } => Vec::new(),
            DiffBody::Unified { view, .. } => vec![view.clone()],
            DiffBody::Split { left, right } => vec![left.clone(), right.clone()],
        }
    }

    /// 計算中か（ウインドウの画面を出さないテストで確かめる）
    #[cfg(test)]
    pub fn is_computing(&self) -> bool {
        matches!(self.body, DiffBody::Computing { .. })
    }

    /// 比べるファイルを読み込み中か（ウインドウの画面を出さないテストで確かめる。シナリオの再生は、最初の手順の前に
    /// 読み終えるのを待つ）
    #[cfg(any(test, feature = "scene-player"))]
    pub fn is_reading(&self) -> bool {
        matches!(self.body, DiffBody::Reading)
    }

    /// 設定が変わった。上下の一覧の折り返しは、ボタンで選んでいなければ設定に合わせる（CSV / TSV どうしは表のタブと
    /// 同じ設定。大きい一覧は設定にかかわらず折り返さない）。設定から決まる値が変わったときだけ当て直す
    pub fn set_config(&mut self, config: AppConfig, window: &mut Window, cx: &mut Context<Self>) {
        let previous = std::mem::replace(&mut self.config, config);
        for view in self.views() {
            view.set_config(self.config.clone(), window, cx);
        }
        if let DiffBody::Unified { view, size } = &self.body {
            let wrap = self.diff.soft_wraps(self.soft_wrap, &self.config, *size);
            if wrap != self.diff.soft_wraps(self.soft_wrap, &previous, *size) {
                view.set_soft_wrap(wrap, window, cx);
            }
        }
    }

    /// 画面を入れ替える（計算中なら計算中の画面のまま）。ボタンで選んでまだ当てていない折り返しも、ここで作るときに当てる。
    /// フォーカスがこのビューアにあれば、作り直した一覧へ移す
    fn rebuild(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let focused = self.focus.contains_focused(window, cx);
        // 一覧の文字列・画面・色づけを作るところまで（折り返しを測るのは、このあと配置するとき）
        let span = crate::instrument::span("diff.rebuild");
        self.choose_pending_soft_wrap();
        if let Some((body, subscriptions)) = build(
            &mut self.diff,
            self.kind,
            &self.config,
            &self.host,
            self.soft_wrap,
            window,
            cx,
        ) {
            self.body = body;
            self.subscriptions = subscriptions;
            if let Some(anchor) = self.keep.take() {
                self.go_to(anchor, window, cx);
            }
            if let Some(anchor) = self.open_at.take() {
                self.go_to_change(anchor, window, cx);
            }
        }
        self.awaited = [None; 2];
        self.focused_half = Half::Left;
        cx.notify();
        drop(span);
        if focused {
            self.on_selected(window, cx);
        }
    }

    /// 計算をし直す。済むまで計算中の画面を出す（前の計算の仕事は捨てる）
    fn recompute(&mut self, job: Job, window: &mut Window, cx: &mut Context<Self>) {
        self.body = DiffBody::Computing {
            _work: compute(job, window, cx),
        };
        // 計算が済んだら、その結果と一緒に作った一覧を見せる
        self.reshaping = None;
        self.subscriptions.clear();
        self.awaited = [None; 2];
        self.focused_half = Half::Left;
        self.on_selected(window, cx);
        cx.notify();
    }

    /// 裏の計算が済んだ。最後に頼んだ計算の結果なら画面を作る。
    /// フォーカスがこのビューアにあれば一覧へ移す（ほかのタブを選んでいるなら、選ばれたときに移す）
    fn finish(&mut self, computed: diff::Computed, window: &mut Window, cx: &mut Context<Self>) {
        if !self.diff.finish(computed) {
            return;
        }
        // 範囲と向きの切り替えでも書く（比べ直さないので、数と行の中の印を付けきれたかは前と同じ）
        let counts = self.diff.counts();
        log::debug!(
            "diff.computed added={} removed={} hunks={} partial_marks={}",
            counts.added,
            counts.removed,
            self.diff.hunks(),
            self.diff.status() == DiffProgress::Ready(Precision::Coarse)
        );
        self.rebuild(window, cx);
    }

    /// 並べ方を切り替える（一覧を作り直すのは [`Self::settle`]。それまでに来た切り替えとまとめる）
    fn toggle_layout(&mut self, _: &ToggleDiffLayout, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.body, DiffBody::Reading) {
            return;
        }
        // まとめて当てるまで見せている一覧は前のままなので、その一覧でのカーソルの行を覚える
        self.keep = self.cursor_anchor(window, cx);
        self.diff.toggle_layout();
        self.settle_later(window, cx);
    }

    /// 並べ方・折り返しの切り替えを、画面のスレッドの次の仕事で一覧に当てる（もう頼んであれば、それにまとめる）
    fn settle_later(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.settling.is_none() {
            self.settling = Some(cx.spawn_in(window, async move |this, cx| {
                let _ = this.update_in(cx, Self::settle);
            }));
        }
        cx.notify();
    }

    /// たまった並べ方・折り返しの切り替えを、最後の状態にまとめて一覧に当てる。
    /// 並べ方が見せているものと違えば裏で一覧を作り直し（[`Self::reshape`]。選んだ折り返しは画面を作るときに当たる）、
    /// 同じなら（行って戻った）作りかけの一覧を捨てて、選んだ折り返しだけを当てる。計算中なら、計算が済んだときに
    /// 今の状態で作るので何もしない
    fn settle(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.settling = None;
        let chosen = self.choose_pending_soft_wrap();
        let shown = match &self.body {
            DiffBody::Reading | DiffBody::Computing { .. } => return,
            DiffBody::Unified { .. } => DiffLayout::Unified,
            DiffBody::Split { .. } => DiffLayout::Split,
        };
        if shown == self.diff.layout() {
            self.keep = None;
            self.reshaping = None;
            if let (DiffBody::Unified { view, .. }, Some(wrap)) = (&self.body, chosen)
                && view.soft_wraps(cx) != wrap
            {
                view.set_soft_wrap(wrap, window, cx);
            }
            cx.notify();
            return;
        }
        // 並べ方は 2 つなので、作りかけの一覧があれば今の並べ方のもの
        if self.reshaping.is_none() {
            self.reshape(window, cx);
        }
    }

    /// 今の並べ方の一覧を裏で作り、済んだら画面を作る（それまでは前の並べ方の一覧を見せておく）。
    /// 作っている間に並べ方・範囲・向きを切り替えたら、作った一覧は受け取らない。カーソルは、入れ替える直前に前の
    /// 一覧でいた行に置く（作っている間に動かしていれば、動かした先）
    fn reshape(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(job) = self.diff.listing_job() else {
            return;
        };
        let work = cx.background_spawn(async move {
            // 上下なら行を上下の形に組み直し、一覧の文字列と行の情報を作る（行の数と一覧の長さに比例する）
            let _span = crate::instrument::span("diff.reshape");
            job.run()
        });
        self.reshaping = Some(cx.spawn_in(window, async move |this, cx| {
            let listed = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.reshaping = None;
                let anchor = this.cursor_anchor(window, cx);
                if this.diff.accept_listings(listed) {
                    this.keep = anchor;
                    this.rebuild(window, cx);
                }
            });
        }));
    }

    fn toggle_scope(&mut self, _: &ToggleDiffScope, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.body, DiffBody::Reading) {
            return;
        }
        self.keep = self.cursor_anchor(window, cx);
        let job = self.diff.toggle_scope();
        self.recompute(job, window, cx);
    }

    /// 比べる向きを逆にする（名前の並びはそのままで、矢印が逆を向く）
    fn reverse(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.body, DiffBody::Reading) {
            return;
        }
        // 変更前と変更後が入れ替わるので、同じ行は反対側の行番号になる
        self.keep = self.cursor_anchor(window, cx).map(Anchor::reversed);
        let job = self.diff.reverse();
        self.recompute(job, window, cx);
    }

    /// カーソルのある一覧の画面（左右ならフォーカスのある側。なければ最後にあった側）
    fn cursor_view(&self, window: &Window, cx: &App) -> Option<ListingView> {
        match &self.body {
            DiffBody::Reading | DiffBody::Computing { .. } => None,
            DiffBody::Unified { view, .. } => Some(view.clone()),
            DiffBody::Split { left, right } => {
                Some(match self.half_in_focus(left, right, window, cx) {
                    Half::Left => left.clone(),
                    Half::Right => right.clone(),
                })
            }
        }
    }

    /// 左右に並べた一覧のうち、フォーカスのある側。どちらにもなければ最後にあった側
    fn half_in_focus(
        &self,
        left: &ListingView,
        right: &ListingView,
        window: &Window,
        cx: &App,
    ) -> Half {
        if right.has_focus(window, cx) {
            Half::Right
        } else if left.has_focus(window, cx) {
            Half::Left
        } else {
            self.focused_half
        }
    }

    /// 一覧の画面ごとの行の情報（上下なら 1 つ、左右なら左・右）
    fn listing_lines(&self, cx: &App) -> Vec<Rc<[LineInfo]>> {
        self.views()
            .iter()
            .filter_map(|view| view.listing_lines(cx))
            .collect()
    }

    /// カーソルのいる行。計算中なら、計算の前に覚えた行
    fn cursor_anchor(&self, window: &Window, cx: &App) -> Option<Anchor> {
        let Some(view) = self.cursor_view(window, cx) else {
            return self.keep;
        };
        let lines = self.listing_lines(cx);
        let sides: Vec<&[LineInfo]> = lines.iter().map(|lines| &**lines).collect();
        diff::anchor_at(&sides, view.cursor_row(cx))
    }

    /// `anchor` の行にカーソルを置く（左右なら両側とも同じ行に）
    fn go_to(&self, anchor: Anchor, window: &mut Window, cx: &mut Context<Self>) {
        let lines = self.listing_lines(cx);
        let sides: Vec<&[LineInfo]> = lines.iter().map(|lines| &**lines).collect();
        let row = diff::row_of(&sides, anchor);
        for view in self.views() {
            view.go_to_row(row, window, cx);
        }
    }

    /// `anchor` の行を含む変更（か、そのすぐ上で終わる変更）の頭にカーソルを置く（上下なら消した行の頭）
    fn go_to_change(&self, anchor: Anchor, window: &mut Window, cx: &mut Context<Self>) {
        let lines = self.listing_lines(cx);
        let sides: Vec<&[LineInfo]> = lines.iter().map(|lines| &**lines).collect();
        let row = diff::change_row(&sides, anchor);
        for view in self.views() {
            view.go_to_row(row, window, cx);
        }
    }

    /// 次 / 前の変更へ（パレットから。カーソルのある側で）
    fn jump_to_change(&self, direction: Direction, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(view) = self.cursor_view(window, cx) {
            view.jump_to_change(direction, window, cx);
        }
    }

    /// 折り返しを切り替える（上下に並べているときだけ。左右では行の高さをそろえるために折り返さない）。
    /// 一覧に当てるのは [`Self::settle`]（それまでに来た切り替えとまとめる）
    fn toggle_soft_wrap(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(wrap) = self.unified_soft_wrap(cx) {
            self.pending_soft_wrap = Some(!wrap);
            self.settle_later(window, cx);
        }
    }

    /// ボタンで選んでまだ当てていない折り返しを、選んだもの（作り直す一覧に当てる値）にする
    fn choose_pending_soft_wrap(&mut self) -> Option<bool> {
        let chosen = self.pending_soft_wrap.take();
        if let Some(wrap) = chosen {
            self.soft_wrap = if wrap { Override::On } else { Override::Off };
        }
        chosen
    }

    /// 上下の一覧を折り返しているか（まだ当てていない切り替えも含めて）。上下に並べていなければ `None`
    fn unified_soft_wrap(&self, cx: &App) -> Option<bool> {
        match (&self.body, self.diff.layout()) {
            (DiffBody::Unified { view, .. }, DiffLayout::Unified) => Some(
                self.pending_soft_wrap
                    .unwrap_or_else(|| view.soft_wraps(cx)),
            ),
            _ => None,
        }
    }
}

impl DiffToolbar for DiffView {
    fn diff(&self) -> &Diff {
        &self.diff
    }

    fn on_reverse(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.reverse(window, cx);
    }

    fn on_toggle_layout(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.toggle_layout(&ToggleDiffLayout, window, cx);
    }

    fn on_toggle_scope(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.toggle_scope(&ToggleDiffScope, window, cx);
    }

    fn on_toggle_soft_wrap(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.toggle_soft_wrap(window, cx);
    }
}

impl DiffView {
    fn render_toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let soft_wrap = match self.unified_soft_wrap(cx) {
            Some(true) => SoftWrapButton::On,
            Some(false) => SoftWrapButton::Off,
            None => SoftWrapButton::Unavailable,
        };
        let background = cx.theme().tab_bar;
        toolbar(self, soft_wrap, cx).flex_none().bg(background)
    }
}

/// 裏のスレッドで差分を計算し、済んだらビューアに渡す仕事（捨てると渡さない）。一覧も一緒に裏で作る
fn compute(job: Job, window: &mut Window, cx: &mut Context<DiffView>) -> Task<()> {
    let job = job.listed();
    let work = cx.background_spawn(async move {
        let _span = crate::instrument::span("diff.compute");
        job.run()
    });
    cx.spawn_in(window, async move |this, cx| {
        let computed = work.await;
        let _ = this.update_in(cx, |this, window, cx| this.finish(computed, window, cx));
    })
}

/// 差分から画面を作る（計算中なら `None`）。上下なら、選んだ折り返し（`choice`）と設定と一覧の大きさから
/// 決めた折り返し（大きい一覧は折り返さない）で作り、一覧の大きさを画面と一緒に持つ。左右なら行の高さをそろえるために折り返さずに作り、スクロールを
/// 連動させる。折り返しは作るときに渡す（作ったあと最初に配置する前に変えると、エディタコンポーネントが幅 0 で
/// 全文を折り返す。[`DocumentView::diff_listing`]）。一覧の画面は `kind` で作る
fn build(
    diff: &mut Diff,
    kind: ListingKind,
    config: &AppConfig,
    host: &Arc<dyn Host>,
    choice: Override,
    window: &mut Window,
    cx: &mut Context<DiffView>,
) -> Option<(DiffBody, Vec<Subscription>)> {
    let mut listing_view =
        |listing: zz_core::app::diff::Listing, wrap: bool, cx: &mut Context<DiffView>| {
            let (config, host) = (config.clone(), host.clone());
            ListingView::new(kind, config, host, listing, wrap, window, cx)
        };
    // ふつうは裏で作ってある（計算か、並べ方の切り替えのあとに）。計算中に並べ方を切り替えたときなどは、ここで作る
    let listings = {
        let _span = crate::instrument::span("diff.listings");
        diff.take_listings()?
    };
    Some(match listings {
        Listings::Unified(listing) => {
            let size = TextSize::of(listing.text());
            let wrap = diff.soft_wraps(choice, config, size);
            // 大きいので折り返さずに作るなら、ログに書く（利用者には知らせない。ボタンで折り返せる）
            if diff.soft_wrap_off_for_size(choice, config, size) {
                let bytes = listing.text().len();
                log::debug!("diff.unwrapped reason=large_text bytes={bytes}");
            }
            let view = listing_view(listing, wrap, cx);
            let subscriptions = vec![view.relay(cx)];
            (DiffBody::Unified { view, size }, subscriptions)
        }
        Listings::Split { left, right } => {
            let left = listing_view(left, false, cx);
            let right = listing_view(right, false, cx);
            // ステータスバーは左右で 1 本にして、フォーカスのある側のものを下に出す。カーソルもフォーカスのある側にだけ描く
            for view in [&left, &right] {
                view.place_in_split(cx);
            }
            let subscriptions = vec![
                left.relay(cx),
                right.relay(cx),
                // モードやカーソルの位置が変わったら、ステータスバーを描き直す
                left.observe(cx),
                right.observe(cx),
                follow_scroll(Half::Left, &left, cx),
                follow_scroll(Half::Right, &right, cx),
            ];
            (DiffBody::Split { left, right }, subscriptions)
        }
    })
}

/// 左右のどちらか
#[derive(Clone, Copy)]
enum Half {
    Left,
    Right,
}

impl Half {
    fn index(self) -> usize {
        match self {
            Self::Left => 0,
            Self::Right => 1,
        }
    }

    fn other(self) -> Self {
        match self {
            Self::Left => Self::Right,
            Self::Right => Self::Left,
        }
    }
}

/// 相手に設定したスクロール位置が反映されるのを待っている状態（文書の画面）
#[derive(Clone, Copy)]
struct Awaited {
    /// 設定した位置
    target: Pixels,
    /// 設定する前の位置（反映されるまで、読むとこれが返る）
    before: Pixels,
}

/// `half` の画面がスクロールしたら、相手も同じ位置にする（左右は同じ行数なので行がそろう）
fn follow_scroll(half: Half, view: &ListingView, cx: &mut Context<DiffView>) -> Subscription {
    view.watch_scroll(move |this, cx| this.scrolled(half, cx), cx)
}

impl DiffView {
    /// `half` の画面の状態が変わった。自分でスクロールしたのなら、相手を同じ位置にする
    fn scrolled(&mut self, half: Half, cx: &mut Context<Self>) {
        let DiffBody::Split { left, right } = &self.body else {
            return;
        };
        let (source, target) = match half {
            Half::Left => (left, right),
            Half::Right => (right, left),
        };
        match (source, target) {
            (ListingView::Document(source), ListingView::Document(target)) => {
                let (source, target) = (source.clone(), target.clone());
                self.follow_document_scroll(half, &source, &target, cx);
            }
            // テキストのタブは、いちばん上の行をそろえる（スクロール位置はすぐ変わるので、待たない）
            (ListingView::Text(source), ListingView::Text(target)) => {
                let line = source.read(cx).top_line(cx);
                if target.read(cx).top_line(cx) != line {
                    target.update(cx, |target, cx| target.scroll_to_line(line, cx));
                }
            }
            // 左右は同じ種類の画面で作る
            (ListingView::Document(_), ListingView::Text(_))
            | (ListingView::Text(_), ListingView::Document(_)) => {}
        }
    }

    /// 文書の画面 `source`（`half` の側）がスクロールしたら、`target` を同じ位置にする。
    ///
    /// エディタコンポーネントのスクロール位置の設定は次の描画で反映され、それまでは読むと前の位置が返る。
    /// 相手に設定した直後の「変わった」という知らせで前の位置を書き戻すと、互いに追いかけ合って
    /// 止まらなくなるので、設定した位置が反映されるまでの知らせは無視する
    fn follow_document_scroll(
        &mut self,
        half: Half,
        source: &Entity<DocumentView>,
        target: &Entity<DocumentView>,
        cx: &mut Context<Self>,
    ) {
        let y = source.read(cx).editor().read(cx).scroll_offset().y;
        if let Some(awaited) = self.awaited[half.index()] {
            if y == awaited.target {
                self.awaited[half.index()] = None;
                return;
            }
            if y == awaited.before {
                return;
            }
            // 待っている間に自分でスクロールした
            self.awaited[half.index()] = None;
        }
        let target = target.read(cx).editor().clone();
        let current = target.read(cx).scroll_offset();
        if current.y == y {
            return;
        }
        self.awaited[half.other().index()] = Some(Awaited {
            target: y,
            before: current.y,
        });
        target.update(cx, |target, cx| {
            let mut next = current;
            next.y = y;
            target.set_scroll_offset(next, cx);
        });
    }
}

impl Render for DiffView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let border = cx.theme().border;
        // 左右に並べているときのステータスバー: フォーカスのある側（なければ最後にあった側）のもの
        let status_bar = match &self.body {
            DiffBody::Unified { .. } | DiffBody::Reading | DiffBody::Computing { .. } => None,
            DiffBody::Split { left, right } => {
                self.focused_half = self.half_in_focus(left, right, window, cx);
                let view = match self.focused_half {
                    Half::Left => left,
                    Half::Right => right,
                };
                Some(view.render_status_bar(window, cx))
            }
        };
        let body: AnyElement = match &self.body {
            DiffBody::Reading => div()
                .id("diff-reading")
                .p_4()
                .text_color(cx.theme().muted_foreground)
                .child("Loading")
                .test_support()
                .into_any_element(),
            DiffBody::Computing { .. } => div()
                .id("diff-computing")
                .p_4()
                .text_color(cx.theme().muted_foreground)
                .child("Computing differences…")
                .test_support()
                .into_any_element(),
            DiffBody::Unified { view, .. } => view.element(),
            DiffBody::Split { left, right } => h_flex()
                .size_full()
                .items_stretch()
                // 左右それぞれの中を、画面を出さないテストで探せるように名前を付ける
                .child(
                    div()
                        .id("diff-left")
                        .flex_1()
                        .min_w_0()
                        .child(left.element())
                        .test_support(),
                )
                .child(
                    div()
                        .id("diff-right")
                        .flex_1()
                        .min_w_0()
                        .border_l_1()
                        .border_color(border)
                        .child(right.element())
                        .test_support(),
                )
                .into_any_element(),
        };
        v_flex()
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .size_full()
            .on_action(cx.listener(Self::toggle_layout))
            .on_action(cx.listener(Self::toggle_scope))
            .on_action(cx.listener(|this, _: &NextDiffChange, window, cx| {
                this.jump_to_change(Direction::Forward, window, cx);
            }))
            .on_action(cx.listener(|this, _: &PreviousDiffChange, window, cx| {
                this.jump_to_change(Direction::Backward, window, cx);
            }))
            .child(self.render_toolbar(cx))
            .child(div().flex_1().min_h_0().child(body))
            .children(status_bar)
    }
}
