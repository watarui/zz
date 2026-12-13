//! ルーラー（スクロールバーの溝）を zz が描く。
//!
//! エディタコンポーネント（`EditorState`）は、スクロールバーを描く所で、毎フレーム zz が渡した関数を呼ぶ
//! （`set_scrollbar_renderer`）。zz はその関数で、溝のマークの層と、上流のスクロールバー（`Scrollbar`）を重ねて返す。
//! つまみ・つまみのドラッグ・溝の空いた所を押したときのスクロール・薄れて消える動き・折り返しなしのときの横の
//! スクロールバーは、上流の `Scrollbar` のまま。つまみはマークの上に描かれる。
//!
//! 溝に描くのは、変更箇所のマーク（左の 3 分の 1）と検索バーの一致（真ん中の 3 分の 1）。出すか出さないかは、
//! 変更箇所のマークの画面（[`RulerChanges`] に渡す）と検索バー（[`RulerView::show_matches`]）が決める。位置の計算と
//! まとめ方は Core（`zz_core::app::ruler`）。ここは、バイトの範囲を表示上の行に直し、覚えておき、要素で描く。
//!
//! - 変更箇所のマークは、描くたびにガターの collection の今の範囲（エディタコンポーネントが編集に追従させたもの）を
//!   読む。行に直し直すのは、範囲・マークの版・表示上の行の形（[`DisplayKey`]）・テキストの版が変わったときだけ
//! - 検索バーの一致は、近い一致をまとめた範囲（Core が数えるときに作る）をマークの元にする。2 万個の一致を 1 つずつ
//!   行に直さないため。行に直し直すのは、一致の版か表示上の行の形が変わったときだけ（テキストの版は見ない。数え直しを
//!   待つ間は、前に数えた範囲のまま描く）
//! - まとめたマークの並びも、マークの元と溝の場所が変わらなければ作り直さない
//! - マークは ID を付けた要素で描く（`ruler-change-<番号>`・`ruler-match-<番号>`。番号は描く順。層の ID は
//!   `ruler`）。マークが 1 つもなければ層を作らない
//!
//! マークを押したのは、スクロールバーの上に重ねた透明な層が、バブリングの段階で受ける。GPUI は、あとに描いた要素
//! から順にバブリングの段階の処理を呼ぶので、上流の `Scrollbar` とエディタより先に受けられる。キャプチャの段階で
//! 止めると、あとに描くメニューの「外を押したら閉じる」（キャプチャの段階）まで止まるので、そうしない。マーク
//! （つまみの外）に当たったときだけ伝播を止め、行き先（Core の `press`。一致はまとめた中の近いものを [`ruler::nearest`]
//! で選び直す）をタブの画面に渡す。当たらなければ、上流の `Scrollbar` がこれまでどおり受ける
//!
//! 上流の `Scrollbar` には、エディタコンポーネントが渡す `EditorScrollbarContext` をそのまま渡す。上流は、この
//! 文脈の中身の高さに上下の余白を含める決まりにしている（ほかのスクロールする場所と同じ物差し）。このため、
//! つまみの長さは、描く関数を渡さないとき（上流の既定。余白を除いた高さで割る）より、最大で余白の分だけ長い。
//! スクロールの範囲は同じなので、つまみを端までドラッグしたときの位置は変わらない。溝の幅・つまみの最短の長さ・
//! つまみの端の空きは、zz が値を決めて渡す（テーマの値は zz から読めず、押した所の判定と同じ値にするため）。
//!
//! 描く関数は、エディタを描いている途中で呼ばれる。このためタブの画面は持たず、エディタへの弱い参照と、この
//! モジュールの中身だけを持つ。依存の末端のモジュールで、`impl DocumentView` を書かない。

use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;

