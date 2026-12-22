//! 标签 / 草稿 / 会话模型。草稿是第一等公民：内容、光标与滚动位置都要能原样恢复。
//!
//! `session.json` 只存元数据；正文由编辑器控件持有，落盘为 `drafts/<id>.txt`，见 [`Tab::draft_file_name`]。
//! v0.1 发布前格式变了直接改，不做迁移：旧文件读不进来时备份并从草稿重建，见 `DataDir::load_session`。

use std::path::{Path, PathBuf};

use chrono::{DateTime, TimeDelta, Utc};
use serde::{Deserialize, Serialize};

use crate::fileio::{FileEncoding, LineEnding};

/// 会话文件格式版本。
///
/// 3：标签 id 改为带时间前缀的 [`TabId`]。
pub const SESSION_VERSION: u32 = 3;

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
        /// 文件原有的换行符，保存时还原。
        #[serde(default)]
        line_ending: LineEnding,
        /// 文件的字符编码，保存时按它编码回去。
        #[serde(default)]
        encoding: FileEncoding,
    },
}

/// 一个光标：锚点到偏移量是选区，二者相等时是单个光标。多光标即多个 `CaretState`。
/// 偏移量是 UTF-8 字节偏移，与编辑器控件一致。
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

/// 标签 id，同时是草稿的文件名（不含 `.txt`）：创建时的本地时间加 6 位十六进制随机数，
/// 如 `20261220-153012-a1b2c3`。按字典序排列就是按创建时间排列，在文件管理器里也好找。
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TabId([u8; TabId::LEN]);

impl TabId {
    const LEN: usize = 22;

    /// 按当前时间生成一个新 id。
    pub fn generate() -> Self {
        let mut random = [0u8; 3];
        if getrandom::fill(&mut random).is_err() {
            // 系统随机源不可用时退回用纳秒数，同一秒内仍基本不会重复。
            let nanos = chrono::Utc::now().timestamp_subsec_nanos();
            random.copy_from_slice(&nanos.to_le_bytes()[..3]);
        }
        Self::from_parts(chrono::Local::now().naive_local(), random)
    }

    fn from_parts(time: chrono::NaiveDateTime, random: [u8; 3]) -> Self {
        let text = format!(
            "{}-{:02x}{:02x}{:02x}",
            time.format("%Y%m%d-%H%M%S"),
            random[0],
            random[1],
            random[2]
        );
        let mut bytes = [b'0'; Self::LEN];
        bytes.copy_from_slice(&text.as_bytes()[..Self::LEN]);
        Self(bytes)
    }

    /// 解析 `20261220-153012-a1b2c3` 形式的 id；格式不对时为 `None`。
    pub fn parse(text: &str) -> Option<Self> {
        let bytes: [u8; Self::LEN] = text.as_bytes().try_into().ok()?;
        let valid = bytes.iter().enumerate().all(|(i, b)| match i {
            8 | 15 => *b == b'-',
            16.. => b.is_ascii_digit() || (b'a'..=b'f').contains(b),
            _ => b.is_ascii_digit(),
        });
        valid.then_some(Self(bytes))
    }

    pub fn as_str(&self) -> &str {
        // 只会由 `from_parts` 或 `parse` 构造，全是 ASCII。
        std::str::from_utf8(&self.0).unwrap_or_default()
    }
}

impl std::fmt::Display for TabId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl std::fmt::Debug for TabId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "TabId({})", self.as_str())
    }
}

impl Serialize for TabId {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for TabId {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        Self::parse(&text)
            .ok_or_else(|| serde::de::Error::custom(format!("invalid tab id: {text}")))
    }
}

/// Markdown 标签的显示方式。其它语言的标签总是只显示编辑器。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PreviewMode {
    #[default]
    Edit,
    /// 左边编辑，右边预览。
    Split,
    /// 只显示预览。
    Preview,
}

impl PreviewMode {
    /// 预览按钮与快捷键的循环顺序：编辑 → 分屏 → 预览 → 编辑。
    pub fn next(self) -> Self {
        match self {
            Self::Edit => Self::Split,
            Self::Split => Self::Preview,
            Self::Preview => Self::Edit,
        }
    }

    /// 是否需要预览视图。
    pub fn shows_preview(self) -> bool {
        self != Self::Edit
    }
}

/// 滚动位置。纵向存首个可见行而不是像素，改字号后仍能对上。
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Scroll {
    /// 首个可见行，从 0 开始。
    pub top_line: usize,
    /// 水平滚动，像素。
    pub x: f32,
}

