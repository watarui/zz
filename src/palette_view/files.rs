//! ファイルの検索（Cmd-P）。
//!
//! 候補（開いているタブ・最近使ったファイル・同じフォルダのファイル）はウインドウが集めて渡す。同じフォルダの
//! ファイルは I/O ワーカーが並べるので、届いてから候補の後ろに足す（届くまでは、開いているタブと最近使った
//! ファイルだけ）。ここは一覧と、一覧の下のプレビュー（色分けつき）を出し、選ばれたら開いているタブなら
//! [`PaletteEvent::SelectTab`]、そうでなければ [`PaletteEvent::OpenPath`] を返す。
//!
//! 候補の中身はパレットからは読めない（開いているタブの保存前の中身・ディスクのファイル）ので、
//! 読む入口（[`PreviewSource`]）も一緒に受け取る。ディスクのファイルの中身は届いてから出す（届くまでは空）。
//!
//! 打った文字での絞り込みと並べ替えはコマンドの一覧と同じく `zz-core` のあいまい検索
//! （ファイル名・フォルダ・出どころの語と比べる）。一覧が返す行の番号は、並べ替えたあとの何番目か。

use std::path::{Path, PathBuf};

use gpui_kit::assets::IconName;
use gpui_kit::component::{
    ActiveTheme as _, Icon, Sizable as _,
    command::{Command, CommandItem},
    h_flex,
    input::{Editor, EditorState},
};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement as _,
    ParentElement as _, Pixels, Styled as _, Task, TestSupportExt as _, Window, div, px, relative,
};
use zz_core::app::fuzzy::{self, FuzzyQuery, Ranked};
use zz_core::app::go_to_file::{self, Candidate, Preview, Source};

use super::commands::{Colors, Marked};
use super::{OpenContent, PaletteEvent, PaletteView};
use crate::host::HostFuture;
use crate::i18n::t;
use crate::theme::MonoFallbacks as _;

/// プレビューの高さ（ウインドウが低いときは縮める）
const PREVIEW_HEIGHT: f32 = 380.;
const PREVIEW_MIN_HEIGHT: f32 = 80.;
/// 検索欄と一覧の余白を足した高さ（一覧の高さとは別に取る分）
const SEARCH_HEIGHT: f32 = 60.;
/// ステータスバーの高さと、その上に空ける間
const BOTTOM_SPACE: f32 = 28. + 16.;

/// エディタコンポーネントに渡す、色を付けない言語の名前
const PLAIN: &str = "text";

/// 候補の中身を読む入口（ウインドウが用意する）。
///
/// パレットはウインドウの型もタブの画面も知らないので、読み方は trait で受け取る
pub trait PreviewSource {
    /// 候補の中身の先頭。開いているタブなら保存前の中身（すぐ決まる）、ディスクのファイルなら読んでから届く
    fn preview(&self, candidate: &Candidate, cx: &App) -> Previewed;
}

/// 候補の中身の先頭（[`PreviewSource::preview`]）
pub enum Previewed {
    /// すぐ決まった。読めない・出さないなら `None`
    Now(Option<Preview>),
    /// ディスクから読むので、届いてから出す（届くまでプレビューは空）。読めない・出さないなら `None` が届く
    Later(HostFuture<Option<Preview>>),
}

/// 開いているファイルの検索
pub(super) struct Files {
    candidates: Vec<Candidate>,
    /// 候補ごとの、名前に添えるフォルダ（`~/…/`。保存していないタブは空）
    folders: Vec<String>,
    /// 今の入力で並べた候補（並べる順）
    shown: Vec<Ranked>,
    previews: Box<dyn PreviewSource>,
    /// プレビューしている候補（[`Self::candidates`] の何番目か）
    previewing: Option<usize>,
    /// プレビュー（エディタコンポーネントを読み取り専用で使い、言語の色分けをそのまま借りる）
    editor: Entity<EditorState>,
    /// 読んでいるプレビュー（届いたら出す。ほかの候補を選んだら捨てる）
    reading: Option<Task<()>>,
    /// 並べている同じフォルダのファイル（届いたら候補に足す。パレットを閉じたら捨てる）
    _listing: Option<Task<()>>,
}

