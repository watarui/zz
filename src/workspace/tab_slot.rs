//! タブに載せているもの: 作った画面か、まだ作っていないタブか、読み込み中の表示。
//!
//! セッションから戻すとき、選んでいるタブのほかは画面を作らず、ファイルも読まない（[`TabSlot::Deferred`]）。
//! 保存しておいた中身（[`SessionTab`]）をそのまま持ち、選ばれたときに裏のスレッドで読み込んで画面を作る
//! （読んでいる間は、読み込み中の表示を見せる: [`TabSlot::Loading`]）。
//! 読み終えるまでは、タブの名前・未保存の印・閉じる前の確認・セッションの書き出しを、持っている中身から答える
//! （書き出しは受け取ったものをそのまま返すので、一度も選ばずに終了しても、読んでいる途中で終了しても何も失わない）。
//!
//! 本文はタブのタイトル・プレビュー用の先頭だけを持ち（[`SessionText::File`]）、空かどうかは長さで答え、
//! 全文は選ばれたときに読む。本文のファイルがない・壊れているときは、ファイルのタブはディスクのファイルを開き、
//! 無題のタブは空（壊れていたら読めた所まで）で開いて、そのことを知らせる（[`Opening`]）。壊れた本文のファイルは、
//! 開く前に `session.broken/` へ移す（読めた所も捨てない。移せなければ開かない）。今は読めないだけなら
//! （ないのではない。一時的かもしれない）、開かずに本文のファイルを指したまま残す（もう 1 度選ばれたら読み直す）。
//!
//! 保存していない変更を残したタブ（ファイルを読まない）は、セッションに残したディスクの印（前の起動で読んだ・
//! 保存したときのもの）を持ったまま戻し、選ばれて画面を作るときも、選ぶまでの `:wa` も、それと比べる
//! （閉じている間・戻してから選ぶまでにほかで書き換えられたら気づく。今の印を取ると、ほかで書き換えられた中身を
//! 読んだものとみなし、黙って上書きしてしまう）。ファイルを読み直すタブは、読む前に取った印にする
//! （`persist::open_from_session`）。

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui_kit::{App, Entity, Subscription};
use zz_core::app::document::{
    Access, Changes, CloseCheck, Document, Location, Loss, SaveForce, SaveVerdict, TabName,
};
use zz_core::app::tabs::Tab;
use zz_core::i18n::Message;
use zz_core::message;
use zz_core::syntax::Languages;
use zz_core::text::StringText;

use crate::host::{SessionTab, SessionText, SessionTextRead, TextFile};
use crate::loading_view::LoadingView;
use crate::tab_content::TabContent;
use crate::text_tab::TextTab;

/// タブに載せているもの
pub(super) enum TabSlot {
    /// 読み終えて、画面を作ってある。画面からの知らせの購読も持つ（画面を外すと購読も終わる）
    Shown {
        content: TabContent,
        _subscriptions: Vec<Subscription>,
    },
    /// セッションから戻したが、まだ選ばれていないので画面を作っていない
    Deferred(Deferred),
    /// 裏のスレッドで読んでいる。読み終えるまで読み込み中の表示 `view` を見せ、読み終えたらテキストのタブに差し替える
    /// （[`Self::Shown`]）
    Loading {
        view: Entity<LoadingView>,
        source: LoadingSource,
    },
}

/// 何を読んでいるか（[`TabSlot::Loading`]。名前・閉じる前の確認・セッションの書き出しなどを、何から答えるかを決める）
#[expect(
    clippy::large_enum_variant,
    reason = "入れ物の TabSlot が Deferred をそのまま持つ大きさなので、箱に入れても小さくならない"
)]
pub(super) enum LoadingSource {
    /// 新しく開くファイル（`Workspace::open_in_background`）。読み込み中の表示の、仮の付帯情報から答える。読めなければ
    /// タブを閉じる
    File,
    /// まだ画面を作っていなかったタブ（`Workspace::load_deferred`）。まだ作っていないタブと同じく、保存しておいた中身
    /// から答える（空の中身で答えて、保存していない本文を失わない）。読めなければまだ作っていないタブに戻す
    Deferred {
        deferred: Deferred,
        then: LoadingFor,
    },
}

/// まだ画面を作っていなかったタブを、何のために読み込んでいるか（[`LoadingSource::Deferred`]）
pub(super) enum LoadingFor {
    /// `:wa` で、読み終えたら書く（閉じる前の確認は、読み終えて書き終えてから決め直す: [`TabSlot::close_check`]）
    Writing {
        /// 読み終えたことの合図（[`TabSlot::loaded_before_writing`]）。送る側は送らずに、読み終えて（タブを
        /// 閉じて）このタブの持ち方を替えるときに一緒に落ちて、受け口を閉じる
        loaded: (smol::channel::Sender<()>, smol::channel::Receiver<()>),
    },
    /// 見せる・比べる
    Other,
}

