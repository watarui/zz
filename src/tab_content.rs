//! タブ 1 つ分の中身。文書（エディタ）か差分ビューアのどちらか。
//!
//! タブの並び（`zz-core` の `Tabs`）は中身を知らないので、ここで種類ごとに振り分ける。
//! 差分ビューアは保存するものも失うものもないので、セッションに残さず、閉じるときも確かめない。

use gpui_kit::{AnyView, App, Entity, Window};
use zz_core::app::document::CloseCheck;

use crate::diff_view::DiffView;
use crate::document_view::DocumentView;

#[derive(Clone)]
pub enum TabContent {
    Document(Entity<DocumentView>),
    Diff(Entity<DiffView>),
}

impl TabContent {
    /// 文書のタブなら、その画面
    pub fn document(&self) -> Option<&Entity<DocumentView>> {
        match self {
            Self::Document(view) => Some(view),
            Self::Diff(_) => None,
        }
    }

    pub fn title(&self, cx: &App) -> String {
        match self {
            Self::Document(view) => view.read(cx).title(cx),
            Self::Diff(view) => view.read(cx).title(),
        }
    }

    /// 開いているファイル（無題のタブ・差分ビューアなら `None`）
    pub fn path(&self, cx: &App) -> Option<std::path::PathBuf> {
        match self {
            Self::Document(view) => view.read(cx).path().map(std::path::Path::to_path_buf),
            Self::Diff(_) => None,
        }
    }

    /// 開いているファイルの名前（パスを写さずに読む。無題のタブ・差分ビューアなら `None`）
    pub fn file_name<'a>(&self, cx: &'a App) -> Option<&'a std::ffi::OsStr> {
        match self {
            Self::Document(view) => view.read(cx).path()?.file_name(),
            Self::Diff(_) => None,
        }
    }

    pub fn has_unsaved_changes(&self, cx: &App) -> bool {
        match self {
            Self::Document(view) => view.read(cx).has_unsaved_changes(),
            Self::Diff(_) => false,
        }
    }

    /// 読み取り専用にした文書か（差分ビューアはもとから書き換えられないので、印を出さない `false`）
    pub fn is_read_only(&self, cx: &App) -> bool {
        match self {
            Self::Document(view) => view.read(cx).is_read_only(),
            Self::Diff(_) => false,
        }
    }

    pub fn close_check(&self, cx: &App) -> CloseCheck {
        match self {
            Self::Document(view) => view.read(cx).close_check(cx),
            Self::Diff(_) => CloseCheck::Close,
        }
    }

    /// ウインドウを閉じる・終了する前に確かめるか（差分ビューアは、閉じるときと同じく確かめない）
    pub fn quit_check(&self, cx: &App) -> CloseCheck {
        match self {
            Self::Document(view) => view.read(cx).quit_check(cx),
            Self::Diff(_) => CloseCheck::Close,
        }
    }

    /// 機微な文書のタブか（差分ビューアは `false`）
    pub fn is_sensitive(&self, cx: &App) -> bool {
        match self {
            Self::Document(view) => view.read(cx).is_sensitive(),
            Self::Diff(_) => false,
        }
    }

    /// 最近開いたファイルに足すか（[`DocumentView::remembers_as_recent`]。差分ビューアは足さない）
    pub fn remembers_as_recent(&self, cx: &App) -> bool {
        match self {
            Self::Document(view) => view.read(cx).remembers_as_recent(),
            Self::Diff(_) => false,
        }
    }

    /// 入力欄のどれかが、フォーカスを持って変換中か（日本語入力などで確定前の文字がある）
    pub fn is_composing(&self, window: &Window, cx: &App) -> bool {
        match self {
            Self::Document(view) => view.read(cx).is_composing(window, cx),
            Self::Diff(view) => view.read(cx).is_composing(window, cx),
        }
    }

    /// 選んだ: フォーカスを置く
    pub fn on_selected(&self, window: &mut Window, cx: &mut App) {
        match self {
            Self::Document(view) => view.update(cx, |view, cx| view.on_selected(window, cx)),
            Self::Diff(view) => view.update(cx, |view, cx| view.on_selected(window, cx)),
        }
    }

    /// ほかのタブを選んで離れた: Visual モードを抜ける（表表示なら表の選択をやめる。差分ビューアなら、一覧の画面のどれも）
    pub fn on_left(&self, window: &mut Window, cx: &mut App) {
        match self {
            Self::Document(view) => view.update(cx, |view, cx| view.on_left(window, cx)),
            Self::Diff(view) => view.update(cx, |view, cx| view.on_left(window, cx)),
        }
    }

    pub fn view(&self) -> AnyView {
        match self {
            Self::Document(view) => view.clone().into(),
            Self::Diff(view) => view.clone().into(),
        }
    }
}
