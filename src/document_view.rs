//! タブ 1 つ分の画面（エディタ・Vim・ステータスバー）。
//!
//! 状態機械は `zz-core` のもの（Vim は [`Vim`]、付帯情報は [`Document`]）。ここは
//! - キー（GPUI の `Keystroke`）を [`KeyInput`] に直して Vim に渡し、
//! - 返った依頼（[`Command`] / [`DocumentCommand`]）をエディタ部品（`EditorState`）に当てる解釈器。
//!
//! エディタ部品の外から足しているもの:
//! - Vim のキーの横取り: `intercept_keystrokes` で部品より先にキーを受け取る（日本語の変換中は横取りしない）。
//!   Insert モード以外ではフォーカスをエディタから外し、キーが IME に渡らないようにする
//! - CSV / TSV の列ごとの色: 部品のハイライトの差し込み口（`csv_highlight`）
//! - ブロックカーソル: 部品の範囲の装飾（塗りつぶし）と文字色の装飾を重ねる
//! - 不可視文字: スペースとタブは部品が描く。全角スペースと制御文字は範囲の装飾（枠）で示す。
//!   改行の記号はまだ描かない
//!
//! コマンドライン（`/` `?` `:`）はステータスバーの入力欄で入力する。

mod ai_bar;
mod annotations;
mod command_line;
mod ex_effects;
mod find_bar;
mod git_menu;
mod grid;
mod multi_cursor;
mod status_menus;
mod toggles;
mod transform;
#[cfg(test)]
#[cfg(target_os = "macos")]
mod ui_tests;

pub use grid::{
    CONTEXT as TABLE_CONTEXT, DeleteColumns, DeleteRows, FILTER_CONTEXT, FilterByCell, HideFilter,
    InsertColumnLeft, InsertColumnRight, InsertRowAbove, InsertRowBelow, ShowFilter, ToggleTable,
    sort_items,
};
pub use multi_cursor::SelectNextOccurrence;
pub use status_menus::FileAction;
pub use toggles::{ToggleInvisibles, ToggleLineNumbers, ToggleReadOnly, ToggleWrap};

use std::ops::Range;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use gpui_kit::base::input::{
    Copy, Cut, Paste, RangeDecoration, RangeDecorationCollection, RangeDecorationStyle, Redo,
    RopeExt as _, SelectAll, TextDecoration, TextDecorationCollection, Undo,
};
use gpui_kit::component::{
    ActiveTheme, h_flex,
    input::{Editor, EditorState, GutterStyle, InputEvent, TabSize},
    native_menu::NativeMenu,
    tooltip::Tooltip,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Action, AnyElement, App, AppContext as _, Bounds, Context, Entity, EventEmitter, FocusHandle,
    Focusable as _, FontWeight, HighlightStyle, Hsla, InteractiveElement as _, IntoElement,
    KeystrokeEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement,
    Render, SharedString, StatefulInteractiveElement as _, Styled, Subscription, Task, TextAlign,
    TextRun, Window, canvas, div, fill, font, px, relative, rgb, size,
};
use zz_core::app::ai::AiBar;
use zz_core::app::document::{
    Access, Changes, CloseCheck, Document, DocumentCommand, DocumentEvent, DocumentNotice,
    Location, Snapshot, Verdict,
};
use zz_core::app::find::{FindBar, FindEvent};
use zz_core::config::{AppConfig, ClipboardSync};
use zz_core::encoding::DecodedDocument;
use zz_core::layout::invisibles::{self, Invisible};
use zz_core::syntax::SyntaxLanguage;
use zz_core::text::TextSource as _;
use zz_core::vim::{
    Command, Event, Key, KeyInput, Millis, ModeKind, Modifier, Reaction, Settings, Toggle, View,
    Viewport, Vim, VimOption,
};

use crate::csv_highlight;
use crate::debug_log::debug_log;
use crate::file;
use crate::rope_text::RopeText;
use crate::workspace::{TogglePalette, ToggleVim};

pub use ai_bar::{CONTEXT as AI_BAR_CONTEXT, HideAi, ShowAi};
pub use command_line::{CONTEXT as COMMAND_LINE_CONTEXT, CancelCommandLine};
use find_bar::FindInputs;
pub use find_bar::{
    CONTEXT as FIND_BAR_CONTEXT, FindNext, FindPrevious, HideFind, ShowFind, ShowReplace,
    UseSelectionForFind,
};
use grid::Clip;

/// 不可視文字の枠を調べ直すまでの待ち時間（打ち続けている間は調べない）
const MARK_DELAY: Duration = Duration::from_millis(150);

/// ステータスバーに一時的に出す知らせ
struct Message {
    text: String,
    error: bool,
    /// 知らせた順の番号（消すタイマーが、あとから出た知らせを消さないように）
    serial: u64,
}

/// 知らせを出しておく時間（誤りは読む時間を長めに取る）
const MESSAGE_DURATION: std::time::Duration = std::time::Duration::from_secs(4);
const ERROR_DURATION: std::time::Duration = std::time::Duration::from_secs(8);

/// 画面の外（タブの並び）に知らせること
pub enum ViewEvent {
    /// `:q` などでタブを閉じたい
    CloseRequested,
    /// `:ls` `:bn` `:e` など、タブの並びへの頼み
    Tabs(zz_core::vim::TabRequest),
    /// `:` を押した。パレットに `:` 付きで候補を出してほしい（Vim が入れた最初の文字）
    ExPalette(String),
    /// 保存しておく中身が変わった（スクラッチパッド・セッションを書き出してほしい）
    PersistRequested,
}

/// Vim の `:` の入力をどこに出すか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ExUi {
    /// この画面に浮かせたバー（差分ビューアの中など、パレットのない所）
    Bar,
    /// タブの並びのパレット（`open` は出している間）
    Palette { open: bool },
}

/// ステータスバーを誰が描くか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StatusBar {
    /// この画面の下に自分で描く
    Own,
    /// 外側が描く（差分を左右に並べるとき、2 つの画面で 1 本にする）
    Hosted,
}

