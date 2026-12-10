//! 機微なタブ（言語の定義に `sensitive = true` と書いた言語のタブ）の見直し。
//!
//! 何を残さないかは Core の文書が答える（`Document::keeps_in_session`・`remembers_as_recent`）。ここは、タブが
//! 増えた・減った・言語が替わった・定義を読み直したあとに、ログを切り替え、入力の記録を止め、まだ画面を作って
//! いない機微なタブを開き、最近使ったファイルから機微なタブのパスを消すことを 1 か所にまとめる。
//!
//! 差分のタブは文書を持たないので、比べた 2 つのどちらかが機微なら、開くときに [`Workspace::sensitive_diffs`] に
//! 覚える（`compare.rs`）。元のタブを閉じても、差分のタブが開いている間はログの切り替えが効く。
//!
//! ログに書く行: 切り替えが変わったとき `document.sensitive_guard on=true|false`（debug）・戻した機微なタブの本文を
//! 読めなかったとき `session.sensitive_tab_kept reason=unreadable`（warn）。

use std::collections::HashSet;
use std::path::PathBuf;

use gpui_kit::{App, Context, Window};
use zz_core::app::tabs::TabId;

use super::Workspace;
use super::tab_slot::TabSlot;

impl Workspace {
    /// 機微なタブ・機微な差分のタブが 1 つでもあるか（まだ画面を作っていないタブも数える）
    pub(super) fn has_sensitive_tab(&self, cx: &App) -> bool {
        !self.sensitive_diffs.is_empty() || self.slots.values().any(|slot| slot.is_sensitive(cx))
    }

    /// 選んでいるタブが機微か（機微な文書か、機微な差分のタブ。ウインドウの題に名前を出さない）
    pub(super) fn selected_is_sensitive(&self, cx: &App) -> bool {
        let selected = self.tabs.selected();
        self.sensitive_diffs.contains(&selected)
            || self
                .slots
                .get(&selected)
                .is_some_and(|slot| slot.is_sensitive(cx))
    }

    /// 機微なタブの見直し（タブが増えた・減った・言語が替わった・定義を読み直したあと）。
    ///
    /// 1. 機微なタブが 1 つでもあれば、ログを切り替える（[`crate::logger::set_sensitive_open`]。`debug` まで・
    ///    名前も伏せる）。なくなったら戻す。3 の画面を作る途中の行にも効くよう、先に切り替える
    /// 2. 機微なタブが 1 つでもあれば、入力を記録していれば止めて知らせる（それより後のキーを記録しない）
    /// 3. まだ画面を作っていない機微なタブを、今すぐ開く（本文をメモリーに読む）。開いたタブは、次の書き出しで
    ///    セッションから外れる。開かないまま外すと、指されなくなった本文のファイルが次の書き出しで消え、保存して
    ///    いない変更を失うため。読めなければ、そのタブだけはセッションに書き続ける（消すと失う）。読めなかった
    ///    タブは、見直しからはもう試さない（定義を読み直すまで。利用者が選べば、ふつうの道で読む）
    /// 4. 機微なタブのパスを、最近使ったファイルから消す
    /// 5. 3 で開いたタブがあれば、書き出しを頼む
    pub(super) fn review_sensitive(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let on = self.guard_logs(cx);
        if on && self.recording.is_some() {
            self.stop_recording(super::recording::StopBy::SensitiveTab, cx);
        }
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

    /// ログの切り替えを、機微なタブのあるなしに合わせる（機微なタブがあれば `true` を返す）。毎回渡し直し
    /// （ファイルを開く前に先回りで入れた切り替えも、ここで正しい値に戻る）、変わったときだけログに書く
    fn guard_logs(&mut self, cx: &App) -> bool {
        let on = self.has_sensitive_tab(cx);
        crate::logger::set_sensitive_open(on);
        if on != self.sensitive_guard {
            self.sensitive_guard = on;
            log::debug!("document.sensitive_guard on={on}");
        }
        on
    }
}
