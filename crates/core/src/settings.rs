//! 设置模型。所有字段都有默认值，旧版本设置文件缺少字段时直接取默认值。

use serde::{Deserialize, Serialize};

/// 主题。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Theme {
    /// 跟随系统。
    #[default]
    System,
    Light,
    Dark,
}

/// 用户设置。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "snake_case")]
pub struct Settings {
    /// 界面语言：`zh-CN` 或 `en-US`；为空表示跟随系统，由 [`crate::i18n::resolve`] 决定实际语言。
    pub locale: String,
    pub theme: Theme,
    /// 等宽字体；留空使用系统默认。
    pub font_family: String,
    pub font_size: f32,
    /// 行高倍数。
    pub line_height: f32,
    pub tab_size: u8,
    pub soft_wrap: bool,
    pub show_whitespace: bool,
    /// 自动保存防抖时间，毫秒。
    pub autosave_ms: u64,
    /// 是否持久化草稿；关闭后退出即丢弃，适合处理敏感内容。
    pub persist_drafts: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            locale: String::new(),
            theme: Theme::System,
            font_family: String::new(),
            font_size: 14.0,
            line_height: 1.5,
            tab_size: 4,
            soft_wrap: false,
            show_whitespace: false,
            autosave_ms: 500,
            persist_drafts: true,
        }
    }
}

impl Settings {
    /// 从 JSON 文本恢复；缺失字段取默认值。
    pub fn from_json(json: &str) -> serde_json::Result<Self> {
        serde_json::from_str(json)
    }

    pub fn to_json(&self) -> serde_json::Result<String> {
        serde_json::to_string(self)
    }
}

#[cfg(test)]
mod tests {
    use super::{Settings, Theme};

    #[test]
    fn empty_json_gives_defaults() {
        let settings = Settings::from_json("{}").expect("deserialize");
        assert_eq!(settings, Settings::default());
        assert!(settings.locale.is_empty(), "默认跟随系统语言");
        assert_eq!(settings.theme, Theme::System);
        assert_eq!(settings.autosave_ms, 500);
    }

    #[test]
    fn round_trip_keeps_values() {
        let settings = Settings {
            theme: Theme::Dark,
            font_size: 13.5,
            persist_drafts: false,
            ..Settings::default()
        };

        let json = settings.to_json().expect("serialize");
        assert_eq!(Settings::from_json(&json).expect("deserialize"), settings);
        assert!(json.contains("\"theme\":\"dark\""));
    }
}
