//! 子の要素の配置（prepaint）と描画（paint）にかかった時間を測る要素。
//!
//! ウインドウの中身（`workspace.prepaint`・`workspace.paint`）のように、中にスパンを置けない要素を外から測る。配置は
//! 子のものをそのまま返すので、包んでも見た目と並びは変わらない。

use std::panic::Location;
use std::time::Instant;

use gpui_kit::{
    AnyElement, App, Bounds, Element, ElementId, GlobalElementId, InspectorElementId, IntoElement,
    LayoutId, Pixels, Window,
};

/// 子の配置と描画を測る要素（[`timed`] で作る）
pub struct Timed {
    child: AnyElement,
    prepaint: &'static str,
    paint: &'static str,
    /// 描き終えたときに、始まりからの時間も記録する（名前と始まり。[`Timed::since`]）
    whole: Option<(&'static str, Instant)>,
}

/// `child` を包み、配置を `prepaint`、描画を `paint` の名前で記録する
pub fn timed(child: impl IntoElement, prepaint: &'static str, paint: &'static str) -> Timed {
    Timed {
        child: child.into_any_element(),
        prepaint,
        paint,
        whole: None,
    }
}

impl Timed {
    /// 描き終えたときに、`started` からそこまでを `name` で記録する（要素を組み立て始めた時からの 1 フレーム分）
    pub fn since(mut self, name: &'static str, started: Instant) -> Self {
        self.whole = Some((name, started));
        self
    }
}

impl Element for Timed {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        (self.child.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        (): &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let _span = super::span(self.prepaint);
        self.child.prepaint(window, cx);
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        (): &mut Self::RequestLayoutState,
        (): &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        {
            let _span = super::span(self.paint);
            self.child.paint(window, cx);
        }
        if let Some((name, started)) = self.whole {
            super::record(name, started.elapsed());
        }
    }
}
