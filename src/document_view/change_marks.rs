//! 変更箇所の印を、行番号の左の帯とスクロールバーの溝に出す（Core の [`ChangeMarks`] が頼むことを当てる解釈器）。
//!
//! 左の帯はエディタコンポーネントの印の帯（gutter decorations）。印の collection を 1 つでも持つ間は、印がなくても
//! 帯の場所（幅 3 px と、行番号との間の 4 px）を取る。設定が ON なら差分の一覧のほかのタブで帯の場所を取り続け、
//! 印が出たり消えたりしても本文が横に動かないようにする。
//!
//! 右の帯はスクロールバーの溝の上の印（overview ruler）。左の帯と同じ印を同じ色で、ファイルの中の行の割合の位置に、
//! 溝の左の 3 分の 1（レーン `Left`）に出す。場所は取らない（本文は寄らない）。作る・放す・消す・出すは左の帯と
//! いつも一緒にする。
//!
//! 比べる相手（HEAD の中身か保存済みの中身。LF にそろえた UTF-8）を裏で読んで写しを持ち、打つのが止まったら
//! 裏で今のテキストと比べて印にする。写しを持つのは、状態機械が「読めた」と言う間だけ（[`ChangeMarks::holds_base`]）。
//! 出した印はエディタコンポーネントが編集に追従させるので、計算し直すまでの間も行に付いて動く。
//!
//! 帯の印の今の範囲の始まりの行は、Vim の `]c` `[c` とパレットの「次の変更」「前の変更」の行き先にもなる
//! （[`ChangeMarksView::starts`]）。左の帯の印を押した所からは、当たる印と、差分のタブでカーソルを置く行を探す
//! （[`ChangeMarksView::pressed`]。押したときの頼みはタブの画面が出す）。右クリックのメニューの並びもここで作る
//! （[`menu_entries`]）。
//!
//! 帯の印（カーソルの行の印か、押した印）の変更を、比べる相手の中身に戻す置き換えも作る
//! （[`ChangeMarksView::restoration`]。当てるのはタブの画面）。戻す所は帯の印の今の範囲（編集に追従させたもの）、
//! 中身はその印を計算したときの相手の行で、計算し直すのを待たない。

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::base::input::{
    GutterColumn, GutterDecoration, GutterDecorationCollection, InputHitArea,
    OverviewRulerDecoration, OverviewRulerDecorationCollection, OverviewRulerLane, Rope,
};
use gpui_kit::component::{ActiveTheme as _, input::EditorState};
use gpui_kit::{App, Context, Entity, Hsla, Pixels, Point, Task};
use zz_core::app::change_marks::{
    BaseOutcome, BaseSource, ChangeHunk, ChangeMark, ChangeMarks, ChangeMarksBodyKind,
    ChangeMarksDisplay, ChangeMarksEffect, ChangeMarksEvent, FileKind, Restoration, RowHalf,
    Setting, Withheld, anchor_line, change_starts, mark_at_row, mark_on_line, marks,
};
use zz_core::app::document::{Changes, Document, Location};

use super::{Body, DocumentView};
use crate::actions::{OpenDiffHere, RevertChangeHere};
use crate::file::LoadError;
use crate::host::{Host, HostFuture};
use crate::i18n::t;
use crate::menu_parts::{Entry, Look};
use crate::rope_text::RopeText;

/// 印の色（テーマから。出すたびに読む）。「変えた」の色を替えるときは、ここの 1 行を替える
#[derive(Debug, Clone, Copy, PartialEq)]
struct Palette {
    added: Hsla,
    modified: Hsla,
    removed: Hsla,
}

impl Palette {
    fn current(cx: &App) -> Self {
        let theme = cx.theme();
        Self {
            added: theme.success,
            modified: theme.warning,
            removed: theme.danger,
        }
    }

