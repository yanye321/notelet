//! 界面的尺寸与配色。
//!
//! 外框（标题栏）用浅灰的「底板」色，编辑区、工具栏和活动标签用白色的「纸面」色，活动标签
//! 与下方的纸面连成一片（类似浏览器），靠底板与纸面的色差区分层次，少用分隔线。
//! 配色在 gpui-kit 主题切换亮 / 暗之后覆盖到主题上，组件（编辑器、按钮、下拉框）跟着用同一套颜色。

use gpui_kit::component::Theme;
use gpui_kit::component::highlighter::HighlightTheme;
use gpui_kit::{App, Hsla, rgb, rgba};
use notelet_core::settings::{AccentColor, ColorTheme};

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

/// 一套配色的底色部分；强调色另算，见 [`accent_pair`]。
struct Base {
    /// 底板：标题栏、状态栏。
    chrome: u32,
    /// 纸面：编辑区、工具栏、活动标签。编辑区也用它，不用高亮主题里更深的底色。
    surface: u32,
    border: u32,
    muted_foreground: u32,
    /// 编辑器的当前行。
    active_line: u32,
}

/// 各配色亮 / 暗两版的底色。
fn base(theme: ColorTheme, dark: bool) -> Base {
    let (chrome, surface, border, muted_foreground, active_line) = match (theme, dark) {
        (ColorTheme::Blue, false) => (0xf1f2f4, 0xffffff, 0xe1e4e8, 0x6a717a, 0xf5f7fa),
        (ColorTheme::Blue, true) => (0x17191d, 0x1f2228, 0x2e333a, 0x99a1ab, 0x272b32),
        (ColorTheme::Teal, false) => (0xedf2f1, 0xffffff, 0xdde5e3, 0x66716e, 0xf2f7f6),
        (ColorTheme::Teal, true) => (0x15191b, 0x1c2225, 0x2b3436, 0x97a39f, 0x242b2e),
        (ColorTheme::Paper, false) => (0xefe9de, 0xfbf8f2, 0xe2dacb, 0x766b5a, 0xf3eee4),
        (ColorTheme::Paper, true) => (0x191713, 0x23201b, 0x363026, 0xa69c8b, 0x2c2822),
        (ColorTheme::Graphite, false) => (0xeceef0, 0xf9fafb, 0xdcdfe3, 0x646b73, 0xf0f2f4),
        (ColorTheme::Graphite, true) => (0x121417, 0x1a1d21, 0x2b2f35, 0x9aa2ab, 0x22262b),
    };
    Base {
        chrome,
        surface,
        border,
        muted_foreground,
        active_line,
    }
}

/// 设置页色卡用的底板与纸面色。
pub(super) fn preview_colors(theme: ColorTheme, dark: bool) -> (Hsla, Hsla) {
    let base = base(theme, dark);
    (rgb(base.chrome).into(), rgb(base.surface).into())
}

/// 配色自带的强调色。
fn theme_accent(theme: ColorTheme) -> AccentColor {
    match theme {
        ColorTheme::Blue => AccentColor::Blue,
        ColorTheme::Teal => AccentColor::Teal,
        ColorTheme::Paper => AccentColor::Amber,
        ColorTheme::Graphite => AccentColor::Slate,
    }
}

/// 强调色的亮 / 暗两版。亮色版压暗到白字看得清（对比度约 4.5 以上），暗色版稍亮一档，
/// 在深底上不发闷。蓝色取自图标纸面（`#6F98FF`，色相约 223°），不往紫偏。
pub(super) fn accent_pair(accent: AccentColor, theme: ColorTheme) -> (u32, u32) {
    match accent {
        AccentColor::Theme => accent_pair(theme_accent(theme), theme),
        AccentColor::Blue => (0x2f6feb, 0x3b78f0),
        AccentColor::Teal => (0x2f7d6f, 0x2f8a7a),
        AccentColor::Green => (0x2e7d32, 0x3a8a3f),
        AccentColor::Amber => (0x9a4d10, 0xb0641c),
        AccentColor::Red => (0xc62f2f, 0xd04040),
        AccentColor::Rose => (0xc2185b, 0xcf3a72),
        AccentColor::Purple => (0x6d4ac9, 0x7a5ad4),
        AccentColor::Slate => (0x4f6b84, 0x5b7a96),
    }
}