/// 一个标签：草稿或文件，连同它的视图状态。正文不在这里，见 [`Tab::draft_file_name`]。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Tab {
    pub id: TabId,
    /// 用户起的名字；为空时显示文件名或「未命名 N」，见 [`Tab::label`]。
    #[serde(default)]
    pub title: String,
    /// 草稿编号，显示为「未命名 N」。0 表示还没分配，加载会话时补上，见 [`Session::ensure_valid`]。
    #[serde(default)]
    pub number: u32,
    #[serde(default)]
    pub kind: TabKind,
    /// 语言标识，如 `json`、`sql`、`markdown`；默认 `plain`。
    #[serde(default = "default_language")]
    pub language: String,
    #[serde(default)]
    pub carets: Vec<CaretState>,
    #[serde(default)]
    pub scroll: Scroll,
    /// Markdown 标签的显示方式。
    #[serde(default)]
    pub preview: PreviewMode,
    /// 草稿另存为文件时用的换行符。文件标签以 [`TabKind::File`] 里记录的为准，见 [`Tab::line_ending`]。
    #[serde(default)]
    pub line_ending: LineEnding,
    /// 草稿另存为文件时用的编码。文件标签以 [`TabKind::File`] 里记录的为准，见 [`Tab::encoding`]。
    #[serde(default)]
    pub encoding: FileEncoding,
    #[serde(default = "now")]
    pub created_at: DateTime<Utc>,
    #[serde(default = "now")]
    pub updated_at: DateTime<Utc>,
    /// 正文第一行非空内容（截断），没起名字的草稿用它当标签名，见 [`summary_of`]。
    #[serde(default)]
    pub summary: String,
    /// 关闭时的字符数，「历史」里显示。
    #[serde(default)]
    pub chars: usize,
}

/// 草稿摘要最多保留的字符数。
const SUMMARY_CHARS: usize = 40;

/// 正文的摘要：第一行非空内容，去掉首尾空白，超过 [`SUMMARY_CHARS`] 个字符时截断并加「…」。
pub fn summary_of(text: &str) -> String {
    let Some(line) = text.lines().map(str::trim).find(|line| !line.is_empty()) else {
        return String::new();
    };
    let mut chars = line.chars();
    let mut out: String = chars.by_ref().take(SUMMARY_CHARS).collect();
    if chars.next().is_some() {
        out.push('…');
    }
    out
}

/// 「历史」里的一个文件：打开过就记下，按路径去重。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecentFile {
    pub path: PathBuf,
    /// 最近一次打开或关闭的时间。
    pub used_at: DateTime<Utc>,
}

/// 收藏的一个文件。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FavoriteFile {
    pub path: PathBuf,
    pub added_at: DateTime<Utc>,
}

/// 「历史」里最多记多少个文件。
pub const RECENT_FILES_LIMIT: usize = 100;

