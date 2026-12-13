//! セッション（タブの並びと無題のタブ）の書き出しと復元。
//!
//! 変わってから少し待って `session.json` と本文のファイルに書き出す（`crate::host::session`。本文は変わったタブ
//! だけ書く）。待つのは、前回の書き出しにかかった時間の 10 倍（最低 0.5 秒。[`persist_delay`]）。大きい本文を
//! 打ち続けても、書き出しに使う時間が 1 割を超えない。終了するとき・ウインドウを閉じるときにも書き出すので、終了の確認はしない。重なった書き出しは
//! [`SessionPersister`] が順に通す。
//!
//! 裏で保存を書いているタブは、書き終えるまで、前に書き出した中身のまま書き出す（[`WritingTabs::AsLastWritten`]。
//! 保存と同じ量の本文をもう 1 度書かない。ほかのタブは書き出す）。終了するとき・ウインドウを閉じるときは、保存して
//! いない変更として本文ごと書き出す（[`WritingTabs::WithText`]。書き終える前にプロセスが終わっても本文を失わない）。
//!
//! 復元は 2 段に分ける。[`restore`] は並びだけを戻し（ファイルを読まない）、選ばれたタブを [`open_from_session`] で開く。
//! 読むファイルは [`file_to_read`] が決め、読んだものを [`open_from_session`] に渡す（読むのは呼び出し側が I/O
//! ワーカーで）。何を読み、何を開くかの判断をディスクなしで確かめられる。

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use gpui_kit::{App, Context};
use zz_core::app::document::{Document, FileWork, KnownDisk, Location, Snapshot};
use zz_core::app::tabs::{TabId, Tabs};
use zz_core::encoding::{
    DecodedFile, OriginalBytes, OriginalLineEndings, TextEncoding, original_bytes,
};
use zz_core::sheet::line_endings::judge;

use zz_core::i18n::Message;
use zz_core::message;

use super::{Open, Workspace};
use crate::document_view::Shown;
use crate::host::{FileRead, Host, LoadError, WriteOutcome};
use crate::host::{Session, SessionTab, SessionText};
use crate::tab_content::TabContent;

/// セッションに書く保存の一時ファイルの数の上限（消せずに残ったものが増え続けないよう、新しいほうから残す）
const SAVE_TEMPORARIES_KEPT: usize = 100;

/// 最初に変わってから書き出すまでの、いちばん短い待ち時間。待っている間の変化はまとめて 1 回で書く（続けて
/// 変わっていても、止まるのを待たずにこの間隔で書く間引き）
const PERSIST_DELAY: Duration = Duration::from_millis(500);

/// 最初に変わってから書き出すまでの待ち時間: 前回の書き出しにかかった時間の 10 倍（[`PERSIST_DELAY`] より短くは
/// しない）。小さい本文は書き出しが速いので、[`PERSIST_DELAY`] のまま
fn persist_delay(last_took: Duration) -> Duration {
    PERSIST_DELAY.max(last_took.saturating_mul(10))
}

/// 裏で保存を書いているタブを、セッションにどう書き出すか
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WritingTabs {
    /// 前に書き出した中身のまま（変わってから少し待って書き出すとき）。書いている間はまだ保存済みでないので、
    /// 今の中身を書き出すと、保存と同じ量の本文をもう 1 度書く。前に書き出していなければ、そのタブは書き出さない
    AsLastWritten,
    /// 保存していない変更として、本文ごと（終了するとき・ウインドウを閉じるとき）。書き終える前にプロセスが終わると、
    /// ファイルが書きかけになりうるため
    WithText,
}

