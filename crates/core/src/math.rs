//! 数学公式：LaTeX 转 SVG。纯函数，不依赖 UI；预览负责缓存与显示。
//!
//! 只支持数学模式（`$…$`、`$$…$$` 里的内容）。不认识的命令、文本模式与 TikZ 会报错，由调用方退回显示原文。

use std::sync::OnceLock;

use latex_rust::MathStyle;
use latex_rust::{Color, Dim, MathFont, SvgOptions, layout, parse, render_svg_with_metrics};
use thiserror::Error;

/// 一个公式渲染后的结果，尺寸单位是像素。
#[derive(Debug, Clone, PartialEq)]
pub struct MathImage {
    /// 自包含的 SVG 文本，字形已转成路径，颜色已写入。
    pub svg: String,
    pub width: f32,
    pub height: f32,
    /// 从图片顶部到公式基线的距离，行内公式据此与文字基线对齐。
    pub baseline: f32,
}

/// 公式渲染失败的原因。
#[derive(Debug, Error, PartialEq, Eq)]
pub enum MathError {
    #[error("公式无法解析：{0}")]
    Invalid(String),
    #[error("数学字体不可用")]
    Font,
}

/// SVG 的单位是点（pt），1 pt = 4/3 px。按像素给字号时先换成点，输出的尺寸再换回像素。
const PX_PER_PT: f32 = 4. / 3.;

/// 图片底部多留的高度，占字号的比例。
const DESCENT_PAD: f32 = 0.25;

/// 公式文本的长度上限。再长的多半不是公式，也避免排版占用过多时间。
const MAX_LATEX_BYTES: usize = 8 * 1024;

/// 把 LaTeX 数学公式渲染成 SVG。
///
/// `font_px` 是周围文字的字号（像素），`display` 为 `true` 时用块级公式的排版（分数、求和上下限更大），
/// `color` 是 RGB 前景色。
pub fn render_math(
    latex: &str,
    font_px: f32,
    display: bool,
    color: [u8; 3],
) -> Result<MathImage, MathError> {
    if latex.len() > MAX_LATEX_BYTES {
        return Err(MathError::Invalid("too long".into()));
    }
    let font = math_font()?;
    let ast = parse(latex.trim()).map_err(|error| MathError::Invalid(error.to_string()))?;
    let style = if display {
        MathStyle::Display
    } else {
        MathStyle::Text
    };
    let tree = layout(&ast, font, style).map_err(|error| MathError::Invalid(error.to_string()))?;

    let size_pt = (font_px / PX_PER_PT).clamp(1., 400.);
    let options = SvgOptions {
        font_size_pt: Dim::parse(&format!("{size_pt:.3}")),
        color: Color::rgb(color[0], color[1], color[2]),
        display,
    };
    let image = render_svg_with_metrics(&tree, font, &options)
        .map_err(|error| MathError::Invalid(error.to_string()))?;

    let pt = |dim: &Dim| dim.to_dec_string().parse::<f32>().unwrap_or(0.);
    let (width_pt, height_pt, baseline_pt) = (
        pt(&image.width_pt),
        pt(&image.height_pt),
        pt(&image.baseline_pt),
    );
    // 底部留出一点余量：基线几乎贴着图片底边时（如 =b），预览会把整个公式退回成文字。
    let height_padded = height_pt + size_pt * DESCENT_PAD;
    Ok(MathImage {
        width: width_pt * PX_PER_PT,
        height: height_padded * PX_PER_PT,
        baseline: baseline_pt * PX_PER_PT,
        svg: with_viewport(&image.svg, width_pt, height_padded),
    })
}

/// 把 SVG 根元素的宽高与 viewBox 换成给定的尺寸（单位 pt，viewBox 与宽高同数值）。
fn with_viewport(svg: &str, width: f32, height: f32) -> String {
    let Some(start) = svg.find("<svg ") else {
        return svg.to_string();
    };
    let Some(len) = svg[start..].find('>') else {
        return svg.to_string();
    };
    let tag = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{width}pt\" height=\"{height}pt\" viewBox=\"0 0 {width} {height}\">"
    );

    format!("{}{}{}", &svg[..start], tag, &svg[start + len + 1..])
}

/// 内嵌的 STIX Two Math，第一次用到时解析，之后复用。
fn math_font() -> Result<&'static MathFont, MathError> {
    static FONT: OnceLock<Option<MathFont>> = OnceLock::new();

    FONT.get_or_init(|| MathFont::stix_two_math().ok())
        .as_ref()
        .ok_or(MathError::Font)
}

#[cfg(test)]
mod tests {
    use super::{MathError, render_math};

    #[test]
    fn renders_a_fraction_with_metrics() {
        let image = render_math(r"\frac{1}{2}", 16., false, [0, 0, 0]).expect("render");
        assert!(image.svg.contains("<svg"));
        assert!(image.width > 0. && image.height > 0.);
        assert!(image.baseline > 0. && image.baseline <= image.height);
    }

    #[test]
    fn size_follows_the_font_size() {
        let small = render_math("x^2", 12., false, [0, 0, 0]).expect("small");
        let large = render_math("x^2", 24., false, [0, 0, 0]).expect("large");
        assert!((large.width / small.width - 2.).abs() < 0.05);
    }

    #[test]
    fn color_is_written_into_the_svg() {
        let image = render_math("x", 16., false, [255, 0, 0]).expect("render");
        assert!(image.svg.to_lowercase().contains("#ff0000") || image.svg.contains("255"));
    }

    #[test]
    fn plain_equation_renders() {
        let r = render_math("E=mc^2", 16., false, [0, 0, 0]);
        assert!(r.is_ok(), "{r:?}");
    }

    #[test]
    fn invalid_input_is_an_error() {
        assert!(matches!(
            render_math(r"\notacommand{", 16., false, [0, 0, 0]),
            Err(MathError::Invalid(_))
        ));
        assert!(render_math(&"x".repeat(9000), 16., false, [0, 0, 0]).is_err());
    }
}
