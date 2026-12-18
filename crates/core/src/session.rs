//! 标签 / 草稿 / 会话模型。草稿是第一等公民：内容、光标与滚动位置都要能原样恢复。
//!
//! 格式变更必须向后兼容：新增字段加 `#[serde(default)]`，需要迁移时递增 [`SESSION_VERSION`]。

use std::path::{Path, PathBuf};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// 会话文件格式版本。
pub const SESSION_VERSION: u32 = 1;

fn default_language() -> String {
    "plain".to_string()
}

fn now() -> DateTime<Utc> {
    Utc::now()
}

/// 标签对应的来源。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum TabKind {
    /// 未绑定文件的草稿。
    #[default]
    Draft,
    /// 从文件打开；`dirty` 表示有尚未写回文件的修改。
    File {
        path: PathBuf,
        #[serde(default)]
        dirty: bool,
    },
}

/// 一个光标：锚点到偏移量是选区，二者相等时是单个光标。多光标即多个 `CaretState`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct CaretState {
    pub anchor: usize,
    pub offset: usize,
}

impl CaretState {
    /// 位于 `offset` 的单个光标。
    pub fn at(offset: usize) -> Self {
        Self {
            anchor: offset,
            offset,
        }
    }

    /// 是否为单个光标（没有选区）。
    pub fn is_caret(&self) -> bool {
        self.anchor == self.offset
    }
}

/// 滚动位置，单位由 UI 层定义并解释。
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Scroll {
    pub x: f32,
    pub y: f32,
}

/// 一个标签：草稿或文件，连同它的视图状态。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Tab {
    pub id: Uuid,
    /// 显示名：首行截断或文件名；为空时由 UI 层显示「未命名」。
    pub title: String,
    #[serde(default)]
    pub kind: TabKind,
    /// 落盘时的内容快照；编辑中的文本由编辑器控件持有。
    #[serde(default)]
    pub content: String,
    /// 语言标识，如 `json`、`sql`、`markdown`；默认 `plain`。
    #[serde(default = "default_language")]
    pub language: String,
    #[serde(default)]
    pub carets: Vec<CaretState>,
    #[serde(default)]
    pub scroll: Scroll,
    /// 是否处于 Markdown 预览模式。
    #[serde(default)]
    pub preview: bool,
    #[serde(default = "now")]
    pub created_at: DateTime<Utc>,
    #[serde(default = "now")]
    pub updated_at: DateTime<Utc>,
}

impl Tab {
    /// 新建一个空草稿，光标在开头。
    pub fn new_draft() -> Self {
        let now = now();
        Self {
            id: Uuid::new_v4(),
            title: String::new(),
            kind: TabKind::Draft,
            content: String::new(),
            language: default_language(),
            carets: vec![CaretState::at(0)],
            scroll: Scroll::default(),
            preview: false,
            created_at: now,
            updated_at: now,
        }
    }

    /// 内容或视图状态变化后调用，刷新 `updated_at`。
    pub fn touch(&mut self) {
        self.updated_at = now();
    }

    /// 绑定的文件路径；草稿返回 `None`。
    pub fn file_path(&self) -> Option<&Path> {
        match &self.kind {
            TabKind::Draft => None,
            TabKind::File { path, .. } => Some(path.as_path()),
        }
    }
}

/// 窗口位置与大小；`x` / `y` 为 `None` 时由系统决定。
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct WindowState {
    pub width: f32,
    pub height: f32,
    #[serde(default)]
    pub x: Option<f32>,
    #[serde(default)]
    pub y: Option<f32>,
    #[serde(default)]
    pub maximized: bool,
}

impl Default for WindowState {
    fn default() -> Self {
        Self {
            width: 960.0,
            height: 640.0,
            x: None,
            y: None,
            maximized: false,
        }
    }
}

/// 一次会话：打开的标签、活动标签与窗口状态。启动时整体恢复。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Session {
    #[serde(default = "default_version")]
    pub version: u32,
    #[serde(default)]
    pub tabs: Vec<Tab>,
    #[serde(default)]
    pub active: usize,
    #[serde(default)]
    pub window: WindowState,
}

fn default_version() -> u32 {
    SESSION_VERSION
}

impl Default for Session {
    fn default() -> Self {
        Self::new_empty()
    }
}

impl Session {
    /// 新会话：一个空草稿。
    pub fn new_empty() -> Self {
        let mut session = Self {
            version: SESSION_VERSION,
            tabs: Vec::new(),
            active: 0,
            window: WindowState::default(),
        };
        session.push_draft();
        session
    }

