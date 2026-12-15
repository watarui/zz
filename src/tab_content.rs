//! タブ 1 つ分の中身。文書（エディタ）か、テキストのタブ（本文の画面）か、読み込み中の表示か、差分ビューアのどれか。
//!
//! タブの並び（`zz-core` の `Tabs`）は中身を知らないので、ここで種類ごとに振り分ける。
//! 差分ビューアは保存するものも失うものもないので、セッションに残さず、閉じるときも確かめない。
//! テキストのタブ（`TextTab`）は、設定の `editor.text_pane` が既定のまま（`true`）なら作る。そのときは、ファイルを
//! 開く途中と戻したタブを読む途中に、テキストのタブの代わりに読み込み中の表示（`LoadingView`）を出す。読み込み中の
//! 表示は文書のタブ（差分ビューアでない）で、仮の付帯情報から答える。

use std::pin::Pin;

use gpui_kit::{AnyView, App, Entity, Window};
use zz_core::app::document::{CloseCheck, FileWork, SaveForce, SaveVerdict, Snapshot};

use crate::diff_view::DiffView;
use crate::document_view::DocumentView;
use crate::host::{SessionText, WriteOutcome, WriteWatch};
use crate::loading_view::LoadingView;
use crate::text_tab::TextTab;

#[derive(Clone)]
pub enum TabContent {
    Document(Entity<DocumentView>),
    Text(Entity<TextTab>),
    /// テキストのタブで開くファイル・戻したタブを読んでいる間の、読み込み中の表示
    Loading(Entity<LoadingView>),
    Diff(Entity<DiffView>),
}

impl TabContent {
    /// 文書のタブなら、その画面（テストとシナリオの再生が読む）
    #[cfg(any(test, feature = "scene-player"))]
    pub fn document(&self) -> Option<&Entity<DocumentView>> {
        match self {
            Self::Document(view) => Some(view),
            Self::Text(_) | Self::Loading(_) | Self::Diff(_) => None,
        }
    }

    /// 文書か（テキストのタブと読み込み中の表示も文書。差分ビューアでない）
    pub fn is_document(&self) -> bool {
        match self {
            Self::Document(_) | Self::Text(_) | Self::Loading(_) => true,
            Self::Diff(_) => false,
        }
    }

    /// 本文が 0 文字か（読み込み中の表示は、中身がまだないので空。差分ビューアは空でない扱い）
    pub fn is_text_empty(&self, cx: &App) -> bool {
        match self {
            Self::Document(view) => view.read(cx).is_text_empty(cx),
            Self::Text(tab) => tab.read(cx).is_text_empty(),
            Self::Loading(_) => true,
            Self::Diff(_) => false,
        }
    }

    /// セッションに残す中身（付帯情報・保存していない本文・カーソル）。差分ビューアと、残さない文書（使い捨て・
    /// 手付かずの新しいファイル）は `None`
    pub fn session_parts(&self, cx: &App) -> Option<(Snapshot, Option<SessionText>, usize)> {
        match self {
            Self::Document(view) => {
                let view = view.read(cx);
                view.keeps_in_session().then(|| view.session_parts(cx))
            }
            Self::Text(tab) => tab.read(cx).session_parts(),
            Self::Loading(view) => view.read(cx).session_parts(),
            Self::Diff(_) => None,
        }
    }

    /// 裏のスレッドでしている読み書き（差分ビューアはしない）
    pub fn file_work(&self, cx: &App) -> Option<FileWork> {
        match self {
            Self::Document(view) => view.read(cx).file_work(),
            Self::Text(tab) => tab.read(cx).file_work(),
            Self::Loading(view) => view.read(cx).file_work(),
            Self::Diff(_) => None,
        }
    }