impl Tab {
    /// 新建一个空草稿，光标在开头。
    pub fn new_draft() -> Self {
        let now = now();
        Self {
            id: TabId::generate(),
            title: String::new(),
            number: 0,
            kind: TabKind::Draft,
            language: default_language(),
            carets: vec![CaretState::at(0)],
            scroll: Scroll::default(),
            preview: PreviewMode::Edit,
            line_ending: LineEnding::Lf,
            encoding: FileEncoding::Utf8,
            created_at: now,
            updated_at: now,
            summary: String::new(),
            chars: 0,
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

    /// 保存时用的换行符：文件标签用文件原有的，草稿用标签上选的。
    pub fn line_ending(&self) -> LineEnding {
        match &self.kind {
            TabKind::File { line_ending, .. } => *line_ending,
            TabKind::Draft => self.line_ending,
        }
    }

    /// 改保存时用的换行符。文件标签因此与磁盘上的文件不一致，标记为有未保存的修改。
    pub fn set_line_ending(&mut self, value: LineEnding) {
        self.line_ending = value;
        if let TabKind::File {
            line_ending, dirty, ..
        } = &mut self.kind
            && *line_ending != value
        {
            *line_ending = value;
            *dirty = true;
        }
    }

    /// 保存时用的编码：文件标签用文件原有的，草稿用标签上选的。
    pub fn encoding(&self) -> FileEncoding {
        match &self.kind {
            TabKind::File { encoding, .. } => *encoding,
            TabKind::Draft => self.encoding,
        }
    }

    /// 改保存时用的编码。文件标签因此与磁盘上的文件不一致，标记为有未保存的修改。
    pub fn set_encoding(&mut self, value: FileEncoding) {
        self.encoding = value;
        if let TabKind::File {
            encoding, dirty, ..
        } = &mut self.kind
            && *encoding != value
        {
            *encoding = value;
            *dirty = true;
        }
    }

    /// 正文在 `drafts/` 目录下的文件名。
    pub fn draft_file_name(&self) -> String {
        format!("{}.txt", self.id)
    }

    /// 标签上显示什么：用户起的名字优先，其次是文件名，草稿是正文第一行，正文为空时是「未命名 N」。
    pub fn label(&self) -> TabLabel<'_> {
        let title = self.title.trim();
        if !title.is_empty() {
            return TabLabel::Custom(title);
        }

        match &self.kind {
            TabKind::File { path, .. } => TabLabel::File(
                path.file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_else(|| path.display().to_string()),
            ),
            TabKind::Draft if !self.summary.is_empty() => TabLabel::Summary(&self.summary),
            TabKind::Draft => TabLabel::Untitled(self.number),
        }
    }
}

/// 标签的显示名。「未命名 N」的文案由 UI 层按界面语言生成。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TabLabel<'a> {
    Custom(&'a str),
    File(String),
    /// 没起名字的草稿：正文第一行。
    Summary(&'a str),
    Untitled(u32),
}

/// 「最近关闭」里的一项。草稿文件保留到被清理为止。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ClosedTab {
    pub tab: Tab,
    pub closed_at: DateTime<Utc>,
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

/// 一次会话：打开的标签、活动标签、最近关闭与窗口状态。启动时整体恢复。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Session {
    #[serde(default = "default_version")]
    pub version: u32,
    #[serde(default)]
    pub tabs: Vec<Tab>,
    /// 活动标签的 id。用 id 而不是下标，重排与关闭标签时不会错位。
    #[serde(default)]
    pub active: Option<TabId>,
    #[serde(default)]
    pub recently_closed: Vec<ClosedTab>,
    /// 打开过的文件，最近用过的在前。
    #[serde(default)]
    pub recent_files: Vec<RecentFile>,
    /// 收藏的文件，最近加入的在前。不受 [`RECENT_FILES_LIMIT`] 限制，清空历史也不动它。
    #[serde(default)]
    pub favorites: Vec<FavoriteFile>,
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
            active: None,
            recently_closed: Vec::new(),
            recent_files: Vec::new(),
            favorites: Vec::new(),
            window: WindowState::default(),
        };
        session.push_draft();
        session
    }

    pub fn active_tab(&self) -> Option<&Tab> {
        let id = self.active?;
        self.tabs.iter().find(|tab| tab.id == id)
    }

    pub fn active_tab_mut(&mut self) -> Option<&mut Tab> {
        let id = self.active?;
        self.tabs.iter_mut().find(|tab| tab.id == id)
    }

    /// 追加一个草稿标签并激活，返回它的 id。
    pub fn push_draft(&mut self) -> TabId {
        let tab = Tab {
            number: self.next_number(),
            ..Tab::new_draft()
        };
        let id = tab.id;
        self.tabs.push(tab);
        self.active = Some(id);
        id
    }

    /// 关闭标签，把它移入「最近关闭」。关闭活动标签时激活同一位置的下一个标签，
    /// 没有下一个时激活上一个；关掉最后一个标签时自动新建草稿。标签不存在时返回 `None`。
    ///
    /// 同一个文件在「最近关闭」里最多一条：带着未保存修改关闭时替换掉这个文件之前的那条；
    /// 没修改就关闭时，如果这个文件之前留下过未保存的修改，那份修改保留，这次关闭不另记。
    /// 返回被替换掉的条目 id，调用方删除它们的草稿文件。
    pub fn close_tab(&mut self, id: TabId, closed_at: DateTime<Utc>) -> Option<Vec<TabId>> {
        let tab = self.remove_tab(id)?;
        let mut replaced = Vec::new();
        if let TabKind::File { path, dirty, .. } = &tab.kind {
            if !*dirty && self.closed_edits(path).is_some() {
                return Some(replaced);
            }
            self.recently_closed.retain(|closed| {
                let same = closed.tab.file_path() == Some(path.as_path());
                if same {
                    replaced.push(closed.tab.id);
                }
                !same
            });
        }
        self.recently_closed.push(ClosedTab { tab, closed_at });
        Some(replaced)
    }

    /// 这个文件关闭时留下的未保存修改：「最近关闭」里带修改的那条文件标签。
    pub fn closed_edits(&self, path: &Path) -> Option<&ClosedTab> {
        self.recently_closed.iter().find(|closed| {
            matches!(&closed.tab.kind, TabKind::File { path: closed_path, dirty: true, .. }
                if closed_path == path)
        })
    }

    /// 整理旧版本留下的重复：每个文件在「最近关闭」里只留一条，优先留最近一次带修改关闭的，
    /// 没有带修改的就留最近关闭的那次。返回去掉的条目 id，调用方删除它们的草稿文件。
    pub fn dedupe_closed_files(&mut self) -> Vec<TabId> {
        let mut kept: std::collections::HashMap<PathBuf, (usize, bool)> =
            std::collections::HashMap::new();
        let mut keep = vec![true; self.recently_closed.len()];
        // 从最近的往前看：后关闭的排在后面。
        for (index, closed) in self.recently_closed.iter().enumerate().rev() {
            let TabKind::File { path, dirty, .. } = &closed.tab.kind else {
                continue;
            };
            match kept.get(path).copied() {
                None => {
                    kept.insert(path.clone(), (index, *dirty));
                }
                Some((kept_index, false)) if *dirty => {
                    keep[kept_index] = false;
                    kept.insert(path.clone(), (index, true));
                }
                Some(_) => keep[index] = false,
            }
        }

        let mut removed = Vec::new();
        let mut index = 0;
        self.recently_closed.retain(|closed| {
            let kept = keep[index];
            index += 1;
            if !kept {
                removed.push(closed.tab.id);
            }
            kept
        });
        removed
    }

    /// 关闭标签，但不放进「最近关闭」：清空了的未命名草稿没有留下的必要。草稿文件由调用方删除。
    pub fn discard_tab(&mut self, id: TabId) -> bool {
        self.remove_tab(id).is_some()
    }

    /// 移除标签并选出新的活动标签；移除的是最后一个标签时补一个空草稿。
    fn remove_tab(&mut self, id: TabId) -> Option<Tab> {
        let index = self.tabs.iter().position(|tab| tab.id == id)?;
        let tab = self.tabs.remove(index);

        if self.tabs.is_empty() {
            self.push_draft();
        } else if self.active == Some(id) {
            let next = index.min(self.tabs.len() - 1);
            self.active = Some(self.tabs[next].id);
        }
        Some(tab)
    }

    /// 记下用过的文件：移到最前，刷新时间，超过 [`RECENT_FILES_LIMIT`] 时丢掉最旧的。
    pub fn note_recent_file(&mut self, path: &Path, now: DateTime<Utc>) {
        self.recent_files.retain(|recent| recent.path != path);
        self.recent_files.insert(
            0,
            RecentFile {
                path: path.to_path_buf(),
                used_at: now,
            },
        );
        self.recent_files.truncate(RECENT_FILES_LIMIT);
    }

    /// 从「历史」里去掉一个文件。
    pub fn forget_recent_file(&mut self, path: &Path) -> bool {
        let before = self.recent_files.len();
        self.recent_files.retain(|recent| recent.path != path);
        self.recent_files.len() != before
    }

    pub fn is_favorite(&self, path: &Path) -> bool {
        self.favorites.iter().any(|favorite| favorite.path == path)
    }

    /// 加入或取消收藏，返回之后是否在收藏里。新加入的排在最前。
    pub fn toggle_favorite(&mut self, path: &Path, now: DateTime<Utc>) -> bool {
        if self.remove_favorite(path) {
            return false;
        }
        self.favorites.insert(
            0,
            FavoriteFile {
                path: path.to_path_buf(),
                added_at: now,
            },
        );
        true
    }

    /// 取消收藏，返回是否原本在收藏里。
    pub fn remove_favorite(&mut self, path: &Path) -> bool {
        let before = self.favorites.len();
        self.favorites.retain(|favorite| favorite.path != path);
        self.favorites.len() != before
    }

    /// 从「最近关闭」里取出一项，调用方负责删除它的草稿文件。
    pub fn forget_closed(&mut self, id: TabId) -> Option<ClosedTab> {
        let index = self
            .recently_closed
            .iter()
            .position(|closed| closed.tab.id == id)?;
        Some(self.recently_closed.remove(index))
    }

    /// 把标签 `id` 移到第 `to` 个位置（按移动前的下标），用于拖动排序。
    /// 往右拖时落在目标之后，往左拖时落在目标之前。位置没变时返回 `false`。
    pub fn move_tab(&mut self, id: TabId, to: usize) -> bool {
        let Some(from) = self.tabs.iter().position(|tab| tab.id == id) else {
            return false;
        };
        let to = to.min(self.tabs.len() - 1);
        if from == to {
            return false;
        }

        let tab = self.tabs.remove(from);
        self.tabs.insert(to, tab);
        true
    }

    /// 清理关闭超过 `days` 天的「最近关闭」，返回其 id，调用方据此删除草稿文件。`days` 为 0 时永久保留。
    ///
    /// 只看「最近关闭」：打开着的标签不论多久没动都不清理；同一个 id 万一也在打开的标签里，只移出列表，不返回。
    pub fn purge_closed(&mut self, now: DateTime<Utc>, days: u32) -> Vec<TabId> {
        if days == 0 {
            return Vec::new();
        }
        let cutoff = now - TimeDelta::days(i64::from(days));
        let open: std::collections::HashSet<TabId> = self.tabs.iter().map(|tab| tab.id).collect();
        let mut purged = Vec::new();
        self.recently_closed.retain(|closed| {
            let keep = closed.closed_at > cutoff;
            if !keep && !open.contains(&closed.tab.id) {
                purged.push(closed.tab.id);
            }
            keep
        });
        purged
    }

    /// 新草稿的编号：打开的草稿里没用过的最小正整数，和记事本类编辑器一样会复用空出来的编号。
    pub fn next_number(&self) -> u32 {
        let used: std::collections::HashSet<u32> = self
            .tabs
            .iter()
            .filter(|tab| matches!(tab.kind, TabKind::Draft))
            .map(|tab| tab.number)
            .collect();
        (1..).find(|n| !used.contains(n)).unwrap_or(1)
    }

    /// 给没有编号或编号重复的草稿补编号；先出现的保留原编号。重新打开最近关闭的标签后也要调用。
    pub fn assign_numbers(&mut self) {
        let mut used = std::collections::HashSet::new();
        let mut pending = Vec::new();
        for (index, tab) in self.tabs.iter().enumerate() {
            if !matches!(tab.kind, TabKind::Draft) {
                continue;
            }
            if tab.number == 0 || !used.insert(tab.number) {
                pending.push(index);
            }
        }

        let mut candidates = (1..).filter(|n| !used.contains(n));
        for index in pending {
            if let Some(number) = candidates.next() {
                self.tabs[index].number = number;
            }
        }
    }

    /// 保证会话可用：至少有一个标签，活动标签存在，草稿都有编号。
    pub fn ensure_valid(&mut self) {
        if self.tabs.is_empty() {
            self.push_draft();
            return;
        }

        if self.active_tab().is_none() {
            self.active = Some(self.tabs[0].id);
        }
        self.assign_numbers();
    }

    /// 序列化为 JSON 文本。
    pub fn to_json(&self) -> serde_json::Result<String> {
        serde_json::to_string(self)
    }

    /// 从 JSON 文本恢复；缺失字段取默认值，并保证会话可用（见 [`Session::ensure_valid`]）。
    pub fn from_json(json: &str) -> serde_json::Result<Self> {
        let mut session: Self = serde_json::from_str(json)?;
        session.ensure_valid();
        Ok(session)
    }
}

