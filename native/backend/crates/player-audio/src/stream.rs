//! HTTP 渐进下载流：rodio 的 Decoder 通过 `Read + Seek` 边下边解。
//! 仅 Windows 引擎使用；其他平台保留实现以便未来 Android/宿主持有音频后端时复用。

use std::io::{self, Read, Seek, SeekFrom};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;

#[derive(Default)]
struct StreamState {
    bytes: Vec<u8>,
    finished: bool,
    error: Option<String>,
}

#[derive(Clone)]
pub struct HttpStream {
    shared: Arc<(Mutex<StreamState>, Condvar)>,
    position: u64,
}

impl HttpStream {
    /// 启动后台下载线程；`cache_target` 存在时同步写一份缓存文件。
    pub fn start(
        url: String,
        headers: Vec<(String, String)>,
        cache_target: Option<std::path::PathBuf>,
    ) -> Self {
        let shared = Arc::new((Mutex::new(StreamState::default()), Condvar::new()));
        let worker = Arc::clone(&shared);
        thread::Builder::new()
            .name("copper-audio-stream".into())
            .spawn(move || download(worker, url, headers, cache_target))
            .ok();
        Self {
            shared,
            position: 0,
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, StreamState> {
        let (lock, _) = &*self.shared;
        lock.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

fn download(
    shared: Arc<(Mutex<StreamState>, Condvar)>,
    url: String,
    headers: Vec<(String, String)>,
    cache_target: Option<std::path::PathBuf>,
) {
    let (lock, condvar) = &*shared;
    let result = (|| -> Result<(), String> {
        let client = reqwest::blocking::Client::builder()
            .timeout(std::time::Duration::from_secs(60))
            .build()
            .map_err(|error| error.to_string())?;
        let mut request = client.get(&url);
        for (key, value) in &headers {
            request = request.header(key.as_str(), value.as_str());
        }
        let mut response = request.send().map_err(|error| error.to_string())?;
        if !response.status().is_success() {
            return Err(format!("HTTP {}", response.status()));
        }
        let mut cache = match &cache_target {
            Some(path) => {
                if let Some(parent) = path.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                Some(std::fs::File::create(path).map_err(|error| error.to_string())?)
            }
            None => None,
        };
        let mut buffer = [0u8; 32 * 1024];
        loop {
            let read = response
                .read(&mut buffer)
                .map_err(|error| error.to_string())?;
            if read == 0 {
                break;
            }
            {
                let mut state = lock.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
                state.bytes.extend_from_slice(&buffer[..read]);
            }
            if let Some(file) = cache.as_mut() {
                use std::io::Write;
                file.write_all(&buffer[..read])
                    .map_err(|error| error.to_string())?;
            }
            condvar.notify_all();
        }
        Ok(())
    })();
    let mut state = lock.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    match result {
        Ok(()) => state.finished = true,
        Err(error) => {
            state.error = Some(error);
            state.finished = true;
        }
    }
    condvar.notify_all();
}

impl Read for HttpStream {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let (lock, condvar) = &*self.shared;
        let mut state = lock.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        loop {
            let available = state.bytes.len() as u64;
            if self.position < available {
                let start = self.position as usize;
                let count = buffer.len().min(state.bytes.len() - start);
                buffer[..count].copy_from_slice(&state.bytes[start..start + count]);
                self.position += count as u64;
                return Ok(count);
            }
            if let Some(error) = &state.error {
                return Err(io::Error::new(io::ErrorKind::Other, error.clone()));
            }
            if state.finished {
                return Ok(0);
            }
            state = condvar
                .wait(state)
                .unwrap_or_else(|poisoned| poisoned.into_inner());
        }
    }
}

impl Seek for HttpStream {
    fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
        let (lock, condvar) = &*self.shared;
        let mut state = lock.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let target = match position {
            SeekFrom::Start(value) => value,
            SeekFrom::Current(delta) => (self.position as i64 + delta).max(0) as u64,
            SeekFrom::End(delta) => {
                // 需要先知道总长度：等到下载结束。
                while !state.finished {
                    state = condvar
                        .wait(state)
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                }
                (state.bytes.len() as i64 + delta).max(0) as u64
            }
        };
        // 前向定位等待下载；后向定位要求仍在缓冲区里（缓冲区不会丢弃已下载数据）。
        while target > state.bytes.len() as u64 && !state.finished {
            state = condvar
                .wait(state)
                .unwrap_or_else(|poisoned| poisoned.into_inner());
        }
        if target > state.bytes.len() as u64 {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "seek past end",
            ));
        }
        self.position = target;
        Ok(target)
    }
}
