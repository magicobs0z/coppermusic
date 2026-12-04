//! 能力层：平台目录（复用洛雪）、扫码登录与播放链接（移植 DangoMusic）、跨平台容灾。

pub mod aggregate;
pub mod auth;
pub mod cookie;
pub mod http;
pub mod limit;
pub mod provider;
pub mod providers;
pub mod registry;
pub mod resolver;
pub mod sign;

pub use provider::{MusicProvider, PlaylistBundle, QrPollResult, ResolvedUrl};
pub use providers::{Provider, ProviderKind};
pub use registry::ProviderRegistry;
pub use resolver::{resolve_with_timeout, Resolution, Resolver};

/// 把 vendor 里的洛雪 crate 重新导出，供上层做离线解析测试。
pub use lx_core as lx;
