//! 关闭有未保存修改的文件标签：默认询问「保存 / 存为草稿 / 不保存」，设置里可改成直接存为草稿。
//!
//! 关闭多个标签（关闭其他、关闭右侧）时，所有带修改的文件合成一个汇总弹窗，选择对它们全部生效。
//! 草稿标签不询问；关闭窗口也不询问，修改留在标签里，下次启动原样恢复。

use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::h_flex;
use gpui_kit::{Context, ParentElement as _, Styled as _, Window, px};
use notelet_core::i18n::t_args;
use notelet_core::session::{TabId, TabKind};
use notelet_core::settings::CloseDirtyFile;

use super::Workbench;

/// 对带修改的文件标签的处理方式。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum DirtyChoice {
    Save,
    Draft,
    Discard,
}

impl Workbench {
    /// 是不是有未保存修改的文件标签。
    fn is_dirty_file(&self, id: TabId) -> bool {
        self.tab(id)
            .is_some_and(|tab| matches!(tab.kind, TabKind::File { dirty: true, .. }))
    }

    /// 关闭一个标签：带修改的文件按设置询问。
    pub(super) fn close(&mut self, id: TabId, window: &mut Window, cx: &mut Context<Self>) {
        self.close_tabs(vec![id], None, window, cx);
    }

    /// 关闭一批标签。`keep` 是关闭后要留下并激活的标签。
    pub(super) fn close_tabs(
        &mut self,
        ids: Vec<TabId>,
        keep: Option<TabId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let dirty: Vec<TabId> = ids
            .iter()
            .copied()
            .filter(|id| self.is_dirty_file(*id))
            .collect();
        if dirty.is_empty() || self.settings.close_dirty_file == CloseDirtyFile::KeepDraft {
            self.close_tabs_with(ids, keep, DirtyChoice::Draft, window, cx);
            return;
        }

        let many = dirty.len() > 1;
        let (title, message) = if many {
            const SHOWN: usize = 5;
            let mut names: Vec<String> = dirty
                .iter()
                .take(SHOWN)
                .filter_map(|id| self.tab(*id).map(|tab| self.display_title(tab)))
                .collect();
            if dirty.len() > SHOWN {
                names.push("…".to_string());
            }
            (
                t_args(
                    self.locale,
                    "tab.close_dirty_title_many",
                    &[("count", dirty.len().to_string())],
                ),
                t_args(
                    self.locale,
                    "tab.close_dirty_message_many",
                    &[("names", names.join("、"))],
                ),
            )
        } else {
            let name = self
                .tab(dirty[0])
                .map(|tab| self.display_title(tab))
                .unwrap_or_default();
            (
                t_args(self.locale, "tab.close_dirty_title", &[("name", name)]),
                self.t("tab.close_dirty_message"),
            )
        };
        let suffix = if many { "_all" } else { "" };
        let label = |choice: &str| self.t(&format!("tab.close_dirty_{choice}{suffix}"));
        let (save, draft, discard) = (label("save"), label("draft"), label("discard"));
        let cancel = self.t("dialog.cancel");
        // 按钮的回调不在主视图的更新里，经实体更新。
        let entity = cx.entity();
        window.open_dialog(cx, move |dialog, _, _| {
            let button = |id: &'static str, text: String, choice: DirtyChoice| {
                let (entity, ids) = (entity.clone(), ids.clone());
                Button::new(id).label(text).on_click(move |_, window, cx| {
                    window.close_dialog(cx);
                    entity.update(cx, |this, cx| {
                        this.close_tabs_with(ids.clone(), keep, choice, window, cx);
                    });
                })
            };
            dialog
                .w(px(460.))
                .title(title.clone())
                .child(message.clone())
                .footer(
                    h_flex()
                        .w_full()
                        .justify_end()
                        .gap_2()
                        .child(
                            Button::new("close-dirty-cancel")
                                .label(cancel.clone())
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(button(
                            "close-dirty-discard",
                            discard.clone(),
                            DirtyChoice::Discard,
                        ))
                        .child(button(
                            "close-dirty-draft",
                            draft.clone(),
                            DirtyChoice::Draft,
                        ))
                        .child(
                            button("close-dirty-save", save.clone(), DirtyChoice::Save).primary(),
                        ),
                )
        });
    }

    /// 按 `choice` 处理带修改的文件，关闭 `ids` 里的所有标签。保存失败的标签留着。
    pub(super) fn close_tabs_with(
        &mut self,
        ids: Vec<TabId>,
        keep: Option<TabId>,
        choice: DirtyChoice,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let active_closes = self
            .session
            .active
            .is_some_and(|active| ids.contains(&active));
        if let Some(keep) = keep.filter(|_| active_closes) {
            self.activate(keep, window, cx);
        }
        for id in ids {
            if self.tab(id).is_none() {
                continue;
            }
            if !self.is_dirty_file(id) {
                self.close_now(id, window, cx);
                continue;
            }
            match choice {
                DirtyChoice::Draft => self.close_now(id, window, cx),
                DirtyChoice::Discard => self.remove_tab(id, true, window, cx),
                DirtyChoice::Save => {
                    if self.save_for_close(id, window, cx) {
                        self.close_now(id, window, cx);
                    }
                }
            }
        }
    }

    /// 保存文件标签 `id`，成功返回 `true`。磁盘文件在外面被改过时不覆盖：切到这个标签，
    /// 走平时保存的覆盖确认，标签留着。写入失败时状态栏已有提示。
    fn save_for_close(&mut self, id: TabId, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(path) = self
            .tab(id)
            .and_then(|tab| tab.file_path().map(std::path::Path::to_path_buf))
        else {
            return false;
        };
        self.ensure_editor(id, None, window, cx);
        let changed = self.disk_stamps.get(&id).is_some_and(|recorded| {
            notelet_core::fileio::DiskStamp::of(&path).is_ok_and(|current| current != *recorded)
        });
        if changed {
            self.activate(id, window, cx);
            self.save_checked(id, &path, window, cx);
            return false;
        }
        self.save_to(id, &path, window, cx);
        !self.is_dirty_file(id)
    }
}
