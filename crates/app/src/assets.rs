//! 资源：gpui-kit 默认只打包组件自己用的图标，这里补上界面额外用到的几个，只嵌入列出的 SVG。

use std::borrow::Cow;

use gpui_kit::{AssetSource, Result, SharedString};

gpui_kit::assets::icon_assets!(
    ExtraIcons,
    [
        BookOpen,
        Braces,
        CaseSensitive,
        Check,
        ChevronDown,
        ChevronRight,
        ChevronUp,
        Clock,
        Columns2,
        Copy,
        Database,
        Ellipsis,
        FileCode,
        FileCog,
        FileDiff,
        FileTerminal,
        FileText,
        FileType,
        Files,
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
        Regex,
        Replace,
        RotateCcw,
        Save,
        Search,
        SquareDashedText,
        Star,
        Sun,
        SunMoon,
        TextWrap,
        Trash,
        Undo2,
        WholeWord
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

#[cfg(test)]
mod tests {
    use gpui_kit::AssetSource as _;
    use gpui_kit::assets::{IconName as Lucide, IconNamed as _};
    use gpui_kit::component::IconName;

    use super::AppAssets;

    /// 界面用到的图标都要能加载到；没打包的图标画出来是空白，按钮像是不存在。
    #[test]
    fn icons_used_by_the_ui_are_embedded() {
        let component = [
            IconName::ChevronDown,
            IconName::Close,
            IconName::Folder,
            IconName::Minus,
            IconName::Plus,
            IconName::Settings,
        ]
        .map(|icon| icon.path());
        let lucide = [
            Lucide::BookOpen,
            Lucide::Braces,
            Lucide::CaseSensitive,
            Lucide::Check,
            Lucide::ChevronDown,
            Lucide::ChevronRight,
            Lucide::ChevronUp,
            Lucide::Clock,
            Lucide::Columns2,
            Lucide::Copy,
            Lucide::Database,
            Lucide::Ellipsis,
            Lucide::FileCode,
            Lucide::FileCog,
            Lucide::FileDiff,
            Lucide::FileTerminal,
            Lucide::FileText,
            Lucide::FileType,
            Lucide::FolderOpen,
            Lucide::Info,
            Lucide::Keyboard,
            Lucide::Maximize2,
            Lucide::Menu,
            Lucide::Moon,
            Lucide::Pencil,
            Lucide::PictureInPicture2,
            Lucide::Pilcrow,
            Lucide::Pin,
            Lucide::PinOff,
            Lucide::Redo2,
            Lucide::Regex,
            Lucide::Replace,
            Lucide::RotateCcw,
            Lucide::Save,
            Lucide::Search,
            Lucide::SquareDashedText,
            Lucide::Sun,
            Lucide::SunMoon,
            Lucide::TextWrap,
            Lucide::Trash,
            Lucide::Undo2,
            Lucide::WholeWord,
        ]
        .map(|icon| icon.path());

        let missing: Vec<_> = component
            .iter()
            .chain(&lucide)
            .filter(|path| !matches!(AppAssets.load(path), Ok(Some(_))))
            .collect();
        assert!(missing.is_empty(), "没打包的图标：{missing:?}");
    }
}
