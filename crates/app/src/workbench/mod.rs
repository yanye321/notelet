//! 主视图：标签栏、编辑器与状态栏。负责标签的增删切换、草稿自动保存、打开与保存文件、
//! 应用设置，以及把文本处理算子接到当前编辑器。
//!
//! 标签的元数据由 [`Session`] 持有；编辑器按需创建：只有被激活过的标签才读取正文、创建编辑器。
//! 命令面板见 [`palette`]，两标签对比见 [`compare`]。

mod compare;
#[cfg(test)]
mod flow_tests;
mod palette;

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::time::Duration;

use chrono::Utc;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::command::CommandState;
use gpui_kit::component::menu::PopupMenuItem;
use gpui_kit::component::tab::{Tab as TabItem, TabBar};
use gpui_kit::component::{ActiveTheme as _, IconName, Sizable as _, Theme, ThemeMode};
use gpui_kit::{
    Action, App, AppContext as _, Context, Entity, ExternalPaths, InteractiveElement as _,
    IntoElement, ParentElement as _, PathPromptOptions, Render, SharedString, Styled as _,
    Subscription, Task, Window, actions, div, px,
};
use notelet_core::fileio::{LineEnding, ReadTextError, read_text_file, write_text_file};
use notelet_core::i18n;
use notelet_core::large;
use notelet_core::session::{CaretState, Session, Tab, TabKind, title_from_text};
use notelet_core::settings::{Settings, Theme as ThemeSetting};
use notelet_core::store::DataDir;
use notelet_core::textops::{
    OpCategory, OpInput, OpOutput, OpParams, OpScope, ReportItem, SystemEnv, TextLocation, TextOp,
    registry,
};
use notelet_shell::{Edit, EditorOptions, MenuGroup, MenuItem, TextEditor, TextEditorEvent};
use uuid::Uuid;

actions!(
    notelet,
    [
        NewTab,
        CloseTab,
        ReopenClosedTab,
        NextTab,
        PreviousTab,
        OpenFile,
        SaveFile,
        SaveFileAs,
        OpenSettings,
        CommandPalette,
        CompareTabs,
    ]
);

/// 执行一个文本处理算子，`id` 对应 [`TextOp::id`]。
#[derive(Clone, PartialEq, Action)]
#[action(namespace = notelet, no_json)]
pub struct RunTextOp {
    pub id: &'static str,
}

/// 启动时交给主视图的状态。
pub struct Startup {
    pub locale: &'static str,
    pub data: DataDir,
    /// 数据目录不可用时为 `false`：照常编辑，但不写盘，避免覆盖读不出来的旧数据。
    pub persist: bool,
    pub settings: Settings,
    pub session: Session,
    /// 启动后要打开的文件（命令行参数）。
    pub open: Option<PathBuf>,
    /// 启动后显示在状态栏的消息。
    pub status: Option<String>,
}

pub struct Workbench {
    locale: &'static str,
    data: DataDir,
    persist: bool,
    settings: Settings,
    session: Session,
    editors: HashMap<Uuid, Entity<TextEditor>>,
    editor_subscriptions: HashMap<Uuid, Subscription>,
    /// 以大文件模式打开的标签。
    large: HashSet<Uuid>,
    /// 正文改过、还没写盘的标签。
    dirty: HashSet<Uuid>,
    ops: Vec<Box<dyn TextOp>>,
    status: SharedString,
    /// 防抖中的自动保存。
    save_task: Option<Task<()>>,
    /// 正在后台执行的写盘；下一次写盘等它完成，保证先后顺序。
    write_task: Option<Task<()>>,
    /// 命令面板与「选择对比标签」面板的交互状态，首次打开时创建。
    palette: Option<Entity<CommandState>>,
    tab_picker: Option<Entity<CommandState>>,
    /// 正在显示的两标签对比；显示时代替编辑器。
    compare: Option<compare::CompareView>,
}

