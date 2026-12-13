//! ステータスバー（左: モード・git・打ちかけのキー・知らせ、または検索の間はモードと入力欄。
//! 右: 選択の要約・位置とメニュー・キーガイドの案内）。
//!
//! 知らせそのもの（出す・消す）は `notices`。
//!
//! 位置の列は行頭から数えるので、手間は行頭からの長さに比例する。描くたびには数え直さず、どのテキストのどこで
//! 数えたか（[`CountedAt`]）と結果を組にして 1 つ覚え、同じなら前の結果を使う（[`PositionMemo`]。選択の要約の覚えと
//! 同じ作り）。

use std::cell::Cell;

use gpui_kit::assets::IconName;
use gpui_kit::base::input::{Rope, RopeExt as _};
use gpui_kit::component::{ActiveTheme, Icon, Sizable as _, h_flex, kbd::Kbd, tooltip::Tooltip};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Action, AnyElement, App, Context, FontWeight, InteractiveElement as _, IntoElement, KeyContext,
    Keystroke, ParentElement, StatefulInteractiveElement as _, Styled, TestSupportExt as _, Window,
    div, px, rems, rgb,
};
use zz_core::app::document::FileWork;
use zz_core::command::CommandId;
use zz_core::config::TabWidth;
use zz_core::config::mode_colors::Badge;
use zz_core::layout::status_column::status_column;
use zz_core::layout::status_fit::{HintFit, TextFit};
use zz_core::text::{TextSource as _, floor_char_boundary};
use zz_core::vim::{ModeKind, Vim};

use super::DocumentView;
use super::status_fit::{BETWEEN, END_PAD, HINT_PAD, HINT_WEIGHT, ITEM_GAP, StatusTexts};
use crate::actions::{ToggleKeyGuide, ToggleVim};
use crate::i18n::t;
use crate::rope_text::RopeText;

/// ステータスバーを誰が描くか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum StatusBarOwner {
    /// この画面の下に自分で描く
    Own,
    /// 外側が描く（差分を左右に並べるとき、2 つの画面で 1 本にする）
    Parent,
}

/// 左下のモード表示（テストで位置を読む）
pub(super) const MODE_BADGE_ID: &str = "mode";
/// ステータスバーの右側（位置とメニュー。テストで位置を読む）
pub(super) const RIGHT_ID: &str = "status-right";
/// ステータスバーの右側のうち、縮めないもの（位置とメニュー。テストで位置を読む）
pub(super) const FIXED_ID: &str = "status-fixed";

/// 選択の要約（位置の左。選んでいる間だけ描く。テストで描いたかを見る）
pub(super) const SUMMARY_ID: &str = "selection-summary";

/// 右端の、キーガイドを開くキーの案内（Vim を使っている間だけ描く。テストで描いたか・位置・押すとどうなるかを見る。
/// 場面は `status-bar.key-guide-hint` で押す。`key-guide` はキーガイドの帯そのものの名前）
pub(super) const KEY_GUIDE_HINT_ID: &str = "key-guide-hint";

/// 新しいファイル（まだファイルのないタブ）の印（保存するまで描く。テストで描いたかを見る）
pub(super) const NEW_FILE_ID: &str = "new-file";

/// 裏のスレッドで読んでいる・書いている間の印（読み込み中・保存中。テストで描いたかを見る）
pub(super) const FILE_WORK_ID: &str = "file-work";

/// ステータスバー全体（場面が `status-bar.<中の名前>` で押す所を探すときの、コンポーネントの名前）
const STATUS_BAR_ID: &str = "status-bar";

/// 右端の案内に出す、キーガイドを開くキー（`leader` は `Space ?`、`shortcut` は `F1`）。どちらの OS も `<Leader>`
/// のほうを出す（F1 はそのまま効くが見せない。Mac のキーボードの F1 は fn が要るので、そろえて `<Leader>` に）。
/// `<Leader>` のキーを割り当てていなければ F1 を、どちらもなければ出さない
fn key_guide_keys(leader: Option<String>, shortcut: Option<String>) -> Option<String> {
    leader.or(shortcut)
}

/// どこでも（文脈なしで）`action` を呼ぶアプリのショートカットの名前（`F1`。続けて打つキーは空白で区切る）
fn shortcut_keys(action: &dyn Action, window: &Window) -> Option<String> {
    let binding =
        window.highest_precedence_binding_for_action_in_context(action, KeyContext::default())?;
    let keys: Vec<String> = binding
        .keystrokes()
        .iter()
        .map(|keystroke| {
            Kbd::format(&Keystroke {
                modifiers: *keystroke.modifiers(),
                key: keystroke.key().into(),
                key_char: None,
            })
        })
        .collect();
    Some(keys.join(" "))
}

