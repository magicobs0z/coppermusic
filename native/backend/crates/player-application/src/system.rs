use crate::service::{platform_id, PlayerService};
use player_domain::{ChannelDescriptor, ModRegistration, ModStatus, PlayerResult, ProviderInfo};
use serde::{Deserialize, Serialize};

pub const RPC_VERSION: u32 = 1;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HelloFeatures {
    pub backend: bool,
    pub websocket: bool,
    pub local_http: bool,
    pub audio_output: bool,
    pub game_inject: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HelloResponse {
    pub backend_version: String,
    pub rpc_version: u32,
    pub platform: String,
    pub providers: Vec<ProviderInfo>,
    pub features: HelloFeatures,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EndpointInfo {
    pub ws_url: String,
    pub token: String,
    pub expires_at_epoch_ms: u64,
    /// 共享内存快速通道；创建失败时省略，模组回退 WebSocket。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel: Option<ChannelDescriptor>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Diagnostics {
    pub data_dir: String,
    pub db_version: u64,
    pub cache_bytes: u64,
    pub uptime_ms: u64,
}

impl PlayerService {
    pub fn hello(&self) -> HelloResponse {
        let mod_status = self.injector.status();
        HelloResponse {
            backend_version: env!("CARGO_PKG_VERSION").to_owned(),
            rpc_version: RPC_VERSION,
            platform: platform_id().to_owned(),
            providers: self.registry.infos(),
            features: HelloFeatures {
                backend: true,
                websocket: true,
                local_http: true,
                audio_output: cfg!(windows),
                game_inject: mod_status.supported,
            },
        }
    }

    pub fn endpoint(&self) -> Option<EndpointInfo> {
        self.art_endpoint().map(|art| EndpointInfo {
            ws_url: art.ws_url(),
            token: art.token,
            expires_at_epoch_ms: art.expires_at_epoch_ms,
            channel: self.channel(),
        })
    }

    pub fn diagnostics(&self) -> Diagnostics {
        Diagnostics {
            data_dir: self.data_dir.to_string_lossy().into_owned(),
            db_version: self.db_version(),
            cache_bytes: self.cache.usage().total_bytes(),
            uptime_ms: self.uptime_ms(),
        }
    }

    pub fn mod_status(&self) -> ModStatus {
        self.injector.status()
    }

    pub async fn mod_register(&self) -> PlayerResult<ModRegistration> {
        self.injector.register().await
    }

    pub async fn mod_unregister(&self) -> PlayerResult<ModRegistration> {
        self.injector.unregister().await
    }
}
