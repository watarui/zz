//! パレット: コマンド・ファイルの検索・テーマの選択・Vim の `:`。
//!
//! ウインドウ（Workspace）とは別の Entity で、ウインドウの型を知らない。開くときに中身のデータ
//! （[`PaletteContent`]）を受け取り、選ばれたことは [`PaletteEvent`] のデータで返す（effects as data）。
//! ウインドウはそれを解釈して、タブを移る・コマンドを実行する・テーマを書く・閉じる（Entity を捨てる）。
//!
//! 検索欄と一覧は 4 種類とも同じコンポーネント（[`CommandState`]）を使う。種類ごとの中身は下のモジュール。
//! - コマンドの一覧（項目は [`crate::palette`]）と、一覧の 1 行の形 — [`commands`]
//! - ファイルの検索（一覧の下にプレビュー） — [`files`]
//! - テーマの選択（今のテーマの行から始め、選んでいる行を試しに当てる） — [`themes`]
//! - Vim の `:`（候補の計算と選んだものの判断は `zz-core` の `app::ex_palette`） — [`ex`]
//!
//! 画面全体を覆う透明な層に載せ、その外を押す・Esc を押すと [`PaletteEvent::Dismissed`] を返す。

use gpui_kit::component::{
    ActiveTheme as _, IndexPath,
    command::{Command, CommandState},
    v_flex,
};
use gpui_kit::{
    AnyWindowHandle, AppContext as _, Context, Entity, EventEmitter, Focusable as _,
    InteractiveElement as _, IntoElement, ParentElement as _, Pixels, Render, SharedString,
    Styled as _, Subscription, TestSupportExt as _, Window, div, px,
};
use std::path::PathBuf;
use zz_core::app::ex_palette::ExChoice;
use zz_core::app::finder::Candidate;
use zz_core::app::tabs::DocumentId;
use zz_core::config::NonBlank;

use crate::palette;

mod commands;
mod ex;
mod files;
mod themes;
#[cfg(test)]
mod ui_tests;

pub use files::PreviewSource;

/// パレットの幅。どの種類も検索欄が同じ位置に来るようそろえる
pub const WIDTH: Pixels = px(720.);

/// 常に出す入力欄（`window.command_bar`）があるときの上端。タイトルバーのすぐ下
pub const TOP_OVER_COMMAND_BAR: Pixels = px(38.);

/// 常に出す入力欄がないときの上端
const TOP_FLOATING: Pixels = px(44.);

/// パレットを開く位置
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Placement {
    /// 常に出す入力欄の上に重ねる（その場で入力欄に変わったように見える）
    OverCommandBar,
    /// 入力欄がないので、タイトルバーの下に浮かせる
    Floating,
}

impl Placement {
    fn top(self) -> Pixels {
        match self {
            Self::OverCommandBar => TOP_OVER_COMMAND_BAR,
            Self::Floating => TOP_FLOATING,
        }
    }
}

/// 開くときに渡す中身
pub enum PaletteContent {
    /// コマンドの一覧（並べる順）
    Commands(Vec<palette::Entry>),
    /// ファイルの検索の候補と、候補の中身を読む入口
    Files {
        candidates: Vec<Candidate>,
        previews: Box<dyn PreviewSource>,
    },
    /// テーマの名前と、今当たっているテーマ（印を付ける）
    Themes {
        names: Vec<SharedString>,
        current: SharedString,
    },
    /// Vim の `:`。`text` は Vim が入れた最初の文字（Visual からなら `'<,'>`）、`entries` はふつうのコマンド
    Ex {
        text: String,
        entries: Vec<palette::Entry>,
    },
}

/// パレットで選ばれたこと。ウインドウが解釈する
pub enum PaletteEvent {
    /// コマンドを実行する（Vim の `:` でふつうのコマンドを選んだときも）
    Run(palette::Run),
    /// ファイルの検索で、開いているタブを選んだ
    SelectTab(DocumentId),
    /// ファイルの検索で、開いていないファイルを選んだ（新しいタブで開く）
    OpenPath(PathBuf),
    /// テーマの一覧で行を選んでいる（設定は変えずに試しに当てる）
    PreviewTheme(NonBlank),
    /// テーマを決めた（設定ファイルに書く）
    ChooseTheme(NonBlank),
    /// Vim の `:` で、Vim に渡して実行するコマンドを決めた
    SubmitEx(String),
    /// 何も選ばずに閉じた（Esc・パレットの外を押した）
    Dismissed,
}