impl Workspace {
    /// 少し待ってから書き出す（待っている間に変わっても、まとめて 1 回）
    pub(super) fn schedule_persist(&mut self, cx: &mut Context<Self>) {
        // セッションを持たないウインドウ（差分ビューア・ほかの zz がセッションを使っている）は、持ち主の zz の
        // セッションを上書きしない
        if self.persisting.is_some() || !self.launch.keeps_session() {
            return;
        }
        let delay = persist_delay(self.session_persister.last_took());
        self.persisting = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(delay).await;
            let Ok(Some((session, ticket, host, writer))) = this.update(cx, |this, cx| {
                // 次の変更で、また予約できるようにする。この処理の `Task` は捨てると取り消されて、
                // 下の書き出しまでたどり着かない。捨てずに手放す（detach）ので、最後まで走る
                if let Some(running) = this.persisting.take() {
                    running.detach();
                }
                this.remember_open_files(cx);
                let ticket = this.session_persister.ticket();
                let (host, writer) = (this.host.clone(), this.session_persister.clone());
                Some((
                    this.session(WritingTabs::AsLastWritten, cx),
                    ticket,
                    host,
                    writer,
                ))
            }) else {
                return;
            };
            let failure = cx
                .background_executor()
                .spawn(async move {
                    writer.write(ticket, host.as_ref(), &session, WrittenOn::Background)
                })
                .await;
            if let Some(message) = failure {
                let _ = this.update(cx, |this, cx| {
                    this.post_notice(Shown::error(&message), cx);
                });
            }
        }));
    }

    /// すぐに書き出す（ウインドウが消えるとき・終了するとき・その前に裏の保存を待つとき。最後のタブを閉じたときは、
    /// ウインドウが消えるとき）。裏で保存を書いているタブは、保存していない変更として本文ごと書き出す
    /// （[`WritingTabs::WithText`]）。書けなくても知らせる先がない（ウインドウを閉じている）ので、ログに残すだけ
    pub(super) fn persist_now(&mut self, cx: &App) {
        self.persisting = None;
        if !self.launch.keeps_session() {
            return;
        }
        let ticket = self.session_persister.ticket();
        let session = self.session(WritingTabs::WithText, cx);
        let _ =
            self.session_persister
                .write(ticket, self.host.as_ref(), &session, WrittenOn::UiThread);
    }

    /// 開いているファイルで、最近使ったファイルにまだないものを足す（機微なタブと新しいファイルのタブのファイルは
    /// 足さない）
    pub(super) fn remember_open_files(&mut self, cx: &mut Context<Self>) {
        let paths: Vec<PathBuf> = self
            .slots_in_order()
            .filter(|(_, slot)| slot.remembers_as_recent(cx))
            .filter_map(|(_, slot)| slot.path(cx))
            .collect();
        self.recent.include_all(&paths, cx);
    }

    /// 今の中身（文書のタブだけ。差分ビューアと使い捨てのタブと機微なタブは残さない）。残さないタブを選んでいたら、
    /// 近くの残すタブを選んでおく。
    /// まだ画面を作っていないタブは、戻したときの中身をそのまま残す。裏で保存を書いているタブは `writing` のとおり
    /// （[`WritingTabs`]）。作った中身は、次に書いているタブの前の中身として覚える。
    ///
    /// 保存していないタブの全文は、エディタコンポーネントの Rope の clone（O(1)。
    /// [`SessionText::Live`]）で渡し、画面のスレッドでは写さない
    /// （書くのは裏のスレッドで、本文が変わったタブだけ塊ごとに流す。`session.snapshot` のスパンで測る）
    fn session(&mut self, writing: WritingTabs, cx: &App) -> Session {
        let _span = crate::instrument::span("session.snapshot");
        let last = std::mem::take(&mut self.last_session_tabs);
        let mut kept_last = 0;
        let tabs: Vec<SessionTab> = self
            .slots_in_order()
            .filter_map(|(tab, slot)| {
                let view = slot
                    .content()
                    .and_then(TabContent::document)
                    .map(|view| view.read(cx))
                    .filter(|view| view.file_work() == Some(FileWork::Writing));
                match (view, writing) {
                    (None, _) => slot.session_tab(tab, cx),
                    (Some(_), WritingTabs::AsLastWritten) => {
                        let kept = last.get(&tab.id)?;
                        kept_last += 1;
                        Some(SessionTab {
                            tab,
                            ..kept.clone()
                        })
                    }
                    (Some(view), WritingTabs::WithText) => view.keeps_in_session().then(|| {
                        let (snapshot, text, cursor) = view.session_parts_while_writing(cx);
                        SessionTab {
                            tab,
                            snapshot,
                            text,
                            cursor,
                        }
                    }),
                }
            })
            .collect();
        if kept_last > 0 {
            log::debug!("session.writing_tabs_kept count={kept_last}");
        }
        self.last_session_tabs = tabs
            .iter()
            .map(|session_tab| (session_tab.tab.id, session_tab.clone()))
            .collect();
        let kept = |id| tabs.iter().any(|session_tab| session_tab.tab.id == id);
        Session {
            selected: self.tabs.nearest_selected(kept),
            tabs,
            save_temporaries: self.session_save_temporaries(cx),
        }
    }

    /// セッションに書く保存の一時ファイル: 前の起動から消せずに残っているものと、このウインドウで一時ファイルに
    /// 書いている・終了で手放した保存のもの（機微な保存のものは入れない: [`WriteOutcome::session_temporary`]）。
    /// 新しいほうから [`SAVE_TEMPORARIES_KEPT`] 個まで
    fn session_save_temporaries(&mut self, cx: &App) -> Vec<PathBuf> {
        let mut temporaries = self.save_temporaries.clone();
        temporaries.extend(
            self.writes_in_flight(cx)
                .iter()
                .filter_map(WriteOutcome::session_temporary),
        );
        let excess = temporaries.len().saturating_sub(SAVE_TEMPORARIES_KEPT);
        temporaries.drain(..excess);
        temporaries
    }

    /// 前の起動が残した保存の一時ファイル（戻したセッションの `save_temporaries`）を、裏のスレッドで消すよう頼む
    /// （起動のとき。セッションの持ち主だけ）。消し終えたら、消せずに残ったものを覚えて書き出す（次の起動でもう 1 度）
    pub(super) fn remove_save_temporaries(&mut self, cx: &mut Context<Self>) {
        if self.save_temporaries.is_empty() {
            return;
        }
        let removing = self
            .host
            .remove_save_temporaries(self.save_temporaries.clone());
        cx.spawn(async move |this, cx| {
            let kept = removing.await;
            let _ = this.update(cx, |this, cx| {
                this.save_temporaries = kept;
                this.schedule_persist(cx);
            });
        })
        .detach();
    }
}

