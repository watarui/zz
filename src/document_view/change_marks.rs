//! 変更箇所の印を、行番号の左の帯に出す（Core の [`ChangeMarks`] が頼むことを当てる解釈器）。
//!
//! 帯はエディタコンポーネントの印の帯（gutter decorations）。印の collection を 1 つでも持つ間は、印がなくても
//! 帯の場所（幅 3 px と、行番号との間の 4 px）を取る。設定が ON なら差分の一覧のほかのタブで帯の場所を取り続け、
//! 印が出たり消えたりしても本文が横に動かないようにする。

use gpui_kit::Context;
use gpui_kit::Entity;
use gpui_kit::base::input::GutterDecorationCollection;
use gpui_kit::component::input::EditorState;
use zz_core::app::change_marks::{
    ChangeMarks, ChangeMarksBodyKind, ChangeMarksEffect, ChangeMarksEvent, FileKind, Setting,
};
use zz_core::app::document::Location;

use super::{Body, DocumentView};

/// 帯の場所を取っているか
enum Strip {
    /// 帯がない（設定が OFF・差分の一覧）
    Released,
    /// 帯の場所を取っている（印は collection の中。空でも場所を取る）
    Reserved(GutterDecorationCollection),
}

/// 変更箇所の印の状態（タブ 1 つに 1 つ）
pub(super) struct ChangeMarksView {
    machine: ChangeMarks,
    /// 帯を置くエディタコンポーネント
    editor: Entity<EditorState>,
    strip: Strip,
}

impl ChangeMarksView {
    pub(super) fn new(editor: &Entity<EditorState>, location: &Location, text_len: usize) -> Self {
        let file = match location {
            Location::Untitled => FileKind::Untitled,
            Location::File(_) => FileKind::File,
        };
        Self {
            machine: ChangeMarks::new(file, text_len),
            editor: editor.clone(),
            strip: Strip::Released,
        }
    }

    /// 設定と本文の種類を合わせる（前と同じなら何もしない。付帯情報に起きたことのたびに呼ぶ）
    pub(super) fn place(&mut self, on: bool, body: &Body, cx: &mut Context<DocumentView>) {
        let body = match body {
            Body::Text => ChangeMarksBodyKind::Text,
            Body::Table { .. } | Body::Preview(_) => ChangeMarksBodyKind::Covered,
            Body::DiffListing(_) => ChangeMarksBodyKind::Listing,
        };
        let setting = Setting::from(on);
        if (setting, body) == self.machine.placement() {
            return;
        }
        self.send(ChangeMarksEvent::Placed { setting, body }, cx);
    }

    /// 状態機械に起きたことを渡し、返った依頼を当てる
    fn send(&mut self, event: ChangeMarksEvent, cx: &mut Context<DocumentView>) {
        for effect in self.machine.handle(event) {
            match effect {
                ChangeMarksEffect::ReserveStrip => {
                    let strip = self.editor.update(cx, |state, cx| {
                        state.create_gutter_decorations_collection(Vec::new(), cx)
                    });
                    self.strip = Strip::Reserved(strip);
                }
                ChangeMarksEffect::ReleaseStrip => {
                    if let Strip::Reserved(strip) =
                        std::mem::replace(&mut self.strip, Strip::Released)
                    {
                        // 放さないと、collection を捨てても帯が残る
                        strip.dispose(cx);
                    }
                }
                // 比べる相手を読む道は、まだつないでいない（git の情報を渡さないので、状態機械は読みも計算も頼まない）
                ChangeMarksEffect::ReadBase { .. }
                | ChangeMarksEffect::Compute { .. }
                | ChangeMarksEffect::Show(_)
                | ChangeMarksEffect::Clear => {}
            }
        }
    }

    /// 帯の場所を取っているか（テストで確かめる）
    #[cfg(test)]
    pub(super) fn has_strip(&self) -> bool {
        matches!(self.strip, Strip::Reserved(_))
    }
}
