//! 本机数据目录：会话、草稿正文、设置与实例锁。
//!
//! ```text
//! <root>/
//!   notelet.lock        实例锁，进程持有期间其它实例无法获取
//!   notelet.port        持锁实例的本机端口与口令，再次启动的进程经它把文件交给已有实例（见 `instance`）
//!   session.json        会话元数据：标签顺序、活动标签、光标、滚动、窗口、最近关闭
//!   settings.json       用户设置
//!   drafts/<id>.txt     每个标签的正文，原文存储
//!   crash.log           panic 记录，超过 1 MB 时改名成 crash.old.log 再写
//!   crash.pending       panic 时留下的标记，下次启动发现后提示一次并删除
//! ```
//!
//! 每个文件都原子写入，但文件之间没有事务：崩溃后可能出现会话引用的草稿缺失，或者
//! 草稿没有被会话引用。[`DataDir::load_session`] 负责收拾：缺失的跳过，多出的恢复成标签，宁多勿丢。

use std::collections::HashSet;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

use chrono::{DateTime, Utc};

use crate::fileio::{atomic_write, read_optional};
use crate::session::{Session, Tab, TabId};
use crate::settings::Settings;

/// 存取数据目录时的错误。
#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    /// 另一个实例已持有实例锁。
    #[error("another instance is already running")]
    AlreadyRunning,
}

/// 实例锁。持有期间其它进程拿不到同一个数据目录的锁；进程退出时由系统释放。
#[derive(Debug)]
pub struct InstanceLock {
    _file: File,
}

/// [`DataDir::load_session`] 的结果。
#[derive(Debug)]
pub struct LoadedSession {
    pub session: Session,
    /// 没有被会话引用、被恢复成新标签的草稿数。
    pub recovered_orphans: usize,
    /// `session.json` 无法解析时，原文件被改名保存到这里，会话从草稿重建。
    pub broken_backup: Option<PathBuf>,
}

/// `crash.log` 超过这个大小时先改名成 `crash.old.log` 再写，两份合计约 2 MB。
const CRASH_LOG_LIMIT: u64 = 1 << 20;

/// 一个数据目录。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DataDir {
    root: PathBuf,
}

impl DataDir {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// 平台默认位置：Windows 为 `%LOCALAPPDATA%\Notelet`，macOS 为
    /// `~/Library/Application Support/Notelet`。拿不到用户目录时返回 `None`。
    pub fn default_root() -> Option<PathBuf> {
        dirs::data_local_dir().map(|dir| dir.join("Notelet"))
    }

