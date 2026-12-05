//! セッション（タブの並びとスクラッチパッド）の書き出しと復元。
//!
//! 変わってから少し待って `session.json` に書き出す（[`crate::session`]）。終了するとき・ウインドウを
//! 閉じるときにも書き出すので、終了の確認はしない。重なった書き出しは [`SessionWriter`] が順に通す。
//!
//! 復元（[`restore`]）は、ファイルを読む関数を引数で受ける。保存しておいた並びから何を開くかの判断を、
//! ディスクなしで確かめられる。

use std::fmt::Display;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gpui_kit::{App, Context};
use zz_core::app::document::{Document, Location, Snapshot};
use zz_core::app::tabs::{DocumentId, Tabs};
use zz_core::encoding::{DecodedDocument, OriginalLineEndings, TextEncoding};
use zz_core::sheet::line_endings::judge;

use super::{Open, Workspace};
use crate::host::Host;
use crate::i18n::tf;
use crate::session::{SavedTab, Session};

/// 最初に変わってから書き出すまでの待ち時間。待っている間の変化はまとめて 1 回で書く（続けて変わっていても、
/// 止まるのを待たずにこの間隔で書く間引き）
const PERSIST_DELAY: Duration = Duration::from_millis(500);

impl Workspace {
    /// 少し待ってから書き出す（待っている間に変わっても、まとめて 1 回）
    pub(super) fn schedule_persist(&mut self, cx: &mut Context<Self>) {
        if self.persisting.is_some() {
            return;
        }
        self.persisting = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(PERSIST_DELAY).await;
            let Ok((session, ticket, host, writer)) = this.update(cx, |this, cx| {
                // 次の変更で、また予約できるようにする。この処理の `Task` は捨てると取り消されて、
                // 下の書き出しまでたどり着かない。捨てずに手放す（detach）ので、最後まで走る
                if let Some(running) = this.persisting.take() {
                    running.detach();
                }
                this.remember_open_files(cx);
                let ticket = this.session_writer.ticket();
                let (host, writer) = (this.host.clone(), this.session_writer.clone());
                (this.session(cx), ticket, host, writer)
            }) else {
                return;
            };
            let failure = cx
                .background_executor()
                .spawn(async move { writer.write(ticket, host.as_ref(), &session) })
                .await;
            if let Some(message) = failure {
                let _ = this.update(cx, |this, cx| this.tell(message, cx));
            }
        }));
    }

    /// すぐに書き出す（終了するとき・最後のタブを閉じたとき）。
    /// 書けなくても知らせる先がない（ウインドウを閉じている）ので、ログに残すだけ
    pub(super) fn persist_now(&mut self, cx: &App) {
        self.persisting = None;
        let ticket = self.session_writer.ticket();
        let _ = self
            .session_writer
            .write(ticket, self.host.as_ref(), &self.session(cx));
    }

    /// 開いているファイルで、最近使ったファイルにまだないものを足す
    pub(super) fn remember_open_files(&mut self, cx: &mut Context<Self>) {
        let paths: Vec<PathBuf> = self
            .documents()
            .filter_map(|(_, view)| view.read(cx).path().map(Path::to_path_buf))
            .collect();
        self.recent.include_all(&paths, cx);
    }

    /// 今の中身（文書のタブだけ。差分ビューアは残さない）。差分ビューアを選んでいたら、近くの文書のタブを選んでおく。
    ///
    /// 保存していないタブの全文は、タブが版ごとに持つ写し（[`DocumentView::text`](crate::document_view::DocumentView::text)）を
    /// 借りる。前に書き出したときから版が変わっていないタブは、そのときの写し（同じ `Arc`）をそのまま渡すので写さない。
    /// 打っている間に写すのは、打っているタブの新しい版の 1 回だけ（`session.snapshot` のスパンで測る）
    fn session(&self, cx: &App) -> Session {
        let _span = crate::telemetry::span("session.snapshot");
        let is_document = |id| self.pane(id).is_some_and(|pane| pane.document().is_some());
        let tabs = self
            .documents()
            .map(|(tab, view)| {
                let (snapshot, text, cursor) = view.read(cx).saved_parts(cx);
                SavedTab {
                    tab,
                    snapshot,
                    text,
                    cursor,
                }
            })
            .collect();
        Session {
            tabs,
            selected: self.tabs.nearest_selected(is_document),
        }
    }
}

