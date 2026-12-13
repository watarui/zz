//! Vim の状態機械に起きたこと（キー・選択の変化・クリップボード）を渡し、返った依頼（[`VimEffect`]）を当てる。
//!
//! effects as data の解釈器。エディタコンポーネントへの選択・置き換え・元に戻す、ほかの機能（コマンドライン・
//! 付帯情報・タブの並び）への頼みに直す。Ex コマンドのうちファイルや外部コマンドを扱うものは `ex_effects`。
//! 読み取り専用のタブでは、テキストを変える操作を通さず（[`Verdict::Block`]）、Vim を操作の前に戻す。
//! 項目を伏せているタブでは、本文の字を引く知らせ（`ga`・`g8`・`:marks`）から、伏せている所の値を除く。

use std::ops::Range;
use std::time::Instant;

use gpui_kit::base::input::RopeExt as _;
use gpui_kit::base::input::{Backspace, DisplayPoint, Enter, IndentInline};
use gpui_kit::component::input::{EditorState, InputState};
use gpui_kit::{
    App, BackgroundExecutor, Bounds, Context, Entity, LineWrapper, Pixels, Task, Window, px, size,
};
use zz_core::app::document::{DocumentEvent, Verdict};
use zz_core::command::CommandId;
use zz_core::encoding::LineEnding;
use zz_core::i18n::Message;
use zz_core::key::Millis;
use zz_core::text::{TextSource as _, floor_char_boundary, next_char, previous_char};
use zz_core::transform::typing::{
    Fixup, after_indent_backspace, after_line_break, after_line_break_at_cursors, after_tab,
};
use zz_core::user_text::UserText;
use zz_core::vim::{
    CommandLineKind, Event, ModeKind, Notice, Reaction, ScreenRow, ScreenRows, SelectionHead,
    Settings, View, Viewport, Vim, VimEffect, VimOption, VimUse, VisibleLines, Wrap,
};

use super::command_line::ExUi;
use super::edit_history::UndoDirection;
use super::editor::{TextChange, screen_of};
use super::notices::Shown;
use super::preview::PreviewCloser;
use super::records::{MASK_GLYPH, covers, masked_rows};
use super::shared_text::SharedSource;
use super::{DocumentView, DocumentViewEvent, diff_listing};
use crate::rope_text::RopeText;

/// Vim の状態機械と、それにしか使わない Shell の持ち物（キーの時刻の起点・矩形選択の覚え・
/// コマンドラインの入力欄・`:!` で動かしている外部コマンド）
pub(super) struct VimSide {
    /// Vim の状態機械
    pub(super) machine: Vim,
    /// キーの時刻の起点（`jk` の待ち時間に使う）
    started: Instant,
    /// キーの時刻を測る GPUI の時計（`BackgroundExecutor::now`。アプリでは本物の時刻、テストでは `advance_clock`
    /// で進む。本物の時計で測ると、遅い機械のテストでキーの間に待ち時間が過ぎる）
    clock: BackgroundExecutor,
    /// 矩形選択で最後に選んだ行ごとの範囲（Vim が決めた形のまま覚えておく。エディタコンポーネントの選択の一覧は、
    /// 重なる・接する範囲をまとめ、端を文字の境界に寄せるので、同じ形とは限らない）
    pub(super) block: Vec<Range<usize>>,
    /// コマンドライン（`/` `?` `:`）の入力欄
    pub(super) command_line: Entity<InputState>,
    /// `:` の入力をどこに出すか
    pub(super) ex_ui: ExUi,
    /// `:!` `:r !` で動かしている外部コマンド。捨てるとプロセスも止まる（タブを閉じたとき・
    /// 次のコマンドを動かしたとき）
    running_command: Option<Task<()>>,
    /// 最後に [`DocumentView::send_to_vim`] で渡したイベントでキーが失敗したか（モーションが動けない・戻す段がない・
    /// 読み取り専用やプレビューで編集を止めた。依頼を当てる間に Vim に渡した知らせは数えない）。`:norm` がその行の
    /// 残りのキーをやめるのに使う
    pub(super) failed: bool,
    /// このタブでコピーしたかもしれず、クリップボードをまだ読んでいない（次のキーを Vim に渡す前に読む。
    /// [`DocumentView::read_clipboard_before_next_key`]）
    pub(super) clipboard_unread: bool,
    /// Vim が頼んだ置き換え（[`VimEffect::Replace`]）を当てている間。記録したその置き換えは、置いたカーソルに
    /// 知らせない（Vim が自分で数える。知らせると 2 度ずれる）
    pub(super) replacing: bool,
    /// 使用回数に数えないキーを Vim に渡している入れ子の深さ（0 なら数える）。`:norm` が打つキー（数えると、1000 行に
    /// 当てた `:norm dd` で `d` が 1000 増える）と、表表示がコマンドラインを開くために渡す `:`（表が数えた）
    pub(super) uncounted: usize,
}

impl VimSide {
    pub(super) fn new(
        settings: Settings,
        command_line: Entity<InputState>,
        clock: BackgroundExecutor,
    ) -> Self {
        Self {
            machine: Vim::new(settings),
            started: clock.now(),
            clock,
            block: Vec::new(),
            command_line,
            ex_ui: ExUi::Bar,
            running_command: None,
            failed: false,
            clipboard_unread: false,
            replacing: false,
            uncounted: 0,
        }
    }

    /// 今のモード（Vim を使わないときも状態機械のモード）
    pub(super) fn mode(&self) -> ModeKind {
        self.machine.mode()
    }

