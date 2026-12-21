//! 网络图片：下载与磁盘缓存。只在用户打开「加载网络图片」开关后才会被调用。
//!
//! - 只请求 `http` / `https`，不带 Cookie 与自定义头；连接与总耗时都有上限，单张图片有大小上限；
//! - 只收内容确实是图片的响应（按文件头判断，不信响应头），其它内容丢弃；
//! - 缓存是数据目录下 `cache/images/` 里的文件，文件名是地址的哈希，文件的修改时间就是最近使用时间；
//! - 清理按总大小上限与保留天数，见 [`plan_sweep`] 与 [`sweep`]。整个目录可以随时手动删除。

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use sha2::{Digest as _, Sha256};
use thiserror::Error;
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};

use crate::fileio::atomic_write;

/// 单张图片的大小上限。
pub const MAX_IMAGE_BYTES: u64 = 10 * 1024 * 1024;
/// 连接超时与整个请求的超时。
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const TOTAL_TIMEOUT: Duration = Duration::from_secs(20);
const MAX_REDIRECTS: u32 = 5;
/// 缓存文件的扩展名。格式靠文件头识别，不靠扩展名。
const EXTENSION: &str = "img";

/// 缓存的清理上限。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// 缓存总大小上限，字节。
    pub max_bytes: u64,
    /// 超过这么久没用过的图片删除。
    pub max_age: Duration,
}

/// 下载失败的原因。
#[derive(Debug, Error)]
pub enum FetchError {
    #[error("只支持 http 与 https 地址")]
    UnsupportedScheme,
    #[error("请求失败：{0}")]
    Request(String),
    #[error("图片超过 10 MB")]
    TooLarge,
    #[error("响应不是图片")]
    NotAnImage,
}

/// 地址对应的缓存文件名（不含目录）：地址的 SHA-256 十六进制加扩展名。
pub fn file_name(url: &str) -> String {
    let digest = Sha256::digest(url.trim().as_bytes());
    let hex: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();

    format!("{hex}.{EXTENSION}")
}

/// 缓存里有这个地址的图片就返回它的路径，并把最近使用时间记为现在。
pub fn lookup(dir: &Path, url: &str) -> Option<PathBuf> {
    let path = dir.join(file_name(url));
    let file = fs::File::options().write(true).open(&path).ok()?;
    // 记不上时间只影响清理顺序，不影响显示。
    let _ = file.set_modified(SystemTime::now());

    Some(path)
}

/// 把下载到的图片写进缓存，返回路径。
pub fn store(dir: &Path, url: &str, bytes: &[u8]) -> io::Result<PathBuf> {
    fs::create_dir_all(dir)?;
    let path = dir.join(file_name(url));
    atomic_write(&path, bytes)?;

    Ok(path)
}

/// 下载一张图片。阻塞，调用方放在后台线程里。
pub fn fetch(url: &str) -> Result<Vec<u8>, FetchError> {
    let lower = url.trim().to_ascii_lowercase();
    if !(lower.starts_with("http://") || lower.starts_with("https://")) {
        return Err(FetchError::UnsupportedScheme);
    }

    let config = ureq::Agent::config_builder()
        .timeout_connect(Some(CONNECT_TIMEOUT))
        .timeout_global(Some(TOTAL_TIMEOUT))
        .max_redirects(MAX_REDIRECTS)
        .user_agent(concat!("Notelet/", env!("CARGO_PKG_VERSION")))
        .tls_config(
            TlsConfig::builder()
                .provider(TlsProvider::NativeTls)
                .root_certs(RootCerts::PlatformVerifier)
                .build(),
        )
        .build();
    let agent: ureq::Agent = config.into();

    let mut response = agent
        .get(url.trim())
        .call()
        .map_err(|error| FetchError::Request(error.to_string()))?;
    if response
        .body()
        .content_length()
        .is_some_and(|length| length > MAX_IMAGE_BYTES)
    {
        return Err(FetchError::TooLarge);
    }

    let bytes = response
        .body_mut()
        .with_config()
        .limit(MAX_IMAGE_BYTES + 1)
        .read_to_vec()
        .map_err(|error| FetchError::Request(error.to_string()))?;
    if bytes.len() as u64 > MAX_IMAGE_BYTES {
        return Err(FetchError::TooLarge);
    }
    if !looks_like_image(&bytes) {
        return Err(FetchError::NotAnImage);
    }

    Ok(bytes)
}

