//! 手动检查更新：向 GitHub 查最新的正式 Release，和当前版本比较。
//!
//! 只在用户点「检查更新」时请求一次；不带任何标识，不自动检查。
//! `releases/latest` 不返回草稿与预发布，所以尚未发布的版本不会被提示。

use std::time::Duration;

use serde::Deserialize;
use thiserror::Error;
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};

/// 最新正式 Release 的接口。
const LATEST_URL: &str = "https://api.github.com/repos/yanye321/notelet/releases/latest";
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const TOTAL_TIMEOUT: Duration = Duration::from_secs(15);
/// 响应正文上限；Release 的 JSON 通常只有几 KB。
const MAX_BODY_BYTES: u64 = 1024 * 1024;

/// 远端最新的正式版本。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    /// 版本号，已去掉 tag 的 `v` 前缀，如 `0.9.6`。
    pub version: String,
    /// Release 页面地址。
    pub url: String,
}

/// 检查失败的原因。
#[derive(Debug, Error)]
pub enum UpdateError {
    #[error("请求失败：{0}")]
    Request(String),
    #[error("响应无法解析：{0}")]
    Parse(String),
}

#[derive(Deserialize)]
struct ApiRelease {
    tag_name: String,
    html_url: String,
}

/// 查询最新正式版本。阻塞，调用方放在后台线程里。
pub fn fetch_latest() -> Result<Release, UpdateError> {
    let config = ureq::Agent::config_builder()
        .timeout_connect(Some(CONNECT_TIMEOUT))
        .timeout_global(Some(TOTAL_TIMEOUT))
        .user_agent(concat!("Notelet/", env!("CARGO_PKG_VERSION")))
        .tls_config(
            TlsConfig::builder()
                .provider(TlsProvider::NativeTls)
                .root_certs(RootCerts::PlatformVerifier)
                .build(),
        )
        .build();
    let agent: ureq::Agent = config.into();

    let mut response = agent
        .get(LATEST_URL)
        .header("Accept", "application/vnd.github+json")
        .call()
        .map_err(|error| UpdateError::Request(error.to_string()))?;
    let body = response
        .body_mut()
        .with_config()
        .limit(MAX_BODY_BYTES)
        .read_to_string()
        .map_err(|error| UpdateError::Request(error.to_string()))?;

    parse_release(&body)
}

/// 从接口返回的 JSON 里取出版本与页面地址。
pub fn parse_release(json: &str) -> Result<Release, UpdateError> {
    let api: ApiRelease =
        serde_json::from_str(json).map_err(|error| UpdateError::Parse(error.to_string()))?;

    Ok(Release {
        version: api.tag_name.trim().trim_start_matches('v').to_string(),
        url: api.html_url,
    })
}

/// 把 `1.2.3`（可带 `v` 前缀与 `-预发布`、`+构建` 后缀）解析成数字三元组；缺的段按 0，解析不了返回 `None`。
fn parse_version(text: &str) -> Option<(u64, u64, u64)> {
    let core = text.trim().trim_start_matches('v');
    let core = core.split(['-', '+']).next()?;
    let mut parts = core.split('.');
    let mut next = || -> Option<u64> {
        match parts.next() {
            Some(part) => part.parse().ok(),
            None => Some(0),
        }
    };
    let version = (next()?, next()?, next()?);
    if parts.next().is_some() {
        return None;
    }

    Some(version)
}

/// 远端版本是否比当前版本新。任一边解析不了都当作没有更新。
pub fn is_newer(remote: &str, current: &str) -> bool {
    match (parse_version(remote), parse_version(current)) {
        (Some(remote), Some(current)) => remote > current,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_numerically_not_lexically() {
        assert!(is_newer("0.10.0", "0.9.5"));
        assert!(is_newer("v1.0.0", "0.9.9"));
        assert!(is_newer("0.9.6", "0.9.5"));
        assert!(!is_newer("0.9.5", "0.9.5"));
        assert!(!is_newer("0.9.4", "0.9.5"));
    }

    #[test]
    fn unparsable_versions_are_not_updates() {
        assert!(!is_newer("nightly", "0.9.5"));
        assert!(!is_newer("1.2.3.4", "0.9.5"));
        assert!(!is_newer("1.0.0", "x"));
    }

    #[test]
    fn missing_parts_count_as_zero_and_suffixes_are_ignored() {
        assert!(is_newer("1.1", "1.0.9"));
        assert!(!is_newer("1.0-rc1", "1.0.0"));
    }

    #[test]
    fn parses_the_release_json() {
        let json = r#"{"tag_name":"v0.9.6","html_url":"https://github.com/yanye321/notelet/releases/tag/v0.9.6","name":"x"}"#;
        let release = parse_release(json).expect("parse");
        assert_eq!(release.version, "0.9.6");
        assert!(release.url.ends_with("/v0.9.6"));
        assert!(parse_release("{}").is_err());
    }
}