/// セッションの書き出しを 1 つずつ、中身を作った順に通す。
///
/// 書き出しは裏のスレッド（変わってから少し待って）と前面（終了するとき）の両方から走るので、重なることがある。
/// 中身を作るときに番号（[`Self::ticket`]）を取り、書くときは前に書いたものより新しい中身だけを書く。
/// 古い中身で新しい中身を上書きしない。
/// 書けなかったことは、続けて失敗している間は 1 度だけ知らせる（書ければ、次の失敗でまた知らせる）
#[derive(Default)]
pub(super) struct SessionPersister {
    /// 最後に渡した番号
    issued: AtomicU64,
    /// 前回の書き出しにかかった時間（マイクロ秒）。次の書き出しまでの待ち時間を決める（[`persist_delay`]）。
    /// 書いている間も画面のスレッドが待たずに読めるよう、`state` の外に置く
    last_took_micros: AtomicU64,
    state: Mutex<WriterState>,
}

#[derive(Default)]
struct WriterState {
    /// 最後に書こうとした中身の番号
    last: u64,
    health: Health,
}

/// 書き出しをどのスレッドで書くか。書くときのスパンの名前を分ける。場面の再生では、止まりの見張りが
/// 裏のスレッドの書き出しの間を止まりに数えない（`watchdog::OFF_UI_SPANS`）ので、同じ名前だと、画面のスレッドの
/// 書き出しが遅くても数えなくなる
#[derive(Clone, Copy)]
pub(super) enum WrittenOn {
    /// 変わってから少し待って、裏のスレッドで書く（`session.persist`）
    Background,
    /// 終了するとき・ウインドウを閉じるときに、画面のスレッドですぐ書く（`session.persist_now`）
    UiThread,
}

impl WrittenOn {
    fn span_name(self) -> &'static str {
        match self {
            Self::Background => "session.persist",
            Self::UiThread => "session.persist_now",
        }
    }
}

/// 書き出しがうまくいっているか
#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Health {
    #[default]
    Writing,
    /// 書けなかったと知らせた（続けて失敗している間は、もう知らせない）
    Failing,
}

impl SessionPersister {
    /// 書き出す中身を作るときに取る番号（あとで取ったものほど大きい）
    pub(super) fn ticket(&self) -> u64 {
        self.issued.fetch_add(1, Ordering::Relaxed) + 1
    }

    /// 前回の書き出しにかかった時間（まだ書いていなければ 0）
    fn last_took(&self) -> Duration {
        Duration::from_micros(self.last_took_micros.load(Ordering::Relaxed))
    }

    /// 前回の書き出しにかかった時間を入れる（テストで、大きい本文の書き出しが遅かったことにする）
    #[cfg(test)]
    pub(super) fn set_last_took(&self, took: Duration) {
        let micros = u64::try_from(took.as_micros()).unwrap_or(u64::MAX);
        self.last_took_micros.store(micros, Ordering::Relaxed);
    }

    /// `ticket` を取ったときの中身を書き出す。もっと新しい中身をもう書いていれば何もしない。
    /// 返すのは、利用者に知らせること（書けなかった最初の 1 度だけ）
    pub(super) fn write(
        &self,
        ticket: u64,
        host: &dyn Host,
        session: &Session,
        on: WrittenOn,
    ) -> Option<Message> {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if ticket <= state.last {
            log::debug!(
                "session.save_skipped reason=older ticket={ticket} last={}",
                state.last
            );
            return None;
        }
        state.last = ticket;
        let started = Instant::now();
        let written = {
            let _span = crate::instrument::span(on.span_name());
            host.persist_session(session)
        };
        // テストでは測った時間を使わない（混んだ機械で止められていた時間まで数えると、続けて書くテストの待ち時間が
        // 延びて揺れる。書き出しが遅かったことにするテストは `set_last_took` で入れる）
        if cfg!(not(test)) {
            let took = u64::try_from(started.elapsed().as_micros()).unwrap_or(u64::MAX);
            self.last_took_micros.store(took, Ordering::Relaxed);
        }
        match written {
            Ok(()) => {
                state.health = Health::Writing;
                None
            }
            Err(error) => {
                log::warn!("session.save_failed error={}", crate::logger::value(&error));
                let first = state.health == Health::Writing;
                state.health = Health::Failing;
                first.then(|| {
                    message!(
                        "Cannot save the session (open tabs and untitled tabs): {}",
                        error
                    )
                })
            }
        }
    }
}

/// 保存しておいたセッションからタブの並びを戻す。ファイルは読まず、画面も作らない（選ばれたときに
/// [`open_from_session`] で開く）。同じ ID は最初のものだけ。返す中身は並び（[`Tabs`]）のタブと 1 対 1 に対応する。
/// 1 つもなければ、ID 1 のタブ 1 つの並びと空の中身を返す（呼び出し側が空の無題のタブを載せる）
pub(super) fn restore(session: Option<Session>) -> (Tabs, Vec<SessionTab>) {
    let (session_tabs, selected) = session.map_or((Vec::new(), None), |s| (s.tabs, s.selected));
    let mut kept: Vec<SessionTab> = Vec::new();
    for session_tab in session_tabs {
        if !kept.iter().any(|tab| tab.tab.id == session_tab.tab.id) {
            kept.push(session_tab);
        }
    }
    let order: Vec<_> = kept.iter().map(|session_tab| session_tab.tab).collect();
    match Tabs::restore(&order, selected) {
        Some(tabs) => (tabs, kept),
        None => (Tabs::new(TabId::new(1)), Vec::new()),
    }
}

