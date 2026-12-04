/// 相对时间：毫秒。
pub type Millis = u64;
/// Unix 纪元毫秒。
pub type EpochMillis = u64;

pub fn now_epoch_ms() -> EpochMillis {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}