    /// 裏で保存を書いている間に終了する・ウインドウを閉じるときにセッションに残す中身（保存していない変更として
    /// 本文ごと）。差分ビューアと、残さない文書は `None`
    pub fn session_parts_while_writing(
        &self,
        cx: &App,
    ) -> Option<(Snapshot, Option<SessionText>, usize)> {
        match self {
            Self::Document(view) => {
                let view = view.read(cx);
                view.keeps_in_session()
                    .then(|| view.session_parts_while_writing(cx))
            }
            Self::Text(tab) => tab.read(cx).session_parts_while_writing(),
            // 書かない（読み込み中）
            Self::Loading(view) => view.read(cx).session_parts(),
            Self::Diff(_) => None,
        }
    }

    /// セッションに残す、いちばん上に見えている行（テキストのタブだけ。ほかは 0）
    pub fn top_line(&self, cx: &App) -> usize {
        match self {
            Self::Text(tab) => tab.read(cx).top_line(cx),
            Self::Document(_) | Self::Loading(_) | Self::Diff(_) => 0,
        }
    }

    pub fn title(&self, cx: &App) -> String {
        match self {
            Self::Document(view) => view.read(cx).title(cx),
            Self::Text(tab) => tab.read(cx).title(),
            Self::Loading(view) => view.read(cx).title(),
            Self::Diff(view) => view.read(cx).title(),
        }
    }

    /// 開いているファイル（無題のタブ・差分ビューアなら `None`）
    pub fn path(&self, cx: &App) -> Option<std::path::PathBuf> {
        match self {
            Self::Document(view) => view.read(cx).path().map(std::path::Path::to_path_buf),
            Self::Text(tab) => tab.read(cx).path().map(std::path::Path::to_path_buf),
            Self::Loading(view) => view.read(cx).path().map(std::path::Path::to_path_buf),
            Self::Diff(_) => None,
        }
    }

