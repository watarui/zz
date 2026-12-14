//! 変更箇所の印: Core の状態機械（[`ChangeMarks`]）が頼むことを当て、今のテキストを比べる相手と行で比べた印を
//! 持つ（描くのは [`super::element`]）。
//!
//! 比べる相手のテキストは持ち主が渡す（[`ChangeBase`]）。状態機械には、相手を保存済みの中身として渡す
//! （`Tracking::NotInHead`）。相手を読む頼みには、渡されたテキストですぐに答える。計算は文書の画面と同じく、打つのが
//! 止まってから（[`zz_core::app::change_marks::COMPUTE_DELAY`]）裏で [`marks`] を呼ぶ。大きいテキストで出さない
//! のも、状態機械が決める。

use std::time::Duration;

use gpui_kit::{Context, Task};
use zz_core::app::change_marks::{
    BaseOutcome, ChangeHunk, ChangeMark, ChangeMarks, ChangeMarksBodyKind, ChangeMarksEffect,
    ChangeMarksEvent, FileKind, Setting, Tracking, marks,
};
use zz_core::layout::gutter::MarkStrip;
use zz_core::layout::view::ChangedLines;
use zz_core::text::{RopeText, TextSource as _};

use super::TextPane;

/// 変更箇所の印の比べる相手（持ち主が決める）
#[derive(Clone)]
pub(crate) enum ChangeBase {
    /// 比べる相手がない（無題のタブ）。設定が ON なら、帯の場所は取る
    Nothing,
    /// このテキストと比べる（LF にそろえた UTF-8）
    Text(RopeText),
}

/// 変更箇所の印の持ち主（本文の画面 1 つに 1 つ）
pub(super) struct ChangeTracker {
    machine: ChangeMarks,
    base: ChangeBase,
    strip: MarkStrip,
    /// 出している印（今のテキストの行）
    shown: Vec<ChangedLines>,
    /// 待ってから裏で計算している途中の仕事（捨てると止まる）
    computing: Option<Task<()>>,
}

impl ChangeTracker {
    pub(super) fn new() -> Self {
        Self {
            machine: ChangeMarks::new(FileKind::Untitled, 0),
            base: ChangeBase::Nothing,
            strip: MarkStrip::Released,
            shown: Vec::new(),
            computing: None,
        }
    }

    /// 帯の場所を取っているか
    pub(super) const fn strip(&self) -> MarkStrip {
        self.strip
    }

    /// 出している印
    pub(super) fn shown(&self) -> &[ChangedLines] {
        &self.shown
    }
}

impl TextPane {
    /// 変更箇所の印の比べる相手を替える（開いたとき。保存したら、保存した中身を渡し直す）。前の印は消し、相手を
    /// 読み直してから計算し直す
    pub(crate) fn compare_with(&mut self, base: ChangeBase, cx: &mut Context<Self>) {
        let file = match base {
            ChangeBase::Nothing => FileKind::Untitled,
            ChangeBase::Text(_) => FileKind::File,
        };
        self.changes.base = base;
        self.run_changes(ChangeMarksEvent::Located(file), cx);
        if file == FileKind::File {
            self.run_changes(ChangeMarksEvent::GitRead(Tracking::NotInHead), cx);
        }
    }

    /// 帯の設定を状態機械に合わせる（作ったとき・見せ方を替えたとき。同じ値なら状態機械が何もしない）
    pub(super) fn place_changes(&mut self, setting: Setting, cx: &mut Context<Self>) {
        self.run_changes(
            ChangeMarksEvent::Placed {
                setting,
                body: ChangeMarksBodyKind::Text,
            },
            cx,
        );
    }

    /// テキストが変わったことを状態機械に伝える
    pub(super) fn text_changed_for_marks(&mut self, cx: &mut Context<Self>) {
        let len = self.text.len();
        self.run_changes(ChangeMarksEvent::TextChanged { len }, cx);
    }

    /// 状態機械に `event` を渡し、返った頼みを当てる（相手を読む頼みには、すぐに答えて続ける）
    fn run_changes(&mut self, event: ChangeMarksEvent, cx: &mut Context<Self>) {
        let mut events = vec![event];
        while let Some(event) = events.pop() {
            for effect in self.changes.machine.handle(event) {
                match effect {
                    ChangeMarksEffect::ReserveStrip => {
                        self.changes.strip = MarkStrip::Reserved;
                        cx.notify();
                    }
                    ChangeMarksEffect::ReleaseStrip => {
                        self.changes.strip = MarkStrip::Released;
                        self.clear_changes(cx);
                    }
                    ChangeMarksEffect::ReadBase { ticket, .. } => {
                        let outcome = match &self.changes.base {
                            ChangeBase::Text(base) => BaseOutcome::Read { len: base.len() },
                            ChangeBase::Nothing => BaseOutcome::Failed,
                        };
                        events.push(ChangeMarksEvent::BaseRead { ticket, outcome });
                    }
                    ChangeMarksEffect::Compute { generation, wait } => {
                        self.compute_changes(generation, wait, cx);
                    }
                    ChangeMarksEffect::Show(hunks) => {
                        self.changes.shown = hunks.iter().map(changed_lines).collect();
                        log::debug!("change_marks.computed marks={}", self.changes.shown.len());
                        cx.notify();
                    }
                    ChangeMarksEffect::Clear => self.clear_changes(cx),
                }
            }
        }
    }

    /// 印と途中の計算を捨てる
    fn clear_changes(&mut self, cx: &mut Context<Self>) {
        self.changes.computing = None;
        if !self.changes.shown.is_empty() {
            self.changes.shown.clear();
            cx.notify();
        }
    }

    /// `wait` だけ待ってから、比べる相手と今のテキストで印を裏で計算する（前の計算は捨てる）
    fn compute_changes(&mut self, generation: u64, wait: Duration, cx: &mut Context<Self>) {
        let ChangeBase::Text(base) = &self.changes.base else {
            return;
        };
        let (base, text) = (base.clone(), self.text.clone());
        self.changes.computing = Some(cx.spawn(async move |pane, cx| {
            if !wait.is_zero() {
                cx.background_executor().timer(wait).await;
            }
            let marked = cx
                .background_executor()
                .spawn(async move {
                    marks(
                        &crate::rope_text::whole(base.rope()),
                        &crate::rope_text::whole(text.rope()),
                    )
                })
                .await;
            let _ = pane.update(cx, |pane, cx| {
                pane.run_changes(ChangeMarksEvent::Computed { generation, marked }, cx);
            });
        }));
    }
}

/// 印 1 つを、表示の計算に渡す形にする
fn changed_lines(hunk: &ChangeHunk) -> ChangedLines {
    match &hunk.mark {
        ChangeMark::Added(lines) => ChangedLines::Added(lines.clone()),
        ChangeMark::Modified(lines) => ChangedLines::Modified(lines.clone()),
        ChangeMark::Removed { before } => ChangedLines::Removed { before: *before },
    }
}