/// 保存しておいたタブ 1 つを開く前に読むファイルと、その文字コード（読んだものを [`open_from_session`] に渡す）。
/// 読まなくてよければ `None`。
///
/// 開き直すときは、セッションに残した文字コードで読む（その文字コードで読めなければ判別する: [`crate::host::ReadAs::Like`]）。
/// 利用者が「文字コードを指定して開き直す」で選んだものを、判別し直して失わないため。
///
/// 改行コードが混在したファイルの記録と、読んだときの符号の記録（Shift_JIS・EUC-JP）は、どちらもセッションに
/// 残していないので、読んだ内容から作り直す。保存していない変更のあるタブは、混在の記録を持っていたとき
/// （メニューでそろえたタブで混在が戻らないように）か、符号の記録を持ちうる文字コードのときだけ、元のファイルを
/// 読む。両方要っても読むのは 1 度
pub(super) fn file_to_read(session_tab: &SessionTab) -> Option<(PathBuf, TextEncoding)> {
    let snapshot = &session_tab.snapshot;
    let path = snapshot.location.path()?;
    // ファイルにある本文は、まだ読んでいなければ持っていないのと同じ（[`open_from_session`]）
    let has_text = session_tab
        .text
        .as_ref()
        .is_some_and(|text| !matches!(text, SessionText::File(_)));
    let reads =
        !has_text || snapshot.mixed_line_endings || original_bytes::may_keep(snapshot.encoding);
    reads.then(|| (path.to_path_buf(), snapshot.encoding))
}

/// 保存しておいたタブ 1 つを開く。`read` は [`file_to_read`] で決めたファイルを読んだもの（読まなかったら `None`）。
/// 本文を持たないタブ（保存済みのファイル）は読んだもので開き、読めなければ知らせる文を返す。
///
/// 文字コードと改行コードは、読んだものにする（保存済みのファイルなら残したものと同じはず。違えば外で書き換えられた
/// ので、ファイルに合わせる。合わせないと、次に保存したときに書き換わってしまう）。ディスクの印は、読む前に取った
/// もの。保存していない変更のあるタブは、本文と印はセッションに残したもののまま、読んだもので記録だけを作り直す。
/// 読めない・混在がなくなっていたら（外で書き換えられた）、記録なしで既定だけで保存する
pub(super) fn open_from_session(
    session_tab: SessionTab,
    read: Option<FileRead>,
) -> Result<Open, Message> {
    let mut snapshot = session_tab.snapshot;
    let mut original = None;
    let mut original_bytes = None;
    // ファイルにある本文は、画面を作る前に読んである（`Deferred::opening`）
    let text = session_tab.text.and_then(|text| {
        let loaded = text.loaded();
        if loaded.is_none() {
            log::warn!("session.text_not_read_yet");
        }
        loaded
    });
    let text = match (text, &snapshot.location) {
        (Some(text), Location::File(path)) => {
            // 控えから戻した本文には、改行の混在も符号の記録も入っていない。どちらかが要るときだけ
            // 読んである
            if let Some(read) = read {
                let records = records_from(path, &snapshot, read.file);
                original = records.0;
                original_bytes = records.1;
            }
            text
        }
        (Some(text), Location::Untitled) => text,
        (None, Location::File(path)) => {
            let Some(read) = read else {
                log::warn!("session.file_not_read");
                return Err(cannot_restore(
                    path,
                    &std::io::Error::from(std::io::ErrorKind::NotFound),
                ));
            };
            match read.file {
                Ok(loaded) => {
                    snapshot.encoding = loaded.encoding;
                    snapshot.disk = KnownDisk::from(read.stamp);
                    // 読み直すので、区切り文字も今の言語から決め直す（読み込んだときの言語のものになる）
                    snapshot.cell_delimiter = snapshot.language.delimiter();
                    let judged = judge(&loaded.text, &loaded.line_endings, snapshot.cell_delimiter);
                    snapshot.line_endings = judged.defaults;
                    original = judged.original;
                    original_bytes = loaded.original_bytes;
                    Arc::from(loaded.text.into_inner())
                }
                Err(error) => {
                    // ログにはファイルの名前だけを書く（フォルダの名前を含む知らせの文は、trace の行にだけ出る）
                    log::warn!(
                        "session.reopen_failed name={} error={}",
                        crate::logger::file_value(path),
                        crate::logger::value(&error)
                    );
                    return Err(cannot_restore(path, &error));
                }
            }
        }
        (None, Location::Untitled) => Arc::from(""),
    };
    let mut document = Document::restore(snapshot, &text);
    document.set_original_line_endings(original);
    document.set_original_bytes(original_bytes);
    Ok(Open::Restored {
        document: Box::new(document),
        text,
        cursor: session_tab.cursor,
    })
}

/// 保存済みのファイル `path` を開き直せなかった知らせ
fn cannot_restore(path: &Path, error: &dyn std::fmt::Display) -> Message {
    message!("Cannot restore the tab for {}: {}", path.display(), error)
}

