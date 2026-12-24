//! 两标签对比：用 `notelet-core::diff` 生成统一格式补丁，交给 gpui-kit 的 Diff 只读展示。
//! 对比是一次性快照，不随编辑更新；切换标签即关闭。

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::diff::{Diff, DiffFile, DiffMode, DiffState};
use gpui_kit::component::{ActiveTheme as _, Sizable as _};
use gpui_kit::{
    AppContext as _, Context, Entity, IntoElement, ParentElement as _, SharedString, Styled as _,
    Window, div, px,
};
use notelet_core::diff::unified_patch;
use notelet_core::session::TabId;

use super::Workbench;

/// 正在显示的一次对比。
pub(super) struct CompareView {
    state: Entity<DiffState>,
    title: SharedString,
    patch: String,
    mode: DiffMode,
}

impl Workbench {
    /// 以 `original` 为原版、当前标签为新版做对比。
    pub(super) fn compare_with(
        &mut self,
        original: TabId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(modified) = self.session.active else {
            return;
        };
        if original == modified {
            let message = self.t("error.compare_same_tab");
            self.set_status(message, cx);
            return;
        }

        self.ensure_editor(original, None, window, cx);
        let (Some(old_editor), Some(new_editor)) =
            (self.editors.get(&original), self.editors.get(&modified))
        else {
            return;
        };
        let old_text = old_editor.read(cx).text(cx);
        let new_text = new_editor.read(cx).text(cx);
        let (Some(old_tab), Some(new_tab)) = (self.tab(original), self.tab(modified)) else {
            return;
        };
        let old_name = self.display_title(old_tab);
        let new_name = self.display_title(new_tab);
        self.show_diff(&old_name, &old_text, &new_name, &new_text, window, cx);
    }

    /// 显示两段文本的对比：`old` 是原版，`new` 是新版。两段相同时只在状态栏说明。
    pub(super) fn show_diff(
        &mut self,
        old_name: &str,
        old_text: &str,
        new_name: &str,
        new_text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(patch) = unified_patch(old_name, old_text, new_name, new_text) else {
            let message = self.t("status.diff_identical");
            self.set_status(message, cx);
            return;
        };
        // 标题里可能有补丁头不接受的字符；解析失败时换成固定名字再试一次。
        let files = DiffFile::parse(&patch).or_else(|_| {
            let fallback =
                unified_patch("original", old_text, "modified", new_text).unwrap_or_default();
            DiffFile::parse(&fallback)
        });
        let files = match files {
            Ok(files) => files,
            Err(error) => {
                log::warn!("parsing diff: {error}");
                let message = self.t("error.diff_failed");
                self.set_status(message, cx);
                return;
            }
        };

        let mode = DiffMode::Split;
        let state = cx.new(|cx| DiffState::new(files, cx).with_mode(mode));
        let title = i18n_title(self.locale, old_name, new_name);
        self.compare = Some(CompareView {
            state,
            title,
            patch,
            mode,
        });
        self.hide_pages();
        self.status = SharedString::default();
        // 编辑器不再显示，焦点交给主视图，快捷键与菜单命令才有人接。
        self.focus_content(window, cx);
        self.sync_disk_menu(cx);
        cx.notify();
    }

    pub(super) fn close_compare(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.compare = None;
        self.focus_editor(window, cx);
        cx.notify();
    }

    fn toggle_compare_mode(&mut self, cx: &mut Context<Self>) {
        let Some(view) = &mut self.compare else {
            return;
        };
        view.mode = match view.mode {
            DiffMode::Split => DiffMode::Unified,
            _ => DiffMode::Split,
        };
        let mode = view.mode;
        view.state.update(cx, |state, cx| state.set_mode(mode, cx));
        cx.notify();
    }

    /// 把补丁放进一个新草稿标签，便于复制或另存为 `.patch`。
    fn export_patch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(view) = self.compare.take() else {
            return;
        };
        self.new_draft(Some(view.patch), window, cx);
    }

    pub(super) fn render_compare(&self, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        let view = self.compare.as_ref()?;
        let theme = cx.theme();
        let entity = cx.entity();
        let mode_label = match view.mode {
            DiffMode::Split => self.t("diff.unified"),
            _ => self.t("diff.split"),
        };

        let toolbar = div()
            .h(px(32.))
            .px_2()
            .flex()
            .items_center()
            .gap_2()
            .border_b_1()
            .border_color(theme.border)
            .child(div().flex_1().text_sm().child(view.title.clone()))
            .child({
                let entity = entity.clone();
                Button::new("diff-mode")
                    .ghost()
                    .small()
                    .label(mode_label)
                    .on_click(move |_, _, cx| {
                        entity.update(cx, |this, cx| this.toggle_compare_mode(cx));
                    })
            })
            .child({
                let entity = entity.clone();
                Button::new("diff-export")
                    .ghost()
                    .small()
                    .label(self.t("diff.export"))
                    .on_click(move |_, window, cx| {
                        entity.update(cx, |this, cx| this.export_patch(window, cx));
                    })
            })
            .child(
                Button::new("diff-close")
                    .ghost()
                    .small()
                    .label(self.t("diff.close"))
                    .on_click(move |_, window, cx| {
                        entity.update(cx, |this, cx| this.close_compare(window, cx));
                    }),
            );

        // 对比是代码，和编辑区一样用代码配色的底色与前景色；语法颜色 gpui-kit 已经取自代码配色。
        // 代码配色的亮暗跟随界面，所以行号栏这些用界面颜色的地方不会和底色反差过大。
        let highlight = &theme.highlight_theme.style;
        let (background, foreground) = (
            highlight.editor_background.unwrap_or(theme.background),
            highlight.editor_foreground.unwrap_or(theme.foreground),
        );
        Some(
            div().size_full().flex().flex_col().child(toolbar).child(
                div().flex_1().min_h_0().child(
                    Diff::new(&view.state)
                        .size_full()
                        .bg(background)
                        .text_color(foreground),
                ),
            ),
        )
    }
}

fn i18n_title(locale: &str, left: &str, right: &str) -> SharedString {
    notelet_core::i18n::t_args(
        locale,
        "diff.title",
        &[("left", left.to_string()), ("right", right.to_string())],
    )
    .into()
}