impl LoadingFor {
    /// 読み終えたら書く（読み終えたことの合図を作る）
    pub(super) fn writing() -> Self {
        Self::Writing {
            loaded: smol::channel::bounded(1),
        }
    }
}

/// タブの中身のありか（ファイルの検索のプレビューに見せる）
pub(super) enum TabText {
    /// テキストのタブを作ってある
    Text(Entity<TextTab>),
    /// まだ画面を作っていないタブの、保存しておいた本文（ファイルにある本文は先頭だけ）
    FromSession(Arc<str>),
    /// ファイルを開いている途中の読み込み中の表示（中身はまだない）
    Loading,
}

/// まだ画面を作っていないタブの、保存しておいた中身（写しは、裏のスレッドで読むときに渡す）
#[derive(Clone)]
pub(super) struct Deferred {
    session_tab: SessionTab,
    /// タブの名前（描くたびに本文を読まないよう、作るときに 1 回だけ決める）
    title: TabName,
}

impl Deferred {
    /// 戻したタブ 1 つ（タイトルは本文の先頭だけで決める）
    pub(super) fn new(session_tab: SessionTab) -> Self {
        let head = session_tab.text.as_ref().map(SessionText::head);
        let head = head.as_deref().map_or("", Document::title_head);
        let title = document(&session_tab).title(&StringText::new(head));
        Self { session_tab, title }
    }

    /// 読み込み中の表示の仮の付帯情報: 言語・文字コードなどは保存しておいたもので、中身は空
    pub(super) fn placeholder(&self) -> Document {
        document(&self.session_tab)
    }

    /// 画面を作る前に読む本文のファイル（本文がファイルにあって、まだ読んでいないタブ）
    pub(super) fn text_file(&self) -> Option<&TextFile> {
        match &self.session_tab.text {
            Some(SessionText::File(file)) => Some(file),
            _ => None,
        }
    }

    /// 画面を作るための中身。`text` は本文のファイル（[`Self::text_file`]）を読んだ結果で、読まないタブは `None`。
    /// ディスクの印は、本文を持つタブはセッションに残したもののまま（ファイルを読み直すタブは、読む前に取ったものに
    /// する: `persist::open_from_session`）。
    ///
    /// 本文のファイルがない・壊れていれば、ファイルのタブは保存済みとしてディスクのファイルを開き直し（保存して
    /// いない変更は戻せない）、無題のタブは空（壊れていたら読めた所まで）で開く。どちらも知らせる文を添える。
    /// 壊れた本文のファイルは、読む仕事が `session.broken/` へ移してある。
    ///
    /// 開かないとき（今は本文を読めない・壊れた本文のファイルを移せない）は、知らせる文を `Err` で返す
    /// （本文のファイルは指したまま。もう 1 度選ばれたら読み直す）
    pub(super) fn opening(&self, text: Option<SessionTextRead>) -> Result<Opening, Message> {
        let mut session_tab = self.session_tab.clone();
        let mut problem = None;
        if let Some(text) = text {
            match text {
                SessionTextRead::Read(text) => session_tab.text = Some(SessionText::Stored(text)),
                SessionTextRead::Unreadable(error) => {
                    log::warn!(
                        "session.text_read_failed error={}",
                        crate::logger::value(&error)
                    );
                    return Err(message!(
                        "Cannot read the saved text of {} now, so the tab is not opened (select it again to try again): {}",
                        self.title,
                        error
                    ));
                }
                // 前に壊れていて移した（移したあとで開けなかった・落ちた）なら、移した先を知らせる
                SessionTextRead::Missing { error, kept } => {
                    problem = Some(if let Some(kept) = kept {
                        log::warn!(
                            "session.text_kept_aside_before error={}",
                            crate::logger::value(&error)
                        );
                        Self::damaged(&mut session_tab, None, &kept)
                    } else {
                        log::warn!(
                            "session.text_missing error={}",
                            crate::logger::value(&error)
                        );
                        Self::missing(&mut session_tab)
                    });
                }
                SessionTextRead::Damaged { text, kept } => {
                    log::warn!("session.text_damaged readable_bytes={}", text.len());
                    let kept = kept.map_err(|error| {
                        log::warn!("session.text_keep_aside_failed error={}", crate::logger::value(&error));
                        message!(
                            "Cannot keep the damaged saved text of {} aside, so the tab is not opened: {}",
                            self.title,
                            error
                        )
                    })?;
                    problem = Some(Self::damaged(&mut session_tab, Some(&text), &kept));
                }
            }
        }
        Ok(Opening {
            session_tab,
            problem,
        })
    }

