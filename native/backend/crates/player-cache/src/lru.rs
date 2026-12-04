use crate::Cache;
use player_domain::PlayerResult;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CacheUsage {
    pub audio_bytes: u64,
    pub audio_count: u64,
    pub cover_bytes: u64,
    pub cover_count: u64,
}

impl CacheUsage {
    pub fn total_bytes(&self) -> u64 {
        self.audio_bytes + self.cover_bytes
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemovedFile {
    pub key: String,
    pub bytes: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EvictionReport {
    pub freed_bytes: u64,
    pub removed: Vec<RemovedFile>,
}

struct CacheFile {
    path: PathBuf,
    key: String,
    bytes: u64,
    modified: SystemTime,
}

impl Cache {
    pub fn usage(&self) -> CacheUsage {
        let mut usage = CacheUsage::default();
        for file in self.scan() {
            if file.key.starts_with("audio:") {
                usage.audio_bytes += file.bytes;
                usage.audio_count += 1;
            } else {
                usage.cover_bytes += file.bytes;
                usage.cover_count += 1;
            }
        }
        usage
    }

    /// 超出上限时按最近使用时间从旧到新删除，直到回落到上限以内。
    pub fn enforce_limit(&self, limit_bytes: u64) -> EvictionReport {
        let mut files = self.scan();
        let mut total: u64 = files.iter().map(|file| file.bytes).sum();
        if total <= limit_bytes {
            return EvictionReport::default();
        }
        files.sort_by_key(|file| file.modified);
        let mut report = EvictionReport::default();
        for file in files {
            if total <= limit_bytes {
                break;
            }
            if std::fs::remove_file(&file.path).is_ok() {
                total = total.saturating_sub(file.bytes);
                report.freed_bytes += file.bytes;
                report.removed.push(RemovedFile {
                    key: file.key,
                    bytes: file.bytes,
                });
            }
        }
        report
    }

    pub fn clear(&self, kind: &str) -> PlayerResult<EvictionReport> {
        let mut report = EvictionReport::default();
        let files = self.scan();
        for file in files {
            let matches = match kind {
                "all" => true,
                "audio" => file.key.starts_with("audio:"),
                "cover" => file.key.starts_with("cover:"),
                _ => false,
            };
            if matches && std::fs::remove_file(&file.path).is_ok() {
                report.freed_bytes += file.bytes;
                report.removed.push(RemovedFile {
                    key: file.key,
                    bytes: file.bytes,
                });
            }
        }
        // 清掉空目录，保持数据目录整洁。
        for sub in ["audio", "covers"] {
            if kind == "all"
                || (kind == "audio" && sub == "audio")
                || (kind == "cover" && sub == "covers")
            {
                remove_empty_dirs(&self.root.join(sub));
            }
        }
        Ok(report)
    }

    pub(crate) fn touch(&self, path: &Path) {
        if let Ok(file) = std::fs::OpenOptions::new().write(true).open(path) {
            let _ = file.set_modified(SystemTime::now());
        }
    }

    fn scan(&self) -> Vec<CacheFile> {
        let mut files = Vec::new();
        collect_audio(&self.root, &self.root.join("audio"), &mut files);
        collect_covers(&self.root.join("covers"), &mut files);
        files
    }
}

fn collect_audio(root: &Path, dir: &Path, files: &mut Vec<CacheFile>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_audio(root, &path, files);
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        let relative = path.strip_prefix(root.join("audio")).ok();
        let components: Vec<String> = relative
            .map(|value| {
                value
                    .components()
                    .map(|component| component.as_os_str().to_string_lossy().into_owned())
                    .collect()
            })
            .unwrap_or_default();
        if components.len() < 3 {
            continue;
        }
        let provider = components[0].clone();
        let native = components[components.len() - 2].clone();
        let file_name = components[components.len() - 1].clone();
        let quality = file_name.split('.').next().unwrap_or_default().to_string();
        files.push(CacheFile {
            key: format!("audio:{provider}:{native}:{quality}"),
            path,
            bytes: meta.len(),
            modified: meta.modified().unwrap_or(SystemTime::UNIX_EPOCH),
        });
    }
}

fn collect_covers(dir: &Path, files: &mut Vec<CacheFile>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        let name = entry.file_name().to_string_lossy().into_owned();
        let stem = name.trim_end_matches(".bin");
        let (hash, px) = stem.rsplit_once('-').unwrap_or((stem, "0"));
        files.push(CacheFile {
            key: format!("cover:{hash}:{px}"),
            path,
            bytes: meta.len(),
            modified: meta.modified().unwrap_or(SystemTime::UNIX_EPOCH),
        });
    }
}

fn remove_empty_dirs(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            remove_empty_dirs(&path);
            let _ = std::fs::remove_dir(&path);
        }
    }
}