    fn of(&self, mark: &ChangeMark) -> Hsla {
        match mark {
            ChangeMark::Added(_) => self.added,
            ChangeMark::Modified(_) => self.modified,
            ChangeMark::Removed { .. } => self.removed,
        }
    }
}

/// 帯の場所を取っているか
enum Strip {
    /// 帯がない（設定が OFF・差分の一覧）
    Released,
    /// 帯の場所を取っている（印は collection の中。`gutter` は空でも場所を取る）。`gutter` は行番号の左の帯、
    /// `ruler` はスクロールバーの溝の上の帯（場所は取らない）。どちらにも同じ印を同じ順で入れる
    Reserved {
        gutter: GutterDecorationCollection,
        ruler: OverviewRulerDecorationCollection,
    },
}

/// 比べる相手をどう読むか（画面のスレッドで決め、読むのは裏で）
enum BaseReading {
    /// git から HEAD の中身を読み、文字コードを判定し直して解く（差分のタブの「HEAD と比べる」と同じ）
    Head(HostFuture<Result<Vec<u8>, String>>),
    /// 保存していない変更がないので、今のテキストが保存済みの中身（ディスクは読まない）
    Copy(Rope),
    /// 保存していない変更があるので、ディスクの保存済みの中身を読む
    Disk(PathBuf),
    /// ファイルに結び付いていない（状態機械は頼まないので、来ない）
    NoFile,
}

/// 比べる相手を読めなかったわけ（ログの `reason=` の値。git の答えの文やパスは書かない）
#[derive(Debug, Clone, Copy)]
enum Unreadable {
    Git,
    Encoding,
    Io,
    NoFile,
}

impl Unreadable {
    fn name(self) -> &'static str {
        match self {
            Self::Git => "git",
            Self::Encoding => "encoding",
            Self::Io => "io",
            Self::NoFile => "no_file",
        }
    }
}

impl From<LoadError> for Unreadable {
    fn from(error: LoadError) -> Self {
        match error {
            LoadError::Io(_) => Self::Io,
            LoadError::UnknownEncoding | LoadError::NotEncoding(_) => Self::Encoding,
        }
    }
}

/// 帯の印を押した所: 押した本文の行（0 始まり）と半分、比べる相手、差分のタブでカーソルを置く行（今のテキストの
/// 行。1 始まり）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct MarkPress {
    pub(super) row: usize,
    pub(super) half: RowHalf,
    pub(super) source: BaseSource,
    pub(super) line: usize,
}

/// 戻す印の選び方
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum MarkTarget {
    /// カーソルのある行（0 始まり）の印（パレットから）
    CursorLine(usize),
    /// 帯の印を押した本文の行（0 始まり）と半分（印の右クリックのメニューから）
    Pressed { row: usize, half: RowHalf },
}

/// 帯の印の右クリックのメニューの並び: 押した印の差分を開く・押した印の変更を戻す（読み取り専用のタブでは選べない）。
/// どちらも押した行と半分を持ち、選んだときに今の帯の印から引き直す
pub(super) fn menu_entries(row: usize, half: RowHalf, read_only: bool) -> Vec<Entry> {
    vec![
        Entry::Item {
            label: t("Open Diff Here"),
            action: Box::new(OpenDiffHere { row, half }),
            look: Look::Plain,
        },
        Entry::Item {
            label: t("Revert This Change"),
            action: Box::new(RevertChangeHere { row, half }),
            look: Look::disabled_if(read_only),
        },
    ]
}

