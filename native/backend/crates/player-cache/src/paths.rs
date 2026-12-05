use player_domain::ProviderId;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};

/// 平台 ID 与 native id 都可能含 `/`、`..`，一律先转成安全片段并附短哈希。
pub fn safe_segment(value: &str) -> String {
    let mut cleaned = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' => {
                cleaned.push(byte as char)
            }
            _ => cleaned.push('-'),
        }
    }
    let cleaned = cleaned.trim_matches('.').trim_matches('-');
    let cleaned = if cleaned.is_empty() { "item" } else { cleaned };
    format!("{cleaned}-{:08x}", hash(value) as u32)
}

pub fn hash(value: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}

pub fn audio_key(provider: ProviderId, native_id: &str, quality: &str) -> String {
    format!("audio:{}:{}:{}", provider, safe_segment(native_id), quality)
}

pub fn cover_key(cover_url: &str, px: u32) -> String {
    format!("cover:{:016x}:{px}", hash(cover_url))
}

pub fn audio_dir(root: &Path, provider: ProviderId, native_id: &str) -> PathBuf {
    root.join("audio")
        .join(provider.as_str())
        .join(safe_segment(native_id))
}

pub fn audio_path(
    root: &Path,
    provider: ProviderId,
    native_id: &str,
    quality: &str,
    extension: &str,
) -> PathBuf {
    let extension = extension.trim_start_matches('.').to_ascii_lowercase();
    let extension = if extension.is_empty() || extension.len() > 8 {
        "bin"
    } else {
        extension.as_str()
    };
    audio_dir(root, provider, native_id).join(format!("{}.{}", safe_segment(quality), extension))
}

pub fn cover_path(root: &Path, key: &str, px: u32) -> PathBuf {
    // Windows 文件名不允许 `:`；冒号会被解释为 NTFS 数据流，导致文件不出现在
    // 目录枚举里（缓存统计为 0）且无法被常规读取。缓存键只用于本机落盘，统一
    // 换成 `-` 不影响命中规则。
    let key = key.strip_prefix("cover:").unwrap_or(key).replace(':', "-");
    root.join("covers").join(format!("{key}-{px}.bin"))
}
