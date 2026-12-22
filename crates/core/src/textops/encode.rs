//! 编码算子：URL、Base64、HTML 实体的编码与解码。

use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD, URL_SAFE, URL_SAFE_NO_PAD};
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, percent_decode_str, utf8_percent_encode};

use super::{InputTrim, OpCategory, OpError, OpInput, OpOutput, OpResult, OpScope, TextOp};

/// URL 组件编码时保留的字符：RFC 3986 的 unreserved（字母、数字、`-` `.` `_` `~`）。
const COMPONENT: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'.')
    .remove(b'_')
    .remove(b'~');

macro_rules! selection_op {
    ($name:ident, $id:literal, $key:literal, $apply:expr) => {
        selection_op!($name, $id, $key, $apply, panel: false, trim: None);
    };
    ($name:ident, $id:literal, $key:literal, $apply:expr, panel: $panel:literal, trim: $trim:ident) => {
        pub struct $name;

        impl TextOp for $name {
            fn id(&self) -> &'static str {
                $id
            }

            fn label_key(&self) -> &'static str {
                $key
            }

            fn category(&self) -> OpCategory {
                OpCategory::Encode
            }

            fn scope(&self) -> OpScope {
                OpScope::Selection
            }

            fn panel_for_partial(&self) -> bool {
                $panel
            }

            fn input_trim(&self) -> InputTrim {
                InputTrim::$trim
            }

            fn apply(&self, input: OpInput<'_>) -> OpResult {
                let f: fn(&str) -> Result<String, OpError> = $apply;
                f(input.text).map(OpOutput::replace)
            }
        }
    };
}

fn url_encode(text: &str) -> Result<String, OpError> {
    Ok(utf8_percent_encode(text, COMPONENT).to_string())
}

/// 解码 `%XX`。`+` 原样保留：它只在表单编码里代表空格。
fn url_decode(text: &str) -> Result<String, OpError> {
    percent_decode_str(text)
        .decode_utf8()
        .map(|text| text.into_owned())
        .map_err(|_| OpError::new("error.decoded_not_utf8"))
}

fn base64_encode(text: &str) -> Result<String, OpError> {
    Ok(STANDARD.encode(text))
}

/// 解码 Base64：标准与 URL 安全两种字母表、有无 `=` 填充都接受，忽略空白与换行。
fn base64_decode(text: &str) -> Result<String, OpError> {
    let compact: String = text.chars().filter(|ch| !ch.is_whitespace()).collect();
    let bytes = [STANDARD, STANDARD_NO_PAD, URL_SAFE, URL_SAFE_NO_PAD]
        .iter()
        .find_map(|engine| engine.decode(&compact).ok())
        .ok_or_else(|| OpError::new("error.invalid_base64"))?;
    String::from_utf8(bytes).map_err(|_| OpError::new("error.decoded_not_utf8"))
}

/// 转义 `&` `<` `>` `"` `'`，结果可以放进 HTML 正文与属性值。
fn html_encode(text: &str) -> Result<String, OpError> {
    Ok(html_escape::encode_safe(text).into_owned())
}

/// 解码命名实体与数字实体，认不出的原样保留。
fn html_decode(text: &str) -> Result<String, OpError> {
    Ok(html_escape::decode_html_entities(text).into_owned())
}

selection_op!(UrlEncode, "url_encode", "op.url_encode", url_encode);
selection_op!(
    UrlDecode,
    "url_decode",
    "op.url_decode",
    url_decode,
    panel: false,
    trim: Token
);
selection_op!(
    Base64Encode,
    "base64_encode",
    "op.base64_encode",
    base64_encode,
    panel: true,
    trim: None
);
selection_op!(
    Base64Decode,
    "base64_decode",
    "op.base64_decode",
    base64_decode,
    panel: true,
    trim: Token
);
selection_op!(HtmlEncode, "html_encode", "op.html_encode", html_encode);
selection_op!(HtmlDecode, "html_decode", "op.html_decode", html_decode);

#[cfg(test)]
mod tests {
    use super::{Base64Decode, Base64Encode, HtmlDecode, HtmlEncode, UrlDecode, UrlEncode};
    use crate::textops::testing::{FixedEnv, replace_text as run};
    use crate::textops::{OpInput, OpParams, TextOp};

    fn error_key(op: &dyn TextOp, text: &str) -> &'static str {
        op.apply(OpInput {
            text,
            params: &OpParams::default(),
            env: &FixedEnv,
        })
        .expect_err("must fail")
        .key
    }

    #[test]
    fn url_round_trip_keeps_unreserved_and_utf8() {
        let raw = "a b&c=中文/~-._";
        let encoded = run(&UrlEncode, raw);
        assert_eq!(encoded, "a%20b%26c%3D%E4%B8%AD%E6%96%87%2F~-._");
        assert_eq!(run(&UrlDecode, &encoded), raw);
    }

    #[test]
    fn url_decode_keeps_plus_and_rejects_bad_utf8() {
        assert_eq!(run(&UrlDecode, "a+b%2Bc"), "a+b+c");
        assert_eq!(error_key(&UrlDecode, "%FF"), "error.decoded_not_utf8");
    }

    #[test]
    fn base64_round_trip_and_lenient_decode() {
        assert_eq!(run(&Base64Encode, "中文 ok?"), "5Lit5paHIG9rPw==");
        assert_eq!(run(&Base64Decode, "5Lit5paHIG9rPw=="), "中文 ok?");
        assert_eq!(run(&Base64Decode, "5Lit5paH\nIG9rPw"), "中文 ok?");
        assert_eq!(run(&Base64Decode, "PDw_Pz4-"), "<<??>>");
    }

    #[test]
    fn base64_decode_errors() {
        assert_eq!(
            error_key(&Base64Decode, "not base64!"),
            "error.invalid_base64"
        );
        assert_eq!(error_key(&Base64Decode, "/w=="), "error.decoded_not_utf8");
    }

    #[test]
    fn html_round_trip() {
        let raw = r#"<a href="x">Tom & 'Jerry'</a>"#;
        let encoded = run(&HtmlEncode, raw);
        assert!(!encoded.contains('<') && !encoded.contains('"'));
        assert_eq!(run(&HtmlDecode, &encoded), raw);
        assert_eq!(
            run(&HtmlDecode, "&copy; &#20013; &unknown;"),
            "© 中 &unknown;"
        );
    }
}
