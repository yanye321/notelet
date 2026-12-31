//! Mermaid 图表：源码转 SVG。纯函数，不依赖 UI；预览负责显示与缓存。
//!
//! 启用 merman 的完整引擎，但只带流程图（`flowchart` / `graph`）与时序图（`sequenceDiagram`）两种，
//! 其它图种与写错的源码报错，调用方退回显示代码块。
//! 不给配色时用 Mermaid 默认的浅色配色；暗色主题传入 [`Palette`]，由 merman 的主题编译器
//! 按这几种颜色推出整套配色，排版也跟着主题的字号重新算，所以暗色图与浅色图尺寸可能不同。

use merman::Renderer;
use merman::theme::{Appearance, ThemeCompiler, ThemeDocument, ThemeSelection};
use thiserror::Error;

/// 图表源码的长度上限，超过的不渲染。
const MAX_SOURCE_BYTES: usize = 64 * 1024;

/// 渲染好的图表，尺寸单位是像素（SVG 自带的用户单位）。
#[derive(Debug, Clone, PartialEq)]
pub struct MermaidImage {
    /// 自包含的 SVG 文本，文字是 `<text>`，根元素带像素宽高。
    pub svg: String,
    pub width: f32,
    pub height: f32,
}

/// 渲染失败的原因。
#[derive(Debug, Error, PartialEq, Eq)]
pub enum MermaidError {
    #[error("图表无法渲染：{0}")]
    Render(String),
    #[error("图表配色无效：{0}")]
    Theme(String),
    #[error("图表源码太长")]
    TooLong,
    #[error("图表输出没有尺寸")]
    NoSize,
}

/// 暗色配色的种子颜色（RGB），其余颜色由 merman 推出来。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Palette {
    /// 画布，即预览背景。
    pub canvas: [u8; 3],
    /// 节点填充。
    pub surface: [u8; 3],
    /// 文字与连线。
    pub text: [u8; 3],
    /// 强调色（边框、激活条等）。
    pub accent: [u8; 3],
    pub warning: [u8; 3],
    pub danger: [u8; 3],
}

/// 把 Mermaid 源码渲染成 SVG。`palette` 为 `None` 时用浅色默认配色。
pub fn render_mermaid(
    source: &str,
    palette: Option<&Palette>,
) -> Result<MermaidImage, MermaidError> {
    if source.len() > MAX_SOURCE_BYTES {
        return Err(MermaidError::TooLong);
    }

    let mut builder = Renderer::builder();
    if let Some(palette) = palette {
        builder = builder.with_native_theme(dark_theme(palette)?);
    }
    let renderer = builder
        .build()
        .map_err(|error| MermaidError::Render(error.to_string()))?;

    // 第三方排版代码遇到异常输入时 panic 不能拖垮预览。
    let rendered = std::panic::catch_unwind(|| {
        renderer
            .render_svg(source)
            .map(|output| output.svg().to_string())
    })
    .map_err(|_| MermaidError::Render("panic".into()))?
    .map_err(|error| MermaidError::Render(error.to_string()))?;

    with_pixel_size(rendered)
}

/// 用种子颜色编出暗色主题。
fn dark_theme(palette: &Palette) -> Result<ThemeSelection, MermaidError> {
    let hex = |rgb: [u8; 3]| format!("#{:02x}{:02x}{:02x}", rgb[0], rgb[1], rgb[2]);
    let document = serde_json::json!({
        "schema_version": 2,
        "seed": {
            "canvas": hex(palette.canvas),
            "surface": hex(palette.surface),
            "ink": hex(palette.text),
            "accent": hex(palette.accent),
            "warn": hex(palette.warning),
            "danger": hex(palette.danger),
        },
        "appearances": { "dark": {} },
    });
    let document: ThemeDocument =
        serde_json::from_value(document).map_err(|error| MermaidError::Theme(error.to_string()))?;
    let theme = ThemeCompiler::new()
        .with_auto_fix_contrast(true)
        .compile(&document, Some(Appearance::Dark))
        .map_err(|error| MermaidError::Theme(error.to_string()))?;

    Ok(ThemeSelection::compiled(theme))
}

/// 读出图表尺寸，并保证根元素带像素宽高。
///
/// 两种输出写法不同：精简输出的根元素直接带 `width` / `height`；兼容 Mermaid 的输出写的是
/// `width="100%"`，尺寸只在 `viewBox` 里，这时把宽高补成像素，免得按容器宽度缩放。
fn with_pixel_size(svg: String) -> Result<MermaidImage, MermaidError> {
    let start = svg.find("<svg ").ok_or(MermaidError::NoSize)?;
    let end = start + svg[start..].find('>').ok_or(MermaidError::NoSize)?;
    let tag = &svg[start..end];

    if let (Some(width), Some(height)) = (attribute(tag, "width"), attribute(tag, "height")) {
        if width > 0. && height > 0. {
            return Ok(MermaidImage { svg, width, height });
        }
        return Err(MermaidError::NoSize);
    }

    let (width, height) = view_box_size(tag).ok_or(MermaidError::NoSize)?;
    if width <= 0. || height <= 0. {
        return Err(MermaidError::NoSize);
    }
    let fixed_tag = format!(
        "<svg width=\"{width}\" height=\"{height}\"{}",
        strip_attribute(&strip_attribute(&tag[4..], "width"), "height")
    );

    Ok(MermaidImage {
        svg: format!("{}{fixed_tag}{}", &svg[..start], &svg[end..]),
        width,
        height,
    })
}