impl Workbench {
    pub fn new(startup: Startup, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut this = Self {
            locale: startup.locale,
            data: startup.data,
            persist: startup.persist,
            settings: startup.settings,
            session: startup.session,
            editors: HashMap::new(),
            editor_subscriptions: HashMap::new(),
            large: HashSet::new(),
            dirty: HashSet::new(),
            ops: registry(),
            status: startup.status.unwrap_or_default().into(),
            save_task: None,
            write_task: None,
            palette: None,
            tab_picker: None,
            compare: None,
        };

        if let Some(id) = this.session.active {
            this.ensure_editor(id, None, window, cx);
        }
        if let Some(path) = startup.open {
            this.open_path(&path, window, cx);
        }
        this
    }

    fn t(&self, key: &str) -> String {
        i18n::t(self.locale, key)
    }

    fn t_path(&self, key: &str, path: &Path) -> String {
        i18n::t_args(self.locale, key, &[("path", path.display().to_string())])
    }

    fn set_status(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.status = text.into();
        cx.notify();
    }

    fn active_editor(&self) -> Option<&Entity<TextEditor>> {
        self.editors.get(&self.session.active?)
    }

    fn tab(&self, id: Uuid) -> Option<&Tab> {
        self.session.tabs.iter().find(|tab| tab.id == id)
    }

    fn tab_mut(&mut self, id: Uuid) -> Option<&mut Tab> {
        self.session.tabs.iter_mut().find(|tab| tab.id == id)
    }

    pub fn focus_editor(&self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(editor) = self.active_editor() {
            editor.update(cx, |editor, cx| editor.focus(window, cx));
        }
    }

    /// 活动标签的编辑器，供性能验证使用。
    pub fn editor(&self) -> Option<&Entity<TextEditor>> {
        self.active_editor()
    }

    // ----- 编辑器 -----

    fn editor_options(&self, language: &str, large: bool) -> EditorOptions {
        EditorOptions {
            language: if large { "plain" } else { language }.to_string(),
            soft_wrap: self.settings.soft_wrap && !large,
            show_whitespace: self.settings.show_whitespace,
            tab_size: self.settings.tab_size,
        }
    }

    /// 读取标签正文：优先读草稿（包括文件标签未保存的修改），没有草稿的文件标签读文件本身。
    fn load_text(&mut self, id: Uuid, cx: &mut Context<Self>) -> String {
        let Some(tab) = self.tab(id).cloned() else {
            return String::new();
        };

        match self.data.read_draft(&tab) {
            Ok(Some(text)) => return text,
            Ok(None) => {}
            Err(error) => log::warn!("reading draft {id}: {error}"),
        }

        let TabKind::File { path, .. } = &tab.kind else {
            return String::new();
        };
        match read_text_file(path) {
            Ok(file) => file.text,
            Err(error) => {
                let key = match error {
                    ReadTextError::NotUtf8 => "error.not_utf8",
                    ReadTextError::Io(_) => "error.open_failed",
                };
                let message = self.t_path(key, path);
                self.set_status(message, cx);
                String::new()
            }
        }
    }

    /// 确保标签有编辑器；`text` 为 `None` 时从磁盘读取正文。
    fn ensure_editor(
        &mut self,
        id: Uuid,
        text: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.editors.contains_key(&id) {
            return;
        }
        let Some(tab) = self.tab(id).cloned() else {
            return;
        };

        let text = text.unwrap_or_else(|| self.load_text(id, cx));
        let is_large = large::is_large(&text);
        if is_large {
            self.large.insert(id);
        }
        let options = self.editor_options(&tab.language, is_large);
        let groups = self.menu_groups();
        let carets: Vec<(usize, usize)> = tab
            .carets
            .iter()
            .map(|caret| (caret.anchor, caret.offset))
            .collect();

        let editor = cx.new(|cx| {
            let mut editor = TextEditor::new(&options, &text, window, cx);
            editor.set_menu_groups(groups);
            if !carets.is_empty() {
                editor.restore_carets(&carets, cx);
            }
            editor
        });
        editor
            .read(cx)
            .restore_top_line(tab.scroll.top_line, window);

        let subscription = cx.subscribe(&editor, move |this, _, event: &TextEditorEvent, cx| {
            if matches!(event, TextEditorEvent::Changed) {
                this.on_text_changed(id, cx);
            }
        });
        self.editors.insert(id, editor);
        self.editor_subscriptions.insert(id, subscription);
    }