/// セッションの書き出しを 1 つずつ、中身を作った順に通す。
///
/// 書き出しは裏のスレッド（変わってから少し待って）と前面（終了するとき）の両方から走るので、重なることがある。
/// 中身を作るときに番号（[`Self::ticket`]）を取り、書くときは前に書いたものより新しい中身だけを書く。
/// 古い中身で新しい中身を上書きしない。
/// 書けなかったことは、続けて失敗している間は 1 度だけ知らせる（書ければ、次の失敗でまた知らせる）
#[derive(Default)]
pub(super) struct SessionWriter {
    /// 最後に渡した番号
    issued: AtomicU64,
    state: Mutex<WriterState>,
}

#[derive(Default)]
struct WriterState {
    /// 最後に書こうとした中身の番号
    last: u64,
    health: Health,
}

/// 書き出しがうまくいっているか
#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Health {
    #[default]
    Writing,
    /// 書けなかったと知らせた（続けて失敗している間は、もう知らせない）
    Failing,
}

impl SessionWriter {
    /// 書き出す中身を作るときに取る番号（あとで取ったものほど大きい）
    pub(super) fn ticket(&self) -> u64 {
        self.issued.fetch_add(1, Ordering::Relaxed) + 1
    }

    /// `ticket` を取ったときの中身を書き出す。もっと新しい中身をもう書いていれば何もしない。
    /// 返すのは、利用者に知らせること（書けなかった最初の 1 度だけ）
    pub(super) fn write(&self, ticket: u64, host: &dyn Host, session: &Session) -> Option<String> {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if ticket <= state.last {
            log::debug!("skip an older session ({ticket} <= {})", state.last);
            return None;
        }
        state.last = ticket;
        match host.save_session(session) {
            Ok(()) => {
                state.health = Health::Writing;
                None
            }
            Err(error) => {
                log::warn!("cannot save the session: {error}");
                let first = state.health == Health::Writing;
                state.health = Health::Failing;
                first.then(|| {
                    tf!(
                        "Cannot save the session (open tabs and scratchpads): {}",
                        error
                    )
                })
            }
        }
    }
}

/// 保存しておいたセッションからタブを戻す。保存済みのファイルは `read` で開き直し、読めなくなったものは飛ばす。
/// 1 つも戻せなければ空のスクラッチパッド。
///
/// 開き直すときは、セッションに残した文字コードで読む（`read` に `Some` で渡す）。利用者が「文字コードを指定して
/// 開き直す」で選んだものを、判別し直して失わないため。その文字コードで読めなければ（外で書き換えられたなど）、
/// 判別して読む（`None`）。文字コードと改行コードは、読んだものにする（保存済みのファイルなら残したものと同じはず。
/// 違えば外で書き換えられたので、ファイルに合わせる。合わせないと、次に保存したときに書き換わってしまう）。
///
/// 改行コードが混在したファイルの記録は残していないので、読んだ内容から作り直す。保存していない変更のあるタブは、
/// 記録を持っていたときだけ元のファイルを読んで作り直す（メニューでそろえたタブで混在が戻らないように）。
/// 読めない・混在がなくなっていたら（外で書き換えられた）、記録なしで既定だけで保存する。
///
/// 返す並び（[`Tabs`]）のタブと、開くもの（[`Open`]）の ID は 1 対 1 に対応する
pub(super) fn restore<E: Display>(
    saved: Option<Session>,
    read: impl Fn(&Path, Option<TextEncoding>) -> Result<DecodedDocument, E>,
) -> (Tabs, Vec<(DocumentId, Open)>) {
    let (saved_tabs, selected) = saved.map_or((Vec::new(), None), |s| (s.tabs, s.selected));
    let mut kept = Vec::new();
    let mut opens: Vec<(DocumentId, Open)> = Vec::new();
    for saved in saved_tabs {
        // 同じ ID は最初のものだけ
        if opens.iter().any(|(id, _)| *id == saved.tab.id) {
            continue;
        }
        let mut snapshot = saved.snapshot;
        let mut original = None;
        let text = match (saved.text, &snapshot.location) {
            (Some(text), Location::File(path)) => {
                if snapshot.mixed_line_endings {
                    original = mixed_record(path, &snapshot, &read);
                }
                text
            }
            (Some(text), Location::Scratch) => text,
            (None, Location::File(path)) => {
                match read(path, Some(snapshot.encoding)).or_else(|_| read(path, None)) {
                    Ok(loaded) => {
                        snapshot.encoding = loaded.encoding;
                        let judged = judge(
                            &loaded.text,
                            &loaded.line_endings,
                            snapshot.language.delimiter(),
                        );
                        snapshot.line_endings = judged.defaults;
                        original = judged.original;
                        Arc::from(loaded.text)
                    }
                    Err(error) => {
                        log::warn!("cannot reopen {}: {error}", path.display());
                        continue;
                    }
                }
            }
            (None, Location::Scratch) => Arc::from(""),
        };
        kept.push(saved.tab);
        let mut document = Document::restore(snapshot);
        document.set_original_line_endings(original);
        opens.push((
            saved.tab.id,
            Open::Restored {
                document,
                text,
                cursor: saved.cursor,
            },
        ));
    }
    if let Some(tabs) = Tabs::restore(&kept, selected) {
        return (tabs, opens);
    }
    let first = DocumentId::new(1);
    (Tabs::new(first), vec![(first, Open::Scratch)])
}