use gpui_kit::base::input::{
    DisplayMap, EditorScrollbarContext, FoldRange, GutterDecorationCollection, Rope, RopeExt as _,
};
use gpui_kit::base::{Scrollbar, ScrollbarHandle as _};
use gpui_kit::component::input::EditorState;
use gpui_kit::{
    AnyElement, App, Entity, Hsla, InteractiveElement as _, IntoElement as _, MouseButton,
    ParentElement as _, Pixels, Point, SharedString, Styled as _, TestSupportExt as _, WeakEntity,
    Window, div, px,
};
use zz_core::app::change_marks::change_start;
use zz_core::app::ruler::{
    self, RulerEntry, RulerGeometry, RulerKind, RulerMark, RulerTarget, THUMB_INSET,
    THUMB_MIN_LENGTH,
};

use crate::rope_text::RopeText;

/// 溝の幅（上流のスクロールバーの溝の既定の幅）。テーマが決めた幅は zz から読めないので、この幅をスクロールバーにも
/// 渡し、マークの位置と押した所の判定と合わせる
const TRACK_WIDTH: f32 = 16.0;

/// マークの層の ID
const LAYER_ID: &str = "ruler";

/// マークを押したときに、行き先を受け取る関数（タブの画面が渡す）
pub(super) type OnPress = Rc<dyn Fn(RulerTarget, &mut Window, &mut App)>;

/// 溝を描くか。表表示とプレビューでは、エディタは下に隠れていて溝は見えないので、マークを描かない
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Visibility {
    Shown,
    Hidden,
}

/// 変更箇所のマークの色（足した・変えた・消した）
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct ChangeColors {
    pub(super) added: Hsla,
    pub(super) modified: Hsla,
    pub(super) removed: Hsla,
}

/// タブ 1 つのルーラー。描く関数をエディタコンポーネントに渡し、マークの出どころと覚えを、描く関数と分け合う
pub(super) struct RulerView {
    shared: Rc<RefCell<Shared>>,
}

/// 変更箇所のマークの出どころを渡す API（変更箇所のマークの画面が持つ。中身は [`RulerView`] と同じ）
pub(super) struct RulerChanges {
    shared: Rc<RefCell<Shared>>,
}

/// 変更箇所のマークの出どころ: ガターの collection（範囲は編集に追従する）と、同じ順のマークの種類
struct Changes {
    gutter: GutterDecorationCollection,
    kinds: Vec<RulerKind>,
    colors: ChangeColors,
    /// 出し直すたびに 1 つ上げる番号
    version: u64,
}

/// 検索バーの一致の出どころ: 数えた一致と、近い一致をまとめた範囲（マークの元）
struct Matches {
    ranges: Vec<Range<usize>>,
    groups: Vec<Range<usize>>,
    /// まとめた範囲ごとの、中に入る一致の番号の範囲（[`ruler::members`]）
    members: Vec<Range<usize>>,
    color: Hsla,
    version: u64,
}

/// 表示上の行の形（これが同じなら、テキストが同じバイトの範囲は同じ表示上の行になる）
#[derive(Debug, Clone, PartialEq)]
struct DisplayKey {
    /// 表示上の行の数
    rows: usize,
    /// 折り返しの幅
    wrap_width: Pixels,
    /// 折りたたんだ範囲
    folds: Vec<FoldRange>,
}

/// 変更箇所のマークを行に直したときの鍵
#[derive(Debug, Clone, PartialEq)]
struct ChangeKey {
    version: u64,
    ranges: Vec<Range<usize>>,
    display: DisplayKey,
    /// テキストの版（編集・折り返し・折りたたみで変わるエディタコンポーネントの番号。ガターの範囲は編集で動くので、
    /// 範囲が同じでも行が変わりうる）
    text: usize,
}

/// 検索バーの一致を行に直したときの鍵
#[derive(Debug, Clone, PartialEq)]
struct MatchKey {
    version: u64,
    display: DisplayKey,
}