impl Files {
    /// 先頭の候補をプレビューに出した状態で作る。`directory` は並べている同じフォルダのファイル（届いたら候補に足す）
    pub(super) fn new(
        candidates: Vec<Candidate>,
        previews: Box<dyn PreviewSource>,
        directory: Option<HostFuture<Vec<PathBuf>>>,
        window: &mut Window,
        cx: &mut Context<PaletteView>,
    ) -> Self {
        let editor = cx.new(|cx| {
            let mut editor = EditorState::new(window, cx)
                .language(PLAIN)
                .line_number(true)
                // 長い行は折り返さない（行の頭がそろって、ファイルの形が分かりやすい）
                .soft_wrap(false);
            editor.set_readonly(true, cx);
            editor
        });
        let folders = candidates.iter().map(folder).collect();
        let listing = directory.map(|listing| {
            cx.spawn_in(window, async move |this, cx| {
                let directory = listing.await;
                let _ = this.update_in(cx, |this, window, cx| {
                    this.add_directory(&directory, window, cx);
                });
            })
        });
        let mut files = Self {
            candidates,
            folders,
            shown: Vec::new(),
            previews,
            previewing: None,
            editor,
            reading: None,
            _listing: listing,
        };
        files.narrow("");
        files.show_preview(0, window, cx);
        files
    }

    /// 同じフォルダのファイルを候補の後ろに足し、`query` で並べ直す。並べた `selected` 行目で選んでいた候補が、
    /// 並べ直したあとに何行目かを返す（選んでいなければ先頭）
    pub(super) fn add_directory(
        &mut self,
        directory: &[PathBuf],
        query: &str,
        selected: Option<usize>,
    ) -> usize {
        let chosen = selected.and_then(|row| self.index_at(row));
        go_to_file::add_directory(&mut self.candidates, directory);
        let known = self.folders.len();
        self.folders
            .extend(self.candidates.iter().skip(known).map(folder));
        self.narrow(query);
        chosen
            .and_then(|index| self.shown.iter().position(|ranked| ranked.index == index))
            .unwrap_or(0)
    }

    /// 打った文字で絞り込み、一致の良い順に並べ直す（同点なら元の順: 開いているタブ・最近使ったもの・同じフォルダ）
    pub(super) fn narrow(&mut self, query: &str) {
        let texts: Vec<Vec<&str>> = self
            .candidates
            .iter()
            .zip(&self.folders)
            .map(|(candidate, folder)| texts(candidate, folder))
            .collect();
        self.shown = fuzzy::rank(&FuzzyQuery::new(query), &texts, &[]);
    }

    /// 並べた候補が 1 つでもあるか（なければプレビューを隠す）
    pub(super) fn has_candidates(&self) -> bool {
        !self.shown.is_empty()
    }

    /// 並べた `row` 行目の候補（[`Self::candidates`] の何番目か）
    fn index_at(&self, row: usize) -> Option<usize> {
        self.shown.get(row).map(|ranked| ranked.index)
    }

    /// `row` 行目で決めたときのイベント（開いていればそのタブ、なければ新しいタブで開く）
    pub(super) fn chosen(&self, row: usize) -> Option<PaletteEvent> {
        open_event(self.candidates.get(self.index_at(row)?)?)
    }

