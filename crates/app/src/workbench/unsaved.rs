//! 文件关闭时留下的未保存修改。
//!
//! 每个文件最多留一份（见 `Session::close_tab`），存在「最近关闭」里，正文在 `drafts/` 下。
//! 从历史以外的入口（打开文件、资源管理器、拖进窗口、收藏）打开这个文件时，显示的是磁盘上的文件，
//! 同时弹出提示：恢复修改、对比、丢弃修改。不理会提示等于先留着，以后还能在历史里恢复或丢弃。

use std::path::{Path, PathBuf};

use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{Sizable as _, h_flex, v_flex};
use gpui_kit::{Context, IntoElement as _, ParentElement as _, Styled as _, Window};
use notelet_core::fileio::{read_text_file, read_text_file_as};
use notelet_core::i18n::t_args;
use notelet_core::session::{ClosedTab, TabId, TabKind};
use notelet_shell::Edit;

use super::{CompareWithDisk, ReloadFromDisk, Workbench};

/// 提示的类型标记：同一个文件只留一条提示。
struct ClosedEditsPrompt;

impl Workbench {
    /// 这个文件留下的未保存修改，克隆一份，免得借用会话。
    fn closed_edits_of(&self, path: &Path) -> Option<ClosedTab> {
        self.session.closed_edits(path).cloned()
    }

    /// 读出留下的修改的正文。读不到（草稿文件没了）时为 `None`。
    fn closed_edits_text(&self, closed: &ClosedTab) -> Option<String> {
        match self.data.read_draft(&closed.tab) {
            Ok(text) => text,
            Err(error) => {
                log::warn!("reading closed edits {}: {error}", closed.tab.id);
                None
            }
        }
    }

    /// 刚打开的文件标签 `id` 留有未保存的修改时，弹出提示。
    pub(super) fn prompt_closed_edits(
        &mut self,
        id: TabId,
        path: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(closed) = self.closed_edits_of(path) else {
            return;
        };
        let name = self
            .tab(id)
            .map(|tab| self.display_title(tab))
            .unwrap_or_default();
        let message = t_args(
            self.locale,
            "unsaved.prompt",
            &[("name", name), ("count", closed.tab.chars.to_string())],
        );
        let labels = [
            self.t("unsaved.restore"),
            self.t("unsaved.compare"),
            self.t("unsaved.discard"),
        ];
        let entity = cx.entity().downgrade();
        let path = path.to_path_buf();
        let key = path.display().to_string();
        let notification = Notification::info(message)
            .id1::<ClosedEditsPrompt>(key)
            .autohide(false)
            .content(move |_, _, cx| {
                let this = cx.entity();
                let [restore, compare, discard] = labels.clone();
                let button = |id: &'static str, label: String| Button::new(id).small().label(label);
                let (restore_entity, compare_entity, discard_entity) =
                    (entity.clone(), entity.clone(), entity.clone());
                let (restore_this, discard_this) = (this.clone(), this);
                let (compare_path, discard_path) = (path.clone(), path.clone());
                // 消息本身由 Notification::info 画，这里只放按钮。
                v_flex()
                    .gap_2()
                    .child(
                        h_flex()
                            .gap_2()
                            .child(button("unsaved-restore", restore).primary().on_click(
                                move |_, window, cx| {
                                    restore_entity
                                        .update(cx, |this, cx| {
                                            this.restore_closed_edits(id, window, cx)
                                        })
                                        .ok();
                                    restore_this.update(cx, |n, cx| n.dismiss(window, cx));
                                },
                            ))
                            .child(button("unsaved-compare", compare).on_click(
                                move |_, window, cx| {
                                    compare_entity
                                        .update(cx, |this, cx| {
                                            this.compare_closed_edits(&compare_path, window, cx)
                                        })
                                        .ok();
                                },
                            ))
                            .child(button("unsaved-discard", discard).ghost().on_click(
                                move |_, window, cx| {
                                    discard_entity
                                        .update(cx, |this, cx| {
                                            this.discard_prompted_edits(&discard_path, window, cx)
                                        })
                                        .ok();
                                    discard_this.update(cx, |n, cx| n.dismiss(window, cx));
                                },
                            )),
                    )
                    .into_any_element()
            });
        window.push_notification(notification, cx);
    }

