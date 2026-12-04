//! パレットのコンポーネントを使う 2 つの選択: ファイルの検索（Cmd-P）とテーマの選択。
//!
//! - ファイルの検索: 開いているタブ・最近使ったファイル・同じフォルダのファイルから探し、一覧の下にプレビュー（色分けつき）を出す。
//!   選んだファイルが開いていればそのタブに移り、開いていなければ新しいタブで開く。
//! - テーマの選択: 選んでいる行のテーマを試しに当て、決めたら設定ファイルの `theme.preset` に書く。
//!   Esc などで閉じたら元のテーマに戻す。
//!
//! 候補の並びとプレビューの切り出しは `zz-core` の [`finder`]。ここはディスクとタブから材料を集める。

use crate::i18n::{t, tf};
use std::io::Read as _;
use std::path::{Path, PathBuf};

use gpui_kit::assets::IconName;
use gpui_kit::component::{
    ActiveTheme as _, Icon, Sizable as _,
    command::CommandItem,
    h_flex,
    input::{Editor, EditorState},
};
use gpui_kit::{
    AnyElement, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement as _,
    ParentElement as _, Pixels, SharedString, Styled as _, Window, div, px, relative,
};
use zz_core::app::finder::{self, Candidate, OpenTab, Preview, Source};
use zz_core::app::tabs::TabsEvent;
use zz_core::config::NonBlank;

use super::{CommandState, PaletteKind, Workspace};

/// プレビューのために読む先頭の大きさ
const PREVIEW_BYTES: u64 = 64 * 1024;
/// 同じフォルダから拾うファイルの数の上限（大きなフォルダで固まらないように）
const DIRECTORY_LIMIT: usize = 2000;
/// 一覧の高さ
const LIST_HEIGHT: f32 = 300.;
/// プレビューの高さ（ウインドウが低いときは縮める）
const PREVIEW_HEIGHT: f32 = 380.;
const PREVIEW_MIN_HEIGHT: f32 = 80.;
/// 検索欄と一覧の余白を足した高さ（一覧の高さとは別に取る分）
const SEARCH_HEIGHT: f32 = 60.;
/// ステータスバーの高さと、その上に空ける間
const BOTTOM_SPACE: f32 = 28. + 16.;

/// エディタコンポーネントに渡す、色を付けない言語の名前
const PLAIN: &str = "text";

/// プレビューのエディタコンポーネントに渡す言語名。
///
/// プレビューは 1 つのエディタコンポーネントを使い回す。ハイライトを差し込むと Tree-sitter の色が
/// 使えなくなるので、Tree-sitter の文法がある言語だけ色を付け、ほか（表・ルールの言語）は色なしで見せる
fn preview_language(path: &Path) -> String {
    crate::languages::detect_path(path)
        .grammar()
        .unwrap_or(PLAIN)
        .to_string()
}

/// 開いているファイルの検索
pub(super) struct Files {
    candidates: Vec<Candidate>,
    /// プレビューしている行
    shown: Option<usize>,
    /// プレビュー（エディタコンポーネントを読み取り専用で使い、言語の色分けをそのまま借りる）
    editor: Entity<EditorState>,
}

/// 開いているテーマの選択
pub(super) struct Themes {
    names: Vec<SharedString>,
    /// 開いたときに当たっていたテーマ（印を付ける）
    current: SharedString,
}

