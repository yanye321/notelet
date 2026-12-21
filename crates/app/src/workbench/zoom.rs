//! 编辑区缩放：只改编辑区（等宽）字体的大小，只在本次运行有效，不写回设置。
//!
//! 入口：快捷键与命令面板（放大、缩小、重置），按住 Ctrl（macOS 上是 ⌘）滚动滚轮，
//! 以及状态信息里的百分比，点开是带拖动条的小浮窗。

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::popover::Popover;
use gpui_kit::component::slider::{Slider, SliderEvent, SliderState};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, IconName, Sizable as _, Theme, h_flex, v_flex,
};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, DispatchPhase, Entity, IntoElement,
    ParentElement as _, ScrollDelta, ScrollEvent, SharedString, Styled as _, Subscription, Window,
    canvas, div, px,
};
use notelet_core::settings::Settings;

use super::{Workbench, ZoomIn, ZoomOut, ZoomReset};

/// 缩放范围与每一档的步长，百分比。
pub(super) const ZOOM_MIN: u32 = 50;
pub(super) const ZOOM_MAX: u32 = 300;
pub(super) const ZOOM_STEP: u32 = 10;
pub(super) const ZOOM_DEFAULT: u32 = 100;
/// 触控板按像素滚动：累计到这么多像素算一档。
const WHEEL_PIXELS_PER_STEP: f32 = 40.;

/// 缩放的状态。拖动条随主视图一起创建，浮窗每次打开都用它。
pub(super) struct ZoomState {
    pub(super) percent: u32,
    /// 触控板滚动还没攒够一档的像素。
    wheel_pixels: f32,
    slider: Entity<SliderState>,
    _slider_events: Subscription,
}

impl ZoomState {
    pub(super) fn new(window: &mut Window, cx: &mut Context<Workbench>) -> Self {
        let slider = cx.new(|_| {
            SliderState::new()
                .min(ZOOM_MIN as f32)
                .max(ZOOM_MAX as f32)
                .step(ZOOM_STEP as f32)
                .default_value(ZOOM_DEFAULT as f32)
        });
        let subscription = cx.subscribe_in(
            &slider,
            window,
            |this: &mut Workbench, _, event: &SliderEvent, window, cx| {
                let (SliderEvent::Change(value) | SliderEvent::Release(value)) = event;
                this.set_zoom(value.start().round() as u32, window, cx);
            },
        );
        Self {
            percent: ZOOM_DEFAULT,
            wheel_pixels: 0.,
            slider,
            _slider_events: subscription,
        }
    }
}

/// 编辑区字体的实际大小：设置里的字号（与 [`super::apply_settings`] 一样限制在 8–48）乘缩放比例。
pub(super) fn editor_font_size(base: f32, percent: u32) -> f32 {
    base.clamp(8.0, 48.0) * percent as f32 / 100.
}

/// 按缩放比例设置编辑区字体。改了设置里的字号后也要重新调用，否则会回到 100%。
pub(super) fn apply_editor_zoom(settings: &Settings, percent: u32, cx: &mut App) {
    let size = editor_font_size(settings.font_size, percent);
    Theme::update(cx, |theme| theme.mono_font_size = px(size));
}

impl Workbench {
    pub(super) fn set_zoom(&mut self, percent: u32, window: &mut Window, cx: &mut Context<Self>) {
        let percent = percent.clamp(ZOOM_MIN, ZOOM_MAX);
        if percent == self.zoom.percent {
            return;
        }

        self.zoom.percent = percent;
        apply_editor_zoom(&self.settings, percent, cx);
        self.apply_preview_zoom(cx);
        self.zoom.slider.update(cx, |slider, cx| {
            slider.set_value(percent as f32, window, cx)
        });
        window.refresh();
        cx.notify();
    }

    /// 把当前缩放比例交给预览。新建的预览也要调用，否则会回到 100%。
    pub(super) fn apply_preview_zoom(&mut self, cx: &mut Context<Self>) {
        let Some((_, preview)) = &self.preview else {
            return;
        };
        let scale = self.zoom.percent as f32 / 100.;
        preview.update(cx, |preview, cx| preview.set_scale(scale, cx));
    }

    /// 按档缩放：正数放大，负数缩小。不在档上时（如拖到 155%）先对齐到档。
    fn step_zoom(&mut self, steps: i32, window: &mut Window, cx: &mut Context<Self>) {
        let current = self.zoom.percent as i32;
        let step = ZOOM_STEP as i32;
        let aligned = if steps > 0 {
            current.div_euclid(step) * step
        } else {
            (current + step - 1).div_euclid(step) * step
        };
        let next = (aligned + steps * step).clamp(ZOOM_MIN as i32, ZOOM_MAX as i32);
        self.set_zoom(next as u32, window, cx);
    }

    pub(super) fn on_zoom_in(&mut self, _: &ZoomIn, window: &mut Window, cx: &mut Context<Self>) {
        self.step_zoom(1, window, cx);
    }

