//! 编辑区的代码配色：底色、前景、当前行、行号与语法颜色。
//!
//! 每套配色是十几个颜色（[`Palette`]），按固定的对应关系展开成 gpui-kit 的高亮主题
//! （格式与 Zed 主题相同），亮暗两版跟随界面。One、GitHub、Solarized、Dracula、Nord 的颜色取自
//! 各自公开的配色（MIT），Monokai、Nord 没有官方亮色版，亮色版按同样的色相压暗调成，
//! 对比度由测试把关。「跟随配色」不在这里：编辑区用纸面色，语法颜色用 gpui-kit 自带的一套。

use std::sync::Arc;

use gpui_kit::component::highlighter::HighlightTheme;
use gpui_kit::{Hsla, rgb};
use notelet_core::settings::CodeTheme;
use serde_json::{Map, Value, json};

/// 一套代码配色的一个版本（亮或暗）。
#[derive(Debug, Clone, Copy)]
pub(super) struct Palette {
    pub(super) background: u32,
    pub(super) foreground: u32,
    pub(super) comment: u32,
    pub(super) keyword: u32,
    pub(super) string: u32,
    /// 数字、布尔值、常量。
    pub(super) number: u32,
    pub(super) function: u32,
    /// 类型、构造器、枚举。
    pub(super) type_: u32,
    /// 字段与键，如 JSON 的键。
    pub(super) property: u32,
    /// HTML / XML 标签。
    pub(super) tag: u32,
    pub(super) attribute: u32,
    pub(super) operator: u32,
    pub(super) line_number: u32,
    pub(super) active_line: u32,
}

/// 代码配色的亮暗两版；「跟随配色」返回 `None`。
pub(super) fn palette(theme: CodeTheme, dark: bool) -> Option<Palette> {
    let p = |background,
             foreground,
             comment,
             keyword,
             string,
             number,
             function,
             type_,
             property,
             tag,
             attribute,
             operator,
             line_number,
             active_line| Palette {
        background,
        foreground,
        comment,
        keyword,
        string,
        number,
        function,
        type_,
        property,
        tag,
        attribute,
        operator,
        line_number,
        active_line,
    };
    #[rustfmt::skip]
    let palette = match (theme, dark) {
        (CodeTheme::FollowUi, _) => return None,
        //                       底色      前景      注释      关键字    字符串    数字      函数      类型      属性      标签      特性      运算符    行号      当前行
        (CodeTheme::One, false) => p(0xfafafa, 0x383a42, 0xa0a1a7, 0xa626a4, 0x50a14f, 0x986801, 0x4078f2, 0xc18401, 0xe45649, 0xe45649, 0x986801, 0x0184bc, 0x9d9d9f, 0xf0f0f1),
        (CodeTheme::One, true) => p(0x282c34, 0xabb2bf, 0x7f848e, 0xc678dd, 0x98c379, 0xd19a66, 0x61afef, 0xe5c07b, 0xe06c75, 0xe06c75, 0xd19a66, 0x56b6c2, 0x636d83, 0x2c313c),
        (CodeTheme::Github, false) => p(0xffffff, 0x1f2328, 0x59636e, 0xcf222e, 0x0a3069, 0x0550ae, 0x8250df, 0x953800, 0x0550ae, 0x116329, 0x0550ae, 0xcf222e, 0x8c959f, 0xf6f8fa),
        (CodeTheme::Github, true) => p(0x0d1117, 0xe6edf3, 0x8b949e, 0xff7b72, 0xa5d6ff, 0x79c0ff, 0xd2a8ff, 0xffa657, 0x79c0ff, 0x7ee787, 0x79c0ff, 0xff7b72, 0x6e7681, 0x161b22),
        (CodeTheme::Solarized, false) => p(0xfdf6e3, 0x586e75, 0x93a1a1, 0x859900, 0x2aa198, 0xd33682, 0x268bd2, 0xb58900, 0x268bd2, 0x268bd2, 0xb58900, 0xcb4b16, 0x93a1a1, 0xeee8d5),
        (CodeTheme::Solarized, true) => p(0x002b36, 0x93a1a1, 0x657b83, 0x859900, 0x2aa198, 0xd33682, 0x268bd2, 0xb58900, 0x268bd2, 0x268bd2, 0xb58900, 0xcb4b16, 0x586e75, 0x073642),
        (CodeTheme::Monokai, false) => p(0xfafaf5, 0x272822, 0x8a8875, 0xd0115a, 0x7d6c00, 0x7a4ad6, 0x4a7f00, 0x0a7f99, 0x272822, 0xd0115a, 0xb35c00, 0xd0115a, 0xa5a596, 0xefefe6),
        (CodeTheme::Monokai, true) => p(0x272822, 0xf8f8f2, 0x88846f, 0xf92672, 0xe6db74, 0xae81ff, 0xa6e22e, 0x66d9ef, 0xf8f8f2, 0xf92672, 0xfd971f, 0xf92672, 0x90908a, 0x3e3d32),
        (CodeTheme::Dracula, false) => p(0xfffbeb, 0x1f1f1f, 0x635d97, 0xa3144d, 0x846e15, 0x644ac9, 0x14710a, 0x036a96, 0x1f1f1f, 0xa3144d, 0x14710a, 0xa3144d, 0x9b9586, 0xf5efd8),
        (CodeTheme::Dracula, true) => p(0x282a36, 0xf8f8f2, 0x7c88bd, 0xff79c6, 0xf1fa8c, 0xbd93f9, 0x50fa7b, 0x8be9fd, 0xf8f8f2, 0xff79c6, 0x50fa7b, 0xff79c6, 0x6272a4, 0x44475a),
        (CodeTheme::Nord, false) => p(0xeceff4, 0x2e3440, 0x6b7891, 0x4c6f9c, 0x55753c, 0x87577f, 0x24707f, 0x37706d, 0x2e3440, 0x4c6f9c, 0x37706d, 0x4c6f9c, 0x8f99ab, 0xe2e7ef),
        (CodeTheme::Nord, true) => p(0x2e3440, 0xd8dee9, 0x7b88a1, 0x81a1c1, 0xa3be8c, 0xb48ead, 0x88c0d0, 0x8fbcbb, 0xd8dee9, 0x81a1c1, 0x8fbcbb, 0x81a1c1, 0x616e88, 0x3b4252),
    };
    Some(palette)
}