    /// キーの時刻（画面を作ってからのミリ秒。`jk` の待ち時間に使う）
    pub(super) fn now(&self) -> Millis {
        let elapsed = self.clock.now().saturating_duration_since(self.started);
        Millis(u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX))
    }

    /// 外部コマンドを動かす。前のコマンドがまだ動いていれば、捨てて止める
    /// （前のコマンドの結果が、あとから当たることもない）
    pub(super) fn run(&mut self, task: Task<()>) {
        self.running_command = Some(task);
    }

    /// 外部コマンドが終わった。終わったあとの処理の中で呼ぶ（このあとに `.await` はないので、
    /// 手放しても取り消しにはならない）
    pub(super) fn finished(&mut self) {
        self.running_command = None;
    }
}

/// エディタコンポーネントに見えている行を Vim に渡す形にする（まだ描いていなければ既定の値）。
///
/// Vim には、全部見えている段（上下の端で欠けた段を除く。[`zz_core::app::screen::Screen::full_rows`]）の行だけを渡す（`H` `L` や
/// `Ctrl-Y` が欠けた行へカーソルを置くと、[`DocumentView::reveal_cursor`] が見える所へスクロールし直す）。
/// 余白（`scroll_margin`）は、キーで動いたあとに空ける段の数と同じ。折り返した行は、端の段が見えていれば
/// 見えている行に数え、行ごとに全部見えている段の数と、一番上の行の頭が隠れているかも渡す（`H` `M` `L` は、
/// [`DocumentView::reveal_cursor`] と同じく余白を段で数える: [`visible_lines`]）。
///
/// `with_text` に本文の半角の幅（行末に重ねるラベルの幅）を渡せば、ラベルジャンプ（`gs`）の候補を探す所
/// （[`Viewport::visible_text`]）も求める。全部見えている段の、段ごとの見えている文字（折り返さない長い行を横に
/// スクロールしていれば、見えている所だけ）。段ごとに位置を当てて求めるので、キーのたびには求めない（Vim が要るとき:
/// [`zz_core::vim::Vim::needs_visible_text`]）
pub(super) fn viewport(state: &EditorState, with_text: Option<Pixels>) -> Viewport {
    let Some(screen) = screen_of(state) else {
        return Viewport::default();
    };
    let map = state.display_map();
    let Some(last_row) = map.display_row_count().checked_sub(1) else {
        return Viewport::default();
    };
    let full = screen.full_rows();
    let first = full.start.min(last_row);
    let last = full.end.saturating_sub(1).clamp(first, last_row);
    let lines = visible_lines(state, first..last + 1);
    let visible_text = with_text.and_then(|space| visible_text(state, first..last + 1, space));
    Viewport {
        page_lines: lines.as_ref().map_or(1, |lines| lines.lines().count()),
        visible_lines: lines,
        scroll_margin: zz_core::app::screen::scroll_margin(screen.rows()),
        visible_text,
    }
}

/// 全部見えている段 `rows` の行と、行ごとの段の数（差分の空きの段は、その段を置いた行に数える。畳んで隠れた行は
/// 段がないので入らず、見えている段の数だけ回す）。一番上の段の 1 つ上の段（上の端で欠けた段か、隠れた段）が
/// 同じ行なら、その行の頭は見えていない
fn visible_lines(state: &EditorState, rows: Range<usize>) -> Option<VisibleLines> {
    let map = state.display_map();
    let first = map.display_row_to_buffer_line(rows.start);
    let head_hidden = rows
        .start
        .checked_sub(1)
        .is_some_and(|above| map.display_row_to_buffer_line(above) == first);
    VisibleLines::from_rows(
        rows.map(|row| map.display_row_to_buffer_line(row)),
        head_hidden,
    )
}

/// ラベルジャンプの候補を探す所: 全部見えている段 `rows` の、行ごとの見えている文字（折り返さない長い行を横に
/// スクロールしていれば、見えている所だけ）。上下の端で欠けて見えている段は除く（ラベルが欠けて読めない）。
/// 左右の端で欠けた文字も除く（[`whole_characters`]。行末とテキストの終わりは、幅 `space` の枠で見る）。描く前なら `None`
fn visible_text(
    state: &EditorState,
    rows: Range<usize>,
    space: Pixels,
) -> Option<Vec<Range<usize>>> {
    let map = state.display_map();
    let text = RopeText(state.text());
    let text_row = |rows: Range<usize>| {
        rows.into_iter()
            .find(|&row| map.display_row_to_wrap_row(row).is_some())
    };
    let row_start = |row: usize| {
        let point = map.display_pos_to_buffer_pos(DisplayPoint::new(row, 0));
        text.line_start(point.line) + point.col
    };
    let lines = super::layout_memo::visible_bytes(state)?;
    // 全部見えている段の頭から、そのあとの最初の文字の段の頭まで（差分の空きの段は飛ばす）
    let Some(top) = text_row(rows.clone()) else {
        return Some(Vec::new());
    };
    let start = row_start(top);
    let end = text_row(rows.end..map.display_row_count()).map_or(text.len(), row_start);
    let left = super::layout_memo::text_left(state)?;
    let right = state.input_bounds().right();
    Some(
        lines
            .into_iter()
            .map(|(_, bytes)| bytes.start.max(start)..bytes.end.min(end))
            .map(|bytes| whole_characters(state, &text, bytes, left..right, space))
            .filter(|bytes| !bytes.is_empty())
            .collect(),
    )
}

