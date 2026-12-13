//! ルーラー（スクロールバーの溝）を zz が描く。
//!
//! エディタコンポーネント（`EditorState`）は、スクロールバーを描く所で、毎フレーム zz が渡した関数を呼ぶ
//! （`set_scrollbar_renderer`）。zz はその関数で、上流のスクロールバー（`Scrollbar`）を自分の要素の中に置いて返す。
//! つまみ・つまみのドラッグ・溝の空いた所を押したときのスクロール・薄れて消える動き・折り返しなしのときの横の
//! スクロールバーは、上流の `Scrollbar` のまま。
//!
//! 上流の `Scrollbar` には、エディタコンポーネントが渡す `EditorScrollbarContext` をそのまま渡す。上流は、この
//! 文脈の中身の高さに上下の余白を含める決まりにしている（ほかのスクロールする場所と同じ物差し）。このため、
//! つまみの長さは、描く関数を渡さないとき（上流の既定。余白を除いた高さで割る）より、最大で余白の分だけ長い。
//! スクロールの範囲は同じなので、つまみを端までドラッグしたときの位置は変わらない。
//!
//! 依存の末端のモジュールで、`impl DocumentView` を書かない。

use std::cell::RefCell;
use std::rc::Rc;

use gpui_kit::base::Scrollbar;
#[cfg(test)]
use gpui_kit::base::ScrollbarHandle as _;
use gpui_kit::base::input::EditorScrollbarContext;
use gpui_kit::component::input::EditorState;
use gpui_kit::{
    AnyElement, App, Entity, IntoElement as _, ParentElement as _, Styled as _, Window, div,
};
#[cfg(test)]
use zz_core::app::ruler::RulerGeometry;

/// 溝の幅（上流のスクロールバーの溝の既定の幅。同梱のテーマはどれも溝の幅を決めていない）
#[cfg(test)]
const TRACK_WIDTH: f64 = 16.0;

/// タブ 1 つのルーラー。描く関数をエディタコンポーネントに渡し、最後に描いたときの文脈を覚える
pub(super) struct RulerView {
    /// 最後に描いたときにエディタコンポーネントから受け取った文脈（描く前は `None`）
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "溝のマークを描くまで、読むのはテストだけ")
    )]
    last: Rc<RefCell<Option<EditorScrollbarContext>>>,
}

impl RulerView {
    /// 描く関数をエディタコンポーネントに渡す
    pub(super) fn new(editor: &Entity<EditorState>, cx: &mut App) -> Self {
        let last = Rc::new(RefCell::new(None));
        let remembered = last.clone();
        editor.update(cx, |state, _| {
            state.set_scrollbar_renderer(Some(Rc::new(move |context, window, cx| {
                let element = render(&context, window, cx);
                *remembered.borrow_mut() = Some(context);
                element
            })));
        });
        Self { last }
    }

    /// 最後に描いたときのスクロールバーの置き場所（エディタの枠。テストで確かめる）
    #[cfg(test)]
    pub(super) fn viewport(&self) -> Option<gpui_kit::Bounds<gpui_kit::Pixels>> {
        self.last
            .borrow()
            .as_ref()
            .map(EditorScrollbarContext::viewport_bounds)
    }

    /// 最後に描いたときの溝の場所と長さ（行の高さは `line_height`）。描く前は `None`（テストで確かめる）
    #[cfg(test)]
    pub(super) fn geometry(&self, line_height: f64) -> Option<RulerGeometry> {
        self.last
            .borrow()
            .as_ref()
            .map(|context| geometry(context, line_height))
    }

    /// 最後に描いたときのスクロールの位置（0 以下。テストで確かめる）
    #[cfg(test)]
    pub(super) fn scroll_y(&self) -> Option<f64> {
        self.last
            .borrow()
            .as_ref()
            .map(EditorScrollbarContext::scroll_y_f64)
    }
}

/// 文脈から、溝の場所と、行を高さに写すための長さを作る。溝はスクロールバーの置き場所（エディタの枠）の右端に
/// 沿う。上の余白は、上と下に同じ余白があるとして「(枠の高さ − 余白を除いた高さ) ÷ 2」
#[cfg(test)]
fn geometry(context: &EditorScrollbarContext, line_height: f64) -> RulerGeometry {
    let viewport = context.viewport_bounds();
    let height = f64::from(f32::from(viewport.size.height));
    let inner = f64::from(f32::from(context.scroll_viewport_size().height));
    RulerGeometry {
        left: f64::from(f32::from(viewport.right())) - TRACK_WIDTH,
        top: f64::from(f32::from(viewport.top())),
        width: TRACK_WIDTH,
        height,
        padding_top: (height - inner) / 2.0,
        line_height,
        content_height: context.content_height_f64(),
    }
}

/// スクロールバーの代わりに描く要素: 上流のスクロールバー。折り返しありは縦だけ、なしは縦と横（上流の既定と同じ）
fn render(context: &EditorScrollbarContext, _: &mut Window, _: &mut App) -> AnyElement {
    let scrollbar = Scrollbar::new(context)
        .axis(context.axis())
        .placement(context.placement());
    div().size_full().child(scrollbar).into_any_element()
}