/// 変更箇所の印の状態（タブ 1 つに 1 つ）
pub(super) struct ChangeMarksView {
    machine: ChangeMarks,
    /// 帯を置き、今のテキストを読むエディタコンポーネント
    editor: Entity<EditorState>,
    /// 比べる相手を読む外界
    host: Arc<dyn Host>,
    strip: Strip,
    /// 比べる相手の写し（LF にそろえた UTF-8）。状態機械が「読めた」の間だけ持つ
    base: Option<Arc<str>>,
    /// 比べる相手を読んでいる途中（捨てると止まる。git も止まる）
    reading: Option<Task<()>>,
    /// 待ってから計算する途中（捨てると止まる）
    computing: Option<Task<()>>,
    /// 最後に見た、マークを出しているか（出していないわけが変わったときだけログに書く）。まだ 1 度も起きたことを
    /// 渡していなければ `None`。状態機械は設定を切った形で始まり、最初に置いたときに設定が入るので、作ったときの
    /// 形と比べると、タブを開くたびに「まだ」の行を書いてしまうため
    display: Option<ChangeMarksDisplay>,
    /// 最後に見た印の色（配色のグローバルが触られても、印の色が変わっていなければ出し直さない）
    palette: Palette,
    /// 帯の印の始まりの行の覚え（`]c` `[c` とパレットの「次の変更」の行き先。`None` = 古い）。状態機械に起きたことが
    /// 来るたびに捨て（打った・計算が済んだ・印を消した・帯を放した）、要るときに [`Self::refresh_starts`] で作る
    /// （打つたびに印の数だけ行を引かないため）
    starts: Option<Vec<usize>>,
    /// 最後に出した印のまとまり（帯の印と同じ順。印を消す・帯を放すと空にする）。戻すときの相手の行を引く。
    /// 写し（`base`）といつも同じ相手のもの（相手を替えるときは、印を消すか帯を放すのを通る）
    shown: Vec<ChangeHunk>,
}

impl ChangeMarksView {
    pub(super) fn new(
        editor: &Entity<EditorState>,
        host: &Arc<dyn Host>,
        location: &Location,
        text_len: usize,
        cx: &App,
    ) -> Self {
        let file = match location {
            Location::Untitled => FileKind::Untitled,
            Location::File(_) => FileKind::File,
        };
        let machine = ChangeMarks::new(file, text_len);
        Self {
            display: None,
            machine,
            editor: editor.clone(),
            host: host.clone(),
            strip: Strip::Released,
            base: None,
            reading: None,
            computing: None,
            palette: Palette::current(cx),
            starts: None,
            shown: Vec::new(),
        }
    }

    /// 帯の印の始まりの行の覚えが古ければ、帯の印の今の範囲（エディタコンポーネントが編集に追従させたもの）から
    /// 作り直す（帯がなければ空）
    pub(super) fn refresh_starts(&mut self, cx: &App) {
        if self.starts.is_some() {
            return;
        }
        let starts = match &self.strip {
            Strip::Reserved { gutter, .. } => change_starts(
                &RopeText(self.editor.read(cx).text()),
                &gutter.get_ranges(cx),
            ),
            Strip::Released => Vec::new(),
        };
        self.starts = Some(starts);
    }

    /// 帯の印の始まりの行（0 始まり・昇順。[`Self::refresh_starts`] のあとで読む。覚えがなければ空）
    pub(super) fn starts(&self) -> &[usize] {
        self.starts.as_deref().unwrap_or_default()
    }

    /// `at`（ウインドウの座標）が帯の印の上なら、その印（帯がない・印のない行・帯の外・比べる相手が決まる前なら
    /// `None`）。
    ///
    /// 帯は、エディタコンポーネントの印の列（行番号の列は含まない）の、行の上（行の間の空きの行は含まない）。押した
    /// 行に、編集に追従させた今の印で当たるものを探す。消した所の印は境目にあるので、行の上半分なら上の境目、下半分
    /// なら下の境目の印に当たる
    pub(super) fn pressed(&self, at: Point<Pixels>, cx: &App) -> Option<MarkPress> {
        let state = self.editor.read(cx);
        let hit = state.hit_test(at)?;
        let on_strip = matches!(
            hit.area,
            InputHitArea::Gutter {
                column: Some(GutterColumn::Decorations),
                ..
            }
        );
        let row = hit.row.filter(|_| on_strip && !hit.spacer)?;
        let half = if at.y < state.row_bounds(row)?.center().y {
            RowHalf::Upper
        } else {
            RowHalf::Lower
        };
        self.press_on(row, half, cx)
    }

