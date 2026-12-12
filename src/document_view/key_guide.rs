//! キーガイド: Vim が続きのキーを待ったまま少し間が空いたら、次に打てるキーと短い説明を、
//! ステータスバーのすぐ上の帯に並べる。
//!
//! 何を待っているか・その待ちで何が打てるか・どれだけ間を空けるかは Core（[`zz_core::vim::Waiting`]。表表示では
//! 表の状態機械の [`zz_core::app::table::Table::waiting`]）が決める。
//! ここは、待ちが変わったらタイマーを掛け直し、切れたら帯を出すだけ。すぐ次を打つ人には一度も見えない。
//! 次のキー・Esc・フォーカスの移動で待ちが変わる（なくなる）ので、帯も消える。
//!
//! レジスタ・印・マクロの待ちでは、中身のあるものを中身つきで先に並べる（`a  one two↵`）。中身を読むのは
//! 帯を出している間だけで、Core が先頭の数十文字だけを取り出す。固定長のレコードの項目を伏せているタブでは、
//! 本文から引く字（印の行の頭）の伏せる範囲を `●` にする（[`super::records::MaskedText`]）。
//!
//! F1 と `<Leader>?`（[`ToggleKeyGuide`]）では、待ちがなくてもすぐに、今の画面の基本のキーの一覧を見出しつきで
//! 同じ帯に出す（Core の [`zz_core::vim::Vim::key_guide_overview`]。表表示では表のもの）。もう一度 F1・`<Leader>?`
//! か Esc で閉じ、ほかのキーを打つと閉じてそのキーはそのまま効く（[`DocumentView::overview_key`]。キーの処理の
//! いちばん先に見る。`<Leader>?` は `<Leader>` のキーで閉じ、続くキーで開き直さない）。
//! ステータスバーの右端の案内を押しても、macOS のメニューバーの Help から選んでも同じように開く。
//! Vim を使っていないとき・本文か表にフォーカスがないときは開かない。
//! 開いた / 閉じた / 開かなかったと、そのときのフォーカスなどは、`key_guide.` で始まる debug のログに書く
//! （一覧がときどき開かないことがあり、わけを実機のログで見分けるため）。
//!
//! `<Leader>` のあとのキーのうち、固定長のレコードのためのもの（項目の入力欄・伏せ字の切り替え）は、それが効く
//! タブでだけ案内する（[`DocumentView::hidden_leader_commands`]。キーは、ほかのタブでも効いて知らせを出す）。
//!
//! Markdown のプレビューでは、プレビューのキー（[`zz_core::app::preview`]。キーの台帳と同じ表）を同じ帯に出す:
//! 一覧は F1・プレビューの `?`・`<Leader>?` で、`g` の待ちは間が空いたら。プレビューの
//! キーは Vim を使わないときも同じなので、Vim を使っていなくても出す。プレビューにはカーソルがないので、帯は
//! いつも下の端に出す。
//!
//! 帯は本文に重ねて描く（本文を動かさない）。本文の場所のいちばんあとの子にするので、上の端でも下の端でも本文と
//! 本文に重ねるもの（カーソルなど）の上に描く。色はステータスバーと同じものを使い、影や枠は足さない。
//! カーソルの行（表表示ではカーソルのセルの行）が帯にかかるとき（画面のいちばん下の行にいる）だけ、本文の上の端に
//! 出す。帯の高さは描くまで分からないので、始めの 1 フレームは下に見えない帯を描き、帯の全体（上下の余白と
//! 枠線も）がカーソルの行にかかるかを確かめる（[`Placement`]）。帯の高さは、本文から 1 行を除いた半分までにする
//! （収まらない所は帯の中でスクロールする）。そうすれば、どの行にカーソルがあっても、上か下のどちらかの端の帯は
//! カーソルの行にかからない。

use gpui_kit::component::{ActiveTheme, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, Focusable as _, FontWeight, InteractiveElement as _, IntoElement,
    Keystroke, ParentElement, ScrollHandle, StatefulInteractiveElement as _, Styled, Task,
    TestSupportExt as _, Window, canvas, div, px, relative,
};
use zz_core::command::CommandId;
use zz_core::i18n::{UiLanguage, translate};
use zz_core::records::RecordLayout;
use zz_core::vim::{GuideEntry, KeyGuide, Waiting};

use super::focus::BodyFocus;
use super::records::MaskedText;
use super::{Body, DocumentView};
use crate::actions::ToggleKeyGuide;
use crate::rope_text::RopeText;
use crate::theme::MonoFallbacks as _;