/// 見えているバイトの範囲 `bytes` を、頭から終わりまで本文の横の範囲 `columns` の中に描かれた文字だけに縮める。
///
/// 見えているバイトの範囲（`layout_memo::visible_bytes`）は、端で欠けた文字も入れる（右の端では、その位置を
/// クリックしたときにカーソルを置く所の次の 1 バイトまでなので、見えていない次の文字の頭まで入ることがある）。
/// 一致を塗るにはそれでよいが、ラベルジャンプでは、欠けた文字で終わる一致に配ったラベルは、その後ろの見えていない文字の
/// 上に描くことになるので除く。
///
/// 行末（改行）は、ラベルを重ねる半角の幅 `space` の枠で見る（エディタコンポーネントは改行の枠を次の段の頭まで返すので、
/// そのままでは欠けたと分からない）。行末が右の端にかかれば改行を除き、Vim はその行末で終わる一致を候補にしない。
/// テキストの終わりの枠が右の端にかかれば、最後の文字も除く（テキストの終わりで終わる一致を候補にしないため。最後の
/// 文字の上にラベルを重ねる一致も、見えているのに候補から外れる）
fn whole_characters(
    state: &EditorState,
    text: &RopeText<'_>,
    bytes: Range<usize>,
    columns: Range<Pixels>,
    space: Pixels,
) -> Range<usize> {
    // 描いた位置を 1 画素より細かく丸めたずれは、欠けたとみなさない
    let slack = px(0.5);
    let bounds = |at: usize| {
        if at < text.len() && text.slice(at..at + 1) != "\n" {
            return state.range_to_bounds(&(at..next_char(text, at)));
        }
        let caret = state.range_to_bounds(&(at..at))?;
        Some(Bounds::new(caret.origin, size(space, caret.size.height)))
    };
    let past_right = |at: usize| bounds(at).is_some_and(|cell| cell.right() > columns.end + slack);
    let mut start = floor_char_boundary(text, bytes.start);
    let mut end = bytes.end.min(text.len());
    if !text.is_char_boundary(end) {
        end = next_char(text, end);
    }
    if start < end && end == text.len() && past_right(end) {
        end = previous_char(text, end);
    }
    while start < end {
        let last = previous_char(text, end);
        if !past_right(last) {
            break;
        }
        end = last;
    }
    while start < end {
        match bounds(start) {
            Some(cell) if cell.left() < columns.start - slack => start = next_char(text, start),
            _ => break,
        }
    }
    start..end
}

/// 利用者のキーから起きたことか（動いたカーソルの上下に余白を空けて見せる）。マウスなど Vim の外で選択が
/// 変わった知らせ・Vim を ON にした知らせ・クリップボードを読んだ知らせは、カーソルを見せるためにスクロールしない
const fn follows_keys(event: &Event<'_>) -> bool {
    matches!(
        event,
        Event::Key(_)
            | Event::CommandLineChanged(_)
            | Event::CommandLineSubmitted(_)
            | Event::CommandLineCancelled
    )
}

/// エディタコンポーネントの折り返しから、行の段を答える（`gj` `gk`）。
///
/// 段の頭は折り返しの表（`display_map`。見えていない行も含めて全体を覆い、編集するとその場で折り返し直す）から
/// 読む。続きの段の字下げは、エディタコンポーネントの既定（`WrappingIndent::Same`）と同じく、行頭の空白
/// （`' '` だけ。上限 [`LineWrapper::MAX_INDENT`]）の数
struct EditorRows<'a>(&'a EditorState);

impl ScreenRows for EditorRows<'_> {
    fn rows(&self, line: usize, text: &str) -> Option<Vec<ScreenRow>> {
        let rope = RopeText(self.0.text());
        // `.` やマクロの再生の途中で変えた行は、エディタの折り返しと合わないので答えない
        if line >= rope.line_count() || rope.line(line) != text {
            return None;
        }
        let map = self.0.display_map();
        let rows = map.buffer_line_to_display_row_range(line)?;
        let limit = usize::try_from(LineWrapper::MAX_INDENT).unwrap_or(usize::MAX);
        let indent = text.chars().take_while(|&ch| ch == ' ').count().min(limit);
        Some(
            rows.filter(|&row| map.display_row_to_wrap_row(row).is_some())
                .enumerate()
                .map(|(index, row)| ScreenRow {
                    start: map.display_pos_to_buffer_pos(DisplayPoint::new(row, 0)).col,
                    indent: if index == 0 { 0 } else { indent },
                })
                .collect(),
        )
    }
}

impl DocumentView {
    /// アプリのコマンドを呼ぶ（`<Leader>` のあとのキー。表表示でも）: コマンドの表の Action を、キーで呼んだのと
    /// 同じくフォーカスのある所から送る（送るのは今の処理を終えたあと）。基本のキーの一覧をその `<Leader>` のキーで
    /// 閉じたなら、一覧を開くコマンドは呼ばない（[`Self::keeps_overview_closed`]）
    pub(super) fn run_app(&self, command: CommandId, window: &mut Window, cx: &mut App) {
        if self.keeps_overview_closed(command) {
            return;
        }
        match crate::registry::action(command) {
            Some(action) => window.dispatch_action(action, cx),
            None => log::error!("vim.command_without_action command={}", command.as_str()),
        }
    }

