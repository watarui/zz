//! パレットの入れ物: 開く・閉じる・選んだ行の実行・描画。
//!
//! パレットは 4 種類（[`PaletteKind`]）あり、検索欄と一覧は同じコンポーネント（[`CommandState`]）を使う。
//! - コマンド（このファイル。項目は [`crate::palette`]）
//! - ファイルの検索・テーマの選択（[`super::pickers`]）
//! - Vim の `:`（[`super::ex_palette`]）
//!
//! 同時に開くのは 1 つだけなので、[`Workspace`] は `Option<Palette>` を 1 つ持つ。
//! 種類ごとのモジュールは、開くときに [`Workspace::open_palette`] へ中身を渡し、
//! 一覧は [`Workspace::palette_command`] から作る（決定と取り消しがつながる）。
//! 設定の `window.command_bar` が ON のときにタブバーの下に出す入口（入力欄の形）もここで描く。

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::{
    ActiveTheme as _, Icon, Sizable as _,
    command::{Command, CommandItem, CommandState},
    h_flex,
    kbd::Kbd,
    v_flex,
};
use gpui_kit::{
    Action, AnyElement, AppContext as _, Context, Div, Entity, Focusable as _,
    InteractiveElement as _, IntoElement as _, ParentElement as _, Pixels,
    StatefulInteractiveElement as _, Styled as _, Subscription, Window, div, px,
};

use super::actions::{SelectTheme, ToggleFileFinder, TogglePalette};
use super::tab_bar::TITLE_BAR_HEIGHT;
use super::{Workspace, ex_palette, pickers};
use crate::i18n::t;
use crate::palette;

/// パレット（コマンド・ファイルの検索・テーマの選択）の幅。どれも検索欄が同じ位置に来るようそろえる
const PALETTE_WIDTH: Pixels = px(720.);

/// 常に出す入力欄があるときの、パレット（と入力欄）の上端。タイトルバーのすぐ下
const PALETTE_TOP: Pixels = px(38.);

/// 常に出す入力欄がないときの、パレットの上端
const PALETTE_TOP_FLOATING: Pixels = px(44.);

/// タブバーの下に常に出す入力欄の行の高さ
const COMMAND_BAR_HEIGHT: Pixels = px(44.);

/// コマンドパレットを開くキーの表記
const PALETTE_KEYS: &str = if cfg!(target_os = "macos") {
    "⇧⌘P"
} else {
    "Ctrl+Shift+P"
};

/// 開いているパレット
pub(super) struct Palette {
    pub(super) state: Entity<CommandState>,
    pub(super) kind: PaletteKind,
    /// 一覧の絞り込みが変わったら描き直す（候補が 0 件になったらファイルのプレビューを隠すため）
    _watching: Option<Subscription>,
}

pub(super) enum PaletteKind {
    Commands(Vec<palette::Entry>),
    Files(pickers::Files),
    Themes(pickers::Themes),
    /// Vim の `:`（Ex コマンドとふつうのコマンドをまとめて探す）
    Ex(ex_palette::Ex),
}

impl Workspace {
    /// パレット（コマンド・ファイルの検索・テーマの選択）を開く操作の受け口
    pub(super) fn palette_actions(root: Div, cx: &mut Context<Self>) -> Div {
        root.on_action(cx.listener(|this, _: &TogglePalette, window, cx| {
            this.toggle_palette(window, cx);
        }))
        .on_action(cx.listener(|this, _: &ToggleFileFinder, window, cx| {
            this.toggle_file_finder(window, cx);
        }))
        .on_action(cx.listener(|this, _: &SelectTheme, window, cx| {
            this.toggle_theme_picker(window, cx);
        }))
    }

