//! ファイルの検索（Cmd-P）。
//!
//! 候補（開いているタブ・最近使ったファイル・同じフォルダのファイル）はウインドウが集めて渡す。
//! ここは一覧と、一覧の下のプレビュー（色分けつき）を出し、選ばれたら開いているタブなら
//! [`PaletteEvent::SelectTab`]、そうでなければ [`PaletteEvent::OpenPath`] を返す。
//!
//! 候補の中身はパレットからは読めない（開いているタブの保存前の中身・ディスクのファイル）ので、
//! 読む入口（[`PreviewSource`]）も一緒に受け取る。

use std::path::Path;

use gpui_kit::assets::IconName;
use gpui_kit::component::{
    ActiveTheme as _, Icon, Sizable as _,
    command::{Command, CommandItem},
    h_flex,
    input::{Editor, EditorState},
};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement as _,
    ParentElement as _, Pixels, Styled as _, TestSupportExt as _, Window, div, px, relative,
};
use zz_core::app::finder::{Candidate, Preview, Source};

use super::{PaletteEvent, PaletteView};
use crate::i18n::t;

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

/// 候補の中身を読む入口（ウインドウが用意する）。
///
/// パレットはウインドウの型もタブの画面も知らないので、読み方は trait で受け取る
pub trait PreviewSource {
    /// 候補の中身の先頭。開いているタブなら保存前の中身。読めなければ `None`
    fn preview(&self, candidate: &Candidate, cx: &App) -> Option<Preview>;
}

/// 開いているファイルの検索
pub(super) struct Files {
    candidates: Vec<Candidate>,
    previews: Box<dyn PreviewSource>,
    /// プレビューしている行
    shown: Option<usize>,
    /// プレビュー（エディタコンポーネントを読み取り専用で使い、言語の色分けをそのまま借りる）
    editor: Entity<EditorState>,
}

impl Files {
    /// 先頭の候補をプレビューに出した状態で作る
    pub(super) fn new(
        candidates: Vec<Candidate>,
        previews: Box<dyn PreviewSource>,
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
        let mut files = Self {
            candidates,
            previews,
            shown: None,
            editor,
        };
        files.show_preview(0, window, cx);
        files
    }

    /// `row` 行目で決めたときのイベント（開いていればそのタブ、なければ新しいタブで開く）
    pub(super) fn chosen(&self, row: usize) -> Option<PaletteEvent> {
        let candidate = self.candidates.get(row)?;
        match (&candidate.source, &candidate.path) {
            (Source::Tab(id), _) => Some(PaletteEvent::SelectTab(*id)),
            (_, Some(path)) => Some(PaletteEvent::OpenPath(path.clone())),
            (_, None) => None,
        }
    }

    /// `row` の候補をプレビューに出す（出している行なら何もしない）
    pub(super) fn show_preview(&mut self, row: usize, window: &mut Window, cx: &mut App) {
        if self.shown == Some(row) {
            return;
        }
        self.shown = Some(row);
        let candidate = self.candidates.get(row);
        let language = candidate
            .and_then(|candidate| candidate.path.as_deref())
            .map_or_else(|| PLAIN.to_string(), preview_language);
        let (text, language) = match candidate.and_then(|c| self.previews.preview(c, cx)) {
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

    pub(super) fn list(&self, command: Command, muted: gpui_kit::Hsla) -> AnyElement {
        let items = self.candidates.iter().map(|candidate| {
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
        command
            .items(items)
            .placeholder(t("Search files (open tabs, recent files, same folder)"))
            .max_h(px(LIST_HEIGHT))
            .into_any_element()
    }

    /// 一覧の下のプレビュー
    pub(super) fn render_preview(&self, height: Pixels, cx: &App) -> AnyElement {
        let theme = cx.theme();
        div()
            .id("finder-preview")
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
                    .text_xs(),
            )
            // 出している / 隠しているかを、画面を出さないテストで確かめられるように
            .test_support()
            .into_any_element()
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
pub(super) fn preview_height(window_height: Pixels, top: Pixels) -> Pixels {
    let room = window_height - top - px(LIST_HEIGHT + SEARCH_HEIGHT + BOTTOM_SPACE);
    room.min(px(PREVIEW_HEIGHT)).max(px(PREVIEW_MIN_HEIGHT))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 一覧の下に取る高さ（検索欄・一覧・ステータスバーの分）
    const ABOVE_AND_BELOW: f32 = LIST_HEIGHT + SEARCH_HEIGHT + BOTTOM_SPACE;

    #[test]
    fn the_preview_is_full_height_in_a_tall_window() {
        assert_eq!(preview_height(px(1080.), px(44.)), px(PREVIEW_HEIGHT));
    }

    /// 低いウインドウでは、ステータスバーの少し上で止まるよう縮める
    #[test]
    fn the_preview_shrinks_to_stop_above_the_status_bar() {
        let top = px(44.);
        let window = top + px(ABOVE_AND_BELOW + 200.);
        assert_eq!(preview_height(window, top), px(200.));
    }

    /// とても低いウインドウでも、少しは見せる（ステータスバーに重なっても）
    #[test]
    fn the_preview_keeps_a_minimum_height() {
        assert_eq!(preview_height(px(300.), px(44.)), px(PREVIEW_MIN_HEIGHT));
    }
}
