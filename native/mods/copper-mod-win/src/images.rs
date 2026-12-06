//! 封面流：按 URL 拉取封面 → WIC 解码并缩放 → 写进一张图集贴图（索引 2）。
//!
//! 分工：
//! - 后台线程：HTTP GET（本地美术代理，`http://host:port/art/...`）→ WIC 解码 + 缩放；
//! - 渲染线程：只做槽位分配（LRU 淘汰）、把解码结果拷进图集、给绘制方返回 UV。
//!
//! 渲染线程不做网络 IO，也不等锁：图集缓冲区只在渲染线程里写，后台线程只把结果放进队列。

use std::collections::{HashMap, HashSet, VecDeque};
use std::io::{Read, Write};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

/// 单张封面的边长（像素）。
pub const COVER_SIZE: u32 = 96;
/// 图集的列数与行数。
pub const ATLAS_COLS: u32 = 8;
pub const ATLAS_ROWS: u32 = 8;
/// 图集边长。
pub const ATLAS_SIZE: u32 = COVER_SIZE * ATLAS_COLS;
/// 贴图索引：封面图集。
pub const TEXTURE_ATLAS: u32 = 2;
/// 后台队列上限：超过后不再排队，避免无限堆积。
const QUEUE_LIMIT: usize = 48;
/// 单张封面响应的体积上限：超过就丢弃，避免异常响应把内存吃满。
const MAX_BODY: usize = 8 * 1024 * 1024;
/// 拉取失败后的重试次数上限（超过后一直停在占位，不再请求）。
const MAX_ATTEMPTS: u32 = 3;
/// 重试间隔（按帧计）：第一次失败后约 10 秒再试，逐次拉长。
const RETRY_FRAMES: u64 = 600;

/// 一张解码后的封面（BGRA，边长固定）。
#[derive(Debug, Clone, PartialEq)]
pub struct CoverBitmap {
    pub bgra: Vec<u8>,
}

static JOBS: OnceLock<Mutex<VecDeque<String>>> = OnceLock::new();
/// 后台结果：地址 + 位图；拉取或解码失败时位图为 `None`。
static RESULTS: OnceLock<Mutex<Vec<(String, Option<CoverBitmap>)>>> = OnceLock::new();
static STARTED: OnceLock<()> = OnceLock::new();
/// 当前图集（版本号 + 像素）。版本号变了 D3D11 才重新上传。
static ATLAS: OnceLock<Mutex<Option<(u64, Arc<Vec<u8>>)>>> = OnceLock::new();

fn jobs() -> &'static Mutex<VecDeque<String>> {
    JOBS.get_or_init(|| Mutex::new(VecDeque::new()))
}

fn results() -> &'static Mutex<Vec<(String, Option<CoverBitmap>)>> {
    RESULTS.get_or_init(|| Mutex::new(Vec::new()))
}

fn atlas_slot() -> &'static Mutex<Option<(u64, Arc<Vec<u8>>)>> {
    ATLAS.get_or_init(|| Mutex::new(None))
}

/// 启动后台线程（幂等）。必须在非渲染线程调用一次。
pub fn start() {
    STARTED.get_or_init(|| {
        let _ = std::thread::Builder::new()
            .name("copper-cover".to_owned())
            .spawn(|| loop {
                let job = jobs().lock().ok().and_then(|mut queue| queue.pop_front());
                let Some(url) = job else {
                    std::thread::sleep(Duration::from_millis(40));
                    continue;
                };
                // 失败也要回传：渲染线程据此安排重试，否则地址会永远停在占位。
                let bitmap = fetch_cover(&url);
                if let Ok(mut slot) = results().lock() {
                    slot.push((url, bitmap));
                }
            });
    });
}

/// 渲染线程的封面缓存：槽位、LRU、待处理集合与图集像素。
///
/// 只能通过 `new` 构造：槽位数与图集尺寸必须与常量一致。
#[derive(Debug)]
pub struct CoverCache {
    slots: Vec<Option<String>>,
    map: HashMap<String, usize>,
    /// 最近使用的槽位顺序（队尾最新）。
    order: VecDeque<usize>,
    pending: HashSet<String>,
    /// 拉取失败的地址：已失败次数与下一次可重试的帧号。
    failed: HashMap<String, (u32, u64)>,
    /// 已经过的帧数（`update` 每帧加一）。
    frame: u64,
    atlas: Vec<u8>,
    version: u64,
}