/// 描く関数と分け合う中身
struct Shared {
    editor: WeakEntity<EditorState>,
    on_press: OnPress,
    visibility: Visibility,
    changes: Option<Changes>,
    matches: Option<Matches>,
    /// 出どころの版の数え（変更箇所と一致で同じ数えを使う）
    versions: u64,
    /// 変更箇所のマークの元と、行に直したときの鍵（`None` = まだ直していない）
    change_entries: (Option<ChangeKey>, Vec<RulerEntry>),
    /// 検索バーの一致のマークの元と、行に直したときの鍵
    match_entries: (Option<MatchKey>, Vec<RulerEntry>),
    /// マークの元の全部（変更箇所のあとに一致）。どちらかを直し直したら作り直し、`generation` を上げる
    entries: Vec<RulerEntry>,
    generation: u64,
    /// まとめたマークと、まとめたときの鍵（マークの元の `generation` と溝の場所）
    marks: (Option<(u64, RulerGeometry)>, Vec<RulerMark>),
    /// 最後に描いたときの文脈と溝の場所（描く前は `None`）
    painted: Option<Painted>,
}

/// 最後に描いたときの文脈と溝の場所
struct Painted {
    context: EditorScrollbarContext,
    geometry: RulerGeometry,
}

/// 1 フレームに描くマークの層: 溝の左端（エディタの枠の左端から）と、マーク
struct Layer {
    left: f32,
    marks: Vec<Drawn>,
}

/// 1 フレームに描くマーク 1 つ（溝の左上からの位置と、色と ID）
struct Drawn {
    id: SharedString,
    left: f32,
    top: f32,
    width: f32,
    height: f32,
    color: Hsla,
}

impl RulerView {
    /// 描く関数をエディタコンポーネントに渡す。マークを押したら、行き先を `on_press` に渡す
    pub(super) fn new(editor: &Entity<EditorState>, on_press: OnPress, cx: &mut App) -> Self {
        let shared = Rc::new(RefCell::new(Shared {
            editor: editor.downgrade(),
            on_press,
            visibility: Visibility::Shown,
            changes: None,
            matches: None,
            versions: 0,
            change_entries: (None, Vec::new()),
            match_entries: (None, Vec::new()),
            entries: Vec::new(),
            generation: 0,
            marks: (None, Vec::new()),
            painted: None,
        }));
        let drawing = shared.clone();
        editor.update(cx, |state, _| {
            state.set_scrollbar_renderer(Some(Rc::new(move |context, window, cx| {
                render(&drawing, &context, window, cx)
            })));
        });
        Self { shared }
    }

    /// 変更箇所のマークの出どころを渡す API
    pub(super) fn changes(&self) -> RulerChanges {
        RulerChanges {
            shared: self.shared.clone(),
        }
    }

    /// 溝を描くか（本文がテキストか差分の一覧なら描く）
    pub(super) fn set_visibility(&self, visibility: Visibility) {
        self.shared.borrow_mut().visibility = visibility;
    }

    /// 検索バーの一致のマークを、数えた一致（`ranges`。昇順）と近い一致をまとめた範囲（`groups`）にする（`color` は
    /// 本文の一致の塗りの色）。今と同じなら何もせず false、出し直したら true を返す
    pub(super) fn show_matches(
        &self,
        ranges: &[Range<usize>],
        groups: &[Range<usize>],
        color: Hsla,
    ) -> bool {
        let mut shared = self.shared.borrow_mut();
        if let Some(matches) = &shared.matches
            && matches.color == color
            && matches.groups == groups
            && matches.ranges == ranges
        {
            return false;
        }
        shared.versions += 1;
        shared.matches = Some(Matches {
            ranges: ranges.to_vec(),
            groups: groups.to_vec(),
            members: ruler::members(groups, ranges),
            color,
            version: shared.versions,
        });
        true
    }

    /// 検索バーの一致のマークを消す
    pub(super) fn clear_matches(&self) {
        self.shared.borrow_mut().matches = None;
    }

    /// 最後に描いたときのスクロールバーの置き場所（エディタの枠。テストで確かめる）
    #[cfg(test)]
    pub(super) fn viewport(&self) -> Option<gpui_kit::Bounds<Pixels>> {
        let shared = self.shared.borrow();
        let painted = shared.painted.as_ref()?;
        Some(painted.context.viewport_bounds())
    }