#[cfg(test)]
mod tests {
    use chrono::{TimeDelta, Utc};

    use std::path::{Path, PathBuf};

    use super::{
        CaretState, ClosedTab, SESSION_VERSION, Scroll, Session, Tab, TabId, TabKind, TabLabel,
    };
    use crate::fileio::{FileEncoding, LineEnding};

    fn active_id(session: &Session) -> TabId {
        session.active_tab().expect("active tab").id
    }

    #[test]
    fn discarding_a_tab_skips_recently_closed() {
        let mut session = Session::new_empty();
        let first = session.active.expect("active");
        let second = session.push_draft();

        assert!(session.discard_tab(second));
        assert!(session.recently_closed.is_empty());
        assert_eq!(session.active, Some(first));

        // 丢掉最后一个标签时补一个新草稿。
        assert!(session.discard_tab(first));
        assert_eq!(session.tabs.len(), 1);
        assert_ne!(session.active, Some(first));
        assert!(!session.discard_tab(first));
    }
    #[test]
    fn new_session_has_one_draft() {
        let session = Session::new_empty();
        assert_eq!(session.tabs.len(), 1);
        assert_eq!(session.active, Some(session.tabs[0].id));
        assert!(matches!(session.tabs[0].kind, TabKind::Draft));
    }