    /// Vim に起きたことを渡し、返った依頼を当てる。Vim が受け取らなかったら false。
    /// このタブでコピーしたあと読んでいないクリップボードは、キーと確定したコマンドラインを渡す前に読む（`p` や
    /// `:reg` が写したものを使うように）
    pub(super) fn send_to_vim(
        &mut self,
        event: Event<'_>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if matches!(event, Event::Key(_) | Event::CommandLineSubmitted(_))
            && self.vim.clipboard_unread
        {
            self.read_clipboard(window, cx);
        }
        // 読み取り専用・プレビューなら、止めたときに戻せるように操作の前の Vim を取っておく
        let before = self
            .document
            .blocks_edits()
            .then(|| self.vim.machine.clone());
        let cursor_before = self.shown_cursor(cx);
        let reaction = self.handle_in_vim(event, cx);
        // 依頼を当てる間に渡す知らせ（元に戻したあとの `SelectionChanged`）で上書きされる前に読む
        let failed = self.vim.machine.failed();
        let cut = self.vim.machine.step_cut();
        self.vim.failed = failed;
        let Reaction::Handled(effects) = reaction else {
            return false;
        };
        if let Some(before) = before {
            let verdict = self
                .document
                .judge_vim(&effects, before.mode(), self.vim.mode());
            if verdict == Verdict::Block {
                self.vim.machine = before;
                // 止めた編集は失敗にする（`:normal` はその行の残りのキーを打たない。Neovim も変えられないバッファでは止まる）
                self.vim.failed = true;
                self.show_edit_blocked();
                // 止めた Ex コマンドは、コマンドラインを閉じて Normal モードに戻す（戻した Vim はコマンドラインの
                // 中にいる。`:` をパレットに出していると、見えない入力欄にキーが取られたままになる）
                if matches!(event, Event::CommandLineSubmitted(_)) {
                    self.send_to_vim(Event::CommandLineCancelled, window, cx);
                }
                cx.notify();
                return true;
            }
        }
        // 元に戻す履歴の段: キー 1 つで当てる依頼の全部を 1 段にする。Insert・置換モードに入ったなら、抜けるまでを
        // 1 段にする（入る前に開くので `cw` の消す編集も、抜けたあとで閉じるので抜ける Esc で当てる編集も入る）
        let edits = effects.iter().any(VimEffect::edits_text);
        let scrolls = effects.iter().any(VimEffect::scrolls_view);
        self.begin_vim_effects(edits, cut, cx);
        self.apply_all(effects, window, cx);
        self.end_vim_effects(edits, cut, cx);
        // キーでカーソルが動いたら、上下に余白を空けて見せる。スクロールの依頼（`Ctrl-E` `zt` など）があれば、
        // Vim がその表示の中で余白を空けた所にカーソルを置いているので、表示はその依頼に任せる
        if follows_keys(&event) && !scrolls && self.shown_cursor(cx) != cursor_before {
            self.reveal_cursor(cx);
        }
        self.expect_current_selection(cx);
        // フォーカスを持っていない画面（作ったばかりで、まだ選ばれていないタブなど）は、自分からフォーカスを取らない。
        // 見せるときに `on_selected` が置く。
        // クリップボードを読んだだけ（レジスタが変わるだけで、モードは変わらない）なら置き直さない。読むのは
        // マウスを離したとき・ウインドウに戻ったとき・コピーのあとで、置き直すと押した入力欄（検索バー・
        // 表の絞り込みや並べ替えのバー）からフォーカスを奪う
        if !matches!(event, Event::ClipboardRead(_)) && self.has_focus(window, cx) {
            self.sync_focus(window, cx);
        }
        self.sync_cursor(cx);
        cx.notify();
        self.vim.failed = failed;
        true
    }

