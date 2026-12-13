//! パレットの入れ物: 中身を作って開く・閉じる・選ばれたこと（[`PaletteEvent`]）の解釈・描画に載せる。
//!
//! パレットそのもの（検索欄・一覧・プレビュー）は [`PaletteView`] の Entity で、ウインドウの型を知らない。
//! ここは開くときに中身のデータを作って渡し、返ったイベントを今のタブへの操作に直す。
//! - コマンド（このファイル。項目は [`crate::palette_entries`] で、選んでいるタブで効くものだけを並べる）
//! - ファイルの検索・すべてを検索・テーマの選択（[`super::palette_sources`]。候補とテーマの名前を集める）
//! - Vim の `:`（このファイル。`:` を押したタブを覚えておき、決めたら渡す・閉じたら取り消す）
//!
//! 同時に開くのは 1 つだけなので、[`Workspace`] は `Option<OpenPalette>` を 1 つ持つ。
//! 設定の `window.command_bar` が ON のときにタブバーの下に出す入口（入力欄の形）もここで描く。

use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, h_flex};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Div, Entity, InteractiveElement as _,
    IntoElement as _, ParentElement as _, Pixels, StatefulInteractiveElement as _, Styled as _,
    Subscription, TestSupportExt as _, Window, div, px,
};
use zz_core::app::setup::{SetupEvent, SetupOrigin, SetupStep};
use zz_core::app::tabs::TabsEvent;
use zz_core::command::CommandId;

use super::Workspace;
use super::actions::{
    GoToFile, RunSetup, SelectTheme, ToggleCommandPalette, ToggleSearchEverywhere,
};
use super::tab_bar::TITLE_BAR_HEIGHT;
use crate::document_view::DocumentView;
use crate::host::Answer;
use crate::i18n::t;
use crate::palette_entries;
use crate::palette_view::{self, PaletteContent, PaletteEvent, PaletteView, Placement};
use crate::registry::OnCommand as _;
use crate::tab_content::TabContent;

/// タブバーの下に常に出す入力欄の行の高さ
const COMMAND_BAR_HEIGHT: Pixels = px(44.);

/// コマンドパレットを開くキーの表記
const PALETTE_KEYS: &str = if cfg!(target_os = "macos") {
    "⇧⌘P"
} else {
    "Ctrl+Shift+P"
};

/// 開いているパレット
pub(super) struct OpenPalette {
    pub(super) view: Entity<PaletteView>,
    pub(super) scope: PaletteScope,
    /// パレットからのイベントの購読（閉じると一緒に終わる）
    _events: Subscription,
}

/// 何のために開いたか（閉じたときの後始末と、同じ操作でもう一度押したら閉じる判断に使う）
pub(super) enum PaletteScope {
    Commands,
    Files,
    /// すべてを検索
    Everywhere,
    Themes,
    /// Vim の `:`。`:` を押したタブ（実行・取り消しを渡す先）
    Ex(Entity<DocumentView>),
    /// 初期設定の、この段を聞いている（[`super::setup`]）
    Setup(SetupStep),
}

impl PaletteScope {
    /// 開いているものと同じ操作か（同じなら閉じるだけにする。`:` は開き直す）
    fn toggles(&self, other: &Self) -> bool {
        matches!(
            (self, other),
            (Self::Commands, Self::Commands)
                | (Self::Files, Self::Files)
                | (Self::Everywhere, Self::Everywhere)
                | (Self::Themes, Self::Themes)
        )
    }

    /// 並べた中身が、開いたときのタブによるか（コマンドは選んでいるタブで効くもの、ファイルの検索は開いているタブと
    /// 選んでいるタブのフォルダのファイル、すべてを検索はコマンドと開いているタブ、`:` は押したタブに渡す）。テーマと
    /// 初期設定は、どのタブにもよらない
    pub(super) const fn belongs_to_tab(&self) -> bool {
        match self {
            Self::Commands | Self::Files | Self::Everywhere | Self::Ex(_) => true,
            Self::Themes | Self::Setup(_) => false,
        }
    }

    /// ログの名前（`palette.opened kind=`）
    const fn name(&self) -> &'static str {
        match self {
            Self::Commands => "commands",
            Self::Files => "files",
            Self::Everywhere => "everywhere",
            Self::Themes => "themes",
            Self::Ex(_) => "ex",
            Self::Setup(_) => "setup",
        }
    }
}

