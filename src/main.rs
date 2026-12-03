//! zz の画面（Imperative Shell）。
//!
//! Vim は `zz-core` の sans-IO の状態機械（[`Vim`]）。このファイルは
//! - キー（GPUI の `Keystroke`）を [`KeyInput`] に直して Vim に渡し、
//! - 返った依頼（[`Command`]）をエディタ部品（`EditorState`）に当てる。
//!
//! エディタ部品の外から足しているもの:
//! - Vim のキーの横取り: `intercept_keystrokes` で部品より先にキーを受け取る（日本語の変換中は横取りしない）。
//!   Insert モード以外ではフォーカスをエディタから外し、キーが IME に渡らないようにする
//! - CSV / TSV の列ごとの色: 部品のハイライトの差し込み口（`csv_highlight`）
//! - ブロックカーソル: 部品の範囲の装飾（塗りつぶし）と文字色の装飾を重ねる
//!
//! コマンドライン（`/` `?` `:`）は、今はステータスバーで入力する（日本語は入らない）。
//!
//! `cargo run -- <ファイル>` でファイルを開く。引数がなければ日本語を含む 1 万行の文章を出す。

mod csv_highlight;
mod rope_text;

use std::ops::Range;
use std::path::PathBuf;
use std::time::Instant;

use gpui_kit::assets::Assets;
use gpui_kit::base::input::{
    RangeDecoration, RangeDecorationCollection, RangeDecorationStyle, Redo, RopeExt as _,
    TextDecoration, TextDecorationCollection, Undo,
};
use gpui_kit::component::{
    ActiveTheme, h_flex,
    input::{Editor, EditorState, InputEvent, TabSize},
    v_flex,
};
use gpui_kit::{
    Action, App, AppContext, Context, Entity, FocusHandle, Focusable as _, HighlightStyle,
    InteractiveElement as _, IntoElement, KeystrokeEvent, OperatingSystem, ParentElement, Render,
    Styled, Subscription, Window, WindowBounds, WindowOptions, px, relative, size,
};
use zz_core::encoding::{LineEnding, TextEncoding};
use zz_core::vim::{
    Command, Event, Key, KeyInput, Millis, ModeKind, Modifier, Reaction, Settings, Toggle, View,
    Viewport, Vim, VimOption,
};

use rope_text::RopeText;

/// 保存するときの形式（開いたときに判別したもの）
struct FileFormat {
    path: PathBuf,
    encoding: TextEncoding,
    line_ending: LineEnding,
}

/// ステータスバーに一時的に出す知らせ
struct Message {
    text: String,
    error: bool,
}

struct Main {
    title: String,
    file: Option<FileFormat>,
    state: Entity<EditorState>,
    vim: Vim,
    /// キーの時刻の起点（`jk` の待ち時間に使う）
    started: Instant,
    /// 入力中のコマンドライン
    command_input: String,
    message: Option<Message>,
    wrap: bool,
    line_numbers: bool,
    /// Vim の依頼を当てたあとの選択範囲。これと違えば、Vim の外（マウスなど）で変わった
    expected_selection: Range<usize>,
    /// Insert モード以外のときのフォーカスの置き場所。
    ///
    /// 文字入力を受ける部品（エディタ）にフォーカスがないと、macOS も Linux（Wayland）も
    /// キーを IME に渡さない。Normal モードで日本語入力がオンのままでも、`j` などが
    /// 変換に取られずに届く。
    focus: FocusHandle,
    /// 最後に届いたキー
    last_key: String,
    /// ブロックカーソルの背景（塗りつぶし）と文字色
    cursor_fill: RangeDecorationCollection,
    cursor_text: TextDecorationCollection,
    /// ブロックカーソルを最後に描いたモードと位置（同じなら描き直さない）
    cursor_drawn: Option<(ModeKind, usize)>,
    _subscriptions: Vec<Subscription>,
}

