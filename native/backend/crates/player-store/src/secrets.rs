//! 扫码得到的 cookie 不进入宿主凭据库，也不进 SQLite。
//!
//! Windows 上用当前用户的 DPAPI 加密后写 `<data>/secrets.bin`；其他平台
//! 明确降级为进程内存（`is_persistent() == false`），退出即失效。

use player_domain::{ErrorCode, PlayerError, PlayerResult, ProviderId};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Mutex;

#[cfg(windows)]
use std::path::PathBuf;

#[cfg(windows)]
const SECRETS_FILE: &str = "secrets.bin";
#[cfg(windows)]
const MAGIC: &[u8; 5] = b"CPLR1";

pub struct Secrets {
    vault: Box<dyn Vault>,
    persistent: bool,
    notice: Option<String>,
}

impl Secrets {
    pub fn open(data_dir: &Path) -> Self {
        #[cfg(windows)]
        {
            let path = data_dir.join(SECRETS_FILE);
            match DpapiVault::open(path) {
                Ok(vault) => Self {
                    vault: Box::new(vault),
                    persistent: true,
                    notice: None,
                },
                Err(error) => Self {
                    vault: Box::new(MemoryVault::default()),
                    persistent: false,
                    notice: Some(format!("系统加密不可用，本次登录只保留在内存中（{error}）")),
                },
            }
        }
        #[cfg(not(windows))]
        {
            let _ = data_dir;
            Self {
                vault: Box::new(MemoryVault::default()),
                persistent: false,
                notice: Some("当前平台没有 DPAPI，本次登录只保留在内存中".into()),
            }
        }
    }

    pub fn is_persistent(&self) -> bool {
        self.persistent
    }

    pub fn notice(&self) -> Option<&str> {
        self.notice.as_deref()
    }

    pub fn get(&self, provider: ProviderId) -> Option<String> {
        self.vault.get(provider.as_str())
    }

    pub fn has(&self, provider: ProviderId) -> bool {
        self.get(provider).is_some_and(|cookie| !cookie.is_empty())
    }

    pub fn set(&self, provider: ProviderId, cookie: &str) -> PlayerResult<()> {
        self.vault.set(provider.as_str(), cookie).map_err(|error| {
            PlayerError::new(
                ErrorCode::Internal,
                format!("无法保存 {} 登录凭据: {error}", provider.label()),
            )
        })
    }

    pub fn remove(&self, provider: ProviderId) -> PlayerResult<()> {
        self.vault.remove(provider.as_str()).map_err(|error| {
            PlayerError::new(
                ErrorCode::StorageCorrupt,
                format!("无法删除 {} 登录凭据: {error}", provider.label()),
            )
        })
    }
}

trait Vault: Send + Sync {
    fn get(&self, key: &str) -> Option<String>;
    fn set(&self, key: &str, value: &str) -> std::io::Result<()>;
    fn remove(&self, key: &str) -> std::io::Result<()>;
}

#[derive(Default)]
struct MemoryVault {
    entries: Mutex<BTreeMap<String, String>>,
}

impl Vault for MemoryVault {
    fn get(&self, key: &str) -> Option<String> {
        self.lock().get(key).cloned()
    }

    fn set(&self, key: &str, value: &str) -> std::io::Result<()> {
        self.lock().insert(key.to_owned(), value.to_owned());
        Ok(())
    }

    fn remove(&self, key: &str) -> std::io::Result<()> {
        self.lock().remove(key);
        Ok(())
    }
}

