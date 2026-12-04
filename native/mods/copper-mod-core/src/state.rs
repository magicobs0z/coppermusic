use player_ipc::{status, StateSnapshot};
use std::time::{SystemTime, UNIX_EPOCH};

/// 本地状态镜像。渲染线程只读；位置按 `sampledAt + elapsed * rate` 插值。
#[derive(Debug, Default)]
pub struct StateMirror {
    snapshot: Option<StateSnapshot>,
    received_at_ms: u64,
}

impl StateMirror {
    pub fn update(&mut self, snapshot: StateSnapshot) {
        self.received_at_ms = now_epoch_ms();
        self.snapshot = Some(snapshot);
    }

    pub fn snapshot(&self) -> Option<&StateSnapshot> {
        self.snapshot.as_ref()
    }

    pub fn is_playing(&self) -> bool {
        self.snapshot
            .as_ref()
            .is_some_and(|snapshot| snapshot.status == status::PLAYING)
    }

    /// 端到端不依赖延迟：用采样点与速率本地推进。
    pub fn position_ms(&self) -> u64 {
        let Some(snapshot) = self.snapshot.as_ref() else {
            return 0;
        };
        let rate = snapshot.rate.max(0.0);
        if rate <= 0.0 || snapshot.status != status::PLAYING {
            return snapshot.position_ms;
        }
        let now = now_epoch_ms() as i64;
        let elapsed = (now - snapshot.sampled_at_epoch_ms).max(0) as f64;
        let position = snapshot.position_ms as f64 + elapsed * rate as f64;
        let position = position.max(0.0) as u64;
        if snapshot.duration_ms > 0 {
            position.min(snapshot.duration_ms)
        } else {
            position
        }
    }

    pub fn received_at_ms(&self) -> u64 {
        self.received_at_ms
    }
}

pub fn now_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}
