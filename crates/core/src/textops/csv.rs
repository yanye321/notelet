//! CSV 与 JSON 互转。
//!
//! - CSV 转 JSON：首行是表头，每行转成一个对象，值一律是字符串，不猜数字类型。按 RFC 4180 处理
//!   引号、转义的双引号与字段里的换行。首行有制表符而没有逗号时按制表符分隔（从表格软件粘贴的内容）。
//! - JSON 转 CSV：顶层必须是对象数组。表头取所有对象 key 的并集，按首次出现的顺序；
//!   嵌套的对象与数组写成紧凑的 JSON 文本，`null` 写成空字段。

use serde_json::{Map, Value};

use super::{InputTrim, OpCategory, OpError, OpInput, OpOutput, OpResult, OpScope, TextOp};

/// CSV 转 JSON。
pub struct CsvToJson;

impl TextOp for CsvToJson {
    fn id(&self) -> &'static str {
        "csv_to_json"
    }

    fn panel_for_partial(&self) -> bool {
        true
    }

    fn label_key(&self) -> &'static str {
        "op.csv_to_json"
    }

    fn category(&self) -> OpCategory {
        OpCategory::Json
    }

    fn scope(&self) -> OpScope {
        OpScope::Document
    }

    fn output_language(&self) -> Option<&'static str> {
        Some("json")
    }

    fn apply(&self, input: OpInput<'_>) -> OpResult {
        let value = csv_to_json(input.text)?;
        let text = serde_json::to_string_pretty(&value)
            .map_err(|_| OpError::new("error.convert_failed"))?;
        Ok(OpOutput::replace(keep_trailing_newline(input.text, text)))
    }
}

/// JSON 转 CSV。
pub struct JsonToCsv;

impl TextOp for JsonToCsv {
    fn id(&self) -> &'static str {
        "json_to_csv"
    }

    fn panel_for_partial(&self) -> bool {
        true
    }

    fn input_trim(&self) -> InputTrim {
        InputTrim::Structured
    }

    fn label_key(&self) -> &'static str {
        "op.json_to_csv"
    }

    fn category(&self) -> OpCategory {
        OpCategory::Json
    }

    fn scope(&self) -> OpScope {
        OpScope::Document
    }

    fn output_language(&self) -> Option<&'static str> {
        Some("plain")
    }

    fn apply(&self, input: OpInput<'_>) -> OpResult {
        super::json::validate(input.text)?;
        let value: Value =
            serde_json::from_str(input.text).map_err(|_| OpError::new("error.convert_failed"))?;
        let text = json_to_csv(&value)?;
        Ok(OpOutput::replace(keep_trailing_newline(input.text, text)))
    }
}

/// 结尾换行跟着原文走：原文有就留一个，没有就不加。
fn keep_trailing_newline(original: &str, mut out: String) -> String {
    let keep = out.trim_end_matches('\n').len();
    out.truncate(keep);
    if original.ends_with('\n') {
        out.push('\n');
    }
    out
}

fn csv_to_json(text: &str) -> Result<Value, OpError> {
    let first_line = text.lines().next().unwrap_or_default();
    let delimiter = if first_line.contains('\t') && !first_line.contains(',') {
        '\t'
    } else {
        ','
    };
    let mut rows = parse(text, delimiter)?.into_iter();
    let header = rows.next().ok_or_else(|| OpError::new("error.csv_empty"))?;
    let header = unique_names(header);

    let records = rows
        .map(|row| {
            let mut object = Map::new();
            for (index, field) in row.into_iter().enumerate() {
                let name = header
                    .get(index)
                    .cloned()
                    .unwrap_or_else(|| format!("column_{}", index + 1));
                object.insert(name, Value::String(field));
            }
            // 字段比表头少的行补空串，每个对象的 key 都齐全。
            for name in header.iter().skip(object.len()) {
                object
                    .entry(name.clone())
                    .or_insert(Value::String(String::new()));
            }
            Value::Object(object)
        })
        .collect();
    Ok(Value::Array(records))
}

/// 空表头写成 `column_N`，重名的依次加 `_2`、`_3`，避免后面的列覆盖前面的。
fn unique_names(header: Vec<String>) -> Vec<String> {
    let mut names: Vec<String> = Vec::with_capacity(header.len());
    for (index, name) in header.into_iter().enumerate() {
        let base = if name.trim().is_empty() {
            format!("column_{}", index + 1)
        } else {
            name
        };
        let mut candidate = base.clone();
        let mut suffix = 2;
        while names.contains(&candidate) {
            candidate = format!("{base}_{suffix}");
            suffix += 1;
        }
        names.push(candidate);
    }
    names
}

/// 按 RFC 4180 切分记录与字段。空行跳过；引号没闭合时报错。
fn parse(text: &str, delimiter: char) -> Result<Vec<Vec<String>>, OpError> {
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut field = String::new();
    let mut quoted = false;
    let mut chars = text.chars().peekable();

    while let Some(ch) = chars.next() {
        if quoted {
            match ch {
                '"' if chars.peek() == Some(&'"') => {
                    field.push('"');
                    chars.next();
                }
                '"' => quoted = false,
                _ => field.push(ch),
            }
            continue;
        }
        match ch {
            '"' if field.is_empty() => quoted = true,
            '\r' if chars.peek() == Some(&'\n') => {}
            '\n' | '\r' => {
                row.push(std::mem::take(&mut field));
                push_row(&mut rows, std::mem::take(&mut row));
            }
            ch if ch == delimiter => row.push(std::mem::take(&mut field)),
            _ => field.push(ch),
        }
    }
    if quoted {
        return Err(OpError::new("error.csv_unclosed_quote"));
    }
    if !field.is_empty() || !row.is_empty() {
        row.push(field);
        push_row(&mut rows, row);
    }
    Ok(rows)
}