    /// 本文のファイルがないタブを、ファイルのタブはディスクのファイルで、無題のタブは空で開くようにする。
    /// 返すのは知らせる文
    fn missing(session_tab: &mut SessionTab) -> Message {
        match &session_tab.snapshot.location {
            Location::File(path) => {
                let message = message!(
                    "Cannot restore the unsaved changes of {} (the saved text is missing), so the file on disk is opened",
                    path.display()
                );
                Self::reopen_saved(session_tab);
                message
            }
            Location::Untitled => {
                session_tab.text = Some(SessionText::from(""));
                Message::new(
                    "Cannot restore the text of this untitled tab (the saved text is missing), so it is empty",
                )
            }
        }
    }

    /// 本文のファイルが壊れていた（`kept` へ移した）タブを、ファイルのタブはディスクのファイルで、無題のタブは
    /// 読めた所 `text` までで開くようにする（前に移してあって今は読んでいなければ `None` で、空で開く）。
    /// 返すのは知らせる文
    fn damaged(session_tab: &mut SessionTab, text: Option<&str>, kept: &Path) -> Message {
        let kept = crate::paths::abbreviate_home(kept);
        match &session_tab.snapshot.location {
            Location::File(path) => {
                let message = message!(
                    "Cannot restore the unsaved changes of {} (the saved text is damaged and is kept in {}), so the file on disk is opened",
                    path.display(),
                    kept
                );
                Self::reopen_saved(session_tab);
                message
            }
            Location::Untitled => {
                session_tab.text = Some(SessionText::from(text.unwrap_or_default()));
                match text {
                    Some(_) => message!(
                        "The saved text of this untitled tab is damaged, so only what could be read is restored (the saved text is kept in {})",
                        kept
                    ),
                    None => message!(
                        "Cannot restore the text of this untitled tab (the saved text was damaged and is kept in {}), so it is empty",
                        kept
                    ),
                }
            }
        }
    }

    /// ファイルのタブを、保存済みとしてディスクのファイルを開き直すようにする
    fn reopen_saved(session_tab: &mut SessionTab) {
        session_tab.text = None;
        session_tab.snapshot.changes = Changes::Saved;
    }

    pub(super) fn path(&self) -> Option<&Path> {
        self.session_tab.snapshot.location.path()
    }

    pub(super) fn has_unsaved_changes(&self) -> bool {
        self.session_tab.snapshot.changes == Changes::Unsaved
    }

    /// 閉じる前に確かめるか。持っている本文の先頭で答える（先頭が空白だけでも、先頭が全部でなければ、残りに字が
    /// あるかもしれないので確かめる）
    fn close_check(&self) -> CloseCheck {
        let document = document(&self.session_tab);
        let text = self.session_tab.text.as_ref();
        let head = text.map(SessionText::head);
        let check = document.close_check(&StringText::new(head.as_deref().unwrap_or("")));
        let unknown = text.is_some_and(|text| !text.head_is_whole());
        if check == CloseCheck::Close
            && unknown
            && *document.location() == Location::Untitled
            && !document.is_disposable()
        {
            CloseCheck::Confirm(Loss::UntitledContent)
        } else {
            check
        }
    }

    pub(super) fn is_read_only(&self) -> bool {
        self.session_tab.snapshot.access == Access::ReadOnly
    }

    /// 言語を、同じ名前の今の定義に差し替える（言語の定義を読み直したとき。画面を作っていないタブには
    /// 設定が届かないので、ここで差し替えないと、画面を作ったときに古い定義のままになる）。一覧になければそのまま
    pub(super) fn refresh_language(&mut self, languages: &Languages) {
        let language = &mut self.session_tab.snapshot.language;
        if let Some(current) = languages.by_name(language.name()) {
            *language = current;
        }
    }
}

/// 画面を作るための中身（[`Deferred::opening`]）
pub(super) struct Opening {
    pub session_tab: SessionTab,
    /// 本文を戻せなかったなら、知らせる文
    pub problem: Option<Message>,
}

/// 付帯情報だけの文書。名前・閉じる前の確認・`:wa` で書くか・使い捨てのタブかを、画面と同じ規則で決める。
///
/// 画面には使わないので、テキストの大きさ（1 MiB を超えたら、このタブで切り替えていなければ折り返さずに開く）は
/// 使わず、空のテキストで作る。画面を作るときは、読んだテキストから文書を作り直して大きさを決める
/// （`persist::open_from_session`）。そのあとに読み直すときは、置き換える前に折り返しを切るかを Core が決める
fn document(session_tab: &SessionTab) -> Document {
    Document::restore(session_tab.snapshot.clone(), "")
}

impl TabSlot {
    pub(super) fn shown(content: TabContent, subscriptions: Vec<Subscription>) -> Self {
        Self::Shown {
            content,
            _subscriptions: subscriptions,
        }
    }