    pub(super) fn on_zoom_out(&mut self, _: &ZoomOut, window: &mut Window, cx: &mut Context<Self>) {
        self.step_zoom(-1, window, cx);
    }

    pub(super) fn on_zoom_reset(
        &mut self,
        _: &ZoomReset,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_zoom(ZOOM_DEFAULT, window, cx);
    }

    /// 按住 Ctrl 滚动滚轮。滚轮一格一档；触控板按像素累计，攒够一档才缩放。
    fn on_zoom_wheel(&mut self, event: &ScrollEvent, window: &mut Window, cx: &mut Context<Self>) {
        let steps = match event.delta {
            ScrollDelta::Lines(lines) => {
                self.zoom.wheel_pixels = 0.;
                if lines.y > 0. {
                    1
                } else if lines.y < 0. {
                    -1
                } else {
                    0
                }
            }
            ScrollDelta::Pixels(pixels) => {
                self.zoom.wheel_pixels += f32::from(pixels.y);
                let steps = (self.zoom.wheel_pixels / WHEEL_PIXELS_PER_STEP).trunc();
                self.zoom.wheel_pixels -= steps * WHEEL_PIXELS_PER_STEP;
                steps as i32
            }
        };
        if steps != 0 {
            self.step_zoom(steps, window, cx);
        }
    }

    /// 铺在编辑器上面的一层，在编辑器自己滚动之前拦下按住 Ctrl 的滚轮。设置里关掉时不放。
    pub(super) fn render_zoom_wheel_layer(&self, cx: &Context<Self>) -> Option<AnyElement> {
        if !self.settings.wheel_zoom {
            return None;
        }

        let weak = cx.entity().downgrade();
        let layer = canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let weak = weak.clone();
                window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
                    if phase != DispatchPhase::Capture
                        || !bounds.contains(&event.position)
                        || !event.modifiers.secondary(cx)
                    {
                        return;
                    }
                    cx.stop_propagation();
                    weak.update(cx, |this, cx| this.on_zoom_wheel(event, window, cx))
                        .ok();
                });
            },
        )
        .absolute()
        .inset_0();
        Some(layer.into_any_element())
    }

    /// 状态信息里的缩放比例，点开是带拖动条的小浮窗。
    pub(super) fn render_zoom_button(&self, cx: &mut Context<Self>) -> AnyElement {
        let entity = cx.entity();
        let slider = self.zoom.slider.clone();
        let tooltip = SharedString::from(self.t("status.zoom_tooltip"));
        let title = SharedString::from(self.t("status.zoom"));
        let reset = SharedString::from(self.t("command.zoom_reset"));
        let (zoom_in, zoom_out) = (self.t("command.zoom_in"), self.t("command.zoom_out"));

        Popover::new("status-zoom-popover")
            .anchor(gpui_kit::Anchor::BottomRight)
            .trigger(
                Button::new("status-zoom")
                    .ghost()
                    .xsmall()
                    .label(format!("{}%", self.zoom.percent))
                    .tooltip(tooltip),
            )
            .content(move |_, window, cx| {
                let percent = entity.read(cx).zoom.percent;
                let muted = cx.theme().muted_foreground;
                let step = |id: &'static str, icon: IconName, label: &str, steps: i32| {
                    let entity = entity.clone();
                    Button::new(id)
                        .icon(icon)
                        .ghost()
                        .xsmall()
                        .tooltip(SharedString::from(label.to_string()))
                        .on_click(move |_, window, cx| {
                            entity.update(cx, |this, cx| this.step_zoom(steps, window, cx));
                        })
                };
                let reset_entity = entity.clone();
                let _ = window;
                v_flex()
                    .w(px(240.))
                    .gap_2()
                    .child(
                        h_flex()
                            .justify_between()
                            .text_sm()
                            .child(title.clone())
                            .child(div().text_color(muted).child(format!("{percent}%"))),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .child(step("zoom-out", IconName::Minus, &zoom_out, -1))
                            .child(div().flex_1().child(Slider::new(&slider)))
                            .child(step("zoom-in", IconName::Plus, &zoom_in, 1)),
                    )
                    .child(
                        Button::new("zoom-reset")
                            .ghost()
                            .xsmall()
                            .label(reset.clone())
                            .disabled(percent == ZOOM_DEFAULT)
                            .on_click(move |_, window, cx| {
                                reset_entity
                                    .update(cx, |this, cx| this.set_zoom(ZOOM_DEFAULT, window, cx));
                            }),
                    )
            })
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::editor_font_size;

    #[test]
    fn editor_font_size_scales_the_clamped_base() {
        assert_eq!(editor_font_size(14., 100), 14.);
        assert_eq!(editor_font_size(14., 150), 21.);
        assert_eq!(editor_font_size(14., 50), 7.);
        assert_eq!(editor_font_size(100., 100), 48., "字号先限制在 8–48");
    }
}