pub struct DocumentView {
    config: AppConfig,
    document: Document,
    state: Entity<EditorState>,
    vim: Vim,
    /// キーの時刻の起点（`jk` の待ち時間に使う）
    started: Instant,
    /// Vim のコマンドライン（`/` `?` `:`）の入力欄
    command_line: Entity<gpui_kit::component::input::InputState>,
    message: Option<Message>,
    /// Vim の `:` の入力をどこに出すか
    ex_ui: ExUi,
    /// 次の知らせの番号
    message_serial: u64,
    /// 知らせを消すタイマー（どの知らせのためのものか）
    message_timer: Option<(u64, Task<()>)>,
    /// Vim の依頼を当てたあとの選択範囲。これと違えば、Vim の外（マウスなど）で変わった
    expected_selection: Range<usize>,
    /// Vim の矩形選択で最後に選んだ行ごとの範囲（矩形選択のときだけ使う）
    block: Vec<Range<usize>>,
    /// 付帯情報に最後に知らせたカーソルの位置
    reported_cursor: usize,
    /// Insert モード以外のときのフォーカスの置き場所。
    ///
    /// 文字入力を受ける部品（エディタ）にフォーカスがないと、macOS も Linux（Wayland）も
    /// キーを IME に渡さない。Normal モードで日本語入力がオンのままでも、`j` などが
    /// 変換に取られずに届く。
    focus: FocusHandle,
    /// ブロックカーソルの背景（塗りつぶし）と文字色
    cursor_fill: RangeDecorationCollection,
    cursor_text: TextDecorationCollection,
    /// ブロックカーソルを最後に描いたモードと位置（同じなら描き直さない）
    cursor_drawn: Option<(ModeKind, usize)>,
    /// 部品が描かない不可視文字（全角スペース・制御文字）の枠
    invisible_marks: RangeDecorationCollection,
    /// 不可視文字を表示しているか（部品に最後に設定した値）
    invisibles_shown: bool,
    /// 不可視文字の枠を調べ直す処理（新しく始めたら古いものは捨てる）
    marking: Option<Task<()>>,
    /// エディタ部品のハイライトに設定している言語
    highlighted: SyntaxLanguage,
    /// 検索・置換バー
    find: FindBar,
    find_inputs: FindInputs,
    /// メニューのアクションをエディタに回している最中か（[`Self::forward`]）
    forwarding: bool,
    /// このタブの上でマウスのボタンを押している（ドラッグで選んでいるかもしれない）
    mouse_pressed: bool,
    /// 開いているファイルのアクセス権（スクラッチパッドや読めないときは `None`）
    file_mode: Option<zz_core::encoding::FileMode>,
    /// git で管理されているファイルなら、その情報（ステータスバーに出す）
    git: Option<zz_core::git::GitInfo>,
    /// git の情報を読んでいる途中（捨てると止まる）
    git_reading: Option<Task<()>>,
    /// AI に頼むバー
    ai: AiBar,
    ai_input: Entity<gpui_kit::component::input::TextareaState>,
    /// 書き換えの結果を見せる差分ビューア（見ているときだけ）
    ai_review: Option<Entity<crate::diff_rows::DiffRows>>,
    /// 動かしている AI のコマンド（捨てると止まる）
    ai_running: Option<Task<()>>,
    /// 生成してクリップボードにコピーした値（バーに出す）
    generated: Option<transform::Generated>,
    /// ステータスバーを自分では描かない（差分を左右に並べるとき、外側が 1 本だけ描く）
    status_bar: StatusBar,
    /// 差分の一覧を見せているときの、重ねて描く情報
    annotations: Option<annotations::Annotations>,
    /// 「次の同じ語を選ぶ」で足してきた範囲（テキストが変わったら捨てる）
    occurrences: Vec<Range<usize>>,
    /// CSV / TSV の表表示（表で見せている間だけ）
    grid: Option<grid::GridPane>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<ViewEvent> for DocumentView {}

impl DocumentView {
    /// 空のスクラッチパッド
    pub fn scratch(
        config: AppConfig,
        text: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::new(config, Document::scratch(), text, window, cx)
    }

    /// 保存しておいた付帯情報とテキストから戻す
    pub fn restored(
        config: AppConfig,
        document: Document,
        text: String,
        cursor: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut this = Self::new(config, document, text, window, cx);
        let cursor = floor_boundary(this.state.read(cx).text(), cursor);
        this.select(cursor..cursor, cx);
        this.expected_selection = cursor..cursor;
        this.reported_cursor = cursor;
        this.send(Event::SelectionChanged, window, cx);
        // 表で開いたなら、戻したカーソルのセルから始める
        this.grid_follow_editor(window, cx);
        this
    }

    /// 次に起動したときのために保存しておく中身（付帯情報・テキスト・カーソルの位置）。
    /// テキストはスクラッチパッドと保存していないファイルだけ
    pub fn saved_parts(&self, cx: &gpui_kit::App) -> (Snapshot, Option<String>, usize) {
        let snapshot = self.document.snapshot();
        let state = self.state.read(cx);
        let keep_text =
            snapshot.location == Location::Scratch || snapshot.changes == Changes::Unsaved;
        let text = keep_text.then(|| state.text().to_string());
        (snapshot, text, state.cursor())
    }

    /// 設定ファイルが変わった: 折り返し・行番号・タブ幅・Vim の設定を合わせる
    pub fn set_config(&mut self, config: AppConfig, window: &mut Window, cx: &mut Context<Self>) {
        self.vim.set_settings(vim_settings(&config));
        let tab = TabSize {
            tab_size: tab_size(&config),
            hard_tabs: false,
        };
        let vim_switched = self.config.vim.enabled != config.vim.enabled;
        self.config = config;
        if vim_switched {
            self.vim_switched(window, cx);
        }
        self.sync_grid_settings(cx);
        self.state
            .update(cx, |state, cx| state.set_tab_size(tab, cx));
        self.sync_view_options(window, cx);
        // 種類ごとの ON / OFF や色が変わったかもしれない
        self.mark_invisibles(cx);
        cx.notify();
    }

    /// Vim を ON / OFF にした。ON なら Normal モードから始め、フォーカスとカーソルの形を合わせる
    fn vim_switched(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.vim_enabled() {
            self.send(Event::Activated, window, cx);
        }
        self.cursor_drawn = None;
        self.sync_block_cursor(cx);
        if self.is_active(window, cx) {
            self.sync_focus(window, cx);
        }
    }

    /// このタブのどこかにフォーカスがあるか（選んでいるタブか）
    pub fn is_active(&self, window: &Window, cx: &gpui_kit::App) -> bool {
        self.focus.contains_focused(window, cx)
            || self.focus.is_focused(window)
            || self.state.read(cx).focus_handle(cx).is_focused(window)
    }

    /// 開いているファイル（スクラッチパッドなら `None`）
    pub fn path(&self) -> Option<&std::path::Path> {
        self.document.path()
    }

    /// ステータスバーに知らせを出す（設定ファイルの問題など）
    pub fn show_message(&mut self, text: impl Into<String>, error: bool, cx: &mut Context<Self>) {
        self.notify_message(text, error);
        cx.notify();
    }

    /// 読み込んだファイル
    pub fn file(
        config: AppConfig,
        path: PathBuf,
        loaded: DecodedDocument,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let document = Document::from_file(path, &loaded);
        Self::new(config, document, loaded.text, window, cx)
    }

