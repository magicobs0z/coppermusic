//! 异步 RPC 通道：请求队列（去重）+ 单线程工作线程 + 结果缓存（TTL）。
//!
//! 渲染线程只做两件事：`request` 入队、`poll` 读缓存，两者都用 `try_lock`，
//! 拿不到锁就跳过本帧，绝不等待。所有网络 IO 都在工作线程里串行完成。
//!
//! 规则：
//! - 同 key 的在途请求合并成一条，不重复发；
//! - 缓存未过期且未要求强制刷新时，`request` 不入队（返回「不需要加载」）；
//! - 失败按退避重试，最终错误写进缓存条目，由 UI 以 Toast 呈现；
//! - 命令类请求（写操作）不重试，避免重复执行副作用。

use serde_json::Value;
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, RwLock};
use std::time::{Duration, Instant};

/// 一次 RPC 调用器：生产环境是 WebSocket 客户端，测试里是桩。
pub trait RpcCaller: Send + Sync {
    fn call(&self, method: &str, params: Value) -> Result<Value, String>;
}

/// 请求选项：缓存时长、重试次数、是否强制刷新。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RequestOptions {
    /// 结果缓存时长（毫秒）；0 表示不缓存（命令类）。
    pub ttl_ms: u64,
    /// 失败后的重试次数（不含首次尝试）。
    pub retries: u32,
    /// 忽略已有缓存，强制重新请求。
    pub force: bool,
}

impl RequestOptions {
    /// 查询类：命中未过期缓存时不重复请求。
    pub const fn cached(ttl_ms: u64) -> Self {
        Self {
            ttl_ms,
            retries: 2,
            force: false,
        }
    }

    /// 查询类：忽略缓存强制刷新。
    pub const fn fresh(ttl_ms: u64) -> Self {
        Self {
            ttl_ms,
            retries: 2,
            force: true,
        }
    }

    /// 命令类（写操作）：不缓存、不重试。
    pub const fn command() -> Self {
        Self {
            ttl_ms: 0,
            retries: 0,
            force: true,
        }
    }
}

/// 一条已完成的结果：整体替换，渲染线程读到的永远是完整快照。
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    /// 成功时的结果。
    pub value: Option<Value>,
    /// 失败时的错误文案（已归一化）。
    pub error: Option<String>,
    /// 全局递增的完成序号。
    pub revision: u64,
    /// 完成时刻（毫秒，通道单调时钟）。
    pub finished_at_ms: u64,
    /// 缓存时长（毫秒）；0 表示不缓存。
    pub ttl_ms: u64,
}

impl Entry {
    pub fn ok(&self) -> bool {
        self.error.is_none()
    }

    pub fn expired(&self, now_ms: u64) -> bool {
        now_ms.saturating_sub(self.finished_at_ms) >= self.ttl_ms
    }

    pub fn age_ms(&self, now_ms: u64) -> u64 {
        now_ms.saturating_sub(self.finished_at_ms)
    }
}

/// 渲染线程看到的请求状态。
#[derive(Debug, Clone)]
pub enum Poll {
    /// 从未请求过，或缓存已被显式作废。
    Idle,
    /// 正在排队或执行中（含读锁竞争时的保守回答）。
    Pending,
    /// 已有结果。
    Ready(Arc<Entry>),
}

/// 通道行为参数。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RpcConfig {
    /// 第 1、2 次重试前的退避（毫秒）。
    pub backoff_ms: [u64; 2],
}

impl Default for RpcConfig {
    fn default() -> Self {
        Self {
            backoff_ms: [200, 600],
        }
    }
}

#[derive(Debug, Clone)]
struct Job {
    key: String,
    method: String,
    params: Value,
    options: RequestOptions,
}

#[derive(Debug, Default)]
struct Pending {
    queue: VecDeque<Job>,
    inflight: HashSet<String>,
}

struct Shared {
    pending: Mutex<Pending>,
    wake: Condvar,
    results: RwLock<HashMap<String, Arc<Entry>>>,
    revision: AtomicU64,
    clock: Instant,
    config: RpcConfig,
}

impl Shared {
    fn now_ms(&self) -> u64 {
        self.clock.elapsed().as_millis() as u64
    }

    fn lock_pending(&self) -> std::sync::MutexGuard<'_, Pending> {
        self.pending
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// 异步 RPC 通道句柄：可克隆，克隆后共享同一队列与缓存。
#[derive(Clone)]
pub struct RpcHub {
    shared: Arc<Shared>,
}

impl Default for RpcHub {
    fn default() -> Self {
        Self::new(RpcConfig::default())
    }
}

impl RpcHub {
    pub fn new(config: RpcConfig) -> Self {
        Self {
            shared: Arc::new(Shared {
                pending: Mutex::new(Pending::default()),
                wake: Condvar::new(),
                results: RwLock::new(HashMap::new()),
                revision: AtomicU64::new(0),
                clock: Instant::now(),
                config,
            }),
        }
    }

