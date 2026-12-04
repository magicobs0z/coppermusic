//! 传输层：宿主可直接调 `dispatch`，本机 WS/HTTP 提供同样语义的第二种承载。

pub mod channel;
pub mod discovery;
pub mod dispatch;
pub mod events;
mod http;
pub mod methods;
pub mod wire;

pub use http::MAX_IN_FLIGHT;
pub use methods::METHODS;

use player_application::PlayerService;
use player_domain::{ErrorCode, PlayerError, PlayerResult};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::sync::oneshot;

pub struct RpcServer {
    pub addr: SocketAddr,
    pub token: String,
    shutdown: Option<oneshot::Sender<()>>,
    channel: Option<channel::ChannelRuntime>,
}

impl RpcServer {
    /// 绑定 127.0.0.1:0，写 endpoint.json，并把发现信息交给应用层用于封面代理。
    pub async fn start(service: Arc<PlayerService>, data_dir: &Path) -> PlayerResult<Self> {
        let listener =
            tokio::net::TcpListener::bind(SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0))
                .await
                .map_err(|error| {
                    PlayerError::new(ErrorCode::Internal, format!("无法绑定本机端口: {error}"))
                })?;
        let addr = listener.local_addr().map_err(|error| {
            PlayerError::new(ErrorCode::Internal, format!("无法读取本机端口: {error}"))
        })?;
        let token = format!(
            "{}{}",
            uuid::Uuid::new_v4().simple(),
            uuid::Uuid::new_v4().simple()
        );
        let context = http::Context::new(Arc::clone(&service), token.clone());
        let router = http::router(context);
        let (shutdown_tx, shutdown_rx) = oneshot::channel();
        let server = axum::serve(listener, router).with_graceful_shutdown(async move {
            let _ = shutdown_rx.await;
        });
        tokio::spawn(async move {
            let _ = server.await;
        });

        service.set_art_endpoint(
            format!("http://{addr}"),
            token.clone(),
            player_domain::now_epoch_ms() + 24 * 60 * 60 * 1000,
        );
        discovery::write(data_dir, addr.port(), &token)?;

        // 热路径通道失败不阻塞启动：模组通过 `system.endpoint` 看不到 channel 时回退 WS。
        let channel = match player_channel::ChannelServer::create(&token) {
            Ok(server) => {
                let server = Arc::new(server);
                service.set_channel(Some(server.descriptor().clone()));
                Some(channel::start(Arc::clone(&service), server))
            }
            Err(error) => {
                eprintln!("[copper-channel] 创建共享内存通道失败，回退 WebSocket: {error}");
                None
            }
        };

        Ok(Self {
            addr,
            token,
            shutdown: Some(shutdown_tx),
            channel,
        })
    }

    pub fn base_url(&self) -> String {
        format!("http://{}", self.addr)
    }

    pub async fn shutdown(&mut self) {
        if let Some(channel) = self.channel.take() {
            channel.stop();
        }
        if let Some(sender) = self.shutdown.take() {
            let _ = sender.send(());
        }
    }
}

/// 供后端组装根使用：数据目录下的 endpoint.json。
pub fn endpoint_path(data_dir: &Path) -> PathBuf {
    data_dir.join(discovery::ENDPOINT_FILE)
}