    /// 帯の `row` 行目（0 始まり）の `half` を押したときに当たる印（[`Self::pressed`]。右クリックのメニューで
    /// 選んだときにも、今の帯の印から引き直す）
    pub(super) fn press_on(&self, row: usize, half: RowHalf, cx: &App) -> Option<MarkPress> {
        let Strip::Reserved { gutter, .. } = &self.strip else {
            return None;
        };
        let text = RopeText(self.editor.read(cx).text());
        let ranges = gutter.get_ranges(cx);
        let index = mark_at_row(&text, &ranges, row, half)?;
        Some(MarkPress {
            row,
            half,
            source: self.machine.base_source()?,
            line: anchor_line(&text, &ranges[index]),
        })
    }

    /// `target` の印の変更を、比べる相手の中身に戻す置き換え（帯がない・当たる印がない・相手の写しがないなら `None`）。
    ///
    /// 戻す所は帯の印の今の範囲（編集に追従させたもの）、中身はその印を計算したときの相手の行。帯の印の数が最後に
    /// 出したまとまりと食い違えば（上流が印を捨てた）、どの印か決められないので戻さない
    pub(super) fn restoration(&self, target: MarkTarget, cx: &App) -> Option<Restoration> {
        let Strip::Reserved { gutter, .. } = &self.strip else {
            return None;
        };
        let base = self.base.as_deref()?;
        let ranges = gutter.get_ranges(cx);
        if ranges.len() != self.shown.len() {
            log::warn!(
                "change_marks.revert_refused reason=out_of_step marks={} hunks={}",
                ranges.len(),
                self.shown.len()
            );
            return None;
        }
        let text = RopeText(self.editor.read(cx).text());
        let index = match target {
            MarkTarget::CursorLine(line) => mark_on_line(&text, &ranges, line),
            MarkTarget::Pressed { row, half } => mark_at_row(&text, &ranges, row, half),
        }?;
        Some(zz_core::app::change_marks::restoration(
            base,
            &self.shown[index].base,
            &text,
            &ranges[index],
        ))
    }

    /// 配色のグローバルが触られた（テーマを選んだ・OS の外観が変わった・設定を読み直した・タブを開いた）。
    /// 印の色が前に見たものと変わったときだけ、出している印を出し直す（タブが多いとき、配色が同じなのに全部の
    /// タブが計算し直さないように）
    pub(super) fn sync_colors(&mut self, document: &Document, cx: &mut Context<DocumentView>) {
        let palette = Palette::current(cx);
        if palette == std::mem::replace(&mut self.palette, palette) {
            return;
        }
        self.send(ChangeMarksEvent::Restyled, document, cx);
    }

    /// 設定と本文の種類を合わせる（前と同じなら何もしない。付帯情報に起きたことのたびに呼ぶ）
    pub(super) fn place(
        &mut self,
        on: bool,
        body: &Body,
        document: &Document,
        cx: &mut Context<DocumentView>,
    ) {
        let body = match body {
            Body::Text => ChangeMarksBodyKind::Text,
            Body::Table { .. } | Body::Preview(_) => ChangeMarksBodyKind::Covered,
            Body::DiffListing(_) => ChangeMarksBodyKind::Listing,
        };
        let setting = Setting::from(on);
        if (setting, body) == self.machine.placement() {
            return;
        }
        self.send(ChangeMarksEvent::Placed { setting, body }, document, cx);
    }

    /// 状態機械に起きたことを渡し、返った依頼を当てる（`document` は比べる相手の場所と、保存していない変更が
    /// あるかを読む）
    pub(super) fn send(
        &mut self,
        event: ChangeMarksEvent,
        document: &Document,
        cx: &mut Context<DocumentView>,
    ) {
        self.send_with(event, None, document, cx);
    }