    /// 右键菜单：每个算子分类一个子菜单。
    fn menu_groups(&self) -> Vec<MenuGroup> {
        OpCategory::ALL
            .iter()
            .map(|category| MenuGroup {
                label: self.t(category.label_key()).into(),
                items: self
                    .ops
                    .iter()
                    .filter(|op| op.category() == *category)
                    .map(|op| MenuItem {
                        label: self.t(op.label_key()).into(),
                        action: Box::new(RunTextOp { id: op.id() }),
                    })
                    .collect(),
            })
            .filter(|group| !group.items.is_empty())
            .collect()
    }

    /// 标签的显示名：标题，空标题显示「未命名」。
    fn display_title(&self, tab: &Tab) -> String {
        if tab.title.is_empty() {
            self.t("tab.untitled")
        } else {
            tab.title.clone()
        }
    }

    fn drop_editor(&mut self, id: Uuid) {
        self.editors.remove(&id);
        self.editor_subscriptions.remove(&id);
        self.large.remove(&id);
    }

    fn on_text_changed(&mut self, id: Uuid, cx: &mut Context<Self>) {
        self.dirty.insert(id);
        if let Some(TabKind::File { dirty, .. }) = self.tab_mut(id).map(|tab| &mut tab.kind) {
            *dirty = true;
        }
        self.schedule_save(cx);
        cx.notify();
    }

    // ----- 自动保存 -----

