//! 资源：gpui-kit 默认只打包组件自己用的图标，这里补上界面额外用到的几个，只嵌入列出的 SVG。

use std::borrow::Cow;

use gpui_kit::{AssetSource, Result, SharedString};

gpui_kit::assets::icon_assets!(
    ExtraIcons,
    [
        BookOpen,
        Braces,
        Columns2,
        Ellipsis,
        FileDiff,
        FolderOpen,
        Info,
        Keyboard,
        Menu,
        Moon,
        Maximize2,
        Pencil,
        PictureInPicture2,
        Pilcrow,
        Pin,
        PinOff,
        Redo2,
        Replace,
        Save,
        Search,
        Sun,
        SunMoon,
        TextWrap,
        Undo2
    ]
);

/// 应用的资源源：先找额外图标，再回落到 gpui-kit 默认资源。
pub struct AppAssets;

impl AssetSource for AppAssets {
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
