//! 设置模型。所有字段都有默认值，旧版本设置文件缺少字段时直接取默认值。

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// 主题。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Theme {
    /// 跟随系统。
    #[default]
    System,
    Light,
    Dark,
}

/// 配色：底板、纸面、边框与默认强调色，各有亮暗两版。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ColorTheme {
    /// 取自图标的蓝。
    #[default]
    Blue,
    Teal,
    /// 暖色纸面。
    Paper,
    Graphite,
}

impl ColorTheme {
    pub const ALL: [Self; 4] = [Self::Blue, Self::Teal, Self::Paper, Self::Graphite];
}

/// 编辑区的代码配色：底色、前景、当前行、行号与语法颜色，各有亮暗两版，跟随界面的亮暗。
/// 默认跟随界面配色（编辑区用纸面色，语法颜色用 gpui-kit 自带的一套）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CodeTheme {
    #[default]
    FollowUi,
    One,
    Github,
    Solarized,
    Monokai,
    Dracula,
    Nord,
}

impl CodeTheme {
    pub const ALL: [Self; 7] = [
        Self::FollowUi,
        Self::One,
        Self::Github,
        Self::Solarized,
        Self::Monokai,
        Self::Dracula,
        Self::Nord,
    ];
}

/// 强调色：跟随配色，或从预设里选一个。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AccentColor {
    #[default]
    Theme,
    Blue,
    Teal,
    Green,
    Amber,
    Red,
    Rose,
    Purple,
    Slate,
}

impl AccentColor {
    pub const ALL: [Self; 9] = [
        Self::Theme,
        Self::Blue,
        Self::Teal,
        Self::Green,
        Self::Amber,
        Self::Red,
        Self::Rose,
        Self::Purple,
        Self::Slate,
    ];
}

/// 窗口材质：标题栏与标签栏透出桌面，编辑区保持不透明。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WindowMaterial {
    #[default]
    None,
    /// Windows 11 的 Mica。
    Mica,
    /// 磨砂：Windows 上是亚克力，macOS 上是系统的毛玻璃。
    Frosted,
}

/// 关闭窗口时的动作。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CloseAction {
    /// 弹窗询问，可勾选「记住选择」改成下面两种之一。
    #[default]
    Ask,
    /// 隐藏到托盘，从托盘菜单或「文件 → 退出」退出。macOS 上是「保留在程序坞」：隐藏应用，点程序坞图标恢复。
    Tray,
    Quit,
}

/// 双击标签的动作。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TabDoubleClick {
    #[default]
    Rename,
    Close,
}

/// 中键点标签做什么。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TabMiddleClick {
    /// 普通关闭：草稿与未保存的修改留在历史里。
    #[default]
    Close,
    /// 关闭并丢弃草稿或未保存的修改（要先确认）。
    CloseDiscard,
}

/// 关闭有未保存修改的文件标签时做什么。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CloseDirtyFile {
    /// 询问：保存、存为草稿、不保存。
    #[default]
    Ask,
    /// 不询问，修改直接存进历史，以后可以恢复。
    KeepDraft,
}

/// 关闭最后一个标签时做什么。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CloseLastTab {
    /// 留一个空标签，窗口还在。
    #[default]
    KeepBlank,
    /// 关闭窗口，按「关闭窗口时」的设置处理（询问、隐藏到托盘或退出）。
    CloseWindow,
}

/// 文本工具的显示设置：哪些在菜单与命令面板里隐藏、换了分组、自定义顺序。
/// 只存与默认不同的部分，以后新增的工具按默认位置出现，不会因为这份设置而消失。
/// 工具栏有自己的列表（`toolbar`），不在这里。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "snake_case")]
pub struct ToolPrefs {
    /// 从菜单栏「工具」与右键菜单里隐藏的工具 id。
    pub hide_in_menu: Vec<String>,
    /// 从命令面板里隐藏的工具 id。
    pub hide_in_palette: Vec<String>,
    /// 换了分组的工具：工具 id → 分组名（`OpCategory::key`）。
    pub groups: std::collections::BTreeMap<String, String>,
    /// 自定义顺序（工具 id）。没列出的排在列出的后面，保持默认顺序。
    pub order: Vec<String>,
    /// 换了图标的工具：工具 id → 图标名（Lucide 的文件名，可选的见应用里的图标表）。
    pub icons: std::collections::BTreeMap<String, String>,
}

impl ToolPrefs {
    pub fn in_menu(&self, id: &str) -> bool {
        !self.hide_in_menu.iter().any(|hidden| hidden == id)
    }

    pub fn in_palette(&self, id: &str) -> bool {
        !self.hide_in_palette.iter().any(|hidden| hidden == id)
    }

    pub fn set_in_menu(&mut self, id: &str, shown: bool) {
        set_listed(&mut self.hide_in_menu, id, !shown);
    }

    pub fn set_in_palette(&mut self, id: &str, shown: bool) {
        set_listed(&mut self.hide_in_palette, id, !shown);
    }
}