impl CoverCache {
    pub fn new() -> Self {
        Self {
            slots: vec![None; (ATLAS_COLS * ATLAS_ROWS) as usize],
            map: HashMap::new(),
            order: VecDeque::new(),
            pending: HashSet::new(),
            failed: HashMap::new(),
            frame: 0,
            atlas: vec![0; (ATLAS_SIZE * ATLAS_SIZE * 4) as usize],
            version: 0,
        }
    }

    /// 申请一张封面：命中缓存返回图集 UV，否则排队并返回 `None`。
    pub fn request(&mut self, url: &str) -> Option<[f32; 4]> {
        if url.is_empty() {
            return None;
        }
        if let Some(slot) = self.map.get(url).copied() {
            self.touch(slot);
            return Some(slot_uv(slot));
        }
        if !self.pending.contains(url) && self.retryable(url) {
            if let Ok(mut queue) = jobs().lock() {
                if queue.len() < QUEUE_LIMIT {
                    queue.push_back(url.to_owned());
                    self.pending.insert(url.to_owned());
                }
            }
        }
        None
    }

    /// 失败次数没到上限、且已经过了冷却期才重新排队。
    fn retryable(&self, url: &str) -> bool {
        match self.failed.get(url) {
            Some((attempts, at)) => *attempts < MAX_ATTEMPTS && self.frame >= *at,
            None => true,
        }
    }

    /// 记一次失败：冷却期按失败次数线性拉长，超过上限后不再重试。
    fn note_failure(&mut self, url: &str) {
        let attempts = self
            .failed
            .get(url)
            .map(|(attempts, _)| *attempts)
            .unwrap_or(0)
            .saturating_add(1);
        let at = self.frame + RETRY_FRAMES * u64::from(attempts);
        self.failed.insert(url.to_owned(), (attempts, at));
    }

    /// 每帧调用：把后台解码结果写进图集。
    pub fn update(&mut self) {
        self.frame = self.frame.wrapping_add(1);
        let drained: Vec<(String, Option<CoverBitmap>)> = match results().lock() {
            Ok(mut slot) => std::mem::take(&mut *slot),
            Err(_) => return,
        };
        for (url, bitmap) in drained {
            self.pending.remove(&url);
            let Some(bitmap) = bitmap else {
                self.note_failure(&url);
                continue;
            };
            if self.map.contains_key(&url)
                || bitmap.bgra.len() != (COVER_SIZE * COVER_SIZE * 4) as usize
            {
                continue;
            }
            self.failed.remove(&url);
            let slot = self.allocate();
            self.write_slot(slot, &bitmap.bgra);
            self.slots[slot] = Some(url.clone());
            self.map.insert(url, slot);
            self.touch(slot);
            self.version = self.version.wrapping_add(1);
        }
        if self.version > 0 {
            if let Ok(mut slot) = atlas_slot().lock() {
                let replace = slot.as_ref().map(|(version, _)| *version != self.version).unwrap_or(true);
                if replace {
                    *slot = Some((self.version, Arc::new(self.atlas.clone())));
                }
            }
        }
    }

    /// 取一个空闲槽位；没有就淘汰最久没用的。
    fn allocate(&mut self) -> usize {
        if let Some(slot) = self.slots.iter().position(Option::is_none) {
            return slot;
        }
        let slot = self.order.pop_front().unwrap_or(0);
        if let Some(url) = self.slots[slot].take() {
            self.map.remove(&url);
        }
        slot
    }

    fn touch(&mut self, slot: usize) {
        self.order.retain(|item| *item != slot);
        self.order.push_back(slot);
    }

    fn write_slot(&mut self, slot: usize, bgra: &[u8]) {
        let col = slot as u32 % ATLAS_COLS;
        let row = slot as u32 / ATLAS_COLS;
        let row_bytes = (COVER_SIZE * 4) as usize;
        for y in 0..COVER_SIZE as usize {
            let src = y * row_bytes;
            let dst = ((row * COVER_SIZE) as usize + y) * (ATLAS_SIZE as usize * 4)
                + (col * COVER_SIZE) as usize * 4;
            self.atlas[dst..dst + row_bytes].copy_from_slice(&bgra[src..src + row_bytes]);
        }
    }
}

