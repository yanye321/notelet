//! 小窗模式：同一个窗口缩成便签大小，只显示当前标签的正文，默认置顶。再切回来时恢复原来的位置与大小。
//!
//! 只有一个窗口（见 `docs/requirements.md`），小窗是这个窗口的另一种样子，不是新窗口。
//! macOS 上左侧仍有红绿灯，小窗标题栏不再放自己的关闭按钮。

use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{
    ActiveTheme as _, Icon, IconName, Selectable as _, Sizable as _, TitleBar, h_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Bounds, Context, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, Styled as _, Window, WindowBounds, div, point, px, size,
};

use super::{ToggleMini, ToggleMiniPin, Workbench};

/// 小窗的大小，以及和原窗口右上角的距离。
const MINI_WIDTH: f32 = 360.;
const MINI_HEIGHT: f32 = 440.;
const MINI_MARGIN: f32 = 24.;
const MINI_TITLE_HEIGHT: f32 = 34.;

/// 进入小窗前的窗口状态。
#[derive(Debug, Clone, Copy)]
pub(super) struct MiniState {
    /// 退出小窗时恢复成这样；也是保存会话时记下的窗口位置。
    pub restore: WindowBounds,
    pub pinned: bool,
}

impl Workbench {
    pub fn on_toggle_mini(&mut self, _: &ToggleMini, window: &mut Window, cx: &mut Context<Self>) {
        if self.mini.is_some() {
            self.exit_mini(window, cx);
        } else {
            self.enter_mini(window, cx);
        }
    }

    pub(super) fn on_toggle_mini_pin(
        &mut self,
        _: &ToggleMiniPin,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(mini) = &mut self.mini else {
            return;
        };
        mini.pinned = !mini.pinned;
        crate::window_ops::set_topmost(window, mini.pinned, cx);
        cx.notify();
    }

    fn enter_mini(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let restore = window.window_bounds();
        self.settings_open = false;
        self.compare = None;
        self.mini = Some(MiniState {
            restore,
            pinned: true,
        });

        // 放在原窗口的右上角，超出屏幕时挪回来。
        let current = restore.get_bounds();
        let mut origin = point(
            current.origin.x + current.size.width - px(MINI_WIDTH + MINI_MARGIN),
            current.origin.y + px(MINI_MARGIN * 2.),
        );
        if let Some(display) = window.display(cx) {
            let screen = display.visible_bounds();
            origin.x = origin
                .x
                .min(screen.origin.x + screen.size.width - px(MINI_WIDTH))
                .max(screen.origin.x);
            origin.y = origin
                .y
                .min(screen.origin.y + screen.size.height - px(MINI_HEIGHT))
                .max(screen.origin.y);
        }
        let bounds = Bounds::new(origin, size(px(MINI_WIDTH), px(MINI_HEIGHT)));
        crate::window_ops::place(window, bounds, false, true, cx);
        self.focus_content(window, cx);
        cx.notify();
    }

    fn exit_mini(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mini) = self.mini.take() else {
            return;
        };
        let maximized = matches!(mini.restore, WindowBounds::Maximized(_));
        crate::window_ops::place(window, mini.restore.get_bounds(), maximized, false, cx);
        self.focus_content(window, cx);
        cx.notify();
    }

    /// 小窗的标题栏：当前标签的名字（可拖动窗口）、置顶开关、退出小窗、关闭。
    pub(super) fn render_mini_title_bar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let pinned = self.mini.is_some_and(|mini| mini.pinned);
        let title: SharedString = self
            .session
            .active_tab()
            .map(|tab| self.display_title(tab))
            .unwrap_or_default()
            .into();
        let button = |id: &'static str, icon: Icon, key: &str| {
            Button::new(id)
                .icon(icon)
                .ghost()
                .small()
                .tooltip(SharedString::from(self.t(key)))
        };

        let pin_entity = cx.entity();
        let exit_entity = cx.entity();
        let close_entity = cx.entity();
        let pin = button(
            "mini-pin",
            Icon::new(if pinned { Lucide::PinOff } else { Lucide::Pin }),
            if pinned { "mini.unpin" } else { "mini.pin" },
        )
        .selected(pinned)
        .on_click(move |_, window, cx| {
            pin_entity.update(cx, |this, cx| {
                this.on_toggle_mini_pin(&ToggleMiniPin, window, cx)
            });
        });
        let exit = button("mini-exit", Icon::new(Lucide::Maximize2), "mini.exit").on_click(
            move |_, window, cx| {
                exit_entity.update(cx, |this, cx| this.exit_mini(window, cx));
            },
        );
        // 和点系统关闭按钮一样：先按「关闭窗口时」的设置处理，真要关才关。
        let close = button("mini-close", Icon::new(IconName::Close), "mini.close").on_click(
            move |_, window, cx| {
                let close = close_entity.update(cx, |this, cx| this.should_close(window, cx));
                if close {
                    window.remove_window();
                }
            },
        );

        let theme = cx.theme();
        TitleBar::new()
            .window_controls(false)
            .h(px(MINI_TITLE_HEIGHT))
            .border_b_0()
            .child(
                h_flex()
                    .size_full()
                    .pr_1()
                    .gap_0p5()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .text_sm()
                            .text_color(theme.foreground)
                            .child(title),
                    )
                    .child(div().occlude().child(pin))
                    .child(div().occlude().child(exit))
                    .when(!cfg!(target_os = "macos"), |bar| {
                        bar.child(div().occlude().child(close))
                    }),
            )
    }

    /// 标题栏上进入小窗的按钮。
    pub(super) fn render_mini_button(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut tooltip = self.t("command.toggle_mini");
        if let Some(shortcut) = super::settings_page::shortcut_text(&ToggleMini, cx) {
            tooltip.push_str(&format!(" ({shortcut})"));
        }
        let entity = cx.entity();
        Button::new("enter-mini")
            .icon(Icon::new(Lucide::PictureInPicture2))
            .ghost()
            .small()
            .tooltip(SharedString::from(tooltip))
            .on_click(move |_, window, cx| {
                entity.update(cx, |this, cx| this.on_toggle_mini(&ToggleMini, window, cx));
            })
            .into_any_element()
    }
}
