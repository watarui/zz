//! フォーカスの置き場所と、マウス・メニューのアクションの橋渡し。
//!
//! 文字入力を受けるエディタコンポーネントにフォーカスがあると、macOS も Linux（Wayland）もキーを IME に渡す。
//! Vim の Insert モード以外ではフォーカスを「置き場所」（[`FocusState::holder`]）に移し、日本語入力がオンのままでも
//! `j` などが変換に取られずに届くようにする。その代わり、エディタコンポーネントにフォーカスがないと効かないもの
//! （メニューからのコピー・ペースト、ドラッグでの選択）をここで橋渡しする。元に戻す・やり直すのアクションは、
//! フォーカスがどこでも本文なら捕捉の段で受け、Core の履歴で当てる（エディタコンポーネントには回さない）。
//! 行番号の左の帯の変更箇所の印を押したときは、本文に重ねた見えない箱で、エディタコンポーネントより先に（泡の段で）
//! 受けて止め、差分のタブを開くよう頼む（右クリックなら、差分を開く・変更を戻すのメニューを出す）。そのメニューと
//! パレットの「この変更を戻す」の受け口もここに置く。ルーラー（スクロールバーの溝）のマークを押したときの行き先も
//! ここで受ける（押したのを受けて止めるのはルーラーの描く関数）。
//!
//! どこにフォーカスを置くか（[`focus_target`]）は GPUI に触らない関数にして、テストで確かめる。

use gpui_kit::base::input::{Copy, Cut, Paste, Redo, SelectAll, Undo};
use gpui_kit::component::native_menu::NativeMenu;
use gpui_kit::{
    Action, AnyElement, App, Context, Div, FocusHandle, Focusable as _, HitboxBehavior,
    InteractiveElement as _, IntoElement as _, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, Styled as _, Window, canvas,
};
use zz_core::app::change_marks::BaseSource;
use zz_core::app::document::{Access, Verdict};
use zz_core::app::find::FindEvent;
use zz_core::app::ruler::RulerTarget;
use zz_core::encoding::LineEnding;
use zz_core::i18n::Message;
use zz_core::text::TextSource as _;

use zz_core::vim::{Event, ModeKind, normal_mode_paste};

use super::change_marks::{self, MarkPress, MarkTarget};
use super::command_line::ExUi;
use super::edit_history::UndoDirection;
use super::editor::TextChange;
use super::notices::Shown;
use super::placed_cursors::{self, ClickedAt};
use super::preview::PreviewClip;
use super::table::{Clip, TableOp};
use super::{Body, DocumentView, DocumentViewEvent};
use crate::actions::{OpenDiffHere, RevertChange, RevertChangeHere};
use crate::registry::Compare;
use crate::rope_text::RopeText;

/// フォーカスの置き場所と、フォーカスを動かしてはいけない間の印
pub(super) struct FocusState {
    /// Insert モード以外のときのフォーカスの置き場所
    pub(super) holder: FocusHandle,
    /// このタブの上でマウスのボタンを押している（ドラッグで選んでいるかもしれない）
    mouse_pressed: bool,
    /// メニューのアクションをエディタに回している最中か（[`DocumentView::forward`]）
    forwarding: bool,
}

impl FocusState {
    pub(super) fn new(cx: &mut App) -> Self {
        Self {
            holder: cx.focus_handle(),
            mouse_pressed: false,
            forwarding: false,
        }
    }

    pub(super) fn mouse_pressed(&self) -> bool {
        self.mouse_pressed
    }

    /// マウスのボタンを押した
    fn press_mouse(&mut self) {
        self.mouse_pressed = true;
    }

    /// マウスのボタンを離した。押していたなら true（離したときの後始末が要る）
    fn release_mouse(&mut self) -> bool {
        std::mem::replace(&mut self.mouse_pressed, false)
    }

    /// メニューのアクションをエディタに回し始める。もう回している最中なら false（戻ってきたものは受け流す）
    fn start_forwarding(&mut self) -> bool {
        !std::mem::replace(&mut self.forwarding, true)
    }

    /// メニューのアクションをエディタに回している最中か
    pub(super) fn is_forwarding(&self) -> bool {
        self.forwarding
    }

    /// エディタに回し終えた
    fn finish_forwarding(&mut self) {
        self.forwarding = false;
    }

    /// 置き場所か、その内側（このタブの入力欄など）にフォーカスがあるか
    fn holds_focus(&self, window: &Window, cx: &App) -> bool {
        self.holder.contains_focused(window, cx) || self.holder.is_focused(window)
    }
}