    /// 打开一个文件标签，`dirty` 表示有未保存的修改。
    fn open_file(session: &mut Session, path: &str, dirty: bool) -> TabId {
        let tab = Tab {
            kind: TabKind::File {
                path: PathBuf::from(path),
                dirty,
                line_ending: LineEnding::default(),
                encoding: FileEncoding::default(),
            },
            ..Tab::new_draft()
        };
        let id = tab.id;
        session.tabs.push(tab);
        id
    }

    fn closed_ids(session: &Session) -> Vec<TabId> {
        session
            .recently_closed
            .iter()
            .map(|closed| closed.tab.id)
            .collect()
    }

    #[test]
    fn a_file_has_at_most_one_closed_entry_and_edits_win() {
        let mut session = Session::new_empty();
        let now = Utc::now();

        // 没修改就关：一条，再开再关替换它。
        let clean = open_file(&mut session, "a.json", false);
        assert_eq!(session.close_tab(clean, now), Some(vec![]));
        let clean_again = open_file(&mut session, "a.json", false);
        assert_eq!(session.close_tab(clean_again, now), Some(vec![clean]));
        assert_eq!(closed_ids(&session), vec![clean_again]);

        // 带修改关：替换掉之前那条，返回它的 id 以便删草稿。
        let edited = open_file(&mut session, "a.json", true);
        assert_eq!(session.close_tab(edited, now), Some(vec![clean_again]));
        assert_eq!(closed_ids(&session), vec![edited]);
        let path = Path::new("a.json");
        assert_eq!(
            session.closed_edits(path).map(|closed| closed.tab.id),
            Some(edited)
        );

        // 之后打开原文件、没改就关：那份修改留着，这次不另记。
        let original = open_file(&mut session, "a.json", false);
        assert_eq!(session.close_tab(original, now), Some(vec![]));
        assert_eq!(closed_ids(&session), vec![edited]);

        // 再带修改关：新的修改替换旧的。
        let edited_again = open_file(&mut session, "a.json", true);
        assert_eq!(session.close_tab(edited_again, now), Some(vec![edited]));
        assert_eq!(closed_ids(&session), vec![edited_again]);

        // 别的文件、草稿互不影响。
        let other = open_file(&mut session, "b.json", true);
        let draft = session.push_draft();
        session.close_tab(other, now);
        session.close_tab(draft, now);
        assert_eq!(closed_ids(&session), vec![edited_again, other, draft]);
    }

