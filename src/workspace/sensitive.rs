//! 機微なタブ（言語の定義に `sensitive = true` と書いた言語のタブ）の見直し。
//!
//! 何を残さないかは Core の文書が答える（`Document::keeps_in_session`・`remembers_as_recent`）。ここは、タブが
//! 増えた・減った・言語が替わった・定義を読み直したあとに、まだ画面を作っていない機微なタブを開き、最近使った
//! ファイルから機微なタブのパスを消すことを 1 か所にまとめる。

use std::collections::HashSet;
use std::path::PathBuf;

use gpui_kit::{Context, Window};
use zz_core::app::tabs::TabId;

use super::Workspace;
use super::tab_slot::TabSlot;

impl Workspace {
    /// 機微なタブの見直し（タブが増えた・減った・言語が替わった・定義を読み直したあと）。
    ///
    /// 1. まだ画面を作っていない機微なタブを、今すぐ開く（本文をメモリーに読む）。開いたタブは、次の書き出しで
    ///    セッションから外れる。開かないまま外すと、指されなくなった本文のファイルが次の書き出しで消え、保存して
    ///    いない変更を失うため。読めなければ、そのタブだけはセッションに書き続ける（消すと失う）。読めなかった
    ///    タブは、見直しからはもう試さない（定義を読み直すまで。利用者が選べば、ふつうの道で読む）
    /// 2. 機微なタブのパスを、最近使ったファイルから消す
    /// 3. 1 で開いたタブがあれば、書き出しを頼む
    pub(super) fn review_sensitive(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let deferred: Vec<TabId> = self
            .slots_in_order()
            .filter_map(|(tab, slot)| match slot {
                TabSlot::Deferred(deferred) if deferred.awaits_sensitive_opening() => Some(tab.id),
                _ => None,
            })
            .collect();
        let mut opened = false;
        for id in deferred {
            if self.load_deferred(id, window, cx).is_ok() {
                opened = true;
            } else {
                log::warn!("session.sensitive_tab_kept reason=unreadable");
                if let Some(TabSlot::Deferred(deferred)) = self.slots.get_mut(&id) {
                    deferred.sensitive_opening_failed();
                }
            }
        }
        // タブを選ぶたびに通るので、ここではパスから言語を引かない（開いているタブの言語で決める）
        let paths: HashSet<PathBuf> = self
            .slots_in_order()
            .filter(|(_, slot)| slot.is_sensitive(cx))
            .filter_map(|(_, slot)| slot.path(cx))
            .collect();
        if !paths.is_empty() {
            self.recent.forget(|path| paths.contains(path), cx);
        }
        if opened {
            self.schedule_persist(cx);
        }
    }
}