/// `offset` の行と列（どちらも 1 始まり。列は VS Code と同じく、行頭から文字をコードポイントで数え、タブ文字は次の
/// タブの位置まで進める。[`status_column`]）。テキストの外はテキストの終わり、文字の途中はその文字にする。
/// `tab_width` はそのタブのタブの幅。
///
/// タブ文字の所で列が変わるので、行頭からカーソルまでを Rope から写さずに数える（手間は行頭からの長さに比例する）
fn line_and_column(text: &Rope, offset: usize, tab_width: TabWidth) -> (usize, usize) {
    let offset = floor_char_boundary(&RopeText(text), offset.min(text.len()));
    let row = text.offset_to_point(offset).row;
    let start = text.line_start_offset(row);
    let column = status_column(text.slice(start..offset).chunks(), tab_width);
    (row + 1, column)
}

/// どのテキストのどこで行と列を数えたか（同じなら、行と列も同じ）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct CountedAt {
    /// テキストの版（[`zz_core::app::document::Document::generation`]）
    generation: u64,
    /// テキストの長さ（版が上がる前にテキストが変わっていても、長さが違えば古い結果を使わない）
    len: usize,
    /// カーソルの位置（バイト）
    offset: usize,
    /// そのタブのタブの幅（`:set ts` で変わる）
    tab_width: TabWidth,
}

/// 最後に数えた位置と、その行と列。
///
/// 描くとき（`&self`）に覚えさせるので `Cell` に入れる。テキストを変えたときは捨てる（`forget_text_copy`）
#[derive(Default)]
pub(super) struct PositionMemo {
    latest: Cell<Option<(CountedAt, (usize, usize))>>,
    /// 数えた回数（テストで、描くたびに数え直していないことを確かめる）
    #[cfg(test)]
    counted: Cell<usize>,
}

impl PositionMemo {
    /// `at` の行と列。前に数えたものと同じなら、数えずに前の結果を返す
    fn get(&self, at: CountedAt, count: impl FnOnce() -> (usize, usize)) -> (usize, usize) {
        if let Some((_, found)) = self.latest.get().filter(|(counted, _)| *counted == at) {
            return found;
        }
        #[cfg(test)]
        self.counted.set(self.counted.get() + 1);
        let found = count();
        self.latest.set(Some((at, found)));
        found
    }

    /// 覚えを捨てる（テキストが変わった・変わったかもしれない）
    pub(super) fn forget(&self) {
        self.latest.set(None);
    }
}

#[cfg(test)]
impl DocumentView {
    /// ステータスバーの行と列を数えた回数
    pub(super) fn status_position_count(&self) -> usize {
        self.status_position.counted.get()
    }
}

/// モード表示の右に出す文字（打ちかけのキーと知らせ）
fn status_text(pending: String, message: Option<&str>) -> String {
    match message {
        Some(message) if pending.is_empty() => message.to_string(),
        Some(message) => format!("{pending}  {message}"),
        None => pending,
    }
}

impl DocumentView {
    /// ステータスバーを外側に任せる（[`Self::render_status_bar`] を外側が呼んで描く）
    pub fn delegate_status_bar(&mut self, cx: &mut Context<Self>) {
        self.status_bar_owner = StatusBarOwner::Parent;
        cx.notify();
    }

    /// ステータスバーに出すモード（表表示なら表のモード。コマンドラインを開いている間はどちらでも COMMAND）
    pub(super) fn shown_mode(&self, cx: &App) -> ModeKind {
        match (self.body.table().map(|pane| pane.read(cx)), self.vim.mode()) {
            (Some(pane), mode) if mode != ModeKind::CommandLine => pane.mode(),
            (_, mode) => mode,
        }
    }