    #[test]
    fn old_duplicates_keep_the_latest_edits() {
        let mut session = Session::new_empty();
        let closed = |tab: Tab| ClosedTab {
            tab,
            closed_at: Utc::now(),
        };
        let file = |path: &str, dirty: bool| {
            let mut scratch = Session::new_empty();
            let id = open_file(&mut scratch, path, dirty);
            scratch
                .tabs
                .into_iter()
                .find(|tab| tab.id == id)
                .expect("tab")
        };
        let entries = [
            file("a.json", true),
            file("a.json", true),
            file("a.json", false),
            file("b.json", false),
            file("b.json", false),
        ];
        let ids: Vec<TabId> = entries.iter().map(|tab| tab.id).collect();
        session.recently_closed = entries.into_iter().map(closed).collect();

        let mut removed = session.dedupe_closed_files();
        removed.sort();
        let mut expected = vec![ids[0], ids[2], ids[3]];
        expected.sort();
        assert_eq!(removed, expected);
        assert_eq!(closed_ids(&session), vec![ids[1], ids[4]]);
    }

    #[test]
    fn close_active_tab_moves_to_neighbor() {
        let mut session = Session::new_empty();
        let first = active_id(&session);
        let second = session.push_draft();
        let third = session.push_draft();

        // 关闭中间的活动标签：激活同一位置的下一个。
        session.active = Some(second);
        assert!(session.close_tab(second, Utc::now()).is_some());
        assert_eq!(active_id(&session), third);

        // 关闭末尾的活动标签：激活上一个。
        assert!(session.close_tab(third, Utc::now()).is_some());
        assert_eq!(active_id(&session), first);

        // 关掉最后一个：自动新建草稿。
        assert!(session.close_tab(first, Utc::now()).is_some());
        assert_eq!(session.tabs.len(), 1);
        assert_ne!(active_id(&session), first);
        assert_eq!(session.recently_closed.len(), 3);
    }

    #[test]
    fn moved_tabs_land_beside_the_target() {
        let mut session = Session::new_empty();
        let a = active_id(&session);
        let b = session.push_draft();
        let c = session.push_draft();
        let order = |session: &Session| session.tabs.iter().map(|tab| tab.id).collect::<Vec<_>>();

        assert!(session.move_tab(a, 2));
        assert_eq!(order(&session), vec![b, c, a]);
        assert!(session.move_tab(a, 0));
        assert_eq!(order(&session), vec![a, b, c]);
        assert!(!session.move_tab(b, 1));
        assert!(session.move_tab(b, 99));
        assert_eq!(order(&session), vec![a, c, b]);
    }

    #[test]
    fn close_inactive_tab_keeps_active() {
        let mut session = Session::new_empty();
        let first = active_id(&session);
        let third = {
            session.push_draft();
            session.push_draft()
        };

        assert!(session.close_tab(first, Utc::now()).is_some());
        assert_eq!(active_id(&session), third);
        assert_eq!(session.tabs.len(), 2);
    }

    #[test]
    fn close_unknown_tab_is_noop() {
        let mut session = Session::new_empty();
        assert!(session.close_tab(TabId::generate(), Utc::now()).is_none());
        assert_eq!(session.tabs.len(), 1);
        assert!(session.recently_closed.is_empty());
    }

    #[test]
    fn purge_drops_only_expired_closed_tabs() {
        let now = Utc::now();
        let mut session = Session::new_empty();
        let old = session.push_draft();
        let recent = session.push_draft();
        session.close_tab(old, now - TimeDelta::days(8));
        session.close_tab(recent, now - TimeDelta::days(1));

        assert_eq!(session.purge_closed(now, 7), vec![old]);
        assert_eq!(session.recently_closed.len(), 1);
        assert_eq!(session.recently_closed[0].tab.id, recent);

        // 0 天表示永久保留。
        assert!(session.purge_closed(now, 0).is_empty());
        assert_eq!(session.purge_closed(now, 1), vec![recent]);
    }