/// 保存していない変更のあるタブの、元のファイルの混在の記録（読めない・混在がなくなっていたら `None`）
fn mixed_record<E: Display>(
    path: &Path,
    snapshot: &Snapshot,
    read: &impl Fn(&Path, Option<TextEncoding>) -> Result<DecodedDocument, E>,
) -> Option<OriginalLineEndings> {
    match read(path, Some(snapshot.encoding)).or_else(|_| read(path, None)) {
        Ok(loaded) => {
            judge(
                &loaded.text,
                &loaded.line_endings,
                snapshot.language.delimiter(),
            )
            .original
        }
        Err(error) => {
            log::warn!("cannot reread line endings of {}: {error}", path.display());
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zz_core::app::document::LineEndingStatus;
    use zz_core::app::tabs::{self, Pin};
    use zz_core::encoding::LineEnding;

    fn tab(n: u128) -> tabs::Tab {
        tabs::Tab {
            id: DocumentId::new(n),
            pin: Pin::Unpinned,
        }
    }

    /// スクラッチパッド（`text` を持つ）
    fn scratch(n: u128, text: &str, cursor: usize) -> SavedTab {
        SavedTab {
            tab: tab(n),
            snapshot: Document::scratch().snapshot(),
            text: Some(text.into()),
            cursor,
        }
    }

    /// 保存済みのファイル（中身は持たず、開き直す）
    fn file(n: u128, path: &str) -> SavedTab {
        let mut snapshot = Document::scratch().snapshot();
        snapshot.location = Location::File(PathBuf::from(path));
        SavedTab {
            tab: tab(n),
            snapshot,
            text: None,
            cursor: 0,
        }
    }

    /// `/gone/` の下は読めず、ほかはパスを中身として返す
    fn read(path: &Path, encoding: Option<TextEncoding>) -> Result<DecodedDocument, String> {
        if path.starts_with("/gone") {
            Err("no such file".to_string())
        } else {
            Ok(DecodedDocument {
                text: format!("contents of {}", path.display()),
                encoding: encoding.unwrap_or(TextEncoding::Utf8),
                line_endings: zz_core::encoding::DetectedLineEndings::None,
            })
        }
    }

    /// バイト列のファイル 1 つを、本物と同じく文字コードを指定して（なければ判別して）読む
    fn read_bytes(
        bytes: &[u8],
    ) -> impl Fn(&Path, Option<TextEncoding>) -> Result<DecodedDocument, String> {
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
    ) -> SavedTab {
        let mut saved = file(1, path);
        saved.snapshot.encoding = encoding;
        saved.snapshot.line_endings = zz_core::encoding::LineEndings::uniform(line_ending);
        saved
    }

    /// 戻したドキュメントの文字コード・改行コードと中身
    fn restored(
        opens: &[(DocumentId, Open)],
    ) -> Option<(TextEncoding, zz_core::encoding::LineEnding, &str)> {
        match opens {
            [(_, Open::Restored { document, text, .. })] => {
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
        let session = Session {
            tabs: vec![file_as("/w/a.txt", TextEncoding::Utf16Le, LineEnding::Lf)],
            selected: None,
        };
        let (_, opens) = restore(Some(session), read_bytes(&bytes));
        assert_eq!(
            restored(&opens),
            Some((TextEncoding::Utf16Le, LineEnding::Crlf, "a\nb"))
        );
    }

    /// 残した文字コードで読めなくなっていたら（外で書き換えられた）、判別して読む
    #[test]
    fn falls_back_to_detection_when_the_saved_encoding_no_longer_fits() {
        use zz_core::encoding::LineEnding;
        // 奇数のバイト数なので UTF-16 では読めない
        let session = Session {
            tabs: vec![file_as("/w/a.txt", TextEncoding::Utf16Le, LineEnding::Crlf)],
            selected: None,
        };
        let (_, opens) = restore(Some(session), read_bytes(b"abc\n\n"));
        assert_eq!(
            restored(&opens),
            Some((TextEncoding::Utf8, LineEnding::Lf, "abc\n\n"))
        );
    }

    fn ids(opens: &[(DocumentId, Open)]) -> Vec<u128> {
        opens.iter().map(|(id, _)| id.get()).collect()
    }

    /// 裏のスレッドの書き出しが、あとから作った中身の書き出し（終了するとき）に遅れても、新しい中身が残る
    #[test]
    fn an_older_session_does_not_overwrite_a_newer_one() {
        let host = crate::host::memory::MemoryHost::default();
        let writer = SessionWriter::default();
        let older = writer.ticket();
        let newer = writer.ticket();
        let session = |n: u128| Session {
            tabs: vec![scratch(n, "", 0)],
            selected: None,
        };
        assert_eq!(writer.write(newer, &host, &session(2)), None);
        assert_eq!(writer.write(older, &host, &session(1)), None);
        let written: Vec<_> = host.sessions().into_iter().map(|s| s.tabs).collect();
        assert_eq!(written, [vec![2]]);
    }

    #[test]
    fn no_session_gives_one_scratchpad() {
        let (tabs, opens) = restore(None, read);
        assert_eq!(tabs.tabs().len(), 1);
        assert!(matches!(opens.as_slice(), [(_, Open::Scratch)]));
    }

    #[test]
    fn skips_tabs_for_unreadable_files() {
        let session = Session {
            tabs: vec![file(1, "/gone/a.txt"), scratch(2, "memo", 2)],
            selected: Some(DocumentId::new(1)),
        };
        let (tabs, opens) = restore(Some(session), read);
        assert_eq!(tabs.tabs(), [tab(2)]);
        assert_eq!(tabs.selected(), DocumentId::new(2));
        assert!(matches!(
            opens.as_slice(),
            [(_, Open::Restored { text, cursor: 2, .. })] if &**text == "memo"
        ));
    }

    #[test]
    fn saved_files_are_read_again() {
        let session = Session {
            tabs: vec![file(1, "/here/a.txt")],
            selected: None,
        };
        let (_, opens) = restore(Some(session), read);
        assert!(matches!(
            opens.as_slice(),
            [(_, Open::Restored { text, .. })] if &**text == "contents of /here/a.txt"
        ));
    }

    #[test]
    fn unsaved_text_wins_over_the_file_on_disk() {
        let mut edited = file(1, "/gone/a.txt");
        edited.text = Some("edited".into());
        let session = Session {
            tabs: vec![edited],
            selected: None,
        };
        let (_, opens) = restore(Some(session), read);
        assert!(matches!(
            opens.as_slice(),
            [(_, Open::Restored { text, .. })] if &**text == "edited"
        ));
    }

    /// 混在したファイルの記録は、読み直した内容から作り直す
    #[test]
    fn a_saved_mixed_file_gets_its_record_back() {
        let session = Session {
            tabs: vec![file(1, "/w/a.txt")],
            selected: None,
        };
        let (_, opens) = restore(Some(session), read_bytes(b"a\r\nb\nc\r\n"));
        assert_eq!(
            status(&opens),
            Some(LineEndingStatus::Mixed(LineEnding::Crlf))
        );
    }

    /// 保存していない変更のあるタブは、記録を持っていたときだけ元のファイルから作り直す。
    /// 元のファイルが読めない・混在がなくなっていたら、記録なし
    #[test]
    fn an_unsaved_tab_gets_its_record_back_only_if_it_had_one() {
        let unsaved = |mixed: bool| {
            let mut saved = file_as("/w/a.txt", TextEncoding::Utf8, LineEnding::Crlf);
            saved.text = Some("edited\n".into());
            saved.snapshot.mixed_line_endings = mixed;
            Session {
                tabs: vec![saved],
                selected: None,
            }
        };
        let mixed: &[u8] = b"a\r\nb\nc\r\n";
        let (_, opens) = restore(Some(unsaved(true)), read_bytes(mixed));
        assert_eq!(
            status(&opens),
            Some(LineEndingStatus::Mixed(LineEnding::Crlf))
        );
        // メニューでそろえていた（記録を捨てた）タブには戻さない
        let (_, opens) = restore(Some(unsaved(false)), read_bytes(mixed));
        assert_eq!(
            status(&opens),
            Some(LineEndingStatus::Uniform(LineEnding::Crlf))
        );
        // 外で書き換えられて混在がなくなった
        let (_, opens) = restore(Some(unsaved(true)), read_bytes(b"a\r\nb\r\n"));
        assert_eq!(
            status(&opens),
            Some(LineEndingStatus::Uniform(LineEnding::Crlf))
        );
        // 元のファイルが読めない
        let mut gone = unsaved(true);
        gone.tabs[0].snapshot.location = Location::File(PathBuf::from("/gone/a.txt"));
        let (_, opens) = restore(Some(gone), read);
        assert_eq!(
            status(&opens),
            Some(LineEndingStatus::Uniform(LineEnding::Crlf))
        );
    }

    fn status(opens: &[(DocumentId, Open)]) -> Option<LineEndingStatus> {
        match opens {
            [(_, Open::Restored { document, .. })] => Some(document.line_ending_status()),
            _ => None,
        }
    }

    #[test]
    fn duplicate_ids_keep_the_first() {
        let session = Session {
            tabs: vec![scratch(1, "first", 0), scratch(1, "second", 0)],
            selected: None,
        };
        let (tabs, opens) = restore(Some(session), read);
        assert_eq!(tabs.tabs(), [tab(1)]);
        assert!(matches!(
            opens.as_slice(),
            [(_, Open::Restored { text, .. })] if &**text == "first"
        ));
    }

    #[test]
    fn nothing_restorable_gives_one_scratchpad() {
        let session = Session {
            tabs: vec![file(1, "/gone/a.txt"), file(2, "/gone/b.txt")],
            selected: Some(DocumentId::new(2)),
        };
        let (tabs, opens) = restore(Some(session), read);
        assert_eq!(tabs.tabs().len(), 1);
        assert!(matches!(opens.as_slice(), [(_, Open::Scratch)]));
    }

    #[test]
    fn tabs_and_opens_have_the_same_ids() {
        let session = Session {
            tabs: vec![
                scratch(3, "c", 0),
                file(1, "/gone/a.txt"),
                file(2, "/here/b.txt"),
                scratch(3, "again", 0),
            ],
            selected: Some(DocumentId::new(2)),
        };
        let (tabs, opens) = restore(Some(session), read);
        let in_tabs: Vec<u128> = tabs.tabs().iter().map(|tab| tab.id.get()).collect();
        assert_eq!(in_tabs, [3, 2]);
        assert_eq!(ids(&opens), in_tabs);
        assert_eq!(tabs.selected(), DocumentId::new(2));
    }
}