/// パレットを閉じたわけ（ログの `palette.closed by=`）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PaletteClosedBy {
    /// 何も選ばずに閉じた（Esc・パレットの外を押した）
    Dismissed,
    /// 選んだ（コマンド・タブ・ファイル・テーマ・Ex コマンド）
    Chosen,
    /// 開いたままタブを移った
    TabSwitch,
    /// 開いているパレットと同じ操作をもう一度した
    Toggle,
    /// ほかのパレットを開いた（`:` のパレットを開き直したときも）
    Replaced,
}

impl PaletteClosedBy {
    const fn name(self) -> &'static str {
        match self {
            Self::Dismissed => "dismissed",
            Self::Chosen => "chosen",
            Self::TabSwitch => "tab_switch",
            Self::Toggle => "toggle",
            Self::Replaced => "replaced",
        }
    }
}

impl Workspace {
    /// パレット（コマンド・ファイルの検索・すべてを検索・テーマの選択）を開く操作の受け口
    pub(super) fn palette_actions(root: Div, cx: &mut Context<Self>) -> Div {
        root.on_command(cx.listener(|this, _: &ToggleCommandPalette, window, cx| {
            this.toggle_command_palette(window, cx);
        }))
        .on_command(cx.listener(|this, _: &GoToFile, window, cx| {
            this.go_to_file(window, cx);
        }))
        .on_command(cx.listener(|this, _: &SelectTheme, window, cx| {
            this.select_theme(window, cx);
        }))
        .on_command(cx.listener(|this, _: &ToggleSearchEverywhere, window, cx| {
            this.search_everywhere(window, cx);
        }))
        .on_command(cx.listener(|this, _: &RunSetup, window, cx| {
            this.start_setup(SetupOrigin::Command, window, cx);
        }))
    }

