//! 生成与统计：UUID v4 / v7、随机字符串、行数 / 字符数 / 字节数统计。

use uuid::Builder;

use super::{OpCategory, OpEnv, OpError, OpInput, OpOutput, OpResult, OpScope, ReportItem, TextOp};

/// 随机字符串的默认长度。
const RANDOM_STRING_LEN: usize = 16;

/// 随机字符串的字母表：大小写字母与数字。
const ALPHANUMERIC: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";

fn random_bytes<const N: usize>(env: &dyn OpEnv) -> Result<[u8; N], OpError> {
    let mut bytes = [0u8; N];
    env.fill_random(&mut bytes)?;
    Ok(bytes)
}

/// 生成 UUID v4，插入光标处。
pub struct UuidV4;

impl TextOp for UuidV4 {
    fn id(&self) -> &'static str {
        "uuid_v4"
    }

    fn label_key(&self) -> &'static str {
        "op.uuid_v4"
    }

    fn category(&self) -> OpCategory {
        OpCategory::Generate
    }

    fn scope(&self) -> OpScope {
        OpScope::Cursor
    }

    fn apply(&self, input: OpInput<'_>) -> OpResult {
        let uuid = Builder::from_random_bytes(random_bytes(input.env)?).into_uuid();
        Ok(OpOutput::Insert {
            text: uuid.hyphenated().to_string(),
        })
    }
}

/// 生成 UUID v7（按时间排序），插入光标处。
pub struct UuidV7;

impl TextOp for UuidV7 {
    fn id(&self) -> &'static str {
        "uuid_v7"
    }

    fn label_key(&self) -> &'static str {
        "op.uuid_v7"
    }

    fn category(&self) -> OpCategory {
        OpCategory::Generate
    }

    fn scope(&self) -> OpScope {
        OpScope::Cursor
    }

    fn apply(&self, input: OpInput<'_>) -> OpResult {
        let millis = u64::try_from(input.env.now().timestamp_millis())
            .map_err(|_| OpError::new("error.invalid_input"))?;
        let random: [u8; 10] = random_bytes(input.env)?;
        let uuid = Builder::from_unix_timestamp_millis(millis, &random).into_uuid();
        Ok(OpOutput::Insert {
            text: uuid.hyphenated().to_string(),
        })
    }
}

/// 生成 16 位字母数字随机串，插入光标处。
pub struct RandomString;

impl TextOp for RandomString {
    fn id(&self) -> &'static str {
        "random_string"
    }

    fn label_key(&self) -> &'static str {
        "op.random_string"
    }

    fn category(&self) -> OpCategory {
        OpCategory::Generate
    }

    fn scope(&self) -> OpScope {
        OpScope::Cursor
    }

    fn apply(&self, input: OpInput<'_>) -> OpResult {
        // 拒绝采样：丢掉 248 及以上的字节，保证 62 个字符等概率（248 = 62 × 4）。
        let limit = (256 / ALPHANUMERIC.len() * ALPHANUMERIC.len()) as u8;
        let mut text = String::with_capacity(RANDOM_STRING_LEN);
        while text.len() < RANDOM_STRING_LEN {
            let batch: [u8; 32] = random_bytes(input.env)?;
            for byte in batch {
                if byte < limit && text.len() < RANDOM_STRING_LEN {
                    text.push(char::from(
                        ALPHANUMERIC[usize::from(byte) % ALPHANUMERIC.len()],
                    ));
                }
            }
        }
        Ok(OpOutput::Insert { text })
    }
}

/// 统计行数、字符数、字节数，显示在状态栏。
pub struct Stats;

impl TextOp for Stats {
    fn id(&self) -> &'static str {
        "stats"
    }

    fn label_key(&self) -> &'static str {
        "op.stats"
    }

    fn category(&self) -> OpCategory {
        OpCategory::Generate
    }

    fn scope(&self) -> OpScope {
        OpScope::Document
    }

    fn apply(&self, input: OpInput<'_>) -> OpResult {
        let text = input.text;
        let lines = if text.is_empty() {
            0
        } else {
            text.split('\n').count() - usize::from(text.ends_with('\n'))
        };

        Ok(OpOutput::Report {
            items: vec![
                ReportItem {
                    key: "report.lines",
                    value: lines.to_string(),
                },
                ReportItem {
                    key: "report.chars",
                    value: text.chars().count().to_string(),
                },
                ReportItem {
                    key: "report.bytes",
                    value: text.len().to_string(),
                },
            ],
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{RandomString, Stats, UuidV4, UuidV7};
    use crate::textops::testing::FixedEnv;
    use crate::textops::{OpInput, OpOutput, OpParams, SystemEnv, TextOp};

    fn run(op: &dyn TextOp, text: &str, env: &dyn crate::textops::OpEnv) -> OpOutput {
        op.apply(OpInput {
            text,
            params: &OpParams::default(),
            env,
        })
        .expect("op must succeed")
    }

    fn inserted(output: OpOutput) -> String {
        match output {
            OpOutput::Insert { text } => text,
            other => panic!("unexpected output: {other:?}"),
        }
    }

    #[test]
    fn uuids_have_the_right_version() {
        let v4 = uuid::Uuid::parse_str(&inserted(run(&UuidV4, "", &SystemEnv))).expect("v4");
        assert_eq!(v4.get_version_num(), 4);

        let v7 = uuid::Uuid::parse_str(&inserted(run(&UuidV7, "", &FixedEnv))).expect("v7");
        assert_eq!(v7.get_version_num(), 7);
        // FixedEnv 的时间是 1700000000 秒。
        let (seconds, _) = v7.get_timestamp().expect("timestamp").to_unix();
        assert_eq!(seconds, 1_700_000_000);
    }

    #[test]
    fn random_string_is_alphanumeric_and_varies() {
        let a = inserted(run(&RandomString, "", &SystemEnv));
        let b = inserted(run(&RandomString, "", &SystemEnv));
        assert_eq!(a.len(), 16);
        assert!(a.chars().all(|ch| ch.is_ascii_alphanumeric()));
        assert_ne!(a, b);
    }

    #[test]
    fn stats_count_lines_chars_and_bytes() {
        let OpOutput::Report { items } = run(&Stats, "中文\nab\n", &FixedEnv) else {
            panic!("expected report");
        };
        let values: Vec<_> = items.iter().map(|item| item.value.as_str()).collect();
        assert_eq!(values, ["2", "6", "10"]);

        let OpOutput::Report { items } = run(&Stats, "", &FixedEnv) else {
            panic!("expected report");
        };
        assert_eq!(items[0].value, "0");
    }
}