    /// 防抖：最后一次变化后 `autosave_ms` 毫秒再写盘。
    fn schedule_save(&mut self, cx: &mut Context<Self>) {
        if !self.persist {
            return;
        }

        let delay = Duration::from_millis(self.settings.autosave_ms);
        self.save_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(delay).await;
            this.update(cx, |this, cx| this.flush(cx)).ok();
        }));
    }

    /// 把编辑器里的光标、滚动与草稿标题写回会话模型。
    fn capture_view_state(&mut self, cx: &App) {
        for tab in &mut self.session.tabs {
            let Some(editor) = self.editors.get(&tab.id) else {
                continue;
            };
            let editor = editor.read(cx);
            tab.carets = editor
                .carets(cx)
                .into_iter()
                .map(|(anchor, offset)| CaretState { anchor, offset })
                .collect();
            tab.scroll.top_line = editor.top_line(cx);
            if !self.large.contains(&tab.id) {
                tab.language = editor.language(cx);
            }
        }
    }

    /// 取出待写盘的草稿正文，同时刷新草稿标签的标题。
    fn take_dirty_texts(&mut self, cx: &App) -> Vec<(Uuid, String)> {
        let mut texts = Vec::new();
        for id in self.dirty.drain() {
            let Some(editor) = self.editors.get(&id) else {
                continue;
            };
            texts.push((id, editor.read(cx).text(cx)));
        }
        for (id, text) in &texts {
            if let Some(tab) = self.session.tabs.iter_mut().find(|tab| tab.id == *id)
                && matches!(tab.kind, TabKind::Draft)
            {
                tab.title = title_from_text(text);
            }
        }
        texts
    }

    /// 在后台写盘：改过的草稿正文与会话元数据。
    fn flush(&mut self, cx: &mut Context<Self>) {
        self.save_task = None;
        if !self.persist {
            return;
        }

        self.capture_view_state(cx);
        let texts = self.take_dirty_texts(cx);
        let session = self.session.clone();
        let data = self.data.clone();
        let previous = self.write_task.take();
        self.write_task = Some(cx.background_spawn(async move {
            if let Some(previous) = previous {
                previous.await;
            }
            write_all(&data, &texts, &session);
        }));
        cx.notify();
    }

    /// 同步写盘，用于关闭窗口：先等后台写盘完成，再写剩下的。
    pub fn flush_now(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.save_task = None;
        if !self.persist {
            return;
        }

        if let Some(previous) = self.write_task.take()
            && cx
                .foreground_executor()
                .block_with_timeout(Duration::from_secs(5), previous)
                .is_err()
        {
            log::warn!("background write did not finish before exit");
        }
        self.capture_view_state(cx);
        self.capture_window_state(window);
        let texts = self.take_dirty_texts(cx);
        write_all(&self.data, &texts, &self.session);
    }

    fn capture_window_state(&mut self, window: &Window) {
        let bounds = window.window_bounds();
        let rect = bounds.get_bounds();
        let state = &mut self.session.window;
        state.maximized = matches!(bounds, gpui_kit::WindowBounds::Maximized(_));
        state.width = f32::from(rect.size.width);
        state.height = f32::from(rect.size.height);
        state.x = Some(f32::from(rect.origin.x));
        state.y = Some(f32::from(rect.origin.y));
    }

    // ----- 标签 -----

    fn activate(&mut self, id: Uuid, window: &mut Window, cx: &mut Context<Self>) {
        if self.tab(id).is_none() {
            return;
        }

        self.capture_view_state(cx);
        self.compare = None;
        self.session.active = Some(id);
        self.ensure_editor(id, None, window, cx);
        self.focus_editor(window, cx);
        self.status = if self.large.contains(&id) {
            self.t("status.large_file").into()
        } else {
            SharedString::default()
        };
        self.schedule_save(cx);
        cx.notify();
    }

    fn activate_index(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(id) = self.session.tabs.get(index).map(|tab| tab.id) {
            self.activate(id, window, cx);
        }
    }

    /// 新建一个草稿标签；`text` 非空时作为初始内容并立即标记待保存。
    fn new_draft(&mut self, text: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let id = self.session.push_draft();
        let has_text = text.as_ref().is_some_and(|text| !text.is_empty());
        self.ensure_editor(id, Some(text.unwrap_or_default()), window, cx);
        if has_text {
            self.dirty.insert(id);
        }
        self.activate(id, window, cx);
    }

    fn close(&mut self, id: Uuid, window: &mut Window, cx: &mut Context<Self>) {
        // 先把这个标签未写盘的正文交给写盘任务，它会留在「最近关闭」里。
        self.flush(cx);
        self.drop_editor(id);
        self.session.close_tab(id, Utc::now());
        if let Some(active) = self.session.active {
            self.activate(active, window, cx);
        }
    }

    fn on_new_tab(&mut self, _: &NewTab, window: &mut Window, cx: &mut Context<Self>) {
        self.new_draft(None, window, cx);
    }

    fn on_close_tab(&mut self, _: &CloseTab, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(id) = self.session.active {
            self.close(id, window, cx);
        }
    }

    fn on_reopen_closed(
        &mut self,
        _: &ReopenClosedTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(closed) = self.session.recently_closed.pop() else {
            return;
        };
        let id = closed.tab.id;
        self.session.tabs.push(closed.tab);
        self.activate(id, window, cx);
    }

    fn step_tab(&mut self, step: isize, window: &mut Window, cx: &mut Context<Self>) {
        let len = self.session.tabs.len();
        let Some(current) = self
            .session
            .active
            .and_then(|id| self.session.tabs.iter().position(|tab| tab.id == id))
        else {
            return;
        };
        let next = (current as isize + step).rem_euclid(len as isize) as usize;
        self.activate_index(next, window, cx);
    }

    fn on_next_tab(&mut self, _: &NextTab, window: &mut Window, cx: &mut Context<Self>) {
        self.step_tab(1, window, cx);
    }

    fn on_previous_tab(&mut self, _: &PreviousTab, window: &mut Window, cx: &mut Context<Self>) {
        self.step_tab(-1, window, cx);
    }

    // ----- 文件 -----

    /// 打开文件：已打开的直接切过去；否则新建一个文件标签。
    pub fn open_path(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(id) = self
            .session
            .tabs
            .iter()
            .find(|tab| tab.file_path() == Some(path))
            .map(|tab| tab.id)
        {
            self.activate(id, window, cx);
            return;
        }

        let file = match read_text_file(path) {
            Ok(file) => file,
            Err(error) => {
                let key = match error {
                    ReadTextError::NotUtf8 => "error.not_utf8",
                    ReadTextError::Io(_) => "error.open_failed",
                };
                let message = self.t_path(key, path);
                self.set_status(message, cx);
                return;
            }
        };

        let tab = Tab {
            title: file_title(path),
            kind: TabKind::File {
                path: path.to_path_buf(),
                dirty: false,
                line_ending: file.line_ending,
            },
            language: language_for(path).to_string(),
            carets: vec![CaretState::at(0)],
            ..Tab::new_draft()
        };
        let id = tab.id;
        self.session.tabs.push(tab);
        self.ensure_editor(id, Some(file.text), window, cx);
        self.activate(id, window, cx);
    }

    fn on_open_file(&mut self, _: &OpenFile, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else {
                return;
            };
            this.update_in(cx, |this, window, cx| {
                for path in paths {
                    this.open_path(&path, window, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    fn on_drop_paths(
        &mut self,
        paths: &ExternalPaths,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        for path in paths.paths() {
            if path.is_file() {
                self.open_path(path, window, cx);
            }
        }
    }

    fn on_save(&mut self, _: &SaveFile, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.session.active else {
            return;
        };
        let path = self
            .tab(id)
            .and_then(|tab| tab.file_path().map(Path::to_path_buf));
        match path {
            Some(path) => self.save_to(id, &path, window, cx),
            None => self.prompt_save_as(id, window, cx),
        }
    }

    fn on_save_as(&mut self, _: &SaveFileAs, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(id) = self.session.active {
            self.prompt_save_as(id, window, cx);
        }
    }

    fn prompt_save_as(&mut self, id: Uuid, window: &mut Window, cx: &mut Context<Self>) {
        let (directory, suggested) = match self.tab(id) {
            Some(tab) => match tab.file_path() {
                Some(path) => (
                    path.parent().map(Path::to_path_buf),
                    path.file_name()
                        .map(|name| name.to_string_lossy().into_owned()),
                ),
                None => (None, Some(suggested_file_name(&tab.title))),
            },
            None => return,
        };
        let directory = directory
            .or_else(dirs::document_dir)
            .or_else(dirs::home_dir)
            .unwrap_or_default();

        let path = cx.prompt_for_new_path(&directory, suggested.as_deref());
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(path))) = path.await else {
                return;
            };
            this.update_in(cx, |this, window, cx| this.save_to(id, &path, window, cx))
                .ok();
        })
        .detach();
    }

    /// 写入文件。草稿另存后变成文件标签；文件写入成功后删除对应的草稿，文件本身就是正文。
    fn save_to(&mut self, id: Uuid, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.editors.get(&id).cloned() else {
            return;
        };
        let text = editor.read(cx).text(cx);
        let line_ending = match self.tab(id).map(|tab| &tab.kind) {
            Some(TabKind::File {
                path: existing,
                line_ending,
                ..
            }) if existing == path => *line_ending,
            _ => LineEnding::Lf,
        };

        if let Err(error) = write_text_file(path, &text, line_ending) {
            log::warn!("saving {}: {error}", path.display());
            let message = self.t_path("error.save_failed", path);
            self.set_status(message, cx);
            return;
        }

        let language = language_for(path);
        let is_large = self.large.contains(&id);
        if let Some(tab) = self.tab_mut(id) {
            tab.title = file_title(path);
            tab.kind = TabKind::File {
                path: path.to_path_buf(),
                dirty: false,
                line_ending,
            };
            if !is_large {
                tab.language = language.to_string();
            }
        }
        if !is_large {
            editor.update(cx, |editor, cx| editor.set_language(language, cx));
        }
        self.dirty.remove(&id);
        if self.persist
            && let Err(error) = self.data.delete_draft(id)
        {
            log::warn!("deleting draft {id}: {error}");
        }

        let message = self.t_path("status.saved", path);
        self.set_status(message, cx);
        if path == self.data.settings_path() {
            self.reload_settings(window, cx);
        }
        self.schedule_save(cx);
    }

    // ----- 设置 -----

    fn on_open_settings(&mut self, _: &OpenSettings, window: &mut Window, cx: &mut Context<Self>) {
        let path = self.data.settings_path();
        if !path.exists()
            && let Err(error) = self.data.save_settings(&self.settings)
        {
            log::warn!("writing default settings: {error}");
            let message = self.t_path("error.save_failed", &path);
            self.set_status(message, cx);
            return;
        }
        self.open_path(&path, window, cx);
    }

    fn reload_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.data.load_settings() {
            Ok(settings) => {
                apply_settings(&settings, Some(window), cx);
                self.settings = settings;
                let message = self.t("status.settings_reloaded");
                self.set_status(message, cx);
            }
            Err(error) => log::warn!("reloading settings: {error}"),
        }
    }

    // ----- 文本处理 -----

    /// 按算子的 [`OpScope`] 决定一个选区对应的输入范围；`None` 表示该算子此时不可用。
    fn input_range(
        editor: &TextEditor,
        scope: OpScope,
        selection: Range<usize>,
        cx: &App,
    ) -> Option<Range<usize>> {
        if !selection.is_empty() {
            return Some(selection);
        }

        match scope {
            OpScope::Selection => None,
            OpScope::Line => Some(editor.line_range_at(selection.start, cx)),
            OpScope::Document => Some(0..editor.len(cx)),
            OpScope::Cursor => Some(selection),
        }
    }

    /// 选中 → 处理 → 写回并重新选中。多个选区时每个选区独立执行；`Report` 只取主选区。
    fn run_op(&mut self, action: &RunTextOp, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.active_editor().cloned() else {
            return;
        };
        let Some(op) = self.ops.iter().find(|op| op.id() == action.id) else {
            return;
        };
        let scope = op.scope();
        let selections = editor.read(cx).selections(cx);

        let mut edits = Vec::new();
        let mut report = None;
        let mut new_tab = None;
        for (index, selection) in selections.into_iter().enumerate() {
            let range = {
                let editor = editor.read(cx);
                Self::input_range(editor, scope, selection, cx)
            };
            let Some(range) = range else {
                if index == 0 {
                    let message = self.t("error.selection_required");
                    self.set_status(message, cx);
                    return;
                }
                continue;
            };
            let text = match scope {
                OpScope::Cursor => String::new(),
                _ => editor.read(cx).text_in(range.clone(), cx),
            };

            let params = OpParams::default();
            let input = OpInput {
                text: &text,
                params: &params,
                env: &SystemEnv,
            };
            let output = match op.apply(input) {
                Ok(output) => output,
                Err(error) => {
                    let message = i18n::t_args(self.locale, error.key, &error.args);
                    self.set_status(message, cx);
                    if let Some(location) = error.location {
                        let offset = range.start + offset_of(&text, location);
                        editor.update(cx, |editor, cx| {
                            editor.restore_carets(&[(offset, offset)], cx);
                            editor.focus(window, cx);
                        });
                    }
                    return;
                }
            };

            match output {
                OpOutput::Replace { text, selection } => {
                    let selection = selection.unwrap_or(0..text.len());
                    edits.push(Edit {
                        range,
                        text,
                        selection,
                    });
                }
                OpOutput::Insert { text } => {
                    let len = text.len();
                    edits.push(Edit {
                        range: range.end..range.end,
                        text,
                        selection: 0..len,
                    });
                }
                OpOutput::Report { items } if index == 0 => report = Some(items),
                OpOutput::Report { .. } => {}
                OpOutput::NewTab { text, .. } if index == 0 => new_tab = Some(text),
                OpOutput::NewTab { .. } => {}
            }
        }

        let status = report
            .map(|items| self.format_report(&items))
            .unwrap_or_default();
        self.set_status(status, cx);

        editor.update(cx, |editor, cx| editor.apply_edits(edits, window, cx));
        if let Some(text) = new_tab {
            self.new_draft(Some(text), window, cx);
        }
    }

    /// 把展示类结果拼成状态栏的一行：`标签: 值`，值为空时只显示标签。
    fn format_report(&self, items: &[ReportItem]) -> String {
        items
            .iter()
            .map(|item| {
                let label = self.t(item.key);
                if item.value.is_empty() {
                    label
                } else {
                    format!("{label}: {}", item.value)
                }
            })
            .collect::<Vec<_>>()
            .join("  ·  ")
    }

    // ----- 绘制 -----

    fn render_tab_bar(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let active = self
            .session
            .active
            .and_then(|id| self.session.tabs.iter().position(|tab| tab.id == id))
            .unwrap_or(0);
        let untitled = self.t("tab.untitled");
        let close_label: SharedString = self.t("tab.close").into();
        let entity = cx.entity();

        let tabs = self
            .session
            .tabs
            .iter()
            .enumerate()
            .map(|(index, tab)| {
                let mut title = if tab.title.is_empty() {
                    untitled.clone()
                } else {
                    tab.title.clone()
                };
                if matches!(tab.kind, TabKind::File { dirty: true, .. }) {
                    title.insert_str(0, "● ");
                }
                let id = tab.id;
                let entity = entity.clone();
                let close = Button::new(("close-tab", index))
                    .icon(IconName::Close)
                    .ghost()
                    .xsmall()
                    .tooltip(close_label.clone())
                    .on_click(move |_, window, cx| {
                        cx.stop_propagation();
                        entity.update(cx, |this, cx| this.close(id, window, cx));
                    });
                TabItem::new().label(title).suffix(close)
            })
            .collect::<Vec<_>>();

        let on_click_entity = entity.clone();
        let menu_entity = entity.clone();
        let new_entity = entity;
        let ids: Vec<Uuid> = self.session.tabs.iter().map(|tab| tab.id).collect();
        let active_id = self.session.active;
        let compare_label: SharedString = self.t("command.compare_with_active").into();
        let close_menu_label: SharedString = self.t("command.close_tab").into();
        TabBar::new("tabs")
            .children(tabs)
            .selected_index(active)
            .on_click(move |index, window, cx| {
                let index = *index;
                on_click_entity.update(cx, |this, cx| this.activate_index(index, window, cx));
            })
            .context_menu(move |index, menu, _, _| {
                let Some(id) = ids.get(index).copied() else {
                    return menu;
                };
                let compare_entity = menu_entity.clone();
                let close_entity = menu_entity.clone();
                let menu = if Some(id) == active_id {
                    menu
                } else {
                    menu.item(PopupMenuItem::new(compare_label.clone()).on_click(
                        move |_, window, cx| {
                            compare_entity.update(cx, |this, cx| this.compare_with(id, window, cx));
                        },
                    ))
                };
                menu.item(PopupMenuItem::new(close_menu_label.clone()).on_click(
                    move |_, window, cx| {
                        close_entity.update(cx, |this, cx| this.close(id, window, cx));
                    },
                ))
            })
            .suffix(
                Button::new("new-tab")
                    .icon(IconName::Plus)
                    .ghost()
                    .small()
                    .tooltip(SharedString::from(self.t("tab.new")))
                    .on_click(move |_, window, cx| {
                        new_entity.update(cx, |this, cx| this.new_draft(None, window, cx));
                    }),
            )
    }
}

