//! 组装根：把应用服务与本机服务一起启动，退出时有序关闭。

use player_application::PlayerService;
use player_domain::PlayerResult;
use player_rpc::RpcServer;
use std::path::Path;
use std::sync::Arc;

pub struct App {
    pub rpc: RpcServer,
}

impl App {
    /// 起 WS/HTTP、写 endpoint.json，并把封面代理地址交给应用层。
    pub async fn start(service: Arc<PlayerService>, data_dir: &Path) -> PlayerResult<Self> {
        let rpc = RpcServer::start(service, data_dir).await?;
        Ok(Self { rpc })
    }

    pub async fn shutdown(mut self) {
        self.rpc.shutdown().await;
    }
}
