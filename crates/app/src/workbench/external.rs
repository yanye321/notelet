//! 文件被别的程序改过：窗口重新获得焦点、切换到标签、保存之前，比较磁盘文件的修改时间与大小。
//!
//! 没有文件监视也没有定时器，空闲时不增加任何活动。
//!
//! - 标签没有未保存的修改：直接重新载入，光标与滚动位置尽量保留。
//! - 标签有未保存的修改：只在它是当前标签时询问「重新载入」或「保留我的」，其它标签等切过去再问。
//! - 文件在磁盘上消失：标签保留内容，悬停提示注明；保存会重新创建文件。
//! - 保存时发现文件已被改过：询问是否覆盖。

use std::path::Path;

use gpui_kit::component::WindowExt as _;
use gpui_kit::component::notification::Notification;
use gpui_kit::{Context, Window};
use notelet_core::fileio::DiskStamp;
use notelet_core::i18n::t_args;
use notelet_core::session::{TabId, TabKind};

use super::Workbench;

/// 把偏移量收到文本长度以内，并退到最近的字符边界。文件内容变了以后，旧的光标偏移可能落在字符中间。
pub(super) fn clamp_to_boundary(text: &str, offset: usize) -> usize {
    let mut offset = offset.min(text.len());
    while !text.is_char_boundary(offset) {
        offset -= 1;
    }
    offset
}

impl Workbench {
    /// 记下文件标签对应的磁盘文件现在的状态；文件不存在时标记为已消失。草稿标签什么也不做。
    pub(super) fn record_disk_stamp(&mut self, id: TabId) {
        let Some(path) = self.tab(id).and_then(|tab| tab.file_path()) else {
            return;
        };
        match DiskStamp::of(path) {
            Ok(stamp) => {
                self.disk_stamps.insert(id, stamp);
                self.missing_files.remove(&id);
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                self.disk_stamps.remove(&id);
                self.missing_files.insert(id);
            }
            Err(_) => {}
        }
    }

    /// 窗口重新获得焦点：检查所有已经加载的文件标签。
    pub(super) fn check_external_changes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ids: Vec<TabId> = self
            .session
            .tabs
            .iter()
            .filter(|tab| tab.file_path().is_some() && self.editors.contains_key(&tab.id))
            .map(|tab| tab.id)
            .collect();
        for id in ids {
            self.check_external_change(id, window, cx);
        }
    }

    /// 检查一个文件标签对应的磁盘文件。
    pub(super) fn check_external_change(
        &mut self,
        id: TabId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.tab(id) else {
            return;
        };
        let TabKind::File { path, dirty, .. } = &tab.kind else {
            return;
        };
        let (path, dirty) = (path.clone(), *dirty);
        let is_active = self.session.active == Some(id);

        let current = match DiskStamp::of(&path) {
            Ok(current) => current,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                if self.missing_files.insert(id) {
                    let message = self.external_message("external.missing", id, &path);
                    window.push_notification(Notification::warning(message), cx);
                }
                cx.notify();
                return;
            }
            Err(_) => return,
        };
        if self.missing_files.remove(&id) {
            cx.notify();
        }
        let Some(recorded) = self.disk_stamps.get(&id).copied() else {
            self.disk_stamps.insert(id, current);
            return;
        };
        if recorded == current {
            return;
        }

        if !dirty {
            self.disk_stamps.insert(id, current);
            self.reload_from_disk(id, None, true, window, cx);
            let message = self.external_message("external.reloaded", id, &path);
            window.push_notification(Notification::info(message), cx);
            return;
        }
        // 有未保存的修改：只问当前标签；其它标签留着旧状态，切过去时再问。
        if !is_active {
            return;
        }
        self.disk_stamps.insert(id, current);
        let message = t_args(
            self.locale,
            "external.changed_message",
            &[("name", self.display_title(self.tab(id).expect("tab")))],
        );
        self.confirm(
            self.t("external.changed_title"),
            message,
            self.t("external.reload"),
            move |this, window, cx| this.reload_from_disk(id, None, true, window, cx),
            window,
            cx,
        );
    }

    /// 提示里用的消息：带标签名与文件路径。
    fn external_message(&self, key: &str, id: TabId, path: &Path) -> String {
        let name = self
            .tab(id)
            .map(|tab| self.display_title(tab))
            .unwrap_or_default();
        t_args(
            self.locale,
            key,
            &[("name", name), ("path", path.display().to_string())],
        )
    }

    /// 保存文件标签：磁盘上的文件在上次读写之后被改过时，先问是否覆盖。
    pub(super) fn save_checked(
        &mut self,
        id: TabId,
        path: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let changed = self
            .disk_stamps
            .get(&id)
            .is_some_and(|recorded| DiskStamp::of(path).is_ok_and(|current| current != *recorded));
        if !changed {
            self.save_to(id, path, window, cx);
            return;
        }

        let message = t_args(
            self.locale,
            "external.overwrite_message",
            &[(
                "name",
                self.tab(id)
                    .map(|tab| self.display_title(tab))
                    .unwrap_or_default(),
            )],
        );
        let path = path.to_path_buf();
        self.confirm(
            self.t("external.overwrite_title"),
            message,
            self.t("external.overwrite"),
            move |this, window, cx| this.save_to(id, &path, window, cx),
            window,
            cx,
        );
    }
}
