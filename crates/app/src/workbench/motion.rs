//! 标签的过渡动画：新标签淡入并轻微上浮，切换标签时活动背景淡入，悬停背景淡入淡出。
//!
//! 动画只在过渡期间请求帧，结束后不再出帧，空闲 CPU 不受影响。设置里打开「减少动效」时全部关闭。

use std::time::Duration;

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Animation, AnimationExt as _, AnyElement, Context, ElementId, Hsla, IntoElement,
    ParentElement as _, SharedString, Styled as _, div, ease_out_quint, px,
};
use notelet_core::session::TabId;

use super::{Workbench, style};

/// 新标签出现、切换活动标签、悬停的过渡时长。
const ENTER: Duration = Duration::from_millis(180);
const SWITCH: Duration = Duration::from_millis(150);
const HOVER: Duration = Duration::from_millis(120);
/// 新标签上浮的距离。
const ENTER_RISE: f32 = 5.;
/// 创建后多久内算「新标签」，只有新标签有出现动画，启动时恢复的标签没有。
const NEW_TAB_WINDOW: chrono::TimeDelta = chrono::TimeDelta::seconds(1);

/// 标签条上的一个标签：会话里的标签，或设置页的标签。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum TabKey {
    Tab(TabId),
    Settings,
}

impl std::fmt::Display for TabKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Tab(id) => write!(f, "{id}"),
            Self::Settings => f.write_str("settings"),
        }
    }
}

/// 悬停与切换的状态，渲染时取一份快照。
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct TabMotionState {
    hover: Option<TabKey>,
    hover_epoch: usize,
    /// 刚移走鼠标、背景正在淡出的标签。
    unhover: Option<TabKey>,
    unhover_epoch: usize,
    active_epoch: usize,
}

impl TabMotionState {
    /// 鼠标进入或离开标签。返回是否需要重绘。
    fn set_hover(&mut self, id: TabKey, hovered: bool) -> bool {
        if hovered {
            if self.hover == Some(id) {
                return false;
            }
            if let Some(previous) = self.hover.replace(id) {
                self.unhover = Some(previous);
                self.unhover_epoch += 1;
            }
            self.hover_epoch += 1;
            return true;
        }
        if self.hover != Some(id) {
            return false;
        }
        self.hover = None;
        self.unhover = Some(id);
        self.unhover_epoch += 1;
        true
    }
}

/// 一个标签背景层需要的信息。
pub(super) struct TabBackground {
    pub id: TabKey,
    pub active: bool,
    pub surface: Hsla,
    pub chrome: Hsla,
    pub hover: Hsla,
}

/// 渲染标签时用的动画参数。
pub(super) struct TabMotion {
    state: TabMotionState,
    reduce: bool,
}

impl TabMotion {
    /// 标签的背景层：活动标签是纸面色并与下方相连，悬停时是淡底色。铺满标签，画在文字下面。
    pub(super) fn background(&self, bg: TabBackground) -> AnyElement {
        let layer = || div().absolute().inset_0().rounded_t(px(style::TAB_RADIUS));
        let key = |kind: &str, epoch: usize| {
            ElementId::Name(SharedString::from(format!("tab-{kind}-{}-{epoch}", bg.id)))
        };

        if bg.active {
            let layer = layer()
                .bg(bg.surface)
                .child(super::chrome::tab_flare(true, bg.surface, bg.chrome))
                .child(super::chrome::tab_flare(false, bg.surface, bg.chrome));
            // 启动后的第一个活动标签直接显示，不做淡入。
            if self.reduce || self.state.active_epoch == 0 {
                return layer.into_any_element();
            }
            return layer
                .with_animation(
                    key("active", self.state.active_epoch),
                    Animation::new(SWITCH).with_easing(ease_out_quint()),
                    |layer, progress| layer.opacity(progress),
                )
                .into_any_element();
        }

        let hovered = self.state.hover == Some(bg.id);
        if self.reduce {
            return layer()
                .when(hovered, |layer| layer.bg(bg.hover))
                .into_any_element();
        }
        if hovered {
            return layer()
                .bg(bg.hover)
                .with_animation(
                    key("hover", self.state.hover_epoch),
                    Animation::new(HOVER).with_easing(ease_out_quint()),
                    |layer, progress| layer.opacity(progress),
                )
                .into_any_element();
        }
        if self.state.unhover == Some(bg.id) {
            return layer()
                .bg(bg.hover)
                .with_animation(
                    key("unhover", self.state.unhover_epoch),
                    Animation::new(HOVER).with_easing(ease_out_quint()),
                    |layer, progress| layer.opacity(1. - progress),
                )
                .into_any_element();
        }
        layer().into_any_element()
    }

    /// 包住一个标签；刚创建的标签淡入并从下方轻微上浮。
    pub(super) fn enter(
        &self,
        id: TabId,
        created_at: chrono::DateTime<chrono::Utc>,
        tab: impl IntoElement,
    ) -> AnyElement {
        let wrapper = div().flex_none().relative().child(tab);
        let is_new = chrono::Utc::now() - created_at < NEW_TAB_WINDOW;
        if self.reduce || !is_new {
            return wrapper.into_any_element();
        }
        wrapper
            .with_animation(
                ElementId::Name(SharedString::from(format!("tab-enter-{id}"))),
                Animation::new(ENTER).with_easing(ease_out_quint()),
                |wrapper, progress| {
                    wrapper
                        .opacity(progress)
                        .top(px((1. - progress) * ENTER_RISE))
                },
            )
            .into_any_element()
    }
}

impl Workbench {
    pub(super) fn tab_motion(&self) -> TabMotion {
        TabMotion {
            state: self.tab_motion,
            reduce: self.settings.reduce_motion,
        }
    }

    pub(super) fn set_tab_hover(&mut self, id: TabKey, hovered: bool, cx: &mut Context<Self>) {
        if self.tab_motion.set_hover(id, hovered) {
            cx.notify();
        }
    }

    /// 活动标签变了：活动背景重新淡入。
    pub(super) fn note_tab_switch(&mut self) {
        self.tab_motion.active_epoch += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::{TabKey, TabMotionState};
    use notelet_core::session::TabId;

    #[test]
    fn hover_moves_and_leaves_a_fading_tab() {
        let (a, b) = (TabKey::Tab(TabId::generate()), TabKey::Settings);
        let mut state = TabMotionState::default();

        assert!(state.set_hover(a, true));
        assert!(!state.set_hover(a, true), "重复进入不重绘");
        assert!(state.set_hover(b, true));
        assert_eq!((state.hover, state.unhover), (Some(b), Some(a)));

        assert!(!state.set_hover(a, false), "离开的不是当前悬停的标签");
        assert!(state.set_hover(b, false));
        assert_eq!((state.hover, state.unhover), (None, Some(b)));
    }
}
