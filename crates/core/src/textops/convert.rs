//! JSON / YAML / TOML 互转。
//!
//! 三种格式都先读成 `serde_json::Value`，再写成目标格式。`serde_json` 开了 `preserve_order`，
//! key 保持原有顺序。注释没有对应的数据，转换后会丢；TOML 表示不了 `null`，顶层也必须是表，
//! 遇到时报错并指出位置。

use serde_json::{Map, Value};

use super::{
    InputTrim, OpCategory, OpError, OpInput, OpOutput, OpResult, OpScope, TextLocation, TextOp,
};

/// `toml` 把日期时间序列化成只有这一个 key 的表，转到别的格式时还原成字符串。
const TOML_DATETIME_KEY: &str = "$__toml_private_datetime";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Format {
    Json,
    Yaml,
    Toml,
}

impl Format {
    fn language(self) -> &'static str {
        match self {
            Self::Json => "json",
            Self::Yaml => "yaml",
            Self::Toml => "toml",
        }
    }

    fn parse(self, text: &str) -> Result<Value, OpError> {
        match self {
            Self::Json => {
                super::json::validate(text)?;
                serde_json::from_str(text).map_err(|_| OpError::new("error.convert_failed"))
            }
            Self::Yaml => serde_saphyr::from_str(text).map_err(|error| {
                let location = error.location().map(|location| TextLocation {
                    line: usize::try_from(location.line()).unwrap_or(usize::MAX),
                    column: usize::try_from(location.column()).unwrap_or(usize::MAX),
                });
                located_error("error.invalid_yaml", location, &error.to_string())
            }),
            Self::Toml => {
                let table = text.parse::<toml::Table>().map_err(|error| {
                    let location = error.span().map(|span| location_at(text, span.start));
                    located_error("error.invalid_toml", location, error.message())
                })?;
                let value = serde_json::to_value(table)
                    .map_err(|_| OpError::new("error.convert_failed"))?;
                Ok(restore_toml_datetimes(value))
            }
        }
    }

    fn render(self, value: &Value) -> Result<String, OpError> {
        match self {
            Self::Json => serde_json::to_string_pretty(value)
                .map_err(|_| OpError::new("error.convert_failed")),
            Self::Yaml => {
                serde_saphyr::to_string(value).map_err(|_| OpError::new("error.convert_failed"))
            }
            Self::Toml => {
                if !value.is_object() {
                    return Err(OpError::new("error.toml_top_level"));
                }
                if let Some(path) = find_null(value, &mut String::new()) {
                    let mut error = OpError::new("error.toml_null");
                    error.args.push(("path", path));
                    return Err(error);
                }
                toml::to_string_pretty(value).map_err(|error| {
                    let mut failure = OpError::new("error.convert_failed_detail");
                    failure.args.push(("detail", error.to_string()));
                    failure
                })
            }
        }
    }
}

/// 带行列（能拿到时）与库给出的原因的解析错误。原因只取第一行，库的多行报错带源码摘录。
fn located_error(key: &'static str, location: Option<TextLocation>, detail: &str) -> OpError {
    let detail = detail.lines().next().unwrap_or_default().trim().to_string();
    let (line, column) = location.map_or((String::from("?"), String::from("?")), |location| {
        (location.line.to_string(), location.column.to_string())
    });
    OpError {
        key,
        args: vec![("line", line), ("column", column), ("detail", detail)],
        location,
    }
}

/// 字节偏移量换成行列，都从 1 开始，列按字符计。
fn location_at(text: &str, offset: usize) -> TextLocation {
    let offset = offset.min(text.len());
    let before = text.get(..offset).unwrap_or(text);
    let line_start = before.rfind('\n').map_or(0, |newline| newline + 1);
    TextLocation {
        line: before.matches('\n').count() + 1,
        column: before[line_start..].chars().count() + 1,
    }
}

/// 把 `toml` 序列化出的日期时间表还原成字符串。
fn restore_toml_datetimes(value: Value) -> Value {
    match value {
        Value::Object(map) => {
            if map.len() == 1
                && let Some(Value::String(datetime)) = map.get(TOML_DATETIME_KEY)
            {
                return Value::String(datetime.clone());
            }
            Value::Object(
                map.into_iter()
                    .map(|(key, value)| (key, restore_toml_datetimes(value)))
                    .collect::<Map<_, _>>(),
            )
        }
        Value::Array(items) => {
            Value::Array(items.into_iter().map(restore_toml_datetimes).collect())
        }
        other => other,
    }
}

/// 第一个 `null` 的路径，如 `server.ports[2]`；没有时为 `None`。
fn find_null(value: &Value, path: &mut String) -> Option<String> {
    match value {
        Value::Null => Some(if path.is_empty() {
            String::from("(root)")
        } else {
            path.clone()
        }),
        Value::Object(map) => map.iter().find_map(|(key, value)| {
            let len = path.len();
            if !path.is_empty() {
                path.push('.');
            }
            path.push_str(key);
            let found = find_null(value, path);
            path.truncate(len);
            found
        }),
        Value::Array(items) => items.iter().enumerate().find_map(|(index, value)| {
            let len = path.len();
            path.push_str(&format!("[{index}]"));
            let found = find_null(value, path);
            path.truncate(len);
            found
        }),
        _ => None,
    }
}