/// 按文件头判断是不是 gpui 能显示的图片：PNG、JPEG、GIF、WebP、BMP、SVG。
pub fn looks_like_image(bytes: &[u8]) -> bool {
    const SIGNATURES: [&[u8]; 4] = [b"\x89PNG\r\n\x1a\n", b"\xff\xd8\xff", b"GIF87a", b"GIF89a"];

    if SIGNATURES.iter().any(|sig| bytes.starts_with(sig)) {
        return true;
    }
    if bytes.starts_with(b"BM") && bytes.len() > 14 {
        return true;
    }
    if bytes.len() > 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return true;
    }

    // SVG 是文本：去掉 BOM 与空白，开头是 XML 声明或 <svg，前 1 KB 里要有 <svg。
    let head = &bytes[..bytes.len().min(1024)];
    let text = String::from_utf8_lossy(head);
    let text = text.trim_start_matches('\u{feff}').trim_start();

    (text.starts_with("<?xml") || text.starts_with("<svg") || text.starts_with("<!--"))
        && text.contains("<svg")
}

/// 缓存里的一个文件。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub path: PathBuf,
    pub size: u64,
    /// 最近使用时间（文件修改时间）。
    pub used: SystemTime,
}

/// 列出缓存目录里的图片。目录不存在时是空列表。
pub fn entries(dir: &Path) -> Vec<Entry> {
    let Ok(read) = fs::read_dir(dir) else {
        return Vec::new();
    };

    read.filter_map(Result::ok)
        .filter(|entry| entry.path().extension().is_some_and(|ext| ext == EXTENSION))
        .filter_map(|entry| {
            let meta = entry.metadata().ok()?;
            meta.is_file().then(|| Entry {
                path: entry.path(),
                size: meta.len(),
                used: meta.modified().unwrap_or(SystemTime::UNIX_EPOCH),
            })
        })
        .collect()
}

/// 缓存占用的字节数。
pub fn usage(dir: &Path) -> u64 {
    entries(dir).iter().map(|entry| entry.size).sum()
}

/// 算出该删哪些文件（下标）：先删超过保留天数没用过的，再在总大小超限时按最近使用时间从旧到新删。
pub fn plan_sweep(entries: &[Entry], now: SystemTime, limits: Limits) -> Vec<usize> {
    let expired = |entry: &Entry| {
        now.duration_since(entry.used)
            .is_ok_and(|age| age > limits.max_age)
    };

    let mut doomed: Vec<usize> = (0..entries.len())
        .filter(|&i| expired(&entries[i]))
        .collect();
    let mut total: u64 = entries
        .iter()
        .enumerate()
        .filter(|(i, _)| !doomed.contains(i))
        .map(|(_, entry)| entry.size)
        .sum();

    if total > limits.max_bytes {
        let mut by_age: Vec<usize> = (0..entries.len()).filter(|i| !doomed.contains(i)).collect();
        by_age.sort_by_key(|&i| entries[i].used);

        for i in by_age {
            if total <= limits.max_bytes {
                break;
            }
            total -= entries[i].size;
            doomed.push(i);
        }
    }

    doomed
}

/// 按 [`plan_sweep`] 删除文件，返回删了几个。
pub fn sweep(dir: &Path, limits: Limits) -> usize {
    let all = entries(dir);
    let doomed = plan_sweep(&all, SystemTime::now(), limits);

    doomed
        .into_iter()
        .filter(|&i| fs::remove_file(&all[i].path).is_ok())
        .count()
}