    /// 从历史或「最近关闭」重新打开了带未保存修改的文件标签 `id` 时弹出提示：
    /// 当时关闭时也许就是不想要这些修改，给个快捷途径对比或载入磁盘上的源文件。
    pub(super) fn prompt_reopened_edits(
        &mut self,
        id: TabId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.tab(id) else {
            return;
        };
        let TabKind::File {
            path, dirty: true, ..
        } = &tab.kind
        else {
            return;
        };
        let path = path.clone();
        let message = t_args(
            self.locale,
            "unsaved.reopened_prompt",
            &[
                ("name", self.display_title(tab)),
                ("count", tab.chars.to_string()),
            ],
        );
        let labels = [self.t("unsaved.compare"), self.t("unsaved.load_disk")];
        let entity = cx.entity().downgrade();
        let notification = Notification::info(message)
            .id1::<ClosedEditsPrompt>(path.display().to_string())
            .autohide(false)
            .content(move |_, _, cx| {
                let this = cx.entity();
                let [compare, load] = labels.clone();
                let (compare_entity, load_entity) = (entity.clone(), entity.clone());
                let button = |id: &'static str, label: String| Button::new(id).small().label(label);
                h_flex()
                    .gap_2()
                    .child(
                        button("reopened-compare", compare).on_click(move |_, window, cx| {
                            compare_entity
                                .update(cx, |this, cx| this.compare_with_disk(id, window, cx))
                                .ok();
                        }),
                    )
                    .child(
                        button("reopened-load", load)
                            .ghost()
                            .on_click(move |_, window, cx| {
                                load_entity
                                    .update(cx, |this, cx| {
                                        this.reload_from_disk(id, None, true, window, cx);
                                        if this.compare.is_some() {
                                            this.close_compare(window, cx);
                                        }
                                    })
                                    .ok();
                                this.update(cx, |n, cx| n.dismiss(window, cx));
                            }),
                    )
                    .into_any_element()
            });
        window.push_notification(notification, cx);
    }

    /// 把留下的修改放回开着的文件标签 `id`：整篇替换成那份正文（可以撤销回磁盘上的版本），
    /// 标签变成有未保存修改，历史里的那份随之移除。
    pub(super) fn restore_closed_edits(
        &mut self,
        id: TabId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(path) = self
            .tab(id)
            .and_then(|tab| tab.file_path())
            .map(PathBuf::from)
        else {
            return;
        };
        let Some(closed) = self.closed_edits_of(&path) else {
            return;
        };
        let Some(text) = self.closed_edits_text(&closed) else {
            self.drop_closed_edits(closed.tab.id, cx);
            let message = self.t("unsaved.missing");
            self.set_status(message, cx);
            return;
        };
        let Some(editor) = self.editors.get(&id).cloned() else {
            return;
        };

        let carets: Vec<(usize, usize)> = closed
            .tab
            .carets
            .iter()
            .map(|caret| {
                (
                    super::external::clamp_to_boundary(&text, caret.anchor),
                    super::external::clamp_to_boundary(&text, caret.offset),
                )
            })
            .collect();
        editor.update(cx, |editor, cx| {
            let len = editor.len(cx);
            editor.apply_edits(
                vec![Edit {
                    range: 0..len,
                    text,
                    selection: 0..0,
                }],
                window,
                cx,
            );
            if !carets.is_empty() {
                editor.restore_carets(&carets, cx);
            }
        });
        self.drop_closed_edits(closed.tab.id, cx);
        self.activate(id, window, cx);
    }

    /// 对比磁盘上的文件（原版）与留下的修改（新版）。文件开着时用标签里的正文。
    pub(super) fn compare_closed_edits(
        &mut self,
        path: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(closed) = self.closed_edits_of(path) else {
            return;
        };
        let Some(edits) = self.closed_edits_text(&closed) else {
            self.drop_closed_edits(closed.tab.id, cx);
            let message = self.t("unsaved.missing");
            self.set_status(message, cx);
            return;
        };
        let find_open = |this: &Self| {
            this.session
                .tabs
                .iter()
                .find(|tab| tab.file_path() == Some(path))
                .map(|tab| tab.id)
        };
        // 文件没开着（从历史里对比）：先打开磁盘上的文件，不再弹提示。
        if find_open(self).is_none() {
            self.open_path_with(path, false, window, cx);
        }
        let Some(open) = find_open(self) else {
            return;
        };
        let Some(disk) = self
            .editors
            .get(&open)
            .map(|editor| editor.read(cx).text(cx))
        else {
            return;
        };
        if self.session.active != Some(open) {
            self.activate(open, window, cx);
        }
        let (disk_name, edits_name) = (self.t("unsaved.disk"), self.t("unsaved.edits"));
        self.show_diff(&disk_name, &disk, &edits_name, &edits, window, cx);
    }