    /// 最後に描いたときの溝の場所と長さ。描く前は `None`（テストで確かめる）
    #[cfg(test)]
    pub(super) fn geometry(&self) -> Option<RulerGeometry> {
        let shared = self.shared.borrow();
        Some(shared.painted.as_ref()?.geometry)
    }

    /// 最後に描いたときのスクロールの位置（0 以下。テストで確かめる）
    #[cfg(test)]
    pub(super) fn scroll_y(&self) -> Option<f64> {
        let shared = self.shared.borrow();
        Some(shared.painted.as_ref()?.context.scroll_y_f64())
    }

    /// 最後に描いたマーク（まとめたあと。描く順）と、マークの元（テストで確かめる）
    #[cfg(test)]
    pub(super) fn marks(&self) -> (Vec<RulerMark>, Vec<RulerEntry>) {
        let shared = self.shared.borrow();
        (shared.marks.1.clone(), shared.entries.clone())
    }

    /// 変更箇所のマークの出どころの、ガターの collection の今の範囲（出していなければ空。テストで確かめる）
    #[cfg(test)]
    pub(super) fn change_ranges(&self, cx: &App) -> Vec<Range<usize>> {
        let shared = self.shared.borrow();
        shared
            .changes
            .as_ref()
            .map_or_else(Vec::new, |changes| changes.gutter.get_ranges(cx))
    }

    /// 変更箇所のマークの出どころの、マークの種類（ガターの collection の範囲と同じ順。テストで確かめる）
    #[cfg(test)]
    pub(super) fn change_kinds(&self) -> Vec<RulerKind> {
        let shared = self.shared.borrow();
        shared
            .changes
            .as_ref()
            .map_or_else(Vec::new, |changes| changes.kinds.clone())
    }

    /// 検索バーの一致のマークの出どころの、近い一致をまとめた範囲（出していなければ `None`。テストで確かめる）
    #[cfg(test)]
    pub(super) fn match_groups(&self) -> Option<Vec<Range<usize>>> {
        Some(self.shared.borrow().matches.as_ref()?.groups.clone())
    }

    /// 検索バーの一致のマークの色（出していなければ `None`。テストで確かめる）
    #[cfg(test)]
    pub(super) fn match_color(&self) -> Option<Hsla> {
        Some(self.shared.borrow().matches.as_ref()?.color)
    }
}

impl RulerChanges {
    /// 変更箇所のマークを、ガターの collection の範囲と同じ順の種類（`kinds`）にする
    pub(super) fn show(
        &self,
        gutter: &GutterDecorationCollection,
        kinds: Vec<RulerKind>,
        colors: ChangeColors,
    ) {
        let mut shared = self.shared.borrow_mut();
        shared.versions += 1;
        shared.changes = Some(Changes {
            gutter: gutter.clone(),
            kinds,
            colors,
            version: shared.versions,
        });
    }

    /// 変更箇所のマークを消す
    pub(super) fn clear(&self) {
        self.shared.borrow_mut().changes = None;
    }
}

