//! 画面で使うアイコン。
//!
//! gpui-component の既定の同梱は約 100 個だけで、×（閉じる）やピンが入っていない（指定しても何も描かれない）。
//! 使うものだけを選んで同梱し、ほかは gpui-component の既定に任せる。

use std::borrow::Cow;

use gpui_kit::assets::{Assets, icon_assets};
use gpui_kit::{AssetSource, SharedString};

icon_assets!(
    ExtraIcons,
    [
        X,
        Pin,
        PinOff,
        Sparkles,
        Lock,
        LockOpen,
        Rows2,
        Columns2,
        ListFilter,
        TextWrap,
        ArrowRightToLine,
        WandSparkles,
        Clock,
        Folder,
        File,
        FileSearch,
        ChevronLeft,
        ChevronRight,
        GitBranch,
        Menu
    ]
);

pub struct AppAssets;

impl AssetSource for AppAssets {
    fn load(&self, path: &str) -> gpui_kit::Result<Option<Cow<'static, [u8]>>> {
        if let Some(bytes) = ExtraIcons.load(path)? {
            return Ok(Some(bytes));
        }
        Assets.load(path)
    }

    fn list(&self, path: &str) -> gpui_kit::Result<Vec<SharedString>> {
        let mut paths = Assets.list(path)?;
        paths.extend(ExtraIcons.list(path)?);
        paths.sort();
        paths.dedup();
        Ok(paths)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::assets::IconName;

    #[test]
    fn all_icons_used_in_ui_load() {
        for icon in [
            IconName::X,
            IconName::Pin,
            IconName::PinOff,
            IconName::Sparkles,
            IconName::Lock,
            IconName::LockOpen,
            IconName::Rows2,
            IconName::Columns2,
            IconName::ListFilter,
            IconName::TextWrap,
            IconName::ArrowRightToLine,
            IconName::WandSparkles,
            IconName::Clock,
            IconName::Folder,
            IconName::File,
            IconName::FileSearch,
            IconName::ChevronLeft,
            IconName::ChevronRight,
            IconName::GitBranch,
            IconName::ArrowRight,
            IconName::ArrowLeft,
            IconName::Search,
            IconName::ChevronUp,
            IconName::ChevronDown,
            IconName::Plus,
            IconName::Copy,
        ] {
            let path = icon.path();
            assert!(AppAssets.load(&path).unwrap().is_some(), "{path} がない");
        }
    }
}