    /// Vim に `event` を渡し、反応を返す（依頼は当てない）。Vim に渡す元に戻す履歴は、今のテキストに追いついたもの
    /// （マクロの中の `u` を写しで当てる）。走った割り当ての表の行か Ex コマンドの一覧の行は、使用回数に数える
    /// （[`VimSide::uncounted`] の間は数えない）。`:` の確定は、Event → Effect の行（`ex.handled`）と走った一覧の行の
    /// 名前（`ex.ran`）を debug に書く（ほかの Event は `vim.handled` を trace に）。
    ///
    /// テキストは行を Rope から読み、全文が要るとき（検索）だけ版の写しを借りる（写すのは版ごとに 1 回。`/` で打つ
    /// 1 文字ごと・`n` のたびには写さない）
    fn handle_in_vim(&mut self, event: Event<'_>, cx: &mut Context<Self>) -> Reaction {
        self.catch_up_history(cx);
        // `]c` `[c` の行き先（変更箇所の印の始まり。打ったあとの最初のキーで作り直す）
        self.change_marks.refresh_starts(cx);
        let line_end = self
            .vim
            .machine
            .needs_visible_text()
            .then(|| super::label_jump::half_width(cx));
        let state = self.editor.read(cx);
        let rows = EditorRows(state);
        let text = SharedSource::new(state.text(), &self.text_copy, self.document.generation());
        let view = View {
            text: &text,
            selection: state.selected_range(),
            head: if state.is_selection_reversed() {
                SelectionHead::Start
            } else {
                SelectionHead::End
            },
            viewport: viewport(state, line_end),
            changes: diff_listing::changes_in(&self.body, &self.change_marks),
            wrap: if self.soft_wraps() {
                Wrap::On(&rows)
            } else {
                Wrap::Off
            },
            history: Some(self.history.history()),
        };
        let mode = self.vim.mode();
        let jumping = !self.vim.machine.label_jump_targets().is_empty();
        // `:` のコマンドラインの確定（Ex）か。確定するとコマンドラインは閉じるので、渡す前に見る
        let ex = matches!(event, Event::CommandLineSubmitted(_))
            && matches!(
                self.vim.machine.command_line(),
                Some((CommandLineKind::Ex, _))
            );
        let _span = crate::instrument::span("vim.key");
        let reaction = self.vim.machine.handle(event, &view);
        // 依頼を当てる前に読む（当てる間に Vim に渡す知らせ（元に戻したあとの選択の変化など）で消える）。
        // 読むのは 1 回で、数えるのにもログに書くのにも使う
        let used = self.vim.machine.used();
        if let Some(event) = self.vim.machine.cursors_event() {
            super::placed_cursors::log_event(event);
        }
        if self.vim.uncounted == 0
            && let Some(used) = used
        {
            crate::usage::tally(cx).count_vim(used);
        }
        // Event → Effect の行。Event と反応は別々に上限で切る（貼り付けた本文・クリップボードの全部を持つものでも
        // 行が伸びない）。`:` の確定は、どのコマンドが走ったかを追えるよう debug に書く（打った文字は伏せた形で
        // 出る）。キーと `/` `?` の確定は trace にだけ書く
        if ex {
            if let Some(shown) = crate::logger::shape_at(log::Level::Debug, &event) {
                log::debug!(
                    "ex.handled {shown} -> {}",
                    crate::logger::shape(&reaction.effects())
                );
            }
        } else if let Some(shown) = crate::logger::shape_at(log::Level::Trace, &event) {
            log::trace!(
                "vim.handled {shown} {mode:?} -> {:?} {}",
                self.vim.mode(),
                crate::logger::shape(&reaction)
            );
        }
        // 走った Ex コマンドの一覧の行の名前（一覧にある決まった名前なので debug に書く）。再生の中（`:g` の中の
        // コマンド・マクロ・`@:`）で走ったものは入らない（`:g` そのものは入る）。`:norm` が打つキーはキーの行だけ
        if let Some(VimUse::Ex(name)) = used {
            log::debug!("ex.ran name={}", crate::logger::value(name));
        }
        // ラベルジャンプの終わり（ラベルを出していた途中だけ）。跳んだ先の位置だけを書く（打ったキーと中身は上の trace に）
        if jumping && self.vim.machine.label_jump_targets().is_empty() {
            let landed = reaction.effects().iter().find_map(|effect| match effect {
                VimEffect::MoveCursor(at) => Some(*at),
                VimEffect::Select(range) => Some(range.end),
                _ => None,
            });
            match landed {
                Some(at) => log::debug!("label_jump.jumped offset={at}"),
                None => log::debug!("label_jump.stopped"),
            }
        }
        reaction
    }

    /// Insert・置換モードの Vim に、Vim の外（矢印キー・マウス）でテキストを変えずにカーソルが `from` から動いたことを
    /// 知らせる（[`Event::InsertCursorMoved`]。`.` の記録を区切る・置換モードの入力を始め直すだけで、依頼は返らない）。
    /// [`Self::send_to_vim`] と違い、選択の見張り・フォーカスには触らない（マウスで選んでいる途中にも呼ぶ。離したときに
    /// 選択の変化を見る）
    pub(super) fn tell_vim_insert_moved(&mut self, from: usize, cx: &mut Context<Self>) {
        if !matches!(
            self.active_vim_mode(),
            Some(ModeKind::Insert | ModeKind::Replace)
        ) {
            return;
        }
        let reaction = self.handle_in_vim(Event::InsertCursorMoved { from }, cx);
        debug_assert!(
            matches!(&reaction, Reaction::Handled(effects) if effects.is_empty()),
            "{reaction:?}"
        );
    }