    #[expect(
        clippy::too_many_lines,
        reason = "フィールドの初期値を並べているだけで、分けると読みにくくなる"
    )]
    fn new(
        config: AppConfig,
        document: Document,
        text: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let dark = cx.theme().mode.is_dark();
        let language_kind = document.language();
        let language = document.language().editor_language();
        let wrap = document.wraps(&config);
        let line_numbers = document.shows_line_numbers(&config);
        let tab_size = tab_size(&config);
        let state = cx.new(|cx| {
            let mut state = EditorState::new(window, cx)
                .language(language)
                .line_number(line_numbers)
                .tab_size(TabSize {
                    tab_size,
                    hard_tabs: false,
                })
                .soft_wrap(wrap)
                .default_value(text);
            if csv_highlight::delimiter_for(language).is_some() {
                let palette = config.theme.csv_palette.as_ref();
                state.set_highlighter_factory(csv_highlight::factory(dark, palette), cx);
            }
            state
        });
        // 不可視文字の枠を先に作り、ブロックカーソルの塗りつぶしをその上に重ねる
        let (invisible_marks, cursor_fill, cursor_text) = state.update(cx, |state, cx| {
            (
                state.create_range_decorations_collection(Vec::new(), cx),
                state.create_range_decorations_collection(Vec::new(), cx),
                state.create_decorations_collection(Vec::new(), cx),
            )
        });

        let (find_inputs, find_subscriptions) = FindInputs::new(window, cx);
        let (command_line, command_line_subscription) = command_line::create(window, cx);
        let (ai_input, ai_subscription) = ai_bar::create(window, cx);
        let weak = cx.entity().downgrade();
        let subscriptions = vec![
            cx.subscribe_in(&state, window, |this, _, event: &InputEvent, window, cx| {
                match event {
                    InputEvent::Change => this.text_changed(window, cx),
                    // Insert モード以外でエディタをクリックしてフォーカスが移ったら、取り戻す
                    InputEvent::Focus if !this.typing_directly() => {
                        this.sync_focus(window, cx);
                    }
                    _ => {}
                }
                cx.notify();
            }),
            // 部品の状態が変わったら、Vim の外で選択が変わっていないかを見て、ブロックカーソルを描き直す
            cx.observe_in(&state, window, |this, _, window, cx| {
                this.editor_changed(window, cx);
            }),
            // 部品より先にキーを受け取る。ここで止めたキーは部品に届かず、文字も入らない
            cx.intercept_keystrokes(move |event, window, cx| {
                let Some(this) = weak.upgrade() else { return };
                let handled = this.update(cx, |this, cx| this.handle_key(event, window, cx));
                if handled {
                    cx.stop_propagation();
                }
            }),
        ];
        let subscriptions = subscriptions
            .into_iter()
            .chain(find_subscriptions)
            .chain([command_line_subscription, ai_subscription])
            .collect();
        let settings = vim_settings(&config);
        let mut this = Self {
            config,
            document,
            state,
            vim: Vim::new(settings),
            started: Instant::now(),
            command_line,
            message: None,
            ex_ui: ExUi::Bar,
            message_serial: 0,
            message_timer: None,
            expected_selection: 0..0,
            block: Vec::new(),
            reported_cursor: 0,
            focus: cx.focus_handle(),
            cursor_fill,
            cursor_text,
            cursor_drawn: None,
            invisible_marks,
            invisibles_shown: false,
            marking: None,
            highlighted: language_kind,
            find: FindBar::new(),
            find_inputs,
            forwarding: false,
            mouse_pressed: false,
            file_mode: None,
            git: None,
            git_reading: None,
            ai: AiBar::new(),
            ai_input,
            ai_review: None,
            ai_running: None,
            generated: None,
            status_bar: StatusBar::Own,
            annotations: None,
            occurrences: Vec::new(),
            grid: None,
            _subscriptions: subscriptions,
        };
        this.start(window, cx);
        this
    }

    /// テキストが変わった
    fn text_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.grid_text_changed(window, cx);
        self.occurrences.clear();
        self.send_document(DocumentEvent::TextChanged, window, cx);
        self.send_find(FindEvent::TextChanged, window, cx);
        if self.invisibles_shown {
            self.mark_invisibles(cx);
        }
    }

    /// エディタ部品の状態が変わった（選択・スクロール・テキスト）
    fn editor_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.check_selection(window, cx);
        self.sync_block_cursor(cx);
        // 行末のブロックカーソルは部品の配置から描くので、スクロールなどでも描き直す
        if self.vim.mode() == ModeKind::Normal || self.invisibles_shown || self.is_listing() {
            cx.notify();
        }
    }

    fn vim_enabled(&self) -> bool {
        self.config.vim.enabled
    }

    /// ステータスバーに出すモード（表表示なら表のモード。コマンドラインを開いている間はどちらでも COMMAND）
    fn shown_mode(&self) -> ModeKind {
        match (&self.grid, self.vim.mode()) {
            (Some(pane), mode) if mode != ModeKind::Command => pane.mode(),
            (_, mode) => mode,
        }
    }

    /// Vim を通さずに部品へ直接打つか（Vim OFF か Insert モード）。このときフォーカスはエディタに置く
    fn typing_directly(&self) -> bool {
        !self.vim_enabled() || self.vim.mode() == ModeKind::Insert
    }

    /// 作った直後: Vim と付帯情報に知らせ、表示の設定とアクセス権を合わせる
    fn start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // 部品は自分にフォーカスがあるときしか選択を描かない。Insert 以外ではフォーカスを
        // `self.focus` に置くので、そこにフォーカスがあるときも選択（Visual・マウス）を描かせる
        let focus = self.focus.clone();
        self.state
            .update(cx, |state, cx| state.set_selection_focus(Some(focus), cx));
        self.send(Event::Activated, window, cx);
        self.send_document(DocumentEvent::CursorMoved(0), window, cx);
        self.sync_view_options(window, cx);
        self.refresh_file_mode();
        self.refresh_git(cx);
    }

    /// タブやウインドウのタイトル
    pub fn title(&self, cx: &gpui_kit::App) -> String {
        self.document.title(&RopeText(self.state.read(cx).text()))
    }

    /// タブを閉じる前に確かめるか
    pub fn close_check(&self, cx: &gpui_kit::App) -> CloseCheck {
        self.document
            .close_check(&RopeText(self.state.read(cx).text()))
    }

    /// このタブを選んだ: モードに合わせてフォーカスを置く
    pub fn activate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sync_focus(window, cx);
        self.returned(window, cx);
    }

    /// タブやウインドウに戻ってきた。ほかのところでコミット・コピーしたかもしれないので読み直す
    pub fn returned(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.refresh_git(cx);
        self.read_clipboard(window, cx);
    }

    /// 今の処理（コピーなど）が終わってからクリップボードを読む
    fn read_clipboard_later(window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.entity().downgrade();
        window.defer(cx, move |window, cx| {
            let _ = this.update(cx, |this, cx| this.read_clipboard(window, cx));
        });
    }

    /// OS のクリップボードを読んで Vim に知らせる（ほかでコピーしたものを `p` で貼れるように）。
    /// キーのたびには読まない（Linux ではほかのアプリとのやり取りになる）。ウインドウやタブに戻ったとき・
    /// このタブでコピーしたとき・マウスでボタンを押したあとに読む
    fn read_clipboard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.vim_enabled() || self.config.vim.clipboard == ClipboardSync::Never {
            return;
        }
        let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) else {
            return;
        };
        let text = text.replace("\r\n", "\n");
        self.send(Event::ClipboardRead(&text), window, cx);
    }

    fn now(&self) -> Millis {
        Millis(u64::try_from(self.started.elapsed().as_millis()).unwrap_or(u64::MAX))
    }

    fn notify_message(&mut self, text: impl Into<String>, error: bool) {
        self.message_serial += 1;
        self.message = Some(Message {
            text: text.into(),
            error,
            serial: self.message_serial,
        });
    }

    /// 出ている知らせを、しばらくしたら消す（知らせを出す箇所が多いので、描くときにタイマーを仕掛ける）
    fn schedule_message_clear(&mut self, cx: &mut Context<Self>) {
        let Some(message) = &self.message else {
            self.message_timer = None;
            return;
        };
        let serial = message.serial;
        if self
            .message_timer
            .as_ref()
            .is_some_and(|(s, _)| *s == serial)
        {
            return;
        }
        let duration = if message.error {
            ERROR_DURATION
        } else {
            MESSAGE_DURATION
        };
        let task = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(duration).await;
            let _ = this.update(cx, |this, cx| {
                if this.message.as_ref().is_some_and(|m| m.serial == serial) {
                    this.message = None;
                    cx.notify();
                }
            });
        });
        self.message_timer = Some((serial, task));
    }

    /// Vim に起きたことを渡し、返った依頼を当てる。Vim が受け取らなかったら false。
    fn send(&mut self, event: Event<'_>, window: &mut Window, cx: &mut Context<Self>) -> bool {
        // 読み取り専用なら、止めたときに戻せるように操作の前の Vim を取っておく
        let before = (self.document.access() == Access::ReadOnly).then(|| self.vim.clone());
        let reaction = {
            let state = self.state.read(cx);
            let view = View {
                text: &RopeText(state.text()),
                selection: state.selected_range(),
                viewport: viewport(state),
            };
            let mode = self.vim.mode();
            let reaction = self.vim.handle(event, &view);
            debug_log!(
                "vim {event:?} {mode:?} -> {:?} {reaction:?}",
                self.vim.mode()
            );
            reaction
        };
        let Reaction::Handled(commands) = reaction else {
            return false;
        };
        if let Some(before) = before {
            let verdict = self
                .document
                .judge_vim(&commands, before.mode(), self.vim.mode());
            if verdict == Verdict::Block {
                self.vim = before;
                self.notify_message(DocumentNotice::EditBlocked.to_string(), true);
                cx.notify();
                return true;
            }
        }
        for command in commands {
            self.apply(command, window, cx);
        }
        self.expected_selection = self.state.read(cx).selected_range();
        self.sync_focus(window, cx);
        self.sync_block_cursor(cx);
        cx.notify();
        true
    }

    /// Vim の依頼を 1 つ当てる（effects as data の解釈器）
    fn apply(&mut self, command: Command, window: &mut Window, cx: &mut Context<Self>) {
        match command {
            Command::MoveCursor(offset) => self.select(offset..offset, cx),
            Command::Select(range) => self.select(range, cx),
            // 部品から複数の選択は読み出せないので、生成・変換のために覚えておく
            Command::SelectBlock(ranges) => {
                self.block.clone_from(&ranges);
                self.select_block(ranges, cx);
            }
            Command::Replace { range, text } => self.replace(range, &text, window, cx),
            Command::Undo => self.dispatch_to_editor(&Undo, window, cx),
            Command::Redo => self.dispatch_to_editor(&Redo, window, cx),
            Command::OpenCommandLine(prompt) => {
                self.fill_command_line(window, cx);
                if prompt == zz_core::vim::Prompt::Ex && self.ex_ui != ExUi::Bar {
                    self.ex_ui = ExUi::Palette { open: true };
                    let text = self
                        .vim
                        .command_line()
                        .map_or_else(String::new, |(_, text)| text.to_string());
                    cx.emit(ViewEvent::ExPalette(text));
                }
            }
            Command::Notify(notice) => self.notify_message(notice.to_string(), notice.is_error()),
            Command::CopyToClipboard(text) => {
                cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(text));
            }
            Command::Write => self.save(window, cx),
            Command::Close => cx.emit(ViewEvent::CloseRequested),
            Command::Tabs(request) => cx.emit(ViewEvent::Tabs(request)),
            // 表示のスクロールは、部品がカーソルを見える位置に保つのに任せる
            Command::ScrollLines(lines) => self.scroll_lines(lines, cx),
            Command::SetOption(option, toggle) => {
                self.send_document(DocumentEvent::SetOption(option, toggle), window, cx);
            }
            Command::SetTabWidth(width) => self.set_tab_width(width, cx),
            Command::SaveAs(name) => self.save_as_name(&name, window, cx),
            Command::Revert => self.revert(window, cx),
            Command::ShowDirectory => self.show_directory(),
            Command::Insert {
                source,
                at,
                newline_before,
            } => self.insert_from(source, at, newline_before, window, cx),
            Command::RunShell(command) => self.run_shell(command, window, cx),
            Command::Filter { range, command } => self.filter(range, command, window, cx),
            Command::Normal { lines, keys } => self.run_normal(lines, &keys, window, cx),
        }
    }

    fn replace(
        &self,
        range: Range<usize>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.state.update(cx, |state, cx| {
            let len = state.text().len();
            let range = range.start.min(len)..range.end.min(len);
            state.set_selected_range(range, cx);
            state.replace(text.to_string(), window, cx);
        });
    }

    /// 矩形選択: 行ごとの範囲をすべて選ぶ（部品の複数の選択）。最初の範囲を選び直してから足す
    fn select_block(&self, ranges: Vec<Range<usize>>, cx: &mut Context<Self>) {
        let mut ranges = ranges.into_iter();
        let Some(first) = ranges.next() else {
            return;
        };
        self.state.update(cx, |state, cx| {
            state.set_selected_range(first, cx);
            for range in ranges {
                state.add_selection(range, cx);
            }
        });
    }

    /// 表示を行単位でスクロールする（正なら下へ）
    fn scroll_lines(&self, lines: isize, cx: &mut Context<Self>) {
        self.state.update(cx, |state, cx| {
            let Some(line_height) = state.line_height() else {
                return;
            };
            let mut offset = state.scroll_offset();
            // 行数は画面に収まる程度なので f32 で足りる
            #[expect(clippy::cast_precision_loss, reason = "スクロールする行数は小さい")]
            let delta = line_height * lines as f32;
            offset.y -= delta;
            state.set_scroll_offset(offset, cx);
        });
    }

    fn select(&self, range: Range<usize>, cx: &mut Context<Self>) {
        // set_cursor_position はエディタにフォーカスを移すので使わない
        self.state
            .update(cx, |state, cx| state.set_selected_range(range, cx));
    }

    /// 付帯情報の状態機械に起きたことを渡し、返った依頼を当てる
    pub fn send_document(
        &mut self,
        event: DocumentEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        for command in self.document.handle(event, &self.config) {
            match command {
                DocumentCommand::Replace { range, text } => self.replace(range, &text, window, cx),
                DocumentCommand::MoveCursor(offset) => self.select(offset..offset, cx),
                // ハイライトは部品がやり直す。自動保存はまだない
                DocumentCommand::Highlight => self.sync_language(cx),
                DocumentCommand::Persist => cx.emit(ViewEvent::PersistRequested),
                DocumentCommand::Notify(notice) => {
                    self.notify_message(notice.to_string(), notice == DocumentNotice::EditBlocked);
                }
            }
        }
        self.sync_view_options(window, cx);
        cx.notify();
    }

    /// エディタ部品のハイライトの言語を付帯情報に合わせる（名前を付けて保存したときなど）。
    ///
    /// CSV / TSV にしたときは列の色分けを差し込む。部品の Tree-sitter のハイライトは外から作り直せないので、
    /// CSV / TSV から別の言語にしたときは色が付かない（開き直すと付く）
    fn sync_language(&mut self, cx: &mut Context<Self>) {
        let language = self.document.language();
        if language == self.highlighted {
            return;
        }
        self.highlighted = language;
        let name = language.editor_language();
        let dark = cx.theme().mode.is_dark();
        let palette = self.config.theme.csv_palette.as_ref();
        self.state.update(cx, |state, cx| {
            if csv_highlight::delimiter_for(name).is_some() {
                state.set_highlighter_factory(csv_highlight::factory(dark, palette), cx);
            }
            state.set_highlighter(name, cx);
        });
    }

    /// 折り返し・行番号・不可視文字を付帯情報に合わせる
    fn sync_view_options(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let wrap = self.document.wraps(&self.config);
        // 差分の一覧では行番号を自分で描くので、部品の行番号は出さない
        let line_numbers = !self.is_listing() && self.document.shows_line_numbers(&self.config);
        let invisibles = self.document.shows_invisibles(&self.config);
        let kinds = &self.config.invisibles;
        // 部品はスペースとタブを一緒に描く（片方だけは選べない）
        let whitespaces = invisibles && (kinds.space || kinds.tab);
        self.state.update(cx, |state, cx| {
            state.set_soft_wrap(wrap, window, cx);
            state.set_line_number(line_numbers, window, cx);
            state.set_show_whitespaces(whitespaces, window, cx);
        });
        if invisibles != self.invisibles_shown {
            self.invisibles_shown = invisibles;
            self.mark_invisibles(cx);
        }
        self.sync_table(window, cx);
    }

    /// 部品が描かない不可視文字（全角スペース・制御文字）を枠で囲む。
    /// テキストを変えるたびに全体を調べ直すので、少し待ってから裏で調べる
    fn mark_invisibles(&mut self, cx: &mut Context<Self>) {
        if !self.invisibles_shown {
            self.marking = None;
            self.invisible_marks.set(Vec::new(), cx);
            return;
        }
        let config = self.config.invisibles.clone();
        let color = config.color.map_or_else(
            || cx.theme().muted_foreground,
            |color| Hsla::from(rgb(color.to_u32())),
        );
        let state = self.state.clone();
        self.marking = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(MARK_DELAY).await;
            let text = cx.update(|cx| state.read(cx).text().to_string());
            let ranges = cx
                .background_executor()
                .spawn(async move {
                    invisibles::ranges(&text, &config)
                        .filter(|(_, kind)| {
                            matches!(kind, Invisible::FullWidthSpace | Invisible::Control(_))
                        })
                        .map(|(range, _)| range)
                        .collect::<Vec<_>>()
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                let decorations = ranges
                    .into_iter()
                    .map(|range| {
                        RangeDecoration::new(range)
                            .with_style(RangeDecorationStyle::Frame)
                            .with_color(color)
                    })
                    .collect();
                this.invisible_marks.set(decorations, cx);
            });
        }));
    }

    /// 今の文字コード・改行コードで保存する。スクラッチパッドなら保存先を尋ねる
    pub fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.document.path().map(std::path::Path::to_path_buf) {
            Some(path) => self.write_to(path, window, cx),
            None => self.save_as(window, cx),
        }
    }

    /// 保存先を尋ねて保存する
    pub fn save_as(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let directory = self
            .document
            .path()
            .and_then(std::path::Path::parent)
            .map(std::path::Path::to_path_buf)
            .or_else(|| std::env::var_os("HOME").map(PathBuf::from))
            .unwrap_or_else(|| PathBuf::from("/"));
        let suggested = match self.document.path().and_then(std::path::Path::file_name) {
            Some(name) => name.to_string_lossy().into_owned(),
            None => format!("{}.txt", self.title(cx)),
        };
        let answer = cx.prompt_for_new_path(&directory, Some(&suggested));
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(path))) = answer.await else {
                return;
            };
            let _ = this.update_in(cx, |this, window, cx| this.write_to(path, window, cx));
        })
        .detach();
    }

    fn write_to(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let encoding = self.document.encoding();
        let line_ending = self.document.line_ending();
        let text = self.state.read(cx).text().to_string();
        match file::save(&path, &text, encoding, line_ending) {
            Ok(()) => {
                self.notify_message(format!("{} を保存しました", path.display()), false);
                self.send_document(
                    DocumentEvent::Saved {
                        path,
                        encoding,
                        line_ending,
                    },
                    window,
                    cx,
                );
                self.refresh_file_mode();
                self.refresh_git(cx);
            }
            Err(error) => self.notify_message(format!("保存できません: {error}"), true),
        }
    }

    /// Vim の外（マウスなど）で選択が変わったら Vim に知らせる
    fn check_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // ドラッグの途中では Vim に伝えない（選択を置き直すとドラッグの向きが狂う）。離したときにまとめて見る
        if self.mouse_pressed {
            return;
        }
        let (selection, cursor) = {
            let state = self.state.read(cx);
            (state.selected_range(), state.cursor())
        };
        if cursor != self.reported_cursor {
            self.reported_cursor = cursor;
            self.send_document(DocumentEvent::CursorMoved(cursor), window, cx);
        }
        if selection == self.expected_selection {
            return;
        }
        debug_log!(
            "selection changed outside Vim: {:?} -> {selection:?}",
            self.expected_selection
        );
        self.expected_selection = selection;
        self.send_find(FindEvent::SelectionChanged, window, cx);
        // 表表示では、エディタの選択は表のカーソルを写したものなので Vim には渡さない
        if self.shows_table() || self.typing_directly() || self.vim.mode() == ModeKind::Command {
            return;
        }
        self.send(Event::SelectionChanged, window, cx);
    }

    /// キーを処理する。処理した（部品に渡さない）なら true。
    fn handle_key(
        &mut self,
        event: &KeystrokeEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.shows_table() {
            return self.grid_key(event, window, cx);
        }
        let state = self.state.read(cx);
        // エディタもフォーカスの置き場所もフォーカスがない（ほかのタブや入力欄にある）とき、
        // 日本語の変換中は横取りしない
        let focused = state.focus_handle(cx).is_focused(window) || self.focus.is_focused(window);
        debug_log!(
            "key {:?} editor={} view={} composing={} vim={}",
            event.keystroke,
            state.focus_handle(cx).is_focused(window),
            self.focus.is_focused(window),
            state.is_composing(),
            self.vim_enabled()
        );
        if !focused || state.is_composing() {
            return false;
        }
        if !self.vim_enabled() {
            // 普通のエディタとして: Esc で選択を外す（部品は Esc で何もしない）
            let keystroke = &event.keystroke;
            let selection = state.selected_range();
            if keystroke.key == "escape" && !keystroke.modifiers.modified() && !selection.is_empty()
            {
                let cursor = state.cursor();
                self.select(cursor..cursor, cx);
                return true;
            }
            return false;
        }
        let keystroke = &event.keystroke;
        let modifiers = keystroke.modifiers;
        // Insert モード以外ではエディタにフォーカスがなく、部品のショートカットが効かないので、
        // 元に戻す / やり直すだけ部品に送る
        if modifiers.platform && self.vim.mode() != ModeKind::Insert && keystroke.key == "z" {
            if self.document.access() == Access::ReadOnly {
                self.notify_message(DocumentNotice::EditBlocked.to_string(), true);
                return true;
            }
            let action: &dyn Action = if modifiers.shift { &Redo } else { &Undo };
            self.dispatch_to_editor(action, window, cx);
            return true;
        }
        let Some(input) = key_input(keystroke, self.now()) else {
            return false;
        };
        self.message = None;
        self.send(Event::Key(input), window, cx)
    }

    /// Insert モードではエディタに、コマンドラインを開いていればその入力欄に、
    /// それ以外ではフォーカスの置き場所にフォーカスを置く
    fn sync_focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        let handle = match (self.grid_focus(cx), self.vim.mode()) {
            // 表表示: 書いているセルの入力欄か、フォーカスの置き場所
            (Some(handle), _) => handle,
            _ if self.typing_directly() => self.state.read(cx).focus_handle(cx),
            // `:` をパレットに出している間は、フォーカスはパレットに任せる
            (None, ModeKind::Command) if self.ex_ui == (ExUi::Palette { open: true }) => return,
            (None, ModeKind::Command) => self.command_line.read(cx).focus_handle(cx),
            _ => self.focus.clone(),
        };
        // 部品はフォーカスを失うとドラッグを打ち切る。マウスのボタンを押している間は部品に置いたままにして、
        // 離したとき（`mouse_released`）に置き直す
        if self.mouse_pressed && self.state.read(cx).focus_handle(cx).is_focused(window) {
            return;
        }
        if !handle.is_focused(window) {
            debug_log!("focus -> {:?} (mode {:?})", handle, self.vim.mode());
            window.focus(&handle, cx);
        }
    }

    /// マウスのボタンを押した。本文の 4 回続けてのクリックは、すべてを選ぶ
    /// （部品は 2 回で語、3 回以上で行を選ぶ。4 回目は部品が行を選んだあとに選び直す）
    fn mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.mouse_pressed = true;
        // 表表示では、本文は表の下に隠れている
        let on_text =
            !self.shows_table() && self.state.read(cx).input_bounds().contains(&event.position);
        if event.button == MouseButton::Left && event.click_count >= 4 && on_text {
            let handle = self.state.read(cx).focus_handle(cx);
            window.defer(cx, move |window, cx| {
                handle.dispatch_action(&SelectAll, window, cx);
            });
        }
    }

    /// マウスのボタンを離した: ドラッグの間ためていた選択の変化を Vim に伝え、フォーカスを置き直す
    fn mouse_released(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.mouse_pressed {
            return;
        }
        self.mouse_pressed = false;
        self.grid_released();
        debug_log!("mouse released");
        self.check_selection(window, cx);
        // バーのコピーのボタンなどを押したかもしれない
        self.read_clipboard(window, cx);
        // 検索バーなど、ほかの入力欄を押したときはフォーカスを動かさない
        if self.state.read(cx).focus_handle(cx).is_focused(window) {
            self.sync_focus(window, cx);
        }
        self.sync_block_cursor(cx);
        cx.notify();
    }

    /// テキストを変えるアクションをエディタに回す（読み取り専用なら止める）
    fn forward_edit(&mut self, action: &dyn Action, window: &mut Window, cx: &mut Context<Self>) {
        if self.document.access() == Access::ReadOnly {
            self.notify_message(DocumentNotice::EditBlocked.to_string(), true);
            cx.notify();
            return;
        }
        self.forward(action, window, cx);
    }

    /// メニューから来たアクションをエディタに回す。
    ///
    /// エディタが処理せずに親へ流すと（選択のないコピーなど）ここに戻ってくるので、
    /// 回している間は受け流す。今の画面を処理している最中に送ると同じ画面に戻って来られないので、後回しにする
    fn forward(&mut self, action: &dyn Action, window: &mut Window, cx: &mut Context<Self>) {
        if self.forwarding {
            return;
        }
        self.forwarding = true;
        let action = action.boxed_clone();
        let handle = self.state.read(cx).focus_handle(cx);
        let this = cx.entity().downgrade();
        window.defer(cx, move |window, cx| {
            handle.dispatch_action(&*action, window, cx);
            let _ = this.update(cx, |this, _| this.forwarding = false);
        });
    }

    /// エディタの部品にアクションを送る（フォーカスがなくても届く）
    fn dispatch_to_editor(&self, action: &dyn Action, window: &mut Window, cx: &mut Context<Self>) {
        let handle = self.state.read(cx).focus_handle(cx);
        handle.dispatch_action(action, window, cx);
    }

    /// Normal モードではカーソルの下の 1 文字を反転して見せる（ブロックカーソル）。
    ///
    /// 部品のカーソルは幅 1px の縦線で固定なので、範囲の装飾で背景を塗り、
    /// 文字色をエディタの背景色にして重ねる。行末（改行の上）には描かない。
    fn sync_block_cursor(&mut self, cx: &mut Context<Self>) {
        // Vim OFF のときは Insert と同じく部品の縦線のカーソルだけ
        let mode = if self.vim_enabled() {
            self.vim.mode()
        } else {
            ModeKind::Insert
        };
        let (offset, range) = {
            let offset = self.shown_cursor(cx);
            let text = self.state.read(cx).text();
            let row = text.offset_to_point(offset).row;
            let on_char = offset < text.line_end_offset(row);
            (offset, on_char.then(|| offset..next_char(text, offset)))
        };
        if self.cursor_drawn == Some((mode, offset)) {
            return;
        }
        self.cursor_drawn = Some((mode, offset));

        let (fill, text) = match (mode, range) {
            (ModeKind::Normal, Some(range)) => {
                let theme = cx.theme();
                (
                    vec![
                        RangeDecoration::new(range.clone())
                            .with_style(RangeDecorationStyle::Fill)
                            .with_color(theme.caret),
                    ],
                    vec![TextDecoration::new(
                        range,
                        HighlightStyle {
                            color: Some(theme.background),
                            ..HighlightStyle::default()
                        },
                    )],
                )
            }
            _ => (Vec::new(), Vec::new()),
        };
        self.cursor_fill.set(fill, cx);
        self.cursor_text.set(text, cx);
    }

    /// ブロックカーソルを描く位置。
    ///
    /// Normal モードで行末より右を押すと、部品はカーソルを行末（改行の上）に置き、Vim はボタンを離したときに
    /// 行の最後の文字へ戻す。押している間も行末に描くと一瞬ずれて見えるので、離したときの位置に先に描く
    fn shown_cursor(&self, cx: &gpui_kit::App) -> usize {
        let state = self.state.read(cx);
        let offset = state.cursor();
        let clicking = self.mouse_pressed
            && self.vim_enabled()
            && self.vim.mode() == ModeKind::Normal
            && state.selected_range().is_empty();
        if !clicking {
            return offset;
        }
        let text = state.text();
        let row = text.offset_to_point(offset).row;
        if offset > text.line_start_offset(row) && offset >= text.line_end_offset(row) {
            previous_char(text, offset)
        } else {
            offset
        }
    }

    /// Normal モードで、カーソルが行末（空行）にあるときのブロックカーソル。
    ///
    /// 部品の範囲の装飾は文字の上にしか描けないので、行末では部品が描いた位置（`range_to_bounds`）に
    /// 1 文字分の四角を重ねる。部品の配置が決まった後に読むよう、エディタの後ろの `canvas` で描く
    fn render_line_end_cursor(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.vim_enabled() || self.vim.mode() != ModeKind::Normal {
            return None;
        }
        let offset = {
            let offset = self.shown_cursor(cx);
            let text = self.state.read(cx).text();
            let row = text.offset_to_point(offset).row;
            (offset >= text.line_end_offset(row)).then_some(offset)?
        };
        let theme = cx.theme();
        let color = theme.caret;
        let font_size = theme.mono_font_size;
        let run = TextRun {
            len: 1,
            font: font(theme.mono_font_family.clone()),
            color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let width = window
            .text_system()
            .shape_line(SharedString::new_static(" "), font_size, &[run], None)
            .width;
        let state = self.state.clone();
        Some(
            canvas(
                move |_, _, cx| {
                    let state = state.read(cx);
                    let caret = state.range_to_bounds(&(offset..offset))?;
                    Some((caret, state.input_bounds()))
                },
                move |_, bounds, window, _| {
                    let Some((caret, input)) = bounds else {
                        return;
                    };
                    let block = Bounds::new(caret.origin, size(width, caret.size.height));
                    if input.contains(&block.origin) {
                        window.paint_quad(fill(block, color));
                    }
                },
            )
            .absolute()
            .size_0()
            .into_any_element(),
        )
    }

    /// 不可視文字を出しているときの、改行の記号。
    ///
    /// 部品が描くのはスペースとタブだけで、行末の後ろには装飾も置けない。行末のブロックカーソルと同じく、
    /// 部品が配置した行末の位置（`range_to_bounds`）を読んで、見えている行の行末に記号を重ねる
    fn render_newline_marks(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let config = &self.config.invisibles;
        if !self.invisibles_shown || !config.newline {
            return None;
        }
        let theme = cx.theme();
        let color = config.color.map_or_else(
            || theme.muted_foreground.opacity(0.6),
            |color| Hsla::from(rgb(color.to_u32())),
        );
        let run = TextRun {
            len: NEWLINE_MARK.len(),
            font: font(theme.mono_font_family.clone()),
            color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let mark = window.text_system().shape_line(
            SharedString::new_static(NEWLINE_MARK),
            theme.mono_font_size,
            &[run],
            None,
        );
        let state = self.state.clone();
        Some(
            canvas(
                move |_, _, cx| {
                    let state = state.read(cx);
                    let text = state.text();
                    let rows = state.visible_row_range()?;
                    // 改行で終わる行だけ（最後の行の後ろには改行がない）
                    let ends: Vec<_> = rows
                        .map(|row| text.line_end_offset(row))
                        .filter(|end| *end < text.len())
                        .filter_map(|end| state.range_to_bounds(&(end..end)))
                        .collect();
                    Some((ends, state.input_bounds()))
                },
                move |_, marks, window, cx| {
                    let Some((ends, input)) = marks else {
                        return;
                    };
                    for end in ends {
                        if input.contains(&end.origin) {
                            let _ = mark.paint(
                                end.origin,
                                end.size.height,
                                TextAlign::Left,
                                None,
                                window,
                                cx,
                            );
                        }
                    }
                },
            )
            .absolute()
            .size_0()
            .into_any_element(),
        )
    }

    /// モード表示の右に出す文字（打ちかけのキーと知らせ）
    fn status(&self) -> String {
        let pending = match &self.grid {
            _ if !self.vim_enabled() => String::new(),
            Some(pane) => pane.pending_keys(),
            None => self.vim.pending_keys(),
        };
        match &self.message {
            Some(message) if pending.is_empty() => message.text.clone(),
            Some(message) => format!("{pending}  {}", message.text),
            None => pending,
        }
    }

    /// ステータスバー左のモード表示。押すと Vim を ON / OFF にする
    fn render_mode_badge(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let (label, color) = if self.vim_enabled() {
            let mode = self.shown_mode();
            let color = self
                .config
                .vim
                .mode_color(mode)
                .map(|color| Hsla::from(rgb(color.to_u32())));
            (mode.display_name(), color)
        } else {
            ("VIM OFF", None)
        };
        // ステータスバーの左下の角を、高さいっぱいにモードの色で塗る（ボタンの形にはしない）
        let badge = div()
            .id("mode")
            .h_full()
            .px_3()
            .flex()
            .items_center()
            .font_weight(FontWeight::MEDIUM)
            .cursor_pointer()
            .tooltip(|window, cx| Tooltip::new("Vim の ON / OFF を切り替え").build(window, cx))
            .on_click(|_, window, cx| window.dispatch_action(Box::new(ToggleVim), cx))
            .child(label);
        match color {
            Some(color) => badge.bg(color).text_color(gpui_kit::white()),
            None => badge.text_color(theme.muted_foreground),
        }
    }
}

/// 改行の記号
const NEWLINE_MARK: &str = "↵";

/// 部品に見えている行を Vim に渡す形にする（まだ描いていなければ既定の値）
fn viewport(state: &EditorState) -> Viewport {
    match state.visible_row_range() {
        Some(rows) if !rows.is_empty() => Viewport {
            page_lines: rows.len(),
            visible_lines: Some(rows.start..=rows.end - 1),
        },
        _ => Viewport::default(),
    }
}

fn tab_size(config: &AppConfig) -> usize {
    usize::try_from(config.editor.tab_width).unwrap_or(4)
}

fn vim_settings(config: &AppConfig) -> Settings {
    Settings {
        escape_sequences: config.vim.escape_sequences.clone(),
        escape_timeout_ms: u64::from(config.vim.escape_timeout_ms),
        shift_width: tab_size(config),
        clipboard: config.vim.clipboard,
    }
}

/// GPUI のキーを Vim のキーに直す。Vim に渡さないキー（Alt 付き・ファンクションキーなど）は `None`。
fn key_input(keystroke: &gpui_kit::Keystroke, at: Millis) -> Option<KeyInput> {
    let modifiers = keystroke.modifiers;
    if modifiers.alt || modifiers.function {
        return None;
    }
    let arrow = matches!(keystroke.key.as_str(), "left" | "right" | "up" | "down");
    let modifier = if modifiers.platform {
        Modifier::Platform
    } else if modifiers.control {
        Modifier::Control
    } else if modifiers.shift && arrow {
        Modifier::Shift
    } else {
        Modifier::None
    };
    // PageDown / PageUp は Vim の Ctrl-f / Ctrl-b（1 画面）として扱う。
    // Ctrl の一部を別のキーに割り当て直している環境では、Ctrl-f / Ctrl-b が届かないため
    let page = match keystroke.key.as_str() {
        "pagedown" => Some('f'),
        "pageup" => Some('b'),
        _ => None,
    };
    if let (Some(ch), false) = (page, modifiers.modified()) {
        return Some(KeyInput {
            key: Key::Char(ch),
            modifier: Modifier::Control,
            at,
        });
    }
    let key = match keystroke.key.as_str() {
        "escape" => Key::Escape,
        "enter" => Key::Enter,
        "backspace" => Key::Backspace,
        "left" => Key::Left,
        "right" => Key::Right,
        "up" => Key::Up,
        "down" => Key::Down,
        key => {
            // Ctrl 付きは修飾なしの文字（Ctrl-r なら r）、それ以外は Shift を反映した文字
            let text = if modifier == Modifier::None {
                keystroke.key_char.as_deref()?
            } else {
                key
            };
            let mut chars = text.chars();
            match (chars.next(), chars.next()) {
                (Some(ch), None) => Key::Char(ch),
                _ => return None,
            }
        }
    };
    Some(KeyInput { key, modifier, at })
}

/// `offset` 以下で一番近い文字の境界（テキストの外なら末尾）
fn floor_boundary(text: &gpui_kit::base::input::Rope, offset: usize) -> usize {
    let source = RopeText(text);
    let offset = offset.min(source.len());
    let line = source.line_of(offset);
    let start = source.line_start(line);
    let content = source.line(line);
    let mut column = (offset - start).min(content.len());
    while !content.is_char_boundary(column) {
        column -= 1;
    }
    start + column
}

/// `offset` の前の文字の先頭（先頭なら `offset` のまま）
fn previous_char(text: &gpui_kit::base::input::Rope, offset: usize) -> usize {
    (1..=4)
        .filter_map(|back| offset.checked_sub(back))
        .find(|&start| {
            text.char_at(start)
                .is_some_and(|ch| start + ch.len_utf8() == offset)
        })
        .unwrap_or(offset)
}

fn next_char(text: &gpui_kit::base::input::Rope, offset: usize) -> usize {
    text.char_at(offset)
        .map_or(offset, |ch| offset + ch.len_utf8())
}

/// 本文を右クリックしたときのメニュー。項目は Action で、フォーカスのあるエディタに届く
/// （ノーマルモードでも、キーを押したときと同じく [`DocumentView`] が受けて部品へ渡す）
fn context_menu(
    read_only: bool,
) -> impl Fn(NativeMenu, &mut Window, &mut App) -> NativeMenu + 'static {
    move |menu, _, _| {
        menu.menu_with_disabled("取り消す", read_only, Box::new(Undo))
            .menu_with_disabled("やり直す", read_only, Box::new(Redo))
            .separator()
            .menu_with_disabled("カット", read_only, Box::new(Cut))
            .menu("コピー", Box::new(Copy))
            .menu_with_disabled("ペースト", read_only, Box::new(Paste))
            .menu("すべてを選択", Box::new(SelectAll))
            .separator()
            .menu("検索", Box::new(ShowFind))
            .menu_with_disabled("置換", read_only, Box::new(ShowReplace))
            .menu_with_disabled("AI に頼む", read_only, Box::new(ShowAi))
            .separator()
            .menu("コマンドパレット…", Box::new(TogglePalette))
    }
}

