use async_trait::async_trait;
use player_domain::{ErrorCode, ModRegistration, ModStatus, PlayerError, PlayerResult};

/// 由宿主进程实现：通过 `game.inject.*` HostRequest 登记模块自带的游戏内模组。
#[async_trait]
pub trait GameInjector: Send + Sync {
    async fn register(&self) -> PlayerResult<ModRegistration>;
    async fn unregister(&self) -> PlayerResult<ModRegistration>;
    fn status(&self) -> ModStatus;
}

/// 无宿主（本机 WS / 测试）时的实现，明确回报宿主不支持。
pub struct NoopInjector;

#[async_trait]
impl GameInjector for NoopInjector {
    async fn register(&self) -> PlayerResult<ModRegistration> {
        Err(PlayerError::new(
            ErrorCode::HostUnsupported,
            "当前宿主不支持 game:inject",
        ))
    }

    async fn unregister(&self) -> PlayerResult<ModRegistration> {
        Err(PlayerError::new(
            ErrorCode::HostUnsupported,
            "当前宿主不支持 game:inject",
        ))
    }

    fn status(&self) -> ModStatus {
        ModStatus {
            supported: false,
            registered: false,
            mod_version: None,
            platform: None,
            last_error: Some("当前宿主不支持 game:inject".into()),
        }
    }
}