    /// Vim の外（検索バーが一致を選んだ・置き換えた、ほかのタブへ移った）で、Vim の Visual モードを抜ける
    /// （`drop_visual` は [`Vim::drop_visual`] か、タブを移ったなら上下の列を保つ [`Vim::drop_visual_for_tab`]。カーソルは
    /// 置かない）。Insert モードの `Ctrl-O` から入った Visual モードなら Vim は
    /// Insert モードへ戻るので、キーで戻ったときと同じく、打つモードの元に戻す段のまとまりを開く（戻って打つ分を、
    /// 抜ける Esc までの 1 段にする）。マウスのクリックで抜けるときは、Vim の知らせ（[`Self::send_to_vim`]）で開く
    pub(super) fn drop_visual_outside_vim(
        &mut self,
        drop_visual: impl FnOnce(&mut Vim, &RopeText<'_>),
        cx: &mut Context<Self>,
    ) {
        let before = self.vim.mode();
        drop_visual(
            &mut self.vim.machine,
            &RopeText(self.editor.read(cx).text()),
        );
        if before != ModeKind::Insert && self.vim.mode() == ModeKind::Insert {
            self.begin_vim_effects(false, None, cx);
            self.end_vim_effects(false, None, cx);
        }
    }

    /// 読み込み中のタブに中身を入れた（[`DocumentView::populate`]）: Vim に置いたカーソル `cursor` を知らせ
    /// （[`Vim::text_populated`]）、返ったカーソルか選択を置く。Vim を使わないときは置かない（行の終わりにも置ける）。
    ///
    /// `Event::SelectionChanged` は渡さない（打ちかけのキーが消え、空の選択では Visual モードを抜ける）。`/` `?` の
    /// コマンドラインを開いていれば、入力欄の今の文字をもう 1 度渡し、読んだ中身で探し直してもらう
    pub(super) fn vim_text_populated(
        &mut self,
        cursor: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let effects = self
            .vim
            .machine
            .text_populated(&RopeText(self.editor.read(cx).text()), cursor);
        if self.active_vim().is_some() {
            self.apply_all(effects, window, cx);
        }
        self.expect_current_selection(cx);
        self.sync_cursor(cx);
        let searching = matches!(
            self.vim.machine.command_line(),
            Some((
                CommandLineKind::SearchForward | CommandLineKind::SearchBackward,
                _
            ))
        );
        if searching && self.active_vim().is_some() {
            let text = self.vim.command_line.read(cx).value();
            self.send_to_vim(Event::CommandLineChanged(text.as_str().into()), window, cx);
        }
    }

    /// Vim の依頼を並んだ順に当てる
    fn apply_all(&mut self, effects: Vec<VimEffect>, window: &mut Window, cx: &mut Context<Self>) {
        let mut effects = effects.into_iter().peekable();
        while let Some(effect) = effects.next() {
            // `:wq`（保存して閉じる）: 閉じるのは保存できてから。保存先を尋ねるなら選んで書き終えてから閉じ、
            // やめたとき・書けなかったときは閉じない（続けて当てると、保存のダイアログと閉じる確認が同時に出て、
            // 確認で閉じると中身を失う）
            if let VimEffect::Write(overwrite) = effect
                && effects.next_if_eq(&VimEffect::Close).is_some()
            {
                Self::write_quit(overwrite, window, cx);
                continue;
            }
            if !self.apply(effect, window, cx) {
                break;
            }
        }
    }

    /// Vim の依頼を 1 つ当てる（effects as data の解釈器）。続きの依頼を当ててよければ true
    fn apply(&mut self, effect: VimEffect, window: &mut Window, cx: &mut Context<Self>) -> bool {
        match effect {
            VimEffect::MoveCursor(offset) => self.select(offset..offset, cx),
            VimEffect::Select(range) => self.select(range, cx),
            // Vim が決めた形のまま覚えておく（選択の角を描く・差分の一覧で写すときに使う）
            VimEffect::SelectBlock(ranges) => {
                self.vim.block.clone_from(&ranges);
                self.select_block(ranges, cx);
            }
            VimEffect::Replace { range, text, saved } => {
                let change = TextChange::ReplaceSaving {
                    range,
                    text: &text,
                    saved,
                };
                // 印は `change_text` の 1 回だけを挟む（途中で戻る道を作らない）
                self.vim.replacing = true;
                self.change_text(change, window, cx);
                self.vim.replacing = false;
            }
            // 打った 1 文字目は、エディタの Backspace で消す（複数のカーソルで打っていれば、どの前からも消える）。
            // そのあと、消したあとの主のカーソルから Normal モードの位置を決め、カーソルを 1 つにする
            VimEffect::EraseTypedEscape => {
                self.change_text(TextChange::Action(&Backspace), window, cx);
                let target = {
                    let state = self.editor.read(cx);
                    zz_core::vim::cursor_leaving_insert(&RopeText(state.text()), state.cursor())
                };
                self.select(target..target, cx);
            }
            VimEffect::BreakLine { strip } => self.break_line(strip, window, cx),
            VimEffect::InsertTab { spaces } => self.insert_tab(spaces, window, cx),
            VimEffect::IndentBackspace { start, fill } => {
                self.backspace_in_indent(start, fill, window, cx);
            }
            VimEffect::CursorBeforeChange(offset) => self.set_cursor_before(offset, cx),
            VimEffect::DropRedo => self.drop_redo(cx),
            // 履歴のとおりに当てられなかったら、続きは当てない（マクロの中の `u` のあとの依頼は、Vim が戻した後の
            // テキストで求めたもので、戻していないテキストに当てると違う所を変える）
            VimEffect::Undo => return self.undo_or_redo(UndoDirection::Undo, window, cx),
            VimEffect::Redo => return self.undo_or_redo(UndoDirection::Redo, window, cx),
            // `:norm` が押したキーで開いたものは見せない（その行のキーが終われば取りやめる）
            VimEffect::OpenCommandLine(_) if self.vim.machine.pressing_normal() => {}
            VimEffect::OpenCommandLine(prompt) => {
                self.fill_command_line(window, cx);
                if prompt == zz_core::vim::CommandLineKind::Ex && self.vim.ex_ui != ExUi::Bar {
                    self.vim.ex_ui = ExUi::Palette { open: true };
                    let text = self
                        .vim
                        .machine
                        .command_line()
                        .map_or_else(String::new, |(_, text)| text.to_string());
                    cx.emit(DocumentViewEvent::ExPalette(text));
                }
            }
            VimEffect::Notify(notice) => {
                let shown = self.vim_notice(notice, cx);
                self.show_notice(shown);
            }
            VimEffect::CopyToClipboard { text, from } => {
                let text = self.listing_copy(text.into_inner(), &from, cx);
                cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(text));
                cx.emit(DocumentViewEvent::ClipboardWritten);
            }
            VimEffect::Write(overwrite) => self.write(overwrite, window, cx),
            VimEffect::Close => cx.emit(DocumentViewEvent::CloseRequested),
            VimEffect::Discard => cx.emit(DocumentViewEvent::DiscardRequested),
            VimEffect::Exit(overwrite) => Self::exit(overwrite, window, cx),
            VimEffect::Tabs(request) => cx.emit(DocumentViewEvent::Tabs(request)),
            VimEffect::ScrollLines(lines) => self.scroll_lines(lines, cx),
            VimEffect::ScrollCursorTo(position) => self.scroll_cursor_to(position, cx),
            // `:set preview` は Markdown でなければ知らせるだけ
            VimEffect::SetOption(VimOption::Preview, toggle) => {
                self.set_preview(toggle, PreviewCloser::Toggle, window, cx);
            }
            VimEffect::SetOption(option, toggle) => {
                self.send_document(DocumentEvent::SetOption(option, toggle), window, cx);
            }
            // エディタのタブの幅は、付帯情報から `sync_view_options` が合わせる
            VimEffect::SetTabWidth(width) => {
                self.send_document(DocumentEvent::SetTabWidth(width), window, cx);
            }
            VimEffect::WriteCopy { name, overwrite } => {
                self.write_copy_named(&name, overwrite, window, cx);
            }
            VimEffect::SaveAs { name, overwrite } => {
                self.save_as_name(&name, overwrite, window, cx);
            }
            VimEffect::Revert => self.revert(window, cx),
            VimEffect::ShowDirectory => self.show_directory(window, cx),
            VimEffect::InsertLines {
                source,
                at,
                newline_before,
            } => self.insert_from(source, at, newline_before, window, cx),
            VimEffect::RunExternal(command) => self.run_external(command, window, cx),
            VimEffect::FilterThroughExternal { range, command } => {
                self.filter(range, command, window, cx);
            }
            VimEffect::RunNormal {
                lines,
                keys,
                global_jumps,
            } => self.run_normal(lines, &keys, global_jumps, window, cx),
            VimEffect::RunApp(command) => self.run_app(command, window, cx),
        }
        true
    }

