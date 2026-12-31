//! Mermaid 插件：把 ` ```mermaid ` 代码块画成流程图或时序图。
//!
//! 排版在 `notelet_core::mermaid`（只支持流程图与时序图）。源码在解析阶段按浅色配色渲染，
//! 失败（不支持的图种、语法错误）时不接管，TextView 照常显示成代码块。
//! 暗色主题在第一次显示时按主题色重新渲染一遍（一张图不到 1 ms），结果按源码与配色缓存。

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::text::{MarkdownNode, MarkdownParseContext, MarkdownPlugin, markdown_ast};
use gpui_kit::{
    App, Hsla, Image, ImageFormat, ImageSource, IntoElement, ObjectFit, ParentElement as _,
    Styled as _, StyledImage as _, Window, div, img, px,
};
use notelet_core::mermaid::{MermaidImage, Palette, render_mermaid};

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

        let image = render_mermaid(&code.value, None).ok()?;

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

        let theme = cx.theme();
        let palette = theme.mode.is_dark().then(|| Palette {
            canvas: rgb(theme.background),
            surface: mix(theme.background, theme.primary, 0.22),
            text: rgb(theme.foreground),
            accent: rgb(theme.primary),
            warning: rgb(theme.warning),
            danger: rgb(theme.danger),
        });
        let shown = cached_image(node.as_text(), diagram, palette);

        div()
            .w_full()
            .flex()
            .justify_center()
            .py_2()
            .child(
                img(ImageSource::Image(shown.image.clone()))
                    .w(px(shown.width * factor))
                    .h(px(shown.height * factor))
                    .max_w_full()
                    .object_fit(ObjectFit::Contain),
            )
            .into_any_element()
    }
}

fn rgb(color: Hsla) -> [u8; 3] {
    let rgb = color.to_rgb();
    let channel = |c: f32| (c.clamp(0., 1.) * 255.).round() as u8;

    [channel(rgb.r), channel(rgb.g), channel(rgb.b)]
}

/// 从 `from` 向 `toward` 靠 `amount`（0 到 1）。
fn mix(from: Hsla, toward: Hsla, amount: f32) -> [u8; 3] {
    let (from, toward) = (rgb(from), rgb(toward));
    let channel = |i: usize| {
        (f32::from(from[i]) + (f32::from(toward[i]) - f32::from(from[i])) * amount).round() as u8
    };

    [channel(0), channel(1), channel(2)]
}

/// 要显示的图片与它的尺寸。暗色图按主题字号重新排版，尺寸可能和解析阶段的浅色图不同。
struct Shown {
    image: Arc<Image>,
    width: f32,
    height: f32,
}

/// 图表源码与配色对应的图片。
type ImageCache = HashMap<(String, Option<Palette>), Arc<Shown>>;

/// 按图表源码与配色缓存解码后的图片。暗色图没有就按配色重新渲染，失败时退回浅色图。
fn cached_image(source: &str, diagram: &MermaidImage, palette: Option<Palette>) -> Arc<Shown> {
    static CACHE: OnceLock<Mutex<ImageCache>> = OnceLock::new();

    let build = || {
        let themed = palette.and_then(|palette| {
            render_mermaid(source, Some(&palette))
                .inspect_err(|error| log::warn!("暗色 Mermaid 图渲染失败：{error}"))
                .ok()
        });
        let image = themed.as_ref().unwrap_or(diagram);

        Arc::new(Shown {
            image: Arc::new(Image::from_bytes(
                ImageFormat::Svg,
                image.svg.clone().into_bytes(),
            )),
            width: image.width,
            height: image.height,
        })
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
