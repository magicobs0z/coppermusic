//! 冒充宿主，通过真实 stdio 帧跑完整生命周期。
//!
//! 覆盖：Hello → Ready → 基础请求 → 未知方法 → 会话不匹配 → Shutdown，
//! 并验证模块的 HostRequest 不影响正常工作流。

use copper_native_module_protocol::{read_frame, write_frame, Outcome, WireMessage, IPC_VERSION};
use serde_json::{json, Value};
use std::io::BufReader;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

const MODULE_ID: &str = "copper-lamp.player";
const SESSION: &str = "host-sim-session";

struct Host {
    child: Child,
    stdin: ChildStdin,
    frames: mpsc::Receiver<Result<WireMessage, String>>,
    next_id: u64,
}

impl Host {
    fn spawn() -> (Self, tempfile::TempDir) {
        let data_dir = tempfile::tempdir().expect("tempdir");
        let mut child = Command::new(env!("CARGO_BIN_EXE_copper-player-backend"))
            .env("COPPER_MODULE_DATA_DIR", data_dir.path())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn backend");
        let stdin = child.stdin.take().expect("stdin");
        let stdout = child.stdout.take().expect("stdout");
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            let mut reader = BufReader::new(stdout);
            loop {
                match read_frame(&mut reader) {
                    Ok(Some(message)) => {
                        if tx.send(Ok(message)).is_err() {
                            break;
                        }
                    }
                    Ok(None) => break,
                    Err(error) => {
                        let _ = tx.send(Err(error.to_string()));
                        break;
                    }
                }
            }
        });
        (
            Self {
                child,
                stdin,
                frames: rx,
                next_id: 0,
            },
            data_dir,
        )
    }

    fn send(&mut self, message: &WireMessage) {
        write_frame(&mut self.stdin, message).expect("write frame");
    }

    fn next(&mut self, timeout: Duration) -> Result<WireMessage, String> {
        match self.frames.recv_timeout(timeout) {
            Ok(Ok(message)) => Ok(message),
            Ok(Err(error)) => Err(format!("stdout 出现非法协议帧: {error}")),
            Err(mpsc::RecvTimeoutError::Timeout) => Err("等待协议帧超时".into()),
            Err(mpsc::RecvTimeoutError::Disconnected) => Err("stdout 已关闭".into()),
        }
    }

    fn expect_ready(&mut self) {
        match self.next(Duration::from_secs(20)) {
            Ok(WireMessage::Ready {
                version,
                module_id,
                session,
            }) => {
                assert_eq!(version, IPC_VERSION);
                assert_eq!(module_id, MODULE_ID);
                assert_eq!(session, SESSION);
            }
            Ok(other) => panic!("首帧应为 Ready，实际为 {other:?}"),
            Err(error) => panic!("等待 Ready 失败: {error}"),
        }
    }

    /// 发送请求并等待对应 id 的响应；途中的 HostRequest 一律回 HOST_UNSUPPORTED。
    fn call_with_session(
        &mut self,
        session: &str,
        method: &str,
        params: Value,
    ) -> Result<Value, (String, String)> {
        self.next_id += 1;
        let id = format!("req-{}", self.next_id);
        self.send(&WireMessage::Request {
            session: session.to_owned(),
            id: id.clone(),
            method: method.to_owned(),
            params,
        });
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            let message = match self.next(remaining) {
                Ok(message) => message,
                Err(error) => panic!("等待 {method} 响应失败: {error}"),
            };
            match message {
                WireMessage::HostRequest {
                    session,
                    id,
                    method: _,
                    params: _,
                } => {
                    self.send(&WireMessage::HostResponse {
                        session,
                        id,
                        outcome: Outcome::Error {
                            code: "HOST_UNSUPPORTED".into(),
                            message: "host sim 不支持注入".into(),
                        },
                    });
                }
                WireMessage::Response {
                    id: response_id,
                    outcome,
                    ..
                } if response_id == id => {
                    return match outcome {
                        Outcome::Ok { value } => Ok(value),
                        Outcome::Error { code, message } => Err((code, message)),
                    };
                }
                WireMessage::Ready { .. } => continue,
                other => panic!("等待 {method} 时收到意外帧 {other:?}"),
            }
        }
    }

    fn call(&mut self, method: &str, params: Value) -> Result<Value, (String, String)> {
        self.call_with_session(SESSION, method, params)
    }

    fn shutdown(mut self) {
        self.send(&WireMessage::Shutdown {
            session: SESSION.to_owned(),
        });
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            match self.child.try_wait() {
                Ok(Some(status)) => {
                    assert!(status.success(), "后端退出码异常: {status}");
                    return;
                }
                Ok(None) => {
                    if Instant::now() > deadline {
                        let _ = self.child.kill();
                        panic!("后端没有在 Shutdown 后退出");
                    }
                    thread::sleep(Duration::from_millis(50));
                }
                Err(error) => panic!("等待后端退出失败: {error}"),
            }
        }
    }
}

#[test]
fn host_protocol_round_trip() {
    let (mut host, data_dir) = Host::spawn();
    host.send(&WireMessage::Hello {
        version: IPC_VERSION,
        module_id: MODULE_ID.to_owned(),
        session: SESSION.to_owned(),
    });
    host.expect_ready();

    let hello = host.call("system.hello", json!({})).expect("system.hello");
    assert_eq!(hello["rpcVersion"], 1);
    assert_eq!(hello["platform"], player_application::platform_id());
    assert!(hello["providers"]
        .as_array()
        .is_some_and(|list| !list.is_empty()));
    assert_eq!(hello["features"]["backend"], true);

    let settings = host.call("settings.get", json!({})).expect("settings.get");
    assert!(settings["volume"].is_number());

    let playlists = host
        .call("library.playlists", json!({}))
        .expect("library.playlists");
    assert!(playlists["items"].as_array().is_some_and(Vec::is_empty));

    let state = host
        .call("playback.state", json!({}))
        .expect("playback.state");
    assert!(state["state"]["status"].is_string());
    assert!(state["state"]["positionMs"].is_number());

    let unknown = host.call("no.such.method", json!({}));
    assert_eq!(unknown.unwrap_err().0, "INVALID_PARAM");

    let mismatch = host.call_with_session("other-session", "system.hello", json!({}));
    assert_eq!(mismatch.unwrap_err().0, "INVALID_PARAM");

    // endpoint.json 已写入数据目录。
    assert!(data_dir.path().join("endpoint.json").is_file());

    host.shutdown();
}