/// 亮度加减 `delta`，用于强调色的悬停与按下。
fn shade(color: Hsla, delta: f32) -> Hsla {
    Hsla {
        l: (color.l + delta).clamp(0., 1.),
        ..color
    }
}

/// 把配色覆盖到当前主题上。gpui-kit 切换亮 / 暗时会整体重置主题颜色，之后要再调一次。
///
/// 主题文件里没写的颜色（主按钮、滑块、链接等）在加载时就从 `primary` 推导好了，
/// 这里只改 `primary` 不会带动它们，要逐个覆盖。编辑区的底色与当前行在高亮主题里，也一并改。
/// `chrome_opacity` 是标题栏与标签栏底板色的不透明度，有窗口材质时小于 1。
pub(crate) fn apply_palette(
    color_theme: ColorTheme,
    accent: AccentColor,
    chrome_opacity: f32,
    cx: &mut App,
) {
    let dark = Theme::global(cx).mode.is_dark();
    let base = base(color_theme, dark);
    let (light_accent, dark_accent) = accent_pair(accent, color_theme);
    let accent: Hsla = rgb(if dark { dark_accent } else { light_accent }).into();
    let (accent_hover, accent_active) = if dark {
        (shade(accent, 0.05), shade(accent, -0.04))
    } else {
        (shade(accent, 0.05), shade(accent, -0.05))
    };
    let tint = |alpha: f32| accent.opacity(alpha);
    let (selection, list_active, nav_active) = if dark {
        (tint(0.35), tint(0.15), tint(0.18))
    } else {
        (tint(0.22), tint(0.10), tint(0.12))
    };
    let nav_active_foreground = if dark {
        shade(accent, 0.22)
    } else {
        accent_active
    };
    let surface: Hsla = rgb(base.surface).into();
    let chrome = Hsla::from(rgb(base.chrome)).opacity(chrome_opacity);
    let white: Hsla = rgb(0xffffff).into();

    Theme::update(cx, |theme| {
        theme.background = surface;
        theme.title_bar = chrome;
        theme.title_bar_border = chrome;
        theme.tab_bar = chrome;
        theme.tab_active = surface;
        // 设置页侧栏和标题栏一样用底板色。
        theme.sidebar = chrome;
        theme.sidebar_border = rgb(base.border).into();
        theme.border = rgb(base.border).into();
        theme.muted_foreground = rgb(base.muted_foreground).into();
        // 菜单、右键菜单、下拉框的底色跟纸面走，不设时停在 gpui-kit 默认的纯白 / 近黑。
        theme.popover = surface;

        theme.primary = accent;
        theme.primary_hover = accent_hover;
        theme.primary_active = accent_active;
        theme.primary_foreground = white;
        theme.button_primary = accent;
        theme.button_primary_hover = accent_hover;
        theme.button_primary_active = accent_active;
        theme.button_primary_foreground = white;
        theme.slider_bar = accent;
        theme.slider_thumb = white;
        theme.progress_bar = accent;
        theme.sidebar_primary = accent;
        theme.sidebar_primary_foreground = white;
        theme.sidebar_accent = nav_active;
        theme.sidebar_accent_foreground = nav_active_foreground;
        theme.ring = accent;
        theme.link = accent;
        theme.link_hover = accent_hover;
        theme.link_active = accent_active;
        theme.drag_border = accent;
        theme.drop_target = list_active;
        theme.selection = selection;
        theme.list_active = list_active;
        theme.list_active_border = accent;
        theme.table_active = list_active;
        theme.table_active_border = accent;

        // 从 gpui-kit 自带的高亮主题出发，不从当前的出发：之前可能套过别的代码配色。
        let mut highlight = (*if dark {
            HighlightTheme::default_dark()
        } else {
            HighlightTheme::default_light()
        })
        .clone();
        highlight.style.editor_background = Some(surface);
        highlight.style.editor_active_line = Some(rgb(base.active_line).into());
        theme.highlight_theme = std::sync::Arc::new(highlight);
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
