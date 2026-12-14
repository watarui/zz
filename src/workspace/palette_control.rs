//! パレットの入れ物: 中身を作って開く・閉じる・選ばれたこと（[`PaletteEvent`]）の解釈・描画に載せる。
//!
//! パレットそのもの（検索欄・一覧・プレビュー）は [`PaletteView`] の Entity で、ウインドウの型を知らない。
//! ここは開くときに中身のデータを作って渡し、返ったイベントを今のタブへの操作に直す。
//! - コマンドの項目（このファイル。[`crate::palette_entries`] の、選んでいるタブで効くものだけ。すべてを検索と `:` に並べる）
//! - ファイルの検索・すべてを検索・テーマの選択（[`super::palette_sources`]。候補とテーマの名前を集める）
//! - Vim の `:`（このファイル。`:` を押したタブを覚えておき、決めたら渡す・閉じたら取り消す）
//!
//! 同時に開くのは 1 つだけなので、[`Workspace`] は `Option<OpenPalette>` を 1 つ持つ。

use gpui_kit::{
    App, AppContext as _, Context, Div, Entity, InteractiveElement as _, Subscription, Window,
};
use zz_core::app::document::DocumentEvent;
use zz_core::app::palette_choices::Choice;
use zz_core::app::tabs::TabsEvent;
use zz_core::command::CommandId;
use zz_core::vim::VimOption;

use super::Workspace;
use super::actions::{GoToFile, SelectTheme, ToggleSearchEverywhere};
use crate::document_view::{DocumentView, FileOp};
use crate::host::Answer;
use crate::palette_entries;
use crate::palette_view::{PaletteContent, PaletteEvent, PaletteView};
use crate::tab_content::TabContent;

/// 開いているパレット
pub(super) struct OpenPalette {
    pub(super) view: Entity<PaletteView>,
    pub(super) scope: PaletteScope,
    /// パレットからのイベントの購読（閉じると一緒に終わる）
    _events: Subscription,
}

/// 何のために開いたか（閉じたときの後始末と、同じ操作でもう一度押したら閉じる判断に使う）
pub(super) enum PaletteScope {
    Files,
    /// すべてを検索
    Everywhere,
    Themes,
    /// Vim の `:`。`:` を押したタブ（実行・取り消しを渡す先）
    Ex(Entity<DocumentView>),
}

impl PaletteScope {
    /// 開いているものと同じ操作か（同じなら閉じるだけにする。`:` は開き直す）
    fn toggles(&self, other: &Self) -> bool {
        matches!(
            (self, other),
            (Self::Files, Self::Files)
                | (Self::Everywhere, Self::Everywhere)
                | (Self::Themes, Self::Themes)
        )
    }

    /// 並べた中身が、開いたときのタブによるか（ファイルの検索は開いているタブと選んでいるタブのフォルダのファイル、
    /// すべてを検索は選んでいるタブで効くコマンドと開いているタブ、`:` は押したタブに渡す）。テーマは、
    /// どのタブにもよらない
    pub(super) const fn belongs_to_tab(&self) -> bool {
        match self {
            Self::Files | Self::Everywhere | Self::Ex(_) => true,
            Self::Themes => false,
        }
    }

    /// ログの名前（`palette.opened kind=`）
    const fn name(&self) -> &'static str {
        match self {
            Self::Files => "files",
            Self::Everywhere => "everywhere",
            Self::Themes => "themes",
            Self::Ex(_) => "ex",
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
    /// パレット（すべてを検索・ファイルの検索・テーマの選択）を開く操作の受け口
    pub(super) fn palette_actions(root: Div, cx: &mut Context<Self>) -> Div {
        root.on_action(cx.listener(|this, _: &GoToFile, window, cx| {
            this.go_to_file(window, cx);
        }))
        .on_action(cx.listener(|this, _: &SelectTheme, window, cx| {
            this.select_theme(window, cx);
        }))
        .on_action(cx.listener(|this, _: &ToggleSearchEverywhere, window, cx| {
            this.search_everywhere(window, cx);
        }))
    }

    /// すべてを検索に並べる操作と、そのうち最近使ったものの番号（新しい順）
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
            Some(TabContent::Document(_) | TabContent::Text(_)) | None => {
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
        let view = cx.new(|cx| PaletteView::new(content, window, cx));
        let events = cx.subscribe_in(&view, window, |this, _, event, window, cx| {
            this.palette_event(event, window, cx);
        });
        self.palette = Some(OpenPalette {
            view,
            scope,
            _events: events,
        });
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
            PaletteEvent::RememberChoice { typed, choice } => {
                self.remember_choice(typed, choice.clone(), cx);
            }
        }
    }