impl Render for DocumentView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.schedule_message_clear(cx);
        let line_end_cursor = self.render_line_end_cursor(window, cx);
        let newline_marks = self.render_newline_marks(window, cx);
        let annotations = self.render_annotations(window, cx);
        let find_bar = self.render_find_bar(cx);
        let filter_bar = self.render_filter_bar(cx);
        let ai_bar = self.render_ai_bar(cx);
        let generated_bar = self.render_generated_bar(cx);
        let ex_bar = self.render_ex_bar(cx);
        let status_bar = (self.status_bar == StatusBar::Own).then(|| self.render_status_bar(cx));
        let editor = self.render_editor(cx);
        let editor_background = editor_background(cx);
        // 表表示なら、本文の場所に表を出す（エディタは表の下に隠して描く）。本文に重ねるものは出さない
        let (body, overlays) = if self.shows_table() {
            (self.render_grid(editor, cx), Vec::new())
        } else {
            let overlays = [annotations, newline_marks, line_end_cursor];
            (
                Some(editor.into_any_element()),
                overlays.into_iter().flatten().collect(),
            )
        };
        let top_margin =
            (!self.shows_table()).then(|| div().h(px(6.)).flex_none().bg(editor_background));
        Self::with_grid_actions(v_flex().size_full().relative().track_focus(&self.focus), cx)
            // 表表示のときだけ効くショートカット（コピーなど）のための文脈
            .when(self.shows_table(), |this| this.key_context(TABLE_CONTEXT))
            // ドラッグで選んでいる間はフォーカスと Vim への知らせを止める（`sync_focus` `check_selection`）
            .capture_any_mouse_down(cx.listener(Self::mouse_down))
            .capture_any_mouse_up(cx.listener(|_, _: &MouseUpEvent, window, cx| {
                // 部品が自分のドラッグを終えてから置き直す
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
            .on_action(cx.listener(Self::show_find))
            .on_action(cx.listener(Self::show_replace))
            .on_action(cx.listener(Self::hide_find))
            .on_action(cx.listener(Self::find_next))
            .on_action(cx.listener(Self::find_previous))
            .on_action(cx.listener(Self::use_selection_for_find))
            .on_action(cx.listener(Self::show_ai))
            .on_action(cx.listener(Self::select_next_occurrence))
            // エディタにフォーカスがない（Insert モード以外の）ときにメニューから選ばれたら、エディタに回す
            .on_action(cx.listener(|this, action: &Undo, w, cx| this.forward_edit(action, w, cx)))
            .on_action(cx.listener(|this, action: &Redo, w, cx| this.forward_edit(action, w, cx)))
            // エディタや入力欄でコピー・カットしたら、書き終えたあとでクリップボードを読み直す
            .capture_action(cx.listener(|_, _: &Copy, window, cx| {
                Self::read_clipboard_later(window, cx);
            }))
            .capture_action(cx.listener(|_, _: &Cut, window, cx| {
                Self::read_clipboard_later(window, cx);
            }))
            .on_action(cx.listener(|this, action: &Cut, w, cx| {
                if !this.grid_clipboard(Clip::Cut, w, cx) {
                    this.forward_edit(action, w, cx);
                }
            }))
            .on_action(cx.listener(|this, action: &Paste, w, cx| {
                if !this.grid_clipboard(Clip::Paste, w, cx) {
                    this.forward_edit(action, w, cx);
                }
            }))
            .on_action(cx.listener(|this, action: &Copy, w, cx| {
                if !this.grid_clipboard(Clip::Copy, w, cx) {
                    this.forward(action, w, cx);
                }
            }))
            .on_action(cx.listener(|this, action: &SelectAll, w, cx| {
                if !this.grid_clipboard(Clip::SelectAll, w, cx) {
                    this.forward(action, w, cx);
                }
            }))
            .on_action(cx.listener(Self::toggle_wrap))
            .on_action(cx.listener(Self::toggle_line_numbers))
            .on_action(cx.listener(Self::toggle_invisibles))
            .on_action(cx.listener(Self::toggle_read_only))
            .children(generated_bar)
            .children(ai_bar)
            .children(find_bar)
            .children(filter_bar)
            // タブバーと本文の 1 行目の間に少し余白を置く
            .children(top_margin)
            .children(body)
            .children(overlays)
            .children(status_bar)
            .children(ex_bar)
    }
}

/// 本文の背景色（色分けのテーマが持つ。なければ画面の背景色）
fn editor_background(cx: &App) -> Hsla {
    let theme = cx.theme();
    theme
        .highlight_theme
        .style
        .editor_background
        .unwrap_or(theme.background)
}

impl DocumentView {
    /// エディタ本体
    fn render_editor(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let read_only = self.document.access() == Access::ReadOnly;
        // 設定の検証で 0.5〜5 に収まっているので f32 で足りる
        #[expect(clippy::cast_possible_truncation, reason = "行の高さの倍率は小さい")]
        let line_height = self.config.editor.line_height as f32;
        // 行番号はテーマの行番号の色にして本文より沈ませ、本文との間に余白を取る
        let style = &cx.theme().highlight_theme.style;
        let mut gutter = GutterStyle::default().with_gap(px(20.));
        if let Some(color) = style.editor_line_number {
            gutter = gutter.with_line_number_color(color);
        }
        if let Some(color) = style.editor_active_line_number {
            gutter = gutter.with_active_line_number_color(color);
        }
        Editor::new(&self.state)
            .bordered(false)
            .h(relative(1.))
            // 行番号の左の余白（差分の一覧では、行番号と記号を描く欄）
            .pl(self.left_padding(cx))
            .gutter_style(gutter)
            .line_height(relative(line_height))
            .context_menu(context_menu(read_only))
    }

    /// ステータスバー（左: モード・打ちかけのキー・知らせ、またはコマンドライン。右: 位置とメニュー）
    pub fn render_status_bar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let position = self.grid.as_ref().map_or_else(
            || {
                let position = self.state.read(cx).cursor_position();
                format!("Ln {}, Col {}", position.line + 1, position.character + 1)
            },
            grid::GridPane::position,
        );
        let command_line = self.render_command_line(cx);
        let menus = self.render_status_menus(cx);
        let git = self.render_git_menu(cx);
        let mode_badge = self.render_mode_badge(cx);
        let theme = cx.theme();
        let status_color = match &self.message {
            Some(message) if message.error && self.vim.command_line().is_none() => theme.danger,
            _ => theme.foreground,
        };
        let right = h_flex()
            .gap_2()
            .pr_3()
            .items_center()
            .text_color(theme.muted_foreground)
            .child(position)
            .children(menus);
        let left = match command_line {
            Some(command_line) => h_flex().pl_3().child(command_line).into_any_element(),
            None => h_flex()
                .items_stretch()
                .gap_2()
                .child(mode_badge)
                .children(git)
                .child(h_flex().text_color(status_color).child(self.status()))
                .into_any_element(),
        };
        h_flex()
            .h(px(28.))
            .flex_none()
            .items_stretch()
            .justify_between()
            .gap_4()
            .text_xs()
            .border_t_1()
            .border_color(theme.border)
            .bg(theme.status_bar)
            .child(left)
            .child(right)
    }
}

