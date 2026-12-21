//! 界面的尺寸与配色。
//!
//! 外框（标题栏）用浅灰的「底板」色，编辑区、工具栏和活动标签用白色的「纸面」色，活动标签
//! 与下方的纸面连成一片（类似浏览器），靠底板与纸面的色差区分层次，少用分隔线。
//! 配色在 gpui-kit 主题切换亮 / 暗之后覆盖到主题上，组件（编辑器、按钮、下拉框）跟着用同一套颜色。

use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::{App, Hsla, rgb, rgba};

/// 标题栏高度。标签贴着标题栏底边，和下方的纸面连在一起。
pub(super) const TITLE_BAR_HEIGHT: f32 = 40.;
/// 标签高度与圆角。
pub(super) const TAB_HEIGHT: f32 = 32.;
pub(super) const TAB_RADIUS: f32 = 8.;
pub(super) const TAB_MIN_WIDTH: f32 = 96.;
pub(super) const TAB_MAX_WIDTH: f32 = 200.;
/// 标签名左侧图标的大小。
pub(super) const TAB_ICON_SIZE: f32 = 14.;
/// 活动标签两侧向外翻的小圆角，让标签和纸面平滑相接。
pub(super) const TAB_FLARE: f32 = 6.;
/// 工具栏高度。
pub(super) const TOOLBAR_HEIGHT: f32 = 40.;
/// 浮在编辑区角落的状态信息：离边缘的距离、高度、圆角。
pub(super) const FLOAT_INSET: f32 = 12.;
pub(super) const FLOAT_HEIGHT: f32 = 28.;
pub(super) const FLOAT_RADIUS: f32 = 8.;
/// 编辑器右侧滚动条大约占的宽度，右下角的浮层让开它。
pub(super) const SCROLLBAR_ALLOWANCE: f32 = 12.;
/// 工具栏按钮的尺寸与图标大小。
pub(super) const TOOL_BUTTON_WIDTH: f32 = 32.;
pub(super) const TOOL_BUTTON_HEIGHT: f32 = 28.;

/// 一套配色。
struct Palette {
    /// 底板：标题栏、状态栏。
    chrome: Hsla,
    /// 纸面：编辑区、工具栏、活动标签。
    surface: Hsla,
    border: Hsla,
    muted_foreground: Hsla,
    /// 强调色：主按钮、开关、滑块、复选框、焦点框、链接、选区。
    accent: Hsla,
    accent_hover: Hsla,
    accent_active: Hsla,
    /// 编辑器选区与列表选中行的底色，强调色加透明度。
    selection: Hsla,
    list_active: Hsla,
    /// 设置页侧栏选中项：强调色淡底配强调色字。
    nav_active: Hsla,
    nav_active_foreground: Hsla,
}

impl Palette {
    /// 强调色取图标纸面的蓝（`#6F98FF`，色相约 223°），压暗到白字对比度 ≥ 4.5，不往紫偏。
    /// 暗色下稍亮一档，在深底上不发闷。
    fn for_mode(mode: ThemeMode) -> Self {
        if mode.is_dark() {
            Self {
                chrome: rgb(0x17191d).into(),
                surface: rgb(0x1f2228).into(),
                border: rgb(0x2e333a).into(),
                muted_foreground: rgb(0x99a1ab).into(),
                accent: rgb(0x3b78f0).into(),
                accent_hover: rgb(0x4a86f7).into(),
                accent_active: rgb(0x2f6feb).into(),
                selection: rgba(0x4a86f759).into(),
                list_active: rgba(0x4a86f726).into(),
                nav_active: rgba(0x4a86f72e).into(),
                nav_active_foreground: rgb(0x9dbcff).into(),
            }
        } else {
            Self {
                chrome: rgb(0xf1f2f4).into(),
                surface: rgb(0xffffff).into(),
                border: rgb(0xe1e4e8).into(),
                muted_foreground: rgb(0x6a717a).into(),
                accent: rgb(0x2f6feb).into(),
                accent_hover: rgb(0x3d7bf0).into(),
                accent_active: rgb(0x2563dd).into(),
                selection: rgba(0x2f6feb38).into(),
                list_active: rgba(0x2f6feb1a).into(),
                nav_active: rgba(0x2f6feb1f).into(),
                nav_active_foreground: rgb(0x2563dd).into(),
            }
        }
    }
}

/// 把配色覆盖到当前主题上。gpui-kit 切换亮 / 暗时会整体重置主题颜色，之后要再调一次。
///
/// 主题文件里没写的颜色（主按钮、滑块、链接等）在加载时就从 `primary` 推导好了，
/// 这里只改 `primary` 不会带动它们，要逐个覆盖。
pub(crate) fn apply_palette(cx: &mut App) {
    let palette = Palette::for_mode(Theme::global(cx).mode);
    let white: Hsla = rgb(0xffffff).into();
    Theme::update(cx, |theme| {
        theme.background = palette.surface;
        theme.title_bar = palette.chrome;
        theme.title_bar_border = palette.chrome;
        theme.tab_bar = palette.chrome;
        theme.tab_active = palette.surface;
        theme.border = palette.border;
        theme.muted_foreground = palette.muted_foreground;

        theme.primary = palette.accent;
        theme.primary_hover = palette.accent_hover;
        theme.primary_active = palette.accent_active;
        theme.primary_foreground = white;
        theme.button_primary = palette.accent;
        theme.button_primary_hover = palette.accent_hover;
        theme.button_primary_active = palette.accent_active;
        theme.button_primary_foreground = white;
        theme.slider_bar = palette.accent;
        theme.slider_thumb = white;
        theme.progress_bar = palette.accent;
        theme.sidebar_primary = palette.accent;
        theme.sidebar_primary_foreground = white;
        theme.sidebar_accent = palette.nav_active;
        theme.sidebar_accent_foreground = palette.nav_active_foreground;
        theme.ring = palette.accent;
        theme.link = palette.accent;
        theme.link_hover = palette.accent_hover;
        theme.link_active = palette.accent_active;
        theme.drag_border = palette.accent;
        theme.drop_target = palette.list_active;
        theme.selection = palette.selection;
        theme.list_active = palette.list_active;
        theme.list_active_border = palette.accent;
        theme.table_active = palette.list_active;
        theme.table_active_border = palette.accent;
    });
}

/// 查找匹配的底色：琥珀色，和蓝色的选区（当前匹配）区分开。
pub(super) fn find_match_color(cx: &App) -> Hsla {
    if Theme::global(cx).mode.is_dark() {
        rgba(0xe0a01e55).into()
    } else {
        rgba(0xf5b70059).into()
    }
}

/// 悬停时的淡底色，亮暗主题通用。
pub(super) fn hover_background() -> Hsla {
    rgba(0x8080801a).into()
}