/// キーガイドの帯（テストで位置を読む）
pub(super) const BAND_ID: &str = "key-guide";

/// キーガイドの 1 項目（キーと説明）の幅。帯の幅に入るだけ横に並べ、入らなければ次の段へ送る
const ENTRY_WIDTH: f32 = 264.;
/// キーの欄の幅（決まった表でいちばん長い `( ) b` が入る）。割り当ての表から作る、同じ説明のキーをまとめたもの
/// （表の `l w W e E`）はこれより長いことがあり、そのときはキーの分だけ広げる（説明が短くなる）
const KEYS_WIDTH: f32 = 52.;

/// キーガイドを出す相手: 待ちと、そのときの打ちかけのキー。同じ待ちが続いても（`d` のあとの回数）、
/// キーを打つたびに打ちかけのキーが変わるので、間を数え直す
type Wait = (Waiting, String);

/// キーガイドの出し方の状態
#[derive(Default)]
pub(super) struct KeyGuideBand {
    /// タイマーを掛けた（または帯を出している）待ち
    wait: Option<Wait>,
    /// 間が空いて、帯を出しているか
    shown: bool,
    /// 間を待つタイマー（捨てると止まる）
    timer: Option<Task<()>>,
    /// 帯を出す場所（待ちが変わるたびと、基本のキーの一覧を開け閉めするたびに決め直す）
    placement: Placement,
    /// 帯の中のスクロール（帯が本文の半分に収まらないとき。場所を決め直すたびに頭へ戻す）
    pub(super) scroll: ScrollHandle,
    /// 基本のキーの一覧（F1・`<Leader>?`）を出しているか。出している間は、待ちのキーガイドの代わりに出す
    overview: bool,
    /// 基本のキーの一覧を `<Leader>` のキーで閉じ、Vim がそのあとのキーを待っている（キーを処理し終えるたびに
    /// 決め直す。[`DocumentView::note_overview_leader`]）。そのキーで一覧を開くコマンドを呼んでも開き直さない
    /// （[`DocumentView::keeps_overview_closed`]。一覧を `<Leader>?` でも閉じられるように）
    closed_by_leader: bool,
}

impl KeyGuideBand {
    /// 帯の中身が変わる: 出す場所を決め直し、帯の中のスクロールを頭へ戻す
    fn place_again(&mut self) {
        self.placement = Placement::Measuring;
        self.scroll = ScrollHandle::default();
    }
}

/// 帯を出す場所
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum Placement {
    /// まだ決めていない。下に見えない帯を描いて、カーソルの行にかかるかを確かめる 1 フレーム
    #[default]
    Measuring,
    /// ステータスバーのすぐ上
    Bottom,
    /// 本文の上の端（下に出すとカーソルの行が隠れるとき）
    Top,
}