impl MemoryVault {
    fn lock(&self) -> std::sync::MutexGuard<'_, BTreeMap<String, String>> {
        self.entries
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

#[cfg(windows)]
struct DpapiVault {
    path: PathBuf,
    entries: Mutex<BTreeMap<String, String>>,
}

#[cfg(windows)]
impl DpapiVault {
    fn open(path: PathBuf) -> std::io::Result<Self> {
        let entries = match std::fs::read(&path) {
            Ok(raw) if raw.starts_with(MAGIC) => {
                let plain = unprotect(&raw[MAGIC.len()..])?;
                serde_json::from_slice(&plain)
                    .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))?
            }
            Ok(_) => {
                // 旧格式或损坏：改名保留，避免覆盖掉可能可恢复的数据。
                let backup = path.with_extension("bin.corrupt");
                let _ = std::fs::rename(&path, backup);
                BTreeMap::new()
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => BTreeMap::new(),
            Err(error) => return Err(error),
        };
        Ok(Self {
            path,
            entries: Mutex::new(entries),
        })
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, BTreeMap<String, String>> {
        self.entries
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn flush(&self, entries: &BTreeMap<String, String>) -> std::io::Result<()> {
        let plain = serde_json::to_vec(entries)
            .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))?;
        let encrypted = protect(&plain)?;
        let mut buffer = Vec::with_capacity(MAGIC.len() + encrypted.len());
        buffer.extend_from_slice(MAGIC);
        buffer.extend_from_slice(&encrypted);
        let temporary = self.path.with_extension("bin.tmp");
        std::fs::write(&temporary, buffer)?;
        std::fs::rename(&temporary, &self.path)
    }
}

#[cfg(windows)]
impl Vault for DpapiVault {
    fn get(&self, key: &str) -> Option<String> {
        self.lock().get(key).cloned()
    }

    fn set(&self, key: &str, value: &str) -> std::io::Result<()> {
        let snapshot = {
            let mut entries = self.lock();
            entries.insert(key.to_owned(), value.to_owned());
            entries.clone()
        };
        self.flush(&snapshot)
    }

    fn remove(&self, key: &str) -> std::io::Result<()> {
        let snapshot = {
            let mut entries = self.lock();
            entries.remove(key);
            entries.clone()
        };
        self.flush(&snapshot)
    }
}

#[cfg(windows)]
fn protect(data: &[u8]) -> std::io::Result<Vec<u8>> {
    dpapi(data, true)
}

#[cfg(windows)]
fn unprotect(data: &[u8]) -> std::io::Result<Vec<u8>> {
    dpapi(data, false)
}

#[cfg(windows)]
fn dpapi(data: &[u8], encrypt: bool) -> std::io::Result<Vec<u8>> {
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };

    if data.is_empty() {
        return Ok(Vec::new());
    }
    let input = CRYPT_INTEGER_BLOB {
        cbData: data.len() as u32,
        pbData: data.as_ptr() as *mut u8,
    };
    let mut output = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: std::ptr::null_mut(),
    };
    let ok = unsafe {
        if encrypt {
            CryptProtectData(
                &input,
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        } else {
            CryptUnprotectData(
                &input,
                std::ptr::null_mut(),
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        }
    };
    if ok == 0 {
        return Err(std::io::Error::last_os_error());
    }
    let bytes =
        unsafe { std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec() };
    unsafe {
        LocalFree(output.pbData as *mut std::ffi::c_void);
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_vault_roundtrips_and_reports_non_persistent() {
        // 直接构造内存保险库：本用例验证的是 MemoryVault 本身，不能被 Windows
        // 上可用的 DPAPI 持久保险库替换掉。
        let secrets = Secrets {
            vault: Box::new(MemoryVault::default()),
            persistent: false,
            notice: None,
        };
        assert!(!secrets.is_persistent());
        assert!(secrets.get(ProviderId::Wy).is_none());
        secrets.set(ProviderId::Wy, "MUSIC_U=abc").unwrap();
        assert_eq!(secrets.get(ProviderId::Wy).as_deref(), Some("MUSIC_U=abc"));
        assert!(secrets.has(ProviderId::Wy));
        secrets.remove(ProviderId::Wy).unwrap();
        assert!(!secrets.has(ProviderId::Wy));
    }
}
