//! 词条加载与查找。两份词条的键集合必须一致，有测试保证。
//!
//! 所有用户可见文案都经这里取，不允许在代码里硬编码中文或英文字符串。

use std::sync::OnceLock;

use serde_json::Value;

const ZH_CN: &str = include_str!("../locales/zh-CN.json");
const EN_US: &str = include_str!("../locales/en-US.json");

/// 默认语言。
pub const DEFAULT_LOCALE: &str = "zh-CN";

/// 支持的语言，顺序即设置界面里的顺序。
pub const SUPPORTED: [&str; 2] = ["zh-CN", "en-US"];

fn parse(raw: &'static str) -> Value {
    // 词条随二进制编译进来，解析失败只可能是开发期错误。
    serde_json::from_str(raw).expect("locale file must be valid JSON")
}

fn zh_cn() -> &'static Value {
    static TABLE: OnceLock<Value> = OnceLock::new();
    TABLE.get_or_init(|| parse(ZH_CN))
}

fn en_us() -> &'static Value {
    static TABLE: OnceLock<Value> = OnceLock::new();
    TABLE.get_or_init(|| parse(EN_US))
}

/// 把任意语言标识归一化为支持的语言；不认识的回退到英文。
pub fn normalize(locale: &str) -> &'static str {
    let lower = locale.to_ascii_lowercase();
    if lower == "zh" || lower.starts_with("zh-") {
        "zh-CN"
    } else {
        "en-US"
    }
}

/// 查找词条。当前语言缺失时回退英文，再缺失时返回键名本身。
pub fn t(locale: &str, key: &str) -> String {
    let table = match normalize(locale) {
        "zh-CN" => zh_cn(),
        _ => en_us(),
    };
    lookup(table, key)
        .or_else(|| lookup(en_us(), key))
        .unwrap_or_else(|| key.to_string())
}

fn lookup(table: &Value, key: &str) -> Option<String> {
    let mut current = table;
    for part in key.split('.') {
        current = current.get(part)?;
    }
    current.as_str().map(str::to_string)
}

/// 收集所有叶子词条的键，用 `.` 连接层级。只用于校验两份词条一致。
#[cfg(test)]
fn keys(value: &Value, prefix: &str, out: &mut std::collections::BTreeSet<String>) {
    match value {
        Value::Object(map) => {
            for (name, child) in map {
                let full = if prefix.is_empty() {
                    name.clone()
                } else {
                    format!("{prefix}.{name}")
                };
                keys(child, &full, out);
            }
        }
        Value::String(_) => {
            out.insert(prefix.to_string());
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::{en_us, keys, normalize, t, zh_cn};
    use crate::textops::registry;
    use std::collections::BTreeSet;

    fn key_set(value: &serde_json::Value) -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        keys(value, "", &mut out);
        out
    }

    #[test]
    fn both_locales_have_identical_keys() {
        let zh = key_set(zh_cn());
        let en = key_set(en_us());
        let missing_in_en: Vec<_> = zh.difference(&en).collect();
        let missing_in_zh: Vec<_> = en.difference(&zh).collect();
        assert!(
            missing_in_en.is_empty() && missing_in_zh.is_empty(),
            "missing in en-US: {missing_in_en:?}; missing in zh-CN: {missing_in_zh:?}"
        );
        assert!(!zh.is_empty());
    }

    #[test]
    fn every_op_has_a_label_in_both_locales() {
        for op in registry() {
            for locale in super::SUPPORTED {
                let label = t(locale, op.label_key());
                assert_ne!(label, op.label_key(), "{} lacks {}", op.label_key(), locale);
            }
        }
    }

    #[test]
    fn normalize_falls_back_to_english() {
        assert_eq!(normalize("zh-CN"), "zh-CN");
        assert_eq!(normalize("zh-Hans-CN"), "zh-CN");
        assert_eq!(normalize("ZH"), "zh-CN");
        assert_eq!(normalize("en-US"), "en-US");
        assert_eq!(normalize("fr-FR"), "en-US");
    }

    #[test]
    fn lookup_falls_back_to_key() {
        assert_eq!(t("zh-CN", "does.not.exist"), "does.not.exist");
        assert_eq!(t("zh-CN", "app.name"), "Notelet");
        assert_ne!(t("zh-CN", "op.dedupe_lines"), t("en-US", "op.dedupe_lines"));
    }
}