    /// 启动单线程工作线程：串行执行，队列为空时睡在条件变量上。
    pub fn spawn(&self, caller: Arc<dyn RpcCaller>) {
        let shared = Arc::clone(&self.shared);
        std::thread::Builder::new()
            .name("copper-mod-rpc".into())
            .spawn(move || loop {
                let job = {
                    let mut pending = shared.lock_pending();
                    loop {
                        if let Some(job) = pending.queue.pop_front() {
                            break job;
                        }
                        pending = shared
                            .wake
                            .wait(pending)
                            .unwrap_or_else(|poisoned| poisoned.into_inner());
                    }
                };
                finish(&shared, caller.as_ref(), job);
            })
            .ok();
    }

    /// 入队一个请求。返回 `true` 表示需要等待结果（在途或刚入队）。
    ///
    /// 拿不到队列锁时返回 `true`：本帧当作「加载中」，下一帧会重新请求。
    pub fn request(&self, key: &str, method: &str, params: Value, options: RequestOptions) -> bool {
        if !options.force {
            if let Ok(results) = self.shared.results.try_read() {
                if let Some(entry) = results.get(key) {
                    if !entry.expired(self.shared.now_ms()) {
                        return false;
                    }
                }
            }
        }
        let Ok(mut pending) = self.shared.pending.try_lock() else {
            return true;
        };
        if !pending.inflight.insert(key.to_owned()) {
            // 同 key 已有在途请求：合并，不重复发。
            return true;
        }
        pending.queue.push_back(Job {
            key: key.to_owned(),
            method: method.to_owned(),
            params,
            options,
        });
        drop(pending);
        self.shared.wake.notify_one();
        true
    }

    /// 读缓存：无锁等待，拿不到读锁时按「加载中」处理。
    pub fn poll(&self, key: &str) -> Poll {
        let Ok(results) = self.shared.results.try_read() else {
            return Poll::Pending;
        };
        match results.get(key) {
            Some(entry) => Poll::Ready(Arc::clone(entry)),
            None => {
                let inflight = self
                    .shared
                    .pending
                    .try_lock()
                    .map(|pending| pending.inflight.contains(key))
                    .unwrap_or(true);
                if inflight {
                    Poll::Pending
                } else {
                    Poll::Idle
                }
            }
        }
    }

    /// 作废一条缓存（写操作成功后调用，让下一次读取重新请求）。
    pub fn invalidate(&self, key: &str) {
        if let Ok(mut results) = self.shared.results.try_write() {
            results.remove(key);
        }
    }

    /// 按前缀作废一组缓存。
    pub fn invalidate_prefix(&self, prefix: &str) {
        if let Ok(mut results) = self.shared.results.try_write() {
            results.retain(|key, _| !key.starts_with(prefix));
        }
    }

    /// 队列长度（诊断与测试用）。
    pub fn queued(&self) -> usize {
        self.shared
            .pending
            .try_lock()
            .map(|pending| pending.queue.len())
            .unwrap_or(0)
    }

