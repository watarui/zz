//! 変更箇所の印: Core の状態機械（[`ChangeMarks`]）が頼むことを当て、今のテキストを比べる相手と行で比べた印を
//! 持つ（描くのは [`super::element`]）。
//!
//! 比べる相手は、ファイルが HEAD にあれば HEAD の中身、なければ保存済みの中身（どちらにするかは、
//! 持ち主が渡す git の情報 [`Tracking`] で状態機械が決める。git の情報が届くまでは印を出さない）。
//!
//! - 保存済みの中身は、持ち主が渡す（[`ChangeBase`]）。相手を読む頼みには、渡された中身ですぐに答える。保存して
//!   いない変更を残して戻したタブは、保存済みの中身がディスクにしかないので（[`ChangeBase::OnDisk`]）、持ち主に
//!   読むよう頼み（[`PaneEvent::ReadSaved`]）、返ってきたもの（[`TextPane::base_read`]）を、状態機械が受け取ったら
//!   保存済みの中身として持つ。
//! - HEAD の中身は、本文の画面からは読めない（外界に触らない）ので、持ち主に読むよう頼み（[`PaneEvent::ReadHead`]）、
//!   返ってきたもの（[`TextPane::base_read`]）を、状態機械が受け取って「読めた」と言う間だけ持つ。
//!
//! 計算は、打つのが止まってから（[`zz_core::app::change_marks::COMPUTE_DELAY`]）裏で [`marks`] を
//! 呼ぶ。上限（[`zz_core::app::change_marks::MAX_MARKED_BYTES`]）を超えるテキストで出さないのも、状態機械が決める。
//!
//! 出している印は、計算したときの行のまま描く（計算し直すまでの間に編集に追従させない）。印を押した所から当たる印を探すのも（[`TextPane::mark_press`]）、`]c` `[c` の行き先も
//! （[`TextPane::change_starts`]）、変更を戻す置き換えも（[`TextPane::restoration`]）、出している印の行を今の
//! テキストに当てて、Core の関数で決める（`]c` `[c` の行き先は、キーを渡す前に求めるので、マークが数万あっても、
//! 行の頭を求めずに済むマークは行の番号だけで決める。Core の `mark_starts`）。

use std::time::Duration;

use gpui_kit::{Context, Task};
use std::ops::Range;

use zz_core::app::change_marks::{
    BaseOutcome, BaseSource, ChangeHunk, ChangeMark, ChangeMarks, ChangeMarksDisplay,
    ChangeMarksEffect, ChangeMarksEvent, FileKind, MarkPress, MarkTarget, Restoration, RowHalf,
    Setting, Tracking, mark_starts, marks, restoration,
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
    /// 保存済みの中身は、ディスクのファイル（保存していない変更を残して戻したタブ。持っている本文は保存済みの中身では
    /// ない）。比べる相手を読む頼みが来たら、持ち主に読むよう頼み（[`PaneEvent::ReadSaved`]）、読めたら `Text` にする
    OnDisk,
}

/// 変更箇所の印の持ち主（本文の画面 1 つに 1 つ）
pub(super) struct ChangeTracker {
    machine: ChangeMarks,
    /// 保存済みの中身
    saved: ChangeBase,
    /// HEAD の中身（比べる相手が HEAD で、状態機械が「読めた」と言う間だけ持つ）
    head: Option<RopeText>,
    strip: MarkStrip,
    /// 出している印のまとまり（計算したときのテキストの行と、比べる相手の行）
    hunks: Vec<ChangeHunk>,
    /// 出している印（表示の計算に渡す形。`hunks` と同じ順）
    shown: Vec<ChangedLines>,
    /// 出している印の始まりの行の覚え（`]c` `[c` の行き先。`None` = 古い）。印を替えたときと、テキストが変わった
    /// ときに捨て、要るときに作る（キーを押すたびに、印の数だけ行を求めないため）
    starts: Option<Vec<usize>>,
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
            hunks: Vec::new(),
            shown: Vec::new(),
            starts: None,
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