    /// モード表示の右に出す文字（打ちかけのキーと知らせ）
    pub(super) fn status(&self, cx: &App) -> String {
        let vim = self.active_vim();
        let pending = match (vim, self.body.table().map(|pane| pane.read(cx))) {
            (None, _) => String::new(),
            (Some(_), Some(pane)) => pane.pending_keys(),
            (Some(vim), None) => vim.pending_keys(),
        };
        // マクロを記録している間は、打ちかけのキーの前に出す（Vim の「recording @a」）
        let pending = match vim.and_then(Vim::recording_macro) {
            Some(register) => {
                let recording = crate::i18n::tf!("Recording @{}", register);
                format!("{recording} {pending}").trim_end().to_string()
            }
            None => pending,
        };
        // 置いたカーソルがあれば、その数をいちばん前に出す
        let cursors = match vim.map(|vim| vim.placed_cursors().len()) {
            Some(0) | None => None,
            Some(1) => Some(crate::i18n::t("1 cursor").to_string()),
            Some(count) => Some(crate::i18n::tf!("{} cursors", count)),
        };
        let pending = match cursors {
            Some(cursors) => format!("{cursors} {pending}").trim_end().to_string(),
            None => pending,
        };
        status_text(pending, self.notices.text())
    }

    /// モード表示に出すモード（Vim を使わないときは `None`。表示はキーボードのアイコン）
    fn badge_mode(&self, cx: &App) -> Option<ModeKind> {
        self.active_vim().map(|_| self.shown_mode(cx))
    }

    /// モード表示を描く色（Vim が OFF のときと、設定の `vim.mode_colors` が OFF のときは `None`）
    pub(super) fn mode_badge(&self, cx: &App) -> Option<Badge> {
        crate::theme::mode_badge(self.badge_mode(cx)?, cx)
    }

    /// ステータスバー左のモード表示。押すと Vim を ON / OFF にする。Vim を使うときはモードの名前（`NORMAL` など）、
    /// 使わないときはキーボードのアイコンだけを控えめな色で出す（「VIM OFF」の文字や、Vim のモードの名前に見える文字は出さない）
    fn render_mode_badge(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let mode = self.badge_mode(cx);
        let tooltip = if mode.is_some() {
            t("Toggle Vim on / off")
        } else {
            t("Vim is off (click to turn on)")
        };
        // ステータスバーの左下の角を、高さいっぱいにモードの色で塗る（ボタンの形にはしない）
        let badge = div()
            .id(MODE_BADGE_ID)
            .h_full()
            .px_3()
            .flex()
            .items_center()
            .font_weight(FontWeight::MEDIUM)
            .cursor_pointer()
            .tooltip(move |window, cx| Tooltip::new(tooltip).build(window, cx))
            .on_click(|_, window, cx| window.dispatch_action(Box::new(ToggleVim), cx));
        let badge = match mode {
            Some(mode) => badge.child(mode.display_name()),
            None => badge.child(
                Icon::new(IconName::Keyboard)
                    .small()
                    .text_color(theme.muted_foreground),
            ),
        };
        match self.mode_badge(cx) {
            Some(colors) => badge
                .bg(rgb(colors.background.to_u32()))
                .text_color(rgb(colors.text.to_u32()))
                .test_support(),
            None => badge.text_color(theme.muted_foreground).test_support(),
        }
    }

    /// ステータスバーに出す位置。テキストは `行:列`（どちらも 1 始まりで、列は VS Code と同じ数え方。[`line_and_column`]。
    /// `zz 名前:行:列` で開くときの書き方と同じ形）、表表示はセルの名前（`B11`）。差分の一覧は、一覧の中の段でなくファイルの行と、その行の列
    /// （行の決め方は [`zz_core::app::diff::LineInfo::file_line`]）。ファイルの行でない段（省いた印・空き行など）では
    /// 何も出さない。
    ///
    /// 選んでいる間も、カーソルを描いている所の位置を出す（選んだ広さは選択の要約が出す）。Vim の Visual モードでは、
    /// エディタコンポーネントの選択の端はカーソルの文字の後ろにあるので、描いているブロックカーソルの文字で数える。
    ///
    /// テキストの版・長さ・カーソル・タブの幅が前に数えたときと同じなら、数え直さない（[`PositionMemo`]）
    pub(crate) fn position(&self, cx: &App) -> String {
        if let Some(pane) = self.body.table() {
            return pane.read(cx).position();
        }
        let offset = self.shown_cursor(cx);
        let text = self.editor.read(cx).text();
        let tab_width = self.document.tab_width(&self.config);
        let at = CountedAt {
            generation: self.document.generation(),
            len: text.len(),
            offset,
            tab_width,
        };
        let (line, column) = self
            .status_position
            .get(at, || line_and_column(text, offset, tab_width));
        match self.body.diff_marks() {
            None => format!("{line}:{column}"),
            Some(marks) => marks
                .file_line(RopeText(text).line_of(offset))
                .map_or_else(String::new, |line| format!("{line}:{column}")),
        }
    }

