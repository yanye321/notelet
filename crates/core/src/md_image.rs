//! Markdown 里图片地址的解析：决定一个 `![](...)` 该读哪里、能不能读。
//!
//! 纯函数，不碰文件系统也不联网；预览拿到结果后自己加载。规则：
//! - `data:` 内嵌图片：解码后直接用；
//! - `http://`、`https://`：现在一律不加载（网络图片默认关闭），显示为破图；
//! - `file://` 与绝对路径：按本地文件读；
//! - 相对路径：相对当前文件所在目录；草稿没有目录，相对路径无法解析。

use std::path::{Path, PathBuf};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;

/// 内嵌图片允许的最大字节数，超过的当作不可用，免得一个超大的 data URL 占住内存。
const MAX_DATA_BYTES: usize = 20 * 1024 * 1024;

/// 一个图片地址解析后的去向。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImageTarget {
    /// 本地文件。
    Local(PathBuf),
    /// `data:` 里带的图片字节与扩展名（小写，如 `png`、`svg`）。
    Data { extension: String, bytes: Vec<u8> },
    /// 网络图片，暂不加载。
    Remote,
    /// 无法解析：相对路径但没有基准目录、`data:` 内容损坏等。
    Unresolved,
}

/// 解析图片地址。`base_dir` 是当前文件所在目录，草稿为 `None`。
pub fn resolve_image(url: &str, base_dir: Option<&Path>) -> ImageTarget {
    let url = url.trim();
    if url.is_empty() {
        return ImageTarget::Unresolved;
    }

    let lower = url.to_ascii_lowercase();
    if lower.starts_with("data:") {
        return decode_data_url(url);
    }
    if lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("//") {
        return ImageTarget::Remote;
    }
    if lower.starts_with("file://") {
        return local_from_file_url(&url["file://".len()..]);
    }
    if has_scheme(url) && !is_drive_path(url) {
        return ImageTarget::Unresolved;
    }

    let path = PathBuf::from(percent_decode(url));
    if path.is_absolute() || is_drive_path(url) {
        return ImageTarget::Local(path);
    }

    match base_dir {
        Some(dir) => ImageTarget::Local(dir.join(path)),
        None => ImageTarget::Unresolved,
    }
}

/// `file:///C:/a/b.png`、`file:///home/a.png`、`file://localhost/...`。
fn local_from_file_url(rest: &str) -> ImageTarget {
    let rest = rest.strip_prefix("localhost").unwrap_or(rest);
    let decoded = percent_decode(rest);
    // `/C:/a` 去掉前导斜杠，Windows 路径才完整。
    let trimmed = match decoded.as_bytes() {
        [b'/', drive, b':', ..] if drive.is_ascii_alphabetic() => &decoded[1..],
        _ => decoded.as_str(),
    };
    if trimmed.is_empty() {
        return ImageTarget::Unresolved;
    }

    ImageTarget::Local(PathBuf::from(trimmed))
}

/// `data:image/png;base64,....`；也接受不带 base64 的 SVG 文本（`data:image/svg+xml;utf8,<svg ...>`）。
fn decode_data_url(url: &str) -> ImageTarget {
    let Some((meta, payload)) = url["data:".len()..].split_once(',') else {
        return ImageTarget::Unresolved;
    };
    let meta = meta.to_ascii_lowercase();
    let mime = meta.split(';').next().unwrap_or_default();
    let Some(extension) = extension_of_mime(mime) else {
        return ImageTarget::Unresolved;
    };

    let bytes = if meta.split(';').any(|part| part == "base64") {
        let cleaned: String = payload.chars().filter(|c| !c.is_whitespace()).collect();
        match STANDARD.decode(cleaned) {
            Ok(bytes) => bytes,
            Err(_) => return ImageTarget::Unresolved,
        }
    } else {
        percent_decode(payload).into_bytes()
    };
    if bytes.is_empty() || bytes.len() > MAX_DATA_BYTES {
        return ImageTarget::Unresolved;
    }

    ImageTarget::Data {
        extension: extension.to_string(),
        bytes,
    }
}