    #[test]
    fn purge_never_touches_open_tabs() {
        let now = Utc::now();
        let mut session = Session::new_empty();
        let tab = session.active_tab_mut().expect("tab");
        tab.created_at = now - TimeDelta::days(400);
        tab.updated_at = now - TimeDelta::days(400);
        let open = tab.id;

        assert!(session.purge_closed(now, 1).is_empty());
        assert_eq!(active_id(&session), open);

        // 同一个 id 不该同时出现在两处；万一出现，只移出列表，不删草稿。
        let copy = session.tabs[0].clone();
        session.recently_closed.push(super::ClosedTab {
            tab: copy,
            closed_at: now - TimeDelta::days(30),
        });
        assert!(session.purge_closed(now, 1).is_empty());
        assert!(session.recently_closed.is_empty());
    }

    #[test]
    fn json_round_trip_keeps_view_state() {
        let mut session = Session::new_empty();
        let tab = session.active_tab_mut().expect("active tab");
        tab.language = "sql".into();
        tab.carets = vec![CaretState {
            anchor: 0,
            offset: 9,
        }];
        tab.scroll = Scroll {
            top_line: 42,
            x: 0.0,
        };
        tab.kind = TabKind::File {
            path: "a.sql".into(),
            dirty: true,
            line_ending: LineEnding::CrLf,
            encoding: Default::default(),
        };
        tab.touch();

        let json = session.to_json().expect("serialize");
        let restored = Session::from_json(&json).expect("deserialize");
        assert_eq!(restored, session);
        assert!(json.contains(&format!("\"version\":{SESSION_VERSION}")));
    }