    /// すべてを検索で打った文字と選んだ候補を覚え、変わったら保存するよう頼む（[`Self::remember_command`] と同じく
    /// I/O ワーカーで。書けなかったことは、届いたらログに残す。打った文字と候補は書かない）
    fn remember_choice(&mut self, typed: &str, choice: Choice, cx: &mut Context<Self>) {
        if !self.palette_choices.chose(typed, choice) {
            return;
        }
        let writing = self
            .host
            .write_palette_choices(self.palette_choices.clone());
        cx.spawn(async move |_, _| {
            if let Answer::Done(Err(error)) = writing.await {
                log::warn!(
                    "recent.choices_save_failed error={}",
                    crate::logger::value(error)
                );
            }
        })
        .detach();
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
        match open.scope {
            // Vim の `:` を開いていたら、Vim のコマンドラインも閉じる（実行するときは [`Self::submit_ex`]）
            PaletteScope::Ex(view) => {
                view.update(cx, |view, cx| view.cancel_ex_palette(window, cx));
            }
            // テーマを試しに当てていたら、設定のテーマに戻す（選んだときは、設定を変えてから当て直す）
            PaletteScope::Themes => {
                crate::theme::apply(&self.config, window, cx);
            }
            PaletteScope::Files | PaletteScope::Everywhere => {}
        }
        self.focus_selected(window, cx);
        cx.notify();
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
            palette_entries::Run::Document(event) => match self.selected_content().cloned() {
                Some(TabContent::Document(view)) => {
                    view.update(cx, |view, cx| view.send_document(event, window, cx));
                }
                Some(TabContent::Text(tab)) => {
                    tab.update(cx, |tab, cx| match unavailable_in_text_tabs(&event) {
                        Some(command) => tab.tell_unavailable(command, cx),
                        None => tab.send_document(event, window, cx),
                    });
                }
                Some(TabContent::Diff(_)) | None => {}
            },
            palette_entries::Run::Compare(with) => self.compare(with, window, cx),
            palette_entries::Run::File(op) => match self.selected_content().cloned() {
                Some(TabContent::Document(view)) => {
                    view.update(cx, |view, cx| view.file_op(op, window, cx));
                }
                // テキストのタブは、今の文字コードでの読み直しだけ（文字コードを指定して開き直す・アクセス権は、
                // まだこの画面では使えない）
                Some(TabContent::Text(tab)) => tab.update(cx, |tab, cx| match op {
                    FileOp::Reload => tab.reload_file(window, cx),
                    FileOp::Reopen(_) => tab.tell_unavailable("Reopen with Encoding", cx),
                    FileOp::ToggleExecutable => tab.tell_unavailable("Toggle Executable", cx),
                    FileOp::SetMode(_) => tab.tell_unavailable("Permissions", cx),
                }),
                Some(TabContent::Diff(_)) | None => {}
            },
        }
    }

    /// 開いているパレット（描画に載せる）
    pub(super) fn palette_view(&self) -> Option<Entity<PaletteView>> {
        self.palette.as_ref().map(|open| open.view.clone())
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

/// パレットの付帯情報の操作のうち、テキストのタブではまだ使えないものの名前（表とプレビューは、まだこの画面で
/// 見せられない。言語の選び方には表の見せ方も入っている）。使えるなら `None`
fn unavailable_in_text_tabs(event: &DocumentEvent) -> Option<&'static str> {
    match event {
        DocumentEvent::SetOption(VimOption::Table, _) => Some("Table View"),
        DocumentEvent::SetOption(VimOption::Preview, _) => Some("Preview"),
        DocumentEvent::Choose(_) => Some("Language"),
        _ => None,
    }
}
