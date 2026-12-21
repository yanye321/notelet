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
    /// 不是文本文件，或内容不符合所选编码。
    #[error("file cannot be decoded as text")]
    Undecodable,
}

/// 写用户文件失败的原因。
#[derive(Debug, thiserror::Error)]
pub enum WriteTextError {
    #[error(transparent)]
    Io(#[from] io::Error),
    /// 文本里有所选编码表示不了的字符。不静默替换，避免悄悄改掉内容。
    #[error("text contains characters the encoding cannot represent")]
    Unmappable,
}

/// 文件的字符编码。编辑器内部一律是 UTF-8，打开时解码、保存时按这里编码回去。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileEncoding {
    #[default]
    Utf8,
    Utf8Bom,
    Utf16Le,
    Utf16Be,
    Gbk,
    Big5,
    ShiftJis,
    Windows1252,
}

impl FileEncoding {
    /// 状态栏与菜单里的名称，各语言通用，不翻译。
    pub const ALL: [Self; 8] = [
        Self::Utf8,
        Self::Utf8Bom,
        Self::Utf16Le,
        Self::Utf16Be,
        Self::Gbk,
        Self::Big5,
        Self::ShiftJis,
        Self::Windows1252,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Utf8 => "UTF-8",
            Self::Utf8Bom => "UTF-8 BOM",
            Self::Utf16Le => "UTF-16 LE",
            Self::Utf16Be => "UTF-16 BE",
            Self::Gbk => "GBK",
            Self::Big5 => "Big5",
            Self::ShiftJis => "Shift_JIS",
            Self::Windows1252 => "Windows-1252",
        }
    }

    /// 单字节或双字节的传统编码对应的 `encoding_rs` 编码；Unicode 系列返回 `None`，由本模块自己处理。
    fn legacy(self) -> Option<&'static encoding_rs::Encoding> {
        match self {
            Self::Gbk => Some(encoding_rs::GBK),
            Self::Big5 => Some(encoding_rs::BIG5),
            Self::ShiftJis => Some(encoding_rs::SHIFT_JIS),
            Self::Windows1252 => Some(encoding_rs::WINDOWS_1252),
            Self::Utf8 | Self::Utf8Bom | Self::Utf16Le | Self::Utf16Be => None,
        }
    }
}

/// 读取的文本文件：换行已统一为 `\n`，并记录原换行符与编码，保存时还原。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextFile {
    pub text: String,
    pub line_ending: LineEnding,
    pub encoding: FileEncoding,
}

const UTF8_BOM: &[u8] = b"\xEF\xBB\xBF";
const UTF16_LE_BOM: &[u8] = b"\xFF\xFE";
const UTF16_BE_BOM: &[u8] = b"\xFE\xFF";

/// 判断字节的编码：先看 BOM，再看是不是合法的 UTF-8，都不是就按 GBK（中文环境里最常见的旧编码）。
/// 不会返回 Big5 等其它编码，那些要用户手动选。
pub fn detect_encoding(bytes: &[u8]) -> FileEncoding {
    if bytes.starts_with(UTF8_BOM) {
        FileEncoding::Utf8Bom
    } else if bytes.starts_with(UTF16_LE_BOM) {
        FileEncoding::Utf16Le
    } else if bytes.starts_with(UTF16_BE_BOM) {
        FileEncoding::Utf16Be
    } else if std::str::from_utf8(bytes).is_ok() {
        FileEncoding::Utf8
    } else {
        FileEncoding::Gbk
    }
}

/// 自动判断编码后解码，见 [`detect_encoding`]。
pub fn decode_text(bytes: &[u8]) -> Result<TextFile, ReadTextError> {
    decode_as(bytes, detect_encoding(bytes))
}

