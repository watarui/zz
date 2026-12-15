//! パレットで選ぶ 3 つの材料集めと、選ばれたことの反映: ファイルの検索（Cmd-P）・すべてを検索・テーマの選択。
//!
//! - ファイルの検索: 開いているタブ・最近使ったファイル・同じフォルダのファイルを候補にしてパレットに渡す。
//!   同じフォルダのファイルは I/O ワーカーに並べてもらい、届いたらパレットが候補に足す。
//!   プレビューのために、候補の中身を読む入口（[`FilePreviews`]。ディスクのファイルは I/O ワーカーで読む）も
//!   一緒に渡す。
//!   選ばれたファイルが開いていればそのタブに移り、開いていなければ新しいタブで開く（[`super::palette_control`]）。
//! - すべてを検索: コマンドの項目と、開いているタブ・最近使ったファイルを渡す（同じフォルダのファイルと
//!   プレビューはない）。選ばれたことの反映はファイルの検索と同じ（[`super::palette_control`]）。
//! - テーマの選択: テーマの名前を渡す。選んでいる行のテーマを試しに当て、決めたらその場で当てて、設定ファイルの
//!   `[theme]` の `preset` に書く（書けなければ知らせて元のテーマに戻す）。Esc などで閉じたら元のテーマに戻す
//!   （[`super::palette_control`]）。
//!
//! 候補の並びとプレビューの切り出しは `zz-core` の [`go_to_file`] と [`search_everywhere`]。ディスクは [`Host`] 越しに読む。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui_kit::{App, Context, Window};
use zz_core::app::go_to_file::{self, Candidate, OpenTab, Source};
use zz_core::app::search_everywhere;
use zz_core::app::tabs::TabId;
use zz_core::config::NonBlank;
use zz_core::i18n::Message;
use zz_core::message;

use super::Workspace;
use super::palette_control::PaletteScope;
use super::tab_slot::TabText;
use crate::host::{Answer, Host};
use crate::palette_view::{PaletteContent, PreviewSource, Previewed};
use crate::tab_content::TabContent;

/// プレビューのために読む先頭の大きさ
const PREVIEW_BYTES: u64 = 64 * 1024;
/// 同じフォルダから拾うファイルの数の上限（大きなフォルダで固まらないように）
const DIRECTORY_LIMIT: usize = 2000;

/// ファイルの検索の候補の中身を読む入口: 開いているタブは保存前の中身、ほかはディスクの先頭
struct FilePreviews {
    host: Arc<dyn Host>,
    tabs: HashMap<TabId, TabText>,
}

impl PreviewSource for FilePreviews {
    fn preview(&self, candidate: &Candidate, cx: &App) -> Previewed {
        match (&candidate.source, &candidate.path) {
            (Source::Tab(id), _) if let Some(text) = self.tabs.get(id) => {
                Previewed::Now(Some(match text {
                    TabText::View(view) => go_to_file::preview_text(&view.read(cx).text(cx)),
                    // 今の世代の全文の写しを借りる（世代ごとに 1 回だけ写す）
                    TabText::Text(tab) => go_to_file::preview_text(&tab.read(cx).whole_text()),
                    TabText::FromSession(text) => go_to_file::preview_text(text),
                    TabText::Loading => go_to_file::preview_text(""),
                }))
            }
            // まだ画面を作っていない保存済みのファイルのタブは、ディスクの先頭（タブは作らない。I/O ワーカーで
            // 読む）
            (_, Some(path)) => {
                let reading = self.host.read_file_head(path, PREVIEW_BYTES);
                Previewed::Later(Box::pin(async move {
                    Some(go_to_file::preview(&reading.await?))
                }))
            }
            (_, None) => Previewed::Now(None),
        }
    }
}

