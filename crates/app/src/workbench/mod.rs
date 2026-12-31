//! 主视图：标题栏（含标签）、工具栏、编辑器与状态栏。负责标签的增删切换、草稿自动保存、
//! 打开与保存文件、应用设置，以及把文本处理算子接到当前编辑器。
//!
//! 标签的元数据由 [`Session`] 持有；编辑器按需创建：只有被激活过的标签才读取正文、创建编辑器。
//! 外框见 [`chrome`]，菜单见 [`menus`]，命令面板见 [`palette`]，两标签对比见 [`compare`]。

mod chrome;
mod close_dirty;
mod closing;
mod code_theme;
mod compare;
mod external;
mod file_assoc_dialog;
mod find;
#[cfg(test)]
mod flow_tests;
mod history;
mod line_tool;
mod tool_icons;
mod tools_page;
use line_tool::LineToolKind;
mod material;
mod menus;
mod mini;
mod motion;
mod palette;
mod preview;
mod report;
mod settings_page;
mod style;
mod time_tool;
mod toolbar;
mod unsaved;

pub(crate) use find::FIND_KEY_CONTEXT;
pub(crate) use preview::LANGUAGES;
pub(crate) use style::apply_palette;
mod zoom;

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::time::Duration;

use chrono::Utc;
use futures::StreamExt as _;
use gpui_kit::component::command::CommandState;
use gpui_kit::component::input::{CursorBlink, InputState};
use gpui_kit::component::menu::AppMenuBar;
use gpui_kit::component::{ActiveTheme as _, Theme, ThemeMode, WindowExt as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Action, App, AppContext as _, Context, Entity, ExternalPaths, FocusHandle,
    InteractiveElement as _, IntoElement, ParentElement as _, PathPromptOptions, Render,
    SharedString, Styled as _, Subscription, Task, Window, actions, div, px,
};
use notelet_core::fileio::{
    DiskStamp, FileEncoding, ReadTextError, WriteTextError, read_text_file, read_text_file_as,
    write_text_file,
};
use notelet_core::i18n;
use notelet_core::instance;
use notelet_core::large;
use notelet_core::session::TabId;
use notelet_core::session::{CaretState, PreviewMode, Session, Tab, TabKind, TabLabel};
use notelet_core::settings::{
    CloseAction, CloseLastTab, Settings, Theme as ThemeSetting, WindowMaterial,
};
use notelet_core::store::DataDir;
use notelet_core::textops::{
    OpCategory, OpInput, OpOutput, OpParams, OpScope, SystemEnv, TextLocation, TextOp, registry,
    trim_range,
};
use notelet_shell::actions::{Replace, Search};
use notelet_shell::{
    Edit, EditMenuLabels, EditorOptions, MarkdownPreview, MenuGroup, MenuItem, TextEditor,
    TextEditorEvent,
};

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
        OpenHistory,
        CommandPalette,
        CompareTabs,
        SwitchTab,
        CompareWithDisk,
        ReloadFromDisk,
        RenameTab,
        CloseOtherTabs,
        CloseTabsToRight,
        ToggleMenuBar,
        ToggleToolbar,
        ToggleStatusBar,
        ToggleSoftWrap,
        ToggleWhitespace,
        ToggleLineBreaks,
        CycleTheme,
        OpenDataDir,
        About,
        Quit,
        CyclePreview,
        ChangeLanguage,
        GoToLine,
        FindInAllTabs,
        SelectAllMatches,
        OpenFavorites,
        ToggleMini,
        ToggleMiniPin,
        ZoomIn,
        ZoomOut,
        ZoomReset,
        // 以下只出现在 macOS 的应用菜单与「窗口」菜单里。
        HideApp,
        HideOtherApps,
        ShowAllApps,
        MinimizeWindow,
        ZoomWindow,
    ]
);

/// 设置 Markdown 标签的显示方式。
#[derive(Clone, PartialEq, Action)]
#[action(namespace = notelet, no_json)]
pub struct SetPreview {
    pub mode: PreviewMode,
}

/// 设置活动标签的语言（语法高亮）。
#[derive(Clone, PartialEq, Action)]
#[action(namespace = notelet, no_json)]
pub struct SetLanguage {
    pub language: &'static str,
}

/// 切换到指定主题。
#[derive(Clone, PartialEq, Action)]
#[action(namespace = notelet, no_json)]
pub struct SetTheme {
    pub theme: ThemeSetting,
}

/// 重新打开「最近关闭」里的指定标签。
#[derive(Clone, PartialEq, Action)]
#[action(namespace = notelet, no_json)]
pub struct ReopenClosed {
    pub id: TabId,
}