pub struct PaletteView {
    /// 検索欄と一覧
    state: Entity<CommandState>,
    content: Content,
    placement: Placement,
    /// 開いた直後に選ぶ行（テーマの選択の、今のテーマ）。一覧のコンポーネントは描くときに行を受け取って
    /// 先頭を選ぶので、最初に描いたあとで選び直す（[`Self::select_initial_row`]）
    initial_row: Option<usize>,
    _subscriptions: Vec<Subscription>,
}

/// 開いている中身（種類ごとの状態）
enum Content {
    Commands(Vec<palette::Entry>),
    Files(files::Files),
    Themes(themes::Themes),
    Ex(ex::Ex),
}

impl EventEmitter<PaletteEvent> for PaletteView {}

impl PaletteView {
    /// 開く。検索欄にフォーカスを置く
    pub fn new(
        content: PaletteContent,
        placement: Placement,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let state = cx.new(|cx| CommandState::new(window, cx));
        let focus = state.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        let mut subscriptions = vec![Self::close_on_escape(window.window_handle(), cx)];
        let mut initial_row = None;
        let content = match content {
            PaletteContent::Commands(entries) => Content::Commands(entries),
            PaletteContent::Files {
                candidates,
                previews,
            } => {
                // 一覧の絞り込みが変わったら描き直す（候補が 0 件になったらプレビューを隠すため）
                subscriptions.push(cx.observe(&state, |_, _, cx| cx.notify()));
                Content::Files(files::Files::new(candidates, previews, window, cx))
            }
            PaletteContent::Themes { names, current } => {
                let themes = themes::Themes::new(names, current);
                initial_row = themes.current_row();
                Content::Themes(themes)
            }
            PaletteContent::Ex { text, entries } => {
                state.update(cx, |state, cx| state.set_query(text, window, cx));
                Content::Ex(ex::Ex::new(entries))
            }
        };
        Self {
            state,
            content,
            placement,
            initial_row,
            _subscriptions: subscriptions,
        }
    }

    /// 開いた直後に選ぶ行があれば、この描画が終わってから選ぶ（一覧のコンポーネントは、この描画で
    /// 行を受け取る。受け取る前に選んでも、一覧にない行として捨てられる）。先頭の行なら何も起きない
    fn select_initial_row(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some(row) = self.initial_row.take() else {
            return;
        };
        cx.defer_in(window, move |this, window, cx| {
            this.state.update(cx, |state, cx| {
                state.set_selected_index(Some(IndexPath::new(row)), window, cx);
            });
        });
    }

    /// 検索欄は Esc を自分で受けて親に流さないので、このパレットのウインドウの Esc は先に受けて閉じる
    fn close_on_escape(palette_window: AnyWindowHandle, cx: &mut Context<Self>) -> Subscription {
        let this = cx.weak_entity();
        cx.intercept_keystrokes(move |event, window, cx| {
            let keystroke = &event.keystroke;
            if keystroke.key != "escape"
                || keystroke.modifiers.modified()
                || window.window_handle() != palette_window
            {
                return;
            }
            if this
                .update(cx, |_, cx| cx.emit(PaletteEvent::Dismissed))
                .is_ok()
            {
                cx.stop_propagation();
            }
        })
    }

    /// `row` 行目で決めた
    fn confirm(&mut self, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        let event = match &self.content {
            Content::Commands(entries) => entries
                .get(row)
                .map(|entry| PaletteEvent::Run(entry.run.clone())),
            Content::Files(files) => files.chosen(row),
            Content::Themes(themes) => themes.name(row).map(PaletteEvent::ChooseTheme),
            Content::Ex(ex) => {
                let query = self.state.read(cx).query(cx);
                match ex.choose(&query, row) {
                    // 引数を打つもの: 名前を入力欄に入れて、開いたまま
                    Some(ExChoice::Fill(text)) => {
                        self.state
                            .update(cx, |state, cx| state.set_query(text, window, cx));
                        return;
                    }
                    Some(ExChoice::Submit(text)) => Some(PaletteEvent::SubmitEx(text)),
                    Some(ExChoice::Command(index)) => ex.run(index).map(PaletteEvent::Run),
                    None => return,
                }
            }
        };
        // することがない行でも、決めたらパレットは閉じる
        cx.emit(event.unwrap_or(PaletteEvent::Dismissed));
    }

