//! タブに載せているもの: 作った画面か、まだ作っていないタブ。
//!
//! セッションから戻すとき、選んでいるタブのほかは画面を作らず、ファイルも読まない（[`TabSlot::Deferred`]）。
//! 保存しておいた中身（[`SessionTab`]）をそのまま持ち、選ばれたときに裏のスレッドで読み込んで画面を作る
//! （読んでいる間は、読み込み中と出す仮の画面を見せる: [`TabSlot::Loading`]）。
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
use zz_core::config::TabStyle;
use zz_core::i18n::Message;
use zz_core::message;
use zz_core::syntax::Languages;
use zz_core::text::StringText;

use crate::document_view::DocumentView;
use crate::host::{SessionTab, SessionText, SessionTextRead, TextFile};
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
    /// まだ画面を作っていなかったタブを、裏のスレッドで読み込んでいる（`Workspace::load_deferred`）。読み込み中と出す
    /// 仮の画面（空の中身で、編集と保存を止める）を見せ、ほか（名前・閉じる前の確認・セッションの書き出しなど）は、
    /// まだ作っていないタブと同じく保存しておいた中身から答える（空の中身で答えて、保存していない本文を失わない）。
    /// 読み終えたら、同じ画面に読んだものを入れて画面を作ったタブにし（[`Self::Shown`]。画面は作り直さない）、
    /// 読めなければまだ作っていないタブに戻す
    Loading {
        content: TabContent,
        _subscriptions: Vec<Subscription>,
        deferred: Deferred,
        /// 読み終えたら書くか（閉じる前の確認は、書くなら読み終えて書き終えてから決め直す: [`Self::close_check`]）
        then: LoadingFor,
        /// 読み終えたことの合図（[`Self::loaded_before_writing`]）。送る側は送らずに、読み終えて（タブを
        /// 閉じて）このタブの持ち方を替えるときに一緒に落ちて、受け口を閉じる
        loaded: (smol::channel::Sender<()>, smol::channel::Receiver<()>),
    },
}

/// 何のために読み込んでいるか（[`TabSlot::Loading`]）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum LoadingFor {
    /// `:wa` で、読み終えたら書く
    Writing,
    /// 見せる・比べる・機微なタブの見直し
    Other,
}

/// タブの中身のありか（ファイルの検索のプレビューに見せる）
pub(super) enum TabText {
    /// 画面を作ってある
    View(Entity<DocumentView>),
    /// まだ画面を作っていないタブの、保存しておいた本文（ファイルにある本文は先頭だけ）
    FromSession(Arc<str>),
    /// まだ画面を作っていない機微なタブ（中身を見せない。見直しで開こうとして読めずに残したタブなど）
    Sensitive,
}

/// まだ画面を作っていないタブの、保存しておいた中身（写しは、裏のスレッドで読むときに渡す）
#[derive(Clone)]
pub(super) struct Deferred {
    session_tab: SessionTab,
    /// タブの名前（描くたびに本文を読まないよう、作るときに 1 回だけ決める）
    title: TabName,
    /// 機微なタブとして、見直しで開こうとしたか
    sensitive_opening: SensitiveOpening,
}

/// まだ画面を作っていない機微なタブを、見直し（`Workspace::review_sensitive`）で開こうとしたか。
///
/// 見直しはタブが替わるたび・打つたびに通るので、読めなかったタブを毎回読み直さない（読み込みも warn の行も
/// 1 回だけ）。利用者が選べば、見直しとは別のふつうの道で読む。定義を読み直したら、もう 1 回試す
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SensitiveOpening {
    /// まだ試していない
    Untried,
    /// 試して読めなかった
    Unreadable,
}

impl Deferred {
    /// 戻したタブ 1 つ（タイトルは本文の先頭だけで決める）。パスが機微な定義に当たれば、残しておいた言語によらず
    /// その言語にする（[`prefer_sensitive`]。前の起動では定義を読めなかったタブも、見直しで開いてセッションから外す）
    pub(super) fn new(mut session_tab: SessionTab) -> Self {
        prefer_sensitive(&mut session_tab, &crate::languages::current());
        let head = session_tab.text.as_ref().map(SessionText::head);
        let head = head.as_deref().map_or("", Document::title_head);
        let title = document(&session_tab).title(&StringText::new(head));
        Self {
            session_tab,
            title,
            sensitive_opening: SensitiveOpening::Untried,
        }
    }