/// 保存していない変更のあるタブのために、元のファイル `path` を読み直したもの `read` から記録を作る。
/// 返すのは（改行の混在の記録、読んだときの符号の記録）。読めない・記録が要らない・なくなっていたら `None`。
///
/// 混在の記録と符号の記録の両方が要るときも、同じ読み直しから作る
fn records_from(
    path: &Path,
    snapshot: &Snapshot,
    read: Result<DecodedFile, LoadError>,
) -> (Option<OriginalLineEndings>, Option<OriginalBytes>) {
    match read {
        Ok(loaded) => {
            // 改行の混在の記録は、混在しているときだけ要る（判定にかかる時間を無駄にしない）
            let original = snapshot.mixed_line_endings.then(|| {
                judge(&loaded.text, &loaded.line_endings, snapshot.cell_delimiter).original
            });
            (original.flatten(), loaded.original_bytes)
        }
        Err(error) => {
            log::warn!(
                "session.reread_failed name={} error={}",
                crate::logger::file_value(path),
                crate::logger::value(&error)
            );
            // フォルダの名前（利用者の名前を含む）は trace だけ
            log::trace!(
                "session.reread_failed path={}",
                crate::logger::value(path.display())
            );
            (None, None)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zz_core::app::document::{LARGE_TEXT_BYTES, LineEndingStatus};
    use zz_core::app::tabs::{self, Pin};
    use zz_core::encoding::LineEnding;

    fn tab(n: u128) -> tabs::Tab {
        tabs::Tab {
            id: TabId::new(n),
            pin: Pin::Unpinned,
        }
    }

    /// 書き出しが速ければ（小さい本文）、今までどおり 0.5 秒待つ
    #[test]
    fn fast_writes_wait_the_shortest_delay() {
        assert_eq!(persist_delay(Duration::ZERO), PERSIST_DELAY);
        assert_eq!(persist_delay(Duration::from_millis(50)), PERSIST_DELAY);
    }

    /// 書き出しが遅ければ（大きい本文）、かかった時間の 10 倍待つ
    #[test]
    fn slow_writes_wait_ten_times_as_long() {
        assert_eq!(
            persist_delay(Duration::from_millis(51)),
            Duration::from_millis(510)
        );
        assert_eq!(
            persist_delay(Duration::from_millis(600)),
            Duration::from_secs(6)
        );
    }

    /// 無題のタブ（`text` を持つ）
    fn untitled(n: u128, text: &str, cursor: usize) -> SessionTab {
        SessionTab {
            tab: tab(n),
            snapshot: Document::untitled().snapshot(),
            text: Some(text.into()),
            cursor,
        }
    }

    /// 保存済みのファイル（中身は持たず、開き直す）
    fn file(n: u128, path: &str) -> SessionTab {
        let mut snapshot = Document::untitled().snapshot();
        snapshot.location = Location::File(PathBuf::from(path));
        SessionTab {
            tab: tab(n),
            snapshot,
            text: None,
            cursor: 0,
        }
    }

    /// 本物と同じく、読むファイルを決めて（[`file_to_read`]）`read` で読み、開く。`read` には残した文字コードを
    /// `Some` で渡し、その文字コードで読めなければ `None` で読み直す（判別する）
    fn open_with(
        session_tab: SessionTab,
        read: impl Fn(&Path, Option<TextEncoding>) -> Result<DecodedFile, String>,
    ) -> Result<Open, Message> {
        let read = file_to_read(&session_tab).map(|(path, encoding)| FileRead {
            stamp: None,
            real_path: None,
            file: read(&path, Some(encoding))
                .or_else(|_| read(&path, None))
                .map_err(|error| LoadError::Io(std::io::Error::other(error))),
        });
        open_from_session(session_tab, read)
    }

    /// `/gone/` の下は読めず、ほかはパスを中身として返す
    fn read(path: &Path, encoding: Option<TextEncoding>) -> Result<DecodedFile, String> {
        if path.starts_with("/gone") {
            Err("no such file".to_string())
        } else {
            Ok(DecodedFile {
                text: format!("contents of {}", path.display()).into(),
                encoding: encoding.unwrap_or(TextEncoding::Utf8),
                line_endings: zz_core::encoding::DetectedLineEndings::None,
                original_bytes: None,
            })
        }
    }

    /// バイト列のファイル 1 つを、本物と同じく文字コードを指定して（なければ判別して）読む
    fn read_bytes(
        bytes: &[u8],
    ) -> impl Fn(&Path, Option<TextEncoding>) -> Result<DecodedFile, String> {
        move |_, encoding| {
            match encoding {
                Some(encoding) => zz_core::encoding::decode_as(bytes, encoding),
                None => zz_core::encoding::decode(bytes),
            }
            .map_err(|error| format!("{error:?}"))
        }
    }

    /// 保存済みのファイルの、残した文字コード・改行コード
    fn file_as(
        path: &str,
        encoding: TextEncoding,
        line_ending: zz_core::encoding::LineEnding,
    ) -> SessionTab {
        let mut session_tab = file(1, path);
        session_tab.snapshot.encoding = encoding;
        session_tab.snapshot.line_endings =
            zz_core::encoding::DefaultLineEndings::uniform(line_ending);
        session_tab
    }

    /// 戻した文書の文字コード・改行コードと中身
    fn restored(
        open: &Result<Open, Message>,
    ) -> Option<(TextEncoding, zz_core::encoding::LineEnding, &str)> {
        match open {
            Ok(Open::Restored { document, text, .. }) => {
                Some((document.encoding(), document.line_endings().line, &**text))
            }
            _ => None,
        }
    }

    /// 文字コードを指定して開き直していたファイルは、その文字コードで読み直す（判別し直さない）。
    /// 改行コードはファイルにあるもの
    #[test]
    fn saved_files_are_read_again_with_the_saved_encoding() {
        use zz_core::encoding::LineEnding;
        // BOM のない UTF-16LE の「a⏎b」（CRLF）。判別すると UTF-8 になってしまう
        let bytes = [b'a', 0, b'\r', 0, b'\n', 0, b'b', 0];
        let session_tab = file_as("/w/a.txt", TextEncoding::Utf16Le, LineEnding::Lf);
        assert_eq!(
            restored(&open_with(session_tab, read_bytes(&bytes))),
            Some((TextEncoding::Utf16Le, LineEnding::Crlf, "a\nb"))
        );
    }

    /// 残した文字コードで読めなくなっていたら（外で書き換えられた）、判別して読む
    #[test]
    fn falls_back_to_detection_when_the_saved_encoding_no_longer_fits() {
        use zz_core::encoding::LineEnding;
        // 奇数のバイト数なので UTF-16 では読めない
        let session_tab = file_as("/w/a.txt", TextEncoding::Utf16Le, LineEnding::Crlf);
        assert_eq!(
            restored(&open_with(session_tab, read_bytes(b"abc\n\n"))),
            Some((TextEncoding::Utf8, LineEnding::Lf, "abc\n\n"))
        );
    }

    /// 保存済みのファイルを読み直すタブは、読む前に取った印にする。保存していない変更を残したタブは、記録のために
    /// 読み直しても、セッションに残した印のまま（閉じている間にほかで書き換えられたことに気づく。読む前の印にすると、
    /// ほかで書き換えられた中身を読んだものとみなし、黙って上書きしてしまう）
    #[test]
    fn only_a_tab_that_reads_its_file_again_takes_the_stamp_of_the_read() {
        let stamp = |secs| zz_core::app::document::DiskStamp {
            modified: std::time::UNIX_EPOCH + Duration::from_secs(secs),
            len: 4,
            inode: Some(1),
        };
        let opened_disk = |mut session_tab: SessionTab| {
            session_tab.snapshot.disk = KnownDisk::from(Some(stamp(1)));
            let read = file_to_read(&session_tab).map(|(path, encoding)| FileRead {
                stamp: Some(stamp(2)),
                real_path: None,
                file: read(&path, Some(encoding))
                    .map_err(|error| LoadError::Io(std::io::Error::other(error))),
            });
            match open_from_session(session_tab, read) {
                Ok(Open::Restored { document, .. }) => Some(document.disk()),
                _ => None,
            }
        };
        assert_eq!(
            opened_disk(file(1, "/w/a.txt")),
            Some(KnownDisk::from(Some(stamp(2))))
        );
        // Shift_JIS のタブは、符号の記録のために元のファイルを読み直す
        let mut unsaved = file_as("/w/a.txt", TextEncoding::ShiftJis, LineEnding::Lf);
        unsaved.text = Some("edited".into());
        assert!(file_to_read(&unsaved).is_some());
        assert_eq!(opened_disk(unsaved), Some(KnownDisk::from(Some(stamp(1)))));
    }

    fn ids(session_tabs: &[SessionTab]) -> Vec<u128> {
        session_tabs
            .iter()
            .map(|session_tab| session_tab.tab.id.get())
            .collect()
    }

    /// 裏のスレッドの書き出しが、あとから作った中身の書き出し（終了するとき）に遅れても、新しい中身が残る
    #[test]
    fn an_older_session_does_not_overwrite_a_newer_one() {
        let host = crate::host::memory::MemoryHost::default();
        let writer = SessionPersister::default();
        let older = writer.ticket();
        let newer = writer.ticket();
        let session = |n: u128| Session {
            tabs: vec![untitled(n, "", 0)],
            selected: None,
            save_temporaries: Vec::new(),
        };
        assert_eq!(
            writer.write(newer, &host, &session(2), WrittenOn::UiThread),
            None
        );
        assert_eq!(
            writer.write(older, &host, &session(1), WrittenOn::Background),
            None
        );
        let written: Vec<_> = host.sessions().into_iter().map(|s| s.tabs).collect();
        assert_eq!(written, [vec![2]]);
    }

    /// セッションがなければ、ID 1 のタブ 1 つ（中身は呼び出し側が空の無題のタブにする）
    #[test]
    fn no_session_gives_one_tab_with_nothing_saved() {
        let (tabs, session_tabs) = restore(None);
        assert_eq!(tabs.tabs(), [tab(1)]);
        assert_eq!(session_tabs, []);
    }

    /// 並びを戻すときは読まないので、読めないファイルのタブも残る（選ばれたときに読んで、知らせる）
    #[test]
    fn restoring_the_order_keeps_tabs_for_unreadable_files() {
        let session = Session {
            tabs: vec![file(1, "/gone/a.txt"), untitled(2, "memo", 2)],
            selected: Some(TabId::new(1)),
            save_temporaries: Vec::new(),
        };
        let (tabs, session_tabs) = restore(Some(session));
        assert_eq!(tabs.tabs(), [tab(1), tab(2)]);
        assert_eq!(tabs.selected(), TabId::new(1));
        assert_eq!(ids(&session_tabs), [1, 2]);
    }

    #[test]
    fn an_unreadable_file_is_told_with_its_path() {
        let opened = open_with(file(1, "/gone/a.txt"), read);
        assert!(matches!(&opened, Err(message) if message.to_string().contains("/gone/a.txt")));
    }

    /// 保存していない変更のあるタブの元のファイルを、混在の記録のために読み直せなかったとき、フォルダの名前は
    /// trace の行にだけ書く（debug 以上の行はファイルの名前まで）。セッションを戻す道は場面で作れないので、ここで見る
    #[test]
    fn a_failed_reread_writes_the_folder_only_at_trace() {
        let mut session_tab = file(1, "/gone/folder-name/a.txt");
        session_tab.snapshot.mixed_line_endings = true;
        session_tab.text = Some("unsaved".into());
        let mut opened = None;
        let lines = crate::test_support::capture_log(|| {
            opened = Some(open_with(session_tab, read));
        });
        assert!(matches!(opened, Some(Ok(Open::Restored { .. }))));
        let shown: Vec<_> = lines
            .iter()
            .filter(|line| line.level <= log::Level::Debug)
            .map(|line| line.text.as_str())
            .collect();
        assert_eq!(
            shown,
            ["session.reread_failed name=a.txt error=\"no such file\""]
        );
        assert!(lines.iter().any(|line| {
            line.level == log::Level::Trace
                && line.text.starts_with("session.reread_failed path=")
                && line.text.contains("/gone/folder-name/a.txt")
        }));
    }

    #[test]
    fn an_untitled_tab_is_opened_with_its_text_and_cursor() {
        assert!(matches!(
            open_with(untitled(2, "memo", 2), read),
            Ok(Open::Restored { text, cursor: 2, .. }) if &*text == "memo"
        ));
    }

    #[test]
    fn saved_files_are_read_again() {
        assert!(matches!(
            open_with(file(1, "/here/a.txt"), read),
            Ok(Open::Restored { text, .. }) if &*text == "contents of /here/a.txt"
        ));
    }

    #[test]
    fn unsaved_text_wins_over_the_file_on_disk() {
        let mut edited = file(1, "/gone/a.txt");
        edited.text = Some("edited".into());
        assert!(matches!(
            open_with(edited, read),
            Ok(Open::Restored { text, .. }) if &*text == "edited"
        ));
    }

    /// 戻した文書をそのまま保存したときに書かれるバイト列（改行は LF にそろえる）
    fn written(open: &Result<Open, Message>) -> Option<Vec<u8>> {
        let Ok(Open::Restored { document, text, .. }) = open else {
            return None;
        };
        let plan = document.save_bytes(text);
        let endings = zz_core::encoding::SaveLineEndings::Uniform(LineEnding::Lf);
        let written =
            zz_core::encoding::encode_with(text, document.encoding(), &endings, &plan).ok()?;
        Some(written.into_owned())
    }

    /// 本文つきで戻したタブ（保存していない変更がある）を保存すると、**変えていない行は読んだときの
    /// バイト列のまま**書く。控えに記録は入っていないので、Shift_JIS・EUC-JP なら読み直して作り直す
    #[test]
    fn an_unsaved_tab_gets_its_original_bytes_back() {
        // 1 行目は 13 区の「≒」（8790）。標準の書き方は 81E0
        let file_bytes: &[u8] = &[0x87, 0x90, b'\n', b'a', b'b', b'c', b'\n'];
        let unsaved = |text: &str| {
            let mut session_tab = file_as("/w/a.txt", TextEncoding::ShiftJis, LineEnding::Lf);
            session_tab.text = Some(text.into());
            session_tab
        };
        // 2 行目だけ直した本文 → 1 行目は 8790 のまま
        assert_eq!(
            written(&open_with(unsaved("≒\nbc\n"), read_bytes(file_bytes))),
            Some(vec![0x87, 0x90, b'\n', b'b', b'c', b'\n'])
        );
        // 1 行目を直した本文 → その行もファイルの符号 8790（このファイルの「≒」は 1 つの符号でしか
        // 出ていないので、符号の表で書ける）
        assert_eq!(
            written(&open_with(unsaved("≒a\nabc\n"), read_bytes(file_bytes))),
            Some(vec![0x87, 0x90, b'a', b'\n', b'a', b'b', b'c', b'\n'])
        );
        // 元のファイルが読めなければ、記録なしで標準の書き方
        let mut gone = unsaved("≒\nabc\n");
        gone.snapshot.location = Location::File(PathBuf::from("/gone/a.txt"));
        let cannot_read = |path: &Path, encoding: Option<TextEncoding>| {
            if path.starts_with("/gone") {
                Err("no such file".to_string())
            } else {
                read_bytes(file_bytes)(path, encoding)
            }
        };
        assert_eq!(
            written(&open_with(gone, cannot_read)),
            Some(vec![0x81, 0xE0, b'\n', b'a', b'b', b'c', b'\n'])
        );
    }

    /// UTF-8 のタブは読み直さない（記録を持ちえないので、読む値打ちがない）
    #[test]
    fn an_unsaved_utf8_tab_is_not_read_again() {
        let reads = std::sync::Mutex::new(0_usize);
        let read = |path: &Path, encoding: Option<TextEncoding>| {
            *reads.lock().expect("数えられる") += 1;
            read_bytes(b"abc\n")(path, encoding)
        };
        let mut session_tab = file_as("/w/a.txt", TextEncoding::Utf8, LineEnding::Lf);
        session_tab.text = Some("abc\n".into());
        let opened = open_with(session_tab, read);
        assert!(matches!(opened, Ok(Open::Restored { .. })));
        assert_eq!(*reads.lock().expect("数えられる"), 0);
    }

    /// 混在したファイルの記録は、読み直した内容から作り直す
    #[test]
    fn a_saved_mixed_file_gets_its_record_back() {
        let opened = open_with(file(1, "/w/a.txt"), read_bytes(b"a\r\nb\nc\r\n"));
        assert_eq!(
            status(&opened),
            Some(LineEndingStatus::Mixed(LineEnding::Crlf))
        );
    }

    /// 保存していない変更のあるタブは、記録を持っていたときだけ元のファイルから作り直す。
    /// 元のファイルが読めない・混在がなくなっていたら、記録なし
    #[test]
    fn an_unsaved_tab_gets_its_record_back_only_if_it_had_one() {
        let unsaved = |mixed: bool| {
            let mut session_tab = file_as("/w/a.txt", TextEncoding::Utf8, LineEnding::Crlf);
            session_tab.text = Some("edited\n".into());
            session_tab.snapshot.mixed_line_endings = mixed;
            session_tab
        };
        let mixed: &[u8] = b"a\r\nb\nc\r\n";
        assert_eq!(
            status(&open_with(unsaved(true), read_bytes(mixed))),
            Some(LineEndingStatus::Mixed(LineEnding::Crlf))
        );
        // メニューでそろえていた（記録を捨てた）タブには戻さない
        assert_eq!(
            status(&open_with(unsaved(false), read_bytes(mixed))),
            Some(LineEndingStatus::Uniform(LineEnding::Crlf))
        );
        // 外で書き換えられて混在がなくなった
        assert_eq!(
            status(&open_with(unsaved(true), read_bytes(b"a\r\nb\r\n"))),
            Some(LineEndingStatus::Uniform(LineEnding::Crlf))
        );
        // 元のファイルが読めない
        let mut gone = unsaved(true);
        gone.snapshot.location = Location::File(PathBuf::from("/gone/a.txt"));
        assert_eq!(
            status(&open_with(gone, read)),
            Some(LineEndingStatus::Uniform(LineEnding::Crlf))
        );
    }

    /// 戻したタブの折り返しは、戻したテキスト（セッションに残した本文・読み直したファイルの中身）の大きさで決める。
    /// 1 MiB を超えれば、設定（既定は折り返す）でも折り返さない
    #[test]
    fn a_large_text_is_restored_without_wrapping() {
        let config = zz_core::config::AppConfig::default();
        let large = "line of text\n".repeat(LARGE_TEXT_BYTES / 13 + 1);
        assert!(large.len() > LARGE_TEXT_BYTES);
        let wraps = |opened: Result<Open, Message>| match opened {
            Ok(Open::Restored { document, .. }) => Some(document.soft_wraps(&config)),
            _ => None,
        };
        // 無題のタブ
        let opened = open_with(untitled(1, "memo", 0), read);
        assert_eq!(wraps(opened), Some(true));
        let opened = open_with(untitled(1, &large, 0), read);
        assert_eq!(wraps(opened), Some(false));
        // 保存していない変更のあるファイルのタブ（残した本文）
        let mut edited = file(1, "/w/a.txt");
        edited.text = Some(large.as_str().into());
        assert_eq!(wraps(open_with(edited, read)), Some(false));
        // 保存済みのファイルのタブ（読み直した中身）
        let opened = open_with(file(1, "/w/a.txt"), read);
        assert_eq!(wraps(opened), Some(true));
        let opened = open_with(file(1, "/w/a.txt"), read_bytes(large.as_bytes()));
        assert_eq!(wraps(opened), Some(false));
    }

    fn status(opened: &Result<Open, Message>) -> Option<LineEndingStatus> {
        match opened {
            Ok(Open::Restored { document, .. }) => Some(document.line_ending_status()),
            _ => None,
        }
    }

    #[test]
    fn duplicate_ids_keep_the_first() {
        let session = Session {
            tabs: vec![untitled(1, "first", 0), untitled(1, "second", 0)],
            selected: None,
            save_temporaries: Vec::new(),
        };
        let (tabs, session_tabs) = restore(Some(session));
        assert_eq!(tabs.tabs(), [tab(1)]);
        assert_eq!(
            session_tabs
                .iter()
                .map(|s| s.text.clone())
                .collect::<Vec<_>>(),
            [Some(SessionText::from("first"))]
        );
    }

    #[test]
    fn tabs_and_saved_contents_have_the_same_ids() {
        let session = Session {
            tabs: vec![
                untitled(3, "c", 0),
                file(1, "/gone/a.txt"),
                file(2, "/here/b.txt"),
                untitled(3, "again", 0),
            ],
            selected: Some(TabId::new(2)),
            save_temporaries: Vec::new(),
        };
        let (tabs, session_tabs) = restore(Some(session));
        let in_tabs: Vec<u128> = tabs.tabs().iter().map(|tab| tab.id.get()).collect();
        assert_eq!(in_tabs, [3, 1, 2]);
        assert_eq!(ids(&session_tabs), in_tabs);
        assert_eq!(tabs.selected(), TabId::new(2));
    }
}