/// 按指定编码解码。内容不符合该编码时返回 [`ReadTextError::Undecodable`]，不用替换字符糊弄过去。
/// 以 UTF-8 解码带 BOM 的内容时，结果的编码记为 [`FileEncoding::Utf8Bom`]，保存时 BOM 不丢。
pub fn decode_as(bytes: &[u8], encoding: FileEncoding) -> Result<TextFile, ReadTextError> {
    let (raw, encoding): (std::borrow::Cow<str>, FileEncoding) = match encoding {
        FileEncoding::Utf8 | FileEncoding::Utf8Bom => {
            let has_bom = bytes.starts_with(UTF8_BOM);
            let body = bytes.strip_prefix(UTF8_BOM).unwrap_or(bytes);
            let raw = std::str::from_utf8(body).map_err(|_| ReadTextError::Undecodable)?;
            let encoding = if has_bom || encoding == FileEncoding::Utf8Bom {
                FileEncoding::Utf8Bom
            } else {
                FileEncoding::Utf8
            };
            (raw.into(), encoding)
        }
        FileEncoding::Utf16Le => {
            let body = bytes.strip_prefix(UTF16_LE_BOM).unwrap_or(bytes);
            (decode_strict(encoding_rs::UTF_16LE, body)?, encoding)
        }
        FileEncoding::Utf16Be => {
            let body = bytes.strip_prefix(UTF16_BE_BOM).unwrap_or(bytes);
            (decode_strict(encoding_rs::UTF_16BE, body)?, encoding)
        }
        legacy => {
            let rs = legacy.legacy().ok_or(ReadTextError::Undecodable)?;
            (decode_strict(rs, bytes)?, encoding)
        }
    };

    Ok(TextFile {
        text: LineEnding::normalize(&raw),
        line_ending: LineEnding::detect(&raw),
        encoding,
    })
}

/// 不处理 BOM、不做替换的解码，遇到非法序列就失败。
fn decode_strict<'a>(
    encoding: &'static encoding_rs::Encoding,
    bytes: &'a [u8],
) -> Result<std::borrow::Cow<'a, str>, ReadTextError> {
    encoding
        .decode_without_bom_handling_and_without_replacement(bytes)
        .ok_or(ReadTextError::Undecodable)
}

/// 把文本（换行已还原）编码为字节；Unicode 编码按需加 BOM。
pub fn encode_text(text: &str, encoding: FileEncoding) -> Result<Vec<u8>, WriteTextError> {
    match encoding {
        FileEncoding::Utf8 => Ok(text.as_bytes().to_vec()),
        FileEncoding::Utf8Bom => {
            let mut bytes = UTF8_BOM.to_vec();
            bytes.extend_from_slice(text.as_bytes());
            Ok(bytes)
        }
        FileEncoding::Utf16Le => {
            let mut bytes = UTF16_LE_BOM.to_vec();
            bytes.extend(text.encode_utf16().flat_map(u16::to_le_bytes));
            Ok(bytes)
        }
        FileEncoding::Utf16Be => {
            let mut bytes = UTF16_BE_BOM.to_vec();
            bytes.extend(text.encode_utf16().flat_map(u16::to_be_bytes));
            Ok(bytes)
        }
        legacy => {
            let rs = legacy.legacy().ok_or(WriteTextError::Unmappable)?;
            let (bytes, _, had_unmappable) = rs.encode(text);
            if had_unmappable {
                return Err(WriteTextError::Unmappable);
            }
            Ok(bytes.into_owned())
        }
    }
}

/// 文件在磁盘上的状态（修改时间与大小），用来发现文件被别的程序改过。
/// 不读文件内容，一次 `stat` 的开销。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiskStamp {
    modified: Option<std::time::SystemTime>,
    len: u64,
}

impl DiskStamp {
    /// 读取文件当前的状态；文件不存在时错误类型为 [`io::ErrorKind::NotFound`]。
    pub fn of(path: &Path) -> io::Result<Self> {
        let meta = fs::metadata(path)?;
        Ok(Self {
            modified: meta.modified().ok(),
            len: meta.len(),
        })
    }
}
/// 读取用户文件，自动判断编码。
pub fn read_text_file(path: &Path) -> Result<TextFile, ReadTextError> {
    decode_text(&fs::read(path)?)
}

/// 读取用户文件，按指定编码解码。
pub fn read_text_file_as(path: &Path, encoding: FileEncoding) -> Result<TextFile, ReadTextError> {
    decode_as(&fs::read(path)?, encoding)
}

