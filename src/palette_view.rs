//! パレット: コマンド・ファイルの検索・すべてを検索・テーマの選択・Vim の `:`・決まった行から選ぶ一覧。
//!
//! ウインドウ（Workspace）とは別の Entity で、ウインドウの型を知らない。開くときに中身のデータ
//! （[`PaletteContent`]）を受け取り、選ばれたことは [`PaletteEvent`] のデータで返す（effects as data）。
//! ウインドウはそれを解釈して、タブを移る・コマンドを実行する・テーマを書く・閉じる（Entity を捨てる）。
//!
//! 検索欄と一覧はどの種類も同じコンポーネント（[`CommandState`]）を使う。種類ごとの中身は下のモジュール。
//! 絞り込みと並べ替えはどの種類も自前でする（一覧のコンポーネントの絞り込みは使わない）。打つたびに
//! [`PaletteView::narrowed`] が種類ごとに並べ直し、一覧には並べたものだけを渡す。
//! 一覧の高さはどの種類も同じで、見えている行がちょうど整数個になる高さ（[`list_height`]）。
//! - コマンドの一覧（項目は [`crate::palette_entries`]）と、一覧の 1 行の形 — [`commands`]
//! - ファイルの検索（一覧の下にプレビュー） — [`files`]
//! - すべてを検索（ファイルとコマンドを 1 つの一覧で。読み分けと並びは `zz-core` の `app::search_everywhere`） — [`everywhere`]
//! - テーマの選択（今のテーマの行から始め、選んでいる行を試しに当てる） — [`themes`]
//! - Vim の `:`（候補の計算と選んだものの判断は `zz-core` の `app::ex_palette`） — [`ex`]
//! - 決まった行から選ぶ一覧（初期設定の言語とキー。今の値の行から始める） — [`choices`]
//!
//! いちばん上に見出しの行を足せる（[`PaletteView::set_heading`]。初期設定の「何番目の何を聞いているか」）。
//!
//! 画面全体を覆う透明な層に載せ、その外を押す・Esc を押すと [`PaletteEvent::Dismissed`] を返す。

use gpui_kit::base::actions::Confirm;
use gpui_kit::component::{
    ActiveTheme as _, IndexPath,
    command::{Command, CommandState},
    h_flex, v_flex,
};
use gpui_kit::{
    AnyWindowHandle, App, AppContext as _, Context, Entity, EventEmitter, Focusable as _,
    InteractiveElement as _, IntoElement, KeyDownEvent, ParentElement as _, Pixels, Render,
    SharedString, Styled as _, Subscription, TestSupportExt as _, Window, div, px,
};
use std::path::PathBuf;
use zz_core::app::ex_palette::{ExChoice, RecentExCommands};
use zz_core::app::go_to_file::Candidate;
use zz_core::app::tabs::TabId;
use zz_core::command::CommandId;
use zz_core::config::NonBlank;

use crate::host::HostFuture;
use crate::palette_entries;

mod choices;
mod commands;
mod everywhere;
mod ex;
mod files;
mod list_height;
mod themes;
#[cfg(test)]
mod ui_tests;

pub use choices::Choice;
pub use files::{PreviewSource, Previewed};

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
    /// コマンドの一覧（並べる順）と、そのうち最近使ったものの番号（新しい順。入力が空なら上に並べ、
    /// 入力があれば点数が同じときだけ上にする）
    Commands {
        entries: Vec<palette_entries::Entry>,
        recent: Vec<usize>,
    },
    /// ファイルの検索の候補と、候補の中身を読む入口。`directory` は並べている同じフォルダのファイル（届いたら
    /// 候補の後ろに足す。選んでいるファイルがなければ `None`）
    Files {
        candidates: Vec<Candidate>,
        previews: Box<dyn PreviewSource>,
        directory: Option<HostFuture<Vec<PathBuf>>>,
    },
    /// すべてを検索: コマンドの一覧と最近使ったものの番号（コマンドパレットと同じ）と、ファイルの候補
    /// （開いているタブと最近開いたファイル。`zz_core::app::search_everywhere::file_candidates` で作ったもの）
    Everywhere {
        entries: Vec<palette_entries::Entry>,
        recent: Vec<usize>,
        candidates: Vec<Candidate>,
    },
    /// テーマの名前と、今当たっているテーマ（印を付ける）
    Themes {
        names: Vec<SharedString>,
        current: SharedString,
    },
    /// Vim の `:`。`text` は Vim が入れた最初の文字（Visual からなら `'<,'>`）、`entries` はふつうのコマンド、
    /// `recent` は一覧の頭に並べる最近実行した Ex コマンド
    Ex {
        text: String,
        entries: Vec<palette_entries::Entry>,
        recent: RecentExCommands,
    },
    /// 決まった行から 1 つを選ぶ。`current` は今の値の行（印を付け、その行から始める）、`placeholder` は
    /// 検索欄が空のときに出す薄い字
    Choices {
        rows: Vec<Choice>,
        current: usize,
        placeholder: SharedString,
    },
}