    /// 便携模式的位置：程序所在目录 `exe_dir` 下有 `portable` 文件或 `data` 目录时，
    /// 数据存到 `<exe_dir>/data`；否则返回 `None`。
    pub fn portable_root(exe_dir: &Path) -> Option<PathBuf> {
        let data = exe_dir.join("data");
        if exe_dir.join("portable").is_file() || data.is_dir() {
            return Some(data);
        }
        None
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn session_path(&self) -> PathBuf {
        self.root.join("session.json")
    }

    pub fn settings_path(&self) -> PathBuf {
        self.root.join("settings.json")
    }

    /// 网络图片的缓存目录，里面的文件可以随时删除。
    pub fn image_cache_dir(&self) -> PathBuf {
        self.root.join("cache").join("images")
    }

    pub fn crash_log_path(&self) -> PathBuf {
        self.root.join("crash.log")
    }

    fn crash_marker_path(&self) -> PathBuf {
        self.root.join("crash.pending")
    }

    /// 记一次 panic：把 `entry` 追加到 `crash.log`，并留下标记，下次启动由
    /// [`DataDir::take_crash_marker`] 发现。在 panic 钩子里调用，只做几次文件操作。
    pub fn record_crash(&self, entry: &str) -> io::Result<()> {
        let log = self.crash_log_path();
        if fs::metadata(&log).is_ok_and(|meta| meta.len() > CRASH_LOG_LIMIT) {
            fs::rename(&log, self.root.join("crash.old.log"))?;
        }
        OpenOptions::new()
            .create(true)
            .append(true)
            .open(&log)?
            .write_all(entry.as_bytes())?;

        File::create(self.crash_marker_path())?;
        Ok(())
    }

    /// 上次运行是否 panic 过。有标记就删掉，同一次崩溃只报告一次。
    pub fn take_crash_marker(&self) -> bool {
        match fs::remove_file(self.crash_marker_path()) {
            Ok(()) => true,
            Err(error) if error.kind() == io::ErrorKind::NotFound => false,
            Err(error) => {
                log::warn!("removing crash marker: {error}");
                true
            }
        }
    }

    pub fn drafts_dir(&self) -> PathBuf {
        self.root.join("drafts")
    }

    pub fn draft_path(&self, tab: &Tab) -> PathBuf {
        self.drafts_dir().join(tab.draft_file_name())
    }

    fn draft_path_for(&self, id: TabId) -> PathBuf {
        self.drafts_dir().join(format!("{id}.txt"))
    }

    /// 获取实例锁。已有实例持有时返回 [`StoreError::AlreadyRunning`]。
    pub fn lock(&self) -> Result<InstanceLock, StoreError> {
        fs::create_dir_all(&self.root)?;
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(self.root.join("notelet.lock"))?;

        match file.try_lock() {
            Ok(()) => Ok(InstanceLock { _file: file }),
            Err(fs::TryLockError::WouldBlock) => Err(StoreError::AlreadyRunning),
            Err(fs::TryLockError::Error(error)) => Err(error.into()),
        }
    }

    /// 读取会话并与 `drafts/` 对账，见模块说明。`session.json` 不存在时得到一个空草稿会话。
    pub fn load_session(&self) -> Result<LoadedSession, StoreError> {
        let path = self.session_path();
        let mut broken_backup = None;

        let mut session = match read_optional(&path)? {
            None => Session::new_empty(),
            Some(bytes) => match serde_json::from_slice::<Session>(&bytes) {
                Ok(session) => session,
                Err(_) => {
                    let backup = path.with_extension(format!(
                        "broken-{}.json",
                        Utc::now().format("%Y%m%d%H%M%S")
                    ));
                    fs::rename(&path, &backup)?;
                    broken_backup = Some(backup);
                    Session {
                        tabs: Vec::new(),
                        ..Session::new_empty()
                    }
                }
            },
        };

        let on_disk = self.draft_ids()?;
        session
            .tabs
            .retain(|tab| on_disk.contains(&tab.id) || tab.file_path().is_some());
        session
            .recently_closed
            .retain(|closed| on_disk.contains(&closed.tab.id));

        let known: HashSet<TabId> = session
            .tabs
            .iter()
            .map(|tab| tab.id)
            .chain(session.recently_closed.iter().map(|closed| closed.tab.id))
            .collect();
        let mut orphans: Vec<TabId> = on_disk.difference(&known).copied().collect();
        orphans.sort();
        // 孤儿草稿的编号由 `ensure_valid` 补上。
        for id in &orphans {
            session.tabs.push(Tab {
                id: *id,
                ..Tab::new_draft()
            });
        }

        session.ensure_valid();
        Ok(LoadedSession {
            session,
            recovered_orphans: orphans.len(),
            broken_backup,
        })
    }

    /// `drafts/` 下所有以 [`TabId`] 命名的 `.txt` 文件，其它文件不管。
    fn draft_ids(&self) -> Result<HashSet<TabId>, StoreError> {
        let entries = match fs::read_dir(self.drafts_dir()) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(HashSet::new()),
            Err(error) => return Err(error.into()),
        };

        let mut ids = HashSet::new();
        for entry in entries {
            let path = entry?.path();
            if path.extension().and_then(|ext| ext.to_str()) != Some("txt") {
                continue;
            }
            let Some(stem) = path.file_stem().and_then(|stem| stem.to_str()) else {
                continue;
            };
            if let Some(id) = TabId::parse(stem) {
                ids.insert(id);
            }
        }
        Ok(ids)
    }

    /// 写入会话元数据。
    pub fn save_session(&self, session: &Session) -> Result<(), StoreError> {
        atomic_write(&self.session_path(), session.to_json()?.as_bytes())?;
        Ok(())
    }

    /// 读取一个标签的草稿正文；文件不存在时为 `None`。
    pub fn read_draft(&self, tab: &Tab) -> Result<Option<String>, StoreError> {
        let Some(bytes) = read_optional(&self.draft_path(tab))? else {
            return Ok(None);
        };
        Ok(Some(String::from_utf8_lossy(&bytes).into_owned()))
    }

    /// 写入一个标签的草稿正文。
    pub fn write_draft(&self, id: TabId, text: &str) -> Result<(), StoreError> {
        atomic_write(&self.draft_path_for(id), text.as_bytes())?;
        Ok(())
    }