/// 按 `line_ending` 还原换行、按 `encoding` 编码后原子写入用户文件。
/// 文本里有编码表示不了的字符时不写，返回 [`WriteTextError::Unmappable`]。
pub fn write_text_file(
    path: &Path,
    text: &str,
    line_ending: LineEnding,
    encoding: FileEncoding,
) -> Result<(), WriteTextError> {
    let bytes = encode_text(&line_ending.restore(text), encoding)?;
    atomic_write(path, &bytes)?;
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::{
        DiskStamp, FileEncoding, LineEnding, ReadTextError, WriteTextError, atomic_write,
        decode_as, decode_text, detect_encoding, encode_text, read_optional, read_text_file,
        write_text_file,
    };
    use std::path::Path;

    #[test]
    fn decode_strips_bom_and_records_line_ending() {
        let file = decode_text(b"\xEF\xBB\xBFa\r\nb\r\n").expect("decode");
        assert_eq!(file.text, "a\nb\n");
        assert_eq!(file.line_ending, LineEnding::CrLf);
        assert_eq!(file.encoding, FileEncoding::Utf8Bom);
    }

    /// 「中文」的 GBK 编码。
    const GBK_ZHONGWEN: [u8; 4] = [0xD6, 0xD0, 0xCE, 0xC4];

    #[test]
    fn non_utf8_falls_back_to_gbk() {
        assert_eq!(detect_encoding(&GBK_ZHONGWEN), FileEncoding::Gbk);
        let file = decode_text(&GBK_ZHONGWEN).expect("decode");
        assert_eq!(file.text, "中文");
        assert_eq!(file.encoding, FileEncoding::Gbk);
    }

    #[test]
    fn utf16_is_detected_by_bom_and_round_trips() {
        for encoding in [FileEncoding::Utf16Le, FileEncoding::Utf16Be] {
            let bytes = encode_text("a中\n", encoding).expect("encode");
            assert_eq!(detect_encoding(&bytes), encoding);
            let file = decode_text(&bytes).expect("decode");
            assert_eq!(file.text, "a中\n");
            assert_eq!(file.encoding, encoding);
        }
    }

    #[test]
    fn utf8_bom_survives_a_round_trip() {
        let bytes = encode_text("x", FileEncoding::Utf8Bom).expect("encode");
        assert_eq!(bytes, b"\xEF\xBB\xBFx");
        // 手动按 UTF-8 重新打开带 BOM 的文件，BOM 仍然记着。
        let file = decode_as(&bytes, FileEncoding::Utf8).expect("decode");
        assert_eq!(file.encoding, FileEncoding::Utf8Bom);
        assert_eq!(file.text, "x");
    }

    #[test]
    fn forced_decode_rejects_invalid_content() {
        // GBK 字节不是合法 UTF-8；奇数个字节不是合法 UTF-16。
        assert!(matches!(
            decode_as(&GBK_ZHONGWEN, FileEncoding::Utf8),
            Err(ReadTextError::Undecodable)
        ));
        assert!(matches!(
            decode_as(&[0x61, 0x00, 0x62], FileEncoding::Utf16Le),
            Err(ReadTextError::Undecodable)
        ));
    }

    #[test]
    fn legacy_encodings_round_trip() {
        for (encoding, text) in [
            (FileEncoding::Gbk, "中文abc"),
            (FileEncoding::Big5, "中文abc"),
            (FileEncoding::ShiftJis, "日本語abc"),
            (FileEncoding::Windows1252, "café"),
        ] {
            let bytes = encode_text(text, encoding).expect("encode");
            assert_eq!(decode_as(&bytes, encoding).expect("decode").text, text);
        }
    }

    #[test]
    fn unmappable_characters_are_refused_not_replaced() {
        assert!(matches!(
            encode_text("emoji 😀", FileEncoding::Gbk),
            Err(WriteTextError::Unmappable)
        ));
        assert!(matches!(
            encode_text("中", FileEncoding::Windows1252),
            Err(WriteTextError::Unmappable)
        ));
    }

    #[test]
    fn text_file_round_trip_keeps_crlf() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("a.txt");
        write_text_file(&path, "x\ny\n", LineEnding::CrLf, FileEncoding::Utf8).expect("write");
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
    fn disk_stamp_changes_when_the_file_is_rewritten() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("a.txt");
        assert!(matches!(
            DiskStamp::of(&path),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound
        ));

        std::fs::write(&path, "one").expect("write");
        let before = DiskStamp::of(&path).expect("stamp");
        assert_eq!(before, DiskStamp::of(&path).expect("stamp"));

        // 大小不同，不依赖文件系统的时间精度。
        std::fs::write(&path, "three").expect("write");
        assert_ne!(before, DiskStamp::of(&path).expect("stamp"));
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