    #[test]
    fn missing_fields_fall_back_to_defaults() {
        let restored = Session::from_json("{}").expect("deserialize");
        assert_eq!(restored.version, SESSION_VERSION);
        assert_eq!(restored.tabs.len(), 1, "空会话补一个草稿");
        assert_eq!(restored.active, Some(restored.tabs[0].id));

        // 只有 `id` 是必填字段。
        let tab: Tab =
            serde_json::from_str(r#"{"id":"20261220-153012-000001"}"#).expect("deserialize tab");
        assert!(matches!(tab.kind, TabKind::Draft));
        assert_eq!(tab.language, "plain");
        assert!(tab.carets.is_empty());
        assert_eq!(tab.draft_file_name(), "20261220-153012-000001.txt");
    }

    #[test]
    fn summary_takes_the_first_non_empty_line_and_truncates() {
        assert_eq!(super::summary_of(""), "");
        assert_eq!(super::summary_of(" \n\t\n"), "");
        let long = "长".repeat(50);
        let summary = super::summary_of(&long);
        assert_eq!(summary.chars().count(), 41);
        assert!(summary.ends_with('…'));
    }

    #[test]
    fn favorites_toggle_and_survive_the_recent_files_cap() {
        let mut session = Session::new_empty();
        let now = Utc::now();
        let path = std::path::Path::new("keep.sql");
        assert!(session.toggle_favorite(path, now));
        assert!(session.is_favorite(path));

        for i in 0..super::RECENT_FILES_LIMIT + 5 {
            session.note_recent_file(std::path::Path::new(&format!("f{i}")), now);
        }
        assert!(session.is_favorite(path), "收藏不受最近文件上限影响");

        assert!(!session.toggle_favorite(path, now));
        assert!(session.favorites.is_empty());
    }

    #[test]
    fn old_sessions_without_favorites_still_load() {
        let session: Session = serde_json::from_str(r#"{"tabs": []}"#).expect("load");
        assert!(session.favorites.is_empty());
    }

    #[test]
    fn recent_files_move_to_front_and_are_capped() {
        let mut session = Session::new_empty();
        let now = chrono::Utc::now();
        for i in 0..super::RECENT_FILES_LIMIT + 5 {
            session.note_recent_file(std::path::Path::new(&format!("f{i}")), now);
        }
        assert_eq!(session.recent_files.len(), super::RECENT_FILES_LIMIT);
        session.note_recent_file(std::path::Path::new("f10"), now);
        assert_eq!(session.recent_files[0].path, std::path::Path::new("f10"));
        assert_eq!(session.recent_files.len(), super::RECENT_FILES_LIMIT);
        assert!(session.forget_recent_file(std::path::Path::new("f10")));
        assert!(!session.forget_recent_file(std::path::Path::new("f10")));
    }

    #[test]
    fn labels_prefer_custom_then_file_then_number() {
        let mut session = Session::new_empty();
        let tab = session.active_tab_mut().expect("active tab");
        assert_eq!(tab.label(), TabLabel::Untitled(1));
        tab.summary = super::summary_of("\n  SELECT 1;  \nFROM t");
        assert_eq!(tab.label(), TabLabel::Summary("SELECT 1;"));
        tab.summary.clear();

        tab.kind = TabKind::File {
            path: "dir/a.sql".into(),
            dirty: false,
            line_ending: LineEnding::Lf,
            encoding: Default::default(),
        };
        assert_eq!(tab.label(), TabLabel::File("a.sql".into()));

        tab.title = "  查询  ".into();
        assert_eq!(tab.label(), TabLabel::Custom("查询"));
    }

    #[test]
    fn draft_numbers_reuse_the_smallest_free_one() {
        let mut session = Session::new_empty();
        let second = session.push_draft();
        session.push_draft();
        let numbers = |s: &Session| s.tabs.iter().map(|tab| tab.number).collect::<Vec<_>>();
        assert_eq!(numbers(&session), vec![1, 2, 3]);

        session.close_tab(second, Utc::now());
        session.push_draft();
        assert_eq!(numbers(&session), vec![1, 3, 2]);
    }

    #[test]
    fn reopened_tab_with_taken_number_is_renumbered() {
        let mut session = Session::new_empty();
        let first = session.tabs[0].id;
        session.close_tab(first, Utc::now());
        // 关掉最后一个标签时自动新建的草稿拿到了 1。
        let closed = session.recently_closed.pop().expect("closed").tab;
        session.tabs.push(closed);
        session.assign_numbers();

        let numbers: Vec<_> = session.tabs.iter().map(|tab| tab.number).collect();
        assert_eq!(numbers, vec![1, 2]);
    }

    #[test]
    fn current_version_keeps_custom_titles() {
        let mut session = Session::new_empty();
        session.tabs[0].title = "查询".into();
        let json = session.to_json().expect("serialize");

        let restored = Session::from_json(&json).expect("deserialize");
        assert_eq!(restored.tabs[0].label(), TabLabel::Custom("查询"));
    }

    #[test]
    fn preview_mode_cycles_and_serializes_in_snake_case() {
        use super::PreviewMode;

        assert_eq!(PreviewMode::Edit.next(), PreviewMode::Split);
        assert_eq!(PreviewMode::Preview.next(), PreviewMode::Edit);
        let json = serde_json::to_string(&PreviewMode::Split).expect("serialize");
        assert_eq!(json, r#""split""#);
    }

    #[test]
    fn line_ending_follows_the_file_and_marks_it_dirty() {
        let mut tab = Tab::new_draft();
        tab.set_line_ending(LineEnding::CrLf);
        assert_eq!(tab.line_ending(), LineEnding::CrLf);

        tab.kind = TabKind::File {
            path: "a.txt".into(),
            dirty: false,
            line_ending: LineEnding::Lf,
            encoding: Default::default(),
        };
        assert_eq!(tab.line_ending(), LineEnding::Lf, "文件标签以文件为准");
        tab.set_line_ending(LineEnding::CrLf);
        assert_eq!(tab.line_ending(), LineEnding::CrLf);
        assert!(matches!(tab.kind, TabKind::File { dirty: true, .. }));
    }

    #[test]
    fn dangling_active_falls_back_to_first_tab() {
        let mut session = Session::new_empty();
        session.push_draft();
        session.active = Some(TabId::generate());
        let json = session.to_json().expect("serialize");

        let restored = Session::from_json(&json).expect("deserialize");
        assert_eq!(restored.active, Some(restored.tabs[0].id));
    }
    #[test]
    fn tab_ids_start_with_the_creation_time_and_round_trip() {
        use super::TabId;

        let time = chrono::NaiveDate::from_ymd_opt(2026, 12, 20)
            .and_then(|d| d.and_hms_opt(15, 30, 12))
            .expect("time");
        let id = TabId::from_parts(time, [0xa1, 0xb2, 0x0c]);
        assert_eq!(id.as_str(), "20261220-153012-a1b20c");
        assert_eq!(TabId::parse(id.as_str()), Some(id));

        let json = serde_json::to_string(&id).expect("serialize");
        assert_eq!(json, "\"20261220-153012-a1b20c\"");
        assert_eq!(
            serde_json::from_str::<TabId>(&json).expect("deserialize"),
            id
        );

        for bad in [
            "",
            "20261220-153012-A1B20C",
            "20261220_153012-a1b20c",
            "x0261220-153012-a1b20c",
        ] {
            assert_eq!(TabId::parse(bad), None, "{bad}");
        }
        assert!(serde_json::from_str::<TabId>("\"00000000-0000-0000-0000-000000000001\"").is_err());
    }
}