fn extension_of_mime(mime: &str) -> Option<&'static str> {
    match mime {
        "image/png" => Some("png"),
        "image/jpeg" | "image/jpg" => Some("jpg"),
        "image/gif" => Some("gif"),
        "image/webp" => Some("webp"),
        "image/bmp" => Some("bmp"),
        "image/svg+xml" => Some("svg"),
        _ => None,
    }
}

/// 有 `scheme:` 前缀（如 `mailto:`、`ftp:`）。盘符 `C:` 不算，由 [`is_drive_path`] 排除。
fn has_scheme(url: &str) -> bool {
    let Some((scheme, _)) = url.split_once(':') else {
        return false;
    };

    !scheme.is_empty()
        && scheme.starts_with(|c: char| c.is_ascii_alphabetic())
        && scheme
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
}

/// `C:\a`、`C:/a`。
fn is_drive_path(url: &str) -> bool {
    matches!(url.as_bytes(), [drive, b':', ..] if drive.is_ascii_alphabetic())
}

/// 解 `%XX`。不是合法 UTF-8 时保留原样的替换字符，不报错。
fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(high), Some(low)) = (hex(bytes[i + 1]), hex(bytes[i + 2]))
        {
            out.push(high * 16 + low);
            i += 3;
            continue;
        }

        out.push(bytes[i]);
        i += 1;
    }

    String::from_utf8_lossy(&out).into_owned()
}

fn hex(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use super::{ImageTarget, resolve_image};

    #[test]
    fn relative_paths_use_the_file_directory() {
        let base = Path::new("/notes/docs");
        assert_eq!(
            resolve_image("img/a.png", Some(base)),
            ImageTarget::Local(base.join("img/a.png"))
        );
        assert_eq!(
            resolve_image("./a%20b.png", Some(base)),
            ImageTarget::Local(base.join("./a b.png"))
        );
        assert_eq!(
            resolve_image("../a.png", Some(base)),
            ImageTarget::Local(base.join("../a.png"))
        );
    }

    #[test]
    fn drafts_cannot_resolve_relative_paths() {
        assert_eq!(resolve_image("a.png", None), ImageTarget::Unresolved);
        assert_eq!(resolve_image("", None), ImageTarget::Unresolved);
    }

    #[test]
    fn absolute_and_file_urls_are_local() {
        assert_eq!(
            resolve_image("C:\\pics\\a.png", None),
            ImageTarget::Local(PathBuf::from("C:\\pics\\a.png"))
        );
        assert_eq!(
            resolve_image("C:/pics/a.png", Some(Path::new("/x"))),
            ImageTarget::Local(PathBuf::from("C:/pics/a.png"))
        );
        assert_eq!(
            resolve_image("file:///C:/pics/a%20b.png", None),
            ImageTarget::Local(PathBuf::from("C:/pics/a b.png"))
        );
        assert_eq!(
            resolve_image("file:///home/me/a.png", None),
            ImageTarget::Local(PathBuf::from("/home/me/a.png"))
        );
    }

    #[test]
    fn network_and_unknown_schemes_are_not_loaded() {
        assert_eq!(
            resolve_image("https://a.com/x.png", None),
            ImageTarget::Remote
        );
        assert_eq!(
            resolve_image("HTTP://a.com/x.png", None),
            ImageTarget::Remote
        );
        assert_eq!(resolve_image("//a.com/x.png", None), ImageTarget::Remote);
        assert_eq!(
            resolve_image("ftp://a.com/x.png", None),
            ImageTarget::Unresolved
        );
        assert_eq!(
            resolve_image("javascript:alert(1)", None),
            ImageTarget::Unresolved
        );
    }

    #[test]
    fn data_urls_are_decoded() {
        assert_eq!(
            resolve_image("data:image/png;base64,aGVsbG8=", None),
            ImageTarget::Data {
                extension: "png".into(),
                bytes: b"hello".to_vec()
            }
        );
        assert_eq!(
            resolve_image("data:image/svg+xml;utf8,<svg%20a='1'/>", None),
            ImageTarget::Data {
                extension: "svg".into(),
                bytes: b"<svg a='1'/>".to_vec()
            }
        );
        assert_eq!(
            resolve_image("data:text/plain;base64,aGVsbG8=", None),
            ImageTarget::Unresolved
        );
        assert_eq!(
            resolve_image("data:image/png;base64,***", None),
            ImageTarget::Unresolved
        );
    }
}
