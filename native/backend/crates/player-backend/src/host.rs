//! 宿主 stdio 协议：Hello 校验 → Ready → 请求/取消/关闭。
//!
//! stdout 只写协议帧；一切日志都走 stderr 与日志文件。

use crate::app::App;
use crate::inject::{HostInjector, HostIo, Pending};
use crate::logging;
use copper_native_module_protocol::{read_frame, write_frame, Outcome, WireMessage, IPC_VERSION};
use player_application::{GameInjector, PlayerService};
use player_domain::{ErrorCode, PlayerError};
use player_rpc::dispatch::dispatch;
use player_rpc::methods;
use serde_json::Value;
use std::collections::HashMap;
use std::io::{BufReader, BufWriter, Stdin, Stdout, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::Duration;
use tokio::sync::{mpsc as tokio_mpsc, Semaphore};
use tokio_util::sync::CancellationToken;

/// 与 module.json 中的模块 id 保持一致。
pub const MODULE_ID: &str = "copper-lamp.player";

enum ReaderEvent {
    Message(WireMessage),
    Eof,
    Failed(String),
}

/// 写线程：唯一允许写 stdout 的地方，使用 `recv_timeout` 以便优雅退出。
struct Writer {
    tx: mpsc::Sender<WireMessage>,
    stop: Arc<AtomicBool>,
    handle: Option<thread::JoinHandle<()>>,
}

impl Writer {
    fn spawn(stdout: Stdout) -> Self {
        let (tx, rx) = mpsc::channel::<WireMessage>();
        let stop = Arc::new(AtomicBool::new(false));
        let thread_stop = Arc::clone(&stop);
        let handle = thread::Builder::new()
            .name("host-stdout".into())
            .spawn(move || {
                let mut out = BufWriter::new(stdout);
                loop {
                    match rx.recv_timeout(Duration::from_millis(100)) {
                        Ok(message) => {
                            if let Err(error) = write_frame(&mut out, &message) {
                                logging::error("host", &format!("写协议帧失败: {error}"));
                                break;
                            }
                        }
                        Err(mpsc::RecvTimeoutError::Timeout) => {
                            if thread_stop.load(Ordering::Relaxed) {
                                break;
                            }
                        }
                        Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    }
                }
                let _ = out.flush();
            })
            .expect("无法创建 stdout 线程");
        Self {
            tx,
            stop,
            handle: Some(handle),
        }
    }

    fn sender(&self) -> mpsc::Sender<WireMessage> {
        self.tx.clone()
    }

    fn send(&self, message: WireMessage) {
        let _ = self.tx.send(message);
    }

    fn finish(mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

fn invalid_session() -> PlayerError {
    PlayerError::new(ErrorCode::InvalidParam, "会话与 Hello 不匹配")
}

/// 在独立任务里执行一次请求，受 16 并发闸门约束；`Cancel` 通过取消令牌生效。
fn spawn_request(
    service: Arc<PlayerService>,
    writer: mpsc::Sender<WireMessage>,
    gate: Arc<Semaphore>,
    in_flight: Arc<Mutex<HashMap<String, CancellationToken>>>,
    session: String,
    id: String,
    method: String,
    params: Value,
) {
    let token = CancellationToken::new();
    // 先登记再 spawn：即使任务立刻完成，也不会留下过期条目或漏掉取消。
    if let Ok(mut map) = in_flight.lock() {
        map.insert(id.clone(), token.clone());
    }
    let cleanup = Arc::clone(&in_flight);
    let request_id = id.clone();
    tokio::spawn(async move {
        let permit = tokio::select! {
            _ = token.cancelled() => {
                if let Ok(mut map) = cleanup.lock() {
                    map.remove(&request_id);
                }
                return;
            }
            permit = gate.acquire_owned() => match permit {
                Ok(permit) => permit,
                Err(_) => {
                    let _ = writer.send(WireMessage::Response {
                        session,
                        id,
                        outcome: Outcome::Error {
                            code: ErrorCode::ShuttingDown.as_str().to_owned(),
                            message: "后端正在关闭".into(),
                        },
                    });
                    if let Ok(mut map) = cleanup.lock() {
                        map.remove(&request_id);
                    }
                    return;
                }
            },
        };
        let result = tokio::select! {
            _ = token.cancelled() => None,
            result = dispatch(&service, &method, params) => Some(result),
        };
        drop(permit);
        if let Some(result) = result {
            let outcome = match result {
                Ok(value) => Outcome::Ok { value },
                Err(error) => Outcome::Error {
                    code: error.code.as_str().to_owned(),
                    message: error.message,
                },
            };
            let _ = writer.send(WireMessage::Response {
                session,
                id: id.clone(),
                outcome,
            });
        }
        if let Ok(mut map) = cleanup.lock() {
            map.remove(&id);
        }
    });
}

pub async fn run(data_dir: PathBuf) -> Result<u8, String> {
    let mut input = BufReader::new(std::io::stdin());
    let hello = match read_frame(&mut input) {
        Ok(Some(message)) => message,
        Ok(None) => return Err("宿主在 Hello 之前关闭了输入".into()),
        Err(error) => return Err(format!("读取 Hello 失败: {error}")),
    };
    let (version, module_id, session) = match hello {
        WireMessage::Hello {
            version,
            module_id,
            session,
        } => (version, module_id, session),
        other => return Err(format!("首帧必须是 Hello，实际为 {other:?}")),
    };
    if version != IPC_VERSION {
        return Err(format!(
            "IPC 版本不匹配：宿主 {version}，模块 {IPC_VERSION}"
        ));
    }
    if module_id != MODULE_ID {
        return Err(format!(
            "模块 id 不匹配：宿主期望 {module_id}，模块为 {MODULE_ID}"
        ));
    }
    logging::info("host", &format!("Hello 会话 {session}"));

    let writer = Writer::spawn(std::io::stdout());
    let pending: Pending = Arc::new(Mutex::new(HashMap::new()));
    let io = HostIo {
        out: writer.sender(),
        session: session.clone(),
    };
    let injector = Arc::new(HostInjector::new(io, Arc::clone(&pending)));

    let service = Arc::new(
        PlayerService::new(
            data_dir.clone(),
            Arc::clone(&injector) as Arc<dyn GameInjector>,
        )
        .map_err(|error| format!("初始化应用失败: {error}"))?,
    );
    let app = App::start(Arc::clone(&service), &data_dir)
        .await
        .map_err(|error| format!("启动本机服务失败: {error}"))?;
    logging::info("host", &format!("本机服务 http://{}", app.rpc.addr));

    writer.send(WireMessage::Ready {
        version: IPC_VERSION,
        module_id: MODULE_ID.to_owned(),
        session: session.clone(),
    });

    // 宿主可能不支持 game.inject；异步探测，不阻塞 Ready。
    let injector_status = Arc::clone(&injector);
    tokio::spawn(async move {
        injector_status.refresh_status().await;
        // 模组 DLL 随模块分发；宿主支持且文件存在时自动登记，不复制到游戏实例。
        if injector_status.status().supported && injector_status.has_mod_dll() {
            if let Err(error) = injector_status.register_mod().await {
                logging::warn("inject", &format!("自动登记游戏内模组失败: {error}"));
            }
        }
    });

    // 主题令牌：宿主协议没有「宿主 → 模块」推送，只能轮询；2 秒一次、开销是一次本机 IPC。
    // 宿主不支持 theme.get 时只记一条日志并停止轮询，模组沿用内置令牌表。
    let theme_injector = Arc::clone(&injector);
    let theme_service = Arc::clone(&service);
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(Duration::from_secs(2));
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            ticker.tick().await;
            match theme_injector.theme_tokens().await {
                Ok(value) => theme_service.set_theme(&value.to_string()),
                Err(error) => {
                    logging::warn(
                        "theme",
                        &format!("宿主不支持 theme.get，模组沿用内置令牌: {}", error.message),
                    );
                    break;
                }
            }
        }
    });

    let (events_tx, mut events_rx) = tokio_mpsc::unbounded_channel();    // Hello 之后继续用同一个缓冲读取器，避免丢帧。
    spawn_reader_from(input, events_tx);

    let service = Arc::clone(&service);
    let writer_tx = writer.sender();
    let gate = Arc::new(Semaphore::new(player_rpc::MAX_IN_FLIGHT));
    let in_flight: Arc<Mutex<HashMap<String, CancellationToken>>> =
        Arc::new(Mutex::new(HashMap::new()));
    let mut exit_code = 0u8;

    loop {
        let event = match events_rx.recv().await {
            Some(event) => event,
            None => break,
        };
        match event {
            ReaderEvent::Message(WireMessage::Request {
                session: request_session,
                id,
                method,
                params,
            }) => {
                if request_session != session {
                    let error = invalid_session();
                    writer.send(WireMessage::Response {
                        session: session.clone(),
                        id,
                        outcome: Outcome::Error {
                            code: error.code.as_str().to_owned(),
                            message: error.message,
                        },
                    });
                    continue;
                }
                if !methods::is_known(&method) {
                    let error = PlayerError::invalid_param(format!("未知方法: {method}"));
                    writer.send(WireMessage::Response {
                        session: session.clone(),
                        id,
                        outcome: Outcome::Error {
                            code: error.code.as_str().to_owned(),
                            message: error.message,
                        },
                    });
                    continue;
                }
                spawn_request(
                    Arc::clone(&service),
                    writer_tx.clone(),
                    Arc::clone(&gate),
                    Arc::clone(&in_flight),
                    session.clone(),
                    id,
                    method,
                    params,
                );
            }
            ReaderEvent::Message(WireMessage::Cancel {
                session: cancel_session,
                id,
            }) => {
                if cancel_session != session {
                    continue;
                }
                if let Ok(mut map) = in_flight.lock() {
                    if let Some(token) = map.remove(&id) {
                        token.cancel();
                        logging::info("host", &format!("请求 {id} 已取消"));
                    }
                }
            }
            ReaderEvent::Message(WireMessage::HostResponse {
                session: response_session,
                id,
                outcome,
            }) => {
                if response_session != session {
                    continue;
                }
                let sender = pending.lock().ok().and_then(|mut map| map.remove(&id));
                if let Some(sender) = sender {
                    let _ = sender.send(outcome);
                } else {
                    logging::warn("host", &format!("收到未知 HostResponse {id}"));
                }
            }
            ReaderEvent::Message(WireMessage::Shutdown { session: _ }) => {
                logging::info("host", "收到 Shutdown");
                break;
            }
            ReaderEvent::Message(WireMessage::Hello { .. })
            | ReaderEvent::Message(WireMessage::Ready { .. })
            | ReaderEvent::Message(WireMessage::Response { .. })
            | ReaderEvent::Message(WireMessage::HostRequest { .. }) => {
                logging::warn("host", "忽略宿主方向不应出现的帧");
            }
            ReaderEvent::Eof => {
                logging::info("host", "stdin 关闭，按 Shutdown 处理");
                break;
            }
            ReaderEvent::Failed(error) => {
                logging::error("host", &format!("读取协议帧失败: {error}"));
                exit_code = 1;
                break;
            }
        }
    }

    // 取消仍在跑的请求，再关闭本机服务。
    if let Ok(mut map) = in_flight.lock() {
        for (_, token) in map.drain() {
            token.cancel();
        }
    }
    app.shutdown().await;
    logging::info("host", "已关闭本机服务");
    logging::flush();
    writer.finish();
    Ok(exit_code)
}

fn spawn_reader_from(input: BufReader<Stdin>, tx: tokio_mpsc::UnboundedSender<ReaderEvent>) {
    thread::Builder::new()
        .name("host-stdin-rest".into())
        .spawn(move || {
            let mut input = input;
            loop {
                match read_frame(&mut input) {
                    Ok(Some(message)) => {
                        if tx.send(ReaderEvent::Message(message)).is_err() {
                            break;
                        }
                    }
                    Ok(None) => {
                        let _ = tx.send(ReaderEvent::Eof);
                        break;
                    }
                    Err(error) => {
                        let _ = tx.send(ReaderEvent::Failed(error.to_string()));
                        break;
                    }
                }
            }
        })
        .expect("无法创建 stdin 线程");
}