impl DocumentView {
    /// 保存していない変更があるか（タブの印に使う）
    pub fn has_unsaved_changes(&self) -> bool {
        self.document.changes() == Changes::Unsaved
    }

    /// ステータスバーを外側に任せる（[`Self::render_status_bar`] を外側が呼んで描く）
    pub fn host_status_bar(&mut self, cx: &mut Context<Self>) {
        self.status_bar = StatusBar::Hosted;
        cx.notify();
    }

    /// エディタ部品の状態（差分ビューアが左右のスクロールをそろえるのに使う）
    pub fn editor(&self) -> &Entity<EditorState> {
        &self.state
    }

    /// 折り返しているか
    pub fn wraps(&self) -> bool {
        self.document.wraps(&self.config)
    }

    /// 折り返しを決める（差分を左右に並べるときは、行の高さをそろえるために折り返さない）
    pub fn set_wrap(&mut self, wrap: bool, window: &mut Window, cx: &mut Context<Self>) {
        let toggle = if wrap { Toggle::On } else { Toggle::Off };
        self.send_document(
            DocumentEvent::SetOption(VimOption::Wrap, toggle),
            window,
            cx,
        );
    }

    /// 今のテキスト（差分ビューアで比べるときに写す）
    pub fn text(&self, cx: &gpui_kit::App) -> String {
        self.state.read(cx).text().to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::Keystroke;

    fn input(keys: &'static str) -> Option<(Key, Modifier)> {
        let keystroke = Keystroke::parse(keys).unwrap();
        key_input(&keystroke, Millis(0)).map(|input| (input.key, input.modifier))
    }

    #[test]
    fn 矢印はシフトを伝える() {
        assert_eq!(input("left"), Some((Key::Left, Modifier::None)));
        assert_eq!(input("shift-left"), Some((Key::Left, Modifier::Shift)));
        assert_eq!(input("shift-enter"), Some((Key::Enter, Modifier::None)));
    }

    #[test]
    fn ページ送りのキーは1画面のスクロールにする() {
        assert_eq!(input("pagedown"), Some((Key::Char('f'), Modifier::Control)));
        assert_eq!(input("pageup"), Some((Key::Char('b'), Modifier::Control)));
    }

    #[test]
    fn コピーやペーストに割り当てたキーは渡さない() {
        assert_eq!(input("ctrl-insert"), None);
        assert_eq!(input("shift-insert"), None);
        assert_eq!(input("shift-delete"), None);
        assert_eq!(input("alt-x"), None);
    }
}
