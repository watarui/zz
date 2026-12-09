//! タブに載せているもの: 作った画面か、まだ作っていないタブ。
//!
//! セッションから戻すとき、選んでいるタブのほかは画面を作らず、ファイルも読まない（[`TabSlot::Deferred`]）。
//! 保存しておいた中身（[`SessionTab`]）をそのまま持ち、選ばれたときに読み込んで画面を作る。
//! それまでは、タブの名前・未保存の印・閉じる前の確認・セッションの書き出しを、持っている中身から答える
//! （書き出しは受け取ったものをそのまま返すので、一度も選ばずに終了しても何も失わない）。
//!
//! 保存していない変更を残したタブ（ファイルを読まない）は、セッションに残したディスクの印（前の起動で読んだ・
//! 保存したときのもの）を持ったまま戻し、選ばれて画面を作るときも、選ぶまでの `:wa` も、それと比べる
//! （閉じている間・戻してから選ぶまでにほかで書き換えられたら気づく。今の印を取ると、ほかで書き換えられた中身を
//! 読んだものとみなし、黙って上書きしてしまう）。ファイルを読み直すタブは、読む前に印を取り直す。

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui_kit::{App, Entity, Subscription};
use zz_core::app::document::{
    Access, Changes, CloseCheck, Document, SaveForce, SaveVerdict, TabName,
};
use zz_core::app::tabs::Tab;
use zz_core::config::{TabStyle, TabTitle};
use zz_core::text::StringText;

