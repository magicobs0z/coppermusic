use crate::sign::random_ascii;
use base64::Engine;
use player_domain::{ErrorCode, PlayerError, PlayerResult};
use std::collections::HashMap;

pub const QR_TTL_MS: u64 = 180_000;
pub const QR_POLL_INTERVAL_MS: u64 = 2_000;

#[derive(Debug, Clone)]
pub struct PendingQr {
    pub key: String,
    pub created_at_ms: u64,
    pub extra: HashMap<String, String>,
}

impl PendingQr {
    pub fn new(key: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            created_at_ms: player_domain::now_epoch_ms(),
            extra: HashMap::new(),
        }
    }

    pub fn expired(&self) -> bool {
        player_domain::now_epoch_ms().saturating_sub(self.created_at_ms) > QR_TTL_MS
    }
}

pub fn new_session_id() -> String {
    format!("{}{}", random_ascii(16), random_ascii(16))
}

/// SVG 二维码画成 data URL；前端 `<img>` 直接可用。
pub fn qr_data_url(content: &str) -> PlayerResult<String> {
    let code = qrcode::QrCode::new(content.as_bytes()).map_err(|error| {
        PlayerError::new(ErrorCode::Internal, format!("二维码生成失败: {error}"))
    })?;
    let svg = code
        .render::<qrcode::render::svg::Color>()
        .min_dimensions(256, 256)
        .build();
    Ok(format!(
        "data:image/svg+xml;base64,{}",
        base64::engine::general_purpose::STANDARD.encode(svg)
    ))
}

pub fn login_expired(provider_label: &str) -> PlayerError {
    PlayerError::new(
        ErrorCode::AuthExpired,
        format!("{provider_label} 登录已失效，请重新扫码"),
    )
}
