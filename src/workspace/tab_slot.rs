//! タブに載せているもの: 作った画面か、まだ作っていないタブ。
//!
//! セッションから戻すとき、選んでいるタブのほかは画面を作らず、ファイルも読まない（[`TabSlot::Deferred`]）。
//! 保存しておいた中身（[`SessionTab`]）をそのまま持ち、選ばれたときに読み込んで画面を作る。
//! それまでは、タブの名前・未保存の印・閉じる前の確認・セッションの書き出しを、持っている中身から答える
//! （書き出しは受け取ったものをそのまま返すので、一度も選ばずに終了しても何も失わない）。

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui_kit::{App, Entity, Subscription};
use zz_core::app::document::{
    Changes, CloseCheck, DiskCheck, Document, Location, TabName, Verdict, WriteTarget,
};
use zz_core::app::tabs::Tab;
use zz_core::config::{TabStyle, TabTitle};
use zz_core::text::StringText;
use zz_core::vim::Overwrite;

use crate::document_view::DocumentView;
use crate::session::SessionTab;
use crate::tab_content::TabContent;

/// タブに載せているもの
pub(super) enum TabSlot {
    /// 画面を作ってある。画面からの知らせの購読も持つ（画面を外すと購読も終わる）
    Shown {
        content: TabContent,
        _subscriptions: Vec<Subscription>,
    },
    /// セッションから戻したが、まだ選ばれていないので画面を作っていない
    Deferred(Deferred),
}

/// タブの中身のありか（ファイルの検索のプレビューに見せる）
pub(super) enum TabText {
    /// 画面を作ってある
    View(Entity<DocumentView>),
    /// まだ画面を作っていないタブの、保存しておいた本文
    FromSession(Arc<str>),
}

/// まだ画面を作っていないタブの、保存しておいた中身
pub(super) struct Deferred {
    session_tab: SessionTab,
    /// タブの名前（描くたびに本文を読まないよう、作るときに 1 回だけ決める）
    title: TabName,
}

impl Deferred {
    pub(super) fn new(session_tab: SessionTab) -> Self {
        let head = session_tab.text.as_deref().map_or("", title_head);
        let title = document(&session_tab).title(&StringText::new(head));
        Self { session_tab, title }
    }

    /// 画面を作るために中身を渡す
    pub(super) fn into_session_tab(self) -> SessionTab {
        self.session_tab
    }

    pub(super) fn path(&self) -> Option<&Path> {
        match &self.session_tab.snapshot.location {
            Location::File(path) => Some(path),
            Location::Scratch => None,
        }
    }

    pub(super) fn has_unsaved_changes(&self) -> bool {
        self.session_tab.snapshot.changes == Changes::Unsaved
    }
}

/// 付帯情報だけの文書（名前と閉じる前の確認を、画面と同じ規則で決める）
fn document(session_tab: &SessionTab) -> Document {
    Document::restore(session_tab.snapshot.clone())
}

/// タブの名前に要る先頭（[`Document::title`] は先頭の 400 バイトほどで始まる行だけを見る）
fn title_head(text: &str) -> &str {
    const LOOKED_AT: usize = 400;
    let from = (LOOKED_AT..=text.len().max(LOOKED_AT))
        .find(|&at| text.is_char_boundary(at))
        .unwrap_or(text.len())
        .min(text.len());
    let end = text[from..].find('\n').map_or(text.len(), |at| from + at);
    &text[..end]
}

impl TabSlot {
    pub(super) fn shown(content: TabContent, subscriptions: Vec<Subscription>) -> Self {
        Self::Shown {
            content,
            _subscriptions: subscriptions,
        }
    }

    /// 作ってある画面
    pub(super) fn content(&self) -> Option<&TabContent> {
        match self {
            Self::Shown { content, .. } => Some(content),
            Self::Deferred(_) => None,
        }
    }

    /// 文書のタブか（差分ビューアでない）。まだ作っていないタブは文書
    pub(super) fn is_document(&self) -> bool {
        self.content()
            .is_none_or(|content| content.document().is_some())
    }

    pub(super) fn title(&self, cx: &App) -> String {
        match self {
            Self::Shown { content, .. } => content.title(cx),
            Self::Deferred(deferred) => deferred.title.clone().render(crate::i18n::language()),
        }
    }

    /// タブバーに出す名前（`style` に合わせて切り詰める。選んでいるタブは全部。差分のタブは左右を別々に切る）
    pub(super) fn label(&self, style: TabStyle, selected: bool, cx: &App) -> String {
        if let Some(TabContent::Diff(view)) = self.content() {
            return style
                .label(view.read(cx).tab_title(), selected)
                .into_owned();
        }
        let title = self.title(cx);
        style.label(TabTitle::Name(&title), selected).into_owned()
    }

    /// 開いているファイル（スクラッチパッド・差分ビューアなら `None`）
    pub(super) fn path(&self, cx: &App) -> Option<PathBuf> {
        match self {
            Self::Shown { content, .. } => content.path(cx),
            Self::Deferred(deferred) => deferred.path().map(Path::to_path_buf),
        }
    }

    /// 開いているファイルの名前（パスを写さずに読む）
    pub(super) fn file_name<'a>(&'a self, cx: &'a App) -> Option<&'a std::ffi::OsStr> {
        match self {
            Self::Shown { content, .. } => content.file_name(cx),
            Self::Deferred(deferred) => deferred.path()?.file_name(),
        }
    }