use crate::document_view::DocumentView;
use crate::host::Host;
use crate::session::{SessionTab, SessionText};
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
    /// 戻したタブ 1 つ
    pub(super) fn new(session_tab: SessionTab) -> Self {
        let text = session_tab.text.as_ref().map(SessionText::whole);
        let head = text.as_deref().map_or("", Document::title_head);
        let title = document(&session_tab).title(&StringText::new(head));
        Self { session_tab, title }
    }

    /// 画面を作るための中身。ファイルを読み直すタブは、ディスクの印を今（読む前に）取ったものにする。本文を
    /// 持つタブは、セッションに残した印のまま
    pub(super) fn opening(&self, host: &dyn Host) -> SessionTab {
        let mut session_tab = self.session_tab.clone();
        if session_tab.text.is_none() {
            session_tab.snapshot.disk = self.path().and_then(|path| host.disk_stamp(path));
        }
        session_tab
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

/// 付帯情報だけの文書。名前・閉じる前の確認・`:wa` で書くか・使い捨てのタブかを、画面と同じ規則で決める。
///
/// 画面には使わないので、テキストの大きさ（1 MiB を超えたら、このタブで切り替えていなければ折り返さずに開く）は
/// 使わず、ファイルを読み直すタブ（テキストを持たない）は空のテキストで作る。画面を作るときは、読んだテキストから
/// 文書を作り直して大きさを決める（`persist::open_from_session`）。そのあとに読み直すときは、置き換える前に
/// 折り返しを切るかを Core が決める
fn document(session_tab: &SessionTab) -> Document {
    let text = session_tab.text.as_ref().map(SessionText::whole);
    Document::restore(
        session_tab.snapshot.clone(),
        text.as_deref().unwrap_or_default(),
    )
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

    /// 本文が 0 文字か（空白だけでも空ではない。差分ビューアは空でない扱い）。全文は写さず長さで答える。
    /// まだ作っていないタブは、保存しておいた本文で答える（保存済みのファイルで本文を持っていなければ、
    /// 読まないと分からないので空でない扱い）
    pub(super) fn is_text_empty(&self, cx: &App) -> bool {
        match self {
            Self::Shown { content, .. } => content
                .document()
                .is_some_and(|view| view.read(cx).is_text_empty(cx)),
            Self::Deferred(deferred) => match (&deferred.session_tab.text, deferred.path()) {
                (Some(text), _) => text.is_empty(),
                // 本文のない無題のタブは、空で開く（`persist::open_from_session`）
                (None, None) => true,
                (None, Some(_)) => false,
            },
        }
    }

    /// `:wa` で自分のファイルに書くか（読み取り専用・読んだあとにほかで書き換えられたなら、`!` がなければ止める。
    /// 画面と同じ判定）。まだ作っていないタブは、持っている中身（セッションに残した印も）と、`host` で取った
    /// ディスクの今の印から答える（書くと決まったタブだけ画面を作る）
    pub(super) fn judge_save(&self, force: SaveForce, host: &dyn Host, cx: &App) -> SaveVerdict {
        match self {
            Self::Shown { content, .. } => content
                .document()
                .map_or(SaveVerdict::Write, |view| view.read(cx).judge_save(force)),
            Self::Deferred(deferred) => {
                let now = deferred.path().and_then(|path| host.disk_stamp(path));
                document(&deferred.session_tab).judge_save(force, now)
            }
        }
    }

    pub(super) fn close_check(&self, cx: &App) -> CloseCheck {
        match self {
            Self::Shown { content, .. } => content.close_check(cx),
            Self::Deferred(deferred) => {
                let text = deferred.session_tab.text.as_ref().map(SessionText::whole);
                document(&deferred.session_tab)
                    .close_check(&StringText::new(text.as_deref().unwrap_or_default()))
            }
        }
    }

    /// ファイルの検索のプレビューに見せる中身（差分ビューアと、本文を持っていないまだ作っていないタブは `None`）
    pub(super) fn tab_text(&self) -> Option<TabText> {
        match self {
            Self::Shown { content, .. } => content.document().cloned().map(TabText::View),
            Self::Deferred(deferred) => deferred
                .session_tab
                .text
                .as_ref()
                .map(|text| TabText::FromSession(text.whole())),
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
            text: text.map(SessionText::from),
            cursor: 3,
        }
    }

    #[test]
    fn the_title_of_a_deferred_tab_is_decided_like_a_shown_one() {
        let deferred = |location, text| Deferred::new(session_tab(location, text));
        let file = deferred(Location::File(PathBuf::from("/w/a.txt")), None);
        assert_eq!(file.title, TabName::Text("a.txt".to_string()));
        let untitled = deferred(Location::Untitled, Some("\n  memo  \nrest"));
        assert_eq!(untitled.title, TabName::Text("memo".to_string()));
        let blank = deferred(Location::Untitled, Some(" \n"));
        assert_eq!(blank.title, TabName::Untitled);
    }

    /// 画面を作るとき、ファイルを読み直すタブだけ今（読む前に）の印を取る。保存していない変更を残したタブは、
    /// セッションに残した印のまま（閉じている間にほかで書き換えられたことに気づく）
    #[test]
    fn only_a_tab_that_reads_its_file_again_takes_the_stamp_now() {
        let host = MemoryHost::default().with_file("/w/a.txt", "abc\n");
        let kept = host.disk_stamp(Path::new("/w/a.txt"));
        assert!(kept.is_some());
        let restored = |location, text| {
            let mut session_tab = session_tab(location, text);
            session_tab.snapshot.disk = kept;
            Deferred::new(session_tab)
        };
        let path = || Location::File(PathBuf::from("/w/a.txt"));
        let unsaved = restored(path(), Some("edited\n"));
        let saved = restored(path(), None);
        host.write_file("/w/a.txt", "from elsewhere\n");
        let now = host.disk_stamp(Path::new("/w/a.txt"));
        assert_ne!(now, kept);
        assert_eq!(unsaved.opening(&host).snapshot.disk, kept);
        assert_eq!(saved.opening(&host).snapshot.disk, now);
        let untitled = Deferred::new(session_tab(Location::Untitled, Some("memo")));
        assert_eq!(untitled.opening(&host).snapshot.disk, None);
    }
}