fn convert(from: Format, to: Format, text: &str) -> OpResult {
    let value = from.parse(text)?;
    let mut out = to.render(&value)?;

    // 结尾换行跟着原文走：原文有就留一个，没有就不加。
    let keep = out.trim_end_matches('\n').len();
    out.truncate(keep);
    if text.ends_with('\n') {
        out.push('\n');
    }
    Ok(OpOutput::replace(out))
}

macro_rules! conversion {
    ($name:ident, $id:literal, $from:ident, $to:ident, $trim:ident) => {
        #[doc = concat!("`", $id, "`：", stringify!($from), " 转 ", stringify!($to), "。")]
        pub struct $name;

        impl TextOp for $name {
            fn id(&self) -> &'static str {
                $id
            }

            fn label_key(&self) -> &'static str {
                concat!("op.", $id)
            }

            fn category(&self) -> OpCategory {
                OpCategory::Json
            }

            fn scope(&self) -> OpScope {
                OpScope::Document
            }

            fn output_language(&self) -> Option<&'static str> {
                Some(Format::$to.language())
            }

            fn panel_for_partial(&self) -> bool {
                true
            }

            fn input_trim(&self) -> InputTrim {
                InputTrim::$trim
            }

            fn apply(&self, input: OpInput<'_>) -> OpResult {
                convert(Format::$from, Format::$to, input.text)
            }
        }
    };
}

conversion!(JsonToYaml, "json_to_yaml", Json, Yaml, Structured);
conversion!(JsonToToml, "json_to_toml", Json, Toml, Structured);
// YAML 的缩进有意义，去掉首行前面的空白会改变结构，所以 YAML 与 TOML 输入不修剪。
conversion!(YamlToJson, "yaml_to_json", Yaml, Json, None);
conversion!(YamlToToml, "yaml_to_toml", Yaml, Toml, None);
conversion!(TomlToJson, "toml_to_json", Toml, Json, None);
conversion!(TomlToYaml, "toml_to_yaml", Toml, Yaml, None);

#[cfg(test)]
mod tests {
    use super::{Format, convert};
    use crate::textops::OpOutput;

    fn run(from: Format, to: Format, text: &str) -> String {
        match convert(from, to, text).expect("converts") {
            OpOutput::Replace { text, .. } => text,
            other => panic!("unexpected output: {other:?}"),
        }
    }

    #[test]
    fn json_to_yaml_and_back_keeps_key_order() {
        let json = "{\"zeta\": 1, \"alpha\": {\"b\": true, \"a\": [1, 2]}, \"name\": \"x\"}\n";
        let yaml = run(Format::Json, Format::Yaml, json);
        let zeta = yaml.find("zeta").expect("zeta");
        let alpha = yaml.find("alpha").expect("alpha");
        assert!(zeta < alpha, "{yaml}");
        assert!(yaml.ends_with('\n'));

        let back = run(Format::Yaml, Format::Json, &yaml);
        let value: serde_json::Value = serde_json::from_str(&back).expect("json");
        let original: serde_json::Value = serde_json::from_str(json).expect("json");
        assert_eq!(value, original);
        let keys: Vec<_> = value.as_object().expect("object").keys().cloned().collect();
        assert_eq!(keys, ["zeta", "alpha", "name"]);
    }

    #[test]
    fn toml_round_trips_through_json_with_datetimes_as_strings() {
        let toml = "title = \"demo\"\nwhen = 1979-05-27T07:32:00Z\n\n[server]\nport = 8080\nhosts = [\"a\", \"b\"]\n";
        let json = run(Format::Toml, Format::Json, toml);
        let value: serde_json::Value = serde_json::from_str(&json).expect("json");
        assert_eq!(value["when"], "1979-05-27T07:32:00Z");
        assert_eq!(value["server"]["port"], 8080);

        let back = run(Format::Json, Format::Toml, &json);
        let table: toml::Table = back.parse().expect("toml");
        assert_eq!(table["server"]["port"].as_integer(), Some(8080));
        assert_eq!(table["title"].as_str(), Some("demo"));
    }

    #[test]
    fn toml_rejects_null_and_non_table_roots_with_a_path() {
        let error =
            convert(Format::Json, Format::Toml, "{\"a\": {\"b\": [1, null]}}").expect_err("null");
        assert_eq!(error.key, "error.toml_null");
        assert_eq!(error.args, vec![("path", String::from("a.b[1]"))]);

        let error = convert(Format::Json, Format::Toml, "[1, 2]").expect_err("array root");
        assert_eq!(error.key, "error.toml_top_level");
    }

    #[test]
    fn parse_errors_point_at_the_line() {
        let error = convert(Format::Toml, Format::Json, "a = 1\nb = \n").expect_err("toml");
        assert_eq!(error.key, "error.invalid_toml");
        assert_eq!(error.location.map(|location| location.line), Some(2));

        let error = convert(Format::Yaml, Format::Json, "a: 1\nb: [1, 2\n").expect_err("yaml");
        assert_eq!(error.key, "error.invalid_yaml");
        assert!(error.location.is_some());

        let error = convert(Format::Json, Format::Yaml, "{\"a\": }").expect_err("json");
        assert_eq!(error.key, "error.invalid_json");
    }

    #[test]
    fn trailing_newline_follows_the_input() {
        assert!(!run(Format::Json, Format::Yaml, "{\"a\": 1}").ends_with('\n'));
        assert!(run(Format::Yaml, Format::Json, "a: 1\n").ends_with('\n'));
    }
}