    /// [`Self::send`] と同じ。`read` は読めた比べる相手で、状態機械が受け取って「読めた」になったときだけ持つ
    fn send_with(
        &mut self,
        event: ChangeMarksEvent,
        read: Option<Arc<str>>,
        document: &Document,
        cx: &mut Context<DocumentView>,
    ) {
        // 起きたことが来たら、帯の印の範囲が変わったかもしれない（テキストが変わって追従した・印を出し直した・消した・
        // 帯を放した）ので、始まりの行の覚えは古い
        self.starts = None;
        // 打つたびに来るもの（テキストが変わった）と、印の一覧を載せて長くなるもの（計算が済んだ）は trace だけ
        let quiet = matches!(
            event,
            ChangeMarksEvent::TextChanged { .. } | ChangeMarksEvent::Computed { .. }
        );
        let level = if quiet {
            log::Level::Trace
        } else {
            log::Level::Debug
        };
        let shown = crate::logger::shape_at(level, &event);
        let held = self.machine.holds_base();
        let effects = self.machine.handle(event);
        match shown {
            Some(event) if quiet => log::trace!(
                "change_marks.handled {event} -> {}",
                crate::logger::shape(&effects)
            ),
            Some(event) => log::debug!(
                "change_marks.handled {event} -> {}",
                crate::logger::shape(&effects)
            ),
            None => {}
        }
        if !held && self.machine.holds_base() {
            self.base = read;
        }
        for effect in effects {
            match effect {
                ChangeMarksEffect::ReserveStrip => {
                    self.strip = self.editor.update(cx, |state, cx| Strip::Reserved {
                        gutter: state.create_gutter_decorations_collection(Vec::new(), cx),
                        ruler: state.create_overview_ruler_decorations_collection(Vec::new(), cx),
                    });
                }
                ChangeMarksEffect::ReleaseStrip => {
                    if let Strip::Reserved { gutter, ruler } =
                        std::mem::replace(&mut self.strip, Strip::Released)
                    {
                        // 放さないと、collection を捨てても帯と印が残る
                        gutter.dispose(cx);
                        ruler.dispose(cx);
                    }
                    self.forget();
                }
                ChangeMarksEffect::Clear => {
                    if let Strip::Reserved { gutter, ruler } = &self.strip {
                        gutter.clear(cx);
                        ruler.clear(cx);
                    }
                    self.forget();
                }
                ChangeMarksEffect::ReadBase { source, ticket } => {
                    self.read_base(source, ticket, document, cx);
                }
                ChangeMarksEffect::Compute { generation, wait } => {
                    self.compute(generation, wait, cx);
                }
                ChangeMarksEffect::Show(hunks) => self.show(hunks, cx),
            }
        }
        // 写しは、状態機械が「読めた」の間だけ持つ。持つのは読めた中身を受け取ったとき、放すのは `Clear` と
        // `ReleaseStrip` で、状態機械は「読めた」から出るとき必ずどちらかを頼む。食い違えば、相手を読めたのに計算しないか、
        // 古い相手の写しを持ち続ける（テストでは手順ごとにも確かめる）
        debug_assert_eq!(
            self.base.is_some(),
            self.machine.holds_base(),
            "{:?}",
            self.machine.display()
        );
        let display = self.machine.display();
        if let Some(seen) = self.display.replace(display)
            && seen != display
            && let ChangeMarksDisplay::Withheld(reason) = display
        {
            log::debug!("change_marks.withheld reason={}", withheld_name(reason));
        }
    }

    /// 写しと、出した印のまとまりと、途中の読み・計算を捨てる
    fn forget(&mut self) {
        self.base = None;
        self.shown.clear();
        self.reading = None;
        self.computing = None;
    }