impl Workspace {
    pub(super) fn toggle_file_finder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_palette(
            |kind| matches!(kind, PaletteKind::Files(_)),
            |this, window, cx| {
                let editor = cx.new(|cx| {
                    let mut editor = EditorState::new(window, cx)
                        .language(PLAIN)
                        .line_number(true)
                        // 長い行は折り返さない（行の頭がそろって、ファイルの形が分かりやすい）
                        .soft_wrap(false);
                    editor.set_readonly(true, cx);
                    editor
                });
                let mut files = Files {
                    candidates: this.finder_candidates(cx),
                    shown: None,
                    editor,
                };
                this.show_preview(&mut files, 0, window, cx);
                PaletteKind::Files(files)
            },
            window,
            cx,
        );
    }

    pub(super) fn toggle_theme_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_palette(
            |kind| matches!(kind, PaletteKind::Themes(_)),
            |_, _, cx| {
                // 設定フォルダに置いたばかりのテーマも選べるように、開くたびに読み直す
                for problem in crate::theme::load(cx) {
                    log::warn!("{problem}");
                }
                PaletteKind::Themes(Themes {
                    names: crate::theme::names(cx),
                    current: crate::theme::current(cx),
                })
            },
            window,
            cx,
        );
    }

    /// 候補: 開いているタブ（並び順）・最近使ったファイル・選んでいるファイルと同じフォルダのファイル
    fn finder_candidates(&self, cx: &Context<Self>) -> Vec<Candidate> {
        let tabs: Vec<(_, Option<PathBuf>, String)> = self
            .tabs
            .tabs()
            .iter()
            .filter_map(|tab| {
                let pane = self.views.get(&tab.id)?;
                let path = pane
                    .document()
                    .and_then(|view| view.read(cx).path().map(Path::to_path_buf));
                Some((tab.id, path, pane.title(cx)))
            })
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
            .active()
            .and_then(|view| view.read(cx).path()?.parent().map(Path::to_path_buf))
            .map_or_else(Vec::new, |dir| directory_files(&dir));
        finder::candidates(&open, self.recent.paths(), &directory)
    }

    /// 候補のプレビューの中身と言語。開いているタブは保存前の中身を出す
    fn preview_of(
        &self,
        files: &Files,
        row: usize,
        cx: &Context<Self>,
    ) -> Option<(Preview, String)> {
        let candidate = files.candidates.get(row)?;
        let language = candidate
            .path
            .as_deref()
            .map_or_else(|| PLAIN.to_string(), preview_language);
        let preview = match (&candidate.source, &candidate.path) {
            (Source::Tab(id), _) => {
                let view = self.views.get(id)?.document()?;
                finder::preview_text(&view.read(cx).text(cx))
            }
            (_, Some(path)) => read_preview(path)?,
            (_, None) => return None,
        };
        Some((preview, language))
    }

    /// `row` の候補をプレビューに出す（出している行なら何もしない）
    fn show_preview(
        &self,
        files: &mut Files,
        row: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if files.shown == Some(row) {
            return;
        }
        files.shown = Some(row);
        let (text, language) = match self.preview_of(files, row, cx) {
            Some((Preview::Text(lines), language)) => (lines.join("\n"), language),
            Some((Preview::Binary, _)) => (
                t("(Not text, so there is no preview)").to_string(),
                PLAIN.to_string(),
            ),
            None => (String::new(), PLAIN.to_string()),
        };
        files.editor.update(cx, |editor, cx| {
            editor.set_highlighter(language, cx);
            editor.set_value(text, window, cx);
        });
    }

    fn preview_file(&mut self, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mut palette) = self.palette.take() else {
            return;
        };
        if let PaletteKind::Files(files) = &mut palette.kind {
            self.show_preview(files, row, window, cx);
        }
        self.palette = Some(palette);
        cx.notify();
    }

    /// 選んだファイル: 開いていればそのタブ、なければ新しいタブで開く
    pub(super) fn run_file(
        &mut self,
        files: Files,
        row: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(candidate) = files.candidates.into_iter().nth(row) else {
            return;
        };
        match (candidate.source, candidate.path) {
            (Source::Tab(id), _) => self.send(TabsEvent::Select(id), window, cx),
            (_, Some(path)) => self.open_path(&path, window, cx),
            (_, None) => {}
        }
    }

    /// 選んでいる行のテーマを試しに当てる（設定はまだ変えない）
    fn preview_theme(&mut self, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(PaletteKind::Themes(themes)) = self.palette.as_ref().map(|p| &p.kind) else {
            return;
        };
        let Some(name) = themes.names.get(row).and_then(|name| NonBlank::parse(name)) else {
            return;
        };
        let mut config = self.config.clone();
        config.theme.preset = name;
        crate::theme::apply(&config, window, cx);
    }

    /// 選んだテーマを設定ファイルに書く（書いたら設定の読み直しで全体に当たる）
    pub(super) fn run_theme(
        &mut self,
        themes: &Themes,
        row: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(name) = themes.names.get(row) else {
            return;
        };
        if let Some(preset) = NonBlank::parse(name) {
            self.config.theme.preset = preset;
        }
        self.push_config(window, cx);
        let result = crate::config_file::set_string("theme", "preset", name);
        if let Some(view) = self.active().cloned() {
            let (text, error) = match result {
                Ok(()) => (tf!("Theme set to {}", name), false),
                Err(error) => (
                    tf!("Cannot write the theme to the settings file: {}", error),
                    true,
                ),
            };
            view.update(cx, |view, cx| view.show_message(text, error, cx));
        }
    }

    pub(super) fn file_list(
        state: &Entity<CommandState>,
        files: &Files,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let items = files.candidates.iter().map(|candidate| {
            let name = candidate.name.clone();
            let folder = candidate
                .path
                .as_deref()
                .and_then(Path::parent)
                .map(|dir| format!("{}/", crate::paths::abbreviate_home(dir)));
            let (icon, keyword) = match candidate.source {
                Source::Tab(_) => (IconName::File, "tab"),
                Source::Recent => (IconName::Clock, "recent"),
                Source::Directory => (IconName::Folder, "folder"),
            };
            CommandItem::new()
                .label(name.clone())
                .keywords(folder.clone().into_iter().chain([keyword.to_string()]))
                .child(move |_, _| {
                    h_flex()
                        .w_full()
                        .gap_2()
                        .child(div().flex_shrink_0().child(name.clone()))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_xs()
                                .text_color(muted)
                                .child(folder.clone().unwrap_or_default()),
                        )
                        .child(Icon::new(icon).xsmall().text_color(muted).flex_shrink_0())
                })
        });
        let preview = cx.entity().downgrade();
        Self::palette_command(state, cx)
            .items(items)
            .placeholder(t("Search files (open tabs, recent files, same folder)"))
            .max_h(px(LIST_HEIGHT))
            .on_select(move |index, window, cx| {
                let _ = preview.update(cx, |this, cx| this.preview_file(index.row, window, cx));
            })
            .into_any_element()
    }

    pub(super) fn theme_list(
        state: &Entity<CommandState>,
        themes: &Themes,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let items = themes.names.iter().map(|name| {
            CommandItem::new()
                .label(name.clone())
                .checked(*name == themes.current)
        });
        let preview = cx.entity().downgrade();
        Self::palette_command(state, cx)
            .items(items)
            .placeholder(t("Select Theme"))
            .on_select(move |index, window, cx| {
                let _ = preview.update(cx, |this, cx| this.preview_theme(index.row, window, cx));
            })
            .into_any_element()
    }
}

