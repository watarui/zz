//! パレットで選ぶ 3 つの材料集めと、選ばれたことの反映: ファイルの検索（Cmd-P）・すべてを検索・テーマの選択。
//!
//! - ファイルの検索: 開いているタブ・最近使ったファイル・同じフォルダのファイルを候補にしてパレットに渡す。
//!   同じフォルダのファイルは I/O ワーカーに並べてもらい、届いたらパレットが候補に足す。
//!   プレビューのために、候補の中身を読む入口（[`FilePreviews`]。ディスクのファイルは I/O ワーカーで読む）も
//!   一緒に渡す。
//!   選ばれたファイルが開いていればそのタブに移り、開いていなければ新しいタブで開く（[`super::palette_control`]）。
//! - すべてを検索: コマンドパレットと同じ項目と、開いているタブ・最近使ったファイルを渡す（同じフォルダのファイルと
//!   プレビューはない）。選ばれたことの反映はコマンドパレット・ファイルの検索と同じ（[`super::palette_control`]）。
//! - テーマの選択: テーマの名前を渡す。選んでいる行のテーマを試しに当て、決めたら状態ファイルに書く（zz は
//!   設定ファイルを書き換えない。設定ファイルに `theme.preset` が書いてあれば、そちらが勝つので、設定ファイルの
//!   テーマに戻して知らせる）。Esc などで閉じたら元のテーマに戻す（[`super::palette_control`]）。
//!
//! 候補の並びとプレビューの切り出しは `zz-core` の [`go_to_file`] と [`search_everywhere`]。ディスクは [`Host`] 越しに読む。

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::{App, Context, Window};
use zz_core::app::go_to_file::{self, Candidate, OpenTab, Source};
use zz_core::app::search_everywhere;
use zz_core::app::setup::SetupChoice;
use zz_core::app::tabs::TabId;
use zz_core::config::NonBlank;
use zz_core::message;

use super::Workspace;
use super::config_watch::{Saved, SavedBy};
use super::palette_control::PaletteScope;
use super::tab_slot::TabText;
use crate::host::Host;
use crate::palette_view::{PaletteContent, PreviewSource, Previewed};

/// プレビューのために読む先頭の大きさ
const PREVIEW_BYTES: u64 = 64 * 1024;
/// 同じフォルダから拾うファイルの数の上限（大きなフォルダで固まらないように）
const DIRECTORY_LIMIT: usize = 2000;

/// ファイルの検索の候補の中身を読む入口: 開いているタブは保存前の中身、ほかはディスクの先頭。機微なタブと、機微な
/// 定義に当たるファイル（パスか、ディスクから読んだ先頭・保存しておいた本文の 1 行目で当たるもの）は、中身を出さない
/// （素の本文には、伏せる項目の値も出る）。
///
/// プレビューを出すのは選んだ 1 件だけなので、ここは解いたパスの表の解いたパス（リンクの先）でも当てる
/// （[`crate::languages::detect_path_with_real_path`]。リンクの先だけが機微な定義に当たるファイルの中身を出さない。
/// 表を引くのは機微な定義があって字面で当たらないときだけで、ファイルシステムには触らない）。候補の一覧そのものは
/// 字面だけで当てる（打つたびに何十件も引くので表も引かない）
struct FilePreviews {
    host: Arc<dyn Host>,
    tabs: HashMap<TabId, TabText>,
}

impl PreviewSource for FilePreviews {
    fn preview(&self, candidate: &Candidate, cx: &App) -> Previewed {
        if candidate
            .path
            .as_deref()
            .is_some_and(|path| crate::languages::detect_path_with_real_path(path).is_sensitive())
        {
            return Previewed::Now(None);
        }
        match (&candidate.source, &candidate.path) {
            (Source::Tab(id), _) if let Some(text) = self.tabs.get(id) => {
                Previewed::Now(match text {
                    TabText::View(view) => {
                        let view = view.read(cx);
                        (!view.is_sensitive()).then(|| go_to_file::preview_text(&view.text(cx)))
                    }
                    // 画面を作れば 1 行目で機微なタブになる本文もあるので、パスのあるタブは本文でも当て直す
                    TabText::FromSession(text) => (!candidate
                        .path
                        .as_deref()
                        .is_some_and(|path| crate::languages::detect(path, text).is_sensitive()))
                    .then(|| go_to_file::preview_text(text)),
                    TabText::Sensitive => None,
                })
            }
            // まだ画面を作っていない保存済みのファイルのタブは、ディスクの先頭（タブは作らない。I/O ワーカーで
            // 読む）。1 行目だけで機微な定義に当たるファイルもあるので、読んだ先頭でも当て直す（タブで開くときと
            // 同じ判定）
            (_, Some(path)) => {
                let reading = self.host.read_file_head(path, PREVIEW_BYTES);
                let path = path.clone();
                Previewed::Later(Box::pin(async move {
                    let bytes = reading.await?;
                    (!crate::languages::detect(&path, &String::from_utf8_lossy(&bytes))
                        .is_sensitive())
                    .then(|| go_to_file::preview(&bytes))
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

    /// 選んだテーマをその場で全体に当てて、状態ファイルに書く（[`Self::save_choices`]）。設定ファイルに違う
    /// `theme.preset` が書いてあれば、そちらが勝つので、設定ファイルのテーマに戻して知らせる
    pub(super) fn choose_theme(
        &mut self,
        name: &NonBlank,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.config.theme.preset = name.clone();
        self.push_config(window, cx);
        let choices = vec![SetupChoice::Theme(name.as_str().into())];
        let name = name.clone();
        self.save_choices(
            choices,
            SavedBy::Theme,
            window,
            cx,
            move |this, saved, _, cx| match saved {
                Saved::Failed(message) => this.show_error(&message, cx),
                Saved::Written(Some(precedence)) => this.show_info(&precedence, cx),
                Saved::Written(None) => this.show_info(&message!("Theme set to {}", name), cx),
            },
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
                        crate::logger::value(crate::i18n::render(&problem))
                    );
                }
            });
        })
        .detach();
    }
}

/// テーマの一覧（テーマの選択と、初期設定の 3 つ目）: 登録してあるテーマ（起動のとき・設定を読み直したとき・
/// 前に一覧を開いたときに読んだもの。[`Workspace::reread_themes`]）
pub(super) fn theme_choices(cx: &mut App) -> PaletteContent {
    PaletteContent::Themes {
        names: crate::theme::names(cx),
        current: crate::theme::current(cx),
    }
}