/// 本文の場所に見せているもの（フォーカスの置き先を決めるのに要る分だけ）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum BodyKind {
    /// テキスト（差分の一覧も）
    Text,
    /// 表（`editing`: 入力欄でセルを書いている）
    Table { editing: bool },
    /// Markdown のプレビュー
    Preview,
}

impl BodyKind {
    fn of(body: &Body, cx: &App) -> Self {
        match body {
            Body::Text | Body::DiffListing(_) => Self::Text,
            Body::Table { pane, .. } => Self::Table {
                editing: pane.read(cx).is_editing(),
            },
            Body::Preview(_) => Self::Preview,
        }
    }
}

/// 本文のどこにフォーカスがあるか（[`DocumentView::body_focus`]）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum BodyFocus {
    /// タブのフォーカスの置き場所（表表示とプレビューでは、ふだんここにある）
    Holder,
    /// エディタコンポーネント
    Editor,
    /// 表（上流の `DataTable`）
    Table,
    /// プレビューの中（プレビューの文字をマウスで選んだとき）
    Preview,
}

/// フォーカスを置く先
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum FocusTarget {
    /// エディタコンポーネント（直接打つ）
    Editor,
    /// Vim のコマンドラインの入力欄
    CommandLine,
    /// 表のセルの入力欄
    CellEditor,
    /// フォーカスの置き場所（キーは Vim か表が受ける）
    Holder,
    /// 動かさない（`:` をパレットに出している間は、パレットに任せる）
    Leave,
}

/// フォーカスを置く先を決める。
///
/// - 表表示: コマンドラインを開いていればその入力欄、書いているセルがあればその入力欄、どちらでもなければ置き場所
/// - プレビュー: コマンドラインを開いていればその入力欄（パレットに出している間は動かさない）、ほかは置き場所
/// - テキスト: 直接打つ（`typing_directly`: Vim OFF か Insert モード）か置換モードならエディタ（置換モードの文字は
///   Vim が上書きするが、日本語入力の変換にはエディタのフォーカスが要る）、コマンドラインを開いていればその入力欄
///   （パレットに出している間は動かさない）、それ以外は置き場所
pub(super) fn focus_target(
    body_kind: BodyKind,
    typing_directly: bool,
    mode: ModeKind,
    ex_ui: ExUi,
) -> FocusTarget {
    let command = mode == ModeKind::CommandLine;
    match body_kind {
        BodyKind::Table { .. } if command => FocusTarget::CommandLine,
        BodyKind::Table { editing: true } => FocusTarget::CellEditor,
        BodyKind::Text if typing_directly || mode == ModeKind::Replace => FocusTarget::Editor,
        BodyKind::Text | BodyKind::Preview
            if command && ex_ui == (ExUi::Palette { open: true }) =>
        {
            FocusTarget::Leave
        }
        BodyKind::Text | BodyKind::Preview if command => FocusTarget::CommandLine,
        BodyKind::Table { editing: false } | BodyKind::Text | BodyKind::Preview => {
            FocusTarget::Holder
        }
    }
}

impl DocumentView {
    /// このタブのどこかにフォーカスがあるか（選んでいるタブか）
    pub fn has_focus(&self, window: &Window, cx: &App) -> bool {
        self.focus.holds_focus(window, cx)
            || self.editor.read(cx).focus_handle(cx).is_focused(window)
    }

    /// Vim を通さずにエディタコンポーネントへ直接打つか（Vim OFF か Insert モード）。このときフォーカスはエディタに置く
    pub(super) fn typing_directly(&self) -> bool {
        self.active_vim_mode()
            .is_none_or(|mode| mode == ModeKind::Insert)
    }

