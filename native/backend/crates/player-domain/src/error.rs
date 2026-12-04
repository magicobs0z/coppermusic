use serde::{Deserialize, Serialize};
use std::fmt;

/// 稳定错误码。前端与模组只依赖这些字符串。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ErrorCode {
    AuthRequired,
    AuthExpired,
    ProviderUnsupported,
    ProviderError,
    Network,
    Timeout,
    RateLimited,
    NotFound,
    InvalidParam,
    QueueEmpty,
    PlaybackUrlUnavailable,
    AudioDevice,
    Decode,
    StorageCorrupt,
    HostUnsupported,
    Internal,
    ShuttingDown,
}

impl ErrorCode {
    pub const fn as_str(self) -> &'static str {
        match self {
            ErrorCode::AuthRequired => "AUTH_REQUIRED",
            ErrorCode::AuthExpired => "AUTH_EXPIRED",
            ErrorCode::ProviderUnsupported => "PROVIDER_UNSUPPORTED",
            ErrorCode::ProviderError => "PROVIDER_ERROR",
            ErrorCode::Network => "NETWORK",
            ErrorCode::Timeout => "TIMEOUT",
            ErrorCode::RateLimited => "RATE_LIMITED",
            ErrorCode::NotFound => "NOT_FOUND",
            ErrorCode::InvalidParam => "INVALID_PARAM",
            ErrorCode::QueueEmpty => "QUEUE_EMPTY",
            ErrorCode::PlaybackUrlUnavailable => "PLAYBACK_URL_UNAVAILABLE",
            ErrorCode::AudioDevice => "AUDIO_DEVICE",
            ErrorCode::Decode => "DECODE",
            ErrorCode::StorageCorrupt => "STORAGE_CORRUPT",
            ErrorCode::HostUnsupported => "HOST_UNSUPPORTED",
            ErrorCode::Internal => "INTERNAL",
            ErrorCode::ShuttingDown => "SHUTTING_DOWN",
        }
    }

    /// 网络抖动、平台临时故障这类可以安全重试的错误。
    pub const fn default_retryable(self) -> bool {
        matches!(
            self,
            ErrorCode::Network
                | ErrorCode::Timeout
                | ErrorCode::RateLimited
                | ErrorCode::ProviderError
        )
    }
}

impl fmt::Display for ErrorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlayerError {
    pub code: ErrorCode,
    pub message: String,
    pub retryable: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub details: Option<serde_json::Value>,
}

impl PlayerError {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            retryable: code.default_retryable(),
            details: None,
        }
    }

    pub fn retryable(mut self, retryable: bool) -> Self {
        self.retryable = retryable;
        self
    }

    pub fn details(mut self, details: serde_json::Value) -> Self {
        self.details = Some(details);
        self
    }

    pub fn invalid_param(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::InvalidParam, message)
    }

    pub fn not_found(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::NotFound, message)
    }

    pub fn internal(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::Internal, message)
    }

    pub fn auth_required(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::AuthRequired, message)
    }

    pub fn provider_unsupported(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::ProviderUnsupported, message)
    }

    pub fn unsupported_capability(capability: &str) -> Self {
        Self::new(
            ErrorCode::ProviderUnsupported,
            format!("当前音源不支持{capability}"),
        )
    }
}

impl fmt::Display for PlayerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for PlayerError {}

pub type PlayerResult<T> = Result<T, PlayerError>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_code_serializes_as_contract_string() {
        assert_eq!(
            serde_json::to_string(&ErrorCode::PlaybackUrlUnavailable).unwrap(),
            "\"PLAYBACK_URL_UNAVAILABLE\""
        );
        let error = PlayerError::new(ErrorCode::Timeout, "slow");
        assert!(error.retryable);
        assert_eq!(serde_json::to_value(&error).unwrap()["code"], "TIMEOUT");
    }
}