    /// 同步执行完当前队列里的全部请求（测试用；生产走工作线程）。
    pub fn drain(&self, caller: &dyn RpcCaller) -> usize {
        let mut done = 0;
        loop {
            let job = {
                let mut pending = self.shared.lock_pending();
                pending.queue.pop_front()
            };
            let Some(job) = job else {
                return done;
            };
            finish(&self.shared, caller, job);
            done += 1;
        }
    }
}

/// 执行一条请求并写入缓存。写缓存先于清在途标记，避免中间态丢请求。
fn finish(shared: &Shared, caller: &dyn RpcCaller, job: Job) {
    let mut attempt = 0u32;
    let outcome = loop {
        match caller.call(&job.method, job.params.clone()) {
            Ok(value) => break Ok(value),
            Err(error) => {
                if attempt >= job.options.retries {
                    break Err(error);
                }
                let backoff = shared
                    .config
                    .backoff_ms
                    .get(attempt as usize)
                    .copied()
                    .unwrap_or_else(|| *shared.config.backoff_ms.last().unwrap_or(&0));
                attempt += 1;
                if backoff > 0 {
                    std::thread::sleep(Duration::from_millis(backoff));
                }
            }
        }
    };
    let (value, error) = match outcome {
        Ok(value) => (Some(value), None),
        Err(error) => (None, Some(error)),
    };
    let entry = Arc::new(Entry {
        value,
        error,
        revision: shared.revision.fetch_add(1, Ordering::Relaxed) + 1,
        finished_at_ms: shared.now_ms(),
        ttl_ms: job.options.ttl_ms,
    });
    if let Ok(mut results) = shared.results.write() {
        results.insert(job.key.clone(), entry);
    }
    shared.lock_pending().inflight.remove(&job.key);
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// 桩调用器：记录调用序列，前 `fail` 次返回错误。
    struct Stub {
        calls: Mutex<Vec<String>>,
        fail: Mutex<u32>,
    }

    impl Stub {
        fn new(fail: u32) -> Self {
            Self {
                calls: Mutex::new(Vec::new()),
                fail: Mutex::new(fail),
            }
        }

        fn calls(&self) -> Vec<String> {
            self.calls.lock().unwrap().clone()
        }
    }

    impl RpcCaller for Stub {
        fn call(&self, method: &str, _params: Value) -> Result<Value, String> {
            self.calls.lock().unwrap().push(method.to_owned());
            let mut fail = self.fail.lock().unwrap();
            if *fail > 0 {
                *fail -= 1;
                return Err("后端错误: 模拟失败".into());
            }
            Ok(json!({ "method": method }))
        }
    }

    fn new_hub() -> RpcHub {
        RpcHub::new(RpcConfig {
            backoff_ms: [0, 0],
        })
    }

    #[test]
    fn request_enqueues_and_poll_reports_pending_then_ready() {
        let hub = new_hub();
        let stub = Stub::new(0);
        assert!(hub.request("k", "catalog.search", json!({}), RequestOptions::cached(1_000)));
        assert_eq!(hub.queued(), 1);
        assert!(matches!(hub.poll("k"), Poll::Pending));
        assert_eq!(hub.drain(&stub), 1);
        let Poll::Ready(entry) = hub.poll("k") else {
            panic!("应已有结果");
        };
        assert!(entry.ok());
        assert_eq!(entry.value.as_ref().unwrap()["method"], "catalog.search");
        assert_eq!(stub.calls(), vec!["catalog.search".to_owned()]);
    }

    #[test]
    fn same_key_merges_while_inflight() {
        let hub = new_hub();
        let stub = Stub::new(0);
        assert!(hub.request("k", "catalog.search", json!({}), RequestOptions::cached(1_000)));
        assert!(hub.request("k", "catalog.search", json!({}), RequestOptions::cached(1_000)));
        assert_eq!(hub.queued(), 1, "同 key 在途请求应合并");
        hub.drain(&stub);
        assert_eq!(stub.calls().len(), 1);
    }

    #[test]
    fn fresh_cache_is_not_refetched_until_expired() {
        let stub = Stub::new(0);
        let expiring = new_hub();
        expiring.request("k", "catalog.search", json!({}), RequestOptions::cached(0));
        expiring.drain(&stub);
        assert!(
            expiring.request("k", "catalog.search", json!({}), RequestOptions::cached(0)),
            "ttl 为 0 的条目应立即过期并重新请求"
        );
        let hub = new_hub();
        hub.request("k", "catalog.search", json!({}), RequestOptions::cached(60_000));
        hub.drain(&stub);
        assert!(
            !hub.request("k", "catalog.search", json!({}), RequestOptions::cached(60_000)),
            "未过期缓存不应重复请求"
        );
        assert!(
            hub.request("k", "catalog.search", json!({}), RequestOptions::fresh(60_000)),
            "强制刷新应重新请求"
        );
        assert_eq!(hub.queued(), 1);
    }

    #[test]
    fn failure_retries_then_reports_error() {
        let hub = new_hub();
        let stub = Stub::new(3);
        hub.request("k", "catalog.search", json!({}), RequestOptions::cached(1_000));
        hub.drain(&stub);
        let Poll::Ready(entry) = hub.poll("k") else {
            panic!("应已有结果");
        };
        assert!(!entry.ok());
        assert!(entry.error.as_deref().unwrap().contains("模拟失败"));
        assert_eq!(stub.calls().len(), 3, "首次 + 两次重试");

        let strict = new_hub();
        let once = Stub::new(5);
        strict.request("k", "catalog.search", json!({}), RequestOptions::command());
        strict.drain(&once);
        assert_eq!(once.calls().len(), 1, "命令类不重试");
    }

    #[test]
    fn invalidate_drops_cache_and_prefix_drops_group() {
        let hub = new_hub();
        let stub = Stub::new(0);
        for key in ["playlist:1", "playlist:2", "artist:1"] {
            hub.request(key, "catalog.playlist", json!({}), RequestOptions::cached(60_000));
        }
        hub.drain(&stub);
        hub.invalidate("playlist:1");
        assert!(matches!(hub.poll("playlist:1"), Poll::Idle));
        assert!(matches!(hub.poll("playlist:2"), Poll::Ready(_)));
        hub.invalidate_prefix("playlist:");
        assert!(matches!(hub.poll("playlist:2"), Poll::Idle));
        assert!(matches!(hub.poll("artist:1"), Poll::Ready(_)));
    }

    #[test]
    fn worker_thread_serves_requests_without_blocking_caller() {
        let hub = new_hub();
        let stub = Arc::new(Stub::new(0));
        hub.spawn(Arc::clone(&stub) as Arc<dyn RpcCaller>);
        hub.request("k", "catalog.home", json!({}), RequestOptions::cached(60_000));
        let mut ready = false;
        for _ in 0..200 {
            if matches!(hub.poll("k"), Poll::Ready(_)) {
                ready = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(ready, "工作线程应在 1 秒内完成请求");
        assert_eq!(stub.calls(), vec!["catalog.home".to_owned()]);
    }
}
