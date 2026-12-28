//! Notelet 内核：与 UI 框架无关的纯逻辑。
//!
//! 依赖方向只能是 `app → shell → core`；本 crate 不得依赖 gpui 或任何 UI 库，
//! 这样换 UI 框架时这一层不动，而且全部逻辑都能用纯单元测试覆盖。

pub mod diff;
pub mod editing;
pub mod fileio;
pub mod i18n;
pub mod imgcache;
pub mod instance;
pub mod language;
pub mod large;
pub mod markdown;
pub mod math;
pub mod md_image;
pub mod mermaid;
pub mod search;
pub mod session;
pub mod settings;
pub mod store;
pub mod textops;
pub mod update;