    fn toggle_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_palette(
            |kind| matches!(kind, PaletteKind::Commands(_)),
            |this, _, cx| PaletteKind::Commands(palette::entries(&this.other_documents(cx))),
            window,
            cx,
        );
    }

    /// パレットを開く（開いているものと同じ種類なら閉じる）。`kind` は開くときにだけ作る
    pub(super) fn open_palette(
        &mut self,
        same: impl Fn(&PaletteKind) -> bool,
        kind: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) -> PaletteKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(open) = &self.palette {
            let again = same(&open.kind);
            self.close_palette(window, cx);
            if again {
                return;
            }
        }
        let kind = kind(self, window, cx);
        let state = cx.new(|cx| CommandState::new(window, cx));
        let focus = state.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        let watching = matches!(kind, PaletteKind::Files(_))
            .then(|| cx.observe(&state, |_, _, cx| cx.notify()));
        self.palette = Some(Palette {
            state,
            kind,
            _watching: watching,
        });
        cx.notify();
    }

    /// 開いているパレットの種類
    fn palette_kind(&self) -> Option<&PaletteKind> {
        self.palette.as_ref().map(|palette| &palette.kind)
    }

    /// パレットが開いていれば閉じる。閉じたら `true`（Esc を先に受けるときに使う）
    pub(super) fn dismiss_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.palette.is_some() && {
            self.close_palette(window, cx);
            true
        }
    }

    /// パレットを閉じて、選んでいるタブにフォーカスを戻す
    pub(super) fn close_palette(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Palette> {
        let palette = self.palette.take();
        log::debug!("palette closed");
        match palette.as_ref().map(|palette| &palette.kind) {
            // Vim の `:` を開いていたら、Vim のコマンドラインも閉じる（実行するときは先に取り出してある）
            Some(PaletteKind::Ex(ex)) => ex.cancel(window, cx),
            // テーマを試しに当てていたら、設定のテーマに戻す（選んだときは、設定を変えてから閉じる）
            Some(PaletteKind::Themes(_)) => crate::theme::apply(&self.config, window, cx),
            Some(PaletteKind::Commands(_) | PaletteKind::Files(_)) | None => {}
        }
        self.activate(window, cx);
        cx.notify();
        palette
    }

    /// パレットで選ばれた操作を、タブにフォーカスを戻してから実行する
    fn run_palette(&mut self, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        // `:` は、選んだ行によっては開いたままにするので、閉じるかどうかも任せる
        if matches!(self.palette_kind(), Some(PaletteKind::Ex(_))) {
            self.run_ex(row, window, cx);
            return;
        }
        let Some(palette) = self.close_palette(window, cx) else {
            return;
        };
        match palette.kind {
            PaletteKind::Commands(entries) => {
                if let Some(entry) = entries.into_iter().nth(row) {
                    self.run_entry(entry, window, cx);
                }
            }
            PaletteKind::Files(files) => self.run_file(files, row, window, cx),
            PaletteKind::Themes(themes) => self.run_theme(&themes, row, window, cx),
            PaletteKind::Ex(_) => {}
        }
    }

    /// パレットの項目を実行する（パレットはもう閉じている）
    pub(super) fn run_entry(
        &mut self,
        entry: palette::Entry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match entry.run {
            // フォーカスが移ってから送る（タブの中の操作にも届くように）
            palette::Run::Action(action) => {
                window.defer(cx, move |window, cx| window.dispatch_action(action, cx));
            }
            palette::Run::Document(event) => {
                if let Some(view) = self.active().cloned() {
                    view.update(cx, |view, cx| view.send_document(event, window, cx));
                }
            }
            palette::Run::Compare(with) => self.compare(with, window, cx),
            palette::Run::File(action) => {
                if let Some(view) = self.active().cloned() {
                    view.update(cx, |view, cx| view.file_action(action, window, cx));
                }
            }
        }
    }

    pub(super) fn render_palette(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let palette = self.palette.as_ref()?;
        let top = self.palette_top();
        let (command, preview) = match &palette.kind {
            PaletteKind::Commands(entries) => {
                (Self::command_list(&palette.state, entries, cx), None)
            }
            PaletteKind::Files(files) => (
                Self::file_list(&palette.state, files, cx),
                // 候補がないときは、前に選んでいた候補のプレビューを残さない
                (palette.state.read(cx).matched_count() > 0).then(|| {
                    let height = pickers::preview_height(window.viewport_size().height, top);
                    pickers::render_preview(files, height, cx)
                }),
            ),
            PaletteKind::Ex(ex) => (Self::ex_list(&palette.state, ex, cx), None),
            PaletteKind::Themes(themes) => (Self::theme_list(&palette.state, themes, cx), None),
        };
        let theme = cx.theme();
        // ファイルの検索は、一覧の下にプレビューを出す（検索欄はコマンドパレットと同じ位置）
        let body = v_flex().child(command).children(preview);
        // 画面いっぱいの透明な層に載せ、パレットの外を押したら閉じる
        Some(
            div()
                .id("palette-backdrop")
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .occlude()
                .flex()
                .items_start()
                .justify_center()
                .on_any_mouse_down(cx.listener(|this, _, window, cx| {
                    this.close_palette(window, cx);
                }))
                .child(
                    div()
                        .mt(top)
                        .w(PALETTE_WIDTH)
                        .max_w_full()
                        .bg(theme.popover)
                        .rounded_md()
                        // 枠線は引かず、影だけで浮かせる（線があると野暮ったく見える）
                        .shadow_lg()
                        .overflow_hidden()
                        // パレットの中を押しても閉じない
                        .on_any_mouse_down(|_, _, cx| cx.stop_propagation())
                        .child(body),
                )
                .into_any_element(),
        )
    }

    /// 設定の `window.command_bar` が ON のときの、タブバーの下の入力欄の形の入口。
    ///
    /// パレットの検索欄が開く位置に重ねて置くので、押すとその場で打ち始められる
    pub(super) fn render_command_bar(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.config.window.command_bar {
            return None;
        }
        let theme = cx.theme();
        // 見た目はパレットの検索欄と同じにする（同じ位置・幅・背景・枠・文字の大きさ）。
        // 開いたときに、その場で入力欄に変わったように見える
        Some(
            h_flex()
                .flex_none()
                .h(COMMAND_BAR_HEIGHT)
                .px_2()
                .items_start()
                .justify_center()
                .bg(theme.background)
                .child(
                    h_flex()
                        .id("command-bar")
                        // パレットは枠の分だけ 1px 下に出るので合わせる
                        .mt(PALETTE_TOP - TITLE_BAR_HEIGHT + px(1.))
                        .w(PALETTE_WIDTH)
                        .max_w_full()
                        // パレットの検索欄と文字の位置が重なるように合わせた値
                        .h(px(34.))
                        .pl(px(13.))
                        .pr_3()
                        .gap(px(6.))
                        .rounded_md()
                        .bg(theme.popover)
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .cursor_text()
                        .child(Icon::new(IconName::Search).small())
                        .child(div().flex_1().child(t("Search commands")))
                        .child(div().text_xs().child(PALETTE_KEYS))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.toggle_palette(window, cx);
                        })),
                )
                .into_any_element(),
        )
    }

    /// パレットの上端。常に出す入力欄があるときは、その上に重ねて開く
    fn palette_top(&self) -> Pixels {
        if self.config.window.command_bar {
            PALETTE_TOP
        } else {
            PALETTE_TOP_FLOATING
        }
    }

    /// 選んだ行で決める・Esc で閉じる、をつないだ一覧
    pub(super) fn palette_command(state: &Entity<CommandState>, cx: &mut Context<Self>) -> Command {
        let confirm = cx.entity().downgrade();
        let cancel = confirm.clone();
        Command::new(state)
            // 外側の枠も線を引かない（パレットの入れ物が影だけで浮かせる）
            .bordered(false)
            .on_confirm(move |index, window, cx| {
                let _ = confirm.update(cx, |this, cx| this.run_palette(index.row, window, cx));
            })
            .on_cancel(move |window, cx| {
                let _ = cancel.update(cx, |this, cx| {
                    this.close_palette(window, cx);
                });
            })
    }

    fn command_list(
        state: &Entity<CommandState>,
        entries: &[palette::Entry],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let items = entries.iter().map(|entry| {
            palette_row(
                entry.english.clone(),
                entry.label.clone(),
                entry_action(entry),
                muted,
            )
            .keywords(entry.search_terms())
        });
        Self::palette_command(state, cx)
            .items(items)
            .placeholder(t("Search commands"))
            .into_any_element()
    }
}

