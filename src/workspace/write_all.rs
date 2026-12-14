//! `:wa` `:wa!`: 保存していない変更のあるファイルのタブを、まとめて保存する。
//!
//! 書かないタブ（読み取り専用・読み込み中・ほかで書き換えられた・まだ保存できないテキストのタブ）は飛ばし、まとめて
//! 1 回知らせる（ログにも書く: `file.save_skipped name= reason=`）。読み取り専用か・読み込み中かは、ディスクを見ずに
//! その場で決まる。ほかで書き換えられたかは、画面のスレッドでは印を取らず、書く仕事が書く直前に確かめる（書かなかった
//! タブは、そのタブで知らせずに送ってくる: [`BatchReport`]）。まだ画面を作っていないタブは、読み終えてから書く。
//! 知らせるのは、全部のタブを書き終えてから（書いた・書かなかったが全部そろってから）。
//!
//! 書く前に調べずにすぐ書き始めるのは、`:wqa` がこのあとすぐに閉じるかを決めるため（書いている途中のタブは、書き
//! 終えるのを待ってから決め直す。調べている途中のタブは、閉じる側から見えない）

use std::path::Path;

use gpui_kit::{Context, Window};
use zz_core::app::document::{SaveForce, SaveVerdict};
use zz_core::app::status_notice::Severity;
use zz_core::message;
use zz_core::vim::Overwrite;

use super::{AfterLoad, Workspace};
use crate::document_view::{BatchReport, Shown, Skipped};
use crate::tab_content::TabContent;

/// `:wa` で書かなかったタブの名前（理由ごと。まとめて知らせる）
#[derive(Debug, Default)]
struct Unwritten {
    read_only: Vec<String>,
    changed: Vec<String>,
    loading: Vec<String>,
    /// まだ保存できないテキストのタブ（本文の画面で開いたタブ）
    unavailable: Vec<String>,
}

impl Unwritten {
    fn add(&mut self, skipped: Skipped) {
        match skipped {
            Skipped::ReadOnly(title) => self.read_only.push(title),
            Skipped::ChangedElsewhere(title) => self.changed.push(title),
            Skipped::Loading(title) => self.loading.push(title),
        }
    }
}

impl Workspace {
    /// `:wa` `:wa!`。保存先のあるタブのうち、変更のあるものを保存する（無題のタブは尋ねないので除く）。
    /// 読み取り専用のタブと、読んだあとにほかで書き換えられたファイルのタブは、`!` がなければ書かずに飛ばす（Vim と
    /// 同じく書かない）。まだ画面を作っていないタブも、保存するものがあれば裏で読み込んで（本文のファイルを読む。
    /// 保存済みのファイルは読まない）、読み終えてから保存する。読み込んでいるタブは飛ばす（[`SaveVerdict::Reading`]）
    pub(super) fn write_all(
        &mut self,
        overwrite: Overwrite,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let force = SaveForce::from(overwrite);
        let (report, reports) = BatchReport::new();
        let mut writes = Vec::new();
        let mut unavailable = Vec::new();
        for (order, (tab, slot)) in self.slots_in_order().enumerate() {
            if !slot.has_unsaved_changes(cx) {
                continue;
            }
            let Some(path) = slot.path(cx) else {
                continue;
            };
            // テキストのタブは、まだ保存できない（黙って飛ばすと、保存したと思わせる）
            if matches!(slot.content(), Some(TabContent::Text(_))) {
                log_skipped(&path, "unavailable");
                unavailable.push(slot.title(cx));
                continue;
            }
            let report = report.for_tab(order);
            match slot.judge_save(force, cx) {
                SaveVerdict::ReadOnly => {
                    log_skipped(&path, "read_only");
                    report.skip(Skipped::ReadOnly(slot.title(cx)));
                }
                SaveVerdict::Reading => {
                    log_skipped(&path, "loading");
                    report.skip(Skipped::Loading(slot.title(cx)));
                }
                // 書いている途中のタブは、書き終えてから保存し直す（タブの画面が預かる）
                SaveVerdict::Write | SaveVerdict::AfterWriting => writes.push((tab.id, report)),
            }
        }
        drop(report);
        // まだ画面を作っていないタブは、読み終えてから書く（[`Self::show_loaded`]）
        let mut views = Vec::new();
        for (id, report) in writes {
            if self.load_deferred(id, AfterLoad::Write(overwrite, report.clone()), window, cx) {
                continue;
            }
            if let Some(view) = self.content(id).and_then(|content| content.document()) {
                views.push((view.clone(), report));
            }
        }
        for (view, report) in views {
            view.update(cx, |view, cx| {
                view.write_in_batch(overwrite, report, window, cx);
            });
        }
        cx.spawn(async move |this, cx| {
            let mut skipped = Vec::new();
            while let Ok(one) = reports.recv().await {
                skipped.push(one);
            }
            // タブの並びの順に知らせる（同じタブの中は、送った順）
            skipped.sort_by_key(|(order, _)| *order);
            let mut unwritten = Unwritten {
                unavailable,
                ..Unwritten::default()
            };
            for (_, one) in skipped {
                unwritten.add(one);
            }
            let _ = this.update(cx, |this, cx| this.report_unwritten(&unwritten, cx));
        })
        .detach();
    }

    /// 書かなかったタブを、理由ごとにまとめて 1 回知らせる（なければ知らせない）
    fn report_unwritten(&self, unwritten: &Unwritten, cx: &mut Context<Self>) {
        let mut problems = Vec::new();
        if !unwritten.read_only.is_empty() {
            problems.push(message!(
                "Read-only tabs were not saved: {}",
                unwritten.read_only.join(", ")
            ));
        }
        if !unwritten.changed.is_empty() {
            problems.push(message!(
                "Files changed elsewhere were not saved (:wa! to overwrite): {}",
                unwritten.changed.join(", ")
            ));
        }
        if !unwritten.loading.is_empty() {
            problems.push(message!(
                "Tabs still loading were not saved: {}",
                unwritten.loading.join(", ")
            ));
        }
        if !unwritten.unavailable.is_empty() {
            problems.push(message!(
                "Not available in this view yet: saving {}",
                unwritten.unavailable.join(", ")
            ));
        }
        if !problems.is_empty() {
            self.post_notice(Shown::joined(&problems, Severity::Error), cx);
        }
    }
}

fn log_skipped(path: &Path, reason: &str) {
    log::debug!(
        "file.save_skipped name={} reason={reason}",
        crate::logger::file_value(path)
    );
}