    /// 比べる相手の中身（HEAD か保存済みの中身。相手が決まる前・読めていない・無題のタブなら `None`）
    fn base(&self) -> Option<RopeText> {
        match (self.machine.base_source(), &self.saved) {
            (Some(BaseSource::Head), _) => self.head.clone(),
            (Some(BaseSource::Saved), ChangeBase::Text(saved)) => Some(saved.clone()),
            (Some(BaseSource::Saved), ChangeBase::Nothing | ChangeBase::OnDisk) | (None, _) => None,
        }
    }

    /// 状態機械が、比べる相手を「読めた」と言った: 持ち主が読んで返した中身 `read` を持つ。HEAD と比べているなら
    /// HEAD の中身として（「読めた」の間だけ）、保存済みの中身と比べているなら保存済みの中身として（ディスクから
    /// 読んだもの。渡された保存済みの中身ですぐに答えたときは `read` がない）
    fn took_base(&mut self, read: Option<RopeText>) {
        match (self.machine.base_source(), read) {
            (Some(BaseSource::Head), read) => self.head = read,
            (Some(BaseSource::Saved), Some(read)) => self.saved = ChangeBase::Text(read),
            (Some(BaseSource::Saved) | None, None) | (None, Some(_)) => {}
        }
    }
}

impl TextPane {
    /// 変更箇所の印の、比べる相手の場所（ファイルか無題か）と保存済みの中身を替える（開いたとき・保存先が変わった
    /// とき）。前の印は消す。ファイルなら、git の情報（[`Self::git_read`]）が届くまで印を出さない
    pub(crate) fn compare_with(&mut self, base: ChangeBase, cx: &mut Context<Self>) {
        let file = match base {
            ChangeBase::Nothing => FileKind::Untitled,
            ChangeBase::Text(_) | ChangeBase::OnDisk => FileKind::File,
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

    /// 頼んだ比べる相手の中身（[`PaneEvent::ReadHead`] の HEAD の中身か、[`PaneEvent::ReadSaved`] のディスクの
    /// 保存済みの中身。番号 `ticket`）が届いた（読めなければ `None`）。状態機械が受け取ったときだけ持つ（番号が
    /// 今のものでなければ捨てる）
    pub(crate) fn base_read(
        &mut self,
        ticket: u64,
        read: Option<RopeText>,
        cx: &mut Context<Self>,
    ) {
        let outcome = match &read {
            Some(text) => BaseOutcome::Read { len: text.len() },
            None => BaseOutcome::Failed,
        };
        self.run_changes_with(ChangeMarksEvent::BaseRead { ticket, outcome }, read, cx);
    }

    /// 帯の設定を状態機械に合わせる（作ったとき・見せ方を替えたとき。同じ値なら状態機械が何もしない）
    pub(super) fn place_changes(&mut self, setting: Setting, cx: &mut Context<Self>) {
        self.run_changes(ChangeMarksEvent::Placed { setting }, cx);
    }

    /// テキストが変わったことを状態機械に伝える（出している印の始まりの行の覚えは捨てる）
    pub(super) fn text_changed_for_marks(&mut self, cx: &mut Context<Self>) {
        self.changes.starts = None;
        let len = self.text.len();
        self.run_changes(ChangeMarksEvent::TextChanged { len }, cx);
    }

    /// 状態機械に `event` を渡し、返った頼みを当てる
    fn run_changes(&mut self, event: ChangeMarksEvent, cx: &mut Context<Self>) {
        self.run_changes_with(event, None, cx);
    }

    /// [`Self::run_changes`] と同じ。`read` は持ち主が読んだ比べる相手の中身で、状態機械が受け取って「読めた」に
    /// なったときだけ持つ。保存済みの中身を読む頼みには、持っている中身ですぐに答えて続ける（ディスクにしかなければ、
    /// 持ち主に渡す）。HEAD の中身を読む頼みは、持ち主に渡す
    fn run_changes_with(
        &mut self,
        event: ChangeMarksEvent,
        read: Option<RopeText>,
        cx: &mut Context<Self>,
    ) {
        let before = self.changes.machine.display();
        let mut events = vec![(event, read)];
        while let Some((event, read)) = events.pop() {
            let held = self.changes.machine.holds_base();
            let effects = self.changes.machine.handle(event);
            if !held && self.changes.machine.holds_base() {
                self.changes.took_base(read);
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
                    } => match &self.changes.saved {
                        ChangeBase::Text(base) => {
                            let outcome = BaseOutcome::Read { len: base.len() };
                            events.push((ChangeMarksEvent::BaseRead { ticket, outcome }, None));
                        }
                        ChangeBase::Nothing => {
                            let outcome = BaseOutcome::Failed;
                            events.push((ChangeMarksEvent::BaseRead { ticket, outcome }, None));
                        }
                        ChangeBase::OnDisk => cx.emit(PaneEvent::ReadSaved { ticket }),
                    },
                    ChangeMarksEffect::ReadBase {
                        source: BaseSource::Head,
                        ticket,
                    } => cx.emit(PaneEvent::ReadHead { ticket }),
                    ChangeMarksEffect::Compute { generation, wait } => {
                        self.compute_changes(generation, wait, cx);
                    }
                    ChangeMarksEffect::Show(hunks) => {
                        self.changes.shown = hunks.iter().map(changed_lines).collect();
                        self.changes.hunks = hunks;
                        self.changes.starts = None;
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
        // 出していないわけが、ほかに気づける所のないものに変わったら書く（同じわけが続く間は書かない）
        let after = self.changes.machine.display();
        if after != before
            && let ChangeMarksDisplay::Withheld(reason) = after
            && let Some(name) = reason.logged_name()
        {
            log::debug!("change_marks.withheld reason={name}");
        }
    }

    /// 印と、HEAD の中身と、途中の計算を捨てる
    fn clear_changes(&mut self, cx: &mut Context<Self>) {
        self.changes.computing = None;
        self.changes.head = None;
        self.changes.hunks.clear();
        self.changes.starts = None;
        if !self.changes.shown.is_empty() {
            self.changes.shown.clear();
            cx.notify();
        }
    }

    /// `wait` だけ待ってから、比べる相手（HEAD の中身か保存済みの中身）と今のテキストで印を裏で計算する（前の
    /// 計算は捨てる）
    fn compute_changes(&mut self, generation: u64, wait: Duration, cx: &mut Context<Self>) {
        let Some(base) = self.changes.base() else {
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

impl TextPane {
    /// 出している印の、今のテキストのバイトの範囲（印の行を今のテキストに当てたもの。Core の印の関数に渡す）
    pub(super) fn change_ranges(&self) -> Vec<Range<usize>> {
        self.changes
            .hunks
            .iter()
            .map(|hunk| hunk.mark.bytes(&self.text))
            .collect()
    }

    /// Vim の `]c` `[c` とパレットの「次の変更」「前の変更」の行き先: 出している印の始まりの行（0 始まり・昇順。
    /// Core の `mark_starts`。マークがなければ空）
    pub(crate) fn change_starts(&mut self) -> Vec<usize> {
        if let Some(starts) = &self.changes.starts {
            return starts.clone();
        }
        let starts = mark_starts(&self.text, self.changes.hunks.iter().map(|hunk| &hunk.mark));
        self.changes.starts = Some(starts.clone());
        starts
    }

    /// 帯の `row` 行目（0 始まり）の `half` を押したときに当たる印と、その比べる相手（当たる印がない・相手が
    /// 決まる前なら `None`）
    pub(crate) fn mark_press(&self, row: usize, half: RowHalf) -> Option<MarkPress> {
        let source = self.changes.machine.base_source()?;
        MarkPress::on_row(&self.text, &self.change_ranges(), row, half, source)
    }

    /// `target` の印の変更を、比べる相手の中身に戻す置き換え（Core の `restoration`。当たる印がない・比べる相手を
    /// 読めていなければ `None`）。戻す所は出している印の範囲（今のテキストに当てたもの）を行に広げたもの、中身は
    /// その印を計算したときの相手の行で、計算し直すのを待たない。当てるのは持ち主（Core の画面のないエディタ）
    pub(crate) fn restoration(&self, target: MarkTarget) -> Option<Restoration> {
        if !self.changes.machine.holds_base() {
            return None;
        }
        let base = self.changes.base()?;
        let ranges = self.change_ranges();
        let index = target.find(&self.text, &ranges)?;
        let (hunk, region) = (self.changes.hunks.get(index)?, ranges.get(index)?);
        let base = crate::rope_text::whole(base.rope());
        Some(restoration(&base, &hunk.base, &self.text, region))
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