/// 見せる文にしたキーガイド（キーと説明の並びと、最後に添える一言）
type Lines = (Vec<(String, String)>, Option<&'static str>);

/// 見せる文にした見出しつきの段（見出しと、キーと説明の並び）
type Sections = Vec<(String, Vec<(String, String)>)>;

/// キーガイドを、その言語の文にする。中身つきの行（訳さない）、出し切れなかった件数、表の順
fn lines(hints: &KeyGuide, language: UiLanguage) -> Lines {
    let contents = hints
        .contents
        .iter()
        .map(|content| (content.key.to_string(), content.text.clone()));
    let more = (hints.more > 0).then(|| {
        let more = zz_core::message!("{} more", hints.more).render(language);
        ("…".to_string(), more)
    });
    let table = hints.entries.iter().map(|hint| {
        let description = translate(language, hint.description);
        (hint.keys.to_string(), description.to_string())
    });
    let entries = contents.chain(more).chain(table).collect();
    (entries, hints.note.map(|note| translate(language, note)))
}

/// 見出しつきの段（基本のキーの一覧）を、その言語の文にする
fn sections(guide: &KeyGuide, language: UiLanguage) -> Sections {
    guide
        .sections
        .iter()
        .map(|section| {
            let entries = section.entries.iter().map(|entry| {
                let description = translate(language, entry.description);
                (entry.keys.to_string(), description.to_string())
            });
            let title = translate(language, section.title).to_string();
            (title, entries.collect())
        })
        .collect()
}

/// 修飾キーだけの打鍵か（GPUI は修飾キーを 1 つだけ押して離すと、`shift` などの 1 打鍵にして配る）
fn is_modifier(keystroke: &Keystroke) -> bool {
    keystroke.is_modifier_key()
}

impl DocumentView {
    /// 今、キーガイドを出す相手になる待ち。設定で切っておらず、本文か表かプレビューにフォーカスがあるときだけ。
    /// 表表示では表の Vim の待ちを、プレビューではプレビューのキーの待ち（`g`）を読む。プレビューのほかは Vim を
    /// 使っているときだけ
    fn key_guide_wait(&self, window: &Window, cx: &Context<Self>) -> Option<Wait> {
        if !self.config.vim.key_guide || !self.guide_focused(window, cx) {
            return None;
        }
        match &self.body {
            // プレビューのキーは Vim を使わないときも同じ。打ちかけは `g` だけなので、待ちだけで見分けられる
            Body::Preview(pane) => Some((pane.read(cx).keys().waiting()?, String::new())),
            Body::Table { pane, .. } => {
                self.active_vim()?;
                let pane = pane.read(cx);
                Some((pane.waiting()?, pane.pending_keys()))
            }
            Body::Text | Body::DiffListing(_) => {
                let vim = self.active_vim()?;
                Some((vim.waiting()?, vim.pending_keys()))
            }
        }
    }

    /// 本文か表かプレビューにフォーカスがあるか（表表示とプレビューでは、ふだんタブのフォーカスの置き場所にある。
    /// プレビューの文字をマウスで選ぶと、プレビューの中にある）。表（上流の `DataTable`）にあるときは見ない
    /// （今の動きのまま。元に戻すの受け口 `body_has_focus` とは見る所が違う）
    fn guide_focused(&self, window: &Window, cx: &App) -> bool {
        matches!(
            self.body_focus(window, cx),
            Some(BodyFocus::Holder | BodyFocus::Editor | BodyFocus::Preview)
        )
    }

    /// 基本のキーの一覧を出せるか: Vim を使っていて、本文か表にフォーカスがあり、セルを書いていない
    /// （設定でキーガイドを切っていても、開くと頼まれたものは出す）。プレビューでは、プレビューにフォーカスが
    /// あれば Vim を使っていなくても出す（プレビューのキーは Vim によらない）
    fn overview_available(&self, window: &Window, cx: &App) -> bool {
        if self.shows_preview() {
            return self.guide_focused(window, cx);
        }
        self.active_vim().is_some()
            && self.guide_focused(window, cx)
            && self
                .body
                .table()
                .is_none_or(|pane| !pane.read(cx).is_editing())
    }

    /// 基本のキーの一覧を開く / 閉じるキー（既定は F1。設定で割り当て直したキーも。プレビューではプレビューの
    /// `?` も）か
    fn toggles_key_guide(&self, keystroke: &Keystroke, window: &Window, cx: &App) -> bool {
        let shortcut = window
            .bindings_for_action(&ToggleKeyGuide)
            .iter()
            .any(|binding| {
                binding.match_keystrokes(std::slice::from_ref(keystroke)) == Some(false)
            });
        shortcut || self.preview_toggles_key_guide(keystroke, cx)
    }

    /// 基本のキーの一覧を出せるかに効くもの（Vim・モード・フォーカス・表）を、1 行の debug のログに書く
    /// （`key_guide.conditions`。一覧を開いた / 閉じた行のすぐあと）。一覧が開かないときに、どの道で開かなかったかを
    /// あとでログから見分ける
    fn log_overview_conditions(&self, window: &Window, cx: &App) {
        if !log::log_enabled!(log::Level::Debug) {
            return;
        }
        let on_editor = self.editor.read(cx).focus_handle(cx).is_focused(window);
        let on_holder = self.focus.holder.is_focused(window);
        let table_editing = self.body.table().map(|pane| pane.read(cx).is_editing());
        log::debug!(
            "key_guide.conditions vim={} preview={} mode={:?} editor_focused={on_editor} \
             holder_focused={on_holder} focus_in_tab={} table_editing={table_editing:?} window_focus={} \
             holder={} window_active={}",
            self.active_vim().is_some(),
            self.shows_preview(),
            self.shown_mode(cx),
            self.has_focus(window, cx),
            crate::logger::value(format_args!("{:?}", window.focused(cx))),
            crate::logger::value(format_args!("{:?}", self.focus.holder)),
            window.is_window_active(),
        );
    }

    /// 基本のキーの一覧を開く / 閉じるコマンド（F1・`<Leader>?`・macOS のメニューバーの Help）
    pub(super) fn toggle_key_guide(
        &mut self,
        _: &ToggleKeyGuide,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.toggle_overview("command", window, cx);
    }

    /// 基本のキーの一覧を開く / 閉じる（[`Self::toggle_key_guide`] とステータスバーの案内）。出せないときは開かない。
    /// 開いた / 閉じた / 開かなかったと、そのときのフォーカスなど（`key_guide.conditions`）を debug のログに書く
    /// （`from`: 何で頼まれたか。ログの `by=` に書く決まった語: `command`・`status_bar_click`・`preview_key`）
    pub(super) fn toggle_overview(
        &mut self,
        from: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (overview, placement) = (self.key_guide.overview, self.key_guide.placement);
        let leader = self.key_guide.closed_by_leader;
        if self.key_guide.overview {
            self.close_overview();
            log::debug!(
                "key_guide.overview_closed by={from} before_overview={overview} \
                 before_placement={placement:?} closed_by_leader={leader}"
            );
        } else if self.overview_available(window, cx) {
            self.key_guide.overview = true;
            self.key_guide.place_again();
            log::debug!(
                "key_guide.overview_opened by={from} before_overview={overview} \
                 before_placement={placement:?} closed_by_leader={leader}"
            );
        } else {
            log::debug!(
                "key_guide.overview_unavailable by={from} before_overview={overview} \
                 before_placement={placement:?} closed_by_leader={leader}"
            );
        }
        self.log_overview_conditions(window, cx);
        // 開いても、表の Vim が一覧を返さなければ何も出ない
        if self.key_guide.overview
            && log::log_enabled!(log::Level::Debug)
            && self.shown_key_guide(cx).is_none()
        {
            log::debug!("key_guide.overview_empty");
        }
        cx.notify();
    }

    fn close_overview(&mut self) {
        self.key_guide.overview = false;
        self.key_guide.place_again();
    }

    /// 基本のキーの一覧を出している間に打ったキー（キーの処理のいちばん先に見る）。Esc は閉じるだけで、ほかへ回さない
    /// （`true`）。一覧を開く / 閉じるキー（F1。プレビューでは `?` も。通した先で閉じる）と修飾キーだけの打鍵はそのまま
    /// 通す。ほかのキーは閉じてから、いつもどおりに処理させる（`false`。`<Leader>` のキーなら、続くキーで一覧を
    /// 開き直さない: [`Self::note_overview_leader`]）
    pub(super) fn overview_key(
        &mut self,
        keystroke: &Keystroke,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.key_guide.overview
            || !self.guide_focused(window, cx)
            || is_modifier(keystroke)
            || self.toggles_key_guide(keystroke, window, cx)
        {
            return false;
        }
        self.close_overview();
        cx.notify();
        let used_up = keystroke.key == "escape" && !keystroke.modifiers.modified();
        // 打ったキーは入力なので trace の行に分ける
        log::debug!("key_guide.overview_closed by=key used_up={used_up}");
        log::trace!(
            "key_guide.overview_closed by=key key={} used_up={used_up}",
            crate::logger::value(&keystroke.key)
        );
        used_up
    }

    /// 基本のキーの一覧を出しているか
    pub(super) fn overview_shown(&self) -> bool {
        self.key_guide.overview
    }

    /// キーを処理し終えたら、基本のキーの一覧をそのキーで閉じて、Vim（表表示では表の Vim）が `<Leader>` のあとの
    /// キーを待っているかを覚え直す（`was_shown`: キーを受ける前に一覧を出していたか）。修飾キーだけの打鍵では
    /// 変えない（`<Leader>` と続くキーの間に挟まっても、続くキーで閉じたままにする）
    pub(super) fn note_overview_leader(
        &mut self,
        was_shown: bool,
        keystroke: &Keystroke,
        cx: &App,
    ) {
        if is_modifier(keystroke) {
            return;
        }
        self.key_guide.closed_by_leader =
            was_shown && !self.key_guide.overview && self.waits_after_leader(cx);
    }

    /// Vim（表表示では表の Vim、プレビューではプレビューのキー）が `<Leader>` のあとのキーを待っているか
    fn waits_after_leader(&self, cx: &App) -> bool {
        if let Body::Preview(pane) = &self.body {
            return matches!(pane.read(cx).keys().waiting(), Some(Waiting::Leader(_)));
        }
        let Some(vim) = self.active_vim() else {
            return false;
        };
        let waiting = match self.body.table() {
            Some(pane) => pane.read(cx).waiting(),
            None => vim.waiting(),
        };
        matches!(waiting, Some(Waiting::Leader(_)))
    }

    /// `<Leader>` のあとのキーで呼ぶアプリのコマンド `command` を、呼ばずに捨てるか: 基本のキーの一覧をその
    /// `<Leader>` のキーで閉じたなら、一覧を開く / 閉じるコマンドは閉じたままにする（開き直さない。`<Leader>?` で
    /// 開いた一覧を、同じ `<Leader>?` で閉じられるように）。一覧を開く / 閉じるコマンドなら、どちらにしたかを
    /// debug のログに書く
    pub(super) fn keeps_overview_closed(&self, command: CommandId) -> bool {
        if command != CommandId::ToggleKeyGuide {
            return false;
        }
        let keeps = self.key_guide.closed_by_leader;
        if keeps {
            // 同じ `<Leader>` のキーで一覧を閉じた
            log::debug!("key_guide.leader_ignored reason=closed_overview");
        } else {
            // フォーカスのある要素へ送る
            log::debug!("key_guide.leader_sent overview={}", self.key_guide.overview);
        }
        keeps
    }

    /// 待ちが変わっていたら、帯を消してタイマーを掛け直す（待ちがなくなったら、タイマーも捨てる）。
    /// 待ちを変える箇所が多い（キー・マウス・フォーカス・設定）ので、描くときに見る。
    /// 基本のキーの一覧は、出せなくなったら（フォーカスがほかへ移った・Vim をやめた）閉じる
    fn sync_key_guide(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.key_guide.overview && !self.overview_available(window, cx) {
            log::debug!("key_guide.overview_closed by=conditions");
            self.log_overview_conditions(window, cx);
            self.close_overview();
        }
        let wait = self.key_guide_wait(window, cx);
        if wait == self.key_guide.wait {
            return;
        }
        self.key_guide.shown = false;
        self.key_guide.place_again();
        self.key_guide.timer = wait.as_ref().map(|(waiting, _)| {
            let delay = waiting.delay();
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(delay).await;
                let _ = this.update(cx, |this, cx| {
                    this.key_guide.shown = true;
                    cx.notify();
                });
            })
        });
        self.key_guide.wait = wait;
    }

    /// 本文の場所に出すもの（テキスト・表・プレビュー）を替えた: キーガイドを作り直す。待ちのキーガイドも基本のキーの
    /// 一覧も前の本文のキーのもので、置き場所も前の本文で決めたもの（キーを通らない切り替え（macOS のメニューバー）
    /// でも、一覧を前の本文での置き場所のまま残さない）。一覧を出していたら、閉じたことを debug のログに書く
    pub(super) fn body_switched(&mut self) {
        if self.key_guide.overview {
            log::debug!("key_guide.overview_closed by=body_switched");
        }
        self.restart_key_guide();
    }

    /// タブに戻ってきたら、間を数え直す。描かれていない間は待ちの変わり目を見ていないので、その間に切れた
    /// タイマーで戻ったとたんに帯を出さないよう、掛けていた待ちを忘れる（次に描くときに掛け直す）
    pub(super) fn restart_key_guide(&mut self) {
        self.key_guide = KeyGuideBand::default();
    }

    /// 出しているキーガイド（基本のキーの一覧を開いていればそれ。ほかは、間が空くまでと待ちがないときは `None`）。
    /// レジスタ・印・マクロの中身も、出しているときにだけ読む。表表示では表の、プレビューではプレビューのキー。
    /// このタブで案内しない `<Leader>` のコマンドの行は除く
    pub(super) fn shown_key_guide(&self, cx: &App) -> Option<KeyGuide> {
        let hidden: Vec<&str> = self
            .hidden_leader_commands()
            .into_iter()
            .map(crate::registry::name_of)
            .collect();
        self.body_key_guide(cx)
            .map(|guide| without_entries(guide, &hidden))
    }

    /// このタブで案内しない `<Leader>` のコマンド（キーは効く）。項目の入力欄は固定長のレコードの定義のタブでだけ、
    /// 伏せ字の切り替えは伏せる項目のある定義のタブでだけ案内する（ほかのタブでは、押しても知らせが出るだけ）
    fn hidden_leader_commands(&self) -> Vec<CommandId> {
        let layout = self.document.language().records();
        let mut hidden = Vec::new();
        if layout.is_none() {
            hidden.push(CommandId::EditRecordField);
        }
        if !layout.is_some_and(RecordLayout::has_masked_field) {
            hidden.push(CommandId::ToggleFieldMasking);
        }
        hidden
    }

    /// 今の本文のキーガイド（[`Self::shown_key_guide`] の、行を除く前）
    fn body_key_guide(&self, cx: &App) -> Option<KeyGuide> {
        if self.key_guide.overview {
            return match &self.body {
                Body::Table { pane, .. } => pane.read(cx).key_guide_overview(),
                Body::Preview(_) => Some(zz_core::app::preview::key_guide_overview(
                    self.config.vim.label_jump,
                )),
                Body::Text | Body::DiffListing(_) => Some(self.vim.machine.key_guide_overview()),
            };
        }
        if !self.key_guide.shown {
            return None;
        }
        match &self.body {
            Body::Table { pane, .. } => pane.read(cx).key_guide(),
            Body::Preview(pane) => pane.read(cx).keys().key_guide(
                &crate::registry::leader(&self.config),
                self.config.vim.label_jump,
            ),
            // 伏せているタブでは、本文から引く字（印の行の頭）の伏せる範囲を `●` にする
            Body::Text | Body::DiffListing(_) => {
                let text = self.editor.read(cx).text();
                match super::records::masking_layout(&self.document) {
                    Some(layout) => self.vim.machine.key_guide(&MaskedText::new(text, layout)),
                    None => self.vim.machine.key_guide(&RopeText(text)),
                }
            }
        }
    }

    /// 帯の場所を決める見えない要素。帯を重ねる枠いっぱいに置き（帯の全体。上下の余白と枠線も）、描かれた帯と
    /// カーソルの行が重なるかを見て、次のフレームからその場所に出す（描いている途中なので、状態を変えるのは
    /// 描き終えてから）。表表示では、カーソルのセルの行と重なるかを見る（本文は表の下に隠れている）。プレビューには
    /// カーソルがない（下に隠したエディタのカーソルは見えない）ので、重ならないとみなして下に出す
    fn measure_key_guide(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let this = cx.entity().downgrade();
        let state = self.editor.clone();
        let table = self.body.table().cloned();
        let cursor =
            matches!(self.body, Body::Text | Body::DiffListing(_)).then(|| self.shown_cursor(cx));
        canvas(
            move |band, window, cx| {
                let row = match &table {
                    Some(table) => table.read(cx).cursor_row_span(cx),
                    None => cursor
                        .and_then(|cursor| state.read(cx).range_to_bounds(&(cursor..cursor)))
                        .map(|caret| (caret.top(), caret.bottom())),
                };
                let covered =
                    row.is_some_and(|(top, bottom)| bottom > band.top() && top < band.bottom());
                window.defer(cx, move |_, cx| {
                    let _ = this.update(cx, |this, cx| {
                        if this.key_guide.placement == Placement::Measuring {
                            this.key_guide.placement = if covered {
                                Placement::Top
                            } else {
                                Placement::Bottom
                            };
                            log::debug!(
                                "key_guide.band_placed at={:?} cursor_row_covered={covered} overview={}",
                                this.key_guide.placement,
                                this.key_guide.overview
                            );
                            cx.notify();
                        }
                    });
                });
            },
            |_, (), _, _| {},
        )
        .absolute()
        .inset_0()
    }

    /// キーガイドの帯。本文の場所（[`DocumentView`] の描き方）のいちばんあとの子にして、本文と本文に重ねるものの
    /// 上に描く: ふつうは本文の場所の下の端（ステータスバーのすぐ上）に、カーソルの行にかかるときは上の端に重ねる。
    /// 場所を決める 1 フレームは、下の端に見えない帯を描いて、帯の全体（上下の余白と枠線も）を測る
    pub(super) fn render_key_guide(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        self.sync_key_guide(window, cx);
        let hints = self.shown_key_guide(cx)?;
        let placement = self.key_guide.placement;
        let measure = (placement == Placement::Measuring).then(|| self.measure_key_guide(cx));
        let language = crate::i18n::language();
        let (entries, note) = lines(&hints, language);
        let entries: Vec<AnyElement> = entries
            .into_iter()
            .map(|(keys, description)| entry_element(keys, description, cx))
            .collect();
        // 見出しは帯の幅いっぱいの 1 段にして、その段の項目を続けて並べる
        let sections: Vec<AnyElement> = sections(&hints, language)
            .into_iter()
            .flat_map(|(title, entries)| {
                let title = div()
                    .w_full()
                    .pt_0p5()
                    .text_color(cx.theme().foreground)
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title)
                    .into_any_element();
                let entries = entries
                    .into_iter()
                    .map(|(keys, description)| entry_element(keys, description, cx));
                std::iter::once(title).chain(entries).collect::<Vec<_>>()
            })
            .collect();
        // 帯の高さの上限から除く 1 行（カーソルの行の高さ。まだ並べていなければウインドウの行の高さ）
        let line_height = self
            .editor
            .read(cx)
            .line_height()
            .unwrap_or_else(|| window.line_height());
        let theme = cx.theme();
        let band = div()
            .id(BAND_ID)
            .w_full()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.key_guide.scroll)
            // 帯の上のマウス（ホイールも）は下の本文へ通さない（帯の中だけを流す）
            .occlude()
            .px_3()
            .py_1p5()
            .flex()
            .flex_wrap()
            .gap_x_4()
            .gap_y_0p5()
            .text_xs()
            .text_color(theme.muted_foreground)
            .bg(theme.status_bar)
            .border_color(theme.border)
            .map(|band| match placement {
                Placement::Top => band.border_b_1(),
                Placement::Bottom => band.border_t_1(),
                Placement::Measuring => band.border_t_1().opacity(0.),
            })
            .children(entries)
            .children(sections)
            .children(note.map(|note| div().w_full().child(note)))
            .test_support();
        // 帯を包む箱。余白も枠線も持たないので、中に重ねた測る要素は帯の全体と同じ場所になる（帯の中に置くと、
        // 帯の余白と枠線の内側しか測れない）。高さは枠（本文から 1 行を除いた所）の半分まで
        let holder = div()
            .relative()
            .w_full()
            .max_h(relative(0.5))
            .flex()
            .flex_col()
            .child(band)
            .children(measure);
        // 帯を本文の場所の端に寄せる枠。本文の場所いっぱいに置き、帯と反対の側を 1 行空ける。枠は何も受けないので、
        // 帯の外の本文はマウスで触れる
        let frame = div()
            .absolute()
            .inset_0()
            .flex()
            .flex_col()
            .map(|frame| match placement {
                Placement::Top => frame.justify_start().pb(line_height),
                Placement::Bottom | Placement::Measuring => frame.justify_end().pt(line_height),
            })
            .child(holder);
        Some(frame.into_any_element())
    }
}

