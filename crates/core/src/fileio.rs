//! 文件 IO：原子写与读取。草稿和设置都经这里落盘，避免写到一半崩溃留下坏文件。

use std::fs;
use std::io::{self, Write};
use std::path::Path;

use serde::{Deserialize, Serialize};

/// 文件的换行符。编辑器内统一用 `\n`，保存文件时按这里还原。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LineEnding {
    #[default]
    Lf,
    CrLf,
}

impl LineEnding {
    /// 按第一个换行符判断；没有换行时视为 `\n`。
    pub fn detect(text: &str) -> Self {
        match text.find('\n') {
            Some(index) if text[..index].ends_with('\r') => Self::CrLf,
            _ => Self::Lf,
        }
    }

    /// 把 `\r\n` 统一为 `\n`，供编辑器使用。
    pub fn normalize(text: &str) -> String {
        text.replace("\r\n", "\n")
    }

    /// 把编辑器里的 `\n` 文本还原为本换行符，用于写回文件。
    pub fn restore(self, text: &str) -> String {
        match self {
            Self::Lf => text.to_string(),
            Self::CrLf => text.replace('\n', "\r\n"),
        }
    }
}

/// 原子写：先写同目录下的临时文件并刷盘，再重命名覆盖目标。父目录不存在时自动创建。
pub fn atomic_write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let parent = match path.parent() {
        Some(p) if !p.as_os_str().is_empty() => Some(p),
        _ => None,
    };
    if let Some(dir) = parent {
        fs::create_dir_all(dir)?;
    }

    let mut tmp = match parent {
        Some(dir) => tempfile::NamedTempFile::new_in(dir)?,
        None => tempfile::NamedTempFile::new()?,
    };
    tmp.write_all(bytes)?;
    tmp.flush()?;
    tmp.as_file().sync_all()?;
    tmp.persist(path).map_err(|e| e.error)?;
    Ok(())
}

/// 读取文件；文件不存在时返回 `Ok(None)`。
pub fn read_optional(path: &Path) -> io::Result<Option<Vec<u8>>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// 读取用户文件失败的原因。
#[derive(Debug, thiserror::Error)]
pub enum ReadTextError {
    #[error(transparent)]
    Io(#[from] io::Error),
    /// 不是 UTF-8。v0.1 不猜测其它编码。
    #[error("file is not valid UTF-8")]
    NotUtf8,
}

/// 读取的文本文件：换行已统一为 `\n`，并记录原换行符，保存时还原。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextFile {
    pub text: String,
    pub line_ending: LineEnding,
}

const UTF8_BOM: &[u8] = b"\xEF\xBB\xBF";

/// 把字节解码为文本：容忍 UTF-8 BOM，其它编码返回 [`ReadTextError::NotUtf8`]。
pub fn decode_text(bytes: &[u8]) -> Result<TextFile, ReadTextError> {
    let bytes = bytes.strip_prefix(UTF8_BOM).unwrap_or(bytes);
    let raw = std::str::from_utf8(bytes).map_err(|_| ReadTextError::NotUtf8)?;

    Ok(TextFile {
        text: LineEnding::normalize(raw),
        line_ending: LineEnding::detect(raw),
    })
}

/// 读取用户文件。
pub fn read_text_file(path: &Path) -> Result<TextFile, ReadTextError> {
    decode_text(&fs::read(path)?)
}

/// 按 `line_ending` 还原换行后原子写入用户文件。
pub fn write_text_file(path: &Path, text: &str, line_ending: LineEnding) -> io::Result<()> {
    atomic_write(path, line_ending.restore(text).as_bytes())
}

#[cfg(test)]
mod tests {
    use super::{
        LineEnding, ReadTextError, atomic_write, decode_text, read_optional, read_text_file,
        write_text_file,
    };
    use std::path::Path;

    #[test]
    fn decode_strips_bom_and_records_line_ending() {
        let file = decode_text(b"\xEF\xBB\xBFa\r\nb\r\n").expect("decode");
        assert_eq!(file.text, "a\nb\n");
        assert_eq!(file.line_ending, LineEnding::CrLf);
    }

    #[test]
    fn decode_rejects_non_utf8() {
        // 「中文」的 GBK 编码。
        let gbk = [0xD6, 0xD0, 0xCE, 0xC4];
        assert!(matches!(decode_text(&gbk), Err(ReadTextError::NotUtf8)));
    }

    #[test]
    fn text_file_round_trip_keeps_crlf() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("a.txt");
        write_text_file(&path, "x\ny\n", LineEnding::CrLf).expect("write");
        assert_eq!(std::fs::read(&path).expect("read"), b"x\r\ny\r\n");

        let file = read_text_file(&path).expect("read text");
        assert_eq!(file.text, "x\ny\n");
        assert_eq!(file.line_ending, LineEnding::CrLf);
    }

    #[test]
    fn line_ending_detect_normalize_restore() {
        let crlf = "a\r\nb\r\n";
        assert_eq!(LineEnding::detect(crlf), LineEnding::CrLf);
        assert_eq!(LineEnding::detect("a\nb\r\n"), LineEnding::Lf);
        assert_eq!(LineEnding::detect("no newline"), LineEnding::Lf);

        let normalized = LineEnding::normalize(crlf);
        assert_eq!(normalized, "a\nb\n");
        assert_eq!(LineEnding::CrLf.restore(&normalized), crlf);
        assert_eq!(LineEnding::Lf.restore(&normalized), normalized);
    }

    #[test]
    fn write_creates_parent_dirs_and_reads_back() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("a/b/session.json");
        atomic_write(&path, b"{\"version\":1}").expect("write");
        assert_eq!(
            read_optional(&path).expect("read"),
            Some(b"{\"version\":1}".to_vec())
        );
    }

    #[test]
    fn write_replaces_existing_file() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("settings.json");
        atomic_write(&path, b"first").expect("write");
        atomic_write(&path, b"second-and-longer").expect("overwrite");
        assert_eq!(
            read_optional(&path).expect("read"),
            Some(b"second-and-longer".to_vec())
        );
    }

    #[test]
    fn missing_file_is_none() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path: &Path = &dir.path().join("missing.json");
        assert_eq!(read_optional(path).expect("read"), None);
    }

    #[test]
    fn no_temp_files_left_behind() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("draft.json");
        atomic_write(&path, b"x").expect("write");
        let entries: Vec<_> = std::fs::read_dir(dir.path())
            .expect("read_dir")
            .map(|e| e.expect("entry").file_name())
            .collect();
        assert_eq!(entries, vec![std::ffi::OsString::from("draft.json")]);
    }
}
