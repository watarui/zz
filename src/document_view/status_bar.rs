//! ステータスバー（左: モード・git・打ちかけのキー・知らせ、または検索の間はモードと入力欄。
//! 右: 選択の要約・位置とメニュー）。
//!
//! 知らせそのもの（出す・消す）は `notices`。
//!
//! 位置の列は行頭から数えるので、手間は行頭からの長さに比例する。描くたびには数え直さず、どのテキストのどこで
//! 数えたか（[`CountedAt`]）と結果を組にして 1 つ覚え、同じなら前の結果を使う（[`PositionMemo`]。選択の要約の覚えと
//! 同じ作り）。

use gpui_kit::base::input::{Rope, RopeExt as _};
use gpui_kit::component::{ActiveTheme, h_flex};
use gpui_kit::{
    AnyElement, App, Context, InteractiveElement as _, IntoElement, ParentElement, Styled,
    TestSupportExt as _, Window, div, px, rems,
};
use zz_core::app::document::FileWork;
use zz_core::config::TabWidth;
use zz_core::layout::status_column::status_column;
use zz_core::text::{RopeText, TextSource as _, floor_char_boundary};
use zz_core::vim::{ModeKind, Vim};

use super::DocumentView;
use crate::status_parts::{CountedAt, Memo};

/// ステータスバーを誰が描くか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum StatusBarOwner {
    /// この画面の下に自分で描く
    Own,
    /// 外側が描く（差分を左右に並べるとき、2 つの画面で 1 本にする）
    Parent,
}

/// 左下のモード表示（テストで位置を読む）
#[cfg(test)]
pub(super) use crate::status_parts::MODE_BADGE_ID;
/// ステータスバーの右側（位置とメニュー。テストで位置を読む）
pub(super) const RIGHT_ID: &str = "status-right";
/// ステータスバーの右側のうち、縮めないもの（位置とメニュー。テストで位置を読む）
pub(super) const FIXED_ID: &str = "status-fixed";

/// 選択の要約（位置の左。選んでいる間だけ描く。テストで描いたかを見る）
pub(super) const SUMMARY_ID: &str = "selection-summary";

/// 新しいファイル（まだファイルのないタブ）の印（保存するまで描く。テストで描いたかを見る）
pub(super) const NEW_FILE_ID: &str = "new-file";

/// 裏のスレッドで読んでいる・書いている間の印（読み込み中・保存中。テストで描いたかを見る）
pub(super) const FILE_WORK_ID: &str = "file-work";

/// ステータスバー全体（場面が `status-bar.<中の名前>` で押す所を探すときの、コンポーネントの名前）
const STATUS_BAR_ID: &str = "status-bar";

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

/// 最後に数えた位置と、その行と列。テキストを変えたときは捨てる（`forget_text_copy`）
pub(super) type PositionMemo = Memo<CountedAt, (usize, usize)>;

#[cfg(test)]
impl DocumentView {
    /// ステータスバーの行と列を数えた回数
    pub(super) fn status_position_count(&self) -> usize {
        self.status_position.counted()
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
        crate::status_parts::status_text(
            pending,
            vim.and_then(Vim::recording_macro),
            self.notices.text(),
        )
    }

    /// モード表示に出すモード（Vim を使わないときは `None`。表示はキーボードのアイコン）
    fn badge_mode(&self, cx: &App) -> Option<ModeKind> {
        self.active_vim().map(|_| self.shown_mode(cx))
    }

    /// モード表示を描く色（Vim が OFF のときは `None`。テストで、描く色を確かめる）
    #[cfg(test)]
    pub(super) fn mode_badge(&self, cx: &App) -> Option<zz_core::config::mode_colors::Badge> {
        crate::theme::mode_badge(self.badge_mode(cx)?, cx)
    }

    /// ステータスバー左のモード表示（[`crate::status_parts::mode_badge`]）
    fn render_mode_badge(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        crate::status_parts::mode_badge(self.badge_mode(cx), cx)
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
            .get(at, |_| line_and_column(text, offset, tab_width));
        match self.body.diff_marks() {
            None => format!("{line}:{column}"),
            Some(marks) => marks
                .file_line(RopeText(text).line_of(offset))
                .map_or_else(String::new, |line| format!("{line}:{column}")),
        }
    }

    /// ステータスバー（左: モード・打ちかけのキー・知らせ、または検索の間はモードと入力欄。
    /// 右: 選択の要約・位置とメニュー）。
    ///
    /// ウインドウが狭ければ、知らせと選択の要約を `…` で切り詰める。それでも収まらなければ、右の端から切れる
    pub fn render_status_bar(
        &self,
        _: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let position = self.position(cx);
        let summary = self
            .selection_summary(cx)
            // 幅が足りなければ、折り返さずに切り詰める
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
        let notice = match command_line {
            Some(_) => String::new(),
            None => self.status(cx),
        };
        let left = self.render_status_left(command_line, notice, cx);
        let theme = cx.theme();
        // 右側は、要約の分だけ縮められる。位置とメニューは縮めない（要約が長くても押し出されない）
        let right = h_flex()
            .id(RIGHT_ID)
            .min_w_0()
            .gap(rems(0.5))
            .pr(rems(0.75))
            .items_center()
            .text_color(theme.muted_foreground)
            .children(summary)
            .child(
                h_flex()
                    .id(FIXED_ID)
                    .flex_none()
                    .gap_2()
                    .items_center()
                    .child(position)
                    .children(menus)
                    .test_support(),
            )
            .test_support();
        h_flex()
            .id(STATUS_BAR_ID)
            .relative()
            .h(px(28.))
            .flex_none()
            .overflow_hidden()
            .items_stretch()
            .justify_between()
            .gap(rems(1.))
            .text_xs()
            .border_t_1()
            .border_color(theme.border)
            .bg(theme.status_bar)
            .child(left)
            .child(right)
    }

    /// ステータスバーの左（モード・git・新しいファイル・読み書きの印・知らせ、または検索の間はモードと入力欄）。
    /// 知らせ `notice` は、幅が足りなければ折り返さずに切り詰める
    fn render_status_left(
        &self,
        command_line: Option<AnyElement>,
        notice: String,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mode_badge = self.render_mode_badge(cx);
        // 検索の間もモード表示（COMMAND）を残し、その右の入力欄は右側までの残りの幅を使う
        if let Some(command_line) = command_line {
            return h_flex()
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
                .child("New File")
                .test_support()
        });
        // 裏のスレッドで読んでいる・書いている間は、そう出す（保存済みにするのは書き終えてから）
        let file_work = self.document.file_work().map(|work| {
            let label = match work {
                FileWork::Reading => "Loading",
                FileWork::Writing => "Saving",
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
            .min_w_0()
            .items_stretch()
            .gap_2()
            .child(mode_badge)
            .children(git)
            .children(new_file)
            .children(file_work)
            .child(
                h_flex()
                    .min_w_0()
                    .text_color(status_color)
                    .child(div().min_w_0().truncate().child(notice)),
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
        let counted = std::cell::Cell::new(0);
        let get = |at: CountedAt| {
            memo.get(at, |_| {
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
}
