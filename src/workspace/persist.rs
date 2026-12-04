//! セッション（タブの並びとスクラッチパッド）の書き出しと復元。
//!
//! 変わってから少し待って `session.json` に書き出す（[`crate::session`]）。終了するとき・ウインドウを
//! 閉じるときにも書き出すので、終了の確認はしない。
//!
//! 復元（[`restore`]）は、ファイルを読む関数を引数で受ける。保存しておいた並びから何を開くかの判断を、
//! ディスクなしで確かめられる。

use std::fmt::Display;
use std::path::{Path, PathBuf};
use std::time::Duration;

use gpui_kit::{App, Context};
use zz_core::app::document::{Document, Location};
use zz_core::app::tabs::{DocumentId, Tabs};

use super::{Open, Workspace};
use crate::host::Host;
use crate::session::{SavedTab, Session};

/// 変わってから書き出すまでの待ち時間（続けて変わる間は書き出さない）
const PERSIST_DELAY: Duration = Duration::from_millis(500);

impl Workspace {
    /// 少し待ってから書き出す（待っている間に変わっても、まとめて 1 回）
    pub(super) fn schedule_persist(&mut self, cx: &mut Context<Self>) {
        if self.persisting.is_some() {
            return;
        }
        self.persisting = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(PERSIST_DELAY).await;
            let Ok((session, host)) = this.update(cx, |this, cx| {
                // 次の変更で、また予約できるようにする。この処理の `Task` は捨てると取り消されて、
                // 下の書き出しまでたどり着かない。捨てずに手放す（detach）ので、最後まで走る
                if let Some(running) = this.persisting.take() {
                    running.detach();
                }
                this.remember_open_files(cx);
                (this.session(cx), this.host.clone())
            }) else {
                return;
            };
            cx.background_executor()
                .spawn(async move { write(host.as_ref(), &session) })
                .await;
        }));
    }

    /// すぐに書き出す（終了するとき・最後のタブを閉じたとき）
    pub(super) fn persist_now(&mut self, cx: &App) {
        self.persisting = None;
        write(self.host.as_ref(), &self.session(cx));
    }

    /// 開いているファイルで、最近使ったファイルにまだないものを足す
    pub(super) fn remember_open_files(&mut self, cx: &mut Context<Self>) {
        let paths: Vec<PathBuf> = self
            .documents()
            .filter_map(|(_, view)| view.read(cx).path().map(Path::to_path_buf))
            .collect();
        self.recent.include_all(&paths, cx);
    }

    /// 今の中身（文書のタブだけ。差分ビューアは残さない）
    fn session(&self, cx: &App) -> Session {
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
            selected: Some(self.tabs.selected()),
        }
    }
}

fn write(host: &dyn Host, session: &Session) {
    if let Err(error) = host.save_session(session) {
        log::warn!("cannot save the session: {error}");
    }
}

/// 保存しておいたセッションからタブを戻す。保存済みのファイルは `read` で開き直し、読めなくなったものは飛ばす。
/// 1 つも戻せなければ空のスクラッチパッド。
///
/// 返す並び（[`Tabs`]）のタブと、開くもの（[`Open`]）の ID は 1 対 1 に対応する
pub(super) fn restore<E: Display>(
    saved: Option<Session>,
    read: impl Fn(&Path) -> Result<String, E>,
) -> (Tabs, Vec<(DocumentId, Open)>) {
    let (saved_tabs, selected) = saved.map_or((Vec::new(), None), |s| (s.tabs, s.selected));
    let mut kept = Vec::new();
    let mut opens: Vec<(DocumentId, Open)> = Vec::new();
    for saved in saved_tabs {
        // 同じ ID は最初のものだけ
        if opens.iter().any(|(id, _)| *id == saved.tab.id) {
            continue;
        }
        let text = match (saved.text, &saved.snapshot.location) {
            (Some(text), _) => text,
            (None, Location::File(path)) => match read(path) {
                Ok(text) => text,
                Err(error) => {
                    log::warn!("cannot reopen {}: {error}", path.display());
                    continue;
                }
            },
            (None, Location::Scratch) => String::new(),
        };
        kept.push(saved.tab);
        opens.push((
            saved.tab.id,
            Open::Restored {
                document: Document::restore(saved.snapshot),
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

#[cfg(test)]
mod tests {
    use super::*;
    use zz_core::app::tabs::{self, Pin};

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
            text: Some(text.to_string()),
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
    fn read(path: &Path) -> Result<String, String> {
        if path.starts_with("/gone") {
            Err("no such file".to_string())
        } else {
            Ok(format!("contents of {}", path.display()))
        }
    }

    fn ids(opens: &[(DocumentId, Open)]) -> Vec<u128> {
        opens.iter().map(|(id, _)| id.get()).collect()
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
            [(_, Open::Restored { text, cursor: 2, .. })] if text == "memo"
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
            [(_, Open::Restored { text, .. })] if text == "contents of /here/a.txt"
        ));
    }

    #[test]
    fn unsaved_text_wins_over_the_file_on_disk() {
        let mut edited = file(1, "/gone/a.txt");
        edited.text = Some("edited".to_string());
        let session = Session {
            tabs: vec![edited],
            selected: None,
        };
        let (_, opens) = restore(Some(session), read);
        assert!(matches!(
            opens.as_slice(),
            [(_, Open::Restored { text, .. })] if text == "edited"
        ));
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
            [(_, Open::Restored { text, .. })] if text == "first"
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