    /// 並べた `row` 行目の候補をプレビューに出す（出している候補なら何もしない）。ディスクのファイルは、届くまで空に
    /// しておき、届いたときにまだその候補を選んでいれば出す
    pub(super) fn show_preview(
        &mut self,
        row: usize,
        window: &mut Window,
        cx: &mut Context<PaletteView>,
    ) {
        let Some(index) = self.index_at(row) else {
            return;
        };
        if self.previewing == Some(index) {
            return;
        }
        self.previewing = Some(index);
        self.reading = None;
        let Some(candidate) = self.candidates.get(index) else {
            self.set_preview(None, PLAIN.to_string(), window, cx);
            return;
        };
        let language = candidate
            .path
            .as_deref()
            .map_or_else(|| PLAIN.to_string(), preview_language);
        match self.previews.preview(candidate, cx) {
            Previewed::Now(preview) => self.set_preview(preview, language, window, cx),
            Previewed::Later(reading) => {
                // 前の候補の中身を残さない
                self.set_preview(None, PLAIN.to_string(), window, cx);
                self.reading = Some(cx.spawn_in(window, async move |this, cx| {
                    let preview = reading.await;
                    let _ = this.update_in(cx, |this, window, cx| {
                        if let OpenContent::Files(files) = &mut this.content
                            && files.previewing == Some(index)
                        {
                            files.set_preview(preview, language, window, cx);
                            cx.notify();
                        }
                    });
                }));
            }
        }
    }

    /// プレビューに中身を出す（`None` なら空）
    fn set_preview(
        &self,
        preview: Option<Preview>,
        language: String,
        window: &mut Window,
        cx: &mut App,
    ) {
        let (text, language) = match preview {
            Some(Preview::Text(lines)) => (lines.join("\n"), language),
            Some(Preview::Binary) => (
                t("(Not text, so there is no preview)").to_string(),
                PLAIN.to_string(),
            ),
            None => (String::new(), PLAIN.to_string()),
        };
        self.editor.update(cx, |editor, cx| {
            editor.set_highlighter(language, cx);
            editor.set_value(text, window, cx);
        });
    }

    /// プレビューに出している文字（テストで確かめる）
    #[cfg(test)]
    pub(super) fn preview_text(&self, cx: &App) -> String {
        self.editor.read(cx).value().to_string()
    }

    /// 候補の行に出すファイル名とフォルダと、それぞれの強調する文字
    fn marked(&self, ranked: &Ranked) -> Option<(Marked, Marked)> {
        let candidate = self.candidates.get(ranked.index)?;
        let folder = self.folders.get(ranked.index)?;
        Some((
            Marked::new(candidate.name.clone(), &ranked.positions, 0),
            Marked::new(folder.clone(), &ranked.positions, 1),
        ))
    }

    /// 並べている行のファイル名とフォルダ（強調する文字を `[…]` で囲む。並べる順）
    #[cfg(test)]
    pub(super) fn marked_rows(&self) -> Vec<String> {
        self.shown
            .iter()
            .filter_map(|ranked| self.marked(ranked))
            .map(|(name, folder)| Marked::bracketed_row(&name, &folder, None))
            .collect()
    }

    pub(super) fn list(&self, command: Command, colors: Colors) -> AnyElement {
        let items = self.shown.iter().filter_map(|ranked| {
            let candidate = self.candidates.get(ranked.index)?;
            let (name, folder) = self.marked(ranked)?;
            let icon = match candidate.source {
                Source::Tab(_) => IconName::File,
                Source::Recent => IconName::Clock,
                Source::Directory => IconName::Folder,
            };
            Some(
                CommandItem::new()
                    .label(candidate.name.clone())
                    .child(move |_, _| {
                        h_flex()
                            .w_full()
                            .gap_2()
                            .child(div().flex_shrink_0().child(name.styled(colors.matched())))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_xs()
                                    .text_color(colors.muted)
                                    .child(folder.styled(colors.matched())),
                            )
                            .child(
                                Icon::new(icon)
                                    .xsmall()
                                    .text_color(colors.muted)
                                    .flex_shrink_0(),
                            )
                    }),
            )
        });
        command
            .items(items)
            .filterable(false)
            .placeholder(t("Search files (open tabs, recent files, same folder)"))
            .into_any_element()
    }

    /// 一覧の下のプレビュー
    pub(super) fn render_preview(&self, height: Pixels, cx: &App) -> AnyElement {
        let theme = cx.theme();
        div()
            .id("go-to-file-preview")
            .w_full()
            .h(height)
            .border_t_1()
            .border_color(theme.border)
            .bg(theme.background)
            .child(
                // エディタコンポーネントは描くたびに読み取り専用かを入れ直すので、ここでも渡す
                // （作るときの `set_readonly` だけでは、描いたあとに編集できる状態に戻る）
                Editor::new(&self.editor)
                    .readonly(true)
                    .bordered(false)
                    .h(relative(1.))
                    .text_xs()
                    .font_weight(crate::theme::mono_font_weight(cx))
                    .mono_fallbacks(cx),
            )
            // 出している / 隠しているかを、画面を出さないテストで確かめられるように
            .test_support()
            .into_any_element()
    }
}

