//! 数学公式插件：把 Markdown 里的 `$…$`（行内）与 `$$…$$`（块）画成 SVG 图片。
//!
//! 排版在 `notelet_core::math`；这里负责接入 TextView 的插件机制、按公式缓存，以及颜色与字号跟随周围文字。
//! 写错的公式不渲染，退回显示原文。

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use gpui_kit::component::text::{
    InlineElement, InlineRenderContext, MarkdownNode, MarkdownParseContext, MarkdownPlugin,
    markdown_ast,
};
use gpui_kit::{
    AnyElement, App, Hsla, Image, ImageFormat, ImageSource, IntoElement, ParentElement as _,
    Styled as _, Window, div, img, px,
};
use notelet_core::math::{MathImage, render_math};

const INLINE_NAME: &str = "math_inline";
const BLOCK_NAME: &str = "math_block";
/// 缓存里最多放这么多个公式，满了整体清空，免得长文档反复编辑时一直涨。
const CACHE_LIMIT: usize = 256;

/// 一个公式的 LaTeX 源码。
struct Formula(String);

/// 行内公式 `$…$`。
pub struct InlineMathPlugin;

/// 块公式 `$$…$$`。
pub struct BlockMathPlugin;

impl MarkdownPlugin for InlineMathPlugin {
    fn name(&self) -> &str {
        INLINE_NAME
    }

    fn parse(
        &self,
        node: &markdown_ast::Node,
        cx: &MarkdownParseContext<'_>,
    ) -> Option<MarkdownNode> {
        let markdown_ast::Node::InlineMath(math) = node else {
            return None;
        };

        Some(
            MarkdownNode::new(INLINE_NAME, Formula(math.value.clone()))
                .text(math.value.clone())
                .markdown(cx.node_source(node).unwrap_or(&math.value).to_string()),
        )
    }

    fn render_inline(
        &self,
        node: &MarkdownNode,
        context: &InlineRenderContext,
        _window: &mut Window,
        _cx: &mut App,
    ) -> Option<InlineElement> {
        let formula = node.data::<Formula>()?;
        let rendered = cached(
            &formula.0,
            f32::from(context.font_size()),
            false,
            context.text_style().color,
        )?;

        Some(
            InlineElement::new(formula_image(&rendered)).with_baseline(px(rendered.image.baseline)),
        )
    }
}

impl MarkdownPlugin for BlockMathPlugin {
    fn is_block(&self) -> bool {
        true
    }

    fn name(&self) -> &str {
        BLOCK_NAME
    }

    fn parse(
        &self,
        node: &markdown_ast::Node,
        cx: &MarkdownParseContext<'_>,
    ) -> Option<MarkdownNode> {
        let markdown_ast::Node::Math(math) = node else {
            return None;
        };

        Some(
            MarkdownNode::new(BLOCK_NAME, Formula(math.value.clone()))
                .text(math.value.clone())
                .markdown(cx.node_source(node).unwrap_or(&math.value).to_string()),
        )
    }

    fn render(&self, node: &MarkdownNode, window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let text = window.text_style();
        let font_px = f32::from(text.font_size.to_pixels(window.rem_size()));
        let color = text.color;
        let rendered = node
            .data::<Formula>()
            .and_then(|formula| cached(&formula.0, font_px, true, color));

        match rendered {
            Some(rendered) => div()
                .w_full()
                .flex()
                .justify_center()
                .py_2()
                .child(formula_image(&rendered))
                .into_any_element(),
            // 写错的公式显示原文，方便对照修改。
            None => div().child(node.as_text().to_string()).into_any_element(),
        }
    }
}

/// 渲染好的公式：SVG 解码成的图片和尺寸。
#[derive(Clone)]
struct Rendered {
    image: MathImage,
    source: Arc<Image>,
}

fn formula_image(rendered: &Rendered) -> AnyElement {
    img(ImageSource::Image(rendered.source.clone()))
        .w(px(rendered.image.width))
        .h(px(rendered.image.height))
        .into_any_element()
}

/// 缓存键：公式、字号（像素，取整到 0.1）、块级与否、颜色。
type Key = (String, u32, bool, [u8; 3]);

/// 取公式的渲染结果，没有就渲染并记下。失败也记下，免得每帧重试。
fn cached(latex: &str, font_px: f32, display: bool, color: Hsla) -> Option<Rendered> {
    static CACHE: OnceLock<Mutex<HashMap<Key, Option<Rendered>>>> = OnceLock::new();

    let rgb = color.to_rgb();
    let channel = |value: f32| (value.clamp(0., 1.) * 255.).round() as u8;
    let rgb = [channel(rgb.r), channel(rgb.g), channel(rgb.b)];
    let key: Key = (
        latex.to_string(),
        (font_px * 10.).round() as u32,
        display,
        rgb,
    );

    let mut cache = CACHE.get_or_init(Default::default).lock().ok()?;
    if let Some(found) = cache.get(&key) {
        return found.clone();
    }
    if cache.len() >= CACHE_LIMIT {
        cache.clear();
    }

    let rendered = render_math(latex, font_px, display, rgb)
        .ok()
        .map(|image| Rendered {
            source: Arc::new(Image::from_bytes(
                ImageFormat::Svg,
                image.svg.clone().into_bytes(),
            )),
            image,
        });
    cache.insert(key, rendered.clone());

    rendered
}
