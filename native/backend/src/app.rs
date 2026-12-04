use player_application::{GameInjector, PlayerService, PlayerResult};
use player_rpc::RpcServer;
use std::path::PathBuf;
use std::sync::Arc;

/// 组装根：应用服务 + 本机 WS/HTTP。
pub struct App {
    pub service: Arc<PlayerService>,
    pub rpc: RpcServer,
}

impl App {
    pub async fn start(
        data_dir: PathBuf,
        injector: Arc<dyn GameInjector>,
    ) -> PlayerResult<Self> {
        let service = Arc::new(PlayerService::new(data_dir.clone(), injector)?);
        let rpc = RpcServer::start(Arc::clone(&service), &data_dir).await?;
        Ok(Self { service, rpc })
    }

    pub async fn shutdown(&mut self) {
        self.rpc.shutdown().await;
    }
}