/// パレットで選ばれたこと。ウインドウが解釈する
pub enum PaletteEvent {
    /// コマンドを実行する（Vim の `:` でふつうのコマンドを選んだときも）。`id` はそのコマンド
    /// （最近使ったものとして覚える。値で増える項目は `None`）
    Run {
        run: palette_entries::Run,
        id: Option<CommandId>,
    },
    /// ファイルの検索・すべてを検索で、開いているタブを選んだ
    SelectTab(TabId),
    /// ファイルの検索・すべてを検索で、開いていないファイルを選んだ（新しいタブで開く）
    OpenPath(PathBuf),
    /// テーマの一覧で行を選んでいる（設定は変えずに試しに当てる）
    PreviewTheme(NonBlank),
    /// テーマを決めた（状態ファイルに書く）
    ChooseTheme(NonBlank),
    /// Vim の `:` で、Vim に渡して実行するコマンドを決めた
    SubmitEx(String),
    /// 決まった行から選ぶ一覧で、行を決めた（渡された並びの何番目か）
    Choose(usize),
    /// 何も選ばずに閉じた（Esc・パレットの外を押した）
    Dismissed,
}

pub struct PaletteView {
    /// 検索欄と一覧
    state: Entity<CommandState>,
    content: OpenContent,
    /// 中身を並べた入力欄の文字（[`Self::narrow_to_query`]）
    query: String,
    placement: Placement,
    /// 次に描いたあとに選ぶ行（開いた直後のテーマの選択の今のテーマ・決まった行から選ぶ一覧の今の値、ファイルの
    /// 検索の候補が増えて並べ直したあとの、選んでいた候補）。一覧のコンポーネントは描くときに行を受け取って
    /// 選び直すので、描いたあとで選ぶ（[`Self::select_initial_row`]）
    initial_row: Option<usize>,
    /// いちばん上に出す見出しの行（左・右）。初期設定の「何番目の何を聞いているか」と、閉じ方
    heading: Option<(SharedString, SharedString)>,
    _subscriptions: Vec<Subscription>,
}