    /// ステータスバーの右端に出す、キーガイドを開くキー（[`key_guide_keys`]）。キーガイドは Vim のキーの一覧なので、
    /// Vim を使っていないときは出さない。プレビューのキーガイドは Vim によらないので、Vim を使っていなくても出す。
    /// プレビューでも `<Leader>` はテキストと同じ（`Space ?`）。`<Leader>` で開けない設定なら、プレビューのキー（`?`）を出す
    pub(super) fn key_guide_hint(&self, window: &Window) -> Option<String> {
        let shortcut = shortcut_keys(&ToggleKeyGuide, window);
        let leader = crate::registry::leader(&self.config).keys_for(CommandId::ToggleKeyGuide);
        if self.shows_preview() {
            let key = leader.unwrap_or_else(|| zz_core::app::preview::KEY_GUIDE_KEY.to_string());
            return key_guide_keys(Some(key), shortcut);
        }
        self.active_vim()?;
        key_guide_keys(leader, shortcut)
    }

    /// ステータスバーの右端の、キーガイドを開くキー `keys` の案内（キーだけ）。押しても開く。
    /// 左下のモード表示と同じく、右下の角を高さいっぱいに塗る。色はモードに合わせて変わらない
    /// （[`crate::theme::key_guide_badge`]）
    fn render_key_guide_hint(keys: String, cx: &Context<Self>) -> impl IntoElement + use<> {
        let hint = div()
            .id(KEY_GUIDE_HINT_ID)
            .flex_none()
            .h_full()
            .px(HINT_PAD)
            .flex()
            .items_center()
            .font_weight(HINT_WEIGHT)
            .cursor_pointer()
            .tooltip(|window, cx| Tooltip::new(t("Key Guide")).build(window, cx))
            .on_click(cx.listener(|view, _, window, cx| {
                view.toggle_overview("status_bar_click", window, cx);
            }))
            .child(keys);
        match crate::theme::key_guide_badge(cx) {
            Some(colors) => hint
                .bg(rgb(colors.background.to_u32()))
                .text_color(rgb(colors.text.to_u32()))
                .test_support(),
            None => hint.test_support(),
        }
    }

    /// ステータスバー（左: モード・打ちかけのキー・知らせ、または検索の間はモードと入力欄。
    /// 右: 選択の要約・位置とメニュー・キーガイドの案内）。
    ///
    /// ウインドウが狭ければ、キーガイドの案内を隠す → 知らせを切り詰める → レコードの案内を切り詰める、の順で
    /// 収める（[`zz_core::layout::status_fit`]。幅は前に描いたときに測ったもの。
    /// [`super::status_fit::StatusMeasure`]）。モード表示・位置・メニューは縮めない。選択の要約は、ほかを置いて
    /// 残った幅に収まるだけ出す
    pub fn render_status_bar(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let position = self.position(cx);
        let summary = self
            .selection_summary(cx)
            // 幅が足りなければ、折り返さずに切り詰める（いちばん先に縮む）
            .map(|summary| {
                div()
                    .id(SUMMARY_ID)
                    .min_w_0()
                    .truncate()
                    .child(summary)
                    .test_support()
            });
        let command_line = self.render_command_line(cx);
        let menus = self.render_status_menus(cx);
        let records = self.records.status(&self.document);
        let texts = StatusTexts {
            notice: match command_line {
                Some(_) => String::new(),
                None => self.status(cx),
            },
            records: records.as_ref().map(|(text, _)| text.clone()),
            hint: self.key_guide_hint(window),
            summary_gap: match summary {
                Some(_) => ITEM_GAP,
                None => rems(0.),
            },
        };
        let fit = self.status_measure.fit(&texts, window);
        let records =
            records.and_then(|records| self.records.render_status(records, fit.records, cx));
        let key_guide_hint = match fit.key_guide_hint {
            HintFit::Shown => texts.hint.clone(),
            HintFit::Hidden => None,
        }
        .map(|keys| Self::render_key_guide_hint(keys, cx));
        let left = self.render_status_left(command_line, &texts.notice, fit.notice, cx);
        let theme = cx.theme();
        // 右側は、要約の分だけ縮められる。位置とメニューは縮めない（要約が長くても押し出されない）。
        // キーガイドの案内は右端に付ける（案内を描かなければ右端を空ける）
        let measure = &self.status_measure;
        let right = h_flex()
            .id(RIGHT_ID)
            .min_w_0()
            .gap(ITEM_GAP)
            .when(key_guide_hint.is_none(), |this| this.pr(END_PAD))
            .items_center()
            .text_color(theme.muted_foreground)
            .children(summary)
            .child(
                h_flex()
                    .on_children_prepainted(measure.measure_fixed(records.is_some()))
                    .id(FIXED_ID)
                    .flex_none()
                    .gap_2()
                    .items_center()
                    .child(position)
                    .children(menus)
                    .children(records)
                    .test_support(),
            )
            .children(key_guide_hint)
            .test_support();
        h_flex()
            .id(STATUS_BAR_ID)
            .relative()
            .h(px(28.))
            .flex_none()
            .items_stretch()
            .justify_between()
            .gap(BETWEEN)
            .text_xs()
            .border_t_1()
            .border_color(theme.border)
            .bg(theme.status_bar)
            .child(left)
            .child(right)
            .child(measure.finish(texts))
    }