    /// 読み終えたら書く読み込みの途中なら、読み終えたら（読めなかったときも、タブを閉じたときも）終わる Future
    pub(super) fn loaded_before_writing(&self) -> Option<impl Future<Output = ()> + use<>> {
        let Self::Loading {
            source:
                LoadingSource::Deferred {
                    then: LoadingFor::Writing { loaded },
                    ..
                },
            ..
        } = self
        else {
            return None;
        };
        let loaded = loaded.1.clone();
        Some(async move {
            // 送る側は送らずに落ちるだけなので、`recv` は読み終えたときに `Err` で終わる
            let _ = loaded.recv().await;
        })
    }

    /// 読み終えて作ってある画面（読み込んでいるタブと、まだ作っていないタブは `None`）
    pub(super) fn content(&self) -> Option<&TabContent> {
        match self {
            Self::Shown { content, .. } => Some(content),
            Self::Deferred(_) | Self::Loading { .. } => None,
        }
    }

    /// 文書のタブか（差分ビューアでない）。まだ作っていないタブと読み込んでいるタブは文書
    pub(super) fn is_document(&self) -> bool {
        self.content().is_none_or(TabContent::is_document)
    }

    pub(super) fn title(&self, cx: &App) -> String {
        match self {
            Self::Shown { content, .. } => content.title(cx),
            Self::Loading {
                view,
                source: LoadingSource::File,
            } => view.read(cx).title(),
            Self::Deferred(deferred)
            | Self::Loading {
                source: LoadingSource::Deferred { deferred, .. },
                ..
            } => deferred.title.clone().render(),
        }
    }

    /// タブバーに出す名前（40 桁に切り詰める。差分のタブは左右を別々に切る。無題のタブの行は、
    /// 切り詰める前の行を末尾で 1 度だけ切る）
    pub(super) fn label(&self, cx: &App) -> String {
        match self {
            Self::Shown {
                content: TabContent::Diff(view),
                ..
            } => view.read(cx).tab_title().label().into_owned(),
            Self::Shown {
                content: TabContent::Text(tab),
                ..
            } => {
                let name = tab.read(cx).tab_name();
                name.tab_title().label().into_owned()
            }
            Self::Loading {
                view,
                source: LoadingSource::File,
            } => {
                let name = view.read(cx).tab_name();
                name.tab_title().label().into_owned()
            }
            Self::Deferred(deferred)
            | Self::Loading {
                source: LoadingSource::Deferred { deferred, .. },
                ..
            } => deferred.title.tab_title().label().into_owned(),
        }
    }

    /// 開いているファイル（無題のタブ・差分ビューアなら `None`）
    pub(super) fn path(&self, cx: &App) -> Option<PathBuf> {
        match self {
            Self::Shown { content, .. } => content.path(cx),
            Self::Loading {
                view,
                source: LoadingSource::File,
            } => view.read(cx).path().map(Path::to_path_buf),
            Self::Deferred(deferred)
            | Self::Loading {
                source: LoadingSource::Deferred { deferred, .. },
                ..
            } => deferred.path().map(Path::to_path_buf),
        }
    }

    /// 開いているファイルの名前（パスを写さずに読む）
    pub(super) fn file_name<'a>(&'a self, cx: &'a App) -> Option<&'a std::ffi::OsStr> {
        match self {
            Self::Shown { content, .. } => content.file_name(cx),
            Self::Loading {
                view,
                source: LoadingSource::File,
            } => view.read(cx).path()?.file_name(),
            Self::Deferred(deferred)
            | Self::Loading {
                source: LoadingSource::Deferred { deferred, .. },
                ..
            } => deferred.path()?.file_name(),
        }
    }

    pub(super) fn has_unsaved_changes(&self, cx: &App) -> bool {
        match self {
            Self::Shown { content, .. } => content.has_unsaved_changes(cx),
            Self::Loading {
                view,
                source: LoadingSource::File,
            } => view.read(cx).has_unsaved_changes(),
            Self::Deferred(deferred)
            | Self::Loading {
                source: LoadingSource::Deferred { deferred, .. },
                ..
            } => deferred.has_unsaved_changes(),
        }
    }

    /// 読み取り専用の文書のタブか（まだ作っていないタブは、保存しておいた付帯情報で答える）
    pub(super) fn is_read_only(&self, cx: &App) -> bool {
        match self {
            Self::Shown { content, .. } => content.is_read_only(cx),
            Self::Loading {
                view,
                source: LoadingSource::File,
            } => view.read(cx).is_read_only(),
            Self::Deferred(deferred)
            | Self::Loading {
                source: LoadingSource::Deferred { deferred, .. },
                ..
            } => deferred.is_read_only(),
        }
    }