/// 開いている中身（種類ごとの状態）
enum OpenContent {
    Commands(commands::Commands),
    Files(files::Files),
    Everywhere(everywhere::Everywhere),
    Themes(themes::Themes),
    Ex(ex::Ex),
    Choices(choices::Choices),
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
        let subscriptions = vec![Self::close_on_escape(window.window_handle(), cx)];
        let mut initial_row = None;
        let content = match content {
            PaletteContent::Commands { entries, recent } => {
                OpenContent::Commands(commands::Commands::new(entries, recent))
            }
            PaletteContent::Files {
                candidates,
                previews,
                directory,
            } => OpenContent::Files(files::Files::new(
                candidates, previews, directory, window, cx,
            )),
            PaletteContent::Everywhere {
                entries,
                recent,
                candidates,
            } => OpenContent::Everywhere(everywhere::Everywhere::new(entries, recent, candidates)),
            PaletteContent::Themes { names, current } => {
                let themes = themes::Themes::new(names, current);
                initial_row = themes.current_row();
                OpenContent::Themes(themes)
            }
            PaletteContent::Ex {
                text,
                entries,
                recent,
            } => {
                state.update(cx, |state, cx| state.set_query(text, window, cx));
                OpenContent::Ex(ex::Ex::new(entries, recent))
            }
            PaletteContent::Choices {
                rows,
                current,
                placeholder,
            } => {
                let choices = choices::Choices::new(rows, current, placeholder);
                initial_row = choices.current_row();
                OpenContent::Choices(choices)
            }
        };
        Self {
            state,
            content,
            query: String::new(),
            placement,
            initial_row,
            heading: None,
            _subscriptions: subscriptions,
        }
    }

    /// いちばん上（検索欄の上）に、控えめな色の見出しの行を出す。左に `left`、右の端に `right`
    pub fn set_heading(&mut self, left: SharedString, right: SharedString, cx: &mut Context<Self>) {
        self.heading = Some((left, right));
        cx.notify();
    }

    /// 見出しの行の文字（左・右。なければ `None`）。ウインドウのテストで確かめる
    #[cfg(test)]
    pub fn heading(&self) -> Option<(String, String)> {
        self.heading
            .as_ref()
            .map(|(left, right)| (left.to_string(), right.to_string()))
    }

    /// 選ぶ行があれば、この描画が終わってから選ぶ（一覧のコンポーネントは、この描画で行を受け取る。受け取る前に
    /// 選んでも、一覧にない行として捨てられる）。選んでいる行なら何も起きない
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

    /// 検索欄は Esc を自分で受けて親に流さないので、このパレットのウインドウの Esc は先に受けて閉じる。
    /// 確かめの問いが出ている間の Esc は問いのもの（受けない）
    fn close_on_escape(palette_window: AnyWindowHandle, cx: &mut Context<Self>) -> Subscription {
        let this = cx.weak_entity();
        cx.intercept_keystrokes(move |event, window, cx| {
            let keystroke = &event.keystroke;
            if keystroke.key != "escape"
                || keystroke.modifiers.modified()
                || window.window_handle() != palette_window
                || window.has_active_prompt()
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

    /// `row` 行目（並べたあとの何番目か）で決めた
    fn confirm(&mut self, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.narrow_to_query(cx);
        let event = match &self.content {
            OpenContent::Commands(commands) => commands.chosen(row),
            OpenContent::Files(files) => files.chosen(row),
            OpenContent::Everywhere(everywhere) => everywhere.chosen(row),
            OpenContent::Themes(themes) => themes.name(row).map(PaletteEvent::ChooseTheme),
            OpenContent::Choices(choices) => choices.chosen(row).map(PaletteEvent::Choose),
            OpenContent::Ex(ex) => {
                let query = self.state.read(cx).query(cx);
                let choice = ex.choose(&query, row);
                // Event → Effect の行（Enter 1 回に 1 行）。入力欄の文字は書かず、選んだ行と、することの形だけ
                // （Vim に渡す文字は伏せた形）。打つたびの候補の作り直しは書かない
                log::debug!(
                    "palette.handled Choose({row}) -> {}",
                    choice
                        .as_ref()
                        .map_or_else(|| "None".to_string(), crate::logger::shape)
                );
                match choice {
                    // 引数を打つもの: 名前（範囲を受け付けるなら、打った範囲と名前）を入力欄に入れて、開いたまま
                    Some(ExChoice::Fill(text)) => {
                        self.state.update(cx, |state, cx| {
                            state.set_query(text.into_inner(), window, cx);
                        });
                        return;
                    }
                    Some(ExChoice::Submit(text)) => Some(PaletteEvent::SubmitEx(text.into_inner())),
                    Some(ExChoice::AppCommand(index)) => ex.run(index),
                    None => return,
                }
            }
        };
        // することがない行でも、決めたらパレットは閉じる
        cx.emit(event.unwrap_or(PaletteEvent::Dismissed));
    }

    /// `:` の Enter の別名の Ctrl と文字（`Ctrl-J` `Ctrl-M`）は、Enter と同じく選んでいる行で決める（Vim の
    /// コマンドラインと同じ読み替え）
    fn choose_on_enter_alias(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(self.content, OpenContent::Ex(_))
            && crate::document_view::is_enter_alias(&event.keystroke)
        {
            window.dispatch_action(Box::new(Confirm { secondary: false }), cx);
            cx.stop_propagation();
        }
    }

    /// 選んでいる行が変わった（ファイルのプレビュー・テーマの試し当て）
    fn selected(&mut self, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        // 打って選び直された知らせは、打った文字の知らせより先に来る。古い並びの行を当てないよう、先に並べ直す
        self.narrow_to_query(cx);
        match &mut self.content {
            OpenContent::Files(files) => {
                files.show_preview(row, window, cx);
                cx.notify();
            }
            OpenContent::Themes(themes) => {
                if let Some(name) = themes.preview(row) {
                    cx.emit(PaletteEvent::PreviewTheme(name));
                }
            }
            OpenContent::Commands(_)
            | OpenContent::Everywhere(_)
            | OpenContent::Ex(_)
            | OpenContent::Choices(_) => {}
        }
    }

    /// ファイルの検索に、届いた同じフォルダのファイルを候補として足す。選んでいた候補は、並べ直したあとも選んで
    /// おく（届く前に選んで Enter を押そうとしている候補が、ほかのファイルに替わらないように）
    fn add_directory(
        &mut self,
        directory: &[PathBuf],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.narrow_to_query(cx);
        let selected = self.state.read(cx).selected_index().map(|index| index.row);
        let OpenContent::Files(files) = &mut self.content else {
            return;
        };
        let row = files.add_directory(directory, &self.query, selected);
        files.show_preview(row, window, cx);
        if files.has_candidates() && selected != Some(row) {
            self.initial_row = Some(row);
        }
        cx.notify();
    }

    /// 入力欄の文字が変わった: 並べ直して描き直す。
    ///
    /// 一覧は並べ直しても選んでいる行（先頭）の番号が変わらないので、選んだことの知らせが来ないことがある。
    /// 先頭に来た候補のプレビュー・試し当てはここでもする（同じ候補なら何もしない）
    fn narrowed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.selected(0, window, cx);
        cx.notify();
    }

    /// 入力欄の文字に合わせて、種類ごとに並べ直す（並べた文字と同じなら何もしない）
    fn narrow_to_query(&mut self, cx: &App) {
        let query = self.state.read(cx).query(cx);
        if self.query == query.as_ref() {
            return;
        }
        self.query = query.to_string();
        match &mut self.content {
            OpenContent::Commands(commands) => commands.narrow(&self.query),
            OpenContent::Files(files) => files.narrow(&self.query),
            OpenContent::Everywhere(everywhere) => everywhere.narrow(&self.query),
            OpenContent::Themes(themes) => themes.narrow(&self.query),
            OpenContent::Choices(choices) => choices.narrow(&self.query),
            // `:` は描くたびに入力欄の文字から候補を作る
            OpenContent::Ex(_) => {}
        }
    }

    /// ファイルの検索のプレビューに出している文字（ほかの種類なら `None`）。ウインドウのテストで確かめる
    #[cfg(test)]
    pub fn preview_text(&self, cx: &gpui_kit::App) -> Option<String> {
        match &self.content {
            OpenContent::Files(files) => Some(files.preview_text(cx)),
            OpenContent::Commands(_)
            | OpenContent::Everywhere(_)
            | OpenContent::Themes(_)
            | OpenContent::Ex(_)
            | OpenContent::Choices(_) => None,
        }
    }

    /// 並べている行の文字（強調する文字を `[…]` で囲み、添え書きは ` | ` のあと、印は `<…>`。並べる順。Vim の `:` なら空）
    #[cfg(test)]
    pub fn marked_rows(&self) -> Vec<String> {
        match &self.content {
            OpenContent::Commands(commands) => commands.marked_rows(),
            OpenContent::Files(files) => files.marked_rows(),
            OpenContent::Everywhere(everywhere) => everywhere.marked_rows(),
            OpenContent::Themes(themes) => themes.marked_rows(),
            OpenContent::Choices(choices) => choices.marked_rows(),
            OpenContent::Ex(_) => Vec::new(),
        }
    }

    /// 入力欄の文字。ウインドウのテストで確かめる
    #[cfg(test)]
    pub fn query_text(&self, cx: &gpui_kit::App) -> String {
        self.state.read(cx).query(cx).to_string()
    }

    /// コマンドの一覧に並べている名前（並べる順。ほかの種類なら空）。ウインドウのテストで確かめる
    #[cfg(test)]
    pub fn command_names(&self) -> Vec<String> {
        match &self.content {
            OpenContent::Commands(commands) => commands.names(),
            OpenContent::Files(_)
            | OpenContent::Everywhere(_)
            | OpenContent::Themes(_)
            | OpenContent::Ex(_)
            | OpenContent::Choices(_) => Vec::new(),
        }
    }

    /// 選んだ行で決める・取り消して閉じる・選んでいる行が変わる・打った文字が変わる、をつないだ一覧。
    /// 一覧の高さの上限は `list_height`（[`list_height::in_window`]）
    fn command(&self, list_height: Pixels, cx: &Context<Self>) -> Command {
        let (confirm, cancel) = (cx.weak_entity(), cx.weak_entity());
        let (select, query) = (cx.weak_entity(), cx.weak_entity());
        Command::new(&self.state)
            // 外側の枠も線を引かない（パレットの入れ物が影だけで浮かせる）
            .bordered(false)
            .max_h(list_height)
            .on_confirm(move |index, window, cx| {
                let _ = confirm.update(cx, |this, cx| this.confirm(index.row, window, cx));
            })
            .on_cancel(move |_, cx| {
                let _ = cancel.update(cx, |_, cx| cx.emit(PaletteEvent::Dismissed));
            })
            .on_select(move |index, window, cx| {
                let _ = select.update(cx, |this, cx| this.selected(index.row, window, cx));
            })
            .on_query(move |_, window, cx| {
                let _ = query.update(cx, |this, cx| this.narrowed(window, cx));
            })
    }
}

impl Render for PaletteView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.select_initial_row(window, cx);
        let top = self.placement.top();
        let colors = commands::Colors {
            muted: cx.theme().muted_foreground,
            matched: crate::theme::palette_match_color(cx),
        };
        let list_height = list_height::in_window(window);
        let command = self.command(list_height, cx);
        let (list, preview) = match &self.content {
            OpenContent::Commands(commands) => (commands.list(command, colors), None),
            OpenContent::Files(files) => (
                files.list(command, colors),
                // 候補がないときは、前に選んでいた候補のプレビューを残さない
                files.has_candidates().then(|| {
                    let height =
                        files::preview_height(window.viewport_size().height, top, list_height);
                    files.render_preview(height, cx)
                }),
            ),
            // すべてを検索はプレビューを出さない（コマンドと混ざるので、行ごとに出たり消えたりして落ち着かない）
            OpenContent::Everywhere(everywhere) => (everywhere.list(command, colors), None),
            OpenContent::Themes(themes) => (themes.list(command, colors), None),
            OpenContent::Choices(choices) => (choices.list(command, colors), None),
            OpenContent::Ex(ex) => {
                // 打つたびに（描くたびに）入力欄の文字から候補を作り直す
                let query = self.state.read(cx).query(cx);
                (ex.list(command, &query, colors), None)
            }
        };
        let theme = cx.theme();
        // ファイルの検索は、一覧の下にプレビューを出す（検索欄はコマンドパレットと同じ位置）
        // 見出しの行（あれば）: 検索欄の上に、小さく薄い字で。一覧の高さは変えない
        let heading = self.heading.clone().map(|(left, right)| {
            h_flex()
                .id("palette-heading")
                .justify_between()
                .px_3()
                .py_1p5()
                .text_xs()
                .text_color(theme.muted_foreground)
                .border_b_1()
                .border_color(theme.border)
                .child(left)
                .child(right)
                .test_support()
        });
        let body = v_flex().children(heading).child(list).children(preview);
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
                    // 細い枠線を引く。影だけだと、後ろにある検索バーの帯がパレットの続きに見える
                    // （影は横にほとんど出ない）
                    .border_1()
                    .border_color(theme.border)
                    .shadow_lg()
                    .overflow_hidden()
                    // パレットの中を押しても閉じない
                    .on_any_mouse_down(|_, _, cx| cx.stop_propagation())
                    .on_key_down(cx.listener(Self::choose_on_enter_alias))
                    .child(body)
                    // 開く位置を、画面を出さないテストで確かめられるように
                    .test_support(),
            )
    }
}