impl Render for Workbench {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tab_bar = self.render_tab_bar(cx);
        let theme = cx.theme();
        let status_bar = div()
            .h(px(24.))
            .px_2()
            .flex()
            .items_center()
            .text_xs()
            .text_color(theme.muted_foreground)
            .border_t_1()
            .border_color(theme.border)
            .child(self.status.clone());
        let editor = self.active_editor().cloned();
        let compare = self.render_compare(cx);
        let body = match compare {
            Some(compare) => div().size_full().child(compare),
            None => div().size_full().children(editor),
        };

        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(theme.background)
            .text_color(theme.foreground)
            .on_action(cx.listener(Self::run_op))
            .on_action(cx.listener(Self::on_new_tab))
            .on_action(cx.listener(Self::on_close_tab))
            .on_action(cx.listener(Self::on_reopen_closed))
            .on_action(cx.listener(Self::on_next_tab))
            .on_action(cx.listener(Self::on_previous_tab))
            .on_action(cx.listener(Self::on_open_file))
            .on_action(cx.listener(Self::on_save))
            .on_action(cx.listener(Self::on_save_as))
            .on_action(cx.listener(Self::on_open_settings))
            .on_action(cx.listener(Self::on_command_palette))
            .on_action(cx.listener(Self::on_compare_tabs))
            .on_drop(cx.listener(Self::on_drop_paths))
            .child(tab_bar)
            .child(div().flex_1().min_h_0().child(body))
            .child(status_bar)
    }
}