/// 候補を選んだときのイベント（開いていればそのタブ、なければ新しいタブで開く。すべてを検索も使う）
pub(super) fn open_event(candidate: &Candidate) -> Option<PaletteEvent> {
    match (&candidate.source, &candidate.path) {
        (Source::Tab(id), _) => Some(PaletteEvent::SelectTab(*id)),
        (_, Some(path)) => Some(PaletteEvent::OpenPath(path.clone())),
        (_, None) => None,
    }
}

/// 候補の名前に添えるフォルダ（`~/…/`。保存していないタブは空。すべてを検索も使う）
pub(super) fn folder(candidate: &Candidate) -> String {
    candidate
        .path
        .as_deref()
        .and_then(Path::parent)
        .map_or_else(String::new, |dir| {
            format!("{}/", crate::paths::abbreviate_home(dir))
        })
}

/// あいまい検索で比べる文字列: ファイル名・フォルダ（[`folder`]）・出どころの語（この順。すべてを検索も使う）
pub(super) fn texts<'a>(candidate: &'a Candidate, folder: &'a str) -> Vec<&'a str> {
    vec![
        candidate.name.as_str(),
        folder,
        source_keyword(&candidate.source),
    ]
}

/// 出どころで探すための語（`tab` と打てば開いているタブ、など）
fn source_keyword(source: &Source) -> &'static str {
    match source {
        Source::Tab(_) => "tab",
        Source::Recent => "recent",
        Source::Directory => "folder",
    }
}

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

/// プレビューの高さ。ステータスバーの少し上で止まるよう、ウインドウの高さに合わせて縮める
/// （`list_height` は一覧の高さの上限。[`super::list_height`]）
pub(super) fn preview_height(window_height: Pixels, top: Pixels, list_height: Pixels) -> Pixels {
    let room = window_height - top - list_height - px(SEARCH_HEIGHT + BOTTOM_SPACE);
    room.min(px(PREVIEW_HEIGHT)).max(px(PREVIEW_MIN_HEIGHT))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 一覧の高さ（rem が 16px の Retina の Mac）
    const LIST: Pixels = px(284.);

    #[test]
    fn the_preview_is_full_height_in_a_tall_window() {
        assert_eq!(preview_height(px(1080.), px(44.), LIST), px(PREVIEW_HEIGHT));
    }

    /// 低いウインドウでは、ステータスバーの少し上で止まるよう縮める
    #[test]
    fn the_preview_shrinks_to_stop_above_the_status_bar() {
        let top = px(44.);
        let window = top + LIST + px(SEARCH_HEIGHT + BOTTOM_SPACE + 200.);
        assert_eq!(preview_height(window, top, LIST), px(200.));
    }

    /// とても低いウインドウでも、少しは見せる（ステータスバーに重なっても）
    #[test]
    fn the_preview_keeps_a_minimum_height() {
        assert_eq!(
            preview_height(px(300.), px(44.), LIST),
            px(PREVIEW_MIN_HEIGHT)
        );
    }
}
