//! 変更箇所の印: Core の状態機械（[`ChangeMarks`]）が頼むことを当て、今のテキストを比べる相手と行で比べた印を
//! 持つ（描くのは [`super::element`]）。
//!
//! 比べる相手は、文書の画面と同じく、ファイルが HEAD にあれば HEAD の中身、なければ保存済みの中身（どちらにするかは、
//! 持ち主が渡す git の情報 [`Tracking`] で状態機械が決める。git の情報が届くまでは印を出さない）。
//!
//! - 保存済みの中身は、持ち主が渡す（[`ChangeBase`]）。相手を読む頼みには、渡された中身ですぐに答える。
//! - HEAD の中身は、本文の画面からは読めない（外界に触らない）ので、持ち主に読むよう頼み（[`PaneEvent::ReadHead`]）、
//!   返ってきたもの（[`TextPane::head_read`]）を、状態機械が受け取って「読めた」と言う間だけ持つ。
//!
//! 計算は文書の画面と同じく、打つのが止まってから（[`zz_core::app::change_marks::COMPUTE_DELAY`]）裏で [`marks`] を
//! 呼ぶ。大きいテキストで出さないのも、状態機械が決める。

use std::time::Duration;

use gpui_kit::{Context, Task};
use zz_core::app::change_marks::{
    BaseOutcome, BaseSource, ChangeHunk, ChangeMark, ChangeMarks, ChangeMarksBodyKind,
    ChangeMarksEffect, ChangeMarksEvent, FileKind, Setting, Tracking, marks,
};
use zz_core::layout::gutter::MarkStrip;
use zz_core::layout::view::ChangedLines;
use zz_core::text::{RopeText, TextSource as _};

use super::{PaneEvent, TextPane};

/// 変更箇所の印の保存済みの中身（持ち主が決める）
#[derive(Clone)]
pub(crate) enum ChangeBase {
    /// 比べる相手がない（無題のタブ）。設定が ON なら、帯の場所は取る
    Nothing,
    /// 保存済みの中身（LF にそろえた UTF-8）。HEAD にないファイルは、これと比べる
    Text(RopeText),
}

/// 変更箇所の印の持ち主（本文の画面 1 つに 1 つ）
pub(super) struct ChangeTracker {
    machine: ChangeMarks,
    /// 保存済みの中身
    saved: ChangeBase,
    /// HEAD の中身（比べる相手が HEAD で、状態機械が「読めた」と言う間だけ持つ）
    head: Option<RopeText>,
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
            saved: ChangeBase::Nothing,
            head: None,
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

    /// 印を出しているか、出していないわけ（テストで確かめる）
    #[cfg(test)]
    pub(super) fn display(&self) -> zz_core::app::change_marks::ChangeMarksDisplay {
        self.machine.display()
    }
}

impl TextPane {
    /// 変更箇所の印の、比べる相手の場所（ファイルか無題か）と保存済みの中身を替える（開いたとき・保存先が変わった
    /// とき）。前の印は消す。ファイルなら、git の情報（[`Self::git_read`]）が届くまで印を出さない
    pub(crate) fn compare_with(&mut self, base: ChangeBase, cx: &mut Context<Self>) {
        let file = match base {
            ChangeBase::Nothing => FileKind::Untitled,
            ChangeBase::Text(_) => FileKind::File,
        };
        self.changes.saved = base;
        self.run_changes(ChangeMarksEvent::Located(file), cx);
    }

    /// 保存済みの中身が `text` に変わった（同じファイルに保存した・読み直した）。保存済みの中身と比べているなら、
    /// 比べ直す（HEAD と比べているなら、印はそのまま）
    pub(crate) fn saved_changed(&mut self, text: RopeText, cx: &mut Context<Self>) {
        self.changes.saved = ChangeBase::Text(text);
        self.run_changes(ChangeMarksEvent::SavedChanged, cx);
    }

    /// git の情報を読んだ（値が変わっていなくても渡す）。比べる相手（HEAD か保存済みの中身か）が決まる・変わると、
    /// 相手を読み直す
    pub(crate) fn git_read(&mut self, tracking: Tracking, cx: &mut Context<Self>) {
        self.run_changes(ChangeMarksEvent::GitRead(tracking), cx);
    }