    pub(super) fn has_unsaved_changes(&self, cx: &App) -> bool {
        match self {
            Self::Shown { content, .. } => content.has_unsaved_changes(cx),
            Self::Deferred(deferred) => deferred.has_unsaved_changes(),
        }
    }

    /// 本文が 0 文字か（空白だけでも空ではない。差分ビューアは空でない扱い）。まだ作っていないタブは、
    /// 保存しておいた本文で答える（保存済みのファイルで本文を持っていなければ、読まないと分からないので空でない扱い）
    pub(super) fn is_text_empty(&self, cx: &App) -> bool {
        match self {
            Self::Shown { content, .. } => content
                .document()
                .is_some_and(|view| view.read(cx).text(cx).is_empty()),
            Self::Deferred(deferred) => match (&deferred.session_tab.text, deferred.path()) {
                (Some(text), _) => text.is_empty(),
                // 本文のないスクラッチパッドは、空で開く（`persist::open_from_session`）
                (None, None) => true,
                (None, Some(_)) => false,
            },
        }
    }

    /// `:wa` で自分のファイルに書くのを通すか（読み取り専用なら、`!` がなければ止める）。
    /// まだ作っていないタブは、持っている中身から答える（書くと決まったタブだけ画面を作る）
    pub(super) fn judge_overwrite(&self, overwrite: Overwrite, cx: &App) -> Verdict {
        match self {
            Self::Shown { content, .. } => content.document().map_or(Verdict::Allow, |view| {
                view.read(cx).judge_overwrite(overwrite)
            }),
            Self::Deferred(deferred) => {
                document(&deferred.session_tab).judge_write(WriteTarget::OwnFile, overwrite)
            }
        }
    }

    /// `:wa` で自分のファイルに書くのを通すか（読んだあとにほかで書き換えられていれば、`!` がなければ止める）。
    /// まだ作っていないタブは通す（ディスクの印は、作るときに取る）
    pub(super) fn judge_disk(&self, check: DiskCheck, cx: &App) -> Verdict {
        match self {
            Self::Shown { content, .. } => content
                .document()
                .map_or(Verdict::Allow, |view| view.read(cx).judge_disk(check)),
            Self::Deferred(_) => Verdict::Allow,
        }
    }

    pub(super) fn close_check(&self, cx: &App) -> CloseCheck {
        match self {
            Self::Shown { content, .. } => content.close_check(cx),
            Self::Deferred(deferred) => {
                let text = deferred.session_tab.text.as_deref().unwrap_or_default();
                document(&deferred.session_tab).close_check(&StringText::new(text))
            }
        }
    }

    /// ファイルの検索のプレビューに見せる中身（差分ビューアと、本文を持っていないまだ作っていないタブは `None`）
    pub(super) fn tab_text(&self) -> Option<TabText> {
        match self {
            Self::Shown { content, .. } => content.document().cloned().map(TabText::View),
            Self::Deferred(deferred) => deferred.session_tab.text.clone().map(TabText::FromSession),
        }
    }

    /// セッションに残す中身（差分ビューアと、使い捨てのタブ（キーの台帳）は残さない）。並び・ピン留めは今の
    /// `tab` にする。まだ作っていないタブは、戻したときの中身をそのまま返す（本文も写さない）
    pub(super) fn session_tab(&self, tab: Tab, cx: &App) -> Option<SessionTab> {
        match self {
            Self::Shown { content, .. } => {
                let view = content.document()?.read(cx);
                if view.is_disposable() {
                    return None;
                }
                let (snapshot, text, cursor) = view.session_parts(cx);
                Some(SessionTab {
                    tab,
                    snapshot,
                    text,
                    cursor,
                })
            }
            Self::Deferred(deferred) if document(&deferred.session_tab).is_disposable() => None,
            Self::Deferred(deferred) => Some(SessionTab {
                tab,
                ..deferred.session_tab.clone()
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use zz_core::app::tabs::{Pin, TabId};

    use super::*;

    fn session_tab(location: Location, text: Option<&str>) -> SessionTab {
        let mut snapshot = Document::scratch().snapshot();
        snapshot.location = location;
        SessionTab {
            tab: Tab {
                id: TabId::new(1),
                pin: Pin::Unpinned,
            },
            snapshot,
            text: text.map(Arc::from),
            cursor: 3,
        }
    }

    #[test]
    fn the_title_of_a_deferred_tab_is_decided_like_a_shown_one() {
        let file = Deferred::new(session_tab(Location::File(PathBuf::from("/w/a.txt")), None));
        assert_eq!(file.title, TabName::Text("a.txt".to_string()));
        let scratch = Deferred::new(session_tab(Location::Scratch, Some("\n  memo  \nrest")));
        assert_eq!(scratch.title, TabName::Text("memo".to_string()));
        let blank = Deferred::new(session_tab(Location::Scratch, Some(" \n")));
        assert_eq!(blank.title, TabName::Untitled);
    }

    #[test]
    fn the_title_head_keeps_every_line_the_title_looks_at() {
        let long = format!("{}\nsecond", "あ".repeat(200));
        assert_eq!(title_head(&long), "あ".repeat(200));
        assert_eq!(title_head("short\nlines"), "short\nlines");
        let text = format!("{}x\nafter\nmore", " \n".repeat(200));
        assert_eq!(title_head(&text), format!("{}x", " \n".repeat(200)));
    }
}