    /// 選んでいる行が変わった（ファイルのプレビュー・テーマの試し当て）
    fn selected(&mut self, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        match &mut self.content {
            Content::Files(files) => {
                files.show_preview(row, window, cx);
                cx.notify();
            }
            Content::Themes(themes) => {
                if let Some(name) = themes.name(row) {
                    cx.emit(PaletteEvent::PreviewTheme(name));
                }
            }
            Content::Commands(_) | Content::Ex(_) => {}
        }
    }

    /// ファイルの検索のプレビューに出している文字（ほかの種類なら `None`）。ウインドウのテストで確かめる
    #[cfg(test)]
    pub fn preview_text(&self, cx: &gpui_kit::App) -> Option<String> {
        match &self.content {
            Content::Files(files) => Some(files.preview_text(cx)),
            Content::Commands(_) | Content::Themes(_) | Content::Ex(_) => None,
        }
    }

    /// コマンドの一覧に並べている名前（ほかの種類なら空）。ウインドウのテストで確かめる
    #[cfg(test)]
    pub fn command_names(&self) -> Vec<String> {
        match &self.content {
            Content::Commands(entries) => {
                entries.iter().map(|entry| entry.english.clone()).collect()
            }
            Content::Files(_) | Content::Themes(_) | Content::Ex(_) => Vec::new(),
        }
    }

    /// 選んだ行で決める・取り消して閉じる・選んでいる行が変わる、をつないだ一覧
    fn command(&self, cx: &Context<Self>) -> Command {
        let (confirm, cancel, select) = (cx.weak_entity(), cx.weak_entity(), cx.weak_entity());
        Command::new(&self.state)
            // 外側の枠も線を引かない（パレットの入れ物が影だけで浮かせる）
            .bordered(false)
            .on_confirm(move |index, window, cx| {
                let _ = confirm.update(cx, |this, cx| this.confirm(index.row, window, cx));
            })
            .on_cancel(move |_, cx| {
                let _ = cancel.update(cx, |_, cx| cx.emit(PaletteEvent::Dismissed));
            })
            .on_select(move |index, window, cx| {
                let _ = select.update(cx, |this, cx| this.selected(index.row, window, cx));
            })
    }
}

impl Render for PaletteView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.select_initial_row(window, cx);
        let top = self.placement.top();
        let muted = cx.theme().muted_foreground;
        let command = self.command(cx);
        let (list, preview) = match &self.content {
            Content::Commands(entries) => (commands::list(command, entries, muted), None),
            Content::Files(files) => (
                files.list(command, muted),
                // 候補がないときは、前に選んでいた候補のプレビューを残さない
                (self.state.read(cx).matched_count() > 0).then(|| {
                    let height = files::preview_height(window.viewport_size().height, top);
                    files.render_preview(height, cx)
                }),
            ),
            Content::Themes(themes) => (themes.list(command), None),
            Content::Ex(ex) => {
                let query = self.state.read(cx).query(cx);
                // 打つたびに候補を作り直す（一覧の絞り込みは使わない）
                let refresh = cx.weak_entity();
                let command = command.on_query(move |_, _, cx| {
                    let _ = refresh.update(cx, |_, cx| cx.notify());
                });
                (ex.list(command, &query, muted), None)
            }
        };
        let theme = cx.theme();
        // ファイルの検索は、一覧の下にプレビューを出す（検索欄はコマンドパレットと同じ位置）
        let body = v_flex().child(list).children(preview);
        // 画面いっぱいの透明な層に載せ、パレットの外を押したら閉じる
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
            .on_any_mouse_down(cx.listener(|_, _, _, cx| cx.emit(PaletteEvent::Dismissed)))
            .child(
                div()
                    .id("palette")
                    .mt(top)
                    .w(WIDTH)
                    .max_w_full()
                    .bg(theme.popover)
                    .rounded_md()
                    // 枠線は引かず、影だけで浮かせる（線があると野暮ったく見える）
                    .shadow_lg()
                    .overflow_hidden()
                    // パレットの中を押しても閉じない
                    .on_any_mouse_down(|_, _, cx| cx.stop_propagation())
                    .child(body)
                    // 開く位置を、画面を出さないテストで確かめられるように
                    .test_support(),
            )
    }
}
