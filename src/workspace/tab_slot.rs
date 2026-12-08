//! タブに載せているもの: 作った画面か、まだ作っていないタブ。
//!
//! セッションから戻すとき、選んでいるタブのほかは画面を作らず、ファイルも読まない（[`TabSlot::Deferred`]）。
//! 保存しておいた中身（[`SessionTab`]）をそのまま持ち、選ばれたときに読み込んで画面を作る。
//! それまでは、タブの名前・未保存の印・閉じる前の確認・セッションの書き出しを、持っている中身から答える
//! （書き出しは受け取ったものをそのまま返すので、一度も選ばずに終了しても何も失わない）。
//!
//! 保存していない変更を残したタブ（ファイルを読まない）は、戻したときのファイルを元にしたものとみなす。そのため
//! ディスクの印は戻したときに取って持っておき、選ばれて画面を作るときも、選ぶまでの `:wa` も、それと比べる
//! （選ばれたときに取ると、それまでにほかで書き換えられた中身を読んだものとみなし、黙って上書きしてしまう）。

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui_kit::{App, Entity, Subscription};
use zz_core::app::document::{
    Access, Changes, CloseCheck, DiskCheck, DiskStamp, Document, TabName, Verdict, WriteTarget,
};
use zz_core::app::tabs::Tab;
use zz_core::config::{TabStyle, TabTitle};
use zz_core::text::StringText;
use zz_core::vim::Overwrite;

use crate::document_view::DocumentView;
use crate::host::Host;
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
    /// 保存していない変更を残したファイルのタブの、戻したときのディスクの印（ファイルがなければ `None`）。
    /// ファイルを読み直すタブは、読む前に取るので持たない
    disk: Option<DiskStamp>,
}

impl Deferred {
    /// 戻したタブ 1 つ。保存していない変更を残したファイルのタブだけ、ここでディスクの印を取る
    pub(super) fn new(session_tab: SessionTab, host: &dyn Host) -> Self {
        let head = session_tab.text.as_deref().map_or("", Document::title_head);
        let title = document(&session_tab).title(&StringText::new(head));
        let disk = match session_tab.text {
            Some(_) => session_tab
                .snapshot
                .location
                .path()
                .and_then(|path| host.disk_stamp(path)),
            None => None,
        };
        Self {
            session_tab,
            title,
            disk,
        }
    }

    /// 画面を作るための中身
    pub(super) fn session_tab(&self) -> &SessionTab {
        &self.session_tab
    }

    /// 画面を作るときに文書に渡すディスクの印（`Document::set_disk`）。保存していない変更を残したタブは、戻したとき
    /// に取ったもの。ファイルを読み直すタブは、今（読む前に）取る
    pub(super) fn disk_for_opening(&self, host: &dyn Host) -> Option<DiskStamp> {
        match self.session_tab.text {
            Some(_) => self.disk,
            None => self.path().and_then(|path| host.disk_stamp(path)),
        }
    }

    pub(super) fn path(&self) -> Option<&Path> {
        self.session_tab.snapshot.location.path()
    }

    pub(super) fn has_unsaved_changes(&self) -> bool {
        self.session_tab.snapshot.changes == Changes::Unsaved
    }

    pub(super) fn is_read_only(&self) -> bool {
        self.session_tab.snapshot.access == Access::ReadOnly
    }
}

/// 付帯情報だけの文書（名前と閉じる前の確認を、画面と同じ規則で決める）。テキストの大きさ（折り返し）は使わない
/// ので、ファイルを読み直すタブ（テキストを持たない）は空のテキストで作る
fn document(session_tab: &SessionTab) -> Document {
    let text = session_tab.text.as_deref().unwrap_or_default();
    Document::restore(session_tab.snapshot.clone(), text)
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

    /// 開いているファイル（無題のタブ・差分ビューアなら `None`）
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

    /// 読み取り専用の文書のタブか（まだ作っていないタブは、保存しておいた付帯情報で答える）
    pub(super) fn is_read_only(&self, cx: &App) -> bool {
        match self {
            Self::Shown { content, .. } => content.is_read_only(cx),
            Self::Deferred(deferred) => deferred.is_read_only(),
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
                // 本文のない無題のタブは、空で開く（`persist::open_from_session`）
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
    /// まだ作っていないタブは、戻したときに取った印と `host` で取ったディスクの今の印を、画面と同じ規則で比べる
    pub(super) fn judge_disk(&self, check: DiskCheck, host: &dyn Host, cx: &App) -> Verdict {
        match self {
            Self::Shown { content, .. } => content
                .document()
                .map_or(Verdict::Allow, |view| view.read(cx).judge_disk(check)),
            Self::Deferred(deferred) => {
                let now = deferred.path().and_then(|path| host.disk_stamp(path));
                let mut document = document(&deferred.session_tab);
                document.set_disk(deferred.disk);
                document.judge_disk(now, check)
            }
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

    use zz_core::app::document::Location;
    use zz_core::app::tabs::{Pin, TabId};

    use super::*;
    use crate::host::memory::MemoryHost;

    fn session_tab(location: Location, text: Option<&str>) -> SessionTab {
        let mut snapshot = Document::untitled().snapshot();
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
        let host = MemoryHost::default();
        let deferred = |location, text| Deferred::new(session_tab(location, text), &host);
        let file = deferred(Location::File(PathBuf::from("/w/a.txt")), None);
        assert_eq!(file.title, TabName::Text("a.txt".to_string()));
        let untitled = deferred(Location::Untitled, Some("\n  memo  \nrest"));
        assert_eq!(untitled.title, TabName::Text("memo".to_string()));
        let blank = deferred(Location::Untitled, Some(" \n"));
        assert_eq!(blank.title, TabName::Untitled);
    }

    /// 戻したときにディスクの印を取るのは、保存していない変更を残したファイルのタブだけ（読み直すタブは読む前に取る）
    #[test]
    fn only_a_file_tab_that_keeps_its_text_takes_the_stamp_when_restored() {
        let host = MemoryHost::default().with_file("/w/a.txt", "abc\n");
        let path = || Location::File(PathBuf::from("/w/a.txt"));
        let stamp = host.disk_stamp(Path::new("/w/a.txt"));
        assert!(stamp.is_some());
        let unsaved = Deferred::new(session_tab(path(), Some("edited\n")), &host);
        assert_eq!(unsaved.disk, stamp);
        let saved = Deferred::new(session_tab(path(), None), &host);
        assert_eq!(saved.disk, None);
        let untitled = Deferred::new(session_tab(Location::Untitled, Some("memo")), &host);
        assert_eq!(untitled.disk, None);
        // 画面を作るときは、読み直すタブだけ今の印を取る
        host.write_file("/w/a.txt", "from elsewhere\n");
        let now = host.disk_stamp(Path::new("/w/a.txt"));
        assert_ne!(now, stamp);
        assert_eq!(unsaved.disk_for_opening(&host), stamp);
        assert_eq!(saved.disk_for_opening(&host), now);
        assert_eq!(untitled.disk_for_opening(&host), None);
    }
}