    /// 頼んだ HEAD の中身（[`PaneEvent::ReadHead`] の番号 `ticket`）が届いた（読めなければ `None`）。状態機械が
    /// 受け取ったときだけ持つ（番号が今のものでなければ捨てる）
    pub(crate) fn head_read(
        &mut self,
        ticket: u64,
        head: Option<RopeText>,
        cx: &mut Context<Self>,
    ) {
        let outcome = match &head {
            Some(text) => BaseOutcome::Read { len: text.len() },
            None => BaseOutcome::Failed,
        };
        self.run_changes_with(ChangeMarksEvent::BaseRead { ticket, outcome }, head, cx);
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

    /// 状態機械に `event` を渡し、返った頼みを当てる
    fn run_changes(&mut self, event: ChangeMarksEvent, cx: &mut Context<Self>) {
        self.run_changes_with(event, None, cx);
    }

    /// [`Self::run_changes`] と同じ。`read` は読めた HEAD の中身で、状態機械が受け取って「読めた」になったときだけ
    /// 持つ。保存済みの中身を読む頼みには、すぐに答えて続ける。HEAD の中身を読む頼みは、持ち主に渡す
    fn run_changes_with(
        &mut self,
        event: ChangeMarksEvent,
        read: Option<RopeText>,
        cx: &mut Context<Self>,
    ) {
        let mut events = vec![(event, read)];
        while let Some((event, read)) = events.pop() {
            let held = self.changes.machine.holds_base();
            let effects = self.changes.machine.handle(event);
            if !held && self.changes.machine.holds_base() {
                self.changes.head = read;
            }
            for effect in effects {
                match effect {
                    ChangeMarksEffect::ReserveStrip => {
                        self.changes.strip = MarkStrip::Reserved;
                        cx.notify();
                    }
                    ChangeMarksEffect::ReleaseStrip => {
                        self.changes.strip = MarkStrip::Released;
                        self.clear_changes(cx);
                    }
                    ChangeMarksEffect::ReadBase {
                        source: BaseSource::Saved,
                        ticket,
                    } => {
                        let outcome = match &self.changes.saved {
                            ChangeBase::Text(base) => BaseOutcome::Read { len: base.len() },
                            ChangeBase::Nothing => BaseOutcome::Failed,
                        };
                        events.push((ChangeMarksEvent::BaseRead { ticket, outcome }, None));
                    }
                    ChangeMarksEffect::ReadBase {
                        source: BaseSource::Head,
                        ticket,
                    } => cx.emit(PaneEvent::ReadHead { ticket }),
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
            // HEAD の中身は、状態機械が HEAD を「読めた」と言う間だけ持つ。食い違えば、読めたのに計算しないか、古い
            // HEAD の中身と比べ続ける
            debug_assert_eq!(
                self.changes.head.is_some(),
                self.changes.machine.holds_base()
                    && self.changes.machine.base_source() == Some(BaseSource::Head),
                "{:?}",
                self.changes.machine.display()
            );
        }
    }

    /// 印と、HEAD の中身と、途中の計算を捨てる
    fn clear_changes(&mut self, cx: &mut Context<Self>) {
        self.changes.computing = None;
        self.changes.head = None;
        if !self.changes.shown.is_empty() {
            self.changes.shown.clear();
            cx.notify();
        }
    }

    /// `wait` だけ待ってから、比べる相手（HEAD の中身か保存済みの中身）と今のテキストで印を裏で計算する（前の
    /// 計算は捨てる）
    fn compute_changes(&mut self, generation: u64, wait: Duration, cx: &mut Context<Self>) {
        let base = match (self.changes.machine.base_source(), &self.changes.saved) {
            (Some(BaseSource::Head), _) => self.changes.head.clone(),
            (Some(BaseSource::Saved), ChangeBase::Text(saved)) => Some(saved.clone()),
            (Some(BaseSource::Saved), ChangeBase::Nothing) | (None, _) => None,
        };
        let Some(base) = base else {
            return;
        };
        let text = self.text.clone();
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
