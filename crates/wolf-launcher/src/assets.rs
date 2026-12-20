//! Icons: the default component bundle plus the extra Lucide icons the launcher uses.

use gpui_kit::{AssetSource, Result, SharedString};
use std::borrow::Cow;

gpui_kit::assets::icon_assets!(
    ExtraIcons,
    [
        ChevronLeft,
        ChevronRight,
        Compass,
        Download,
        File,
        FileArchive,
        FolderOpen,
        Gamepad2,
        Inbox,
        LibraryBig,
        Link,
        Play,
        Puzzle,
        Trash,
        TriangleAlert
    ]
);

/// The launcher's asset source: extra icons first, then GPUI Kit's defaults.
pub struct LauncherAssets;

impl AssetSource for LauncherAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if let Some(bytes) = ExtraIcons.load(path)? {
            return Ok(Some(bytes));
        }
        gpui_kit::assets::Assets.load(path)
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut paths = gpui_kit::assets::Assets.list(path)?;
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
    fn every_icon_used_loads() {
        let used = [
            IconName::ChevronLeft,
            IconName::ChevronRight,
            IconName::Compass,
            IconName::Download,
            IconName::File,
            IconName::FileArchive,
            IconName::FolderOpen,
            IconName::Gamepad2,
            IconName::Inbox,
            IconName::LibraryBig,
            IconName::Link,
            IconName::Play,
            IconName::Puzzle,
            IconName::Trash,
            IconName::TriangleAlert,
        ];
        for name in used {
            let path = name.path();
            assert!(LauncherAssets.load(&path).expect("load").is_some(), "{path} missing");
        }
    }
}