/// 帯の 1 項目（キーと説明）
/// `guide` から、説明が `hidden` のどれかの行を除く（`<Leader>` のあとの行の説明は、コマンドの名前
/// [`crate::registry::name_of`]。待ちのキーガイドの行と、一覧の段の行の両方を見る）
fn without_entries(mut guide: KeyGuide, hidden: &[&str]) -> KeyGuide {
    let keep = |entry: &GuideEntry| !hidden.contains(&entry.description);
    guide.entries.retain(keep);
    for section in &mut guide.sections {
        section.entries.retain(keep);
    }
    guide
}

fn entry_element(keys: String, description: String, cx: &App) -> AnyElement {
    let theme = cx.theme();
    h_flex()
        .w(px(ENTRY_WIDTH))
        .max_w_full()
        .gap_2()
        .child(
            div()
                .min_w(px(KEYS_WIDTH))
                .flex_none()
                .font_family(theme.mono_font_family.clone())
                .font_weight(crate::theme::mono_font_weight(cx))
                .mono_fallbacks(cx)
                .text_color(theme.foreground)
                .child(keys),
        )
        .child(div().min_w_0().truncate().child(description))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use zz_core::vim::Place;

    /// 説明と一言は、その言語の文になる。キーはそのまま
    #[test]
    fn hints_are_translated() {
        let hints = Waiting::G(Place::Normal).guide(
            zz_core::vim::keymap::VIM,
            &zz_core::vim::keymap::Leader::default(),
        );
        let (english, _) = lines(&hints, UiLanguage::En);
        let (japanese, _) = lines(&hints, UiLanguage::Ja);
        let row = |keys: &str, description: &str| (keys.to_string(), description.to_string());
        assert!(english.contains(&row("g", "Go to the first line")));
        assert!(japanese.contains(&row("g", "最初の行へ")));
        assert!(japanese.contains(&row("t", "次のタブ")));
        assert_eq!(english.len(), japanese.len());
    }

    /// 中身つきの行は訳さずに表の前に出し、出し切れなかった分は件数を 1 行で出す
    #[test]
    fn contents_come_first_and_the_rest_is_counted() {
        use zz_core::vim::{CONTENT_ROWS, harness::Harness};
        let mut harness = Harness::new("a|b\n");
        // `a`〜`z` に 1 つずつ入れる（`"0` と名前のないレジスタとクリップボードにも入る）
        for name in 'a'..='z' {
            harness.keys(&format!("\"{name}yl"));
        }
        harness.keys("\"");
        let hints = harness.vim().key_guide(harness.text()).expect("waiting");
        let row = |keys: &str, description: &str| (keys.to_string(), description.to_string());
        let (english, _) = lines(&hints, UiLanguage::En);
        let (japanese, _) = lines(&hints, UiLanguage::Ja);
        assert_eq!(english.first(), Some(&row("\"", "b")));
        assert_eq!(japanese.first(), Some(&row("\"", "b")));
        assert_eq!(english.get(1), Some(&row("a", "b")));
        let rest = 27 - (CONTENT_ROWS - 1);
        let more = english.get(CONTENT_ROWS - 1);
        assert_eq!(more, Some(&row("…", &format!("{rest} more"))));
        let more = japanese.get(CONTENT_ROWS - 1);
        assert_eq!(more, Some(&row("…", &format!("ほか {rest} 件"))));
        assert_eq!(
            english.get(CONTENT_ROWS),
            Some(&row("\"", "Unnamed register"))
        );
    }

    /// 基本のキーの一覧の見出し・説明・一言も、日本語に訳がある（`<Leader>` の段は既定の設定のコマンドの名前）
    #[test]
    fn the_overview_is_translated() {
        let vim = zz_core::vim::Vim::new(zz_core::vim::Settings {
            leader: crate::registry::leader(&zz_core::config::AppConfig::default()),
            ..zz_core::vim::Settings::default()
        });
        let guide = vim.key_guide_overview();
        let english = sections(&guide, UiLanguage::En);
        let japanese = sections(&guide, UiLanguage::Ja);
        assert_eq!(english.len(), 4);
        for ((english, english_entries), (japanese, japanese_entries)) in
            english.iter().zip(&japanese)
        {
            assert_ne!(english, japanese);
            for (english, japanese) in english_entries.iter().zip(japanese_entries) {
                assert_eq!(english.0, japanese.0);
                assert_ne!(english.1, japanese.1, "{english:?}");
            }
        }
        let (_, english_note) = lines(&guide, UiLanguage::En);
        let (_, japanese_note) = lines(&guide, UiLanguage::Ja);
        assert!(english_note.is_some());
        assert_ne!(english_note, japanese_note);
    }

    /// 日本語では、どの待ちの説明と一言にも訳がある（英語のまま出るものがない。`<Leader>` のあとは既定の設定の
    /// コマンドの名前）
    #[test]
    fn every_hint_has_a_japanese_translation() {
        use zz_core::pattern::Direction;
        let after = |key: &'static str| {
            let mut harness = zz_core::vim::harness::Harness::new("a|b\n");
            harness.keys(key);
            harness.vim().waiting().expect("waiting")
        };
        let waits = [
            after("g"),
            after("vg"),
            after("dg"),
            after("gUg"),
            after("Z"),
            after("z"),
            after("d"),
            after("g~"),
            after("di"),
            after("\""),
            after("m"),
            after("'"),
            after("q"),
            after("@"),
            Waiting::Bracket(Direction::Forward, Place::Normal),
            Waiting::Bracket(Direction::Backward, Place::Normal),
            Waiting::Leader(Place::Normal),
        ];
        let leader = crate::registry::leader(&zz_core::config::AppConfig::default());
        for waiting in waits {
            let hints = waiting.guide(zz_core::vim::keymap::VIM, &leader);
            let (english, english_note) = lines(&hints, UiLanguage::En);
            let (japanese, japanese_note) = lines(&hints, UiLanguage::Ja);
            for (english, japanese) in english.iter().zip(&japanese) {
                assert_eq!(english.0, japanese.0);
                assert_ne!(english.1, japanese.1, "{waiting:?}");
            }
            assert_eq!(english_note.is_some(), japanese_note.is_some());
            if english_note.is_some() {
                assert_ne!(english_note, japanese_note, "{waiting:?}");
            }
        }
    }
}