impl Shared {
    /// このフレームの溝の場所を覚え、マークの元を（変わっていれば）行に直し直し、描くマークの層を返す（マークが
    /// なければ `None`）
    fn prepare(&mut self, context: &EditorScrollbarContext, cx: &App) -> Option<Layer> {
        let editor = self.editor.upgrade()?;
        let state = editor.read(cx);
        // 行の高さは、エディタコンポーネントが 1 度配置するまで決まらない
        let line_height = state.line_height()?;
        let geometry = geometry(context, f64::from(f32::from(line_height)));
        self.painted = Some(Painted {
            context: context.clone(),
            geometry,
        });
        if self.visibility == Visibility::Hidden {
            return None;
        }
        if self.changes.is_none() && self.matches.is_none() {
            self.forget();
            return None;
        }
        let (text, display_map) = (state.text(), state.display_map());
        let display = DisplayKey {
            rows: display_map.display_row_count(),
            wrap_width: context.scroll_viewport_size().width,
            folds: display_map.folded_ranges().to_vec(),
        };
        let changed = self.convert_changes(text, display_map, &display, cx)
            | self.convert_matches(text, display_map, display);
        if changed {
            self.entries = self
                .change_entries
                .1
                .iter()
                .chain(&self.match_entries.1)
                .cloned()
                .collect();
            self.generation += 1;
        }
        let key = (self.generation, geometry);
        if self.marks.0 != Some(key) {
            let _span = crate::instrument::span("ruler.layout");
            self.marks = (Some(key), ruler::layout(&self.entries, &geometry));
        }
        let marks = self.drawn(&geometry);
        #[expect(
            clippy::cast_possible_truncation,
            reason = "溝の位置は、ウインドウの大きさほどの数"
        )]
        let left = (geometry.left - f64::from(f32::from(context.viewport_bounds().left()))) as f32;
        (!marks.is_empty()).then_some(Layer { left, marks })
    }

    /// 溝の `position`（ウインドウの座標）を押したときの行き先（上流のスクロールバーへ通すなら `None`）。最後に描いた
    /// マークと溝の場所で決める
    fn target_at(&self, position: Point<Pixels>, cx: &App) -> Option<RulerTarget> {
        let painted = self.painted.as_ref()?;
        let geometry = painted.geometry;
        let (x, y) = (
            f64::from(f32::from(position.x)),
            f64::from(f32::from(position.y)),
        );
        let thumb = ruler::thumb_span(&geometry, painted.context.scroll_y_f64());
        match ruler::press(&self.marks.1, &self.entries, &geometry, x, y, thumb)? {
            RulerTarget::Match { index } => Some(RulerTarget::Match {
                index: self
                    .nearest_match(index, geometry.row_at(y), cx)
                    .unwrap_or(index),
            }),
            target @ RulerTarget::Change { .. } => Some(target),
        }
    }

    /// まとめた一致のマークの元（頭の一致の番号が `first`）の中の一致のうち、表示上の行 `row` にいちばん近いもの
    fn nearest_match(&self, first: usize, row: f64, cx: &App) -> Option<usize> {
        let matches = self.matches.as_ref()?;
        let group = matches
            .members
            .partition_point(|members| members.start < first);
        let candidates = matches.members.get(group)?.clone();
        let editor = self.editor.upgrade()?;
        let state = editor.read(cx);
        let (text, display_map) = (state.text(), state.display_map());
        // 数え直しを待つ間に短くなったテキストでも、行の順が崩れないよう、終わりの後ろはテキストの終わりにそろえる
        let end = text.len();
        ruler::nearest(candidates, row, |index| {
            let found = matches.ranges.get(index).cloned().unwrap_or(end..end);
            display_rows(
                text,
                display_map,
                &(found.start.min(end)..found.end.min(end)),
            )
        })
    }

    /// 行に直したマークの元とまとめたマークを捨てる（出どころがなくなったとき。古いマークを残さない）
    fn forget(&mut self) {
        if self.entries.is_empty() && self.marks.1.is_empty() {
            return;
        }
        self.change_entries = (None, Vec::new());
        self.match_entries = (None, Vec::new());
        self.entries = Vec::new();
        self.marks = (None, Vec::new());
        self.generation += 1;
    }

    /// 変更箇所のマークの元を、鍵が変わっていれば行に直し直す。直し直したら true
    fn convert_changes(
        &mut self,
        text: &Rope,
        display_map: &DisplayMap,
        display: &DisplayKey,
        cx: &App,
    ) -> bool {
        let Some(changes) = &self.changes else {
            let had = self.change_entries.0.is_some();
            self.change_entries = (None, Vec::new());
            return had;
        };
        let key = ChangeKey {
            version: changes.version,
            ranges: changes.gutter.get_ranges(cx),
            display: display.clone(),
            text: display_map.version(),
        };
        if self.change_entries.0.as_ref() == Some(&key) {
            return false;
        }
        let _span = crate::instrument::span("ruler.rows");
        // 範囲と種類の数が違う（上流が範囲を捨てた）ときは、どの範囲がどの種類か分からないので描かない
        let entries = if key.ranges.len() == changes.kinds.len() {
            key.ranges
                .iter()
                .zip(&changes.kinds)
                .filter(|(range, _)| range.end <= text.len())
                .filter_map(|(range, &kind)| {
                    Some(RulerEntry {
                        kind,
                        rows: display_rows(text, display_map, range),
                        goal: change_start(&RopeText(text), range)?,
                    })
                })
                .collect()
        } else {
            Vec::new()
        };
        self.change_entries = (Some(key), entries);
        true
    }

    /// 検索バーの一致のマークの元を、鍵が変わっていれば行に直し直す。直し直したら true
    fn convert_matches(
        &mut self,
        text: &Rope,
        display_map: &DisplayMap,
        display: DisplayKey,
    ) -> bool {
        let Some(matches) = &self.matches else {
            let had = self.match_entries.0.is_some();
            self.match_entries = (None, Vec::new());
            return had;
        };
        let key = MatchKey {
            version: matches.version,
            display,
        };
        if self.match_entries.0.as_ref() == Some(&key) {
            return false;
        }
        let _span = crate::instrument::span("ruler.rows");
        // 数え直しを待つ間に短くなったテキストの、終わりより後ろの範囲は描かない
        let entries = matches
            .groups
            .iter()
            .zip(&matches.members)
            .filter(|(group, _)| group.end <= text.len())
            .map(|(group, members)| RulerEntry {
                kind: RulerKind::Match,
                rows: display_rows(text, display_map, group),
                goal: members.start,
            })
            .collect();
        self.match_entries = (Some(key), entries);
        true
    }

    /// まとめたマークを、溝の左上からの位置と色にする
    fn drawn(&self, geometry: &RulerGeometry) -> Vec<Drawn> {
        let (mut changes, mut matches) = (0_usize, 0_usize);
        self.marks
            .1
            .iter()
            .filter_map(|mark| {
                let (color, id) = match mark.kind {
                    RulerKind::Match => {
                        let id = format!("ruler-match-{matches}");
                        matches += 1;
                        (self.matches.as_ref()?.color, id)
                    }
                    kind => {
                        let id = format!("ruler-change-{changes}");
                        changes += 1;
                        let colors = self.changes.as_ref()?.colors;
                        let color = match kind {
                            RulerKind::Added => colors.added,
                            RulerKind::Modified => colors.modified,
                            RulerKind::Removed | RulerKind::Match => colors.removed,
                        };
                        (color, id)
                    }
                };
                #[expect(
                    clippy::cast_possible_truncation,
                    reason = "溝の中の位置は、ウインドウの大きさほどの数"
                )]
                Some(Drawn {
                    id: id.into(),
                    left: (mark.left - geometry.left) as f32,
                    top: (mark.top - geometry.top) as f32,
                    width: mark.width as f32,
                    height: (mark.bottom - mark.top) as f32,
                    color,
                })
            })
            .collect()
    }
}