/// 槽位在图集里的归一化 UV。
fn slot_uv(slot: usize) -> [f32; 4] {
    let col = slot as f32 % ATLAS_COLS as f32;
    let row = (slot / ATLAS_COLS as usize) as f32;
    let step = 1.0 / ATLAS_COLS as f32;
    // 留半个像素的边，避免相邻槽位被采样到。
    let pad = 0.5 / ATLAS_SIZE as f32;
    [
        col * step + pad,
        row * step + pad,
        (col + 1.0) * step - pad,
        (row + 1.0) * step - pad,
    ]
}

/// D3D11 后端取用：当前图集及其版本号（版本号变了才重新上传）。
pub fn current_atlas() -> Option<(u64, Arc<Vec<u8>>)> {
    atlas_slot().lock().ok().and_then(|slot| slot.clone())
}

/// 拉一张封面：HTTP GET → WIC 解码并缩放到 `COVER_SIZE`。
fn fetch_cover(url: &str) -> Option<CoverBitmap> {
    let bytes = http_get(url)?;
    let bgra = crate::qr::decode_scaled(&bytes, COVER_SIZE)?;
    Some(CoverBitmap { bgra })
}

/// 最小 HTTP/1.1 GET：只支持 `http://host[:port]/path`，够本地美术代理用。
fn http_get(url: &str) -> Option<Vec<u8>> {
    let rest = url.strip_prefix("http://")?;
    let (host_port, path) = match rest.find('/') {
        Some(index) => (&rest[..index], &rest[index..]),
        None => (rest, "/"),
    };
    let (host, port) = match host_port.rsplit_once(':') {
        Some((host, port)) => (host, port.parse::<u16>().ok()?),
        None => (host_port, 80),
    };
    let mut stream = std::net::TcpStream::connect((host, port)).ok()?;
    stream.set_read_timeout(Some(Duration::from_secs(8))).ok()?;
    stream.set_write_timeout(Some(Duration::from_secs(8))).ok()?;
    let request = format!(
        "GET {path} HTTP/1.1\r\nHost: {host_port}\r\nAccept: image/*\r\nConnection: close\r\nUser-Agent: copper-mod\r\n\r\n"
    );
    stream.write_all(request.as_bytes()).ok()?;
    // 头部先读到 `\r\n\r\n`，再按传输方式取正文。
    let mut raw = Vec::new();
    let mut byte = [0u8; 1];
    let split = loop {
        if raw.len() > 16 * 1024 {
            return None;
        }
        if stream.read(&mut byte).ok()? == 0 {
            return None;
        }
        raw.push(byte[0]);
        if let Some(index) = find_subslice(&raw, b"\r\n\r\n") {
            break index;
        }
    };
    let head = String::from_utf8_lossy(&raw[..split]).to_ascii_lowercase();
    if !head.starts_with("http/1.1 200") && !head.starts_with("http/1.0 200") {
        return None;
    }
    let chunked = head.contains("transfer-encoding: chunked");
    let length = content_length(&head);
    if let Some(length) = length {
        if length > MAX_BODY {
            return None;
        }
    }
    let mut body = raw[split + 4..].to_vec();
    if chunked {
        stream.read_to_end(&mut body).ok()?;
        body = dechunk(&body)?;
    } else if let Some(length) = length {
        // 已经读进来的部分加上剩下的，正好凑够 Content-Length。
        if body.len() > length {
            body.truncate(length);
        } else {
            let rest = length - body.len();
            let mut tail = vec![0u8; rest];
            stream.read_exact(&mut tail).ok()?;
            body.extend_from_slice(&tail);
        }
    } else {
        stream.read_to_end(&mut body).ok()?;
    }
    if body.is_empty() || body.len() > MAX_BODY {
        return None;
    }
    Some(body)
}

