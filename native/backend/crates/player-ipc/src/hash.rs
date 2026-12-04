use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

/// 稳定 SipHash（`DefaultHasher::new` 使用固定种子）。
///
/// 用途：token 摘要、曲目/歌词/封面块归属校验。只做一致性校验，不做加密。
pub fn stable_hash64(value: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hash_is_stable_and_distinct() {
        assert_eq!(stable_hash64("token"), stable_hash64("token"));
        assert_ne!(stable_hash64("token"), stable_hash64("tokem"));
        assert_ne!(stable_hash64(""), 0);
    }
}