/// 让 `id` 在（`listed` 为真）或不在 `list` 里。
fn set_listed(list: &mut Vec<String>, id: &str, listed: bool) {
    list.retain(|item| item != id);
    if listed {
        list.push(id.to_string());
    }
}

/// 工具栏里的分隔线。
pub const TOOLBAR_SEPARATOR: &str = "|";

/// 工具栏默认的按钮，与 v0.8 及以前固定的那一排相同。
pub const DEFAULT_TOOLBAR: &[&str] = &[
    "open_file",
    "save",
    TOOLBAR_SEPARATOR,
    "undo",
    "redo",
    TOOLBAR_SEPARATOR,
    "find",
    "replace",
    TOOLBAR_SEPARATOR,
    "op:json_format",
    "compare",
    TOOLBAR_SEPARATOR,
    "toggle_soft_wrap",
    "toggle_whitespace",
];

/// 用户设置。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "snake_case")]
pub struct Settings {
    /// 界面语言：`zh-CN` 或 `en-US`；为空表示跟随系统，由 [`crate::i18n::resolve`] 决定实际语言。
    pub locale: String,
    pub theme: Theme,
    /// 配色，见 [`ColorTheme`]。
    pub color_theme: ColorTheme,
    /// 强调色，默认跟随配色。
    pub accent: AccentColor,
    /// 编辑区的代码配色，默认跟随界面配色。
    pub code_theme: CodeTheme,
    /// 窗口材质，默认不透明。
    pub material: WindowMaterial,
    /// 界面字体；留空跟随系统（以后有主题时跟随主题）。
    pub ui_font_family: String,
    /// 编辑器的等宽字体；留空使用系统默认。字段名沿用早期的 `font_family`。
    pub font_family: String,
    pub font_size: f32,
    /// 行高倍数。
    pub line_height: f32,
    pub tab_size: u8,
    /// 按 Tab 键时插入空格而不是制表符；默认关闭，插入真正的 `\t`。
    pub tab_inserts_spaces: bool,
    /// 光标粗细，逻辑像素。
    pub cursor_width: u8,
    pub soft_wrap: bool,
    pub show_whitespace: bool,
    /// 在以换行结尾的行末显示 `↵`。
    pub show_line_breaks: bool,
    /// 编辑器左侧的行号，默认显示。
    pub show_line_numbers: bool,
    /// 输入开括号或引号时自动补上闭合的那一个。
    pub auto_close: bool,
    /// 按 Home 先到行首的第一个非空白字符，再按一次到行首。
    pub smart_home: bool,
    /// 选中一段文字后，高亮当前标签里相同的文字（限制见 `notelet-shell`）。
    pub selection_highlight: bool,
    /// 列选择（Alt 拖动）按逻辑行放光标，忽略软换行；关掉时每个显示行各放一个。
    pub column_selection_by_line: bool,
    /// 自动保存防抖时间，毫秒。
    pub autosave_ms: u64,
    /// 是否持久化草稿；关闭后退出即丢弃，适合处理敏感内容。
    pub persist_drafts: bool,
    /// 关闭的标签在「最近关闭」里保留的天数，过期后删除草稿文件；0 表示永久保留。打开着的标签不受影响。
    pub closed_draft_days: u32,
    /// 标题栏下方的工具栏，默认显示。
    pub show_toolbar: bool,
    /// 工具栏上的按钮，从左到右：命令 id、`op:` 加算子 id，或分隔线 `|`。认不出的 id 跳过。
    pub toolbar: Vec<String>,
    /// 文本工具在菜单、命令面板里的显示、分组与顺序。
    pub tools: ToolPrefs,
    /// 菜单栏常驻展开；默认折叠成标题栏左侧的菜单按钮，按 Alt 临时展开。
    pub show_menu_bar: bool,
    /// 底部状态栏。
    pub show_status_bar: bool,
    /// 关闭窗口时做什么：每次询问、隐藏到托盘或直接退出。
    pub close_action: CloseAction,
    /// 双击标签做什么。
    pub tab_double_click: TabDoubleClick,
    /// 中键点标签做什么。
    pub tab_middle_click: TabMiddleClick,
    /// 关闭有未保存修改的文件标签时做什么。
    pub close_dirty_file: CloseDirtyFile,
    /// 关闭最后一个标签时做什么。
    pub close_last_tab: CloseLastTab,
    /// 关闭标签切换、悬停等过渡动画。
    pub reduce_motion: bool,
    /// 按住 Ctrl（macOS 上是 ⌘）滚动滚轮缩放编辑区字体。缩放本身只在本次运行有效，不写进设置。
    pub wheel_zoom: bool,
    /// Markdown 标签第一次变成 Markdown（打开 .md 文件、切换语言、另存为 .md）时用的显示方式；已有标签的显示方式记在会话里，不受影响。
    pub markdown_preview: crate::session::PreviewMode,
    /// 「插入当前时间」的格式，strftime 写法，默认 ISO 8601（带本地时区）。
    pub time_format: String,
    /// 「合并行…」上次用的参数。
    pub join: crate::textops::JoinOptions,
    /// 「拆分行…」上次用的参数。
    pub split: crate::textops::SplitOptions,
    /// 「加前缀 / 后缀…」上次用的参数。
    pub affix: crate::textops::AffixOptions,
    /// 「保留 / 删除含某文本的行…」上次用的参数。
    pub filter: crate::textops::FilterOptions,
    /// Markdown 预览里加载网络图片（http / https）。默认关闭：打开预览不联网。
    pub network_images: bool,
    /// 网络图片缓存的总大小上限，MB。
    pub image_cache_mb: u32,
    /// 网络图片缓存里超过这么多天没用过的图片删除。
    pub image_cache_days: u32,
    /// 改过的快捷键：命令 id → 按键（gpui 写法，如 `ctrl-shift-n`；多个按键的序列用空格隔开）。
    /// 空字符串表示不绑定。没列出的命令用默认快捷键。
    pub shortcuts: BTreeMap<String, String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            locale: String::new(),
            theme: Theme::System,
            color_theme: ColorTheme::Blue,
            accent: AccentColor::Theme,
            code_theme: CodeTheme::FollowUi,
            material: WindowMaterial::None,
            ui_font_family: String::new(),
            font_family: String::new(),
            font_size: 14.0,
            line_height: 1.5,
            tab_size: 4,
            tab_inserts_spaces: false,
            cursor_width: 2,
            soft_wrap: true,
            show_whitespace: false,
            show_line_breaks: false,
            show_line_numbers: true,
            auto_close: true,
            smart_home: true,
            selection_highlight: true,
            column_selection_by_line: true,
            autosave_ms: 500,
            persist_drafts: true,
            closed_draft_days: 7,
            show_toolbar: true,
            toolbar: DEFAULT_TOOLBAR.iter().map(ToString::to_string).collect(),
            tools: ToolPrefs::default(),
            show_menu_bar: false,
            show_status_bar: true,
            close_action: CloseAction::Ask,
            tab_double_click: TabDoubleClick::Rename,
            tab_middle_click: TabMiddleClick::Close,
            close_dirty_file: CloseDirtyFile::Ask,
            close_last_tab: CloseLastTab::KeepBlank,
            reduce_motion: false,
            wheel_zoom: true,
            markdown_preview: crate::session::PreviewMode::Split,
            time_format: crate::textops::TIME_FORMAT_ISO.to_string(),
            join: crate::textops::JoinOptions::default(),
            split: crate::textops::SplitOptions::default(),
            affix: crate::textops::AffixOptions::default(),
            filter: crate::textops::FilterOptions::default(),
            network_images: false,
            image_cache_mb: 200,
            image_cache_days: 30,
            shortcuts: BTreeMap::new(),
        }
    }
}