    /// 開いているファイルの名前（パスを写さずに読む。無題のタブ・差分ビューアなら `None`）
    pub fn file_name<'a>(&self, cx: &'a App) -> Option<&'a std::ffi::OsStr> {
        match self {
            Self::Document(view) => view.read(cx).path()?.file_name(),
            Self::Text(tab) => tab.read(cx).path()?.file_name(),
            Self::Loading(view) => view.read(cx).path()?.file_name(),
            Self::Diff(_) => None,
        }
    }

    pub fn has_unsaved_changes(&self, cx: &App) -> bool {
        match self {
            Self::Document(view) => view.read(cx).has_unsaved_changes(),
            Self::Text(tab) => tab.read(cx).has_unsaved_changes(),
            Self::Loading(view) => view.read(cx).has_unsaved_changes(),
            Self::Diff(_) => false,
        }
    }

    /// 読み取り専用にした文書か（差分ビューアはもとから書き換えられないので、印を出さない `false`）
    pub fn is_read_only(&self, cx: &App) -> bool {
        match self {
            Self::Document(view) => view.read(cx).is_read_only(),
            Self::Text(tab) => tab.read(cx).is_read_only(),
            Self::Loading(view) => view.read(cx).is_read_only(),
            Self::Diff(_) => false,
        }
    }

    /// `:wa` で自分のファイルに書くか（画面と同じ判定で、ディスクは見ない。差分ビューアは書くものがない）
    pub fn judge_save(&self, force: SaveForce, cx: &App) -> SaveVerdict {
        match self {
            Self::Document(view) => view.read(cx).judge_save(force),
            Self::Text(tab) => tab.read(cx).judge_save(force),
            Self::Loading(view) => view.read(cx).judge_save(force),
            Self::Diff(_) => SaveVerdict::Write,
        }
    }

    /// 裏で書いている途中の保存（終了するとき・ウインドウを閉じるときに待つ。読み込み中の表示と差分ビューアは
    /// 書かない）
    pub fn writes_in_flight(&self, cx: &App) -> Vec<WriteOutcome> {
        match self {
            Self::Document(view) => view.read(cx).writes_in_flight().collect(),
            Self::Text(tab) => tab.read(cx).writes_in_flight().collect(),
            Self::Loading(_) | Self::Diff(_) => Vec::new(),
        }
    }

    /// 書いている保存と写しの合図と結果を引き取る（タブを閉じるとき。読み込み中の表示と差分ビューアは書かない）
    pub fn take_write_watches(&self, cx: &mut App) -> Vec<WriteWatch> {
        match self {
            Self::Document(view) => view.update(cx, |view, _| view.take_write_watches()),
            Self::Text(tab) => tab.update(cx, |tab, _| tab.take_write_watches()),
            Self::Loading(_) | Self::Diff(_) => Vec::new(),
        }
    }

    /// 裏で書いている保存を書き終えたら終わる Future（書いていなければ `None`。閉じるかを、書き終えてから決め直す）
    pub fn write_finished(&self, cx: &App) -> Option<Pin<Box<dyn Future<Output = ()>>>> {
        match self {
            Self::Document(view) => Some(Box::pin(view.read(cx).write_finished()?)),
            Self::Text(tab) => Some(Box::pin(tab.read(cx).write_finished()?)),
            Self::Loading(_) | Self::Diff(_) => None,
        }
    }

    pub fn close_check(&self, cx: &App) -> CloseCheck {
        match self {
            Self::Document(view) => view.read(cx).close_check(cx),
            Self::Text(tab) => tab.read(cx).close_check(),
            Self::Loading(view) => view.read(cx).close_check(),
            Self::Diff(_) => CloseCheck::Close,
        }
    }

    /// 最近開いたファイルに足すか（[`DocumentView::remembers_as_recent`]。読み込み中の表示は読み終えるまで足さない。
    /// 差分ビューアは足さない）
    pub fn remembers_as_recent(&self, cx: &App) -> bool {
        match self {
            Self::Document(view) => view.read(cx).remembers_as_recent(),
            Self::Text(tab) => tab.read(cx).remembers_as_recent(),
            Self::Loading(view) => view.read(cx).remembers_as_recent(),
            Self::Diff(_) => false,
        }
    }

    /// 入力欄のどれかが、フォーカスを持って変換中か（日本語入力などで確定前の文字がある。読み込み中の表示は文字を
    /// 受けない）
    pub fn is_composing(&self, window: &Window, cx: &App) -> bool {
        match self {
            Self::Document(view) => view.read(cx).is_composing(window, cx),
            Self::Text(tab) => tab.read(cx).is_composing(window, cx),
            Self::Loading(_) => false,
            Self::Diff(view) => view.read(cx).is_composing(window, cx),
        }
    }

    /// 選んだ: フォーカスを置く
    pub fn on_selected(&self, window: &mut Window, cx: &mut App) {
        match self {
            Self::Document(view) => view.update(cx, |view, cx| view.on_selected(window, cx)),
            Self::Text(tab) => tab.update(cx, |tab, cx| tab.on_selected(window, cx)),
            Self::Loading(view) => view.update(cx, |view, cx| view.on_selected(window, cx)),
            Self::Diff(view) => view.update(cx, |view, cx| view.on_selected(window, cx)),
        }
    }

    /// ほかのタブを選んで離れた: Visual モードを抜ける（表表示なら表の選択をやめる。差分ビューアなら、一覧の画面のどれも。
    /// 読み込み中の表示は何もしない）
    pub fn on_left(&self, window: &mut Window, cx: &mut App) {
        match self {
            Self::Document(view) => view.update(cx, |view, cx| view.on_left(window, cx)),
            Self::Text(tab) => tab.update(cx, |tab, cx| tab.on_left(window, cx)),
            Self::Loading(_) => {}
            Self::Diff(view) => view.update(cx, |view, cx| view.on_left(window, cx)),
        }
    }

    pub fn view(&self) -> AnyView {
        match self {
            Self::Document(view) => view.clone().into(),
            Self::Text(tab) => tab.clone().into(),
            Self::Loading(view) => view.clone().into(),
            Self::Diff(view) => view.clone().into(),
        }
    }
}