/// 取 `name="123.4"` 的数值，`px` 后缀忽略，百分比等其它写法返回 `None`。
/// ` width=` 前要有空白，避免匹配到 `stroke-width`。
fn attribute(tag: &str, name: &str) -> Option<f32> {
    let value = attribute_value(tag, name)?;

    value.strip_suffix("px").unwrap_or(value).parse().ok()
}

fn attribute_value<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let key = format!(" {name}=\"");
    let rest = &tag[tag.find(&key)? + key.len()..];

    Some(&rest[..rest.find('"')?])
}

/// `viewBox="x y w h"` 里的宽高。
fn view_box_size(tag: &str) -> Option<(f32, f32)> {
    let mut numbers = attribute_value(tag, "viewBox")?
        .split([' ', ','])
        .filter(|part| !part.is_empty())
        .skip(2)
        .map(|part| part.parse::<f32>().ok());

    Some((numbers.next()??, numbers.next()??))
}

/// 去掉 ` name="…"` 属性，没有就原样返回。
fn strip_attribute(tag: &str, name: &str) -> String {
    let key = format!(" {name}=\"");
    let Some(start) = tag.find(&key) else {
        return tag.to_string();
    };
    let value_start = start + key.len();
    let Some(len) = tag[value_start..].find('"') else {
        return tag.to_string();
    };

    format!("{}{}", &tag[..start], &tag[value_start + len + 1..])
}

#[cfg(test)]
mod tests {
    use super::{MermaidError, Palette, render_mermaid, with_pixel_size};

    const DARK: Palette = Palette {
        canvas: [16, 16, 16],
        surface: [32, 32, 48],
        text: [224, 224, 224],
        accent: [48, 112, 240],
        warning: [208, 160, 0],
        danger: [224, 64, 64],
    };

    #[test]
    fn flowchart_renders_with_size() {
        let image = render_mermaid(
            "flowchart LR\n  A[开始] --> B{判断}\n  B -->|是| C[结束]",
            None,
        )
        .expect("render");
        assert!(image.svg.starts_with("<svg"));
        assert!(!image.svg.contains("foreignObject"));
        assert!(image.width > 50. && image.height > 20.);
    }

    #[test]
    fn sequence_diagram_renders() {
        let image = render_mermaid(
            "sequenceDiagram\n  用户->>服务: 请求\n  服务-->>用户: 响应",
            None,
        )
        .expect("render");
        assert!(image.svg.contains("请求"));
    }

    /// 精简引擎画不了的写法：Mermaid 官方示例里的异步箭头、`actor`、`box`、子图与样式等。
    #[test]
    fn full_engine_syntax_renders() {
        let sources = [
            "sequenceDiagram\n  Alice->>John: Hello John, how are you?\n  John-->>Alice: Great!\n  Alice-)John: See you later!",
            "sequenceDiagram\n  actor U\n  U->>S: hi\n  A-xB: cross",
            "sequenceDiagram\n  box Aqua G\n  participant A\n  participant B\n  end\n  A->>B: hi",
            "sequenceDiagram\n  A->>B: hi\n  create participant C\n  B->>C: new",
            "flowchart TB\n  subgraph S\n  A --> B\n  end\n  style A fill:#f9f\n  classDef c fill:#bbf\n  class B c",
            "flowchart LR\n  A@{ shape: cloud, label: x } --> B[\"<b>bold</b>\"]",
        ];
        for source in sources {
            let image = render_mermaid(source, None).unwrap_or_else(|e| panic!("{source}: {e}"));
            assert!(image.width > 0. && image.height > 0., "{source}");
            assert!(!image.svg.contains("width=\"100%\""), "{source}");
        }
    }

    #[test]
    fn dark_palette_colors_reach_the_svg() {
        for source in ["flowchart LR\n  A --> B", "sequenceDiagram\n  A-)B: async"] {
            let image = render_mermaid(source, Some(&DARK)).expect("render");
            let svg = image.svg.to_ascii_lowercase();
            assert!(svg.contains("#e0e0e0"), "{source}");
            assert!(!svg.contains("#ececff"), "{source}");
        }
    }

    #[test]
    fn unsupported_diagrams_and_garbage_are_errors() {
        assert!(matches!(
            render_mermaid("pie title x\n  \"a\" : 1", None),
            Err(MermaidError::Render(_))
        ));
        assert!(render_mermaid("这不是图表", None).is_err());
        assert_eq!(
            render_mermaid(&"a".repeat(70_000), None),
            Err(MermaidError::TooLong)
        );
    }

    #[test]
    fn percentage_width_is_replaced_with_view_box_pixels() {
        let svg = r#"<svg id="m" width="100%" style="max-width: 450px;" viewBox="-50 -10 450 263"><g/></svg>"#;
        let image = with_pixel_size(svg.to_string()).expect("size");
        assert_eq!((image.width, image.height), (450., 263.));
        assert!(
            image
                .svg
                .starts_with(r#"<svg width="450" height="263" id="m" style="#)
        );
        assert!(image.svg.ends_with("<g/></svg>"));
    }

    #[test]
    fn pixel_size_attributes_are_kept() {
        let svg = r#"<svg viewBox="0 0 10 10" stroke-width="2" width="120px" height="80"></svg>"#;
        let image = with_pixel_size(svg.to_string()).expect("size");
        assert_eq!((image.width, image.height), (120., 80.));
        assert_eq!(image.svg, svg);
        assert_eq!(
            with_pixel_size("<svg viewBox=\"0 0 0 5\"></svg>".into()),
            Err(MermaidError::NoSize)
        );
    }
}
