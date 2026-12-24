//! 文件类型选择弹窗（Windows 的文件关联）：按类别分组列出可以关联的扩展名，每组一个勾选框管全组。
//! 弹窗里的勾选只是草稿，点「确定」才一次写进注册表，「取消」或关掉弹窗什么也不改。

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::{Context, Entity, ParentElement as _, SharedString, Styled as _, Window, div, px};

use super::Workbench;
use crate::file_assoc::{EXTENSIONS, GROUPS};

impl Workbench {
    /// 打开弹窗，勾选状态从现在的关联开始。
    pub(super) fn open_file_assoc_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.close_all_dialogs(cx);
        self.file_assoc_draft = self.file_assoc.extensions.clone();

        let entity = cx.entity();
        let t = |key: &str| SharedString::from(self.t(key));
        let title = t("file_assoc.dialog_title");
        let hint = t("file_assoc.dialog_hint");
        let groups: Vec<(SharedString, &'static [&'static str])> =
            GROUPS.iter().map(|(key, exts)| (t(key), *exts)).collect();
        let (all, none, cancel, ok) = (
            t("file_assoc.select_all"),
            t("file_assoc.select_none"),
            t("dialog.cancel"),
            t("dialog.ok"),
        );

        window.open_dialog(cx, move |dialog, _, cx| {
            let draft = entity.read(cx).file_assoc_draft.clone();
            let muted = cx.theme().muted_foreground;

            let rows = groups.iter().enumerate().map(|(index, (label, exts))| {
                let exts: &'static [&'static str] = exts;
                let whole = exts.iter().all(|ext| draft.contains(ext));
                let group = Checkbox::new(("file-assoc-group", index))
                    .label(label.clone())
                    .checked(whole)
                    .on_click(toggle_group(entity.clone(), exts, !whole));
                let items = exts.iter().map(|entry: &'static &'static str| {
                    let ext = *entry;
                    let checked = draft.contains(&ext);
                    let position = EXTENSIONS.iter().position(|e| *e == ext).unwrap_or(0);
                    Checkbox::new(("file-assoc-ext", position))
                        .label(SharedString::from(format!(".{ext}")))
                        .checked(checked)
                        .on_click(toggle_group(
                            entity.clone(),
                            std::slice::from_ref(entry),
                            !checked,
                        ))
                });
                v_flex().gap_1().child(group).child(
                    h_flex()
                        .pl(px(24.))
                        .flex_wrap()
                        .gap_x_4()
                        .gap_y_1()
                        .children(items),
                )
            });

            let select = |id: &'static str, label: &SharedString, on: bool| {
                let entity = entity.clone();
                Button::new(id)
                    .ghost()
                    .small()
                    .label(label.clone())
                    .on_click(move |_, window, cx| {
                        entity.update(cx, |this, cx| {
                            this.file_assoc_draft =
                                if on { EXTENSIONS.to_vec() } else { Vec::new() };
                            cx.notify();
                        });
                        window.refresh();
                    })
            };
            let apply = entity.clone();

            dialog
                .w(px(480.))
                .title(title.clone())
                .child(
                    v_flex()
                        .gap_3()
                        .child(div().text_sm().text_color(muted).child(hint.clone()))
                        .children(rows),
                )
                .footer(
                    h_flex()
                        .w_full()
                        .justify_between()
                        .child(
                            h_flex()
                                .gap_1()
                                .child(select("file-assoc-all", &all, true))
                                .child(select("file-assoc-none", &none, false)),
                        )
                        .child(
                            h_flex()
                                .gap_2()
                                .child(
                                    Button::new("file-assoc-cancel")
                                        .label(cancel.clone())
                                        .on_click(|_, window, cx| window.close_dialog(cx)),
                                )
                                .child(
                                    Button::new("file-assoc-ok")
                                        .primary()
                                        .label(ok.clone())
                                        .on_click(move |_, window, cx| {
                                            apply.update(cx, |this, cx| {
                                                this.apply_file_assoc_draft(cx)
                                            });
                                            window.close_dialog(cx);
                                        }),
                                ),
                        ),
                )
        });
    }

    /// 把弹窗里的勾选写进注册表；没勾任何类型时等于全部撤销。
    pub(super) fn apply_file_assoc_draft(&mut self, cx: &mut Context<Self>) {
        let draft = std::mem::take(&mut self.file_assoc_draft);
        self.set_file_assoc(&draft, cx);
    }

    /// 勾上或取消一组扩展名（单个扩展名也当作一组）。
    pub(super) fn set_file_assoc_draft(&mut self, exts: &[&'static str], on: bool) {
        self.file_assoc_draft.retain(|ext| !exts.contains(ext));
        if on {
            self.file_assoc_draft.extend_from_slice(exts);
        }
        // 按列表顺序排好，写注册表与说明里的顺序都一致。
        self.file_assoc_draft
            .sort_by_key(|ext| EXTENSIONS.iter().position(|e| e == ext));
    }
}

/// 勾选框的点击：把 `exts` 设为 `on`，再重画弹窗。
fn toggle_group(
    entity: Entity<Workbench>,
    exts: &'static [&'static str],
    on: bool,
) -> impl Fn(&bool, &mut Window, &mut gpui_kit::App) + 'static {
    move |_, window, cx| {
        entity.update(cx, |this, cx| {
            this.set_file_assoc_draft(exts, on);
            cx.notify();
        });
        window.refresh();
    }
}
