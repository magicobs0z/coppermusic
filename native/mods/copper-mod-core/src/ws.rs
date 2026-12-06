//! 冷路径/回退：本机 WebSocket JSON。只在没有共享内存通道时使用。

use crate::rpc::RpcCaller;
use serde_json::{json, Value};
use std::time::Duration;
use tungstenite::Message;

/// 单次调用的读写超时：后端无响应时不能让工作线程永久卡住。
const CALL_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone)]
pub struct WsClient {
    url: String,
}

impl WsClient {
    pub fn new(ws_url: impl Into<String>) -> Self {
        Self { url: ws_url.into() }
    }

    /// 一次调用一条连接：冷路径频率低，避免长期维护读线程。
    pub fn call(&self, method: &str, params: Value) -> Result<Value, String> {
        let (mut socket, _) = tungstenite::connect(self.url.as_str())
            .map_err(|error| format!("连接本机服务失败: {error}"))?;
        if let tungstenite::stream::MaybeTlsStream::Plain(stream) = socket.get_ref() {
            let _ = stream.set_read_timeout(Some(CALL_TIMEOUT));
            let _ = stream.set_write_timeout(Some(CALL_TIMEOUT));
        }
        let request = json!({ "id": "mod", "method": method, "params": params });
        socket
            .send(Message::Text(request.to_string()))
            .map_err(|error| format!("发送请求失败: {error}"))?;
        loop {
            match socket.read() {
                Ok(Message::Text(text)) => {
                    let value: Value = match serde_json::from_str(&text) {
                        Ok(value) => value,
                        Err(error) => return Err(format!("响应不是 JSON: {error}")),
                    };
                    if value.get("id").and_then(Value::as_str) != Some("mod") {
                        // 事件帧，跳过。
                        continue;
                    }
                    if let Some(error) = value.get("error") {
                        return Err(format!("后端错误: {error}"));
                    }
                    return Ok(value.get("result").cloned().unwrap_or(Value::Null));
                }
                Ok(Message::Close(_)) => return Err("连接已关闭".into()),
                Ok(_) => continue,
                Err(error) => return Err(format!("读取响应失败: {error}")),
            }
        }
    }

    pub fn endpoint(&self) -> Result<Value, String> {
        self.call("system.endpoint", json!({}))
    }

    pub fn state(&self) -> Result<Value, String> {
        let value = self.call("playback.state", json!({}))?;
        Ok(value.get("state").cloned().unwrap_or(value))
    }
}

impl RpcCaller for WsClient {
    fn call(&self, method: &str, params: Value) -> Result<Value, String> {
        WsClient::call(self, method, params)
    }
}