    fn toggle_command_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_palette(
            PaletteScope::Commands,
            |this, _, cx| {
                let (entries, recent) = this.palette_entries_and_recent(cx);
                PaletteContent::Commands { entries, recent }
            },
            window,
            cx,
        );
    }

    /// パレットに並べる操作と、そのうち最近使ったものの番号（新しい順。コマンドパレットとすべてを検索で同じ）
    pub(super) fn palette_entries_and_recent(
        &self,
        cx: &App,
    ) -> (Vec<palette_entries::Entry>, Vec<usize>) {
        let entries = self.palette_entries(cx);
        let recent = self
            .recent_commands
            .order(entries.iter().map(|entry| entry.id));
        (entries, recent)
    }

    /// パレットから実行したコマンドを最近使ったものとして覚え、並びが変わったら保存するよう頼む（I/O ワーカーで。
    /// まだ書き始めていない前の頼みは、これに替わる。書けなかったことは、届いたらログに残す）
    fn remember_command(&mut self, id: CommandId, cx: &mut Context<Self>) {
        if !self.recent_commands.ran(id) {
            return;
        }
        let writing = self
            .host
            .write_recent_commands(self.recent_commands.clone());
        cx.spawn(async move |_, _| {
            if let Answer::Done(Err(error)) = writing.await {
                log::warn!(
                    "recent.commands_save_failed error={}",
                    crate::logger::value(error)
                );
            }
        })
        .detach();
    }

    /// パレットに並べる操作（選んでいるタブで効くものだけ）
    fn palette_entries(&self, cx: &App) -> Vec<palette_entries::Entry> {
        let others = self.other_documents(cx);
        let scope = match self.selected_content() {
            Some(TabContent::Diff(_)) => palette_entries::PaletteGroupScope::Diff,
            Some(TabContent::Document(_)) | None => {
                palette_entries::PaletteGroupScope::Document { others: &others }
            }
        };
        palette_entries::entries(scope)
    }

    /// `:` のパレットを開く。`text` は Vim が入れた最初の文字（Visual からなら `'<,'>`）
    pub(super) fn open_ex_palette(
        &mut self,
        view: Entity<DocumentView>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let text = text.to_string();
        self.open_palette(
            PaletteScope::Ex(view),
            |this, _, cx| PaletteContent::Ex {
                text,
                entries: this.palette_entries(cx),
                recent: crate::recent_ex_commands::current(cx),
            },
            window,
            cx,
        );
    }

    /// パレットを開く（開いているものと同じ操作なら閉じる）。中身（`content`）は開くときにだけ作る
    pub(super) fn open_palette(
        &mut self,
        scope: PaletteScope,
        content: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) -> PaletteContent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(open) = &self.palette {
            let again = open.scope.toggles(&scope);
            let by = if again {
                PaletteClosedBy::Toggle
            } else {
                PaletteClosedBy::Replaced
            };
            self.close_palette(by, window, cx);
            if again {
                return;
            }
        }
        log::debug!("palette.opened kind={}", scope.name());
        let content = content(self, window, cx);
        let placement = if self.config.window.command_bar {
            Placement::OverCommandBar
        } else {
            Placement::Floating
        };
        let view = cx.new(|cx| PaletteView::new(content, placement, window, cx));
        let events = cx.subscribe_in(&view, window, |this, _, event, window, cx| {
            this.palette_event(event, window, cx);
        });
        self.palette = Some(OpenPalette {
            view,
            scope,
            _events: events,
        });
        // 入力の記録: パレットから止めたときに、開いたキーから後ろを落とす
        crate::recording::Recorder::palette_opened(cx);
        cx.notify();
    }

    /// パレットで選ばれたことを解釈する
    fn palette_event(&mut self, event: &PaletteEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            PaletteEvent::Dismissed => self.close_palette(PaletteClosedBy::Dismissed, window, cx),
            PaletteEvent::Run { run, id } => {
                match id {
                    Some(id) => log::debug!("palette.chose kind=command id={}", id.as_str()),
                    None => log::debug!("palette.chose kind=command run={}", run_kind(run)),
                }
                self.close_palette(PaletteClosedBy::Chosen, window, cx);
                if let Some(id) = *id {
                    self.remember_command(id, cx);
                    count_palette_run(run, id, cx);
                }
                self.run_command(run.clone(), window, cx);
            }
            PaletteEvent::SelectTab(id) => {
                log::debug!("palette.chose kind=tab tab={}", id.get());
                self.close_palette(PaletteClosedBy::Chosen, window, cx);
                self.send(TabsEvent::Select(*id), window, cx);
            }
            // ファイルの名前は書かない（パレットで選んだことだけ。開いたファイルは `file.opened` の行）
            PaletteEvent::OpenPath(path) => {
                log::debug!("palette.chose kind=file");
                self.close_palette(PaletteClosedBy::Chosen, window, cx);
                self.open_path(path, window, cx);
            }
            PaletteEvent::PreviewTheme(name) => self.preview_theme(name, window, cx),
            // 初期設定の 3 つ目: 設定ファイルへ書くのは、初期設定の終わりにまとめて（ここでは書かない）
            PaletteEvent::ChooseTheme(name) if self.asks_setup() => {
                self.close_palette(PaletteClosedBy::Chosen, window, cx);
                let chosen = self.setup_theme_chosen(name, cx);
                self.setup_event(chosen, window, cx);
            }
            // 名前を書くのは同梱のテーマだけ（利用者が置いたテーマの名前は書かない）
            PaletteEvent::ChooseTheme(name) => {
                if crate::theme::is_bundled(name.as_str()) {
                    log::debug!(
                        "palette.chose kind=theme builtin=true name={}",
                        crate::logger::value(name.as_str())
                    );
                } else {
                    log::debug!("palette.chose kind=theme builtin=false");
                }
                self.close_palette(PaletteClosedBy::Chosen, window, cx);
                self.choose_theme(name, window, cx);
            }
            PaletteEvent::SubmitEx(text) => self.submit_ex(text, window, cx),
            // 決まった行から選ぶ一覧は、初期設定の言語とキーだけ
            PaletteEvent::Choose(row) => {
                let chosen = self.setup_row_chosen(*row);
                self.close_palette(PaletteClosedBy::Chosen, window, cx);
                if let Some(chosen) = chosen {
                    self.setup_event(chosen, window, cx);
                }
            }
        }
    }

    /// パレットを閉じ、開いていた機能の後始末をして、選んでいるタブにフォーカスを戻す（`by` は閉じたわけ）
    pub(super) fn close_palette(
        &mut self,
        by: PaletteClosedBy,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(open) = self.palette.take() else {
            return;
        };
        log::debug!("palette.closed by={}", by.name());
        let asked_setup = matches!(open.scope, PaletteScope::Setup(_));
        match open.scope {
            // Vim の `:` を開いていたら、Vim のコマンドラインも閉じる（実行するときは [`Self::submit_ex`]）
            PaletteScope::Ex(view) => {
                view.update(cx, |view, cx| view.cancel_ex_palette(window, cx));
            }
            // テーマを試しに当てていたら、設定のテーマに戻す（選んだときは、設定を変えてから当て直す）
            PaletteScope::Themes | PaletteScope::Setup(SetupStep::Theme) => {
                crate::theme::apply(&self.config, window, cx);
            }
            PaletteScope::Commands
            | PaletteScope::Files
            | PaletteScope::Everywhere
            | PaletteScope::Setup(SetupStep::Language | SetupStep::Keys) => {}
        }
        self.focus_selected(window, cx);
        cx.notify();
        // 初期設定のパレットを、選ばずに閉じた: そこでやめる（選び終えた分だけ書く）
        if asked_setup {
            match by {
                PaletteClosedBy::Chosen => {}
                PaletteClosedBy::Dismissed => self.setup_event(SetupEvent::Dismissed, window, cx),
                PaletteClosedBy::TabSwitch
                | PaletteClosedBy::Toggle
                | PaletteClosedBy::Replaced => {
                    self.setup_event(SetupEvent::Interrupted, window, cx);
                }
            }
        }
    }

    /// 開いているパレットが、初期設定のものか
    fn asks_setup(&self) -> bool {
        matches!(
            self.palette,
            Some(OpenPalette {
                scope: PaletteScope::Setup(_),
                ..
            })
        )
    }

    /// `:` のパレットで決めたコマンドを、`:` を押したタブの Vim に渡す
    fn submit_ex(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        // 後始末（Vim のコマンドラインの取り消し）をせずに閉じる
        let Some(OpenPalette {
            scope: PaletteScope::Ex(view),
            ..
        }) = self.palette.take()
        else {
            return;
        };
        // 打った文字は利用者の文字なので trace の行にだけ書く
        log::debug!("palette.closed with=ex by=chosen");
        log::trace!("palette.closed with=ex text={}", crate::logger::value(text));
        self.focus_selected(window, cx);
        cx.notify();
        view.update(cx, |view, cx| view.submit_ex_palette(text, window, cx));
    }

    /// パレットで選ばれた操作を実行する（パレットはもう閉じて、フォーカスはタブに戻っている）
    pub(super) fn run_command(
        &mut self,
        run: palette_entries::Run,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match run {
            // フォーカスが移ってから送る（タブの中の操作にも届くように）
            palette_entries::Run::Action(action) => {
                window.defer(cx, move |window, cx| window.dispatch_action(action, cx));
            }
            palette_entries::Run::Document(event) => {
                if let Some(view) = self.selected_document().cloned() {
                    view.update(cx, |view, cx| view.send_document(event, window, cx));
                }
            }
            palette_entries::Run::Compare(with) => self.compare(with, window, cx),
            palette_entries::Run::File(op) => {
                if let Some(view) = self.selected_document().cloned() {
                    view.update(cx, |view, cx| view.file_op(op, window, cx));
                }
            }
        }
    }

    /// 開いているパレット（描画に載せる）
    pub(super) fn palette_view(&self) -> Option<Entity<PaletteView>> {
        self.palette.as_ref().map(|open| open.view.clone())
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
                        .mt(palette_view::TOP_OVER_COMMAND_BAR - TITLE_BAR_HEIGHT + px(1.))
                        .w(palette_view::WIDTH)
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
                            this.toggle_command_palette(window, cx);
                        }))
                        // 画面を出さないテストで押せるように
                        .test_support(),
                )
                .into_any_element(),
        )
    }
}

/// コマンドの ID のない項目（値で増える項目）の、することの種類（ログの `palette.chose kind=command run=`）
const fn run_kind(run: &palette_entries::Run) -> &'static str {
    match run {
        palette_entries::Run::Action(_) => "action",
        palette_entries::Run::Document(_) => "document",
        palette_entries::Run::Compare(_) => "compare",
        palette_entries::Run::File(_) => "file",
    }
}

/// パレットで選んだコマンド `id` の使用回数を数える。Action を送らずに直に走らせるもの（表示の切り替え・比べる）だけ
/// （Action を送るものは受け口で数える。ここでも数えると 2 回になる）
fn count_palette_run(run: &palette_entries::Run, id: CommandId, cx: &mut App) {
    match run {
        palette_entries::Run::Document(_) | palette_entries::Run::Compare(_) => {
            crate::usage::tally(cx).count_command(id);
        }
        palette_entries::Run::Action(_) | palette_entries::Run::File(_) => {}
    }
}