    /// 比べる相手を裏で読み、済んだら状態機械に返す（前の読みは捨てる）
    fn read_base(
        &mut self,
        source: BaseSource,
        ticket: u64,
        document: &Document,
        cx: &mut Context<DocumentView>,
    ) {
        let reading = match (source, document.path()) {
            (_, None) => BaseReading::NoFile,
            (BaseSource::Head, Some(path)) => BaseReading::Head(self.host.git_head_contents(path)),
            (BaseSource::Saved, Some(_)) if document.changes() == Changes::Saved => {
                BaseReading::Copy(self.editor.read(cx).text().clone())
            }
            (BaseSource::Saved, Some(path)) => BaseReading::Disk(path.to_path_buf()),
        };
        let host = self.host.clone();
        // 比べる相手は同じファイルの別の版なので、タブの文字コードで読む（読めなければ判別する。文字コードを指定して
        // 開き直したタブで、判別し直して読み違えないため）
        let encoding = document.encoding();
        self.reading = Some(cx.spawn(async move |view, cx| {
            let background = cx.background_executor().clone();
            let read = match reading {
                BaseReading::Head(head) => match head.await {
                    // 文字コードの判定と写しは中身の長さに比例するので、画面のスレッドでしない
                    Ok(bytes) => {
                        background
                            .spawn(async move {
                                zz_core::encoding::decode_like(&bytes, encoding)
                                    .map(|file| Arc::<str>::from(file.text.into_inner()))
                                    .map_err(|_| Unreadable::Encoding)
                            })
                            .await
                    }
                    Err(_) => Err(Unreadable::Git),
                },
                BaseReading::Copy(rope) => Ok(background
                    .spawn(async move { Arc::<str>::from(crate::rope_text::whole(&rope)) })
                    .await),
                BaseReading::Disk(path) => {
                    background
                        .spawn(async move {
                            host.load_file_like(&path, encoding)
                                .map(|file| Arc::<str>::from(file.text.into_inner()))
                                .map_err(Unreadable::from)
                        })
                        .await
                }
                BaseReading::NoFile => Err(Unreadable::NoFile),
            };
            let _ = view.update(cx, |this, cx| {
                this.change_marks
                    .base_read(source, ticket, read, &this.document, cx);
            });
        }));
    }

    /// 頼んだ読みが済んだ（読めた中身は、状態機械が受け取ったときだけ持つ）
    fn base_read(
        &mut self,
        source: BaseSource,
        ticket: u64,
        read: Result<Arc<str>, Unreadable>,
        document: &Document,
        cx: &mut Context<DocumentView>,
    ) {
        let source_name = match source {
            BaseSource::Head => "head",
            BaseSource::Saved => "saved",
        };
        match read {
            Ok(text) => {
                log::debug!(
                    "change_marks.base_read source={source_name} bytes={}",
                    text.len()
                );
                let outcome = BaseOutcome::Read { len: text.len() };
                let event = ChangeMarksEvent::BaseRead { ticket, outcome };
                self.send_with(event, Some(text), document, cx);
            }
            Err(reason) => {
                log::warn!(
                    "change_marks.base_unreadable source={source_name} reason={}",
                    reason.name()
                );
                let outcome = BaseOutcome::Failed;
                self.send(ChangeMarksEvent::BaseRead { ticket, outcome }, document, cx);
            }
        }
    }

    /// `wait` だけ待ってから、比べる相手と今のテキストを裏で比べ、済んだら状態機械に返す（前の計算は捨てる）
    fn compute(&mut self, generation: u64, wait: Duration, cx: &mut Context<DocumentView>) {
        self.computing = Some(cx.spawn(async move |view, cx| {
            if !wait.is_zero() {
                cx.background_executor().timer(wait).await;
            }
            // 待っている間に打てば、この計算は捨てられている。待ち終えた時のテキストと写しで比べる
            let Ok(Some((base, rope))) = view.update(cx, |this, cx| {
                let marks = &this.change_marks;
                let rope = marks.editor.read(cx).text().clone();
                marks.base.clone().map(|base| (base, rope))
            }) else {
                return;
            };
            let (marked, elapsed) = cx
                .background_executor()
                .spawn(async move {
                    let _span = crate::instrument::span("change_marks.compute");
                    let started = Instant::now();
                    let text = crate::rope_text::whole(&rope);
                    let marked = marks(&base, &text);
                    (marked, started.elapsed())
                })
                .await;
            let _ = view.update(cx, |this, cx| {
                log::debug!(
                    "change_marks.computed marks={} ms={}",
                    marked.hunks.len(),
                    elapsed.as_millis()
                );
                let event = ChangeMarksEvent::Computed { generation, marked };
                this.change_marks.send(event, &this.document, cx);
            });
        }));
    }

