//! 大文件模式的判定。M0 实测：大文本的内存主要花在 tree-sitter 语法高亮上，
//! 10 MB 单行 JSON 按 JSON 打开约 480 MB，按纯文本打开约 45 MB（见 `docs/m0-report.md`）。
//! 进入大文件模式后关闭语法高亮与软换行。

/// 总长度超过这个字节数即进入大文件模式。
pub const LARGE_TEXT_BYTES: usize = 5 * 1024 * 1024;

/// 任意一行超过这个字节数即进入大文件模式：超长单行的绘制耗时比多行文本高一个数量级。
pub const LONG_LINE_BYTES: usize = 256 * 1024;

/// 是否应以大文件模式打开。
pub fn is_large(text: &str) -> bool {
    if text.len() > LARGE_TEXT_BYTES {
        return true;
    }

    text.split('\n').any(|line| line.len() > LONG_LINE_BYTES)
}

#[cfg(test)]
mod tests {
    use super::{LARGE_TEXT_BYTES, LONG_LINE_BYTES, is_large};

    #[test]
    fn small_text_is_not_large() {
        assert!(!is_large("a\nb\n"));
        assert!(!is_large(&"x\n".repeat(1000)));
    }

    #[test]
    fn total_size_triggers_large_mode() {
        let line = "y".repeat(99) + "\n";
        let text = line.repeat(LARGE_TEXT_BYTES / 100 + 1);
        assert!(is_large(&text));
    }

    #[test]
    fn one_long_line_triggers_large_mode() {
        let text = format!("short\n{}\n", "z".repeat(LONG_LINE_BYTES + 1));
        assert!(is_large(&text));
    }
}