impl Workspace {
    pub(super) fn go_to_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_palette(
            PaletteScope::Files,
            |this, _, cx| {
                let _span = crate::instrument::span("go_to_file.candidates");
                PaletteContent::Files {
                    candidates: this.go_to_file_candidates(cx),
                    directory: this
                        .selected_folder(cx)
                        .map(|dir| this.host.list_folder(&dir, DIRECTORY_LIMIT)),
                    previews: Box::new(FilePreviews {
                        host: this.host.clone(),
                        tabs: this
                            .slots_in_order()
                            .filter_map(|(tab, slot)| Some((tab.id, slot.tab_text()?)))
                            .collect(),
                    }),
                }
            },
            window,
            cx,
        );
    }

    /// すべてを検索を開く（開いていれば閉じる）
    pub(super) fn search_everywhere(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_palette(
            PaletteScope::Everywhere,
            |this, _, cx| {
                let (entries, recent) = this.palette_entries_and_recent(cx);
                let candidates = this.with_open_tabs(cx, |open| {
                    search_everywhere::file_candidates(open, this.recent.paths())
                });
                PaletteContent::Everywhere {
                    entries,
                    recent,
                    candidates,
                    choices: this.palette_choices.clone(),
                }
            },
            window,
            cx,
        );
    }

    pub(super) fn select_theme(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.reread_themes(window, cx);
        self.open_palette(
            PaletteScope::Themes,
            |_, _, cx| theme_choices(cx),
            window,
            cx,
        );
    }

    /// すぐ並べる候補: 開いているタブ（並び順）・最近使ったファイル（選んでいるファイルと同じフォルダのファイルは、
    /// I/O ワーカーが並べてから、パレットが後ろに足す）
    fn go_to_file_candidates(&self, cx: &App) -> Vec<Candidate> {
        self.with_open_tabs(cx, |open| {
            go_to_file::candidates(open, self.recent.paths(), &[])
        })
    }

    /// 開いているタブ（並び順。ID・ファイルの場所・名前）を、候補を作る `make` に渡す
    fn with_open_tabs<R>(&self, cx: &App, make: impl FnOnce(&[OpenTab<'_>]) -> R) -> R {
        let tabs: Vec<(_, Option<PathBuf>, String)> = self
            .slots_in_order()
            .map(|(tab, slot)| (tab.id, slot.path(cx), slot.title(cx)))
            .collect();
        let open: Vec<OpenTab<'_>> = tabs
            .iter()
            .map(|(id, path, title)| OpenTab {
                id: *id,
                path: path.as_deref(),
                title,
            })
            .collect();
        make(&open)
    }

    /// 選んでいる行のテーマを試しに当てる（設定はまだ変えない）
    pub(super) fn preview_theme(
        &mut self,
        name: &NonBlank,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut config = self.config.clone();
        config.theme.preset = name.clone();
        crate::theme::apply(&config, window, cx);
    }

    /// 選んだテーマをその場で全体に当て、設定ファイルに書くよう頼む（I/O ワーカーで。書いた設定ファイルは監視が
    /// 読み直す）。書いたら、選んでいるタブが設定ファイルなら、書き換わったかを確かめさせる（タブに戻ったときと同じ。
    /// パレットを閉じて戻ったときの確かめは、書く前に済んでいる）。書けなければ、知らせて元のテーマに戻す（そのあとに
    /// ほかのテーマを決めていれば、戻さない）
    pub(super) fn choose_theme(
        &mut self,
        name: &NonBlank,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let previous = std::mem::replace(&mut self.config.theme.preset, name.clone());
        self.written_theme = Some(name.clone());
        self.push_config(window, cx);
        self.show_info(&message!("Theme set to {}", name), cx);
        let writing = self.host.write_theme(name.clone());
        let name = name.clone();
        cx.spawn_in(window, async move |this, cx| {
            let Answer::Done(written) = writing.await else {
                return;
            };
            let _ = this.update_in(cx, |this, window, cx| match written {
                Ok(path) => this.recheck_settings_tab(&path, window, cx),
                Err(problem) => this.theme_not_written(&name, previous, &problem, window, cx),
            });
        })
        .detach();
    }

    /// 選んでいるタブ（文書の画面かテキストのタブ）が設定ファイル `path` なら、ディスクで書き換わったかを確かめさせる
    fn recheck_settings_tab(&self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        match self.selected_content().cloned() {
            Some(TabContent::Document(view)) if view.read(cx).path() == Some(path) => {
                view.update(cx, |view, cx| view.returned(window, cx));
            }
            Some(TabContent::Text(tab)) if tab.read(cx).path() == Some(path) => {
                tab.update(cx, |tab, cx| tab.returned(window, cx));
            }
            Some(
                TabContent::Document(_)
                | TabContent::Text(_)
                | TabContent::Loading(_)
                | TabContent::Diff(_),
            )
            | None => {}
        }
    }

    /// 決めたテーマ `name` を設定ファイルに書けなかった: 知らせ、まだそのテーマなら `previous` に戻す
    fn theme_not_written(
        &mut self,
        name: &NonBlank,
        previous: NonBlank,
        problem: &Message,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        log::warn!("config.theme_write_failed");
        log::trace!(
            "config.theme_write_failed problem={}",
            crate::logger::value(problem.to_string())
        );
        if self.written_theme.as_ref() == Some(name) {
            self.written_theme = None;
        }
        if self.config.theme.preset != *name {
            return;
        }
        self.config.theme.preset = previous;
        self.push_config(window, cx);
        self.show_error(
            &message!(
                "Theme not saved (back to {}): {}",
                self.config.theme.preset,
                problem.to_string()
            ),
            cx,
        );
    }

    /// 設定フォルダのテーマを読み直すよう頼み（I/O ワーカーで）、届いたら登録する（テーマの一覧を開いたとき。置いた
    /// ばかりのテーマも選べるように）。読めなかったものは読むときにファイルの名前だけでログに書く
    /// （`theme.load_failed`）。ここでは数だけを debug に、フォルダの名前を含む文面は trace に書く
    pub(super) fn reread_themes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let reading = self.host.read_definitions();
        cx.spawn_in(window, async move |this, cx| {
            let definitions = reading.await;
            let _ = this.update_in(cx, |_, _, cx| {
                let problems = crate::theme::register_read(definitions.themes, cx);
                if !problems.is_empty() {
                    log::debug!(
                        "palette.source_failed source=themes problems={}",
                        problems.len()
                    );
                }
                for problem in problems {
                    log::trace!(
                        "palette.source_failed source=themes problem={}",
                        crate::logger::value(problem.to_string())
                    );
                }
            });
        })
        .detach();
    }
}

/// テーマの一覧: 登録してあるテーマ（起動のとき・設定を読み直したとき・
/// 前に一覧を開いたときに読んだもの。[`Workspace::reread_themes`]）
pub(super) fn theme_choices(cx: &mut App) -> PaletteContent {
    PaletteContent::Themes {
        names: crate::theme::names(cx),
        current: crate::theme::current(cx),
    }
}