    /// 左右の帯の印をこれにする（行を今のテキストのバイトの範囲に直す。色は今のテーマから。右の帯はレーン `Left`）。
    /// まとまりは、戻すときのために覚える
    fn show(&mut self, hunks: Vec<ChangeHunk>, cx: &mut Context<DocumentView>) {
        let Strip::Reserved { gutter, ruler } = &self.strip else {
            return;
        };
        // 帯を放していた間・何も出していない間に配色が変わっていても、今の配色で出す
        let palette = Palette::current(cx);
        self.palette = palette;
        let (in_gutter, on_ruler): (Vec<_>, Vec<_>) = {
            let text = RopeText(self.editor.read(cx).text());
            hunks
                .iter()
                .map(|ChangeHunk { mark, .. }| {
                    let (range, color) = (mark.bytes(&text), palette.of(mark));
                    (
                        GutterDecoration::new(range.clone()).with_color(color),
                        // 色を渡さないと本文の文字の色になる
                        OverviewRulerDecoration::new(range)
                            .with_lane(OverviewRulerLane::Left)
                            .with_color(color),
                    )
                })
                .unzip()
        };
        gutter.set(in_gutter, cx);
        ruler.set(on_ruler, cx);
        self.shown = hunks;
    }

    /// 帯の場所を取っているか（長さの印が、上に出し直すかを決めるのにも読む）
    pub(super) fn has_strip(&self) -> bool {
        matches!(self.strip, Strip::Reserved { .. })
    }

    /// 左の帯の印の範囲（エディタコンポーネントが編集に追従させた今の範囲。帯がなければ空。テストで確かめる）
    #[cfg(test)]
    pub(super) fn ranges(&self, cx: &App) -> Vec<std::ops::Range<usize>> {
        match &self.strip {
            Strip::Reserved { gutter, .. } => gutter.get_ranges(cx),
            Strip::Released => Vec::new(),
        }
    }

    /// 帯の `row` 行目（0 始まり）の上半分の点（ウインドウの座標）。本文の左端から 1 px ずつ右へ、エディタコンポーネント
    /// が印の列と答える所を探す（帯がない・その行が見えていなければ `None`。テストで押す）
    #[cfg(test)]
    pub(super) fn strip_point(&self, row: usize, cx: &App) -> Option<Point<Pixels>> {
        if !self.has_strip() {
            return None;
        }
        let state = self.editor.read(cx);
        let y = state.row_bounds(row)?.top() + gpui_kit::px(2.);
        let left = state.input_bounds().left();
        (0..200_u16)
            .map(|dx| gpui_kit::point(left + gpui_kit::px(f32::from(dx)), y))
            .find(|&at| {
                state.hit_test(at).is_some_and(|hit| {
                    matches!(
                        hit.area,
                        InputHitArea::Gutter {
                            column: Some(GutterColumn::Decorations),
                            ..
                        }
                    )
                })
            })
    }

    /// 右の帯（スクロールバーの溝）の印の範囲（左の帯と同じく、編集に追従させた今の範囲。テストで確かめる）
    #[cfg(test)]
    pub(super) fn ruler_ranges(&self, cx: &App) -> Vec<std::ops::Range<usize>> {
        self.ruler().map_or_default(|ruler| ruler.get_ranges(cx))
    }