    pub fn active_tab(&self) -> Option<&Tab> {
        self.tabs.get(self.active)
    }

    pub fn active_tab_mut(&mut self) -> Option<&mut Tab> {
        self.tabs.get_mut(self.active)
    }

    /// 追加一个草稿标签并激活，返回它的 id。
    pub fn push_draft(&mut self) -> Uuid {
        let tab = Tab::new_draft();
        let id = tab.id;
        self.tabs.push(tab);
        self.active = self.tabs.len() - 1;
        id
    }

    /// 关闭标签并返回它。活动标签落在相邻位置；关掉最后一个标签时自动新建草稿。
    pub fn close_tab(&mut self, id: Uuid) -> Option<Tab> {
        let index = self.tabs.iter().position(|tab| tab.id == id)?;
        let removed = self.tabs.remove(index);

        if self.tabs.is_empty() {
            self.push_draft();
        } else if index < self.active {
            self.active -= 1;
        } else {
            self.active = self.active.min(self.tabs.len() - 1);
        }
        Some(removed)
    }

    /// 序列化为 JSON 文本。
    pub fn to_json(&self) -> serde_json::Result<String> {
        serde_json::to_string(self)
    }

    /// 从 JSON 文本恢复；缺失字段取默认值。
    pub fn from_json(json: &str) -> serde_json::Result<Self> {
        serde_json::from_str(json)
    }
}

#[cfg(test)]
mod tests {
    use super::{CaretState, SESSION_VERSION, Session, Tab, TabKind};

    #[test]
    fn new_session_has_one_draft() {
        let session = Session::new_empty();
        assert_eq!(session.tabs.len(), 1);
        assert_eq!(session.active, 0);
        assert!(matches!(session.active_tab().unwrap().kind, TabKind::Draft));
    }

    #[test]
    fn close_active_tab_moves_to_neighbor() {
        let mut session = Session::new_empty();
        let second = session.push_draft();
        let third = session.push_draft();
        assert_eq!(session.active_tab().unwrap().id, third);

        session.close_tab(third);
        assert_eq!(session.active_tab().unwrap().id, second);

        session.close_tab(second);
        assert_eq!(session.active, 0);
        assert_eq!(session.tabs.len(), 1);
    }

    #[test]
    fn close_inactive_tab_keeps_active() {
        let mut session = Session::new_empty();
        let first = session.active_tab().unwrap().id;
        let _second = session.push_draft();
        let third = session.push_draft();

        // 关掉活动标签之前的标签：活动标签不变，索引前移。
        session.close_tab(first);
        assert_eq!(session.active, 1);
        assert_eq!(session.active_tab().unwrap().id, third);

        let fourth = session.push_draft();
        assert_eq!(session.active, 2);
        session.close_tab(third);
        assert_eq!(session.active, 1);
        assert_eq!(session.active_tab().unwrap().id, fourth);
        assert_eq!(session.tabs.len(), 2);
    }

    #[test]
    fn close_unknown_tab_is_noop() {
        let mut session = Session::new_empty();
        assert!(session.close_tab(uuid::Uuid::new_v4()).is_none());
        assert_eq!(session.tabs.len(), 1);
    }

    #[test]
    fn json_round_trip_keeps_view_state() {
        let mut session = Session::new_empty();
        let tab = session.active_tab_mut().unwrap();
        tab.content = "select 1;\n".into();
        tab.language = "sql".into();
        tab.carets = vec![CaretState {
            anchor: 0,
            offset: 9,
        }];
        tab.touch();

        let json = session.to_json().expect("serialize");
        let restored: Session = Session::from_json(&json).expect("deserialize");
        assert_eq!(restored, session);
        assert!(json.contains(&format!("\"version\":{SESSION_VERSION}")));
    }

    #[test]
    fn missing_fields_fall_back_to_defaults() {
        let restored: Session = Session::from_json("{}").expect("deserialize");
        assert_eq!(restored.version, SESSION_VERSION);
        assert!(restored.tabs.is_empty());

        // `id` 和 `title` 是必填字段，其余字段缺失时取默认值。
        let tab: Tab =
            serde_json::from_str(r#"{"id":"00000000-0000-0000-0000-000000000001","title":""}"#)
                .expect("deserialize tab");
        assert!(matches!(tab.kind, TabKind::Draft));
        assert_eq!(tab.language, "plain");
        assert_eq!(tab.carets.len(), 0);
    }
}
