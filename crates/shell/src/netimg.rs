//! 预览里的网络图片：按需下载到磁盘缓存，下载好之前显示替代文字。
//!
//! 只有设置里打开了「加载网络图片」才会有 [`NetworkImages`]；没有时网络图片一律显示替代文字，预览不联网。
//! 下载在后台线程里做（最多同时 [`MAX_CONCURRENT`] 个），完成后通过通道通知预览重绘。
//! 每个地址在一次运行里最多下载一次，失败不重试，免得反复请求。缓存的清理在本次运行第一次写缓存前做一次。

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures::channel::mpsc::UnboundedSender;
use gpui_kit::ImageSource;
use notelet_core::imgcache::{self, Limits};

/// 同时进行的下载数。
const MAX_CONCURRENT: usize = 4;

/// 网络图片的设置：缓存放哪里、清理上限。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetworkConfig {
    /// 缓存目录，如数据目录下的 `cache/images`。
    pub dir: PathBuf,
    /// 缓存总大小上限，字节。
    pub max_bytes: u64,
    /// 超过这么多天没用过的图片删除。
    pub max_age_days: u32,
}

impl NetworkConfig {
    fn limits(&self) -> Limits {
        Limits {
            max_bytes: self.max_bytes,
            max_age: Duration::from_secs(u64::from(self.max_age_days) * 24 * 60 * 60),
        }
    }
}

#[derive(Default)]
struct State {
    /// 已在缓存里的图片：地址 → 文件路径。
    ready: HashMap<String, PathBuf>,
    /// 正在下载的地址。
    pending: HashSet<String>,
    /// 本次运行里失败过的地址，不再重试。
    failed: HashSet<String>,
    /// 本次运行是否已经清理过缓存。
    swept: bool,
}

/// 网络图片的下载与缓存查询，可以在渲染回调里克隆着用。
#[derive(Clone)]
pub struct NetworkImages {
    config: NetworkConfig,
    state: Arc<Mutex<State>>,
    /// 下载完成（成功或失败）时发一个信号，预览据此重绘。
    done: UnboundedSender<()>,
}

impl NetworkImages {
    pub fn new(config: NetworkConfig, done: UnboundedSender<()>) -> Self {
        Self {
            config,
            state: Arc::default(),
            done,
        }
    }

    pub fn config(&self) -> &NetworkConfig {
        &self.config
    }

    /// 地址对应的图片来源。缓存里有就用缓存，没有就在后台下载，下载好之前返回 `None`（显示替代文字）。
    pub fn source(&self, url: &str) -> Option<ImageSource> {
        let Ok(mut state) = self.state.lock() else {
            return None;
        };
        if let Some(path) = state.ready.get(url) {
            return Some(ImageSource::from(path.clone()));
        }
        if state.failed.contains(url) || state.pending.contains(url) {
            return None;
        }

        // 磁盘缓存命中：记下路径，之后每帧不再碰磁盘。
        if let Some(path) = imgcache::lookup(&self.config.dir, url) {
            state.ready.insert(url.to_string(), path.clone());
            return Some(ImageSource::from(path));
        }
        if state.pending.len() >= MAX_CONCURRENT {
            return None;
        }

        state.pending.insert(url.to_string());
        let sweep_first = !std::mem::replace(&mut state.swept, true);
        drop(state);
        self.spawn_download(url.to_string(), sweep_first);

        None
    }

    fn spawn_download(&self, url: String, sweep_first: bool) {
        let this = self.clone();
        let key = url.clone();
        let spawned = std::thread::Builder::new()
            .name("notelet-image-fetch".into())
            .spawn(move || {
                let stored = this.download(&url, sweep_first);
                if let Ok(mut state) = this.state.lock() {
                    state.pending.remove(&url);
                    match stored {
                        Some(path) => {
                            state.ready.insert(url, path);
                        }
                        None => {
                            state.failed.insert(url);
                        }
                    }
                }
                // 预览已释放时发送失败，忽略即可。
                let _ = this.done.unbounded_send(());
            });
        if let Err(error) = spawned {
            log::warn!("starting the image download thread: {error}");
            if let Ok(mut state) = self.state.lock() {
                state.pending.remove(&key);
                state.failed.insert(key);
            }
        }
    }

    /// 下载并写进缓存，成功返回缓存文件路径。
    fn download(&self, url: &str, sweep_first: bool) -> Option<PathBuf> {
        if sweep_first {
            let removed = imgcache::sweep(&self.config.dir, self.config.limits());
            if removed > 0 {
                log::debug!("image cache: removed {removed} files");
            }
        }

        let bytes = match imgcache::fetch(url) {
            Ok(bytes) => bytes,
            Err(error) => {
                log::debug!("fetching image {url}: {error}");
                return None;
            }
        };
        match imgcache::store(&self.config.dir, url, &bytes) {
            Ok(path) => Some(path),
            Err(error) => {
                log::warn!("caching image {url}: {error}");
                None
            }
        }
    }
}
