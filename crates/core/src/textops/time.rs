//! 时间算子：时间戳与可读时间互转，结果显示在状态栏，不改文本。
//!
//! - 输入是整数：按位数识别秒 / 毫秒 / 微秒，显示本地时间、UTC 与 ISO 8601；
//! - 输入是时间：接受 RFC 3339 / ISO 8601（带时区），以及不带时区的
//!   `YYYY-MM-DD HH:MM:SS[.fff]`、`YYYY-MM-DDTHH:MM:SS[.fff]`、`YYYY-MM-DD`（按本地时区解释），
//!   显示秒与毫秒时间戳。
//!
//! 另有插入当前时间（格式取自 [`OpParams::time_format`](super::OpParams::time_format)）与插入时间戳。

use chrono::format::{Item, StrftimeItems};
use chrono::{DateTime, FixedOffset, NaiveDate, NaiveDateTime, TimeZone as _, Utc};

use super::{
    InputTrim, OpCategory, OpError, OpInput, OpOutput, OpResult, OpScope, ReportItem, TextOp,
};

/// 插入时间的默认格式：ISO 8601，带本地时区，如 `2026-12-21T10:41:24+08:00`。
pub const TIME_FORMAT_ISO: &str = "%Y-%m-%dT%H:%M:%S%:z";
/// 插入时间的另一种预设：`2026-12-21 10:41:24`。
pub const TIME_FORMAT_DATETIME: &str = "%Y-%m-%d %H:%M:%S";

/// 按 strftime 写法的格式串格式化本地时间；格式串有误时返回 `None`。空串按 ISO 8601。
pub fn format_local_time(time: DateTime<FixedOffset>, pattern: &str) -> Option<String> {
    let pattern = if pattern.trim().is_empty() {
        TIME_FORMAT_ISO
    } else {
        pattern
    };
    // 有误的格式串在 `to_string` 时才报错（并 panic），先检查一遍。
    if StrftimeItems::new(pattern).any(|item| matches!(item, Item::Error)) {
        return None;
    }
    Some(
        time.format_with_items(StrftimeItems::new(pattern))
            .to_string(),
    )
}

/// 时间戳的单位。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Unit {
    Seconds,
    Millis,
    Micros,
}

impl Unit {
    fn label_key(self) -> &'static str {
        match self {
            Self::Seconds => "report.unit_seconds",
            Self::Millis => "report.unit_millis",
            Self::Micros => "report.unit_micros",
        }
    }
}

/// 按数值大小识别单位：秒级时间戳到 5138 年也不超过 11 位。
fn detect_unit(value: i64) -> Option<Unit> {
    match value.unsigned_abs() {
        0..100_000_000_000 => Some(Unit::Seconds),
        100_000_000_000..100_000_000_000_000 => Some(Unit::Millis),
        100_000_000_000_000..100_000_000_000_000_000 => Some(Unit::Micros),
        _ => None,
    }
}

fn from_timestamp(value: i64, unit: Unit) -> Option<DateTime<Utc>> {
    match unit {
        Unit::Seconds => DateTime::from_timestamp(value, 0),
        Unit::Millis => DateTime::from_timestamp_millis(value),
        Unit::Micros => DateTime::from_timestamp_micros(value),
    }
}

fn item(key: &'static str, value: impl Into<String>) -> ReportItem {
    ReportItem {
        key,
        value: value.into(),
    }
}

fn describe_timestamp(value: i64, offset: FixedOffset) -> Result<Vec<ReportItem>, OpError> {
    let unit = detect_unit(value).ok_or_else(|| OpError::new("error.timestamp_out_of_range"))?;
    let time =
        from_timestamp(value, unit).ok_or_else(|| OpError::new("error.timestamp_out_of_range"))?;
    let local = time.with_timezone(&offset);

    Ok(vec![
        item(unit.label_key(), value.to_string()),
        item(
            "report.local_time",
            local.format("%Y-%m-%d %H:%M:%S%.3f %:z").to_string(),
        ),
        item(
            "report.utc_time",
            time.format("%Y-%m-%d %H:%M:%S%.3f").to_string(),
        ),
        item("report.iso8601", local.to_rfc3339()),
    ])
}