    /// ステータスバーの左（モード・git・新しいファイル・読み書きの印・知らせ、または検索の間はモードと入力欄）。
    /// 知らせ `notice` は、幅が足りなければ折り返さずに `fit` の幅に切り詰める
    fn render_status_left(
        &self,
        command_line: Option<AnyElement>,
        notice: &str,
        fit: TextFit,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let measure = &self.status_measure;
        let mode_badge = self.render_mode_badge(cx);
        // 検索の間もモード表示（COMMAND）を残し、その右の入力欄は右側までの残りの幅を使う
        if let Some(command_line) = command_line {
            return h_flex()
                .on_children_prepainted(measure.measure_left())
                .flex_1()
                .min_w_0()
                .items_stretch()
                .gap_2()
                .child(mode_badge)
                .child(command_line)
                .into_any_element();
        }
        let git = self.render_git_menu(cx);
        // 新しいファイルとして開いたタブは、保存するまで「新しいファイル」と出す（名前の打ち間違いに気づくため。
        // Neovim の `[New]`）
        let new_file = self.is_new_file().then(|| {
            div()
                .id(NEW_FILE_ID)
                .flex()
                .items_center()
                .text_color(cx.theme().muted_foreground)
                .child(t("New File"))
                .test_support()
        });
        // 裏のスレッドで読んでいる・書いている間は、そう出す（保存済みにするのは書き終えてから）
        let file_work = self.document.file_work().map(|work| {
            let label = match work {
                FileWork::Reading => t("Loading"),
                FileWork::Writing => t("Saving"),
            };
            div()
                .id(FILE_WORK_ID)
                .flex()
                .items_center()
                .text_color(cx.theme().muted_foreground)
                .child(label)
                .test_support()
        });
        let theme = cx.theme();
        let status_color =
            if self.notices.shows_error() && self.vim.machine.command_line().is_none() {
                theme.danger
            } else {
                theme.foreground
            };
        h_flex()
            .on_children_prepainted(measure.measure_left())
            .items_stretch()
            .gap_2()
            .child(mode_badge)
            .children(git)
            .children(new_file)
            .children(file_work)
            .child(
                h_flex()
                    .text_color(status_color)
                    .when_some(fit.limit(), |this, width| this.max_w(px(width)))
                    .child(div().min_w_0().truncate().child(notice.to_string())),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    /// テストのタブの幅
    const TAB: usize = 4;

    fn tab_width() -> TabWidth {
        TabWidth::new(TAB).unwrap()
    }

    fn at(generation: u64, offset: usize) -> CountedAt {
        CountedAt {
            generation,
            len: 10,
            offset,
            tab_width: tab_width(),
        }
    }

    /// 同じテキストの同じ所なら数え直さない（描くたびに呼んでも、数えるのはテキストかカーソルが変わったときだけ）
    #[test]
    fn the_same_position_is_counted_once() {
        let memo = PositionMemo::default();
        let counted = Cell::new(0);
        let get = |at: CountedAt| {
            memo.get(at, || {
                counted.set(counted.get() + 1);
                (1, counted.get())
            })
        };
        let first = get(at(1, 5));
        for _ in 0..100 {
            assert_eq!(get(at(1, 5)), first);
        }
        assert_eq!(counted.get(), 1);
        // カーソル・版・長さ・タブの幅のどれかが違えば数え直し、その結果を返す
        assert_eq!(get(at(1, 6)), (1, 2));
        assert_eq!(get(at(2, 6)), (1, 3));
        assert_eq!(
            get(CountedAt {
                len: 11,
                ..at(2, 6)
            }),
            (1, 4)
        );
        let wide = TabWidth::new(8).unwrap();
        assert_eq!(
            get(CountedAt {
                len: 11,
                tab_width: wide,
                ..at(2, 6)
            }),
            (1, 5)
        );
        assert_eq!(counted.get(), 5);
        // 捨てたら数え直す
        get(at(3, 6));
        memo.forget();
        get(at(3, 6));
        assert_eq!(counted.get(), 7);
    }

    /// 行頭から 1 文字ずつ数えた行と列（1 始まり）。行と、行頭から何文字目かはエディタコンポーネントの
    /// `offset_to_position` で求め、タブ文字は次のタブの位置まで進める
    fn counted(text: &Rope, offset: usize) -> (usize, usize) {
        let position = text.offset_to_position(offset);
        let line = text.slice_line(position.line as usize).to_string();
        let column =
            line.chars()
                .take(position.character as usize)
                .fold(0, |column, ch| match ch {
                    '\t' => column + TAB - column % TAB,
                    _ => column + 1,
                });
        (position.line as usize + 1, column + 1)
    }

    /// 1 文字の並びを作る材料: 半角・全角・絵文字（UTF-16 で 2 つ）・結合文字・タブ文字・改行
    const PIECES: [&str; 7] = ["a", "あ", "😀", "e\u{301}", "\t", "\n", "bc"];

    /// 塊をまたぐ長い行（全角と絵文字まじり。タブ文字のあるものとないもの）の、行頭・途中・行末と文字の途中で、
    /// 行頭から 1 文字ずつ数えたものと同じ
    #[test]
    fn columns_in_a_long_line_across_chunks_match_counting() {
        for (line, end) in [
            ("aあ😀".repeat(20_000), 60_001),
            ("aあ\t😀".repeat(20_000), 80_002),
        ] {
            columns_in_a_long_line_match_counting(&line, end);
        }
    }

    /// `line` を 2 行目に置いて確かめる（`end` はその行末の列）
    fn columns_in_a_long_line_match_counting(line: &str, end: usize) {
        let text = Rope::from(format!("first\n{line}\nlast").as_str());
        let start = "first\n".len();
        for offset in [
            0,
            3,
            start,
            start + 1,
            start + 4,
            start + 8,
            start + line.len() / 2,
            start + line.len() / 2 + 2,
            start + line.len() - 4,
            start + line.len() - 2,
            start + line.len(),
            text.len(),
            text.len() + 10,
        ] {
            assert_eq!(
                line_and_column(&text, offset, tab_width()),
                counted(&text, offset),
                "{offset}"
            );
        }
        assert_eq!(
            line_and_column(&text, start + line.len(), tab_width()),
            (2, end)
        );
    }

    proptest! {
        /// どのテキストのどの位置でも（文字の途中・テキストの外も）、行頭から数えた行と列と同じ
        #[test]
        fn line_and_column_match_counting_from_the_line_start(
            pieces in proptest::collection::vec(0..PIECES.len(), 0..400),
            at in 0usize..2_000,
        ) {
            let text: String = pieces.iter().map(|&piece| PIECES[piece]).collect();
            let rope = Rope::from(text.as_str());
            let offset = at % (text.len() + 2);
            prop_assert_eq!(line_and_column(&rope, offset, tab_width()), counted(&rope, offset));
        }
    }

    #[test]
    fn status_shows_pending_keys_before_notice() {
        assert_eq!(status_text(String::new(), None), "");
        assert_eq!(status_text("2d".to_string(), None), "2d");
        assert_eq!(status_text(String::new(), Some("Saved")), "Saved");
        assert_eq!(status_text("2d".to_string(), Some("Saved")), "2d  Saved");
    }

    /// キーガイドの案内は、どちらの OS も `<Leader>` のキーを出し、なければ F1 を出す
    #[test]
    fn the_key_guide_hint_prefers_the_leader() {
        let leader = || Some("Space ?".to_string());
        let f1 = || Some("F1".to_string());
        assert_eq!(key_guide_keys(leader(), f1()), leader());
        assert_eq!(key_guide_keys(leader(), None), leader());
        assert_eq!(key_guide_keys(None, f1()), f1());
        assert_eq!(key_guide_keys(None, None), None);
    }
}