/// 一覧の下のプレビュー
/// プレビューの高さ。ステータスバーの少し上で止まるよう、ウインドウの高さに合わせて縮める
pub(super) fn preview_height(window_height: Pixels, top: Pixels) -> Pixels {
    let room = window_height - top - px(LIST_HEIGHT + SEARCH_HEIGHT + BOTTOM_SPACE);
    room.min(px(PREVIEW_HEIGHT)).max(px(PREVIEW_MIN_HEIGHT))
}

pub(super) fn render_preview(files: &Files, height: Pixels, cx: &Context<Workspace>) -> AnyElement {
    let theme = cx.theme();
    div()
        .id("finder-preview")
        .w_full()
        .h(height)
        .border_t_1()
        .border_color(theme.border)
        .bg(theme.background)
        .child(
            Editor::new(&files.editor)
                .bordered(false)
                .h(relative(1.))
                .text_xs(),
        )
        .into_any_element()
}

/// フォルダの中のファイル（フォルダは除く。多すぎる分は捨てる）
fn directory_files(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
        .map(|entry| entry.path())
        .take(DIRECTORY_LIMIT)
        .collect()
}

/// ファイルの先頭を読んでプレビューにする。読めなければ `None`
fn read_preview(path: &Path) -> Option<Preview> {
    let file = std::fs::File::open(path).ok()?;
    let mut bytes = Vec::new();
    file.take(PREVIEW_BYTES).read_to_end(&mut bytes).ok()?;
    Some(finder::preview(&bytes))
}
