use serde::Deserialize;
use std::path::Path;

/// 与后端 `player-rpc::discovery` 一致。
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EndpointFile {
    pub version: u32,
    pub port: u16,
    pub token: String,
    #[serde(default)]
    pub pid: u32,
    #[serde(default)]
    pub started_at_epoch_ms: u64,
}

impl EndpointFile {
    pub fn read(path: &Path) -> Result<Self, String> {
        let bytes = std::fs::read(path)
            .map_err(|error| format!("读取发现文件 {} 失败: {error}", path.display()))?;
        serde_json::from_slice(&bytes).map_err(|error| format!("解析发现文件失败: {error}"))
    }

    pub fn ws_url(&self) -> String {
        format!("ws://127.0.0.1:{}/rpc?token={}", self.port, self.token)
    }
}