/// 項目が送る Action（キーの割り当てを出すため。Action を送る項目だけ）
pub(super) fn entry_action(entry: &palette::Entry) -> Option<Rc<dyn Action>> {
    match &entry.run {
        palette::Run::Action(action) => Some(Rc::from(action.boxed_clone())),
        _ => None,
    }
}

/// パレットの 1 行: 左に名前、そのすぐ右に添え書き（小さく薄く）、右端にキーの割り当て。
///
/// 行を 2 段にしないため、添え書きは名前と同じ行に置き、幅が足りなければ添え書きのほうを切る。
/// 右端はキーの割り当てだけに使う（Zed と同じ）
pub(super) fn palette_row(
    title: String,
    detail: String,
    action: Option<Rc<dyn Action>>,
    muted: gpui_kit::Hsla,
) -> CommandItem {
    CommandItem::new()
        .label(title.clone())
        .child(move |window, _| {
            let keys = action
                .as_ref()
                .and_then(|action| Kbd::binding_for_action(action.as_ref(), None, window));
            h_flex()
                .w_full()
                .gap_4()
                .child(
                    h_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_3()
                        .items_baseline()
                        .child(div().flex_shrink_0().child(title.clone()))
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_xs()
                                .text_color(muted)
                                .child(detail.clone()),
                        ),
                )
                .children(keys.map(|keys| div().flex_shrink_0().child(keys)))
        })
}