    /// 最近開いたファイルに足すか（まだファイルのない新しいファイルのタブは足さない。
    /// [`zz_core::app::document::Document::remembers_as_recent`] と同じ答え）
    pub(super) fn remembers_as_recent(&self, cx: &App) -> bool {
        match self {
            Self::Shown { content, .. } => content.remembers_as_recent(cx),
            Self::Loading {
                view,
                source: LoadingSource::File,
            } => view.read(cx).remembers_as_recent(),
            Self::Deferred(deferred)
            | Self::Loading {
                source: LoadingSource::Deferred { deferred, .. },
                ..
            } => document(&deferred.session_tab).remembers_as_recent(),
        }
    }

    /// 本文が 0 文字か（空白だけでも空ではない。差分ビューアは空でない扱い）。全文は写さず長さで答える。
    /// まだ作っていないタブは、保存しておいた本文で答える（保存済みのファイルで本文を持っていなければ、
    /// 読まないと分からないので空でない扱い）。新しく開く途中のファイルは、中身がまだないので空
    pub(super) fn is_text_empty(&self, cx: &App) -> bool {
        match self {
            Self::Shown { content, .. } => content.is_text_empty(cx),
            Self::Loading {
                source: LoadingSource::File,
                ..
            } => true,
            Self::Deferred(deferred)
            | Self::Loading {
                source: LoadingSource::Deferred { deferred, .. },
                ..
            } => {
                match (&deferred.session_tab.text, deferred.path()) {
                    (Some(text), _) => text.is_empty(),
                    // 本文のない無題のタブは、空で開く（`persist::open_from_session`）
                    (None, None) => true,
                    (None, Some(_)) => false,
                }
            }
        }
    }

    /// `:wa` で自分のファイルに書くか（読み取り専用なら、`!` がなければ止める。画面と同じ判定で、ディスクは見ない。
    /// ほかで書き換えられたかは、書く仕事が書く直前に確かめる）。まだ作っていないタブは、持っている中身から答える
    /// （書くと決まったタブだけ画面を作る。画面を作ったタブの付帯情報は、セッションに残した印を覚えたままなので、
    /// 書く仕事はその印と比べる）。読み込んでいるタブは書かない（まだない中身で書かない）
    pub(super) fn judge_save(&self, force: SaveForce, cx: &App) -> SaveVerdict {
        match self {
            Self::Loading { .. } => SaveVerdict::Reading,
            Self::Shown { content, .. } => content.judge_save(force, cx),
            Self::Deferred(deferred) => document(&deferred.session_tab).judge_save(force),
        }
    }

    /// 閉じる前に確かめるか。まだ作っていないタブ・それを読み込んでいるタブは、持っている本文の先頭で答える（先頭が空白
    /// だけでも、先頭が全部でなければ、残りに字があるかもしれないので確かめる）。読み終えたら書く読み込みの途中なら、
    /// 書けたら失うものがなくなるので、読み終えて書き終えてから決め直す（[`CloseCheck::once_written`]）
    pub(super) fn close_check(&self, cx: &App) -> CloseCheck {
        match self {
            Self::Shown { content, .. } => content.close_check(cx),
            Self::Loading {
                view,
                source: LoadingSource::File,
            } => view.read(cx).close_check(),
            Self::Deferred(deferred) => deferred.close_check(),
            Self::Loading {
                source: LoadingSource::Deferred { deferred, then },
                ..
            } => match then {
                LoadingFor::Writing { .. } => deferred.close_check().once_written(),
                LoadingFor::Other => deferred.close_check(),
            },
        }
    }

    /// ファイルの検索のプレビューに見せる中身（差分ビューアと、本文を持っていないまだ作っていないタブは `None`）。
    /// ファイルを開いている途中の読み込み中の表示は、中身をまだ持たないので空の中身
    pub(super) fn tab_text(&self) -> Option<TabText> {
        match self {
            Self::Shown { content, .. } => match content {
                TabContent::Text(tab) => Some(TabText::Text(tab.clone())),
                TabContent::Diff(_) => None,
            },
            Self::Loading {
                source: LoadingSource::File,
                ..
            } => Some(TabText::Loading),
            Self::Deferred(deferred)
            | Self::Loading {
                source: LoadingSource::Deferred { deferred, .. },
                ..
            } => deferred
                .session_tab
                .text
                .as_ref()
                .map(|text| TabText::FromSession(text.preview())),
        }
    }