/// 解析可读时间；不带时区的按 `offset` 解释。
fn parse_time(text: &str, offset: FixedOffset) -> Option<DateTime<Utc>> {
    if let Ok(time) = DateTime::parse_from_rfc3339(text) {
        return Some(time.with_timezone(&Utc));
    }

    let naive = [
        "%Y-%m-%d %H:%M:%S%.f",
        "%Y-%m-%dT%H:%M:%S%.f",
        "%Y/%m/%d %H:%M:%S%.f",
    ]
    .iter()
    .find_map(|format| NaiveDateTime::parse_from_str(text, format).ok())
    .or_else(|| {
        NaiveDate::parse_from_str(text, "%Y-%m-%d")
            .ok()
            .and_then(|date| date.and_hms_opt(0, 0, 0))
    })?;
    offset
        .from_local_datetime(&naive)
        .single()
        .map(|time| time.with_timezone(&Utc))
}

/// 时间戳与可读时间互转。
pub struct Timestamp;

impl TextOp for Timestamp {
    fn id(&self) -> &'static str {
        "timestamp"
    }

    fn input_trim(&self) -> InputTrim {
        InputTrim::Structured
    }

    fn report_replaces_input(&self) -> bool {
        true
    }

    fn label_key(&self) -> &'static str {
        "op.timestamp"
    }

    fn category(&self) -> OpCategory {
        OpCategory::Time
    }

    fn scope(&self) -> OpScope {
        OpScope::Line
    }

    fn apply(&self, input: OpInput<'_>) -> OpResult {
        let text = input.text.trim();
        let offset = input.env.local_offset();

        let items = if let Ok(value) = text.parse::<i64>() {
            describe_timestamp(value, offset)?
        } else {
            let time = parse_time(text, offset).ok_or_else(|| OpError::new("error.not_a_time"))?;
            vec![
                item("report.unit_seconds", time.timestamp().to_string()),
                item("report.unit_millis", time.timestamp_millis().to_string()),
                item(
                    "report.utc_time",
                    time.format("%Y-%m-%d %H:%M:%S%.3f").to_string(),
                ),
            ]
        };
        Ok(OpOutput::Report { items })
    }
}

/// 在光标处插入当前时间。
pub struct InsertNow;

impl TextOp for InsertNow {
    fn id(&self) -> &'static str {
        "insert_now"
    }

    fn label_key(&self) -> &'static str {
        "op.insert_now"
    }

    fn category(&self) -> OpCategory {
        OpCategory::Time
    }

    fn scope(&self) -> OpScope {
        OpScope::Cursor
    }

    fn apply(&self, input: OpInput<'_>) -> OpResult {
        let now = input.env.now().with_timezone(&input.env.local_offset());
        let text = format_local_time(now, &input.params.time_format)
            .ok_or_else(|| OpError::new("error.invalid_time_format"))?;
        Ok(OpOutput::Insert { text })
    }
}

/// 「插入时间…」：先弹格式浮窗，确认后由浮窗按选定的格式调 [InsertNow]。直接执行时与 [InsertNow] 相同。
pub struct InsertNowCustom;

impl TextOp for InsertNowCustom {
    fn id(&self) -> &'static str {
        "insert_now_custom"
    }

    fn label_key(&self) -> &'static str {
        "op.insert_now_custom"
    }

    fn category(&self) -> OpCategory {
        OpCategory::Time
    }

    fn scope(&self) -> OpScope {
        OpScope::Cursor
    }

    fn apply(&self, input: OpInput<'_>) -> OpResult {
        InsertNow.apply(input)
    }
}

/// 在光标处插入当前的秒级时间戳。
pub struct InsertTimestamp;

impl TextOp for InsertTimestamp {
    fn id(&self) -> &'static str {
        "insert_timestamp"
    }

    fn label_key(&self) -> &'static str {
        "op.insert_timestamp"
    }

    fn category(&self) -> OpCategory {
        OpCategory::Time
    }

    fn scope(&self) -> OpScope {
        OpScope::Cursor
    }

    fn apply(&self, input: OpInput<'_>) -> OpResult {
        Ok(OpOutput::Insert {
            text: input.env.now().timestamp().to_string(),
        })
    }
}

/// 在光标处插入当前的毫秒级时间戳。
pub struct InsertTimestampMillis;