    /// Insert モードの Enter をエディタに任せ（次の行の字下げはエディタが決める）、改行した行に残った字下げ
    /// （`strip`。改行した位置より前）を消す（[`after_line_break`]）。カーソルは新しい行のまま。
    /// 複数のカーソルで打っていれば、カーソルごとに改行した行の字下げを消す（[`Self::strip_at_cursors`]）
    fn break_line(&mut self, strip: Range<usize>, window: &mut Window, cx: &mut Context<Self>) {
        let before = self.editor.read(cx).text().len();
        let enter = Enter {
            secondary: false,
            shift: false,
        };
        self.change_text(TextChange::Action(&enter), window, cx);
        if self.editor.read(cx).selections().len() > 1 {
            self.strip_at_cursors(window, cx);
            return;
        }
        let (grown, cursor, new_line) = {
            let state = self.editor.read(cx);
            let text = RopeText(state.text());
            let cursor = state.cursor();
            let new_line = text.line_start(text.line_of(cursor));
            (text.len().saturating_sub(before), cursor, new_line)
        };
        let fixup = after_line_break(strip, grown, cursor, new_line);
        self.apply_fixup(fixup, window, cx);
    }

    /// 複数のカーソルで改行したあと: カーソルごとに、改行した行に残った字下げを消し（[`after_line_break_at_cursors`]）、
    /// どのカーソルも残す（エディタコンポーネントは置き換えた所へカーソルを寄せて 1 つにするので、置き直す）
    fn strip_at_cursors(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (selections, strips, cursors) = {
            let state = self.editor.read(cx);
            let selections = state.selections();
            let cursors: Vec<usize> = selections
                .iter()
                .map(|(range, head)| if *head { range.start } else { range.end })
                .collect();
            let (strips, cursors) = after_line_break_at_cursors(&RopeText(state.text()), &cursors);
            (selections, strips, cursors)
        };
        if strips.is_empty() {
            return;
        }
        // 後ろから消す（前の位置がずれない）
        for range in strips.into_iter().rev() {
            let change = TextChange::Replace { range, text: "" };
            if self.change_text(change, window, cx) == Verdict::Block {
                return;
            }
        }
        let selections = selections
            .into_iter()
            .zip(cursors)
            .map(|((_, head), cursor)| (cursor..cursor, head))
            .collect();
        self.editor
            .update(cx, |state, cx| state.set_selections(selections, cx));
    }

    /// Insert モードの Tab（[`VimEffect::InsertTab`]）。エディタの Tab を当て、入れた空白を次の字下げの位置までの
    /// `spaces` 個に減らす（[`after_tab`]）
    fn insert_tab(&mut self, spaces: usize, window: &mut Window, cx: &mut Context<Self>) {
        let before = self.editor.read(cx).text().len();
        self.change_text(TextChange::Action(&IndentInline), window, cx);
        let (grown, cursor) = {
            let state = self.editor.read(cx);
            (state.text().len().saturating_sub(before), state.cursor())
        };
        let width = self.document.tab_width(&self.config).get();
        let fixup = after_tab(grown, cursor, width, spaces);
        self.apply_fixup(fixup, window, cx);
    }

    /// 字下げの中の Backspace（[`VimEffect::IndentBackspace`]）。エディタの Backspace を当て、`start` から残りの
    /// 字下げも消して空白を `fill` 個入れる（[`after_indent_backspace`]）
    fn backspace_in_indent(
        &mut self,
        start: usize,
        fill: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let before = self.editor.read(cx).text().len();
        self.change_text(TextChange::Action(&Backspace), window, cx);
        let (shrunk, cursor) = {
            let state = self.editor.read(cx);
            (before.saturating_sub(state.text().len()), state.cursor())
        };
        let fixup = after_indent_backspace(shrunk, cursor, start, fill);
        self.apply_fixup(fixup, window, cx);
    }