impl Theme {
    /// 主题按钮的循环顺序：跟随系统 → 亮 → 暗 → 跟随系统。
    pub fn next(self) -> Self {
        match self {
            Self::System => Self::Light,
            Self::Light => Self::Dark,
            Self::Dark => Self::System,
        }
    }
}

impl Settings {
    /// 从 JSON 文本恢复；缺失字段取默认值。
    pub fn from_json(json: &str) -> serde_json::Result<Self> {
        serde_json::from_str(json)
    }

    pub fn to_json(&self) -> serde_json::Result<String> {
        serde_json::to_string(self)
    }
}

#[cfg(test)]
mod tests {
    use super::{Settings, Theme};

    #[test]
    fn empty_json_gives_defaults() {
        let settings = Settings::from_json("{}").expect("deserialize");
        assert_eq!(settings, Settings::default());
        assert!(settings.locale.is_empty(), "默认跟随系统语言");
        assert_eq!(settings.theme, Theme::System);
        assert_eq!(settings.autosave_ms, 500);
        assert!(settings.show_toolbar, "工具栏默认显示");
        assert!(settings.soft_wrap, "默认软换行");
        assert!(settings.show_status_bar);
        assert!(settings.show_line_numbers, "默认显示行号");
        assert!(!settings.show_line_breaks);
    }

    #[test]
    fn theme_cycles_through_all_modes() {
        assert_eq!(Theme::System.next(), Theme::Light);
        assert_eq!(Theme::Light.next(), Theme::Dark);
        assert_eq!(Theme::Dark.next(), Theme::System);
    }

    #[test]
    fn round_trip_keeps_values() {
        let settings = Settings {
            theme: Theme::Dark,
            font_size: 13.5,
            persist_drafts: false,
            shortcuts: [("new_tab".to_string(), "ctrl-n".to_string())].into(),
            ..Settings::default()
        };

        let json = settings.to_json().expect("serialize");
        assert_eq!(Settings::from_json(&json).expect("deserialize"), settings);
        assert!(json.contains("\"theme\":\"dark\""));
        assert!(json.contains("\"shortcuts\":{\"new_tab\":\"ctrl-n\"}"));
    }
}