    /// 提示里的「丢弃修改」：丢弃之后，正停在对比视图里就回到文件标签。
    pub(super) fn discard_prompted_edits(
        &mut self,
        path: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.discard_closed_edits(path, cx);
        if self.compare.is_some() {
            self.close_compare(window, cx);
        }
    }

    /// 丢弃这个文件留下的修改。
    pub(super) fn discard_closed_edits(&mut self, path: &Path, cx: &mut Context<Self>) {
        if let Some(closed) = self.closed_edits_of(path) {
            self.drop_closed_edits(closed.tab.id, cx);
        }
    }

    /// 从「最近关闭」里移除一条，删除它的草稿文件。
    fn drop_closed_edits(&mut self, id: TabId, cx: &mut Context<Self>) {
        if self.session.forget_closed(id).is_none() {
            return;
        }
        if self.persist
            && let Err(error) = self.data.delete_draft(id)
        {
            log::warn!("deleting closed edits {id}: {error}");
        }
        self.refresh_menus(cx);
        self.schedule_save(cx);
        cx.notify();
    }
}

impl Workbench {
    /// 对比文件标签 `id` 的当前内容与磁盘上的文件：磁盘为原版，标签里的为新版。
    pub(super) fn compare_with_disk(
        &mut self,
        id: TabId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.tab(id) else {
            return;
        };
        let Some(path) = tab.file_path().map(Path::to_path_buf) else {
            let message = self.t("error.not_a_file_tab");
            self.set_status(message, cx);
            return;
        };
        let name = self.display_title(tab);
        let encoding = tab.encoding();
        let Some(current) = self.editors.get(&id).map(|editor| editor.read(cx).text(cx)) else {
            return;
        };
        let disk = match read_text_file_as(&path, encoding).or_else(|_| read_text_file(&path)) {
            Ok(file) => file.text,
            Err(error) => {
                let message = self.read_error_message(&error, &path);
                self.set_status(message, cx);
                return;
            }
        };
        if self.session.active != Some(id) {
            self.activate(id, window, cx);
        }
        let (disk_name, edits_name) = (self.t("unsaved.disk"), name);
        self.show_diff(&disk_name, &disk, &edits_name, &current, window, cx);
    }

    /// 丢掉文件标签里的修改，重新读磁盘上的文件。有未保存的修改时先确认。
    pub(super) fn reload_file_tab(
        &mut self,
        id: TabId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.tab(id) else {
            return;
        };
        if tab.file_path().is_none() {
            let message = self.t("error.not_a_file_tab");
            self.set_status(message, cx);
            return;
        }
        if !matches!(tab.kind, TabKind::File { dirty: true, .. }) {
            self.reload_from_disk(id, None, true, window, cx);
            return;
        }
        let message = t_args(
            self.locale,
            "unsaved.reload_message",
            &[("name", self.display_title(tab))],
        );
        self.confirm(
            self.t("unsaved.reload_title"),
            message,
            self.t("unsaved.reload_confirm"),
            move |this, window, cx| {
                this.reload_from_disk(id, None, true, window, cx);
                if this.compare.is_some() {
                    this.close_compare(window, cx);
                }
            },
            window,
            cx,
        );
    }

    pub(super) fn on_compare_with_disk(
        &mut self,
        _: &CompareWithDisk,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(id) = self.session.active {
            self.compare_with_disk(id, window, cx);
        }
    }

    pub(super) fn on_reload_from_disk(
        &mut self,
        _: &ReloadFromDisk,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(id) = self.session.active {
            self.reload_file_tab(id, window, cx);
        }
    }
}
