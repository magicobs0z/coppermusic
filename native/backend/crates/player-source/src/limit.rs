use std::sync::Arc;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

/// 所有平台请求共用的并发闸门，避免瞬时打爆平台接口。
#[derive(Clone)]
pub struct RequestGate {
    semaphore: Arc<Semaphore>,
}

impl RequestGate {
    pub fn new(permits: usize) -> Self {
        Self {
            semaphore: Arc::new(Semaphore::new(permits.max(1))),
        }
    }

    pub async fn acquire(&self) -> OwnedSemaphorePermit {
        self.semaphore
            .clone()
            .acquire_owned()
            .await
            .expect("request gate closed")
    }
}

impl Default for RequestGate {
    fn default() -> Self {
        Self::new(8)
    }
}