    /// Insert・置換モードではエディタに、コマンドラインを開いていればその入力欄に、
    /// それ以外ではフォーカスの置き場所にフォーカスを置く（[`focus_target`]）
    pub(super) fn sync_focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        let target = focus_target(
            BodyKind::of(&self.body, cx),
            self.typing_directly(),
            self.vim.mode(),
            self.vim.ex_ui,
        );
        let handle = match (target, self.body.table()) {
            (FocusTarget::Leave, _) => return,
            // `:norm` が押したキーで開いたコマンドラインは、見せずに取りやめるので移さない（描いていない入力欄に移すと、
            // このタブにフォーカスがないと見えて、取りやめたあとに置き直せない）
            (FocusTarget::CommandLine, _) if self.vim.machine.pressing_normal() => return,
            (FocusTarget::Editor, _) => self.editor.read(cx).focus_handle(cx),
            (FocusTarget::CommandLine, _) => self.vim.command_line.read(cx).focus_handle(cx),
            (FocusTarget::CellEditor, Some(pane)) => pane.read(cx).cell_editor_focus(cx),
            (FocusTarget::CellEditor, None) | (FocusTarget::Holder, _) => self.focus.holder.clone(),
        };
        // エディタコンポーネントはフォーカスを失うとドラッグを打ち切る。マウスのボタンを押している間はエディタコンポーネントに置いたままにして、
        // 離したとき（`mouse_released`）に置き直す
        if self.focus.mouse_pressed() && self.editor.read(cx).focus_handle(cx).is_focused(window) {
            return;
        }
        if !handle.is_focused(window) {
            log::debug!("focus.moved to={:?} mode={:?}", handle, self.vim.mode());
            window.focus(&handle, cx);
        }
        self.keep_selection_painted(window, cx);
    }

    /// 置き場所にフォーカスがある間も、エディタコンポーネントに選択を塗らせる（[`DocumentView::start`] で頼んだもの）。
    ///
    /// エディタコンポーネントは右クリックのメニューを開くと、選択を塗るフォーカスの置き場所をメニューに付け替え、閉じても
    /// 戻さない。そのままでは、置き場所にフォーカスのある Normal・Visual モードで選択（Visual・すべてを選択・
    /// ドラッグ・Shift + 矢印）を塗らなくなるので、置き場所にフォーカスを置くたびに確かめて頼み直す
    fn keep_selection_painted(&self, window: &Window, cx: &mut Context<Self>) {
        let holder = &self.focus.holder;
        if !holder.is_focused(window) || self.editor.read(cx).has_selection_focus(window, cx) {
            return;
        }
        log::debug!("focus.selection_focus_moved to=holder");
        let holder = holder.clone();
        self.editor
            .update(cx, |state, cx| state.set_selection_focus(Some(holder), cx));
    }

    /// マウスのボタンを押した。本文の 4 回続けてのクリックは、すべてを選ぶ
    /// （エディタコンポーネントは 2 回で語、3 回以上で行を選ぶ。4 回目はエディタコンポーネントが行を選んだあとに選び直す）
    fn mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.toggle_cursor_by_click(event, window, cx) {
            cx.stop_propagation();
            return;
        }
        self.focus.press_mouse();
        // 表表示とプレビューでは、本文はその下に隠れている
        let on_text = matches!(self.body, Body::Text | Body::DiffListing(_))
            && self
                .editor
                .read(cx)
                .input_bounds()
                .contains(&event.position);
        if event.button == MouseButton::Left && event.click_count >= 4 && on_text {
            let handle = self.editor.read(cx).focus_handle(cx);
            window.defer(cx, move |window, cx| {
                handle.dispatch_action(&SelectAll, window, cx);
            });
        }
    }

    /// Vim の Normal モードの Alt-クリック（macOS は Option-クリック）: 本文の文字の上なら、そこにカーソルを置く。もう
    /// 置いてあれば外す（Vim の `Q` と同じで、主のカーソルは動かさない。[`Event::CursorToggledAt`]）。行番号・ガターの
    /// 上では何もしない。どちらもエディタコンポーネントには渡さない（渡すと、上流が自分のカーソルを足す）。
    /// 受けたら true（捕捉の段で止める）。Insert モードと Vim を使わないときは受けない（上流の Alt-クリックのまま）
    fn toggle_cursor_by_click(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !matches!(self.body, Body::Text)
            || self.active_vim_mode() != Some(ModeKind::Normal)
            || !placed_cursors::toggles_a_cursor(event)
        {
            return false;
        }
        match placed_cursors::clicked_at(self.editor.read(cx), event.position) {
            None => false,
            Some(ClickedAt::Margin) => true,
            Some(ClickedAt::Text(at)) => self.send_to_vim(Event::CursorToggledAt(at), window, cx),
        }
    }

    /// 行番号の左の帯の印を押したのを受ける、本文の場所に重ねる見えない箱（本文がテキストのときだけ）。
    ///
    /// 泡の段では、この箱が、下に描くエディタコンポーネントと本文の右クリックメニューより先に受ける。印を押したなら
    /// そこで止めるので、どちらにも届かない。捕捉の段では止めないので、開いているメニューなどは、ほかの所を押した
    /// ときと同じく「外を押した」で閉じる。箱の上に重なったもの（メニューなど）を押したときは、箱に当たらないので
    /// 受けない
    pub(super) fn watch_change_mark_presses(&self, cx: &Context<Self>) -> Option<AnyElement> {
        if !matches!(self.body, Body::Text) {
            return None;
        }
        let view = cx.entity().downgrade();
        let watcher = canvas(
            |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
            move |_, hitbox, window, _| {
                window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                    if phase.bubble() && hitbox.is_hovered(window) {
                        let _ =
                            view.update(cx, |this, cx| this.press_change_mark(event, window, cx));
                    }
                });
            },
        );
        Some(watcher.absolute().size_full().into_any_element())
    }

    /// 本文がテキストで、行番号の左の帯の変更箇所の印を 1 回押したなら: 左ボタンなら、その印と同じ相手の差分の
    /// タブを、その変更の行で開くよう頼む。右ボタンなら、押した印の差分を開く・変更を戻すのメニューを、押した所に
    /// 出す（読み取り専用のタブでは、戻すを選べない）。
    ///
    /// 押したらそこで止めるので（泡の段。[`Self::watch_change_mark_presses`]）、エディタコンポーネントにも本文の
    /// 右クリックメニューにも届かない: カーソルも選択も動かさず、ドラッグも始めない。捕捉の段で押したと覚えたのは
    /// 取り消し、離したときにフォーカスを置き直さない
    fn press_change_mark(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let menu = match event.button {
            MouseButton::Left => false,
            MouseButton::Right => true,
            _ => return,
        };
        if event.click_count != 1 || !matches!(self.body, Body::Text) {
            return;
        }
        let Some(press) = self.change_marks.pressed(event.position, cx) else {
            return;
        };
        cx.stop_propagation();
        self.focus.release_mouse();
        if menu {
            log::debug!("change_marks.menu line={}", press.line);
            let read_only = self.document.access() == Access::ReadOnly;
            let entries = change_marks::menu_entries(press.row, press.half, read_only);
            crate::menu_parts::native(NativeMenu::new(), entries).show(event.position, window, cx);
        } else {
            Self::open_change_diff(press, cx);
        }
    }

    /// ルーラーのマークを押した（左ボタン。何回目のクリックでも。押したのはルーラーの描く関数が止めた）: 変更箇所の
    /// マークなら、その行へパレットの `Next Change` と同じく移る。一致のマークなら、その一致を検索バーで選ぶ（今いる
    /// 一致になる）。フォーカスは動かさない（キャプチャの段階で押したと覚えたのを取り消し、離したときに置き直さない）
    pub(super) fn press_ruler(
        &mut self,
        target: RulerTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.focus.release_mouse();
        match target {
            RulerTarget::Change { row } => {
                log::debug!("ruler.pressed kind=change row={row}");
                self.go_to_row(row, window, cx);
            }
            RulerTarget::Match { index } => {
                let Some(start) = self
                    .find
                    .open_matches()
                    .and_then(|(matches, _)| matches.get(index))
                    .map(|found| found.start)
                else {
                    return;
                };
                let row = RopeText(self.editor.read(cx).text()).line_of(start);
                log::debug!("ruler.pressed kind=match row={row}");
                self.send_find(FindEvent::Pick(index), window, cx);
            }
        }
    }

    /// 帯の印の右クリックのメニューで、押した印の差分を開く（選んだときの帯の印から引き直す。印がなくなっていれば
    /// 何もしない）
    pub(super) fn open_diff_here(
        &mut self,
        action: &OpenDiffHere,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !matches!(self.body, Body::Text) {
            return;
        }
        match self.change_marks.press_on(action.row, action.half, cx) {
            Some(press) => Self::open_change_diff(press, cx),
            None => log::debug!("change_marks.open_refused reason=no_mark"),
        }
    }

    /// カーソルのある行の変更箇所の印の変更を、比べる相手の中身に戻す（パレットから）
    pub(super) fn revert_change(
        &mut self,
        _: &RevertChange,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let line = self.cursor_row(cx);
        self.revert_mark(MarkTarget::CursorLine(line), window, cx);
    }

    /// 帯の印の右クリックのメニューで押した印の変更を、比べる相手の中身に戻す（カーソルの行によらない。選んだときの
    /// 帯の印から引き直す）
    pub(super) fn revert_change_here(
        &mut self,
        action: &RevertChangeHere,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (row, half) = (action.row, action.half);
        self.revert_mark(MarkTarget::Pressed { row, half }, window, cx);
    }

    /// `target` の印の変更を、比べる相手の中身に戻す（確かめない。元に戻す 1 回で戻る）。本文がテキストでなければ
    /// （表・プレビュー）何もしない。読み取り専用なら止めて知らせる。カーソルの行に印がなければ知らせる（押した印が
    /// なくなっていたときは知らせない）。押した印を戻すときは、カーソルを動かさない
    fn revert_mark(&mut self, target: MarkTarget, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(self.body, Body::Text) || self.admit_edit(cx) == Verdict::Block {
            return;
        }
        let Some(restoration) = self.change_marks.restoration(target, cx) else {
            log::debug!("change_marks.revert_refused reason=no_mark");
            if matches!(target, MarkTarget::CursorLine(_)) {
                self.show_notice(Shown::info(&Message::new("No change on the cursor line")));
                cx.notify();
            }
            return;
        };
        let (bytes_out, bytes_in) = (restoration.range.len(), restoration.text.len());
        // パレットからはカーソルの行を戻すので、戻した行の頭へ。押した印を戻すときは、カーソルを動かさない
        let keep_cursor = matches!(target, MarkTarget::Pressed { .. });
        if self.apply_restoration(restoration, keep_cursor, window, cx) == Verdict::Allow {
            log::debug!("change_marks.reverted bytes_out={bytes_out} bytes_in={bytes_in}");
        }
    }

    /// 押した印と同じ相手の差分のタブを、その変更の行で開くよう頼む
    fn open_change_diff(press: MarkPress, cx: &mut Context<Self>) {
        let (with, name) = match press.source {
            BaseSource::Head => (Compare::Head, "head"),
            BaseSource::Saved => (Compare::Saved, "saved"),
        };
        log::debug!("change_marks.pressed line={} with={name}", press.line);
        cx.emit(DocumentViewEvent::CompareAt {
            with,
            line: press.line,
        });
    }

    /// 帯の `row` 行目（0 始まり）の上半分の、押す所（ウインドウの座標。帯がない・その行が見えていなければ `None`。
    /// テストで押す）
    #[cfg(test)]
    pub(crate) fn change_mark_point(
        &self,
        row: usize,
        cx: &App,
    ) -> Option<gpui_kit::Point<gpui_kit::Pixels>> {
        self.change_marks.strip_point(row, cx)
    }

    /// マウスのボタンを離した: ドラッグの間ためていた選択の変化を Vim に伝え、フォーカスを置き直す
    fn mouse_released(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.focus.release_mouse() {
            return;
        }
        self.table_released(window, cx);
        log::debug!("focus.mouse_released");
        self.check_selection(window, cx);
        // バーのコピーのボタンなどを押したかもしれない（書いた直後には読まない: [`Self::read_clipboard_before_next_key`]）
        self.vim.clipboard_unread = true;
        // 検索バーなど、ほかの入力欄を押したときはフォーカスを動かさない
        if self.editor.read(cx).focus_handle(cx).is_focused(window) {
            self.sync_focus(window, cx);
        }
        self.sync_cursor(cx);
        cx.notify();
    }

    /// メニューの貼り付けを Vim の Normal モードで選んだ: カーソルの文字の後ろに入れ、貼った最後の文字の上に置く
    /// （[`normal_mode_paste`]。Neovim の `nvim_paste` と同じ）。元に戻す 1 段。読み取り専用なら当てない（知らせるのは
    /// `change_text`）。Normal モードでなければ受けずに false を返す（エディタコンポーネントが、カーソルの位置か
    /// 選んだところに入れる）
    fn paste_in_normal_mode(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.active_vim_mode() != Some(ModeKind::Normal) {
            return false;
        }
        let Some(pasted) = cx.read_from_clipboard().and_then(|item| item.text()) else {
            return true;
        };
        let pasted = LineEnding::normalize(&pasted).into_owned();
        if pasted.is_empty() {
            return true;
        }
        let (at, after) = {
            let state = self.editor.read(cx);
            normal_mode_paste(&RopeText(state.text()), state.cursor(), &pasted)
        };
        let change = TextChange::Replace {
            range: at..at,
            text: &pasted,
        };
        if self.change_text_outside_vim(change, window, cx) == Verdict::Block {
            return true;
        }
        self.place_cursor(after, cx);
        self.send_to_vim(Event::SelectionChanged, window, cx);
        self.reveal_cursor(cx);
        true
    }

    /// テキストを変えるアクションをエディタに回す（読み取り専用なら止める）
    fn forward_edit(&mut self, action: &dyn Action, window: &mut Window, cx: &mut Context<Self>) {
        if self.admit_edit(cx) == Verdict::Block {
            return;
        }
        self.forward(action, window, cx);
    }

    /// 本文のどこにフォーカスがあるか。このタブのほかの入力欄（検索・置換・コマンドライン・表のセル・絞り込み・
    /// 並べ替え）か、タブの外にあれば `None`
    pub(super) fn body_focus(&self, window: &Window, cx: &App) -> Option<BodyFocus> {
        if self.focus.holder.is_focused(window) {
            return Some(BodyFocus::Holder);
        }
        if self.editor.read(cx).focus_handle(cx).is_focused(window) {
            return Some(BodyFocus::Editor);
        }
        match &self.body {
            Body::Table { pane, .. } => pane
                .read(cx)
                .data_table_focused(window, cx)
                .then_some(BodyFocus::Table),
            Body::Preview(pane) => pane
                .read(cx)
                .focused(window, cx)
                .then_some(BodyFocus::Preview),
            Body::Text | Body::DiffListing(_) => None,
        }
    }

    /// 本文（エディタコンポーネント・フォーカスの置き場所・表）にフォーカスがあるか。このタブのほかの入力欄
    /// （検索・置換・コマンドライン・表のセル・絞り込み・並べ替え）にあれば false。プレビューの中にあるときは見ない
    /// （今の動きのまま。キーガイドの `guide_focused` とは見る所が違う）
    fn body_has_focus(&self, window: &Window, cx: &App) -> bool {
        matches!(
            self.body_focus(window, cx),
            Some(BodyFocus::Holder | BodyFocus::Editor | BodyFocus::Table)
        )
    }

    /// 本文に届いた元に戻す / やり直すのアクション（メニューバー・右クリックメニュー・パレット・エディタコンポーネントの
    /// 割り当てのキー・表の割り当てのキー）を、Core の履歴で当てる（[`DocumentView::undo_or_redo`]）。
    ///
    /// 捕捉の段（フォーカスのある要素より先）で受けて止めるので、エディタコンポーネント（上流の履歴）には届かない。
    /// 本文にフォーカスがないとき（このタブのほかの入力欄）は受けずに流す（入力欄は自分の履歴で戻す）
    fn capture_undo(
        &mut self,
        direction: UndoDirection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.body_has_focus(window, cx) {
            return;
        }
        cx.stop_propagation();
        self.undo_or_redo_outside_vim(direction, window, cx);
    }

    /// メニューから来たアクションをエディタに回す。
    ///
    /// エディタが処理せずに親へ流すと（選択のないコピーなど）ここに戻ってくるので、
    /// 回している間は受け流す。今の画面を処理している最中に送ると同じ画面に戻って来られないので、後回しにする
    fn forward(&mut self, action: &dyn Action, window: &mut Window, cx: &mut Context<Self>) {
        if !self.focus.start_forwarding() {
            return;
        }
        log::debug!(
            "focus.action_passed action={} to=editor mode={:?} selection={:?}",
            action.name(),
            self.vim.mode(),
            self.editor.read(cx).selected_range()
        );
        let action = action.boxed_clone();
        let handle = self.editor.read(cx).focus_handle(cx);
        let this = cx.entity().downgrade();
        window.defer(cx, move |window, cx| {
            handle.dispatch_action(&*action, window, cx);
            let _ = this.update(cx, |this, _| this.focus.finish_forwarding());
        });
    }

    /// マウスのボタンを押している間を見張る（ドラッグで選んでいる間は、フォーカスと Vim への知らせを止める）
    pub(super) fn with_mouse_tracking(element: Div, cx: &mut Context<Self>) -> Div {
        element
            .capture_any_mouse_down(cx.listener(Self::mouse_down))
            .capture_any_mouse_up(cx.listener(|_, _: &MouseUpEvent, window, cx| {
                // エディタコンポーネントが自分のドラッグを終えてから置き直す
                let this = cx.entity().downgrade();
                window.defer(cx, move |window, cx| {
                    let _ = this.update(cx, |this, cx| this.mouse_released(window, cx));
                });
            }))
            // ウインドウの外で離したときは、次に動かしたときに気づく
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, window, cx| {
                if event.pressed_button.is_none() {
                    this.mouse_released(window, cx);
                }
            }))
    }

    /// このタブでコピー・カットする直前（捕捉の段。エディタコンポーネントがクリップボードに書く前）: Vim の Visual
    /// モードの選択を本文で写すなら、写す選択を Vim に知らせる（[`Event::SelectionCopied`]）。次に読むクリップボードが
    /// その選択なら、Vim は Vim のキーで写したときの種類で入れる（矩形は矩形で、改行まで選んだ文字単位は文字単位で
    /// `p` が貼る）。バーの入力欄などで写すときは知らせない
    pub(super) fn tell_vim_selection_copied(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let visual = self
            .active_vim()
            .is_some_and(|vim| vim.visual_head().is_some());
        let in_body = matches!(
            self.body_focus(window, cx),
            Some(BodyFocus::Holder | BodyFocus::Editor)
        );
        if visual && in_body {
            self.send_to_vim(Event::SelectionCopied, window, cx);
        }
    }

    /// 編集のアクション（メニューやショートカットから来る）を受ける。元に戻す・やり直すは本文なら Core の履歴で
    /// 当て、切り取り・貼り付けなどは表表示なら表に、そうでなければエディタに回す
    pub(super) fn with_edit_actions(element: Div, cx: &mut Context<Self>) -> Div {
        element
            // 元に戻す / やり直すは、本文なら Core の履歴で当てる（エディタコンポーネントの履歴は使わない）
            .capture_action(cx.listener(|this, _: &Undo, window, cx| {
                this.capture_undo(UndoDirection::Undo, window, cx);
            }))
            .capture_action(cx.listener(|this, _: &Redo, window, cx| {
                this.capture_undo(UndoDirection::Redo, window, cx);
            }))
            // エディタや入力欄でコピー・カットしたら、次のキーの前にクリップボードを読み直す
            // （エディタに回すときは、回したアクションがここをもう一度通ったときの読み直しだけが読む）。
            // 差分の一覧では、省略の行・空き行を除いて自分で写す（エディタコンポーネントには回さない）
            // Vim の Visual モードなら、写す前に選択を Vim に知らせる（`p` が矩形を矩形で貼る）
            .capture_action(cx.listener(|this, _: &Copy, window, cx| {
                this.tell_vim_selection_copied(window, cx);
                if this.copy_listing_selection(cx) {
                    cx.stop_propagation();
                }
                Self::read_clipboard_before_next_key(window, cx);
            }))
            .capture_action(cx.listener(|this, _: &Cut, window, cx| {
                this.tell_vim_selection_copied(window, cx);
                Self::read_clipboard_before_next_key(window, cx);
            }))
            .on_action(cx.listener(|this, action: &Cut, w, cx| {
                if !this.table_op(TableOp::Clip(Clip::Cut), w, cx)
                    && !this.preview_clip(PreviewClip::Refuse, cx)
                {
                    this.forward_edit(action, w, cx);
                }
            }))
            .on_action(cx.listener(|this, action: &Paste, w, cx| {
                if !this.table_op(TableOp::Clip(Clip::Paste), w, cx)
                    && !this.preview_clip(PreviewClip::Refuse, cx)
                    && !this.paste_in_normal_mode(w, cx)
                {
                    this.forward_edit(action, w, cx);
                }
            }))
            .on_action(cx.listener(|this, action: &Copy, w, cx| {
                if !this.table_op(TableOp::Clip(Clip::Copy), w, cx)
                    && !this.preview_clip(PreviewClip::Copy, cx)
                {
                    this.forward(action, w, cx);
                }
            }))
            .on_action(cx.listener(|this, action: &SelectAll, w, cx| {
                if !this.table_op(TableOp::Clip(Clip::SelectAll), w, cx)
                    && !this.preview_clip(PreviewClip::SelectAll, cx)
                {
                    // Visual で全部を選んでいて範囲が変わらなくても、Vim には外で選んだと知らせる
                    this.selection.choose_outside();
                    this.forward(action, w, cx);
                }
            }))
    }
}