impl TextOp for InsertTimestampMillis {
    fn id(&self) -> &'static str {
        "insert_timestamp_millis"
    }

    fn label_key(&self) -> &'static str {
        "op.insert_timestamp_millis"
    }

    fn category(&self) -> OpCategory {
        OpCategory::Time
    }

    fn scope(&self) -> OpScope {
        OpScope::Cursor
    }

    fn apply(&self, input: OpInput<'_>) -> OpResult {
        Ok(OpOutput::Insert {
            text: input.env.now().timestamp_millis().to_string(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{
        InsertNow, InsertTimestamp, InsertTimestampMillis, TIME_FORMAT_DATETIME, Timestamp,
    };
    use crate::textops::testing::FixedEnv;
    use crate::textops::{OpInput, OpOutput, OpParams, ReportItem, TextOp};

    fn report(text: &str) -> Vec<ReportItem> {
        let output = Timestamp
            .apply(OpInput {
                text,
                params: &OpParams::default(),
                env: &FixedEnv,
            })
            .expect("valid");
        match output {
            OpOutput::Report { items } => items,
            other => panic!("unexpected output: {other:?}"),
        }
    }

    fn value<'a>(items: &'a [ReportItem], key: &str) -> &'a str {
        &items.iter().find(|item| item.key == key).expect(key).value
    }

    #[test]
    fn detects_seconds_millis_and_micros() {
        // FixedEnv 的本地时区是 +08:00。
        for (input, unit) in [
            ("1700000000", "report.unit_seconds"),
            ("1700000000000", "report.unit_millis"),
            ("1700000000000000", "report.unit_micros"),
        ] {
            let items = report(input);
            assert_eq!(value(&items, unit), input, "识别出的单位作为第一项的标签");
            assert_eq!(value(&items, "report.utc_time"), "2023-11-14 22:13:20.000");
            assert_eq!(
                value(&items, "report.local_time"),
                "2023-11-15 06:13:20.000 +08:00"
            );
            assert_eq!(value(&items, "report.iso8601"), "2023-11-15T06:13:20+08:00");
        }
    }

    #[test]
    fn parses_readable_times_back_to_timestamps() {
        let items = report(" 2023-11-15 06:13:20 ");
        assert_eq!(value(&items, "report.unit_seconds"), "1700000000");
        assert_eq!(value(&items, "report.unit_millis"), "1700000000000");

        let items = report("2023-11-14T22:13:20.5Z");
        assert_eq!(value(&items, "report.unit_millis"), "1700000000500");

        let items = report("2023-11-15");
        assert_eq!(value(&items, "report.unit_seconds"), "1699977600");
    }

    fn inserted(op: &dyn TextOp, time_format: &str) -> Result<String, String> {
        let params = OpParams {
            time_format: time_format.to_string(),
            ..OpParams::default()
        };
        let output = op
            .apply(OpInput {
                text: "",
                params: &params,
                env: &FixedEnv,
            })
            .map_err(|error| error.key.to_string())?;
        match output {
            OpOutput::Insert { text } => Ok(text),
            other => panic!("unexpected output: {other:?}"),
        }
    }

    #[test]
    fn inserts_the_current_time_in_the_chosen_format() {
        assert_eq!(
            inserted(&InsertNow, &OpParams::default().time_format).as_deref(),
            Ok("2023-11-15T06:13:20+08:00")
        );
        assert_eq!(
            inserted(&InsertNow, TIME_FORMAT_DATETIME).as_deref(),
            Ok("2023-11-15 06:13:20")
        );
        assert_eq!(
            inserted(&InsertNow, "%Y年%m月%d日").as_deref(),
            Ok("2023年11月15日")
        );
        assert_eq!(
            inserted(&InsertNow, "%Q"),
            Err(String::from("error.invalid_time_format"))
        );
    }

    #[test]
    fn inserts_timestamps() {
        assert_eq!(inserted(&InsertTimestamp, "").as_deref(), Ok("1700000000"));
        assert_eq!(
            inserted(&InsertTimestampMillis, "").as_deref(),
            Ok("1700000000000")
        );
    }

    #[test]
    fn rejects_garbage() {
        let error = Timestamp
            .apply(OpInput {
                text: "yesterday",
                params: &OpParams::default(),
                env: &FixedEnv,
            })
            .expect_err("invalid");
        assert_eq!(error.key, "error.not_a_time");
    }
}