/// 把从 1 开始的行列（列按字符计）换算成 `text` 里的字节偏移；越界时停在行尾或文末。
fn offset_of(text: &str, location: TextLocation) -> usize {
    let mut line_start = 0;
    for _ in 1..location.line.max(1) {
        match text[line_start..].find('\n') {
            Some(newline) => line_start += newline + 1,
            None => return text.len(),
        }
    }

    let line_end = text[line_start..]
        .find('\n')
        .map_or(text.len(), |newline| line_start + newline);
    let column = location.column.saturating_sub(1);
    text[line_start..line_end]
        .char_indices()
        .nth(column)
        .map_or(line_end, |(offset, _)| line_start + offset)
}

/// 写入草稿正文与会话。失败只记日志：下一次变化会再写一次。
fn write_all(data: &DataDir, texts: &[(Uuid, String)], session: &Session) {
    for (id, text) in texts {
        if let Err(error) = data.write_draft(*id, text) {
            log::warn!("writing draft {id}: {error}");
        }
    }
    if let Err(error) = data.save_session(session) {
        log::warn!("writing session: {error}");
    }
}

/// 应用设置中的主题与字体。界面语言只在启动时决定。
pub fn apply_settings(settings: &Settings, window: Option<&mut Window>, cx: &mut App) {
    match settings.theme {
        ThemeSetting::System => Theme::sync_system_appearance(window, cx),
        ThemeSetting::Light => Theme::change(ThemeMode::Light, window, cx),
        ThemeSetting::Dark => Theme::change(ThemeMode::Dark, window, cx),
    }

    let family = settings.font_family.trim().to_string();
    let size = settings.font_size.clamp(8.0, 48.0);
    Theme::update(cx, |theme| {
        if !family.is_empty() {
            theme.mono_font_family = family.into();
        }
        theme.mono_font_size = px(size);
    });
}

