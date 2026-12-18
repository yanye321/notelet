//! 两段文本的行级差异，输出统一格式补丁（`diff -u`），供 UI 渲染与导出。

use similar::TextDiff;

/// 补丁里保留的上下文行数。
pub const CONTEXT_LINES: usize = 3;

/// 生成从 `old` 到 `new` 的统一格式补丁；两者相同时返回 `None`。
///
/// `old_name` 与 `new_name` 写在 `---` / `+++` 头里，只用于显示。
pub fn unified_patch(old_name: &str, old: &str, new_name: &str, new: &str) -> Option<String> {
    if old == new {
        return None;
    }

    let diff = TextDiff::from_lines(old, new);
    let patch = diff
        .unified_diff()
        .context_radius(CONTEXT_LINES)
        .missing_newline_hint(true)
        .header(old_name, new_name)
        .to_string();
    Some(patch)
}

#[cfg(test)]
mod tests {
    use super::unified_patch;

    #[test]
    fn identical_texts_have_no_patch() {
        assert_eq!(unified_patch("a", "x\n", "b", "x\n"), None);
    }

    #[test]
    fn patch_has_headers_and_hunks() {
        let old = "one\ntwo\nthree\n";
        let new = "one\n2\nthree\nfour\n";
        let patch = unified_patch("old.txt", old, "new.txt", new).expect("differs");
        assert!(patch.starts_with("--- old.txt\n+++ new.txt\n@@ -1,3 +1,4 @@\n"));
        assert!(patch.contains("-two\n+2\n"));
        assert!(patch.contains("+four\n"));
    }

    #[test]
    fn missing_trailing_newline_is_marked() {
        let patch = unified_patch("a", "x", "b", "y").expect("differs");
        assert!(patch.contains("\\ No newline at end of file"));
    }
}