/// フォーカスのある場所（テストで確かめる。表の `DataTable` は置き場所と同じ扱いで [`Self::Holder`]）
#[cfg(test)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FocusPlace {
    /// フォーカスの置き場所（か `DataTable`）
    Holder,
    /// エディタコンポーネント
    Editor,
    /// 表のセルの入力欄
    CellEditor,
    /// 表の絞り込みの入力欄
    FilterInput,
    /// 表の並べ替えの入力欄
    SortInput,
    /// 検索バーの入力欄（検索語か置換文字列）
    FindInput,
    /// Vim のコマンドラインの入力欄
    CommandLine,
    /// このタブの外か、上のどれでもない所
    Elsewhere,
}

/// テストからフォーカスのある場所を読む窓口
#[cfg(test)]
impl DocumentView {
    /// 今フォーカスのある場所
    pub fn focus_place(&self, window: &Window, cx: &App) -> FocusPlace {
        let focused = |handle: FocusHandle| handle.is_focused(window);
        let table = self.body.table();
        if focused(self.focus.holder.clone()) || self.data_table_focused(window, cx) {
            FocusPlace::Holder
        } else if focused(self.editor.read(cx).focus_handle(cx)) {
            FocusPlace::Editor
        } else if table.is_some_and(|pane| focused(pane.read(cx).cell_editor_focus(cx))) {
            FocusPlace::CellEditor
        } else if self.table_filter_focused(window, cx) {
            FocusPlace::FilterInput
        } else if self.table_sort_focused(window, cx) {
            FocusPlace::SortInput
        } else if self.find.fields(window, cx).0.is_some() {
            FocusPlace::FindInput
        } else if focused(self.vim.command_line.read(cx).focus_handle(cx)) {
            FocusPlace::CommandLine
        } else {
            FocusPlace::Elsewhere
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BAR: ExUi = ExUi::Bar;
    const PALETTE_OPEN: ExUi = ExUi::Palette { open: true };
    const PALETTE_CLOSED: ExUi = ExUi::Palette { open: false };

    #[test]
    fn text_focus_follows_vim_mode() {
        let target = |mode| focus_target(BodyKind::Text, mode == ModeKind::Insert, mode, BAR);
        assert_eq!(target(ModeKind::Insert), FocusTarget::Editor);
        assert_eq!(target(ModeKind::Replace), FocusTarget::Editor);
        assert_eq!(target(ModeKind::Normal), FocusTarget::Holder);
        assert_eq!(target(ModeKind::Visual), FocusTarget::Holder);
        assert_eq!(target(ModeKind::CommandLine), FocusTarget::CommandLine);
    }

    #[test]
    fn text_focus_stays_on_editor_without_vim() {
        for mode in [ModeKind::Normal, ModeKind::Insert, ModeKind::CommandLine] {
            let target = focus_target(BodyKind::Text, true, mode, PALETTE_OPEN);
            assert_eq!(target, FocusTarget::Editor);
        }
    }

    #[test]
    fn command_line_in_palette_keeps_focus_where_it_is() {
        let target = |ex_ui| focus_target(BodyKind::Text, false, ModeKind::CommandLine, ex_ui);
        assert_eq!(target(PALETTE_OPEN), FocusTarget::Leave);
        assert_eq!(target(PALETTE_CLOSED), FocusTarget::CommandLine);
        assert_eq!(target(BAR), FocusTarget::CommandLine);
    }

    /// プレビューでは、Vim を使わないときも Insert モードでもエディタに置かない（打っても変わらない）
    #[test]
    fn preview_keeps_focus_off_the_editor() {
        let target = |typing, mode, ex_ui| focus_target(BodyKind::Preview, typing, mode, ex_ui);
        assert_eq!(target(true, ModeKind::Insert, BAR), FocusTarget::Holder);
        assert_eq!(target(false, ModeKind::Normal, BAR), FocusTarget::Holder);
        assert_eq!(
            target(false, ModeKind::CommandLine, BAR),
            FocusTarget::CommandLine
        );
        assert_eq!(
            target(false, ModeKind::CommandLine, PALETTE_OPEN),
            FocusTarget::Leave
        );
    }

    #[test]
    fn table_focus_goes_to_cell_editor_only_while_editing() {
        let target = |editing, mode| focus_target(BodyKind::Table { editing }, false, mode, BAR);
        assert_eq!(target(false, ModeKind::Normal), FocusTarget::Holder);
        assert_eq!(target(true, ModeKind::Normal), FocusTarget::CellEditor);
        // Vim OFF でも、表はキーを自分で受ける（エディタには置かない）
        let plain = focus_target(
            BodyKind::Table { editing: false },
            true,
            ModeKind::Insert,
            BAR,
        );
        assert_eq!(plain, FocusTarget::Holder);
        // コマンドラインは、書いているセルより先
        assert_eq!(
            target(true, ModeKind::CommandLine),
            FocusTarget::CommandLine
        );
    }
}