fn hex(color: u32) -> String {
    format!("#{color:06x}")
}

/// 一个捕获名的样式。
fn color(color: u32) -> Value {
    json!({ "color": hex(color) })
}

fn italic(color: u32) -> Value {
    json!({ "color": hex(color), "font_style": "italic" })
}

fn bold(color: u32) -> Value {
    json!({ "color": hex(color), "font_weight": 700 })
}

/// 按捕获名展开语法颜色。没列出的捕获名（变量、标点等）用前景色。
fn syntax(p: &Palette) -> Value {
    let mut map = Map::new();
    let mut set = |names: &[&str], style: Value| {
        for name in names {
            map.insert((*name).to_string(), style.clone());
        }
    };
    set(
        &["comment", "comment.doc", "hint", "predictive"],
        italic(p.comment),
    );
    set(
        &["keyword", "label", "preproc", "tag.doctype"],
        color(p.keyword),
    );
    set(
        &[
            "string",
            "string.regex",
            "string.special",
            "string.special.symbol",
            "text.literal",
            "text.code.span",
        ],
        color(p.string),
    );
    set(&["string.escape", "punctuation.special"], color(p.operator));
    set(
        &["number", "boolean", "constant", "variable.special"],
        color(p.number),
    );
    set(&["function", "link_text"], color(p.function));
    set(&["type", "constructor", "enum", "variant"], color(p.type_));
    set(&["property"], color(p.property));
    set(&["tag"], color(p.tag));
    set(&["attribute"], color(p.attribute));
    set(&["operator"], color(p.operator));
    set(&["title"], bold(p.keyword));
    set(&["link_uri"], italic(p.string));
    set(&["emphasis"], json!({ "font_style": "italic" }));
    set(&["emphasis.strong"], json!({ "font_weight": 700 }));
    Value::Object(map)
}

/// 展开成 gpui-kit 的高亮主题（Zed 主题格式）。
pub(super) fn highlight_theme(theme: CodeTheme, dark: bool) -> Option<HighlightTheme> {
    let p = palette(theme, dark)?;
    let value = json!({
        "name": format!("{theme:?} {}", if dark { "Dark" } else { "Light" }),
        "appearance": if dark { "dark" } else { "light" },
        "style": {
            "editor.background": hex(p.background),
            "editor.foreground": hex(p.foreground),
            "editor.active_line.background": hex(p.active_line),
            "editor.line_number": hex(p.line_number),
            "editor.active_line_number": hex(p.foreground),
            "editor.invisible": format!("#{:06x}99", p.line_number),
            "syntax": syntax(&p),
        },
    });
    match serde_json::from_value(value) {
        Ok(theme) => Some(theme),
        Err(error) => {
            log::warn!("building code theme {theme:?}: {error}");
            None
        }
    }
}