/// 文脈から、溝の場所と、行を高さに写すための長さを作る。溝はスクロールバーの置き場所（エディタの枠）の右端
/// （スクロールバーが左なら左端）に沿う。上の余白は、上と下に同じ余白があるとして「(枠の高さ − 余白を除いた高さ) ÷ 2」
fn geometry(context: &EditorScrollbarContext, line_height: f64) -> RulerGeometry {
    let viewport = context.viewport_bounds();
    let height = f64::from(f32::from(viewport.size.height));
    let inner = f64::from(f32::from(context.scroll_viewport_size().height));
    let width = f64::from(TRACK_WIDTH);
    let left = if context.placement().is_left() {
        f64::from(f32::from(viewport.left()))
    } else {
        f64::from(f32::from(viewport.right())) - width
    };
    RulerGeometry {
        left,
        top: f64::from(f32::from(viewport.top())),
        width,
        height,
        padding_top: (height - inner) / 2.0,
        line_height,
        content_height: context.content_height_f64(),
    }
}

/// バイトの範囲を、表示上の行の範囲に直す（エディタコンポーネントが overview ruler に描いていたのと同じ規則）。
///
/// 空でない範囲は、始まりの行の最初の表示上の行から、終わりの行の最後の表示上の行まで（範囲が行の頭で終われば、
/// その行は含めない）。空の範囲は境目: 行の頭ならその行の上、ほか（改行で終わらないテキストの終わり）はその行の下
fn display_rows(text: &Rope, display_map: &DisplayMap, range: &Range<usize>) -> Range<usize> {
    let start_line = text.offset_to_point(range.start).row;
    let start = display_map.buffer_line_to_display_row(start_line);
    if range.is_empty() && !display_map.is_buffer_line_hidden(start_line) {
        let rows = display_map
            .buffer_line_to_display_row_range(start_line)
            .unwrap_or_default();
        let row = if text.line_start_offset(start_line) == range.start {
            rows.start
        } else {
            rows.end
        };
        return row..row;
    }
    let mut end_line = text.offset_to_point(range.end).row;
    if end_line > start_line && text.line_start_offset(end_line) == range.end {
        end_line -= 1;
    }
    let end = display_map
        .buffer_line_to_display_row_range(end_line)
        .map_or_else(
            || display_map.buffer_line_to_display_row(end_line) + 1,
            |rows| rows.end,
        );
    start..end.max(start + 1)
}