/// 从响应头里读 `Content-Length`。
fn content_length(head: &str) -> Option<usize> {
    let index = head.find("content-length:")? + "content-length:".len();
    let rest = &head[index..];
    let end = rest.find('\r').unwrap_or(rest.len());
    rest[..end].trim().parse().ok()
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

/// 去掉 chunked 编码的分块头。
fn dechunk(body: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(body.len());
    let mut cursor = 0;
    loop {
        let line_end = find_subslice(&body[cursor..], b"\r\n")? + cursor;
        let size = usize::from_str_radix(
            String::from_utf8_lossy(&body[cursor..line_end]).trim(),
            16,
        )
        .ok()?;
        if size == 0 {
            return Some(out);
        }
        let start = line_end + 2;
        let end = start + size;
        if end > body.len() {
            return None;
        }
        out.extend_from_slice(&body[start..end]);
        cursor = end + 2;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slot_uv_stays_inside_the_atlas() {
        for slot in 0..(ATLAS_COLS * ATLAS_ROWS) as usize {
            let uv = slot_uv(slot);
            assert!(uv[0] >= 0.0 && uv[2] <= 1.0, "slot {slot}");
            assert!(uv[1] >= 0.0 && uv[3] <= 1.0, "slot {slot}");
            assert!(uv[2] > uv[0] && uv[3] > uv[1], "slot {slot}");
        }
    }

    #[test]
    fn write_slot_copies_the_right_pixels() {
        let mut cache = CoverCache::new();
        let mut bgra = vec![0u8; (COVER_SIZE * COVER_SIZE * 4) as usize];
        for byte in bgra.iter_mut().step_by(4) {
            *byte = 0xff;
        }
        cache.write_slot(9, &bgra);
        // 第 9 号槽位：第 1 行第 1 列。
        let x = COVER_SIZE as usize;
        let y = COVER_SIZE as usize;
        let index = (y * ATLAS_SIZE as usize + x) * 4;
        assert_eq!(cache.atlas[index], 0xff);
        // 相邻槽位不受影响。
        assert_eq!(cache.atlas[index - 4], 0);
    }

    #[test]
    fn dechunk_drops_chunk_headers() {
        let body = b"4\r\nabcd\r\n2\r\nef\r\n0\r\n\r\n";
        assert_eq!(dechunk(body).as_deref(), Some(&b"abcdef"[..]));
        assert!(dechunk(b"zz\r\n").is_none());
    }

    #[test]
    fn http_get_rejects_non_http_urls() {
        assert!(http_get("https://example.invalid/a.png").is_none());
        assert!(http_get("data:image/png;base64,AA==").is_none());
    }

    #[test]
    fn content_length_reads_the_header_value() {
        let head = "http/1.1 200 ok\r\ncontent-type: image/jpeg\r\ncontent-length: 1234\r\n";
        assert_eq!(content_length(head), Some(1234));
        assert_eq!(content_length("http/1.1 200 ok\r\n"), None);
        assert_eq!(content_length("http/1.1 200 ok\r\ncontent-length: zz\r\n"), None);
    }

    #[test]
    fn request_queues_an_unknown_url_only_once() {
        let mut cache = CoverCache::new();
        let url = "http://127.0.0.1:1/cover-a.png";
        assert!(cache.request("").is_none(), "空地址不排队");
        assert!(cache.request(url).is_none(), "未命中缓存时返回 None");
        assert!(cache.pending.contains(url));
        assert_eq!(queued_times(url), 1);
        assert!(cache.request(url).is_none());
        assert_eq!(queued_times(url), 1, "同一条地址不重复排队");
    }

    #[test]
    fn failed_urls_retry_after_a_delay_and_then_stop() {
        let mut cache = CoverCache::new();
        let url = "http://127.0.0.1:1/cover-b.png";
        cache.note_failure(url);
        assert!(cache.request(url).is_none());
        assert_eq!(queued_times(url), 0, "冷却期内不重排");
        cache.frame += RETRY_FRAMES;
        assert!(cache.request(url).is_none());
        assert_eq!(queued_times(url), 1, "冷却结束后重排");
        // 连续失败到上限后不再重排。
        cache.pending.clear();
        cache.note_failure(url);
        cache.note_failure(url);
        cache.frame += RETRY_FRAMES * 4;
        assert!(cache.request(url).is_none());
        assert_eq!(queued_times(url), 1, "超过重试上限后不再排队");
    }

    /// 全局队列里某条地址出现了几次（测试之间用不同地址，互不干扰）。
    fn queued_times(url: &str) -> usize {
        jobs()
            .lock()
            .map(|queue| queue.iter().filter(|item| *item == url).count())
            .unwrap_or(0)
    }

    #[test]
    fn allocate_evicts_the_least_recently_used_slot() {
        let mut cache = CoverCache::new();
        let total = (ATLAS_COLS * ATLAS_ROWS) as usize;
        for slot in 0..total {
            let url = format!("cover:{slot}");
            cache.slots[slot] = Some(url.clone());
            cache.map.insert(url, slot);
            cache.touch(slot);
        }
        // 把 0 号重新用一次，1 号就成了最久没用的。
        cache.touch(0);
        let slot = cache.allocate();
        assert_eq!(slot, 1);
        assert!(!cache.map.contains_key("cover:1"));
        assert!(cache.map.contains_key("cover:0"));
    }
}
