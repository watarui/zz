//! パレットで選ぶ 2 つの材料集めと、選ばれたことの反映: ファイルの検索（Cmd-P）とテーマの選択。
//!
//! - ファイルの検索: 開いているタブ・最近使ったファイル・同じフォルダのファイルを候補にしてパレットに渡す。
//!   プレビューのために、候補の中身を読む入口（[`FilePreviews`]）も一緒に渡す。
//!   選ばれたファイルが開いていればそのタブに移り、開いていなければ新しいタブで開く（[`super::palette_control`]）。
//! - テーマの選択: テーマの名前を渡す。選んでいる行のテーマを試しに当て、決めたら設定ファイルの
//!   `theme.preset` に書く。Esc などで閉じたら元のテーマに戻す（[`super::palette_control`]）。
//!
//! 候補の並びとプレビューの切り出しは `zz-core` の [`file_finder`]。ディスクは [`Host`] 越しに読む。

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::{App, Context, Window};
use zz_core::app::file_finder::{self, Candidate, OpenTab, Preview, Source};
use zz_core::app::tabs::TabId;
use zz_core::config::NonBlank;

use super::Workspace;
use super::palette_control::PaletteScope;
use super::tab_slot::TabText;
use crate::host::Host;
use crate::i18n::tf;
use crate::palette_view::{PaletteContent, PreviewSource};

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
    fn preview(&self, candidate: &Candidate, cx: &App) -> Option<Preview> {
        match (&candidate.source, &candidate.path) {
            (Source::Tab(id), _) if self.tabs.contains_key(id) => match self.tabs.get(id)? {
                TabText::View(view) => Some(file_finder::preview_text(&view.read(cx).text(cx))),
                TabText::FromSession(text) => Some(file_finder::preview_text(text)),
            },
            // まだ画面を作っていない保存済みのファイルのタブは、ディスクの先頭（タブは作らない）
            (_, Some(path)) => self
                .host
                .read_head(path, PREVIEW_BYTES)
                .map(|bytes| file_finder::preview(&bytes)),
            (_, None) => None,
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

    pub(super) fn select_theme(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_palette(
            PaletteScope::Themes,
            |_, _, cx| {
                // 設定フォルダに置いたばかりのテーマも選べるように、開くたびに読み直す
                for problem in crate::theme::load(cx) {
                    log::warn!("{problem}");
                }
                PaletteContent::Themes {
                    names: crate::theme::names(cx),
                    current: crate::theme::current(cx),
                }
            },
            window,
            cx,
        );
    }

    /// 候補: 開いているタブ（並び順）・最近使ったファイル・選んでいるファイルと同じフォルダのファイル
    fn go_to_file_candidates(&self, cx: &App) -> Vec<Candidate> {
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
        let directory = self
            .selected_folder(cx)
            .map_or_else(Vec::new, |dir| self.host.list_files(&dir, DIRECTORY_LIMIT));
        file_finder::candidates(&open, self.recent.paths(), &directory)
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

    /// 選んだテーマを設定ファイルに書く（書いたら設定の読み直しで全体に当たる）
    pub(super) fn choose_theme(
        &mut self,
        name: &NonBlank,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.config.theme.preset = name.clone();
        self.push_config(window, cx);
        match self
            .host
            .set_config_string("theme", "preset", name.as_str())
        {
            Ok(()) => self.show_info(tf!("Theme set to {}", name), cx),
            Err(error) => self.show_error(
                tf!("Cannot write the theme to the settings file: {}", error),
                cx,
            ),
        }
    }
}
