//! Markdown 预览前的源文本处理。
//!
//! CommonMark 里段落内的单个换行是软换行，渲染成空格（中文之间渲染成无），行尾要两个空格才换行。
//! 草稿里一行就是一行，预览前把段落内的单个换行改成硬换行：在行尾补两个空格。代码块里不动。
//!
//! 补空格会让预览的源文本比原文长，[`HardBreaks`] 记下补的位置，供滚动同步与点击任务框时换算偏移。

/// 补了硬换行的预览源文本，以及与原文之间的偏移换算。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct HardBreaks {
    /// 交给预览渲染的文本。
    pub text: String,
    /// 原文里补了两个空格的位置（字节偏移，升序），都在某个 `\n` 之前。
    inserted: Vec<usize>,
}

/// 每处补的空格数。
const PAD: &str = "  ";

impl HardBreaks {
    /// 去掉补的空格，还原成原文。
    pub fn original(&self) -> String {
        let mut out = String::with_capacity(self.text.len());
        let mut last = 0;
        for (index, &at) in self.inserted.iter().enumerate() {
            let start = at + index * PAD.len();
            out.push_str(&self.text[last..start]);
            last = start + PAD.len();
        }
        out.push_str(&self.text[last..]);
        out
    }

    /// 原文偏移换算成预览源文本的偏移。
    pub fn to_preview(&self, offset: usize) -> usize {
        let before = self.inserted.partition_point(|&at| at < offset);
        offset + before * PAD.len()
    }

    /// 预览源文本的偏移换算回原文；落在补的空格里时取那一处的原文位置。
    pub fn to_source(&self, offset: usize) -> usize {
        let mut shift = 0;
        for &at in &self.inserted {
            let start = at + shift;
            if offset < start {
                break;
            }
            if offset < start + PAD.len() {
                return at;
            }
            shift += PAD.len();
        }
        offset - shift
    }
}

/// 把段落内的单个换行改成硬换行。空行或围栏之前、文末、围栏代码块内、已经以两个空格或 `\` 结尾的行不动。
pub fn with_hard_breaks(source: &str) -> HardBreaks {
    let mut text = String::with_capacity(source.len() + source.len() / 16);
    let mut inserted = Vec::new();
    let mut fence: Option<(char, usize)> = None;
    let mut lines = source.split_inclusive('\n').peekable();
    let mut offset = 0;

    while let Some(line) = lines.next() {
        let content = line.strip_suffix('\n').unwrap_or(line);
        let has_newline = content.len() < line.len();
        // 下一行是空行或代码块围栏时段落已经结束，不用补。
        let next_ends_paragraph = lines
            .peek()
            .is_none_or(|next| next.trim().is_empty() || fence_marker(next.trim_end()).is_some());

        let opens_or_closes = fence_marker(content);
        let in_code = fence.is_some();
        match (fence, opens_or_closes) {
            (None, Some(marker)) => fence = Some(marker),
            (Some((ch, len)), Some((other, other_len))) if ch == other && other_len >= len => {
                fence = None;
            }
            _ => {}
        }

        let pad = has_newline
            && !in_code
            && opens_or_closes.is_none()
            && !content.trim().is_empty()
            && !next_ends_paragraph
            && !content.ends_with(PAD)
            && !content.ends_with('\\');
        text.push_str(content);
        if pad {
            inserted.push(offset + content.len());
            text.push_str(PAD);
        }
        if has_newline {
            text.push('\n');
        }
        offset += line.len();
    }

    HardBreaks { text, inserted }
}

/// 围栏代码块的标记：三个以上的 ``` ` ``` 或 `~`，前面最多三个空格。
fn fence_marker(line: &str) -> Option<(char, usize)> {
    let trimmed = line.trim_start_matches(' ');
    if line.len() - trimmed.len() > 3 {
        return None;
    }
    let ch = trimmed
        .chars()
        .next()
        .filter(|ch| *ch == '`' || *ch == '~')?;
    let len = trimmed.chars().take_while(|c| *c == ch).count();
    (len >= 3).then_some((ch, len))
}

#[cfg(test)]
mod tests {
    use super::with_hard_breaks;

    #[test]
    fn single_newlines_in_paragraphs_become_hard_breaks() {
        let out = with_hard_breaks("第一行\n第二行\n\n新段落\n");
        assert_eq!(out.text, "第一行  \n第二行\n\n新段落\n");
    }

    #[test]
    fn original_removes_only_the_inserted_spaces() {
        for source in [
            "ab\ncd\nef",
            "a\\\nb  \nc\n```\nx\ny\n```\nd\ne",
            "",
            "一\n二\n",
        ] {
            assert_eq!(with_hard_breaks(source).original(), source);
        }
    }

    #[test]
    fn code_fences_and_existing_breaks_are_untouched() {
        let source = "a\\\nb  \nc\n```\nx\ny\n```\nd\ne";
        let out = with_hard_breaks(source);
        assert_eq!(out.text, "a\\\nb  \nc\n```\nx\ny\n```\nd  \ne");
    }

    #[test]
    fn longer_fence_closes_only_with_matching_marker() {
        let out = with_hard_breaks("````\n```\nx\n````\na\nb");
        assert_eq!(out.text, "````\n```\nx\n````\na  \nb");
    }

    #[test]
    fn offsets_map_both_ways() {
        let source = "ab\ncd\nef";
        let out = with_hard_breaks(source);
        assert_eq!(out.text, "ab  \ncd  \nef");

        for (src, preview) in [(0, 0), (2, 2), (3, 5), (6, 10), (8, 12)] {
            assert_eq!(out.to_preview(src), preview, "to_preview({src})");
            assert_eq!(out.to_source(preview), src, "to_source({preview})");
        }
        assert_eq!(out.to_source(3), 2, "补的空格里取原来的行尾");
        assert_eq!(&out.text[out.to_preview(6)..out.to_preview(8)], "ef");
    }
}
