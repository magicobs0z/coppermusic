use player_domain::{PlayerError, PlayerResult};
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const WIRE_VERSION: u32 = 1;

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Request {
    #[serde(default = "default_version")]
    pub v: u32,
    #[serde(default)]
    pub id: Option<Value>,
    pub method: String,
    #[serde(default)]
    pub params: Value,
}

fn default_version() -> u32 {
    WIRE_VERSION
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ErrorBody {
    pub code: String,
    pub message: String,
    pub retryable: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub details: Option<Value>,
}

impl From<&PlayerError> for ErrorBody {
    fn from(error: &PlayerError) -> Self {
        Self {
            code: error.code.to_string(),
            message: error.message.clone(),
            retryable: error.retryable,
            details: error.details.clone(),
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Response {
    pub v: u32,
    #[serde(rename = "type")]
    pub kind: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<ErrorBody>,
}

impl Response {
    pub fn ok(id: Option<Value>, result: Value) -> Self {
        Self {
            v: WIRE_VERSION,
            kind: "response",
            id,
            result: Some(result),
            error: None,
        }
    }

    pub fn error(id: Option<Value>, error: &PlayerError) -> Self {
        Self {
            v: WIRE_VERSION,
            kind: "response",
            id,
            result: None,
            error: Some(ErrorBody::from(error)),
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Event {
    pub v: u32,
    #[serde(rename = "type")]
    pub kind: &'static str,
    pub event: String,
    pub data: Value,
}

impl Event {
    pub fn new(event: impl Into<String>, data: Value) -> Self {
        Self {
            v: WIRE_VERSION,
            kind: "event",
            event: event.into(),
            data,
        }
    }
}

pub fn parse_request(text: &str) -> PlayerResult<Request> {
    let request: Request = serde_json::from_str(text)
        .map_err(|error| PlayerError::invalid_param(format!("请求不是有效 JSON: {error}")))?;
    if request.v != WIRE_VERSION {
        return Err(PlayerError::invalid_param(format!(
            "不支持的协议版本 {}",
            request.v
        )));
    }
    Ok(request)
}