    /// 删除一个标签的草稿正文；文件不存在不算错误。
    pub fn delete_draft(&self, id: TabId) -> Result<(), StoreError> {
        match fs::remove_file(self.draft_path_for(id)) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error.into()),
        }
    }

    /// 清理关闭超过 `days` 天的「最近关闭」及其草稿文件，返回清理的条数。`days` 为 0 时永久保留。
    pub fn purge_closed(
        &self,
        session: &mut Session,
        now: DateTime<Utc>,
        days: u32,
    ) -> Result<usize, StoreError> {
        let purged = session.purge_closed(now, days);
        for id in &purged {
            self.delete_draft(*id)?;
        }
        Ok(purged.len())
    }

    /// 读取设置。文件不存在时取默认值；无法解析时也取默认值，原文件保留不动，
    /// 由用户自己修正，避免一次手误清空所有设置。
    pub fn load_settings(&self) -> Result<Settings, StoreError> {
        let Some(bytes) = read_optional(&self.settings_path())? else {
            return Ok(Settings::default());
        };
        Ok(serde_json::from_slice(&bytes).unwrap_or_default())
    }

    /// 写入设置，带缩进，方便用户直接编辑。
    pub fn save_settings(&self, settings: &Settings) -> Result<(), StoreError> {
        atomic_write(
            &self.settings_path(),
            serde_json::to_string_pretty(settings)?.as_bytes(),
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use chrono::{TimeDelta, Utc};

    use super::{DataDir, StoreError};
    use crate::session::{Session, TabId, TabKind};
    use crate::settings::{Settings, Theme};

    fn temp_dir() -> (tempfile::TempDir, DataDir) {
        let dir = tempfile::tempdir().expect("tempdir");
        let data = DataDir::new(dir.path().join("Notelet"));
        (dir, data)
    }

    #[test]
    fn a_recorded_crash_is_reported_once() {
        let (_guard, data) = temp_dir();
        std::fs::create_dir_all(data.root()).expect("root");
        assert!(!data.take_crash_marker());

        data.record_crash("first\n").expect("record");
        data.record_crash("second\n").expect("record");
        assert_eq!(
            std::fs::read_to_string(data.crash_log_path()).expect("log"),
            "first\nsecond\n"
        );
        assert!(data.take_crash_marker());
        assert!(!data.take_crash_marker());
    }

    #[test]
    fn a_full_crash_log_moves_aside() {
        let (_guard, data) = temp_dir();
        std::fs::create_dir_all(data.root()).expect("root");
        let full = "x".repeat(super::CRASH_LOG_LIMIT as usize + 1);
        std::fs::write(data.crash_log_path(), &full).expect("full log");

        data.record_crash("new\n").expect("record");
        assert_eq!(
            std::fs::read_to_string(data.crash_log_path()).expect("log"),
            "new\n"
        );
        assert_eq!(
            std::fs::read_to_string(data.root().join("crash.old.log")).expect("old log"),
            full
        );
    }

    #[test]
    fn fresh_directory_gives_one_empty_draft() {
        let (_guard, data) = temp_dir();
        let loaded = data.load_session().expect("load");
        assert_eq!(loaded.session.tabs.len(), 1);
        assert_eq!(loaded.recovered_orphans, 0);
        assert!(loaded.broken_backup.is_none());
    }

    #[test]
    fn session_and_drafts_round_trip() {
        let (_guard, data) = temp_dir();
        let mut session = Session::new_empty();
        let second = session.push_draft();
        for tab in &session.tabs {
            data.write_draft(tab.id, &format!("text of {}", tab.id))
                .expect("draft");
        }
        data.save_session(&session).expect("save");

        let loaded = data.load_session().expect("load").session;
        assert_eq!(loaded, session);
        assert_eq!(loaded.active, Some(second));
        let text = data
            .read_draft(&loaded.tabs[1])
            .expect("read")
            .expect("present");
        assert_eq!(text, format!("text of {second}"));
    }

    #[test]
    fn missing_drafts_are_skipped_and_orphans_recovered() {
        let (_guard, data) = temp_dir();
        let mut session = Session::new_empty();
        let kept = session.tabs[0].id;
        let lost = session.push_draft();
        data.write_draft(kept, "kept").expect("draft");
        data.save_session(&session).expect("save");

        let orphan = TabId::generate();
        data.write_draft(orphan, "orphan").expect("orphan");

        let loaded = data.load_session().expect("load");
        let ids: Vec<_> = loaded.session.tabs.iter().map(|tab| tab.id).collect();
        assert_eq!(ids, vec![kept, orphan]);
        assert!(!ids.contains(&lost));
        assert_eq!(loaded.recovered_orphans, 1);
        assert_eq!(
            loaded.session.tabs[1].label(),
            crate::session::TabLabel::Untitled(2),
            "孤儿草稿补上编号"
        );
        assert_eq!(
            loaded.session.active,
            Some(kept),
            "活动标签缺失时回落到第一个"
        );
    }

    #[test]
    fn drafts_are_named_by_time_and_other_files_are_ignored() {
        let (_guard, data) = temp_dir();
        let id = TabId::generate();
        data.write_draft(id, "select 1;").expect("draft");
        let name = data.drafts_dir().join(format!("{id}.txt"));
        assert!(name.exists());
        let stem = id.to_string();
        let today = chrono::Local::now().format("%Y%m%d").to_string();
        assert!(stem.starts_with(&today), "{stem}");

        // 不是 TabId 命名的文件（如旧的 UUID 草稿、手工放进去的文件）不当成孤儿草稿。
        std::fs::write(
            data.drafts_dir()
                .join("00000000-0000-0000-0000-000000000001.txt"),
            "old",
        )
        .expect("write");
        let loaded = data.load_session().expect("load");
        assert_eq!(loaded.recovered_orphans, 1);
        assert_eq!(loaded.session.tabs.len(), 1);
        assert_eq!(loaded.session.tabs[0].id, id);
    }
    #[test]
    fn file_tabs_survive_without_a_draft() {
        let (_guard, data) = temp_dir();
        let mut session = Session::new_empty();
        session.tabs[0].kind = TabKind::File {
            path: "a.txt".into(),
            dirty: false,
            line_ending: Default::default(),
            encoding: Default::default(),
        };
        data.save_session(&session).expect("save");

        let loaded = data.load_session().expect("load").session;
        assert_eq!(loaded.tabs.len(), 1);
        assert!(loaded.tabs[0].file_path().is_some());
    }

    #[test]
    fn broken_session_is_backed_up_and_rebuilt_from_drafts() {
        let (_guard, data) = temp_dir();
        let id = TabId::generate();
        data.write_draft(id, "survivor").expect("draft");
        std::fs::write(data.session_path(), b"{ not json").expect("write");

        let loaded = data.load_session().expect("load");
        let backup = loaded.broken_backup.expect("backup");
        assert!(backup.exists());
        assert!(!data.session_path().exists());
        assert_eq!(loaded.session.tabs.len(), 1);
        assert_eq!(loaded.session.tabs[0].id, id);
    }

    #[test]
    fn closed_tabs_keep_their_draft_until_purged() {
        let (_guard, data) = temp_dir();
        let mut session = Session::new_empty();
        let closed = session.push_draft();
        data.write_draft(closed, "closed").expect("draft");
        let now = Utc::now();
        session.close_tab(closed, now - TimeDelta::days(8));
        data.save_session(&session).expect("save");

        let mut loaded = data.load_session().expect("load").session;
        assert_eq!(
            loaded.recently_closed.len(),
            1,
            "草稿还在，保留在最近关闭里"
        );
        assert_eq!(data.purge_closed(&mut loaded, now, 7).expect("purge"), 1);
        assert!(loaded.recently_closed.is_empty());
        assert!(!data.draft_path_for(closed).exists());
    }

    #[test]
    fn portable_marker_or_data_dir_selects_exe_dir() {
        let dir = tempfile::tempdir().expect("tempdir");
        let exe_dir = dir.path();
        assert_eq!(DataDir::portable_root(exe_dir), None);

        std::fs::write(exe_dir.join("portable"), b"").expect("marker");
        assert_eq!(DataDir::portable_root(exe_dir), Some(exe_dir.join("data")));

        std::fs::remove_file(exe_dir.join("portable")).expect("remove marker");
        std::fs::create_dir(exe_dir.join("data")).expect("data dir");
        assert_eq!(DataDir::portable_root(exe_dir), Some(exe_dir.join("data")));
    }

    #[test]
    fn second_lock_fails_while_first_is_held() {
        let (_guard, data) = temp_dir();
        let first = data.lock().expect("first lock");
        assert!(matches!(data.lock(), Err(StoreError::AlreadyRunning)));
        drop(first);
        assert!(data.lock().is_ok());
    }

    #[test]
    fn settings_round_trip_and_tolerate_garbage() {
        let (_guard, data) = temp_dir();
        assert_eq!(data.load_settings().expect("load"), Settings::default());

        let settings = Settings {
            theme: Theme::Dark,
            ..Settings::default()
        };
        data.save_settings(&settings).expect("save");
        assert_eq!(data.load_settings().expect("load"), settings);

        std::fs::write(data.settings_path(), b"{ oops").expect("write");
        assert_eq!(data.load_settings().expect("load"), Settings::default());
        assert!(data.settings_path().exists(), "原文件保留，由用户修正");
    }
}
