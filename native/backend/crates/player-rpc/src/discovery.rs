use player_domain::{ErrorCode, PlayerError, PlayerResult};
use serde::Serialize;
use std::path::Path;

pub const ENDPOINT_FILE: &str = "endpoint.json";
pub const DISCOVERY_VERSION: u32 = 1;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Discovery {
    pub version: u32,
    pub port: u16,
    pub token: String,
    pub pid: u32,
    pub started_at_epoch_ms: u64,
}

pub fn write(data_dir: &Path, port: u16, token: &str) -> PlayerResult<()> {
    std::fs::create_dir_all(data_dir).map_err(|error| {
        PlayerError::new(ErrorCode::Internal, format!("无法创建数据目录: {error}"))
    })?;
    let discovery = Discovery {
        version: DISCOVERY_VERSION,
        port,
        token: token.to_owned(),
        pid: std::process::id(),
        started_at_epoch_ms: player_domain::now_epoch_ms(),
    };
    let json = serde_json::to_vec(&discovery)
        .map_err(|error| PlayerError::internal(format!("发现文件序列化失败: {error}")))?;
    let path = data_dir.join(ENDPOINT_FILE);
    let temporary = data_dir.join(format!("{ENDPOINT_FILE}.tmp"));
    std::fs::write(&temporary, json)
        .map_err(|error| PlayerError::internal(format!("无法写入发现文件: {error}")))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&temporary, std::fs::Permissions::from_mode(0o600));
    }
    std::fs::rename(&temporary, &path)
        .map_err(|error| PlayerError::internal(format!("无法替换发现文件: {error}")))?;
    Ok(())
}