impl Main {
    fn new(
        title: String,
        file: Option<FileFormat>,
        text: String,
        language: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let dark = cx.theme().mode.is_dark();
        let state = cx.new(|cx| {
            let mut state = EditorState::new(window, cx)
                .language(language)
                .line_number(true)
                .tab_size(TabSize {
                    tab_size: 4,
                    hard_tabs: false,
                })
                .soft_wrap(false)
                .default_value(text);
            if csv_highlight::delimiter_for(language).is_some() {
                state.set_highlighter_factory(csv_highlight::factory(dark), cx);
            }
            state
        });
        let (cursor_fill, cursor_text) = state.update(cx, |state, cx| {
            (
                state.create_range_decorations_collection(Vec::new(), cx),
                state.create_decorations_collection(Vec::new(), cx),
            )
        });

        let weak = cx.entity().downgrade();
        let subscriptions = vec![
            cx.subscribe_in(&state, window, |this, _, event: &InputEvent, window, cx| {
                // Insert モード以外でエディタをクリックしてフォーカスが移ったら、取り戻す
                if matches!(event, InputEvent::Focus) && this.vim.mode() != ModeKind::Insert {
                    window.focus(&this.focus, cx);
                }
                cx.notify();
            }),
            // 部品の状態が変わったら、Vim の外で選択が変わっていないかを見て、ブロックカーソルを描き直す
            cx.observe_in(&state, window, |this, _, window, cx| {
                this.check_selection(window, cx);
                this.sync_block_cursor(cx);
            }),
            cx.observe_keystrokes(|this, event, _, cx| {
                this.last_key = event.keystroke.unparse(os());
                cx.notify();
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
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let mut this = Self {
            title,
            file,
            state,
            vim: Vim::new(Settings::default()),
            started: Instant::now(),
            command_input: String::new(),
            message: None,
            wrap: false,
            line_numbers: true,
            expected_selection: 0..0,
            focus,
            last_key: String::new(),
            cursor_fill,
            cursor_text,
            cursor_drawn: None,
            _subscriptions: subscriptions,
        };
        this.send(Event::Activated, window, cx);
        this
    }

    fn now(&self) -> Millis {
        Millis(u64::try_from(self.started.elapsed().as_millis()).unwrap_or(u64::MAX))
    }

    /// Vim に起きたことを渡し、返った依頼を当てる。Vim が受け取らなかったら false。
    fn send(&mut self, event: Event<'_>, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let reaction = {
            let state = self.state.read(cx);
            let view = View {
                text: &RopeText(state.text()),
                selection: state.selected_range(),
                viewport: Viewport::default(),
            };
            self.vim.handle(event, &view)
        };
        let Reaction::Handled(commands) = reaction else {
            return false;
        };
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
            // 部品は複数の選択を出せないので、今は矩形の最初の行だけ選ぶ
            Command::SelectBlock(ranges) => {
                if let Some(first) = ranges.into_iter().next() {
                    self.select(first, cx);
                }
            }
            Command::Replace { range, text } => self.state.update(cx, |state, cx| {
                state.set_selected_range(range, cx);
                state.replace(text, window, cx);
            }),
            Command::Undo => self.dispatch_to_editor(&Undo, window, cx),
            Command::Redo => self.dispatch_to_editor(&Redo, window, cx),
            Command::OpenCommandLine(_) => self.command_input.clear(),
            Command::Notify(notice) => {
                self.message = Some(Message {
                    error: notice.is_error(),
                    text: notice.to_string(),
                });
            }
            Command::Write => self.save(cx),
            Command::Close => window.remove_window(),
            // 表示のスクロールは、部品がカーソルを見える位置に保つのに任せる
            Command::ScrollLines(_) => {}
            Command::SetOption(option, toggle) => self.set_option(option, toggle, window, cx),
        }
    }

    fn select(&self, range: Range<usize>, cx: &mut Context<Self>) {
        // set_cursor_position はエディタにフォーカスを移すので使わない
        self.state
            .update(cx, |state, cx| state.set_selected_range(range, cx));
    }

    fn set_option(
        &mut self,
        option: VimOption,
        toggle: Toggle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let apply = |current: bool| match toggle {
            Toggle::On => true,
            Toggle::Off => false,
            Toggle::Flip => !current,
        };
        match option {
            VimOption::Wrap => {
                self.wrap = apply(self.wrap);
                let wrap = self.wrap;
                self.state
                    .update(cx, |state, cx| state.set_soft_wrap(wrap, window, cx));
            }
            VimOption::LineNumbers => {
                self.line_numbers = apply(self.line_numbers);
                let line_numbers = self.line_numbers;
                self.state.update(cx, |state, cx| {
                    state.set_line_number(line_numbers, window, cx);
                });
            }
            VimOption::Invisibles => {
                self.message = Some(Message {
                    text: "不可視文字の表示はまだありません".to_string(),
                    error: true,
                });
            }
        }
    }

    /// 開いたときの文字コード・改行コードで保存する
    fn save(&mut self, cx: &mut Context<Self>) {
        let Some(file) = &self.file else {
            self.message = Some(Message {
                text: "ファイル名がありません".to_string(),
                error: true,
            });
            return;
        };
        let text = self.state.read(cx).text().to_string();
        let result = zz_core::encoding::encode(&text, file.encoding, file.line_ending)
            .map_err(|error| format!("{error:?}"))
            .and_then(|bytes| std::fs::write(&file.path, bytes).map_err(|error| error.to_string()));
        self.message = Some(match result {
            Ok(()) => Message {
                text: format!("{} を保存しました", file.path.display()),
                error: false,
            },
            Err(error) => Message {
                text: format!("保存できません: {error}"),
                error: true,
            },
        });
    }

    /// Vim の外（マウスなど）で選択が変わったら Vim に知らせる
    fn check_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let selection = self.state.read(cx).selected_range();
        if selection == self.expected_selection {
            return;
        }
        self.expected_selection = selection;
        if matches!(self.vim.mode(), ModeKind::Insert | ModeKind::Command) {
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
        let state = self.state.read(cx);
        // エディタもフォーカスの置き場所もフォーカスがないとき、日本語の変換中は横取りしない
        let focused = state.focus_handle(cx).is_focused(window) || self.focus.is_focused(window);
        if !focused || state.is_composing() {
            return false;
        }
        let keystroke = &event.keystroke;
        if self.vim.mode() == ModeKind::Command {
            return self.command_line_key(keystroke, window, cx);
        }
        let modifiers = keystroke.modifiers;
        // Insert モード以外ではエディタにフォーカスがなく、部品のショートカットが効かないので、
        // 元に戻す / やり直すだけ部品に送る
        if modifiers.platform && self.vim.mode() != ModeKind::Insert && keystroke.key == "z" {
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

    /// コマンドラインを開いている間のキー
    fn command_line_key(
        &mut self,
        keystroke: &gpui_kit::Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let modifiers = keystroke.modifiers;
        if modifiers.platform || modifiers.alt || modifiers.function {
            return false;
        }
        let cancel = keystroke.key == "escape"
            || (modifiers.control && matches!(keystroke.key.as_str(), "c" | "["));
        if cancel {
            self.send(Event::CommandLineCancelled, window, cx);
            return true;
        }
        match keystroke.key.as_str() {
            "enter" => {
                let input = std::mem::take(&mut self.command_input);
                self.send(Event::CommandLineSubmitted(&input), window, cx);
                return true;
            }
            "backspace" => {
                // 空で BackSpace を押したら閉じる（Vim と同じ）
                if self.command_input.pop().is_none() {
                    self.send(Event::CommandLineCancelled, window, cx);
                    return true;
                }
            }
            _ => match keystroke.key_char.as_deref() {
                Some(text) if !modifiers.control => self.command_input.push_str(text),
                _ => return true,
            },
        }
        let input = self.command_input.clone();
        self.send(Event::CommandLineChanged(&input), window, cx);
        true
    }

    /// Insert モードではエディタに、それ以外ではフォーカスの置き場所にフォーカスを置く
    fn sync_focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        if self.vim.mode() == ModeKind::Insert {
            let handle = self.state.read(cx).focus_handle(cx);
            if !handle.is_focused(window) {
                window.focus(&handle, cx);
            }
        } else if !self.focus.is_focused(window) {
            window.focus(&self.focus, cx);
        }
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
        let mode = self.vim.mode();
        let (offset, range) = {
            let state = self.state.read(cx);
            let offset = state.cursor();
            let text = state.text();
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
                            .with_color(theme.foreground),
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

    /// ステータスバーの左側（モード・入力途中のキー・コマンドライン・知らせ）
    fn status(&self) -> String {
        if let Some((prompt, _)) = self.vim.command_line() {
            return format!("{}{}", prompt.symbol(), self.command_input);
        }
        let mode = self.vim.mode().display_name();
        let pending = self.vim.pending_keys();
        match &self.message {
            Some(message) => format!("{mode}  {pending}  {}", message.text),
            None => format!("{mode}  {pending}"),
        }
    }
}

/// GPUI のキーを Vim のキーに直す。Vim に渡さないキー（Alt 付き・ファンクションキーなど）は `None`。
fn key_input(keystroke: &gpui_kit::Keystroke, at: Millis) -> Option<KeyInput> {
    let modifiers = keystroke.modifiers;
    if modifiers.alt || modifiers.function {
        return None;
    }
    let modifier = if modifiers.platform {
        Modifier::Platform
    } else if modifiers.control {
        Modifier::Control
    } else {
        Modifier::None
    };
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

fn next_char(text: &gpui_kit::base::input::Rope, offset: usize) -> usize {
    text.char_at(offset)
        .map_or(offset, |ch| offset + ch.len_utf8())
}

fn os() -> OperatingSystem {
    if cfg!(target_os = "macos") {
        OperatingSystem::Mac
    } else {
        OperatingSystem::Linux
    }
}

impl Render for Main {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        window.set_window_title(&self.title);
        let position = self.state.read(cx).cursor_position();
        let theme = cx.theme();
        let status_color = match &self.message {
            Some(message) if message.error && self.vim.command_line().is_none() => theme.danger,
            _ => theme.foreground,
        };
        v_flex()
            .size_full()
            .track_focus(&self.focus)
            .child(Editor::new(&self.state).bordered(false).h(relative(1.)))
            .child(
                h_flex()
                    .justify_between()
                    .text_sm()
                    .px_3()
                    .py_1()
                    .bg(theme.secondary)
                    .child(h_flex().text_color(status_color).child(self.status()))
                    .child(format!(
                        "Ln {}, Col {}  最後のキー: {}",
                        position.line + 1,
                        position.character + 1,
                        self.last_key
                    )),
            )
    }
}

/// 拡張子から gpui-component の言語名を決める（主なものだけ）
fn language_for(path: &str) -> &'static str {
    match path
        .rsplit('.')
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase()
        .as_str()
    {
        "rs" => "rust",
        "json" => "json",
        "toml" => "toml",
        "md" => "markdown",
        "yaml" | "yml" => "yaml",
        "sh" | "bash" | "zsh" => "bash",
        "go" => "go",
        "ts" => "typescript",
        "js" => "javascript",
        "html" => "html",
        "css" => "css",
        "sql" => "sql",
        "csv" => "csv",
        "tsv" => "tsv",
        _ => "text",
    }
}

fn main() -> std::process::ExitCode {
    let path = std::env::args().nth(1);
    let (title, file, text, language) = match &path {
        Some(path) => {
            let bytes = match std::fs::read(path) {
                Ok(bytes) => bytes,
                Err(error) => {
                    eprintln!("{path} を読めません: {error}");
                    return std::process::ExitCode::FAILURE;
                }
            };
            // 文字コード・改行コードを判別して、LF にそろえたテキストにする
            let document = match zz_core::encoding::decode(&bytes) {
                Ok(document) => document,
                Err(error) => {
                    eprintln!("{path} の文字コードが分かりません: {error:?}");
                    return std::process::ExitCode::FAILURE;
                }
            };
            let name = std::path::Path::new(path)
                .file_name()
                .map_or(path.clone(), |n| n.to_string_lossy().into());
            (
                format!(
                    "{name} ({} / {})",
                    document.encoding.display_name(),
                    document.line_ending.display_name()
                ),
                Some(FileFormat {
                    path: PathBuf::from(path),
                    encoding: document.encoding,
                    line_ending: document.line_ending,
                }),
                document.text,
                language_for(path),
            )
        }
        None => (
            "zz".to_string(),
            None,
            "これは日本語の入力を試すための文章です。English and 日本語 mixed line.\n"
                .repeat(10_000),
            "text",
        ),
    };

    gpui_kit::application()
        .with_assets(Assets)
        .run(move |cx: &mut App| {
            gpui_kit::init(cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::centered(None, size(px(900.), px(640.)), cx)),
                ..Default::default()
            };
            let opened = gpui_kit::open_window(options, cx, move |window, cx| {
                cx.new(|cx| Main::new(title, file, text, language, window, cx))
            });
            if let Err(error) = opened {
                eprintln!("ウインドウを開けません: {error}");
                cx.quit();
                return;
            }
            cx.activate(true);
        });
    std::process::ExitCode::SUCCESS
}