/// 打开收藏里的一个文件。
#[derive(Clone, PartialEq, Action)]
#[action(namespace = notelet, no_json)]
pub struct OpenFavorite {
    pub path: PathBuf,
}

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
    editors: HashMap<TabId, Entity<TextEditor>>,
    editor_subscriptions: HashMap<TabId, Subscription>,
    /// 以大文件模式打开的标签。
    large: HashSet<TabId>,
    /// 正文改过、还没写盘的标签。
    dirty: HashSet<TabId>,
    /// 文件标签对应的磁盘文件上次读写后的状态，用来发现文件被别的程序改过，见 [`external`]。
    disk_stamps: HashMap<TabId, DiskStamp>,
    /// 当前安装的菜单里，「与磁盘文件对比 / 从磁盘重新载入」是否可用。
    disk_menu_enabled: bool,
    /// 打开后在磁盘上消失了的文件标签。
    missing_files: HashSet<TabId>,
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
    /// 展开时的菜单栏，内容来自 `cx.set_menus`。
    menu_bar: Entity<AppMenuBar>,
    /// 按 Alt 临时展开的菜单栏。
    menu_bar_open: bool,
    /// 刚按下了单独的 Alt：松开前没有其它输入就切换菜单栏。
    alt_armed: bool,
    /// 这个时刻之前的 Alt 不算数，见 [`Self::bring_to_front`]。
    alt_ignored_until: Option<std::time::Instant>,
    /// 正在显示设置页；显示时代替编辑器。
    settings_open: bool,
    /// 打开设置页时先显示第几页；测试与截图脚本（`NOTELET_BENCH_VIEW=settings:N`）用。
    pub(crate) settings_start_page: usize,
    /// 设置页选中的页面等状态。设置标签开着时一直保留（切到别的标签再回来仍在原来那页），关掉标签时丢弃。
    settings_state: Option<Entity<gpui_kit::component::setting::SettingsState>>,
    /// 设置页正在录制这个命令的新快捷键。
    shortcut_recording: Option<&'static str>,
    /// 录制时拦截按键，在快捷键生效之前拿到它；不录制时不存在。
    shortcut_recorder: Option<Subscription>,
    /// 标签条上有设置标签。切到别的标签后它还留着，点它回到设置页；关掉它才消失。不进会话。
    settings_tab: bool,
    /// 设置页的焦点，聚焦后 `Esc` 才能关闭设置页。
    settings_focus: FocusHandle,
    /// 正在显示「历史」页；和设置页一样代替编辑器，二者最多显示一个。
    history_open: bool,
    /// 标签条上有「历史」标签，规则同 [`Self::settings_tab`]。
    history_tab: bool,
    history_focus: FocusHandle,
    /// 设置页「工具」里的搜索框，打开设置页时创建。
    tools_search: Option<(Entity<InputState>, Subscription)>,
    /// 「历史」页的搜索框与筛选；第一次打开时创建。
    history: Option<history::HistoryView>,
    /// 主视图自己的焦点：编辑器不显示时（对比视图）落在这里，快捷键与菜单命令才有人接。
    root_focus: FocusHandle,
    /// 系统字体名，第一次打开设置页时枚举。
    font_names: Option<std::rc::Rc<Vec<SharedString>>>,
    /// 设置页的两个字体下拉（界面字体、编辑器字体），可输入过滤；关掉设置页时丢弃。
    font_selects: Option<settings_page::FontSelects>,
    /// 主视图所在的窗口。拿不到 `Window` 的回调（如预览事件）要改编辑器时经它更新。
    window_handle: gpui_kit::AnyWindowHandle,
    /// 活动标签的 Markdown 预览，只在分屏或预览时存在。
    preview: Option<(TabId, Entity<MarkdownPreview>)>,
    preview_subscription: Option<Subscription>,
    /// 防抖中的预览刷新。
    preview_task: Option<Task<()>>,
    /// 分屏时最近一次由哪一边带动滚动、在什么时候，见 [preview::ScrollDriver]。
    scroll_driver: Option<(preview::ScrollDriver, std::time::Instant)>,
    /// 任何按键都取消「单独按 Alt」。被快捷键处理掉的按键（如 `Alt+↑`）不会走到按键监听，只能在这里看到。
    _keystrokes: Subscription,
    /// 窗口失去焦点时让光标停闪，见 [`set_cursor_blink`]。
    _activation: Subscription,
    /// 标题栏标签条的滚动位置；切换标签时把活动标签滚到可见处。
    tab_scroll: gpui_kit::ScrollHandle,
    /// 「关闭到托盘」打开时的托盘图标。
    tray: Option<crate::tray::Tray>,
    /// 最近打开的对话框（重命名、转到行）里输入框的焦点；它有焦点时 [`Self::focus_content`] 不抢。
    dialog_focus: Option<FocusHandle>,
    /// 关闭询问框里「记住选择」的勾选状态。
    close_remember: bool,
    /// 到时清掉左下角消息的任务。
    status_task: Option<Task<()>>,
    /// 结果浮窗；没有结果时为 None。
    report: Option<report::ReportPanel>,
    /// 「合并行…」「拆分行…」的参数浮窗。
    line_tool: Option<line_tool::LineTool>,
    /// 「插入时间…」的格式浮窗。
    time_tool: Option<time_tool::TimeTool>,
    /// 在结果浮窗里按下鼠标时焦点移到这里，Ctrl+C 才复制浮窗里选中的字，而不是编辑器的选区。
    report_focus: FocusHandle,
    /// 查找替换栏；第一次打开时创建。
    find: Option<find::FindBar>,
    /// 画着查找高亮的标签，切换标签或关闭查找栏时清掉。
    find_decorated: Option<TabId>,
    /// 设置页里「插入时间格式」选了自定义：格式串恰好等于预设时也保持显示输入框。
    time_format_custom: bool,
    /// Markdown 分屏里编辑器与预览的宽度分配；放在这里才能在切标签、切显示方式后保持。
    preview_split: Entity<gpui_kit::component::ResizableState>,
    /// 实际生效的窗口材质（系统不支持时是 `None`），见 [`material::effective`]。
    material: WindowMaterial,
    /// 标签悬停与切换动画的状态。
    tab_motion: motion::TabMotionState,
    /// 小窗模式时的状态。
    mini: Option<mini::MiniState>,
    /// 编辑区缩放，只在本次运行有效。
    zoom: zoom::ZoomState,
    /// 资源管理器右键菜单的状态，打开设置页时从注册表读一次。
    explorer_menu: crate::explorer_menu::MenuStatus,
    /// 文件关联的状态（仅 Windows），打开设置页时从注册表读一次。
    file_assoc: crate::file_assoc::AssocStatus,
    /// 文件类型选择弹窗里勾着的扩展名，点「确定」才写进注册表。
    file_assoc_draft: Vec<&'static str>,
    /// 网络图片缓存占用的字节数，打开设置页和清除后刷新。
    image_cache_bytes: u64,
    /// 「关于」页「检查更新」的状态；只在用户点按钮时变化。
    update_check: settings_page::UpdateCheck,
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
            disk_stamps: HashMap::new(),
            disk_menu_enabled: false,
            missing_files: HashSet::new(),
            ops: registry(),
            status: startup.status.unwrap_or_default().into(),
            save_task: None,
            write_task: None,
            palette: None,
            tab_picker: None,
            compare: None,
            menu_bar: AppMenuBar::new(cx),
            menu_bar_open: false,
            alt_armed: false,
            alt_ignored_until: None,
            settings_open: false,
            settings_tab: false,
            settings_start_page: 0,
            settings_state: None,
            shortcut_recording: None,
            shortcut_recorder: None,
            settings_focus: cx.focus_handle(),
            history_open: false,
            history_tab: false,
            history_focus: cx.focus_handle(),
            tools_search: None,
            history: None,
            root_focus: cx.focus_handle(),
            font_names: None,
            font_selects: None,
            window_handle: window.window_handle(),
            preview: None,
            preview_subscription: None,
            preview_task: None,
            scroll_driver: None,
            _keystrokes: cx.observe_keystrokes(|this, _, _, _| this.alt_armed = false),
            _activation: cx.observe_window_activation(window, |this, window, cx| {
                let active = window.is_window_active();
                set_cursor_blink(active, cx);
                // 按着 Alt 离开窗口（Alt+F4 关到托盘、Alt+Tab）收不到松开；窗口激活时平台会补发一次
                // 「修饰键已松开」，不在这里取消就会被当成单独按了 Alt，菜单栏自己展开。
                if !active {
                    this.alt_armed = false;
                } else {
                    this.check_external_changes(window, cx);
                }
            }),
            tab_scroll: gpui_kit::ScrollHandle::new(),
            tray: None,
            dialog_focus: None,
            close_remember: false,
            status_task: None,
            report: None,
            line_tool: None,
            time_tool: None,
            report_focus: cx.focus_handle(),
            find: None,
            find_decorated: None,
            time_format_custom: false,
            preview_split: cx.new(|_| gpui_kit::component::ResizableState::default()),
            material: WindowMaterial::None,
            tab_motion: motion::TabMotionState::default(),
            mini: None,
            zoom: zoom::ZoomState::new(window, cx),
            explorer_menu: crate::explorer_menu::MenuStatus::Absent,
            file_assoc: crate::file_assoc::AssocStatus::default(),
            file_assoc_draft: Vec::new(),
            image_cache_bytes: 0,
            update_check: settings_page::UpdateCheck::Idle,
        };
        let status = this.status.clone();
        this.set_status(status, cx);
        this.sync_tray(window, cx);
        this.dedupe_closed_files(cx);

        this.refresh_menus(cx);
        if let Some(id) = this.session.active {
            this.ensure_editor(id, None, window, cx);
            this.sync_preview(cx);
        }
        if let Some(path) = startup.open {
            this.open_path(&path, window, cx);
        }
        // 材质要改 Root 的底色，Root 在主视图建好之后才有，推迟到这次更新结束。
        cx.defer_in(window, |this, window, cx| this.apply_material(window, cx));
        cx.observe_window_bounds(window, |this, window, _| {
            material::refresh_after_resize(this.material, window);
        })
        .detach();
        this
    }

    /// 按设置套上窗口材质，并按材质调整标题栏的不透明度。
    pub(super) fn apply_material(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.material = material::effective(self.settings.material);
        let dark = Theme::global(cx).mode.is_dark();
        material::apply(self.material, dark, window, cx);
        apply_settings(&self.settings, Some(window), cx);
        if self.zoom.percent != zoom::ZOOM_DEFAULT {
            zoom::apply_editor_zoom(&self.settings, self.zoom.percent, cx);
        }
        cx.notify();
    }

    fn t(&self, key: &str) -> String {
        i18n::t(self.locale, key)
    }

    fn t_path(&self, key: &str, path: &Path) -> String {
        i18n::t_args(self.locale, key, &[("path", path.display().to_string())])
    }

    /// 读文件失败时给用户看的消息。
    fn read_error_message(&self, error: &ReadTextError, path: &Path) -> String {
        let key = match error {
            ReadTextError::Undecodable => "error.undecodable",
            ReadTextError::Io(_) => "error.open_failed",
        };
        self.t_path(key, path)
    }

    /// 在左下角显示一条消息，[`STATUS_DURATION`] 后自动消失。
    fn set_status(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.status = text.into();
        self.status_task = (!self.status.is_empty()).then(|| {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(STATUS_DURATION).await;
                this.update(cx, |this, cx| {
                    this.status = SharedString::default();
                    cx.notify();
                })
                .ok();
            })
        });
        cx.notify();
    }

    /// 设置页或「历史」页正代替编辑器显示。
    fn page_open(&self) -> bool {
        self.settings_open || self.history_open
    }

    /// 收起设置页与「历史」页（标签还留在标签条上），回到编辑器。
    fn hide_pages(&mut self) {
        self.settings_open = false;
        self.history_open = false;
    }

    fn active_editor(&self) -> Option<&Entity<TextEditor>> {
        self.editors.get(&self.session.active?)
    }

    fn tab(&self, id: TabId) -> Option<&Tab> {
        self.session.tabs.iter().find(|tab| tab.id == id)
    }

    fn tab_mut(&mut self, id: TabId) -> Option<&mut Tab> {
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
            show_line_breaks: self.settings.show_line_breaks,
            line_numbers: self.settings.show_line_numbers,
            tab_size: self.settings.tab_size,
            tab_inserts_spaces: self.settings.tab_inserts_spaces,
            auto_close: self.settings.auto_close,
            smart_home: self.settings.smart_home,
            selection_highlight: self.settings.selection_highlight,
        }
    }

    /// 读取标签正文：优先读草稿（包括文件标签未保存的修改），没有草稿的文件标签读文件本身。
    fn load_text(&mut self, id: TabId, cx: &mut Context<Self>) -> String {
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
        // 优先按标签记着的编码读（用户可能手动换过）；文件被别的程序改过导致读不了时再自动判断。
        match read_text_file_as(path, tab.encoding()).or_else(|_| read_text_file(path)) {
            Ok(file) => file.text,
            Err(error) => {
                let message = self.read_error_message(&error, path);
                self.set_status(message, cx);
                String::new()
            }
        }
    }

    /// 确保标签有编辑器；`text` 为 `None` 时从磁盘读取正文。
    fn ensure_editor(
        &mut self,
        id: TabId,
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
        let labels = self.edit_menu_labels();
        let carets: Vec<(usize, usize)> = tab
            .carets
            .iter()
            .map(|caret| (caret.anchor, caret.offset))
            .collect();

        let editor = cx.new(|cx| {
            let mut editor = TextEditor::new(&options, &text, window, cx);
            editor.set_context_menu(labels, groups);
            if !carets.is_empty() {
                editor.restore_carets(&carets, cx);
            }
            editor
        });
        editor
            .read(cx)
            .restore_top_line(tab.scroll.top_line, window);

        let subscription = cx.subscribe(&editor, move |this, _, event: &TextEditorEvent, cx| {
            match event {
                TextEditorEvent::Changed => this.on_text_changed(id, cx),
                // 状态栏显示光标位置。
                TextEditorEvent::CursorMoved => cx.notify(),
                TextEditorEvent::Scrolled => {
                    if this.take_scroll_lead(preview::ScrollDriver::Editor) {
                        this.sync_preview_scroll(id, cx);
                    }
                }
            }
        });
        self.editors.insert(id, editor);
        self.editor_subscriptions.insert(id, subscription);
        self.record_disk_stamp(id);
        // 旧版本存的草稿没有摘要，第一次加载时补上。
        self.update_summary(id, cx);
    }

    /// 按设置里的分组与顺序排好的文本工具。
    pub(super) fn arranged_ops(
        &self,
    ) -> Vec<(OpCategory, Vec<&dyn notelet_core::textops::TextOp>)> {
        notelet_core::textops::arrange(&self.ops, &self.settings.tools)
    }

    /// 右键菜单：每个算子分类一个子菜单（设置里隐藏的不列）。
    fn menu_groups(&self) -> Vec<MenuGroup> {
        self.arranged_ops()
            .into_iter()
            .map(|(category, group)| MenuGroup {
                label: self.t(category.label_key()).into(),
                items: group
                    .iter()
                    .filter(|op| self.settings.tools.in_menu(op.id()))
                    .map(|op| MenuItem {
                        label: self.t(op.label_key()).into(),
                        action: Box::new(RunTextOp { id: op.id() }),
                        requires_selection: menus::requires_selection(op.scope()),
                    })
                    .collect(),
            })
            .filter(|group| !group.items.is_empty())
            .collect()
    }

    fn edit_menu_labels(&self) -> EditMenuLabels {
        EditMenuLabels {
            cut: self.t("command.cut").into(),
            copy: self.t("command.copy").into(),
            paste: self.t("command.paste").into(),
            select_all: self.t("command.select_all").into(),
        }
    }

    /// 标签的显示名：用户起的名字、文件名或「未命名 N」。
    fn display_title(&self, tab: &Tab) -> String {
        match tab.label() {
            TabLabel::Custom(title) => title.to_string(),
            TabLabel::File(name) => name,
            TabLabel::Summary(summary) => summary.to_string(),
            TabLabel::Untitled(number) => {
                i18n::t_args(self.locale, "tab.untitled_n", &[("n", number.to_string())])
            }
        }
    }

    fn drop_editor(&mut self, id: TabId) {
        self.editors.remove(&id);
        self.editor_subscriptions.remove(&id);
        self.large.remove(&id);
        self.disk_stamps.remove(&id);
        self.missing_files.remove(&id);
    }

    fn on_text_changed(&mut self, id: TabId, cx: &mut Context<Self>) {
        self.dirty.insert(id);
        if self.session.active == Some(id) {
            self.schedule_find_refresh(false, cx);
        }
        self.update_summary(id, cx);
        self.schedule_preview_update(id, cx);
        if let Some(TabKind::File { dirty, .. }) = self.tab_mut(id).map(|tab| &mut tab.kind) {
            *dirty = true;
        }
        self.schedule_save(cx);
        cx.notify();
    }

    /// 草稿的摘要（标签名）跟着正文第一行变；只看开头一段，不复制全文。
    fn update_summary(&mut self, id: TabId, cx: &mut Context<Self>) {
        /// 摘要只取第一行非空内容，开头这么多字节里没有就当作没有。
        const SUMMARY_SCAN: usize = 4096;

        if !self
            .tab(id)
            .is_some_and(|tab| matches!(tab.kind, TabKind::Draft))
        {
            return;
        }
        let Some(editor) = self.editors.get(&id) else {
            return;
        };
        let head = editor.read(cx).text_in(0..SUMMARY_SCAN, cx);
        let summary = notelet_core::session::summary_of(&head);
        let Some(tab) = self.tab_mut(id) else {
            return;
        };
        if tab.summary != summary {
            tab.summary = summary;
            self.refresh_menus(cx);
        }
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

    /// 取出待写盘的草稿正文。关闭了草稿持久化时不写正文，只写会话元数据。
    fn take_dirty_texts(&mut self, cx: &App) -> Vec<(TabId, String)> {
        let mut texts = Vec::new();
        if !self.settings.persist_drafts {
            self.dirty.clear();
            return texts;
        }
        for id in self.dirty.drain() {
            let Some(editor) = self.editors.get(&id) else {
                continue;
            };
            texts.push((id, editor.read(cx).text(cx)));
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
        if !self.settings.persist_drafts {
            // 退出即丢弃：设置是在 Notelet 关着时改的，启动时读到的旧草稿也删掉。
            self.delete_draft_files();
        }
    }

    /// 删除所有标签（含最近关闭）的草稿文件。文件标签的文件本身不动。
    fn delete_draft_files(&self) {
        let ids = self.session.tabs.iter().map(|tab| tab.id).chain(
            self.session
                .recently_closed
                .iter()
                .map(|closed| closed.tab.id),
        );
        for id in ids {
            if let Err(error) = self.data.delete_draft(id) {
                log::warn!("deleting draft {id}: {error}");
            }
        }
    }

    fn capture_window_state(&mut self, window: &Window) {
        // 小窗时记下进入小窗前的位置，下次启动是正常窗口。
        let bounds = self
            .mini
            .map_or_else(|| window.window_bounds(), |mini| mini.restore);
        let rect = bounds.get_bounds();
        let state = &mut self.session.window;
        state.maximized = matches!(bounds, gpui_kit::WindowBounds::Maximized(_));
        state.width = f32::from(rect.size.width);
        state.height = f32::from(rect.size.height);
        state.x = Some(f32::from(rect.origin.x));
        state.y = Some(f32::from(rect.origin.y));
    }

    // ----- 标签 -----

    fn activate(&mut self, id: TabId, window: &mut Window, cx: &mut Context<Self>) {
        if self.tab(id).is_none() {
            return;
        }

        self.capture_view_state(cx);
        self.compare = None;
        if self.session.active != Some(id) || self.page_open() {
            self.note_tab_switch();
            self.report = None;
            self.line_tool = None;
            self.time_tool = None;
        }
        self.hide_pages();
        self.stop_shortcut_recording(cx);
        self.session.active = Some(id);
        if let Some(index) = self.session.tabs.iter().position(|tab| tab.id == id) {
            self.tab_scroll.scroll_to_item(index);
        }
        self.ensure_editor(id, None, window, cx);
        self.sync_preview(cx);
        self.focus_content(window, cx);
        self.refresh_find(false, cx);
        let status: SharedString = if self.large.contains(&id) {
            self.t("status.large_file").into()
        } else {
            SharedString::default()
        };
        self.set_status(status, cx);
        self.schedule_save(cx);
        self.sync_disk_menu(cx);
        cx.notify();
        self.check_external_change(id, window, cx);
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

    /// 不询问地关闭标签：带修改的文件进「最近关闭」，空白草稿直接丢掉。
    pub(super) fn close_now(&mut self, id: TabId, window: &mut Window, cx: &mut Context<Self>) {
        let discard = self.is_blank_draft(id, cx);
        self.remove_tab(id, discard, window, cx);
    }

    /// 关闭标签；`discard` 时不进「最近关闭」，草稿文件（文件标签是未保存修改的副本）随之删除。
    pub(super) fn remove_tab(
        &mut self,
        id: TabId,
        discard: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let was_last = self.session.tabs.len() == 1;
        if discard {
            self.dirty.remove(&id);
        }
        // 「历史」里显示字数；文件标签记下关闭的时间。
        let chars = self
            .editors
            .get(&id)
            .map(|editor| editor.read(cx).text(cx).chars().count());
        let now = Utc::now();
        if let Some(tab) = self.session.tabs.iter_mut().find(|tab| tab.id == id) {
            if let Some(chars) = chars {
                tab.chars = chars;
            }
            if let TabKind::File { path, .. } = &tab.kind {
                let path = path.clone();
                self.session.note_recent_file(&path, now);
            }
        }
        // 先把这个标签未写盘的正文交给写盘任务，它会留在「最近关闭」里。
        self.flush(cx);
        self.drop_editor(id);
        if discard {
            self.session.discard_tab(id);
            self.delete_draft_after_writes(id, cx);
        } else {
            // 同一个文件只留一条：被替换掉的那条带着的草稿（旧的未保存修改）一起删掉。
            for replaced in self.session.close_tab(id, now).unwrap_or_default() {
                self.delete_draft_after_writes(replaced, cx);
            }
        }
        self.purge_closed(cx);
        self.refresh_menus(cx);
        if let Some(active) = self.session.active {
            self.activate(active, window, cx);
        }
        if was_last && self.settings.close_last_tab == CloseLastTab::CloseWindow {
            self.close_window_by_setting(window, cx);
        }
    }

    /// 没起过名字、内容为空（只有空白也算）的草稿。关闭它时不进「最近关闭」，草稿文件直接删掉。
    fn is_blank_draft(&self, id: TabId, cx: &App) -> bool {
        let Some(tab) = self.tab(id) else {
            return false;
        };
        if !matches!(tab.kind, TabKind::Draft) || !tab.title.trim().is_empty() {
            return false;
        }
        self.is_blank_text(id, cx)
    }

    /// 标签正文为空或只有空白。读不到草稿文件时按不为空处理。
    pub(super) fn is_blank_text(&self, id: TabId, cx: &App) -> bool {
        /// 超过这个长度不可能是空白，不用把正文复制出来看。
        const BLANK_SCAN_LIMIT: usize = 64 * 1024;

        let Some(tab) = self.tab(id) else {
            return false;
        };

        // 没加载过的标签（启动后没点开过）去读草稿文件。
        let text = match self.editors.get(&id) {
            Some(editor) => {
                let editor = editor.read(cx);
                if editor.len(cx) > BLANK_SCAN_LIMIT {
                    return false;
                }
                editor.text(cx)
            }
            None => match self.data.read_draft(tab) {
                Ok(text) => text.unwrap_or_default(),
                Err(error) => {
                    log::warn!("reading draft {id}: {error}");
                    return false;
                }
            },
        };
        text.trim().is_empty()
    }

    /// 排在已有的写盘之后删除草稿文件，免得先删掉、又被还没写完的旧内容写回来。
    fn delete_draft_after_writes(&mut self, id: TabId, cx: &mut Context<Self>) {
        if !self.persist {
            return;
        }

        let data = self.data.clone();
        let previous = self.write_task.take();
        self.write_task = Some(cx.background_spawn(async move {
            if let Some(previous) = previous {
                previous.await;
            }
            if let Err(error) = data.delete_draft(id) {
                log::warn!("deleting draft {id}: {error}");
            }
        }));
    }

    /// 按保留天数清理「最近关闭」并删除过期的草稿文件。启动、关闭标签、改保留天数时调用，不靠定时器。
    /// 启动时整理旧版本留下的重复：每个文件在「最近关闭」里只留一条，见 [`Session::dedupe_closed_files`]。
    fn dedupe_closed_files(&mut self, cx: &mut Context<Self>) {
        let removed = self.session.dedupe_closed_files();
        if removed.is_empty() {
            return;
        }
        if self.persist {
            for id in &removed {
                if let Err(error) = self.data.delete_draft(*id) {
                    log::warn!("deleting duplicate closed draft {id}: {error}");
                }
            }
        }
        self.refresh_menus(cx);
        self.schedule_save(cx);
    }

    fn purge_closed(&mut self, cx: &mut Context<Self>) {
        let days = self.settings.closed_draft_days;
        let purged = self.session.purge_closed(Utc::now(), days);
        if purged.is_empty() {
            return;
        }

        if self.persist {
            for id in &purged {
                if let Err(error) = self.data.delete_draft(*id) {
                    log::warn!("deleting expired draft {id}: {error}");
                }
            }
        }
        self.refresh_menus(cx);
        self.schedule_save(cx);
    }

    fn on_new_tab(&mut self, _: &NewTab, window: &mut Window, cx: &mut Context<Self>) {
        self.new_draft(None, window, cx);
    }

    fn on_close_tab(&mut self, _: &CloseTab, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings_open {
            self.close_settings_page(window, cx);
            return;
        }
        if self.history_open {
            self.close_history_page(window, cx);
            return;
        }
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
        let Some(id) = self
            .session
            .recently_closed
            .last()
            .map(|closed| closed.tab.id)
        else {
            return;
        };
        self.reopen(id, window, cx);
    }

    fn on_reopen_by_id(
        &mut self,
        action: &ReopenClosed,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.reopen(action.id, window, cx);
    }

    /// 把「最近关闭」里的标签放回标签栏末尾；编号被占用时重新编号。
    fn reopen(&mut self, id: TabId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(index) = self
            .session
            .recently_closed
            .iter()
            .position(|closed| closed.tab.id == id)
        else {
            return;
        };
        // 文件已经开着：切过去，不再开第二个标签；最近关闭里的那条（可能带着修改）留着。
        let open = self.session.recently_closed[index]
            .tab
            .file_path()
            .and_then(|path| {
                self.session
                    .tabs
                    .iter()
                    .find(|tab| tab.file_path() == Some(path))
            })
            .map(|tab| tab.id);
        if let Some(open) = open {
            self.activate(open, window, cx);
            return;
        }
        let closed = self.session.recently_closed.remove(index);
        self.session.tabs.push(closed.tab);
        self.session.assign_numbers();
        self.refresh_menus(cx);
        self.activate(id, window, cx);
        self.prompt_reopened_edits(id, window, cx);
    }

    fn on_rename_tab(&mut self, _: &RenameTab, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(id) = self.session.active {
            self.prompt_rename(id, window, cx);
        }
    }

    fn on_close_others(&mut self, _: &CloseOtherTabs, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(id) = self.session.active {
            self.close_others(id, window, cx);
        }
    }

    fn on_close_to_right(
        &mut self,
        _: &CloseTabsToRight,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(id) = self.session.active {
            self.close_to_right(id, window, cx);
        }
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
        self.open_path_with(path, true, window, cx);
    }

    /// 打开文件。`prompt_edits` 时，这个文件上次关闭时留有未保存的修改就弹出提示（恢复 / 对比 / 丢弃）；
    /// 从历史里明确选了「打开原文件」时不弹。
    pub(super) fn open_path_with(
        &mut self,
        path: &Path,
        prompt_edits: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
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
                let message = self.read_error_message(&error, path);
                self.set_status(message, cx);
                return;
            }
        };

        let tab = Tab {
            kind: TabKind::File {
                path: path.to_path_buf(),
                dirty: false,
                line_ending: file.line_ending,
                encoding: file.encoding,
            },
            language: language_for(path).to_string(),
            carets: vec![CaretState::at(0)],
            preview: self.settings.markdown_preview,
            ..Tab::new_draft()
        };
        let id = tab.id;
        self.session.tabs.push(tab);
        self.session.note_recent_file(path, Utc::now());
        self.ensure_editor(id, Some(file.text), window, cx);
        self.activate(id, window, cx);
        self.schedule_save(cx);
        if prompt_edits {
            self.prompt_closed_edits(id, path, window, cx);
        }
    }

    /// 丢掉文件标签里未保存的修改，从磁盘重新读取；`encoding` 为 `None` 时自动判断编码。
    /// keep_view 时尽量保留光标与滚动位置（文件被外部改过的重新载入），否则回到开头（换编码后字节偏移已经对不上）。
    pub(super) fn reload_from_disk(
        &mut self,
        id: TabId,
        encoding: Option<FileEncoding>,
        keep_view: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(path) = self.tab(id).and_then(Tab::file_path).map(Path::to_path_buf) else {
            return;
        };

        let view = keep_view
            .then(|| {
                self.editors.get(&id).map(|editor| {
                    let editor = editor.read(cx);
                    (editor.carets(cx), editor.top_line(cx))
                })
            })
            .flatten();
        let read = match encoding {
            Some(encoding) => read_text_file_as(&path, encoding),
            None => read_text_file(&path),
        };
        let file = match read {
            Ok(file) => file,
            Err(error) => {
                let message = match (&error, encoding) {
                    (ReadTextError::Undecodable, Some(encoding)) => i18n::t_args(
                        self.locale,
                        "error.undecodable_as",
                        &[
                            ("encoding", encoding.label().to_string()),
                            ("path", path.display().to_string()),
                        ],
                    ),
                    _ => self.read_error_message(&error, &path),
                };
                self.set_status(message, cx);
                return;
            }
        };

        if let Some(tab) = self.tab_mut(id) {
            tab.kind = TabKind::File {
                path,
                dirty: false,
                line_ending: file.line_ending,
                encoding: file.encoding,
            };
            match &view {
                Some((carets, top_line)) => {
                    tab.carets = carets
                        .iter()
                        .map(|&(anchor, offset)| CaretState {
                            anchor: external::clamp_to_boundary(&file.text, anchor),
                            offset: external::clamp_to_boundary(&file.text, offset),
                        })
                        .collect();
                    tab.scroll.top_line = *top_line;
                }
                None => {
                    tab.carets = vec![CaretState::at(0)];
                    tab.scroll = Default::default();
                }
            }
            tab.touch();
        }
        self.dirty.remove(&id);
        self.delete_draft_after_writes(id, cx);
        self.drop_editor(id);
        self.ensure_editor(id, Some(file.text), window, cx);
        if self.session.active == Some(id) {
            self.sync_preview(cx);
            self.focus_content(window, cx);
            self.refresh_find(false, cx);
        }
        self.schedule_save(cx);
        cx.notify();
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

    /// 「关闭窗口时」设为隐藏到托盘时托盘图标常驻；设为直接退出时移除。设为询问时只在选了托盘后才建。
    fn sync_tray(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.settings.close_action {
            CloseAction::Tray => self.ensure_tray(window, cx),
            CloseAction::Quit => self.tray = None,
            CloseAction::Ask => {}
        }
    }

    /// 托盘图标不在时建一个，并处理托盘发来的命令。
    fn ensure_tray(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.tray.is_some() {
            return;
        }

        let labels = crate::tray::TrayLabels {
            tooltip: self.t("app.name"),
            show: self.t("tray.show"),
            new_tab: self.t("command.new_tab"),
            quit: self.t("command.quit"),
        };
        let (sender, mut commands) = futures::channel::mpsc::unbounded();
        self.tray = crate::tray::Tray::new(labels, sender);
        // 托盘图标移除时发送端随之释放，这个任务也就结束了。
        cx.spawn_in(window, async move |this, cx| {
            while let Some(command) = commands.next().await {
                let result = this.update_in(cx, |this, window, cx| match command {
                    crate::tray::TrayCommand::Show => this.bring_to_front(window),
                    crate::tray::TrayCommand::NewTab => {
                        this.bring_to_front(window);
                        this.new_draft(None, window, cx);
                    }
                    crate::tray::TrayCommand::Quit => this.on_quit(&Quit, window, cx),
                });
                if result.is_err() {
                    return;
                }
            }
        })
        .detach();
    }

    /// 显示窗口（隐藏在托盘或最小化时）并带到前台。
    ///
    /// gpui 在 Windows 上为了能抢到前台，会模拟按一下 Alt；随后一小段时间里的 Alt 不切换菜单栏。
    fn bring_to_front(&mut self, window: &mut Window) {
        self.alt_armed = false;
        self.alt_ignored_until = Some(std::time::Instant::now() + SIMULATED_ALT_GRACE);
        crate::tray::show_window(window);
    }

    /// 处理再次启动的进程发来的请求：把窗口带到前台，打开它带来的文件。
    pub fn listen_for_instances(
        &mut self,
        mut requests: futures::channel::mpsc::UnboundedReceiver<instance::Request>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.spawn_in(window, async move |this, cx| {
            while let Some(request) = requests.next().await {
                let result = this.update_in(cx, |this, window, cx| {
                    this.bring_to_front(window);
                    for path in &request.open {
                        this.open_path(path, window, cx);
                    }
                });
                if result.is_err() {
                    return;
                }
            }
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
            Some(path) => self.save_checked(id, &path, window, cx),
            None => self.prompt_save_as(id, window, cx),
        }
    }

    fn on_save_as(&mut self, _: &SaveFileAs, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(id) = self.session.active {
            self.prompt_save_as(id, window, cx);
        }
    }

    fn prompt_save_as(&mut self, id: TabId, window: &mut Window, cx: &mut Context<Self>) {
        let (directory, suggested) = match self.tab(id) {
            Some(tab) => match tab.file_path() {
                Some(path) => (
                    path.parent().map(Path::to_path_buf),
                    path.file_name()
                        .map(|name| name.to_string_lossy().into_owned()),
                ),
                None => (None, Some(suggested_file_name(&self.display_title(tab)))),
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
    pub(super) fn save_to(
        &mut self,
        id: TabId,
        path: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self.editors.get(&id).cloned() else {
            return;
        };
        let text = editor.read(cx).text(cx);
        // 状态栏里选的换行符：文件标签默认是文件原有的，草稿默认 LF。另存为新文件也沿用。
        let line_ending = self.tab(id).map(Tab::line_ending).unwrap_or_default();
        let encoding = self.tab(id).map(Tab::encoding).unwrap_or_default();

        if let Err(error) = write_text_file(path, &text, line_ending, encoding) {
            log::warn!("saving {}: {error}", path.display());
            let message = match error {
                WriteTextError::Unmappable => i18n::t_args(
                    self.locale,
                    "error.save_unmappable",
                    &[
                        ("encoding", encoding.label().to_string()),
                        ("path", path.display().to_string()),
                    ],
                ),
                WriteTextError::Io(_) => self.t_path("error.save_failed", path),
            };
            self.set_status(message, cx);
            return;
        }

        let language = language_for(path);
        let is_large = self.large.contains(&id);
        let markdown_preview = self.settings.markdown_preview;
        if let Some(tab) = self.tab_mut(id) {
            // 另存为新文件时标签改用文件名；覆盖保存保留用户起的名字。
            if tab.file_path() != Some(path) {
                tab.title.clear();
            }
            tab.kind = TabKind::File {
                path: path.to_path_buf(),
                dirty: false,
                line_ending,
                encoding,
            };
            if !is_large {
                if language == "markdown" && tab.language != "markdown" {
                    tab.preview = markdown_preview;
                }
                tab.language = language.to_string();
            }
        }
        if !is_large {
            editor.update(cx, |editor, cx| editor.set_language(language, cx));
        }
        self.dirty.remove(&id);
        self.record_disk_stamp(id);
        self.session.note_recent_file(path, Utc::now());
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
        self.open_settings_page(window, cx);
    }

    /// 把 `settings.json` 作为文件标签打开，保存后重新加载。
    fn open_settings_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
                let before = std::mem::replace(&mut self.settings, settings);
                self.apply_changed_settings(&before, window, cx);
                self.refresh_menus(cx);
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
    ///
    /// 只有一个选区且只选了文档的一部分时：输入按算子的 [`notelet_core::textops::InputTrim`] 去掉两端多选的内容；
    /// 声明了 `panel_for_partial` 的算子结果进结果浮窗，不原地替换；展示类结果可替换原文。
    fn run_op(&mut self, action: &RunTextOp, window: &mut Window, cx: &mut Context<Self>) {
        // 「合并行…」「拆分行…」先弹参数浮窗，确认后由浮窗再调 un_op_by_id。
        match action.id {
            "join_lines_custom" => self.open_line_tool(LineToolKind::Join, window, cx),
            "split_lines_custom" => self.open_line_tool(LineToolKind::Split, window, cx),
            "affix_lines_custom" => self.open_line_tool(LineToolKind::Affix, window, cx),
            "filter_lines_custom" => self.open_line_tool(LineToolKind::Filter, window, cx),
            "insert_now_custom" => self.open_time_tool(window, cx),
            id => self.run_op_by_id(id, window, cx),
        }
    }

    /// 执行指定算子，不经过参数浮窗。
    fn run_op_by_id(&mut self, id: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        self.run_op_inner(id, None, window, cx);
    }

    /// 执行算子，「插入当前时间」的格式用 time_format（浮窗里选的）代替设置里的默认格式。
    fn run_op_with_time_format(
        &mut self,
        id: &'static str,
        time_format: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.run_op_inner(id, Some(time_format), window, cx);
    }

    fn run_op_inner(
        &mut self,
        id: &'static str,
        time_format: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self.active_editor().cloned() else {
            return;
        };
        self.close_report(cx);
        let Some(op) = self.ops.iter().find(|op| op.id() == id) else {
            return;
        };
        let scope = op.scope();
        let output_language = op.output_language();
        let title = self.t(op.label_key());
        let params = OpParams {
            time_format: time_format.unwrap_or_else(|| self.settings.time_format.clone()),
            join: self.settings.join.clone(),
            split: self.settings.split.clone(),
            affix: self.settings.affix.clone(),
            filter: self.settings.filter.clone(),
        };
        let mut whole_document = false;
        let selections = editor.read(cx).selections(cx);
        let single = selections.len() == 1;

        let mut edits = Vec::new();
        let mut report = None;
        let mut new_tab = None;
        let mut target = None;
        let mut result = None;
        for (index, selection) in selections.into_iter().enumerate() {
            let explicit = !selection.is_empty();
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
            let mut text = match scope {
                OpScope::Cursor => String::new(),
                _ => editor.read(cx).text_in(range.clone(), cx),
            };
            let partial = single && explicit && range != (0..editor.read(cx).len(cx));
            if index == 0 {
                whole_document = range == (0..editor.read(cx).len(cx));
            }
            let mut range = range;
            if partial {
                let core = trim_range(&text, op.input_trim());
                if core != (0..text.len()) {
                    range = range.start + core.start..range.start + core.end;
                    text = text[core].to_string();
                }
            }
            let to_panel = partial && op.panel_for_partial();
            if partial && (to_panel || op.report_replaces_input()) {
                target = Some(report::ReplaceTarget {
                    editor: editor.clone(),
                    range: range.clone(),
                    original: text.clone(),
                });
            }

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
                OpOutput::Replace { text, .. } if to_panel => result = Some(text),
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

        self.set_status(String::new(), cx);
        if let Some(items) = report {
            self.show_report(title, &items, target, cx);
        } else if let (Some(text), Some(target)) = (result, target) {
            self.show_result(title, text, output_language, target, window, cx);
            return;
        }

        let edited = !edits.is_empty();
        editor.update(cx, |editor, cx| editor.apply_edits(edits, window, cx));
        // 整篇草稿转成别的格式后，语言跟着改；文件标签按扩展名定语言，不动。
        if edited
            && whole_document
            && let Some(language) = output_language
            && self
                .session
                .active_tab()
                .is_some_and(|tab| matches!(tab.kind, TabKind::Draft) && tab.language != language)
        {
            self.on_set_language(&SetLanguage { language }, window, cx);
        }
        if let Some(text) = new_tab {
            self.new_draft(Some(text), window, cx);
            // 新标签按算子声明的语言高亮，如 JWT 解码的结果是 JSON。
            if let Some(language) = output_language {
                self.on_set_language(&SetLanguage { language }, window, cx);
            }
        }
    }

    // ----- 视图与设置开关 -----

    /// 改一项设置：写回 `settings.json`，刷新菜单的勾选状态。
    fn update_settings(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut Settings)) {
        change(&mut self.settings);
        if self.persist
            && let Err(error) = self.data.save_settings(&self.settings)
        {
            log::warn!("saving settings: {error}");
            let message = self.t_path("error.save_failed", &self.data.settings_path());
            self.set_status(message, cx);
        }
        self.refresh_menus(cx);
        cx.notify();
    }

    /// 改设置并立即生效：写回 `settings.json`，再把变化的项应用到界面与已打开的编辑器。
    pub(super) fn change_settings(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut Settings),
    ) {
        let before = self.settings.clone();
        self.update_settings(cx, change);
        self.apply_changed_settings(&before, window, cx);
    }

    /// 应用与 `before` 相比变化了的设置。语言只在启动时决定；制表符宽度对之后打开的标签生效。
    fn apply_changed_settings(
        &mut self,
        before: &Settings,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.settings.network_images != before.network_images
            || self.settings.image_cache_mb != before.image_cache_mb
            || self.settings.image_cache_days != before.image_cache_days
        {
            self.apply_preview_network(cx);
        }
        let settings = &self.settings;
        // 亮暗变了，DWM 画材质的深浅色也要跟着变；apply_material 里会重新套用整套主题，放到最后。
        let material_changed =
            settings.material != before.material || settings.theme != before.theme;
        if !material_changed && settings.color_theme != before.color_theme
            || settings.accent != before.accent
            || settings.code_theme != before.code_theme
            || settings.ui_font_family != before.ui_font_family
            || settings.font_family != before.font_family
            || settings.font_size != before.font_size
            || settings.cursor_width != before.cursor_width
            || settings.column_selection_by_line != before.column_selection_by_line
        {
            apply_settings(settings, Some(window), cx);
            // apply_settings 按设置里的字号设回 100%，缩放着的要重新套上。
            if self.zoom.percent != zoom::ZOOM_DEFAULT {
                zoom::apply_editor_zoom(settings, self.zoom.percent, cx);
            }
        }
        if settings.soft_wrap != before.soft_wrap {
            for (id, editor) in &self.editors {
                // 大文件模式始终不换行。
                let wrap = settings.soft_wrap && !self.large.contains(id);
                editor.update(cx, |editor, cx| editor.set_soft_wrap(wrap, window, cx));
            }
        }
        if settings.show_whitespace != before.show_whitespace {
            let show = settings.show_whitespace;
            for editor in self.editors.values() {
                editor.update(cx, |editor, cx| {
                    editor.set_show_whitespace(show, window, cx)
                });
            }
        }
        if settings.show_line_breaks != before.show_line_breaks {
            let show = settings.show_line_breaks;
            for editor in self.editors.values() {
                editor.update(cx, |editor, cx| {
                    editor.set_show_line_breaks(show, window, cx)
                });
            }
        }
        if settings.show_line_numbers != before.show_line_numbers {
            let show = settings.show_line_numbers;
            for editor in self.editors.values() {
                editor.update(cx, |editor, cx| editor.set_line_numbers(show, window, cx));
            }
        }
        if settings.auto_close != before.auto_close {
            let enabled = settings.auto_close;
            for editor in self.editors.values() {
                editor.update(cx, |editor, cx| editor.set_auto_close(enabled, window, cx));
            }
        }
        if settings.smart_home != before.smart_home {
            let enabled = settings.smart_home;
            for editor in self.editors.values() {
                editor.update(cx, |editor, _| editor.set_smart_home(enabled));
            }
        }
        if settings.tab_inserts_spaces != before.tab_inserts_spaces {
            let spaces = settings.tab_inserts_spaces;
            for editor in self.editors.values() {
                editor.update(cx, |editor, cx| editor.set_tab_inserts_spaces(spaces, cx));
            }
        }
        if settings.selection_highlight != before.selection_highlight {
            let enabled = settings.selection_highlight;
            for editor in self.editors.values() {
                editor.update(cx, |editor, cx| editor.set_selection_highlight(enabled, cx));
            }
        }
        if !settings.persist_drafts && before.persist_drafts {
            // 关闭草稿持久化：已写盘的草稿立即删掉，之后只在内存里编辑。
            self.delete_draft_files();
        } else if settings.persist_drafts && !before.persist_drafts {
            self.dirty.extend(self.editors.keys().copied());
            self.schedule_save(cx);
        }
        if self.settings.closed_draft_days != before.closed_draft_days {
            self.purge_closed(cx);
        }
        if self.settings.close_action != before.close_action {
            self.sync_tray(window, cx);
        }
        if self.settings.shortcuts != before.shortcuts {
            let invalid = crate::keymap::install(&self.settings, cx);
            // 菜单和工具栏提示里的快捷键文字跟着变。
            self.refresh_menus(cx);
            if !invalid.is_empty() {
                let message = i18n::t_args(
                    self.locale,
                    "status.shortcut_invalid",
                    &[("commands", invalid.join(", "))],
                );
                self.set_status(message, cx);
            }
            cx.notify();
        }
        let locale_changed = self.settings.locale != before.locale;
        if locale_changed {
            self.apply_locale(window, cx);
        }
        if locale_changed || self.settings.tools != before.tools {
            // 菜单栏重建；每个编辑器的右键菜单是创建时设好的，要逐个换上新的分组。
            let (labels, groups) = (self.edit_menu_labels(), self.menu_groups());
            for editor in self.editors.values() {
                editor.update(cx, |editor, _| {
                    editor.set_context_menu(labels.clone(), groups.clone())
                });
            }
            self.refresh_menus(cx);
            cx.notify();
        }
        if material_changed {
            self.apply_material(window, cx);
        }
    }

    /// 立即切换界面语言：更新语言，重建带着文字的控件（菜单栏、右键菜单、托盘、预览菜单、各处输入框的提示）。
    /// 已经显示在状态栏的消息、已打开的标签标题不重译（标题每次重绘时本来就按语言取）。
    fn apply_locale(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let system = sys_locale::get_locale();
        self.locale = i18n::resolve(&self.settings.locale, system.as_deref());
        gpui_kit::component::set_locale(if self.locale == "zh-CN" {
            "zh-CN"
        } else {
            "en"
        });

        // 输入框的提示文字是创建时定下的：查找栏、历史页、设置页的搜索框下次用到时按新语言重建。
        self.close_find(window, cx);
        self.find = None;
        self.history = None;
        self.tools_search = None;
        if self.settings_open {
            self.create_tools_search(window, cx);
        }

        if let Some((_, preview)) = &self.preview {
            let labels = self.preview_menu_labels();
            preview.update(cx, |preview, _| preview.set_menu_labels(labels));
        }
        if self.tray.is_some() {
            self.tray = None;
            self.ensure_tray(window, cx);
        }
    }

    fn toggle_soft_wrap(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.change_settings(window, cx, |s| s.soft_wrap = !s.soft_wrap);
    }

    fn toggle_whitespace(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.change_settings(window, cx, |s| s.show_whitespace = !s.show_whitespace);
    }

    fn toggle_line_breaks(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.change_settings(window, cx, |s| s.show_line_breaks = !s.show_line_breaks);
    }

    fn set_theme(&mut self, theme: ThemeSetting, window: &mut Window, cx: &mut Context<Self>) {
        self.change_settings(window, cx, |s| s.theme = theme);
    }

    fn cycle_theme(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.set_theme(self.settings.theme.next(), window, cx);
    }

    fn on_toggle_soft_wrap(
        &mut self,
        _: &ToggleSoftWrap,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.toggle_soft_wrap(window, cx);
    }

    fn on_toggle_whitespace(
        &mut self,
        _: &ToggleWhitespace,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.toggle_whitespace(window, cx);
    }

    fn on_toggle_line_breaks(
        &mut self,
        _: &ToggleLineBreaks,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.toggle_line_breaks(window, cx);
    }

    fn on_toggle_menu_bar(&mut self, _: &ToggleMenuBar, _: &mut Window, cx: &mut Context<Self>) {
        self.menu_bar_open = false;
        self.update_settings(cx, |settings| {
            settings.show_menu_bar = !settings.show_menu_bar
        });
    }

    fn on_toggle_toolbar(&mut self, _: &ToggleToolbar, _: &mut Window, cx: &mut Context<Self>) {
        self.update_settings(cx, |settings| {
            settings.show_toolbar = !settings.show_toolbar
        });
    }

    fn on_toggle_status_bar(
        &mut self,
        _: &ToggleStatusBar,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.update_settings(cx, |settings| {
            settings.show_status_bar = !settings.show_status_bar;
        });
    }

    fn on_set_theme(&mut self, action: &SetTheme, window: &mut Window, cx: &mut Context<Self>) {
        self.set_theme(action.theme, window, cx);
    }

    fn on_cycle_theme(&mut self, _: &CycleTheme, window: &mut Window, cx: &mut Context<Self>) {
        self.cycle_theme(window, cx);
    }

    // ----- 帮助 -----

    fn on_open_data_dir(&mut self, _: &OpenDataDir, _: &mut Window, cx: &mut Context<Self>) {
        cx.open_with_system(self.data.root());
    }

    fn on_about(&mut self, _: &About, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.t("app.name");
        let about = self.about_text();
        let data = self.t_path("about.data_dir", self.data.root());
        window.open_dialog(cx, move |dialog, _, cx| {
            let muted = cx.theme().muted_foreground;
            dialog.w(px(420.)).title(name.clone()).child(
                about
                    .render(false, cx)
                    .child(div().text_sm().text_color(muted).child(data.clone())),
            )
        });
    }

    fn on_quit(&mut self, _: &Quit, window: &mut Window, cx: &mut Context<Self>) {
        self.flush_now(window, cx);
        cx.quit();
    }

    // ----- macOS 的应用菜单与「窗口」菜单 -----

    fn on_hide_app(&mut self, _: &HideApp, _: &mut Window, cx: &mut Context<Self>) {
        cx.hide();
    }

    fn on_hide_other_apps(&mut self, _: &HideOtherApps, _: &mut Window, cx: &mut Context<Self>) {
        cx.hide_other_apps();
    }

    fn on_show_all_apps(&mut self, _: &ShowAllApps, _: &mut Window, cx: &mut Context<Self>) {
        cx.unhide_other_apps();
    }

    fn on_minimize_window(
        &mut self,
        _: &MinimizeWindow,
        window: &mut Window,
        _: &mut Context<Self>,
    ) {
        window.minimize_window();
    }

    fn on_zoom_window(&mut self, _: &ZoomWindow, window: &mut Window, _: &mut Context<Self>) {
        window.zoom_window();
    }
}

impl Render for Workbench {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // 小窗只留一条小标题栏和正文。
        let mini = self.mini.is_some();
        let title_bar = if mini {
            self.render_mini_title_bar(cx).into_any_element()
        } else {
            self.render_title_bar(window, cx).into_any_element()
        };
        let toolbar = (self.settings.show_toolbar && !mini).then(|| self.render_toolbar(cx));
        let status = self.render_status_overlay(cx);
        let body = if self.settings_open {
            div()
                .size_full()
                .child(self.render_settings_page(window, cx))
        } else if self.history_open {
            div().size_full().child(self.render_history_page(cx))
        } else {
            match self.render_compare(cx) {
                Some(compare) => div().size_full().child(compare),
                None => div().size_full().child(self.render_editor_area(cx)),
            }
        };
        let theme = cx.theme();

        // 有材质时窗口底下不铺底色，标题栏透出桌面；纸面只画在正文区。
        let translucent = self.material != WindowMaterial::None;
        let surface = theme.background;
        div()
            .size_full()
            .flex()
            .flex_col()
            .when(!translucent, |root| root.bg(surface))
            .text_color(theme.foreground)
            .track_focus(&self.root_focus)
            .on_modifiers_changed(cx.listener(Self::on_modifiers_changed))
            .capture_key_down(cx.listener(Self::on_any_key_down))
            .capture_any_mouse_down(cx.listener(Self::on_any_mouse_down))
            .on_action(cx.listener(Self::run_op))
            .on_action(cx.listener(Self::on_new_tab))
            .on_action(cx.listener(Self::on_close_tab))
            .on_action(cx.listener(Self::on_reopen_closed))
            .on_action(cx.listener(Self::on_reopen_by_id))
            .on_action(cx.listener(Self::on_rename_tab))
            .on_action(cx.listener(Self::on_close_others))
            .on_action(cx.listener(Self::on_close_to_right))
            .on_action(cx.listener(Self::on_next_tab))
            .on_action(cx.listener(Self::on_previous_tab))
            .on_action(cx.listener(Self::on_open_file))
            .on_action(cx.listener(Self::on_save))
            .on_action(cx.listener(Self::on_save_as))
            .on_action(cx.listener(Self::on_open_settings))
            .on_action(
                cx.listener(|this, _: &OpenHistory, window, cx| this.open_history_page(window, cx)),
            )
            .on_action(cx.listener(Self::on_command_palette))
            .on_action(cx.listener(Self::on_compare_tabs))
            .on_action(cx.listener(Self::on_switch_tab))
            .on_action(cx.listener(Self::on_compare_with_disk))
            .on_action(cx.listener(Self::on_reload_from_disk))
            .on_action(cx.listener(Self::on_compare_with_disk))
            .on_action(cx.listener(Self::on_reload_from_disk))
            .on_action(cx.listener(Self::on_toggle_menu_bar))
            .on_action(cx.listener(Self::on_toggle_toolbar))
            .on_action(cx.listener(Self::on_toggle_status_bar))
            .on_action(cx.listener(Self::on_toggle_soft_wrap))
            .on_action(cx.listener(Self::on_toggle_whitespace))
            .on_action(cx.listener(Self::on_toggle_line_breaks))
            .on_action(cx.listener(Self::on_set_theme))
            .on_action(cx.listener(Self::on_cycle_theme))
            .on_action(cx.listener(Self::on_open_data_dir))
            .on_action(cx.listener(Self::on_about))
            .on_action(cx.listener(Self::on_quit))
            .on_action(cx.listener(Self::on_hide_app))
            .on_action(cx.listener(Self::on_hide_other_apps))
            .on_action(cx.listener(Self::on_show_all_apps))
            .on_action(cx.listener(Self::on_minimize_window))
            .on_action(cx.listener(Self::on_zoom_window))
            .on_action(cx.listener(Self::on_cycle_preview))
            .on_action(cx.listener(Self::on_set_preview))
            .on_action(cx.listener(Self::on_change_language))
            .on_action(cx.listener(Self::on_set_language))
            .on_action(cx.listener(Self::on_go_to_line))
            .on_action(cx.listener(|this, action: &OpenFavorite, window, cx| {
                this.open_path(&action.path, window, cx)
            }))
            .on_action(cx.listener(|this, _: &OpenFavorites, window, cx| {
                this.open_favorites_page(window, cx)
            }))
            .on_action(cx.listener(|this, _: &FindInAllTabs, window, cx| {
                this.open_find_all_tabs(window, cx)
            }))
            .on_action(
                cx.listener(|this, _: &Search, window, cx| this.open_find(false, window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &Replace, window, cx| this.open_find(true, window, cx)),
            )
            .on_action(cx.listener(Self::on_toggle_mini))
            .on_action(cx.listener(Self::on_toggle_mini_pin))
            .on_action(cx.listener(Self::on_zoom_in))
            .on_action(cx.listener(Self::on_zoom_out))
            .on_action(cx.listener(Self::on_zoom_reset))
            .on_drop(cx.listener(Self::on_drop_paths))
            .child(title_bar)
            .children(toolbar)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .bg(surface)
                    // 查找栏贴在正文顶部，占位而不浮在文本上，匹配不会被它盖住。
                    .children(
                        (!self.page_open() && self.compare.is_none())
                            .then(|| self.render_find_bar(cx))
                            .flatten(),
                    )
                    .child(
                        div()
                            .relative()
                            .flex_1()
                            .min_h_0()
                            .child(body)
                            .children(status)
                            .children(self.render_report(cx))
                            .children(self.render_line_tool(cx))
                            .children(self.render_time_tool(cx)),
                    ),
            )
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
fn write_all(data: &DataDir, texts: &[(TabId, String)], session: &Session) {
    for (id, text) in texts {
        if let Err(error) = data.write_draft(*id, text) {
            log::warn!("writing draft {id}: {error}");
        }
    }
    if let Err(error) = data.save_session(session) {
        log::warn!("writing session: {error}");
    }
}

/// 左下角消息显示多久。
const STATUS_DURATION: Duration = Duration::from_secs(5);
/// 把窗口带到前台后，多久内的 Alt 视为 gpui 模拟的按键。
const SIMULATED_ALT_GRACE: Duration = Duration::from_millis(500);

/// 光标闪烁：每 500 ms 切换一次，停止操作 10 秒后停闪、保持常亮，空闲时不再定时出帧。
const CURSOR_BLINK_INTERVAL: Duration = Duration::from_millis(500);
const CURSOR_BLINK_IDLE: Duration = Duration::from_secs(10);

/// 主题自带的界面字体，用户清空界面字体设置时恢复它。
static DEFAULT_UI_FONT: std::sync::OnceLock<SharedString> = std::sync::OnceLock::new();

/// 应用设置中的主题、字体与光标闪烁。光标粗细与列选择方式也在这里设置。界面语言由 `change_settings` 处理。
pub fn apply_settings(settings: &Settings, window: Option<&mut Window>, cx: &mut App) {
    match settings.theme {
        ThemeSetting::System => Theme::sync_system_appearance(window, cx),
        ThemeSetting::Light => Theme::change(ThemeMode::Light, window, cx),
        ThemeSetting::Dark => Theme::change(ThemeMode::Dark, window, cx),
    }
    let dark = Theme::global(cx).mode.is_dark();
    let chrome_opacity = material::chrome_opacity(material::effective(settings.material), dark);
    style::apply_palette(settings.color_theme, settings.accent, chrome_opacity, cx);
    code_theme::apply(settings.code_theme, cx);

    let ui_family = settings.ui_font_family.trim().to_string();
    let mono_family = settings.font_family.trim().to_string();
    let size = settings.font_size.clamp(8.0, 48.0);
    Theme::update(cx, |theme| {
        let default_ui = DEFAULT_UI_FONT.get_or_init(|| theme.font_family.clone());
        theme.font_family = if ui_family.is_empty() {
            default_ui.clone()
        } else {
            ui_family.into()
        };
        if !mono_family.is_empty() {
            theme.mono_font_family = mono_family.into();
        }
        theme.mono_font_size = px(size);
    });

    set_cursor_blink(true, cx);
    gpui_kit::base::input::set_cursor_width(f32::from(settings.cursor_width));
    gpui_kit::base::input::set_column_selection_by_buffer_line(settings.column_selection_by_line);
}

/// 窗口在前台时光标按 [`CURSOR_BLINK_INTERVAL`] 闪烁，失去焦点后常亮。
///
/// gpui-kit 的编辑器在窗口失去焦点时不停闪，还要闪到 [`CURSOR_BLINK_IDLE`] 才停，
/// 这段时间每次闪烁都要出一帧。
pub(crate) fn set_cursor_blink(window_active: bool, cx: &mut App) {
    let blink = if window_active {
        CursorBlink::blinking(CURSOR_BLINK_INTERVAL).with_idle_timeout(CURSOR_BLINK_IDLE)
    } else {
        CursorBlink::steady()
    };
    // 取可变引用就会通知所有观察者，没变时不取。
    if gpui_kit::base::Theme::global(cx).cursor_blink != blink {
        gpui_kit::base::Theme::global_mut(cx).cursor_blink = blink;
    }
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

/// 按扩展名推断语言；认不出时用纯文本。没有扩展名的几个常见配置文件按文件名认。
pub fn language_for(path: &Path) -> &'static str {
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .map(str::to_ascii_lowercase);
    if let Some(name) = name.as_deref()
        && (matches!(name, ".gitconfig" | ".editorconfig" | ".npmrc") || name.starts_with(".env"))
    {
        return "ini";
    }

    // Makefile、CMakeLists.txt 没有（或不靠）扩展名，按文件名认。
    match name.as_deref() {
        Some("makefile" | "gnumakefile") => return "make",
        Some("cmakelists.txt") => return "cmake",
        _ => {}
    }

    let ext = path
        .extension()
        .and_then(|ext| ext.to_str())
        .map(str::to_ascii_lowercase);
    match ext.as_deref() {
        // JSON 的语法认注释，也认多个顶层值，JSONC 与 JSON Lines 按 JSON 高亮。
        Some("json" | "jsonc" | "json5" | "jsonl" | "ndjson") => "json",
        Some("md" | "markdown") => "markdown",
        Some("rs") => "rust",
        Some("go") => "go",
        Some("py") => "python",
        Some("js" | "mjs" | "cjs") => "javascript",
        Some("ts") => "typescript",
        Some("yaml" | "yml") => "yaml",
        Some("toml") => "toml",
        Some("ini" | "cfg" | "conf" | "cnf" | "properties" | "env" | "inf" | "reg") => "ini",
        Some("sql") => "sql",
        Some("sh" | "bash") => "bash",
        Some("ps1" | "psm1" | "psd1") => "powershell",
        Some("bat" | "cmd") => "batch",
        Some("html" | "htm") => "html",
        Some("xml" | "xsd" | "xsl" | "xslt" | "svg" | "plist") => "xml",
        Some("css") => "css",
        Some("java") => "java",
        Some("c" | "h") => "c",
        Some("cc" | "cpp" | "cxx" | "c++" | "hh" | "hpp" | "hxx" | "ipp") => "cpp",
        Some("php" | "phtml") => "php",
        Some("lua") => "lua",
        Some("mk" | "mak") => "make",
        Some("cmake") => "cmake",
        Some("diff" | "patch") => "diff",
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
        assert_eq!(language_for(Path::new("tsconfig.jsonc")), "json");
        assert_eq!(language_for(Path::new("events.jsonl")), "json");
        assert_eq!(language_for(Path::new("pom.XML")), "xml");
        assert_eq!(language_for(Path::new("/etc/my.cnf")), "ini");
        assert_eq!(language_for(Path::new("app.properties")), "ini");
        assert_eq!(language_for(Path::new("C:/repo/.env.local")), "ini");
        assert_eq!(language_for(Path::new(".gitconfig")), "ini");
        assert_eq!(language_for(Path::new("build.PS1")), "powershell");
        assert_eq!(language_for(Path::new("run.cmd")), "batch");
        assert_eq!(language_for(Path::new("run.bat")), "batch");
        assert_eq!(language_for(Path::new("main.C")), "c");
        assert_eq!(language_for(Path::new("util.h")), "c");
        assert_eq!(language_for(Path::new("a/b.hpp")), "cpp");
        assert_eq!(language_for(Path::new("index.php")), "php");
        assert_eq!(language_for(Path::new("init.lua")), "lua");
        assert_eq!(language_for(Path::new("Makefile")), "make");
        assert_eq!(language_for(Path::new("rules.mk")), "make");
        assert_eq!(language_for(Path::new("CMakeLists.txt")), "cmake");
        assert_eq!(language_for(Path::new("fix.patch")), "diff");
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
