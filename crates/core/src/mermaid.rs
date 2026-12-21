//! Mermaid 图表：源码转 SVG。纯函数，不依赖 UI；预览负责显示与缓存。
//!
//! 只启用 merman 的精简引擎，支持流程图（`flowchart` / `graph`）与时序图（`sequenceDiagram`），
//! 其它图种、HTML 标签等精简引擎画不了的写法都会报错，调用方退回显示代码块。
//! 精简引擎输出的 SVG 颜色是写死的浅色配色，暗色主题用 [`recolor`] 换成跟随主题的颜色。

use merman::Renderer;
use thiserror::Error;

/// 图表源码的长度上限，超过的不渲染。
const MAX_SOURCE_BYTES: usize = 64 * 1024;

/// 渲染好的图表，尺寸单位是像素（SVG 自带的用户单位）。
#[derive(Debug, Clone, PartialEq)]
pub struct MermaidImage {
    /// 自包含的 SVG 文本，文字是 `<text>`，用的是浅色配色。
    pub svg: String,
    pub width: f32,
    pub height: f32,
}

/// 渲染失败的原因。
#[derive(Debug, Error, PartialEq, Eq)]
pub enum MermaidError {
    #[error("图表无法渲染：{0}")]
    Render(String),
    #[error("图表源码太长")]
    TooLong,
    #[error("图表输出没有尺寸")]
    NoSize,
}

/// 把 Mermaid 源码渲染成 SVG（浅色配色）。
pub fn render_mermaid(source: &str) -> Result<MermaidImage, MermaidError> {
    if source.len() > MAX_SOURCE_BYTES {
        return Err(MermaidError::TooLong);
    }

    // 第三方排版代码遇到异常输入时 panic 不能拖垮预览。
    let rendered = std::panic::catch_unwind(|| Renderer::new().render_compact_svg(source))
        .map_err(|_| MermaidError::Render("panic".into()))?
        .map_err(|error| MermaidError::Render(error.to_string()))?;
    let (width, height) = svg_size(&rendered).ok_or(MermaidError::NoSize)?;

    Ok(MermaidImage {
        svg: rendered,
        width,
        height,
    })
}

/// 暗色配色：精简引擎写死的几种颜色换成这里给的 RGB。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Palette {
    /// 文字与连线（默认 `#333333`、`#000000`）。
    pub text: [u8; 3],
    /// 节点填充（默认 `#ECECFF`）。
    pub node_fill: [u8; 3],
    /// 节点边框（默认 `#9370DB`）。
    pub node_stroke: [u8; 3],
    /// 连线标签底色（默认 `#E8E8E8`）。
    pub label_fill: [u8; 3],
}

/// 换掉 SVG 里写死的颜色。只替换带引号的属性值，不认识的颜色保持原样。
pub fn recolor(svg: &str, palette: &Palette) -> String {
    let hex = |rgb: [u8; 3]| format!("\"#{:02X}{:02X}{:02X}\"", rgb[0], rgb[1], rgb[2]);

    svg.replace("\"#333333\"", &hex(palette.text))
        .replace("\"#000000\"", &hex(palette.text))
        .replace("\"#ECECFF\"", &hex(palette.node_fill))
        .replace("\"#9370DB\"", &hex(palette.node_stroke))
        .replace("\"#E8E8E8\"", &hex(palette.label_fill))
}

/// 读根元素的 `width` / `height`。
fn svg_size(svg: &str) -> Option<(f32, f32)> {
    let start = svg.find("<svg ")?;
    let tag = &svg[start..start + svg[start..].find('>')?];
    let width = attribute(tag, "width")?;
    let height = attribute(tag, "height")?;

    (width > 0. && height > 0.).then_some((width, height))
}

/// 取 `name="123.4"` 的数值，单位后缀（如 `px`）忽略。` width=` 前要有空白，避免匹配到 `stroke-width`。
fn attribute(tag: &str, name: &str) -> Option<f32> {
    let key = format!(" {name}=\"");
    let rest = &tag[tag.find(&key)? + key.len()..];
    let value = &rest[..rest.find('"')?];

    value
        .trim_end_matches(|c: char| c.is_ascii_alphabetic())
        .parse()
        .ok()
}

#[cfg(test)]
mod tests {
    use super::{MermaidError, Palette, recolor, render_mermaid};

    #[test]
    fn flowchart_renders_with_size() {
        let image = render_mermaid("flowchart LR\n  A[开始] --> B{判断}\n  B -->|是| C[结束]")
            .expect("render");
        assert!(image.svg.starts_with("<svg"));
        assert!(!image.svg.contains("foreignObject"));
        assert!(image.width > 50. && image.height > 20.);
    }

    #[test]
    fn sequence_diagram_renders() {
        let image = render_mermaid("sequenceDiagram\n  用户->>服务: 请求\n  服务-->>用户: 响应")
            .expect("render");
        assert!(image.svg.contains("请求"));
    }

    #[test]
    fn unsupported_diagrams_and_garbage_are_errors() {
        assert!(matches!(
            render_mermaid("pie title x\n  \"a\" : 1"),
            Err(MermaidError::Render(_))
        ));
        assert!(render_mermaid("这不是图表").is_err());
        assert_eq!(
            render_mermaid(&"a".repeat(70_000)),
            Err(MermaidError::TooLong)
        );
    }

    #[test]
    fn recolor_replaces_known_colors_only() {
        let palette = Palette {
            text: [1, 2, 3],
            node_fill: [4, 5, 6],
            node_stroke: [7, 8, 9],
            label_fill: [10, 11, 12],
        };
        let svg = r##"<rect fill="#ECECFF" stroke="#9370DB"/><text fill="#333333"/><path fill="#123456"/>"##;
        let out = recolor(svg, &palette);
        assert!(out.contains("fill=\"#040506\""));
        assert!(out.contains("stroke=\"#070809\""));
        assert!(out.contains("fill=\"#010203\""));
        assert!(out.contains("#123456"));
    }
}