    /// セッションに残す中身（差分ビューアと、使い捨てのタブ（キーの一覧）は残さない）。並び・ピン留めは今の `tab` に
    /// する。まだ作っていないタブとそれを読み込んでいるタブは、戻したときの中身をそのまま返す（本文も写さない）。新しく
    /// 開く途中のファイルは、本文を書かず、保存済みのファイルのタブとして残す
    pub(super) fn session_tab(&self, tab: Tab, cx: &App) -> Option<SessionTab> {
        match self {
            Self::Shown { content, .. } => {
                let (snapshot, text, cursor) = content.session_parts(cx)?;
                Some(SessionTab {
                    tab,
                    snapshot,
                    text,
                    cursor,
                    top_line: content.top_line(cx),
                })
            }
            Self::Loading {
                view,
                source: LoadingSource::File,
            } => Some(SessionTab {
                tab,
                snapshot: view.read(cx).session_snapshot()?,
                text: None,
                cursor: 0,
                top_line: 0,
            }),
            Self::Deferred(deferred)
            | Self::Loading {
                source: LoadingSource::Deferred { deferred, .. },
                ..
            } if document(&deferred.session_tab).is_disposable() => None,
            Self::Deferred(deferred)
            | Self::Loading {
                source: LoadingSource::Deferred { deferred, .. },
                ..
            } => Some(SessionTab {
                tab,
                ..deferred.session_tab.clone()
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use zz_core::app::document::{KnownDisk, Location};
    use zz_core::app::tabs::{Pin, TabId};

    use super::*;
    use crate::host::Host as _;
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
            top_line: 0,
        }
    }

    /// 画面を作るための中身を、本物と同じく本文のファイルを読む仕事を頼んでから決める（レーンを止めていなければ、
    /// テストの `Host` はその場で読む）
    fn open_deferred(deferred: &Deferred, host: &MemoryHost) -> Result<Opening, Message> {
        let text = deferred
            .text_file()
            .map(|file| smol::block_on(host.read_session_text(file)));
        deferred.opening(text)
    }

    /// 本文を戻せなかったときの知らせ（英語の文）
    fn problem(opening: &Opening) -> Option<String> {
        opening.problem.as_ref().map(ToString::to_string)
    }

    /// 本文のファイル `saved` を移す先（置き場と同じ決め方。開発のビルドでは `session.broken` の名前が違う）
    fn kept_path(saved: &str) -> String {
        crate::host::kept_text_path(Path::new(saved))
            .expect("a saved text in the data folder")
            .display()
            .to_string()
    }

    #[test]
    fn the_title_of_a_deferred_tab_is_decided_like_a_shown_one() {
        let deferred = |location, text| Deferred::new(session_tab(location, text));
        let file = deferred(Location::File(PathBuf::from("/w/a.txt")), None);
        assert_eq!(file.title, TabName::File("a.txt".to_string()));
        let untitled = deferred(Location::Untitled, Some("\n  memo  \nrest"));
        assert_eq!(untitled.title, TabName::Line("memo".to_string()));
        let blank = deferred(Location::Untitled, Some(" \n"));
        assert_eq!(blank.title, TabName::Untitled);
    }

    /// 画面を作るための中身は、ディスクの印をセッションに残したもののままにする（ファイルを読み直すタブの印は、
    /// 読む前に取ったものを `persist::open_from_session` が入れる）
    #[test]
    fn opening_keeps_the_stamp_from_the_session() {
        let host = MemoryHost::default().with_file("/w/a.txt", "abc\n");
        let kept = host.stamp("/w/a.txt");
        assert!(kept.is_some());
        let restored = |text| {
            let mut session_tab = session_tab(Location::File(PathBuf::from("/w/a.txt")), text);
            session_tab.snapshot.disk = KnownDisk::from(kept);
            Deferred::new(session_tab)
        };
        host.write_file("/w/a.txt", "from elsewhere\n");
        for deferred in [restored(Some("edited\n")), restored(None)] {
            assert_eq!(
                open_deferred(&deferred, &host)
                    .unwrap()
                    .session_tab
                    .snapshot
                    .disk,
                KnownDisk::from(kept)
            );
        }
    }

    /// 本文のファイル `path`（書いたときの長さ `len`、読んでおいた先頭 `head`）を指すタブ
    fn filed(location: Location, path: &str, len: u64, head: &str) -> Deferred {
        let reference = crate::host::TextRef::new(path.to_string(), len);
        let file = crate::host::TextFile::new(PathBuf::from(path), reference, head);
        Deferred::new(SessionTab {
            text: Some(SessionText::File(file)),
            ..session_tab(location, None)
        })
    }

    /// まだ読んでいない本文は、先頭でタイトルを決め、長さで空かを答える。閉じる前の確かめも先頭で決める
    /// （先頭が空白だけでも、残りがあれば確かめる）
    #[gpui_kit::test]
    fn a_text_not_read_yet_answers_from_its_head_and_length(cx: &mut gpui_kit::TestAppContext) {
        let memo = filed(Location::Untitled, "/s/1.txt", 100_000, "\n  memo  \nrest");
        assert_eq!(memo.title, TabName::Line("memo".to_string()));
        let empty = filed(Location::Untitled, "/s/2.txt", 0, "");
        let blank_head = filed(Location::Untitled, "/s/3.txt", 100_000, "   \n");
        let blank = filed(Location::Untitled, "/s/4.txt", 4, "   \n");
        cx.update(|cx| {
            let slot = |deferred| TabSlot::Deferred(deferred);
            let (memo, empty) = (slot(memo), slot(empty));
            let (blank_head, blank) = (slot(blank_head), slot(blank));
            assert!(!memo.is_text_empty(cx));
            assert!(empty.is_text_empty(cx));
            let confirm = CloseCheck::Confirm(Loss::UntitledContent);
            assert_eq!(memo.close_check(cx), confirm);
            assert_eq!(empty.close_check(cx), CloseCheck::Close);
            assert_eq!(blank_head.close_check(cx), confirm);
            assert_eq!(blank.close_check(cx), CloseCheck::Close);
            assert!(matches!(memo.tab_text(), Some(TabText::FromSession(text)) if &*text == "\n  memo  \nrest"));
        });
    }

    /// まだ作っていないタブも、閉じる前には確かめる（本文の先頭が空白だけでも、残りに中身があるかもしれない）
    #[gpui_kit::test]
    fn closing_asks_about_tabs_not_read_yet(cx: &mut gpui_kit::TestAppContext) {
        let tab = |path, len, head| TabSlot::Deferred(filed(Location::Untitled, path, len, head));
        let confirm = CloseCheck::Confirm(Loss::UntitledContent);
        cx.update(|cx| {
            let memo = tab("/s/1.txt", 100_000, "memo");
            let blank_head = tab("/s/3.txt", 100_000, "   \n");
            assert_eq!(memo.close_check(cx), confirm);
            assert_eq!(blank_head.close_check(cx), confirm);
        });
    }

    /// 選ばれたら本文のファイルを読む
    #[test]
    fn the_text_is_read_when_the_tab_is_opened() {
        let host = MemoryHost::default().with_session_text("/s/1.txt", "memo\nrest".as_bytes());
        let opening = open_deferred(
            &filed(Location::Untitled, "/s/1.txt", 9, "memo\nrest"),
            &host,
        )
        .unwrap();
        assert_eq!(
            opening.session_tab.text,
            Some(SessionText::from("memo\nrest"))
        );
        assert_eq!(opening.problem, None);
    }

    /// 本文のファイルがない無題のタブは、空で開いて知らせる
    #[test]
    fn an_untitled_tab_without_its_text_opens_empty_with_a_notice() {
        let host = MemoryHost::default();
        let opening =
            open_deferred(&filed(Location::Untitled, "/s/1.txt", 4, "memo"), &host).unwrap();
        assert_eq!(opening.session_tab.text, Some(SessionText::from("")));
        assert_eq!(
            problem(&opening).as_deref(),
            Some(
                "Cannot restore the text of this untitled tab (the saved text is missing), so it is empty"
            )
        );
    }

    /// 本文のファイルが壊れた無題のタブは、本文のファイルを `session.broken/` へ移してから、読めた所までで開き、
    /// 移した先を知らせる
    #[test]
    fn an_untitled_tab_with_a_damaged_text_keeps_it_aside_and_opens_what_could_be_read() {
        let saved = "/data/session/o/1-1.txt";
        let host = MemoryHost::default().with_session_text(saved, b"me\xffmo");
        let opening = open_deferred(&filed(Location::Untitled, saved, 9, "me"), &host).unwrap();
        assert_eq!(
            opening.session_tab.text,
            Some(SessionText::from("me\u{fffd}mo"))
        );
        let kept = kept_path(saved);
        assert_eq!(
            host.kept_session_text(&kept).as_deref(),
            Some(&b"me\xffmo"[..])
        );
        assert_eq!(
            problem(&opening),
            Some(format!(
                "The saved text of this untitled tab is damaged, so only what could be read is restored (the saved text is kept in {kept})"
            ))
        );
    }

    /// 保存していない変更の本文のファイルがないファイルのタブは、保存済みとしてディスクのファイルを開き直して
    /// 知らせる（ディスクの印は、読む前に取ったものを `persist::open_from_session` が入れる）
    #[test]
    fn a_file_tab_without_its_text_reopens_the_file_with_a_notice() {
        let host = MemoryHost::default().with_file("/w/a.txt", "on disk\n");
        let mut deferred = filed(
            Location::File(PathBuf::from("/w/a.txt")),
            "/s/1.txt",
            6,
            "edited",
        );
        deferred.session_tab.snapshot.changes = Changes::Unsaved;
        let opening = open_deferred(&deferred, &host).unwrap();
        assert_eq!(opening.session_tab.text, None);
        assert_eq!(opening.session_tab.snapshot.changes, Changes::Saved);
        assert_eq!(
            problem(&opening).as_deref(),
            Some(
                "Cannot restore the unsaved changes of /w/a.txt (the saved text is missing), so the file on disk is opened"
            )
        );
    }

    /// 保存していない変更の本文が壊れたファイルのタブは、本文のファイルを `session.broken/` へ移してから（読めた所も
    /// 捨てない）、ディスクのファイルを開き直し、移した先を知らせる
    #[test]
    fn a_file_tab_with_a_damaged_text_keeps_it_aside_and_reopens_the_file() {
        let saved = "/data/session/o/1-1.txt";
        let host = MemoryHost::default()
            .with_file("/w/a.txt", "on disk\n")
            .with_session_text(saved, b"edi");
        let mut deferred = filed(Location::File(PathBuf::from("/w/a.txt")), saved, 6, "edi");
        deferred.session_tab.snapshot.changes = Changes::Unsaved;
        let opening = open_deferred(&deferred, &host).unwrap();
        assert_eq!(opening.session_tab.text, None);
        assert_eq!(opening.session_tab.snapshot.changes, Changes::Saved);
        let kept = kept_path(saved);
        assert_eq!(host.kept_session_text(&kept).as_deref(), Some(&b"edi"[..]));
        assert_eq!(
            problem(&opening),
            Some(format!(
                "Cannot restore the unsaved changes of /w/a.txt (the saved text is damaged and is kept in {kept}), so the file on disk is opened"
            ))
        );
    }

    /// 壊れた本文を `session.broken/` へ移したあとで開けなかった・落ちたタブは、次に開くとき本文のファイルが
    /// ない。移した先にあれば、「ない」でなく移した先を知らせる
    #[test]
    fn a_text_kept_aside_before_is_named_instead_of_missing() {
        let saved = "/data/session/o/1-1.txt";
        let host = MemoryHost::default()
            .with_file("/w/a.txt", "on disk\n")
            .with_session_text(saved, b"me\xffmo");
        let kept = kept_path(saved);
        let untitled = filed(Location::Untitled, saved, 9, "me");
        open_deferred(&untitled, &host).unwrap();
        let opening = open_deferred(&untitled, &host).unwrap();
        assert_eq!(opening.session_tab.text, Some(SessionText::from("")));
        assert_eq!(
            problem(&opening),
            Some(format!(
                "Cannot restore the text of this untitled tab (the saved text was damaged and is kept in {kept}), so it is empty"
            ))
        );
        let mut file = filed(Location::File(PathBuf::from("/w/a.txt")), saved, 9, "me");
        file.session_tab.snapshot.changes = Changes::Unsaved;
        let opening = open_deferred(&file, &host).unwrap();
        assert_eq!(opening.session_tab.text, None);
        assert_eq!(opening.session_tab.snapshot.changes, Changes::Saved);
        assert_eq!(
            problem(&opening),
            Some(format!(
                "Cannot restore the unsaved changes of /w/a.txt (the saved text is damaged and is kept in {kept}), so the file on disk is opened"
            ))
        );
    }

    /// 本文のファイルを今は読めなければ（ないのではない。一時的かもしれない）、開かずに知らせる（本文のファイルは
    /// 指したまま。もう 1 度選ばれたら読み直す）
    #[test]
    fn a_text_that_cannot_be_read_now_leaves_the_tab_unopened() {
        let host = MemoryHost::default().with_session_text("/s/1.txt", b"memo\n");
        host.set_session_text_error("/s/1.txt", Some(std::io::ErrorKind::PermissionDenied));
        let deferred = filed(Location::Untitled, "/s/1.txt", 5, "memo\n");
        let message = open_deferred(&deferred, &host)
            .err()
            .map_or_else(String::new, |message| message.to_string());
        assert!(
            message.starts_with("Cannot read the saved text of memo now, so the tab is not opened"),
            "{message}"
        );
        host.set_session_text_error("/s/1.txt", None);
        let opening = open_deferred(&deferred, &host).unwrap();
        assert_eq!(opening.session_tab.text, Some(SessionText::from("memo\n")));
    }

    /// 壊れた本文のファイルを `session.broken/` へ移せなければ、開かずに知らせる（移せないまま参照を外すと、次の
    /// 書き出しで消してしまう）
    #[test]
    fn a_damaged_text_that_cannot_be_kept_aside_leaves_the_tab_unopened() {
        let saved = "/data/session/o/1-1.txt";
        let host = MemoryHost::default().with_session_text(saved, b"me\xffmo");
        host.set_session_texts_movable(false);
        let message = open_deferred(&filed(Location::Untitled, saved, 9, "me"), &host)
            .err()
            .map_or_else(String::new, |message| message.to_string());
        assert!(
            message.starts_with(
                "Cannot keep the damaged saved text of me aside, so the tab is not opened"
            ),
            "{message}"
        );
        assert_eq!(host.kept_session_text(&kept_path(saved)), None);
    }
}