/// 套用代码配色。「跟随配色」时什么也不做，编辑区的颜色已由 [`super::style::apply_palette`] 设好。
pub(super) fn apply(theme: CodeTheme, cx: &mut gpui_kit::App) {
    let dark = gpui_kit::component::Theme::global(cx).mode.is_dark();
    let Some(highlight) = highlight_theme(theme, dark) else {
        return;
    };
    gpui_kit::component::Theme::update(cx, |current| {
        current.highlight_theme = Arc::new(highlight);
    });
}

/// 设置页色卡用的颜色：底色、关键字、字符串、函数。「跟随配色」用纸面色 `surface` 与
/// gpui-kit 自带的语法颜色。
pub(super) fn swatch(theme: CodeTheme, dark: bool, surface: Hsla) -> [Hsla; 4] {
    if let Some(p) = palette(theme, dark) {
        return [p.background, p.keyword, p.string, p.function].map(|c| rgb(c).into());
    }

    use gpui_kit::base::input::HighlightStyleResolver as _;
    let default = if dark {
        HighlightTheme::default_dark()
    } else {
        HighlightTheme::default_light()
    };
    let pick = |name: &str| {
        default
            .style(name)
            .and_then(|style| style.color)
            .unwrap_or(surface)
    };
    [surface, pick("keyword"), pick("string"), pick("function")]
}

#[cfg(test)]
mod tests {
    use super::{Palette, highlight_theme, palette};
    use notelet_core::settings::CodeTheme;

    /// WCAG 相对亮度。
    fn luminance(color: u32) -> f64 {
        let channel = |shift: u32| {
            let c = f64::from((color >> shift) & 0xff) / 255.0;
            if c <= 0.039_28 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * channel(16) + 0.7152 * channel(8) + 0.0722 * channel(0)
    }

    fn contrast(a: u32, b: u32) -> f64 {
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    fn palettes() -> Vec<(String, Palette)> {
        CodeTheme::ALL
            .iter()
            .flat_map(|&theme| {
                [false, true].into_iter().filter_map(move |dark| {
                    palette(theme, dark).map(|p| (format!("{theme:?} dark={dark}"), p))
                })
            })
            .collect()
    }

    #[test]
    fn every_theme_builds_in_both_modes() {
        for theme in CodeTheme::ALL {
            for dark in [false, true] {
                let built = highlight_theme(theme, dark);
                assert_eq!(built.is_some(), theme != CodeTheme::FollowUi, "{theme:?}");
                if let Some(built) = built {
                    assert_eq!(built.appearance.is_dark(), dark, "{theme:?}");
                    assert!(built.style.editor_background.is_some());
                    assert!(built.style.syntax.keyword.is_some());
                    assert!(built.style.syntax.string.is_some());
                }
            }
        }
    }

    #[test]
    fn dark_versions_are_dark_and_light_versions_are_light() {
        for theme in CodeTheme::ALL {
            if let (Some(light), Some(dark)) = (palette(theme, false), palette(theme, true)) {
                assert!(luminance(light.background) > 0.7, "{theme:?} light");
                assert!(luminance(dark.background) < 0.05, "{theme:?} dark");
            }
        }
    }

    /// 正文至少 4.5:1（WCAG AA），语法颜色至少 2.9:1，注释与行号至少 2:1。门槛按各家原版定：
    /// One Dark 的正文约 6.6:1，Solarized 亮色的强调色约 2.9:1、注释更淡，都是原样；自调的亮色版不低于它们。
    #[test]
    fn colors_are_readable_on_their_background() {
        let mut failures = Vec::new();
        for (name, p) in palettes() {
            let bg = p.background;
            if contrast(p.foreground, bg) < 4.5 {
                failures.push(format!(
                    "{name} foreground {:.2}",
                    contrast(p.foreground, bg)
                ));
            }
            for (role, color) in [
                ("keyword", p.keyword),
                ("string", p.string),
                ("number", p.number),
                ("function", p.function),
                ("type", p.type_),
                ("property", p.property),
                ("tag", p.tag),
                ("attribute", p.attribute),
                ("operator", p.operator),
            ] {
                let ratio = contrast(color, bg);
                if ratio < 2.9 {
                    failures.push(format!("{name} {role}: {ratio:.2}"));
                }
            }
            for (role, color) in [("comment", p.comment), ("line_number", p.line_number)] {
                let ratio = contrast(color, bg);
                if ratio < 2.0 {
                    failures.push(format!("{name} {role}: {ratio:.2}"));
                }
            }
        }
        assert!(failures.is_empty(), "{failures:#?}");
    }
}