/// スクロールバーの代わりに描く要素: マークの層（あれば）と、上流のスクロールバー（折り返しありは縦だけ、なしは
/// 縦と横。上流の既定と同じ）
fn render(
    shared: &Rc<RefCell<Shared>>,
    context: &EditorScrollbarContext,
    _: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let _span = crate::instrument::span("ruler.render");
    let layer = shared.borrow_mut().prepare(context, cx);
    // 押したのを受ける層（マークがあるときだけ。スクロールバーの上に重ねる）
    let presses = layer.as_ref().map(|layer| {
        let shared = shared.clone();
        div()
            .absolute()
            .top_0()
            .left(px(layer.left))
            .w(px(TRACK_WIDTH))
            .h_full()
            .on_mouse_down(MouseButton::Left, move |event, window, cx| {
                press(&shared, event.position, window, cx);
            })
    });
    let layer = layer.map(|Layer { left, marks }| {
        div()
            .id(LAYER_ID)
            .absolute()
            .top_0()
            .left(px(left))
            .w(px(TRACK_WIDTH))
            .h_full()
            .children(marks.into_iter().map(|mark| {
                div()
                    .id(mark.id)
                    .absolute()
                    .left(px(mark.left))
                    .top(px(mark.top))
                    .w(px(mark.width))
                    .h(px(mark.height))
                    .bg(mark.color)
                    .test_support()
            }))
            .test_support()
    });
    let scrollbar = Scrollbar::new(context)
        .axis(context.axis())
        .placement(context.placement())
        .styles(|styles| {
            styles
                .track(|track| track.width(px(TRACK_WIDTH)))
                .thumb(|thumb| {
                    #[expect(
                        clippy::cast_possible_truncation,
                        reason = "つまみの長さの定数は小さい整数"
                    )]
                    thumb
                        .min_length(px(THUMB_MIN_LENGTH as f32))
                        .inset(px(THUMB_INSET as f32))
                })
        });
    div()
        .size_full()
        .children(layer)
        .child(scrollbar)
        .children(presses)
        .into_any_element()
}

/// 溝の `position` を左ボタンで押した（何回目のクリックでも）: マークに当たったら伝播を止め、行き先をタブの画面に
/// 渡す。当たらなければ何もしない（上流のスクロールバーが受ける）
fn press(shared: &Rc<RefCell<Shared>>, position: Point<Pixels>, window: &mut Window, cx: &mut App) {
    // 行き先を渡す前に借りるのをやめる（タブの画面が、行き先を受けてルーラーに触れるため）
    let (target, on_press) = {
        let shared = shared.borrow();
        (shared.target_at(position, cx), shared.on_press.clone())
    };
    let Some(target) = target else {
        return;
    };
    cx.stop_propagation();
    on_press(target, window, cx);
}