    /// 右の帯の collection の写し（帯を放したあとも、上流に印が残っていないかを読むため。テストで確かめる）
    #[cfg(test)]
    pub(super) fn ruler(&self) -> Option<OverviewRulerDecorationCollection> {
        match &self.strip {
            Strip::Reserved { ruler, .. } => Some(ruler.clone()),
            Strip::Released => None,
        }
    }

    /// 最後に見た印の色（足した・変えた・消した。テストで確かめる）
    #[cfg(test)]
    pub(super) fn colors(&self) -> [Hsla; 3] {
        let Palette {
            added,
            modified,
            removed,
        } = self.palette;
        [added, modified, removed]
    }

    /// 印を出しているか、出していないわけ（テストで確かめる）
    #[cfg(test)]
    pub(super) fn display(&self) -> ChangeMarksDisplay {
        self.machine.display()
    }

    /// 比べる相手の写しを持っているか、が状態機械の「読めた」と同じか（テストで確かめる）
    #[cfg(test)]
    pub(super) fn holds_base_as_told(&self) -> bool {
        self.base.is_some() == self.machine.holds_base()
    }
}

/// 出していないわけの、ログの `reason=` の値
fn withheld_name(reason: Withheld) -> &'static str {
    match reason {
        Withheld::Disabled => "disabled",
        Withheld::Listing => "listing",
        Withheld::Untitled => "untitled",
        Withheld::NotYet => "not_yet",
        Withheld::Unreadable => "unreadable",
        Withheld::LargeText => "large_text",
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::{hsla, red};
    use zz_core::app::change_marks::{ChangeMark, RowHalf};

    use super::{Palette, menu_entries};
    use crate::actions::{OpenDiffHere, RevertChangeHere};
    use crate::menu_parts::tests::shown_actions;
    use crate::menu_parts::{Entry, Look};

    /// 印の右クリックのメニューは、差分を開く・戻すの 2 つで、どちらも押した行と半分を持つ。読み取り専用のタブでは
    /// 戻すだけを選べない
    #[test]
    fn the_mark_menu_carries_the_pressed_place() {
        let entries = menu_entries(4, RowHalf::Lower, false);
        assert_eq!(
            shown_actions(&entries),
            ["zz::OpenDiffHere", "zz::RevertChangeHere"]
        );
        let opens = |entry: &Entry| match entry {
            Entry::Item { action, .. } => action.as_any().downcast_ref::<OpenDiffHere>().cloned(),
            _ => None,
        };
        let reverts = |entry: &Entry| match entry {
            Entry::Item { action, .. } => {
                action.as_any().downcast_ref::<RevertChangeHere>().cloned()
            }
            _ => None,
        };
        assert_eq!(
            entries.iter().find_map(opens),
            Some(OpenDiffHere {
                row: 4,
                half: RowHalf::Lower
            })
        );
        assert_eq!(
            entries.iter().find_map(reverts),
            Some(RevertChangeHere {
                row: 4,
                half: RowHalf::Lower
            })
        );
        let disabled = |read_only| -> Vec<bool> {
            menu_entries(0, RowHalf::Upper, read_only)
                .iter()
                .map(|entry| {
                    matches!(
                        entry,
                        Entry::Item {
                            look: Look::Disabled,
                            ..
                        }
                    )
                })
                .collect()
        };
        assert_eq!(disabled(false), [false, false]);
        assert_eq!(disabled(true), [false, true]);
    }

    /// 印は種類の色で出す
    #[test]
    fn each_kind_of_mark_takes_its_own_color() {
        let palette = Palette {
            added: hsla(0.3, 0.5, 0.5, 1.),
            modified: hsla(0.1, 0.5, 0.5, 1.),
            removed: red(),
        };
        assert_eq!(palette.of(&ChangeMark::Added(0..1)), palette.added);
        assert_eq!(palette.of(&ChangeMark::Modified(0..1)), palette.modified);
        assert_eq!(
            palette.of(&ChangeMark::Removed { before: 0 }),
            palette.removed
        );
    }
}
