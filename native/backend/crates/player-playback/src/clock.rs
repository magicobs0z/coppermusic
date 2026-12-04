use player_domain::EpochMillis;

/// 位置锚点：`anchor_ms` 是 `anchor_at` 时刻的输出位置，按 `rate` 插值。
#[derive(Debug, Clone, Copy)]
pub struct Clock {
    anchor_ms: u64,
    anchor_at: EpochMillis,
    rate: f64,
}

impl Clock {
    pub fn new() -> Self {
        Self {
            anchor_ms: 0,
            anchor_at: player_domain::now_epoch_ms(),
            rate: 0.0,
        }
    }

    pub fn reset(&mut self) {
        self.anchor_ms = 0;
        self.anchor_at = player_domain::now_epoch_ms();
        self.rate = 0.0;
    }

    pub fn set(&mut self, position_ms: u64, rate: f64) {
        self.anchor_ms = position_ms;
        self.anchor_at = player_domain::now_epoch_ms();
        self.rate = rate;
    }

    pub fn pause(&mut self, position_ms: u64) {
        self.set(position_ms, 0.0);
    }

    pub fn position_ms(&self) -> u64 {
        let elapsed = player_domain::now_epoch_ms().saturating_sub(self.anchor_at);
        self.anchor_ms
            .saturating_add((elapsed as f64 * self.rate.max(0.0)) as u64)
    }
}

impl Default for Clock {
    fn default() -> Self {
        Self::new()
    }
}
