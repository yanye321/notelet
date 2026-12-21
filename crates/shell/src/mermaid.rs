//! Mermaid 插件：把 ` ```mermaid ` 代码块画成流程图或时序图。
//!
//! 排版在 `notelet_core::mermaid`（精简引擎，只支持流程图与时序图）。源码在解析阶段渲染，
//! 失败（不支持的图种、语法错误）时不接管，TextView 照常显示成代码块。
//! 精简引擎输出的是写死的浅色配色，暗色主题在显示时换成跟随主题的颜色。

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::text::{MarkdownNode, MarkdownParseContext, MarkdownPlugin, markdown_ast};
use gpui_kit::{
    App, Hsla, Image, ImageFormat, ImageSource, IntoElement, ObjectFit, ParentElement as _,
    Styled as _, StyledImage as _, Window, div, img, px,
};
use notelet_core::mermaid::{MermaidImage, Palette, recolor, render_mermaid};

const NODE_NAME: &str = "mermaid";
/// 缓存里最多放这么多张图，满了整体清空。
const CACHE_LIMIT: usize = 64;

/// 解析阶段渲染好的图表。
struct Diagram(MermaidImage);

/// ` ```mermaid ` 代码块。
pub struct MermaidPlugin;

impl MarkdownPlugin for MermaidPlugin {
    fn is_block(&self) -> bool {
        true
    }

    fn name(&self) -> &str {
        NODE_NAME
    }

    fn parse(
        &self,
        node: &markdown_ast::Node,
        cx: &MarkdownParseContext<'_>,
    ) -> Option<MarkdownNode> {
        let markdown_ast::Node::Code(code) = node else {
            return None;
        };
        if !code
            .lang
            .as_deref()
            .is_some_and(|lang| lang.eq_ignore_ascii_case("mermaid"))
        {
            return None;
        }

        let image = render_mermaid(&code.value).ok()?;

        Some(
            MarkdownNode::new(NODE_NAME, Diagram(image))
                .text(code.value.clone())
                .markdown(cx.node_source(node).unwrap_or(&code.value).to_string()),
        )
    }

    fn render(&self, node: &MarkdownNode, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let Some(Diagram(diagram)) = node.data::<Diagram>() else {
            return div().into_any_element();
        };

        // 缩放预览时周围文字的字号会变，图表按同样的比例放大缩小。
        let text = window.text_style();
        let font_px = f32::from(text.font_size.to_pixels(window.rem_size()));
        let factor = font_px / f32::from(cx.theme().font_size).max(1.);

        let palette = cx.theme().mode.is_dark().then(|| {
            let theme = cx.theme();
            palette_from(theme.background, theme.foreground, theme.primary)
        });
        let source = cached_image(node.as_text(), diagram, palette);

        div()
            .w_full()
            .flex()
            .justify_center()
            .py_2()
            .child(
                img(ImageSource::Image(source))
                    .w(px(diagram.width * factor))
                    .h(px(diagram.height * factor))
                    .max_w_full()
                    .object_fit(ObjectFit::Contain),
            )
            .into_any_element()
    }
}

/// 从主题色算出暗色配色：节点填充与连线标签底色是背景向前景靠一点。
fn palette_from(background: Hsla, foreground: Hsla, accent: Hsla) -> Palette {
    let rgb = |color: Hsla| {
        let rgb = color.to_rgb();
        [rgb.r, rgb.g, rgb.b]
    };
    let (bg, fg, accent) = (rgb(background), rgb(foreground), rgb(accent));
    let mix = |toward: [f32; 3], amount: f32| {
        let channel =
            |i: usize| ((bg[i] + (toward[i] - bg[i]) * amount).clamp(0., 1.) * 255.).round() as u8;
        [channel(0), channel(1), channel(2)]
    };
    let solid = |color: [f32; 3]| color.map(|c| (c.clamp(0., 1.) * 255.).round() as u8);

    Palette {
        text: solid(fg),
        node_fill: mix(accent, 0.22),
        node_stroke: solid(accent),
        label_fill: mix(fg, 0.16),
    }
}

/// 图表源码与配色对应的图片。
type ImageCache = HashMap<(String, Option<Palette>), Arc<Image>>;

/// 按图表源码与配色缓存解码后的图片，没有就换色并建出来。
fn cached_image(source: &str, diagram: &MermaidImage, palette: Option<Palette>) -> Arc<Image> {
    static CACHE: OnceLock<Mutex<ImageCache>> = OnceLock::new();

    let build = || {
        let svg = match &palette {
            Some(palette) => recolor(&diagram.svg, palette),
            None => diagram.svg.clone(),
        };

        Arc::new(Image::from_bytes(ImageFormat::Svg, svg.into_bytes()))
    };
    let Ok(mut cache) = CACHE.get_or_init(Default::default).lock() else {
        return build();
    };
    if cache.len() >= CACHE_LIMIT {
        cache.clear();
    }

    cache
        .entry((source.to_string(), palette))
        .or_insert_with(build)
        .clone()
}