/// 清空缓存目录里的图片。
pub fn clear(dir: &Path) -> io::Result<()> {
    for entry in entries(dir) {
        fs::remove_file(entry.path)?;
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use std::io::{Read as _, Write as _};
    use std::net::TcpListener;
    use std::path::PathBuf;
    use std::time::{Duration, SystemTime};

    use super::{
        Entry, FetchError, Limits, clear, entries, fetch, file_name, looks_like_image, lookup,
        plan_sweep, store, sweep, usage,
    };

    const DAY: Duration = Duration::from_secs(24 * 60 * 60);
    const PNG: &[u8] = b"\x89PNG\r\n\x1a\n0000000000";

    /// 起一个只回应一次的本地 HTTP 服务，返回地址。
    fn serve_once(content_type: &'static str, body: Vec<u8>) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = listener.local_addr().expect("addr").port();
        std::thread::spawn(move || {
            let Ok((mut stream, _)) = listener.accept() else {
                return;
            };
            let mut request = [0u8; 1024];
            let _ = stream.read(&mut request);
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(&body);
        });

        format!("http://127.0.0.1:{port}/a.png")
    }

    fn entry(name: &str, size: u64, age_days: u64, now: SystemTime) -> Entry {
        Entry {
            path: PathBuf::from(name),
            size,
            used: now - DAY * age_days as u32,
        }
    }

    #[test]
    fn file_name_is_stable_and_distinct() {
        assert_eq!(file_name("http://a/x.png"), file_name(" http://a/x.png "));
        assert_ne!(file_name("http://a/x.png"), file_name("http://a/y.png"));
        assert!(file_name("http://a/x.png").ends_with(".img"));
    }

    #[test]
    fn image_signatures_are_recognised() {
        assert!(looks_like_image(PNG));
        assert!(looks_like_image(b"\xff\xd8\xff\xe0abc"));
        assert!(looks_like_image(b"GIF89a....."));
        assert!(looks_like_image(b"RIFF\0\0\0\0WEBPVP8 "));
        assert!(looks_like_image(
            b"<?xml version=\"1.0\"?><svg xmlns=\"x\"/>"
        ));
        assert!(looks_like_image(b"  <svg width=\"1\"></svg>"));
        assert!(!looks_like_image(b"<html><body>no</body></html>"));
        assert!(!looks_like_image(b"plain text"));
        assert!(!looks_like_image(b""));
    }

    #[test]
    fn fetch_returns_image_bytes() {
        let url = serve_once("image/png", PNG.to_vec());
        assert_eq!(fetch(&url).expect("fetch"), PNG);
    }

    #[test]
    fn fetch_rejects_non_images_and_other_schemes() {
        let url = serve_once("image/png", b"<html>not an image</html>".to_vec());
        assert!(matches!(fetch(&url), Err(FetchError::NotAnImage)));
        assert!(matches!(
            fetch("file:///etc/passwd"),
            Err(FetchError::UnsupportedScheme)
        ));
        assert!(matches!(
            fetch("ftp://example.com/a.png"),
            Err(FetchError::UnsupportedScheme)
        ));
    }

    #[test]
    fn fetch_rejects_oversized_images() {
        let mut body = PNG.to_vec();
        body.resize(11 * 1024 * 1024, 0);
        let url = serve_once("image/png", body);
        assert!(matches!(fetch(&url), Err(FetchError::TooLarge)));
    }

    #[test]
    fn store_then_lookup_round_trips() {
        let dir = tempfile::tempdir().expect("tempdir");
        let url = "https://example.com/a.png";
        assert!(lookup(dir.path(), url).is_none());

        let path = store(dir.path(), url, PNG).expect("store");
        assert_eq!(lookup(dir.path(), url), Some(path.clone()));
        assert_eq!(std::fs::read(path).expect("read"), PNG);
        assert_eq!(usage(dir.path()), PNG.len() as u64);

        clear(dir.path()).expect("clear");
        assert!(entries(dir.path()).is_empty());
    }

    #[test]
    fn expired_entries_are_swept_first() {
        let now = SystemTime::now();
        let all = [
            entry("old", 10, 40, now),
            entry("new", 10, 1, now),
            entry("mid", 10, 20, now),
        ];
        let limits = Limits {
            max_bytes: 1000,
            max_age: DAY * 30,
        };
        assert_eq!(plan_sweep(&all, now, limits), vec![0]);
    }

    #[test]
    fn oversized_cache_drops_least_recently_used_first() {
        let now = SystemTime::now();
        let all = [
            entry("a", 40, 1, now),
            entry("b", 40, 5, now),
            entry("c", 40, 3, now),
        ];
        let limits = Limits {
            max_bytes: 80,
            max_age: DAY * 30,
        };
        // 120 字节要降到 80 以内：只删最久没用的 b。
        assert_eq!(plan_sweep(&all, now, limits), vec![1]);

        let tight = Limits {
            max_bytes: 50,
            ..limits
        };
        assert_eq!(plan_sweep(&all, now, tight), vec![1, 2]);
    }

    #[test]
    fn sweep_deletes_files_on_disk() {
        let dir = tempfile::tempdir().expect("tempdir");
        store(dir.path(), "http://a/1.png", PNG).expect("store");
        store(dir.path(), "http://a/2.png", PNG).expect("store");
        let limits = Limits {
            max_bytes: PNG.len() as u64,
            max_age: DAY * 30,
        };

        assert_eq!(sweep(dir.path(), limits), 1);
        assert_eq!(entries(dir.path()).len(), 1);
    }
}