    /// エディタに当てさせたあとの直しを当て、カーソルを置く（カーソルが複数のときなど、直さないなら `None`）
    fn apply_fixup(&mut self, fixup: Option<Fixup>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Fixup {
            range,
            text,
            cursor,
        }) = fixup
        else {
            return;
        };
        let change = TextChange::Replace { range, text: &text };
        self.change_text(change, window, cx);
        self.select(cursor..cursor, cx);
    }

    /// このタブでコピー・カットした: 今の処理が終わってから、切り取りで変わった選択を Vim に知らせ、クリップボードは
    /// 次のキーを Vim に渡す前に読む。
    ///
    /// 書いた直後には読まない: Linux の Wayland では、デスクトップから知らせが届くまで書く前の中身が返り、それを
    /// ほかでコピーしたものとして `p` で貼ってしまう（知らせは次のキーより先に届く）。
    /// アクションをエディタコンポーネントへ回している最中（[`DocumentView::forward`] が後回しにした送りがまだ）なら
    /// 何もしない。回したコピー・カットは捕捉の段をもう一度通り、そこで足したものが書き終えたあとにする
    pub(super) fn read_clipboard_before_next_key(window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.entity().downgrade();
        window.defer(cx, move |window, cx| {
            let _ = this.update(cx, |this, cx| {
                if !this.focus.is_forwarding() && this.active_vim().is_some() {
                    this.check_selection(window, cx);
                    this.vim.clipboard_unread = true;
                }
            });
        });
    }

    /// Vim のキーで動かしているなら、Vim を Normal モードに戻す（書きかけの状態を残さない。表を出す・しまう、
    /// キーの流儀を切り替えたとき）。Vim を使わないときは、状態機械に何も渡さない（カーソルを動かさない）
    pub(super) fn reset_vim_to_normal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.active_vim().is_some() {
            self.send_to_vim(Event::Activated, window, cx);
        }
    }

    /// OS のクリップボードを読んで Vim に知らせる（ほかでコピーしたものを `p` と `"+p` で貼れるように）。
    /// クリップボードとつながない設定（`vim.clipboard = "never"`）でも、`"+` のために読む（`p` には入れない）。
    /// キーのたびには読まない（Linux ではほかのアプリとのやり取りになる）。ウインドウやタブに戻ったときと、
    /// このタブでコピーした・マウスでボタンを押したあとの次のキーの前に読む
    pub(super) fn read_clipboard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.vim.clipboard_unread = false;
        if self.active_vim().is_none() {
            return;
        }
        // 切り取りで選択がなくなっていれば、先に Vim に知らせる（Visual から Normal へ戻る）。下の `send_to_vim` は、終わりに
        // 今の選択を自分で置いたものとして覚えるので、あとから見ても変わったことに気づけない
        self.check_selection(window, cx);
        let Some(text) = self.host.read_clipboard(cx) else {
            return;
        };
        let text = LineEnding::normalize(&text);
        self.send_to_vim(Event::ClipboardRead(text.as_ref().into()), window, cx);
    }

    /// Vim の知らせを、出す形にする。項目を伏せているタブでは、`ga`・`g8` は伏せている所なら文字と符号の代わりに
    /// 伏せていることだけを出し、`:marks` は印の行の文字のうち伏せる範囲を `●` にする（Core は伏せる範囲を
    /// 知らないので、出す直前にここで差し替える）。見つからなかった検索の知らせには、検索語を出さない。見せている間は、
    /// そのまま出す
    fn vim_notice(&self, notice: Notice, cx: &App) -> Shown {
        match notice {
            Notice::CharacterCode(_) | Notice::CharacterBytes(_)
                if self
                    .records
                    .is_masked_at(self.shown_cursor(cx), &self.document, cx) =>
            {
                Shown::info(&Message::new(MASKED_CHARACTER))
            }
            Notice::Marks(marks) => Shown::of(&Notice::Marks(self.masked_marks(marks, cx))),
            // `*` `#` の検索語は、打っていない本文の語（伏せる値のことがある）
            Notice::PatternNotFound(_)
                if super::records::masking_layout(&self.document).is_some() =>
            {
                Shown::error(&Message::new(MASKED_PATTERN_NOT_FOUND))
            }
            notice => Shown::of(&notice),
        }
    }

    /// `:marks` の印の行（1 始まり）の文字のうち、伏せる範囲を `●` にする（Core と同じく前後の空白を落とす）。
    /// 伏せていないタブ・伏せる範囲のない行は、そのまま
    fn masked_marks(
        &self,
        marks: Vec<(char, usize, usize, UserText)>,
        cx: &App,
    ) -> Vec<(char, usize, usize, UserText)> {
        let Some(layout) = super::records::masking_layout(&self.document) else {
            return marks;
        };
        let text = self.editor.read(cx).text();
        marks
            .into_iter()
            .map(|(mark, line, column, shown)| {
                let row = line.saturating_sub(1);
                let ranges = masked_rows(layout, text, row..row + 1);
                if ranges.is_empty() {
                    return (mark, line, column, shown);
                }
                let start = text.line_start_offset(row);
                let mut masked = String::new();
                for (at, character) in text
                    .slice(start..text.line_end_offset(row))
                    .to_string()
                    .char_indices()
                {
                    if covers(&ranges, start + at) {
                        masked.push_str(MASK_GLYPH);
                    } else {
                        masked.push(character);
                    }
                }
                (mark, line, column, masked.trim().into())
            })
            .collect()
    }
}

/// `ga`・`g8` を伏せている項目の上で打ったときの知らせ（文字と符号の代わり）
const MASKED_CHARACTER: &str = zz_core::text!("Masked field: character not shown");

/// 伏せているタブで、検索語が見つからなかったときの知らせ（検索語の代わり）
const MASKED_PATTERN_NOT_FOUND: &str =
    zz_core::text!("E486: Pattern not found (not shown while fields are masked)");
