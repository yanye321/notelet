//! 资源：gpui-kit 默认只打包组件自己用的图标，这里补上界面额外用到的几个，只嵌入列出的 SVG。

use std::borrow::Cow;

use gpui_kit::{AssetSource, Result, SharedString};

gpui_kit::assets::icon_assets!(
    ExtraIcons,
    [
        ArrowDownNarrowWide,
        ArrowDownWideNarrow,
        ArrowDownAZ,
        ArrowDownToLine,
        ArrowUpDown,
        ArrowUpZA,
        AtSign,
        Baseline,
        BetweenHorizontalEnd,
        BetweenHorizontalStart,
        Binary,
        Bookmark,
        BookOpen,
        Braces,
        Brackets,
        Calculator,
        Calendar,
        CalendarClock,
        CaseLower,
        CaseSensitive,
        CaseUpper,
        Check,
        ChevronDown,
        ChevronRight,
        ChevronUp,
        Clock,
        Code,
        CodeXml,
        Columns2,
        Columns3,
        Combine,
        Copy,
        CopyMinus,
        Database,
        Dices,
        Ellipsis,
        Equal,
        Eraser,
        FileCode,
        FileCog,
        FileDiff,
        FilePlus,
        Files,
        FileTerminal,
        FileText,
        FileType,
        FingerprintPattern,
        Flag,
        FolderOpen,
        FoldHorizontal,
        Funnel,
        Globe,
        GripVertical,
        Hash,
        Heading,
        IdCard,
        Image,
        Info,
        Key,
        Keyboard,
        Layers,
        Link,
        ListChecks,
        ListCollapse,
        ListFilter,
        ListMinus,
        ListOrdered,
        ListPlus,
        ListTree,
        ListX,
        Lock,
        Maximize2,
        Menu,
        Merge,
        Minus,
        Moon,
        Package,
        Pencil,
        Percent,
        PictureInPicture2,
        Pilcrow,
        Pin,
        PinOff,
        Plus,
        Quote,
        Redo2,
        Regex,
        RemoveFormatting,
        Repeat,
        Replace,
        ReplaceAll,
        RotateCcw,
        Rows3,
        Save,
        SaveAll,
        ScanText,
        Scissors,
        Search,
        Settings,
        Sheet,
        ShieldCheck,
        Shuffle,
        Sigma,
        Sparkles,
        Split,
        SquareDashedText,
        Star,
        Sun,
        SunMoon,
        Table,
        Tag,
        Terminal,
        TextCursorInput,
        TextQuote,
        TextSearch,
        TextWrap,
        Timer,
        Trash,
        Type,
        Undo2,
        UnfoldHorizontal,
        WandSparkles,
        WholeWord,
        Wrench,
        Zap,
        ZoomIn,
        ZoomOut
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
    use std::path::Path;

    use gpui_kit::AssetSource as _;
    use gpui_kit::assets::IconNamed as _;
    use gpui_kit::component::IconName;

    use super::AppAssets;

    /// `Lucide::PictureInPicture2` → `icons/picture-in-picture-2.svg`，与 gpui-kit-assets 的命名规则相反。
    fn icon_path(variant: &str) -> String {
        let mut stem = String::new();
        let mut previous: Option<char> = None;
        for c in variant.chars() {
            let boundary = previous.is_some_and(|p| {
                c.is_ascii_uppercase() || (c.is_ascii_digit() && !p.is_ascii_digit())
            });
            if boundary {
                stem.push('-');
            }
            stem.push(c.to_ascii_lowercase());
            previous = Some(c);
        }
        format!("icons/{stem}.svg")
    }

    /// 源码里用到的 gpui-kit 资源图标。
    fn lucide_in_source(dir: &Path, found: &mut Vec<String>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                lucide_in_source(&path, found);
                continue;
            }
            if path.extension().is_none_or(|ext| ext != "rs") {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&path) else {
                continue;
            };
            // 两种写法：改名为 Lucide 后的短路径，与 gpui-kit 资源 crate 的完整路径。
            for prefix in ["Lucide::", "assets::IconName::"] {
                for (index, _) in text.match_indices(prefix) {
                    let name: String = text[index + prefix.len()..]
                        .chars()
                        .take_while(|c| c.is_ascii_alphanumeric())
                        .collect();
                    if !name.is_empty() {
                        found.push(name);
                    }
                }
            }
        }
    }

    #[test]
    fn icon_paths_follow_the_asset_naming() {
        assert_eq!(
            icon_path("PictureInPicture2"),
            "icons/picture-in-picture-2.svg"
        );
        assert_eq!(icon_path("FileDiff"), "icons/file-diff.svg");
        assert_eq!(icon_path("Undo2"), "icons/undo-2.svg");
    }

    /// 界面用到的图标都要能加载到；没打包的图标画出来是空白，按钮像是不存在。
    /// 扫描源码里的 `Lucide::…`，新用一个图标却忘了加进 `ExtraIcons` 时这里会失败。
    #[test]
    fn icons_used_by_the_ui_are_embedded() {
        let mut lucide = Vec::new();
        lucide_in_source(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
            &mut lucide,
        );
        lucide.sort();
        lucide.dedup();
        assert!(lucide.len() > 20, "扫描到的图标太少：{lucide:?}");

        let component = [
            IconName::ChevronDown,
            IconName::Close,
            IconName::Folder,
            IconName::Minus,
            IconName::Plus,
            IconName::Settings,
        ]
        .map(|icon| icon.path().to_string());
        let missing: Vec<_> = lucide
            .iter()
            .map(|name| icon_path(name))
            .chain(component)
            .filter(|path| !matches!(AppAssets.load(path), Ok(Some(_))))
            .collect();
        assert!(missing.is_empty(), "没打包的图标：{missing:?}");
    }
}