    /// 機微なタブか（戻したときの言語で答える。パスが機微な定義に当たるタブは、戻したときにその言語にしてある）
    pub(super) fn is_sensitive(&self) -> bool {
        self.session_tab.snapshot.is_sensitive()
    }

    /// 本文を持つか（保存していない変更のあるタブ・無題のタブ）。持たないタブは、保存済みのファイルを読み直す
    pub(super) fn has_text(&self) -> bool {
        self.session_tab.text.is_some()
    }

    /// 読み込み中と出す仮の画面に開くもの: 付帯情報（言語・文字コード・機微かなど）は保存しておいたもので、中身は空
    pub(super) fn placeholder(&self) -> super::Open {
        super::Open::Placeholder(Box::new(document(&self.session_tab)))
    }

    /// 機微なタブで、見直しでまだ開こうとしていないか（開こうとして読めなかったタブは `false`）
    pub(super) fn awaits_sensitive_opening(&self) -> bool {
        self.session_tab.snapshot.is_sensitive()
            && self.sensitive_opening == SensitiveOpening::Untried
    }

    /// 見直しで開こうとして読めなかった（見直しからはもう試さない）
    pub(super) fn sensitive_opening_failed(&mut self) {
        self.sensitive_opening = SensitiveOpening::Unreadable;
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
    /// 設定が届かないので、ここで差し替えないと、機微かどうかが古い定義のままになる）。一覧になければそのまま。
    /// パスが機微な定義に当たるようになったなら、その言語にする（[`prefer_sensitive`]。画面を作ったタブと同じ）。
    /// 機微なタブとして開こうとして読めなかったタブも、もう 1 回試すことにする
    pub(super) fn refresh_language(&mut self, languages: &Languages) {
        let language = &mut self.session_tab.snapshot.language;
        if let Some(current) = languages.by_name(language.name()) {
            *language = current;
        }
        prefer_sensitive(&mut self.session_tab, languages);
        self.sensitive_opening = SensitiveOpening::Untried;
    }

    /// まだ解いていなかったパスを解いた（解いたパスの表に入った）: パスが解いたパスで機微な定義に当たれば、その言語に
    /// する（[`prefer_sensitive`]。定義は変わっていないので、読めなかったタブをもう 1 回試すことにはしない）
    pub(super) fn recheck_sensitive(&mut self, languages: &Languages) {
        prefer_sensitive(&mut self.session_tab, languages);
    }
}

/// ファイルのタブのパスが機微な定義に当たれば、今の言語によらずその言語にする（機微が勝つ。決まりは
/// [`zz_core::syntax::Language::overridden_by_sensitive`]）。
///
/// 当て方は開くときと同じで、解いたパスの表の解いたパス（リンクの先）でも当てる
/// （[`crate::languages::detect_path_with_real_path_in`]。前のセッションのあとで足した定義に、リンクの先だけが当たることが
/// あるため）。ファイルシステムには触らない。まだ解いていないパスは字面だけで当て、解いたら当て直す
/// （`Workspace::resolve_for_sensitive`）。当てるのは `languages` の定義
fn prefer_sensitive(session_tab: &mut SessionTab, languages: &Languages) {
    let snapshot = &mut session_tab.snapshot;
    let Some(path) = snapshot.location.path() else {
        return;
    };
    let detected = crate::languages::detect_path_with_real_path_in(languages, path);
    if let Some(language) = snapshot.language.overridden_by_sensitive(&detected) {
        snapshot.language = language;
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

    /// 裏で読み込んでいるタブ（読み込み中と出す仮の画面 `content` と、読んでいる後回しのタブ `deferred`）
    pub(super) fn loading(
        content: TabContent,
        subscriptions: Vec<Subscription>,
        deferred: Deferred,
        then: LoadingFor,
    ) -> Self {
        Self::Loading {
            content,
            _subscriptions: subscriptions,
            deferred,
            then,
            loaded: smol::channel::bounded(1),
        }
    }

    /// 読み終えたら書く読み込みの途中なら、読み終えたら（読めなかったときも、タブを閉じたときも）終わる Future
    pub(super) fn loaded_before_writing(&self) -> Option<impl Future<Output = ()> + use<>> {
        let Self::Loading {
            then: LoadingFor::Writing,
            loaded,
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

    /// 作ってある画面（読み込んでいるタブは、読み込み中と出す仮の画面）
    pub(super) fn content(&self) -> Option<&TabContent> {
        match self {
            Self::Shown { content, .. } | Self::Loading { content, .. } => Some(content),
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
            Self::Deferred(deferred) | Self::Loading { deferred, .. } => {
                deferred.title.clone().render(crate::i18n::language())
            }
        }
    }

    /// タブバーに出す名前（`style` に合わせて切り詰める。差分のタブは左右を別々に切る。無題のタブの行は、
    /// 切り詰める前の行を末尾で 1 度だけ切る）
    pub(super) fn label(&self, style: TabStyle, selected: bool, cx: &App) -> String {
        let language = crate::i18n::language();
        match self {
            Self::Shown {
                content: TabContent::Diff(view),
                ..
            } => style
                .label(view.read(cx).tab_title(), selected)
                .into_owned(),
            Self::Shown {
                content: TabContent::Document(view),
                ..
            } => {
                let name = view.read(cx).tab_name(cx);
                style.label(name.tab_title(language), selected).into_owned()
            }
            Self::Deferred(deferred) | Self::Loading { deferred, .. } => style
                .label(deferred.title.tab_title(language), selected)
                .into_owned(),
        }
    }

    /// 開いているファイル（無題のタブ・差分ビューアなら `None`）
    pub(super) fn path(&self, cx: &App) -> Option<PathBuf> {
        match self {
            Self::Shown { content, .. } => content.path(cx),
            Self::Deferred(deferred) | Self::Loading { deferred, .. } => {
                deferred.path().map(Path::to_path_buf)
            }
        }
    }

    /// 開いているファイルの名前（パスを写さずに読む）
    pub(super) fn file_name<'a>(&'a self, cx: &'a App) -> Option<&'a std::ffi::OsStr> {
        match self {
            Self::Shown { content, .. } => content.file_name(cx),
            Self::Deferred(deferred) | Self::Loading { deferred, .. } => {
                deferred.path()?.file_name()
            }
        }
    }

    pub(super) fn has_unsaved_changes(&self, cx: &App) -> bool {
        match self {
            Self::Shown { content, .. } => content.has_unsaved_changes(cx),
            Self::Deferred(deferred) | Self::Loading { deferred, .. } => {
                deferred.has_unsaved_changes()
            }
        }
    }

    /// 読み取り専用の文書のタブか（まだ作っていないタブは、保存しておいた付帯情報で答える）
    pub(super) fn is_read_only(&self, cx: &App) -> bool {
        match self {
            Self::Shown { content, .. } => content.is_read_only(cx),
            Self::Deferred(deferred) | Self::Loading { deferred, .. } => deferred.is_read_only(),
        }
    }

    /// 機微な文書のタブか（まだ作っていないタブは、保存しておいた付帯情報で答える。タブが替わるたび・打つたびに
    /// 尋ねられるので、文書は作らない）
    pub(super) fn is_sensitive(&self, cx: &App) -> bool {
        match self {
            Self::Shown { content, .. } => content.is_sensitive(cx),
            Self::Deferred(deferred) | Self::Loading { deferred, .. } => {
                deferred.session_tab.snapshot.is_sensitive()
            }
        }
    }

    /// 最近開いたファイルに足すか（機微なタブと、まだファイルのない新しいファイルのタブは足さない。
    /// [`zz_core::app::document::Document::remembers_as_recent`] と同じ答え）
    pub(super) fn remembers_as_recent(&self, cx: &App) -> bool {
        match self {
            Self::Shown { content, .. } => content.remembers_as_recent(cx),
            Self::Deferred(deferred) | Self::Loading { deferred, .. } => {
                document(&deferred.session_tab).remembers_as_recent()
            }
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
            Self::Deferred(deferred) | Self::Loading { deferred, .. } => {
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
    /// 書く仕事はその印と比べる）。読み込んでいるタブは書かない（読み込み中の空の中身で書かない。ファイルを読んで
    /// いるタブと同じ）
    pub(super) fn judge_save(&self, force: SaveForce, cx: &App) -> SaveVerdict {
        match self {
            Self::Loading { .. } => SaveVerdict::Reading,
            Self::Shown { content, .. } => content
                .document()
                .map_or(SaveVerdict::Write, |view| view.read(cx).judge_save(force)),
            Self::Deferred(deferred) => document(&deferred.session_tab).judge_save(force),
        }
    }

    /// 閉じる前に確かめるか。まだ作っていないタブ・読み込んでいるタブは、持っている本文の先頭で答える（先頭が空白
    /// だけでも、先頭が全部でなければ、残りに字があるかもしれないので確かめる）。読み終えたら書く読み込みの途中なら、
    /// 書けたら失うものがなくなるので、読み終えて書き終えてから決め直す（[`CloseCheck::once_written`]）
    pub(super) fn close_check(&self, cx: &App) -> CloseCheck {
        match self {
            Self::Shown { content, .. } => content.close_check(cx),
            Self::Deferred(deferred) => deferred.close_check(),
            Self::Loading { deferred, then, .. } => match then {
                LoadingFor::Writing => deferred.close_check().once_written(),
                LoadingFor::Other => deferred.close_check(),
            },
        }
    }

    /// ウインドウを閉じる・終了する前に確かめるか（[`Document::quit_check`]。セッションに残るタブは確かめない）。
    ///
    /// まだ作っていないタブ・読み込んでいるタブは確かめない: 機微なタブでも、セッションに書き続ける
    /// （[`Self::session_tab`]。読めずに開けなかった機微なタブだけがまだ作っていないまま残る）ので、終了しても
    /// 失うものがない
    pub(super) fn quit_check(&self, cx: &App) -> CloseCheck {
        match self {
            Self::Shown { content, .. } => content.quit_check(cx),
            Self::Deferred(_) | Self::Loading { .. } => CloseCheck::Close,
        }
    }

    /// ファイルの検索のプレビューに見せる中身（差分ビューアと、本文を持っていないまだ作っていないタブは `None`）
    pub(super) fn tab_text(&self) -> Option<TabText> {
        match self {
            Self::Shown { content, .. } => content.document().cloned().map(TabText::View),
            Self::Deferred(deferred) | Self::Loading { deferred, .. }
                if deferred.is_sensitive() =>
            {
                Some(TabText::Sensitive)
            }
            Self::Deferred(deferred) | Self::Loading { deferred, .. } => deferred
                .session_tab
                .text
                .as_ref()
                .map(|text| TabText::FromSession(text.preview())),
        }
    }

    /// セッションに残す中身（差分ビューアと、使い捨てのタブ（キーの一覧）と、機微なタブは残さない）。並び・ピン
    /// 留めは今の `tab` にする。まだ作っていないタブと読み込んでいるタブは、戻したときの中身をそのまま返す（本文も
    /// 写さない。読み込み中と出す仮の画面の空の中身は書かない）。
    ///
    /// まだ作っていない機微なタブは、ここでは外さない: 画面を作って（本文をメモリーに読んで）から外す
    /// （`Workspace::review_sensitive`）。読めずに作れなかったタブは、外すと本文のファイルが消えて中身を失うので、
    /// 書き続ける
    pub(super) fn session_tab(&self, tab: Tab, cx: &App) -> Option<SessionTab> {
        match self {
            Self::Shown { content, .. } => {
                let view = content.document()?.read(cx);
                if !view.keeps_in_session() {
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
            Self::Deferred(deferred) | Self::Loading { deferred, .. }
                if document(&deferred.session_tab).is_disposable() =>
            {
                None
            }
            Self::Deferred(deferred) | Self::Loading { deferred, .. } => Some(SessionTab {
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

    /// セッションから戻したタブと、定義を読み直したタブの引き直しは、開くときと同じように解いたパスの表の解いたパス
    /// （リンクの先）でも当てる（前のセッションのあとで足した定義に、リンクの先だけが当たるタブも機微にする）。
    /// まだ解いていないパスは字面だけで当て、解いたら当て直す（[`Deferred::recheck_sensitive`]）。
    /// 定義のフォルダの名前は、ほかのテストに当たらないもの
    #[test]
    fn a_restored_tab_under_a_linked_folder_prefers_the_sensitive_language() {
        let location = || Location::File(PathBuf::from("/w/link/data.zzslot"));
        // 定義を足す前は、ふつうのタブ
        let mut deferred = Deferred::new(session_tab(location(), None));
        assert!(!deferred.is_sensitive());
        crate::languages::keep_for_tests(
            zz_core::syntax::LanguageDefinition::parse(
                "name = \"Sample Slot\"\npaths = [\"zzslotvault/*\"]\nsensitive = true\n",
            )
            .unwrap(),
        );
        // まだ解いていなければ、字面だけで当てる
        assert!(!Deferred::new(session_tab(location(), None)).is_sensitive());
        let mut unresolved = Deferred::new(session_tab(location(), None));
        crate::paths::remember_real_path(
            Path::new("/w/link/data.zzslot"),
            Some(PathBuf::from("/w/zzslotvault/data.zzslot")),
        );
        // 解いたら当て直す
        unresolved.recheck_sensitive(&crate::languages::current());
        assert!(unresolved.is_sensitive());
        // セッションから戻すとき
        assert!(Deferred::new(session_tab(location(), None)).is_sensitive());
        // 定義を読み直したとき（まだ画面を作っていないタブ）
        deferred.refresh_language(&crate::languages::current());
        assert!(deferred.is_sensitive());
    }

    /// 定義を読み直したときは、渡された言語の一覧で機微かを決める（今の一覧 `current()` にない機微な定義でも、
    /// 渡された一覧にあれば機微な言語にする）。定義の拡張子は、ほかのテストに当たらないもの
    #[test]
    fn refreshing_a_tab_finds_the_sensitive_language_in_the_given_list() {
        let location = Location::File(PathBuf::from("/nonexistent/zz/data.zzrefreshed"));
        let mut deferred = Deferred::new(session_tab(location, None));
        assert!(!deferred.is_sensitive());
        let mut languages = Languages::builtin();
        languages.add(
            zz_core::syntax::LanguageDefinition::parse(
                "name = \"Sample Refreshed\"\nextensions = [\"zzrefreshed\"]\nsensitive = true\n",
            )
            .expect("the definition is valid"),
        );
        assert!(
            crate::languages::current()
                .by_name("Sample Refreshed")
                .is_none()
        );
        deferred.refresh_language(&languages);
        assert!(deferred.is_sensitive());
        assert_eq!(
            deferred.session_tab.snapshot.language.name(),
            "Sample Refreshed"
        );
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

    /// まだ作っていないタブは、機微なタブでもセッションに書き続けるので、終了の前には確かめない（閉じる前には、
    /// 機微かによらず確かめる）
    #[gpui_kit::test]
    fn quitting_does_not_ask_about_tabs_not_read_yet(cx: &mut gpui_kit::TestAppContext) {
        let definition = zz_core::syntax::LanguageDefinition::parse(
            "name = \"Sample Secret\"\nextensions = [\"zzsecret\"]\nsensitive = true\n",
        )
        .expect("the definition is valid");
        let mut languages = Languages::builtin();
        languages.add(definition);
        let secret = languages.by_name("Sample Secret").expect("added");
        let tab = |path, len, head, sensitive: bool| {
            let mut deferred = filed(Location::Untitled, path, len, head);
            if sensitive {
                deferred.session_tab.snapshot.language = secret.clone();
            }
            TabSlot::Deferred(deferred)
        };
        let confirm = CloseCheck::Confirm(Loss::UntitledContent);
        cx.update(|cx| {
            for sensitive in [false, true] {
                let memo = tab("/s/1.txt", 100_000, "memo", sensitive);
                let blank_head = tab("/s/3.txt", 100_000, "   \n", sensitive);
                assert_eq!(memo.close_check(cx), confirm);
                assert_eq!(blank_head.close_check(cx), confirm);
                assert_eq!(memo.quit_check(cx), CloseCheck::Close);
                assert_eq!(blank_head.quit_check(cx), CloseCheck::Close);
            }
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