/// 文件标签的标题：文件名。
fn file_title(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}

/// 另存为时建议的文件名：标题里不能做文件名的字符换成 `_`，空标题用 `untitled`。
fn suggested_file_name(title: &str) -> String {
    let stem: String = title
        .trim_end_matches('…')
        .chars()
        .map(|ch| match ch {
            '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            ch if ch.is_control() => '_',
            ch => ch,
        })
        .collect();
    let stem = stem.trim();
    if stem.is_empty() {
        "untitled.txt".to_string()
    } else {
        format!("{stem}.txt")
    }
}

/// 按扩展名推断语言；认不出时用纯文本。
pub fn language_for(path: &Path) -> &'static str {
    let ext = path
        .extension()
        .and_then(|ext| ext.to_str())
        .map(str::to_ascii_lowercase);
    match ext.as_deref() {
        Some("json") => "json",
        Some("md" | "markdown") => "markdown",
        Some("rs") => "rust",
        Some("go") => "go",
        Some("py") => "python",
        Some("js" | "mjs" | "cjs") => "javascript",
        Some("ts") => "typescript",
        Some("yaml" | "yml") => "yaml",
        Some("toml") => "toml",
        Some("sql") => "sql",
        Some("sh" | "bash") => "bash",
        Some("html" | "htm") => "html",
        Some("css") => "css",
        Some("java") => "java",
        _ => "plain",
    }
}

#[cfg(test)]
mod tests {
    use super::{language_for, suggested_file_name};
    use std::path::Path;

    #[test]
    fn suggested_names_are_valid_file_names() {
        assert_eq!(
            suggested_file_name("select 1; -- a/b"),
            "select 1; -- a_b.txt"
        );
        assert_eq!(suggested_file_name(""), "untitled.txt");
        assert_eq!(suggested_file_name("很长的标题…"), "很长的标题.txt");
    }

    #[test]
    fn language_follows_extension() {
        assert_eq!(language_for(Path::new("a/B.JSON")), "json");
        assert_eq!(language_for(Path::new("notes")), "plain");
    }

    #[test]
    fn line_and_column_map_to_byte_offsets() {
        use notelet_core::textops::TextLocation;

        let text = "ab\n中文x\nlast";
        let at = |line, column| super::offset_of(text, TextLocation { line, column });
        assert_eq!(at(1, 1), 0);
        assert_eq!(at(2, 3), "ab\n中文".len());
        assert_eq!(at(2, 99), "ab\n中文x".len(), "列越界停在行尾");
        assert_eq!(at(9, 1), text.len(), "行越界停在文末");
    }
}
