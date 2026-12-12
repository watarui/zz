//! 機微なタブ（言語の定義に `sensitive = true` と書いた言語のタブ）の見直し。
//!
//! 何を残さないかは Core の文書が答える（`Document::keeps_in_session`・`remembers_as_recent`）。ここは、タブが
//! 増えた・減った・言語が替わった・定義を読み直したあとに、ログを切り替え、入力の記録を捨て、まだ画面を作って
//! いない機微なタブを開き、最近使ったファイルから機微なタブのパスを消すことを 1 か所にまとめる。
//!
//! 差分のタブは文書を持たないので、比べた 2 つのどちらかが機微なら、開くときに [`Workspace::sensitive_diffs`] に
//! 覚える（`compare.rs`）。開いたあとで元のタブが機微になれば（機微な名前で保存した・機微な言語を選んだ）、見直しの
//! ときに覚える（[`Workspace::diff_sources`]）。元のタブを閉じても、差分のタブが開いている間はログの切り替えが効く。
//!
//! ログに書く行: 切り替えが変わったとき `document.sensitive_guard on=true|false`（debug）・戻した機微なタブを
//! 読めなかったとき `session.sensitive_tab_kept reason=unreadable`（本文を持つので残す）か
//! `session.sensitive_tab_closed reason=unreadable`（本文を持たないので閉じる）（どちらも warn）。

use std::collections::HashSet;
use std::path::PathBuf;

use gpui_kit::{App, Context, Window};
use zz_core::app::tabs::{CloseMode, TabId, TabsEvent};

use super::tab_slot::TabSlot;
use super::{AfterLoad, Open, Workspace};

impl Workspace {
    /// 機微なタブ・機微な差分のタブが 1 つでもあるか（まだ画面を作っていないタブも数える）
    pub(super) fn has_sensitive_tab(&self, cx: &App) -> bool {
        !self.sensitive_diffs.is_empty() || self.slots.values().any(|slot| slot.is_sensitive(cx))
    }

    /// 選んでいるタブが機微か（機微な文書か、機微な差分のタブ。ウインドウの題に名前を出さない）
    pub(super) fn selected_is_sensitive(&self, cx: &App) -> bool {
        self.is_sensitive_tab(self.tabs.selected(), cx)
    }

    /// `id` のタブが機微か（機微な文書か、機微な差分のタブ。タブの隅の印とツールチップ・ウインドウの題）
    pub(super) fn is_sensitive_tab(&self, id: TabId, cx: &App) -> bool {
        self.sensitive_diffs.contains(&id)
            || self
                .slots
                .get(&id)
                .is_some_and(|slot| slot.is_sensitive(cx))
    }

    /// 機微なタブの見直し（タブが増えた・減った・言語が替わった・定義を読み直したあと）。
    ///
    /// 1. 機微なタブが 1 つでもあれば、ログを切り替える（[`crate::logger::set_sensitive_open`]。`debug` まで・
    ///    名前も伏せる）。なくなったら戻す。3 の画面を作る途中の行にも効くよう、先に切り替える
    /// 2. 機微なタブが 1 つでもあれば、入力を記録していれば止めて捨て、知らせる（それまでの入力に、機微なタブを
    ///    開くために打ったパスが入っているかもしれない）
    /// 3. まだ画面を作っていない機微なタブを、今すぐ裏で読み始める（本文をメモリーに読む:
    ///    [`Self::load_deferred`]）。読めたタブは、次の書き出しでセッションから外れる（読んでいる間は書き続ける）。
    ///    開かないまま外すと、指されなくなった本文のファイルが次の書き出しで消え、保存していない変更を失うため。
    ///    読めなければ、本文を持つタブ（保存していない変更・無題の中身）だけはセッションに書き続ける（消すと失う）。
    ///    本文を持たないタブ（保存済みのファイルを指すだけ）は閉じる（失うものがなく、残すとセッションにパスを
    ///    書き続ける）。読めずに残したタブは、見直しからはもう試さない（定義を読み直すまで。利用者が選べば、
    ///    ふつうの道で読む）。読み終えたあとの扱いは [`zz_core::app::deferred_load::after_failed_load`]
    /// 4. 機微なタブのパスを、最近使ったファイルから消す
    pub(super) fn review_sensitive(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.mark_sensitive_diffs(cx);
        let on = self.guard_logs(cx);
        if on {
            self.discard_recording(cx);
        }
        let deferred: Vec<TabId> = self
            .slots_in_order()
            .filter_map(|(tab, slot)| match slot {
                TabSlot::Deferred(deferred) if deferred.awaits_sensitive_opening() => Some(tab.id),
                _ => None,
            })
            .collect();
        for id in deferred {
            self.load_deferred(id, AfterLoad::Review, window, cx);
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
    }

    /// 読めなかった、本文を持たない機微なタブ（まだ画面を作っていない）を閉じる。最後のタブなら、空の無題の
    /// タブを開いてから（選んでいるタブが読めなかったときと同じ）
    pub(super) fn close_unreadable(
        &mut self,
        id: TabId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        log::warn!("session.sensitive_tab_closed reason=unreadable");
        if self.tabs.tabs().len() == 1 {
            let untitled = self.next_id();
            self.insert_document(untitled, Open::Untitled, window, cx);
            self.send(TabsEvent::Open(untitled), window, cx);
        }
        // 閉じたあとの見直しで、ログの切り替えも正しい値になる
        self.send(TabsEvent::Close(id, CloseMode::Force), window, cx);
    }

    /// ログの切り替えを、機微なタブのあるなしに合わせる（機微なタブがあれば `true` を返す）。毎回渡し直し
    /// （ファイルを開く前に先回りで入れた切り替えも、ここで正しい値に戻る）、変わったときだけログに書く
    /// 元の文書のタブが機微になった差分のタブを、機微な差分のタブとして覚える（1 度覚えたら、元のタブを閉じても
    /// 外さない。差分のタブは元の中身を見せ続けるため）
    fn mark_sensitive_diffs(&mut self, cx: &App) {
        for (&id, sources) in &self.diff_sources {
            let sensitive = sources
                .iter()
                .filter_map(gpui_kit::WeakEntity::upgrade)
                .any(|view| view.read(cx).is_sensitive());
            if sensitive {
                self.sensitive_diffs.insert(id);
            }
        }
    }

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
