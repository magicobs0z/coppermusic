//! 模块自带游戏内模组：通过 HostRequest 请求宿主注入，绝不复制 DLL 到游戏实例。

use async_trait::async_trait;
use copper_native_module_protocol::{Outcome, WireMessage};
use player_application::{platform_id, GameInjector};
use player_domain::{ErrorCode, ModRegistration, ModStatus, PlayerError, PlayerResult};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub type Pending = Arc<Mutex<HashMap<String, tokio::sync::oneshot::Sender<Outcome>>>>;

#[derive(Clone)]
pub struct HostIo {
    pub out: std::sync::mpsc::Sender<WireMessage>,
    pub session: String,
}

impl HostIo {
    fn send(&self, message: WireMessage) -> Result<(), String> {
        self.out
            .send(message)
            .map_err(|_| "宿主写通道已关闭".to_owned())
    }
}

pub struct HostInjector {
    io: HostIo,
    pending: Pending,
    status: Mutex<ModStatus>,
    dll: Option<PathBuf>,
}

impl HostInjector {
    pub fn new(io: HostIo, pending: Pending) -> Self {
        let platform = platform_id().to_owned();
        let dll = locate_mod_dll(&platform);
        Self {
            io,
            pending,
            status: Mutex::new(ModStatus {
                supported: false,
                registered: false,
                mod_version: Some(env!("CARGO_PKG_VERSION").to_owned()),
                platform: Some(platform),
                last_error: None,
            }),
            dll,
        }
    }

    pub fn has_mod_dll(&self) -> bool {
        self.dll.is_some()
    }

    fn set_status(&self, supported: bool, registered: bool, error: Option<String>) {
        let mut status = self
            .status
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        status.supported = supported;
        status.registered = registered;
        status.last_error = error;
    }

    async fn call(&self, method: &str, params: Value) -> PlayerResult<Value> {
        // The host validates HostRequest ids as UUIDs; a non-UUID id is treated
        // as a protocol violation and terminates the session.
        let id = uuid::Uuid::new_v4().to_string();
        let (sender, receiver) = tokio::sync::oneshot::channel();
        self.pending
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .insert(id.clone(), sender);
        if let Err(error) = self.io.send(WireMessage::HostRequest {
            session: self.io.session.clone(),
            id: id.clone(),
            method: method.to_owned(),
            params,
        }) {
            self.pending
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .remove(&id);
            return Err(host_error(error));
        }
        match tokio::time::timeout(Duration::from_secs(6), receiver).await {
            Ok(Ok(Outcome::Ok { value })) => Ok(value),
            Ok(Ok(Outcome::Error { code, message })) => {
                Err(host_error(format!("{code}: {message}")))
            }
            Ok(Err(_)) => Err(host_error("宿主关闭了注入请求")),
            Err(_) => {
                self.pending
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .remove(&id);
                Err(host_error("宿主没有响应模组注入请求"))
            }
        }
    }

    /// 拉取内核主题令牌表（`theme.get`）。宿主不支持或未声明能力时返回错误，
    /// 调用方保留模组内置令牌。
    pub async fn theme_tokens(&self) -> PlayerResult<Value> {
        self.call("theme.get", json!({})).await
    }

    pub async fn refresh_status(&self) {
        match self
            .call("game.inject.status", json!({ "platform": platform_id() }))
            .await
        {
            Ok(value) => {
                let supported = value
                    .get("supported")
                    .and_then(Value::as_bool)
                    .unwrap_or(true);
                let registered = value
                    .get("registered")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                self.set_status(supported, registered, None);
            }
            Err(error) => self.set_status(false, false, Some(error.message)),
        }
    }

    pub async fn register_mod(&self) -> PlayerResult<ModRegistration> {
        if !platform_id().starts_with("windows-") {
            return Err(host_error(format!(
                "当前平台 {} 不支持游戏内注入",
                platform_id()
            )));
        }
        let Some(dll) = &self.dll else {
            let error =
                host_error("未找到模块自带的游戏内模组 mods/<platform>/CopperPlayerMod.dll");
            self.set_status(false, false, Some(error.message.clone()));
            return Err(error);
        };
        let sha256 = sha256_file(dll)?;
        let relative = format!("mods/{}/CopperPlayerMod.dll", platform_id());
        let result = self
            .call(
                "game.inject.register",
                json!({
                    "platform": platform_id(),
                    "moduleRelativePath": relative,
                    "sha256": sha256,
                    "modVersion": env!("CARGO_PKG_VERSION"),
                }),
            )
            .await;
        match result {
            Ok(value) => {
                let registered = value
                    .get("registered")
                    .and_then(Value::as_bool)
                    .unwrap_or(true);
                let target = value
                    .get("target")
                    .and_then(Value::as_str)
                    .map(str::to_owned);
                self.set_status(true, registered, None);
                Ok(ModRegistration { registered, target })
            }
            Err(error) => {
                self.set_status(false, false, Some(error.message.clone()));
                Err(error)
            }
        }
    }

    pub async fn unregister_mod(&self) -> PlayerResult<ModRegistration> {
        let result = self
            .call(
                "game.inject.unregister",
                json!({ "platform": platform_id() }),
            )
            .await;
        match result {
            Ok(value) => {
                let registered = value
                    .get("registered")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                self.set_status(true, registered, None);
                Ok(ModRegistration {
                    registered,
                    target: None,
                })
            }
            Err(error) => Err(error),
        }
    }
}

#[async_trait]
impl GameInjector for HostInjector {
    async fn register(&self) -> PlayerResult<ModRegistration> {
        self.register_mod().await
    }

    async fn unregister(&self) -> PlayerResult<ModRegistration> {
        self.unregister_mod().await
    }

    fn status(&self) -> ModStatus {
        self.status
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }
}

fn locate_mod_dll(platform: &str) -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let module_root = exe.parent()?.parent()?;
    let candidate = module_root
        .join("mods")
        .join(platform)
        .join("CopperPlayerMod.dll");
    candidate.is_file().then_some(candidate)
}

fn sha256_file(path: &std::path::Path) -> PlayerResult<String> {
    use std::io::Read;
    let mut file = std::fs::File::open(path)
        .map_err(|error| host_error(format!("无法读取模组 DLL: {error}")))?;
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let read = file
            .read(&mut buffer)
            .map_err(|error| host_error(format!("读取模组 DLL 失败: {error}")))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hex::encode(hasher.finalize()))
}

fn host_error(message: impl Into<String>) -> PlayerError {
    PlayerError::new(ErrorCode::HostUnsupported, message)
}