/// 只有一个空字段的行是空行，不算记录。
fn push_row(rows: &mut Vec<Vec<String>>, row: Vec<String>) {
    if row.len() == 1 && row[0].is_empty() {
        return;
    }
    rows.push(row);
}

fn json_to_csv(value: &Value) -> Result<String, OpError> {
    let Value::Array(items) = value else {
        return Err(OpError::new("error.json_to_csv_shape"));
    };
    let mut objects = Vec::with_capacity(items.len());
    for item in items {
        match item {
            Value::Object(object) => objects.push(object),
            _ => return Err(OpError::new("error.json_to_csv_shape")),
        }
    }

    let mut header: Vec<&str> = Vec::new();
    for object in &objects {
        for key in object.keys() {
            if !header.contains(&key.as_str()) {
                header.push(key);
            }
        }
    }

    let mut out = String::new();
    write_record(&mut out, header.iter().copied());
    for object in &objects {
        let fields: Vec<String> = header
            .iter()
            .map(|key| object.get(*key).map(field_text).unwrap_or_default())
            .collect();
        write_record(&mut out, fields.iter().map(String::as_str));
    }
    Ok(out)
}

fn field_text(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::String(text) => text.clone(),
        Value::Bool(_) | Value::Number(_) => value.to_string(),
        Value::Array(_) | Value::Object(_) => value.to_string(),
    }
}

/// 写一行；含逗号、双引号或换行的字段加引号，双引号写成两个。
fn write_record<'a>(out: &mut String, fields: impl Iterator<Item = &'a str>) {
    for (index, field) in fields.enumerate() {
        if index > 0 {
            out.push(',');
        }
        if field.contains([',', '"', '\n', '\r']) {
            out.push('"');
            out.push_str(&field.replace('"', "\"\""));
            out.push('"');
        } else {
            out.push_str(field);
        }
    }
    out.push('\n');
}

#[cfg(test)]
mod tests {
    use super::{CsvToJson, JsonToCsv};
    use crate::textops::testing::{FixedEnv, replace_text};
    use crate::textops::{OpInput, OpParams, TextOp};

    fn error_key(op: &dyn TextOp, text: &str) -> &'static str {
        let params = OpParams::default();
        let input = OpInput {
            text,
            params: &params,
            env: &FixedEnv,
        };
        op.apply(input).expect_err("op must fail").key
    }

    #[test]
    fn csv_becomes_an_array_of_string_objects() {
        let csv = "id,name,note\n1,张三,\"a, b\"\n2,李四,\"say \"\"hi\"\"\nline 2\"\n";
        let json = replace_text(&CsvToJson, csv);
        let value: serde_json::Value = serde_json::from_str(&json).expect("json");

        assert_eq!(value[0]["id"], "1", "值一律是字符串");
        assert_eq!(value[0]["note"], "a, b");
        assert_eq!(value[1]["note"], "say \"hi\"\nline 2");
        assert!(json.ends_with("]\n"), "结尾换行跟着原文");
        let keys: Vec<_> = value[0].as_object().expect("object").keys().collect();
        assert_eq!(keys, ["id", "name", "note"]);
    }

    #[test]
    fn tabs_short_rows_blank_and_duplicate_headers() {
        let tsv = "a\t\ta\r\n1\t2\t3\t4\r\n5\r\n\r\n";
        let value: serde_json::Value =
            serde_json::from_str(&replace_text(&CsvToJson, tsv)).expect("json");

        assert_eq!(value.as_array().map(Vec::len), Some(2), "空行不算记录");
        assert_eq!(value[0]["a"], "1");
        assert_eq!(value[0]["column_2"], "2");
        assert_eq!(value[0]["a_2"], "3");
        assert_eq!(value[0]["column_4"], "4");
        assert_eq!(value[1]["a_2"], "", "少的字段补空串");
    }

    #[test]
    fn json_objects_become_csv_with_the_union_of_keys() {
        let json = r#"[{"id":1,"name":"a,b"},{"id":2,"tags":["x"],"ok":true,"none":null}]"#;
        assert_eq!(
            replace_text(&JsonToCsv, json),
            "id,name,tags,ok,none\n1,\"a,b\",,,\n2,,\"[\"\"x\"\"]\",true,"
        );
    }

    #[test]
    fn round_trip_keeps_quotes_and_newlines() {
        let csv = "k,v\nx,\"multi\nline \"\"q\"\"\"\n";
        let json = replace_text(&CsvToJson, csv);
        assert_eq!(replace_text(&JsonToCsv, &json), csv);
    }

    #[test]
    fn errors_are_reported() {
        assert_eq!(error_key(&CsvToJson, ""), "error.csv_empty");
        assert_eq!(
            error_key(&CsvToJson, "a\n\"open"),
            "error.csv_unclosed_quote"
        );
        assert_eq!(
            error_key(&JsonToCsv, r#"{"a":1}"#),
            "error.json_to_csv_shape"
        );
        assert_eq!(error_key(&JsonToCsv, "[1,2]"), "error.json_to_csv_shape");
    }
}
