//! 文件 IO：原子写与读取。草稿和设置都经这里落盘，避免写到一半崩溃留下坏文件。

use std::fs;
use std::io::{self, Write};
use std::path::Path;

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

#[cfg(test)]
mod tests {
    use super::{atomic_write, read_optional};
    use std::path::Path;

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
