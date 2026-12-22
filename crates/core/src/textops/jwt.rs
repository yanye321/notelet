//! JWT 解码：把 header 与 payload 解成格式化的 JSON，在新标签打开。只解码，不验证签名。
//!
//! 接受前缀 `Bearer `（不分大小写）与首尾空白。`exp`、`iat`、`nbf` 是数字时，另外列出本地时间。

use base64::Engine as _;
use base64::engine::general_purpose::{URL_SAFE, URL_SAFE_NO_PAD};
use chrono::{DateTime, FixedOffset};
use serde_json::{Map, Value};

use super::{InputTrim, OpCategory, OpError, OpInput, OpOutput, OpResult, OpScope, TextOp};

/// 附带可读时间的声明，按 RFC 7519 是秒级时间戳。
const TIME_CLAIMS: [&str; 3] = ["exp", "iat", "nbf"];

/// 解码 JWT。
pub struct JwtDecode;

impl TextOp for JwtDecode {
    fn id(&self) -> &'static str {
        "jwt_decode"
    }

    fn input_trim(&self) -> InputTrim {
        InputTrim::Token
    }

    fn label_key(&self) -> &'static str {
        "op.jwt_decode"
    }

    fn category(&self) -> OpCategory {
        OpCategory::Encode
    }

    fn scope(&self) -> OpScope {
        OpScope::Line
    }

    fn output_language(&self) -> Option<&'static str> {
        Some("json")
    }

    fn apply(&self, input: OpInput<'_>) -> OpResult {
        let decoded = decode(input.text, input.env.local_offset())?;
        let text = serde_json::to_string_pretty(&decoded)
            .map_err(|_| OpError::new("error.invalid_jwt"))?;
        Ok(OpOutput::NewTab {
            text: text + "\n",
            language: Some("json".to_string()),
        })
    }
}

/// 解出 `{ "header": …, "payload": …, "times": … }`；没有时间声明时不带 `times`。
fn decode(text: &str, offset: FixedOffset) -> Result<Value, OpError> {
    let token = strip_bearer(text.trim());
    let parts: Vec<&str> = token.split('.').collect();
    // JWS 紧凑格式是三段；五段的是 JWE，内容加密了，解不出来。
    match parts.len() {
        3 => {}
        5 => return Err(OpError::new("error.jwt_encrypted")),
        _ => return Err(OpError::new("error.invalid_jwt")),
    }

    let header = decode_part(parts[0])?;
    if !header.is_object() {
        return Err(OpError::new("error.invalid_jwt"));
    }
    let payload = decode_part(parts[1])?;

    let mut out = Map::new();
    let times = readable_times(&payload, offset);
    out.insert("header".into(), header);
    out.insert("payload".into(), payload);
    if !times.is_empty() {
        out.insert("times".into(), Value::Object(times));
    }
    Ok(Value::Object(out))
}

fn strip_bearer(token: &str) -> &str {
    const PREFIX: &str = "bearer ";
    match token.get(..PREFIX.len()) {
        Some(head) if head.eq_ignore_ascii_case(PREFIX) => token[PREFIX.len()..].trim_start(),
        _ => token,
    }
}

/// 一段 base64url（有无 `=` 填充都接受）解成 JSON。
fn decode_part(part: &str) -> Result<Value, OpError> {
    let bytes = URL_SAFE_NO_PAD
        .decode(part)
        .or_else(|_| URL_SAFE.decode(part))
        .map_err(|_| OpError::new("error.invalid_jwt"))?;
    serde_json::from_slice(&bytes).map_err(|_| OpError::new("error.invalid_jwt"))
}

/// `exp`、`iat`、`nbf` 的本地时间，如 `2026-12-21 10:41:24 +08:00`。
fn readable_times(payload: &Value, offset: FixedOffset) -> Map<String, Value> {
    let mut times = Map::new();
    for claim in TIME_CLAIMS {
        let Some(seconds) = payload.get(claim).and_then(Value::as_i64) else {
            continue;
        };
        let Some(time) = DateTime::from_timestamp(seconds, 0) else {
            continue;
        };
        let local = time.with_timezone(&offset);
        times.insert(
            claim.to_string(),
            Value::String(local.format("%Y-%m-%d %H:%M:%S %:z").to_string()),
        );
    }
    times
}

#[cfg(test)]
mod tests {
    use base64::Engine as _;
    use base64::engine::general_purpose::URL_SAFE_NO_PAD;

    use super::JwtDecode;
    use crate::textops::testing::FixedEnv;
    use crate::textops::{OpInput, OpOutput, OpParams, TextOp};

    fn token(header: &str, payload: &str) -> String {
        format!(
            "{}.{}.sig",
            URL_SAFE_NO_PAD.encode(header),
            URL_SAFE_NO_PAD.encode(payload)
        )
    }

    fn run(text: &str) -> Result<String, &'static str> {
        let params = OpParams::default();
        let input = OpInput {
            text,
            params: &params,
            env: &FixedEnv,
        };
        match JwtDecode.apply(input) {
            Ok(OpOutput::NewTab { text, language }) => {
                assert_eq!(language.as_deref(), Some("json"));
                Ok(text)
            }
            Ok(other) => panic!("unexpected output: {other:?}"),
            Err(error) => Err(error.key),
        }
    }

    #[test]
    fn decodes_header_payload_and_readable_times() {
        let jwt = token(
            r#"{"alg":"HS256","typ":"JWT"}"#,
            r#"{"sub":"42","name":"张三","exp":1700000000}"#,
        );
        let out = run(&format!("  Bearer {jwt}\n")).expect("decode");
        let value: serde_json::Value = serde_json::from_str(&out).expect("json");

        assert_eq!(value["header"]["alg"], "HS256");
        assert_eq!(value["payload"]["name"], "张三");
        // FixedEnv 的时区是 +08:00。
        assert_eq!(value["times"]["exp"], "2023-11-15 06:13:20 +08:00");
        // key 保持原有顺序。
        let keys: Vec<_> = value["payload"]
            .as_object()
            .expect("object")
            .keys()
            .collect();
        assert_eq!(keys, ["sub", "name", "exp"]);
    }

    #[test]
    fn tokens_without_time_claims_have_no_times() {
        let out = run(&token(r#"{"alg":"none"}"#, r#"{"a":1}"#)).expect("decode");
        assert!(!out.contains("\"times\""));
    }

    #[test]
    fn rejects_malformed_and_encrypted_tokens() {
        assert_eq!(run("not a jwt"), Err("error.invalid_jwt"));
        assert_eq!(run("a.b.c"), Err("error.invalid_jwt"));
        assert_eq!(run("a.b.c.d.e"), Err("error.jwt_encrypted"));
    }
}
