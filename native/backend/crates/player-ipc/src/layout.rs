//! 固定布局：状态快照、命令、歌词块、封面块、主题块。
//!
//! 所有字段小端；字符串 UTF-8、NUL 填充，截断时回退到字符边界。
//! 偏移在此集中定义，`player-channel`（服务端）与 `copper-mod-core`（客户端）
//! 共用同一份实现，布局契约测试也在这里。

use crate::seqlock;

pub const STATE_MAGIC: u32 = u32::from_le_bytes(*b"CPST");
pub const COMMAND_MAGIC: u32 = u32::from_le_bytes(*b"CPCM");
pub const LYRIC_MAGIC: u32 = u32::from_le_bytes(*b"CPLY");
pub const COVER_MAGIC: u32 = u32::from_le_bytes(*b"CPCV");
pub const THEME_MAGIC: u32 = u32::from_le_bytes(*b"CPTH");
pub const PROTOCOL_VERSION: u16 = 1;

/// 状态块大小。头部 560 B + 64 条队列 × 228 B = 15152 B，向上取整到 16 KiB。
pub const STATE_BYTES: usize = 16 * 1024;
pub const STATE_SEQ_OFFSET: usize = 8;

pub const COMMAND_SLOTS: usize = 256;
pub const COMMAND_BYTES: usize = 64;
/// 环：head 64 B + tail 64 B + 256 槽 × 64 B。
pub const RING_BYTES: usize = 128 + COMMAND_SLOTS * COMMAND_BYTES;

pub const LYRIC_BYTES: usize = 512 * 1024;
/// 4 MiB 像素 + 64 B 头部余量，保证 1024×1024 BGRA 可完整写入。
pub const COVER_BYTES: usize = 4 * 1024 * 1024 + 64;
/// 主题块：内核下发的令牌 JSON 原文，16 KiB 足够容纳完整语义令牌表。
pub const THEME_BYTES: usize = 16 * 1024;

const STATE_QUEUE_OFFSET: usize = 560;
const QUEUE_ITEM_BYTES: usize = 228;
const STATE_MAX_QUEUE: usize = 64;

const LYRIC_DATA_OFFSET: usize = 8224;
const LYRIC_DATA_BYTES: usize = 480_000;
const LYRIC_MAX_LINES: usize = 2048;

const COVER_HEADER_OFFSET: usize = 40;
const COVER_PIXELS: usize = COVER_BYTES - COVER_HEADER_OFFSET;

pub mod status {
    pub const IDLE: u8 = 0;
    pub const LOADING: u8 = 1;
    pub const PLAYING: u8 = 2;
    pub const PAUSED: u8 = 3;
    pub const ERROR: u8 = 4;
}

pub mod flags {
    pub const CAN_SEEK: u32 = 1 << 0;
    pub const LOGGED_IN: u32 = 1 << 1;
    pub const RESOLVER_FALLBACK: u32 = 1 << 2;
}

pub mod lyric_flags {
    /// 文本以 `\0` 分隔主歌词与翻译。
    pub const HAS_TRANSLATION: u16 = 1 << 0;
}

pub mod repeat {
    pub const OFF: u8 = 0;
    pub const ALL: u8 = 1;
    pub const ONE: u8 = 2;
}

pub mod quality {
    pub const K128: u8 = 0;
    pub const K320: u8 = 1;
    pub const FLAC: u8 = 2;
    pub const FLAC24: u8 = 3;
    pub const HIRES: u8 = 4;
}

/// 命令操作码，与设计文档 §4.3 对齐。
pub mod ops {
    /// `flags & 1` 为 1 表示播放，0 表示暂停。
    pub const SET_PLAYING: u16 = 1;
    pub const TOGGLE: u16 = 2;
    pub const NEXT: u16 = 3;
    pub const PREVIOUS: u16 = 4;
    pub const SEEK: u16 = 5;
    pub const VOLUME: u16 = 6;
    pub const MODE: u16 = 7;
    pub const QUALITY: u16 = 8;
    pub const JUMP: u16 = 9;
    pub const CLEAR: u16 = 10;
    /// 保留：输出设备 ID 无法塞进 64 B，模组改用 WS 冷路径。
    pub const SET_OUTPUT_DEVICE: u16 = 11;
    pub const PING: u16 = 12;
}

/// 命令操作码的完整表，供客户端/契约测试遍历。
pub const COMMAND_OPS: &[u16] = &[
    ops::SET_PLAYING,
    ops::TOGGLE,
    ops::NEXT,
    ops::PREVIOUS,
    ops::SEEK,
    ops::VOLUME,
    ops::MODE,
    ops::QUALITY,
    ops::JUMP,
    ops::CLEAR,
    ops::SET_OUTPUT_DEVICE,
    ops::PING,
];

#[derive(Debug, Clone, Default, PartialEq)]
pub struct QueueItemSnapshot {
    pub id: String,
    pub title: String,
    pub artists: String,
    pub duration_ms: u32,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct StateSnapshot {
    pub status: u8,
    pub repeat: u8,
    pub shuffle: bool,
    pub quality: u8,
    pub flags: u32,
    pub volume: f32,
    pub rate: f32,
    pub position_ms: u64,
    pub sampled_at_epoch_ms: i64,
    pub duration_ms: u64,
    pub queue_index: u32,
    pub queue_length: u32,
    pub accent_rgb: u32,
    pub error_code: u16,
    pub track_id: String,
    pub title: String,
    pub artists: String,
    pub album: String,
    pub cover_key: String,
    pub queue_version: u32,
    pub queue: Vec<QueueItemSnapshot>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CommandV1 {
    pub op: u16,
    pub flags: u16,
    pub seq: u64,
    pub a: u64,
    pub b: u64,
    pub c: u64,
    pub token_hash: u64,
}

impl CommandV1 {
    pub fn new(op: u16, token_hash: u64, seq: u64) -> Self {
        Self {
            op,
            token_hash,
            seq,
            ..Default::default()
        }
    }

    pub fn encode(&self) -> [u8; COMMAND_BYTES] {
        let mut out = [0u8; COMMAND_BYTES];
        put_u32(&mut out, 0, COMMAND_MAGIC);
        put_u16(&mut out, 4, self.op);
        put_u16(&mut out, 6, self.flags);
        put_u64(&mut out, 8, self.seq);
        put_u64(&mut out, 16, self.a);
        put_u64(&mut out, 24, self.b);
        put_u64(&mut out, 32, self.c);
        put_u64(&mut out, 40, self.token_hash);
        out
    }

    pub fn decode(src: &[u8]) -> Option<Self> {
        if src.len() < COMMAND_BYTES || get_u32(src, 0) != COMMAND_MAGIC {
            return None;
        }
        Some(Self {
            op: get_u16(src, 4),
            flags: get_u16(src, 6),
            seq: get_u64(src, 8),
            a: get_u64(src, 16),
            b: get_u64(src, 24),
            c: get_u64(src, 32),
            token_hash: get_u64(src, 40),
        })
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LyricLineData {
    pub start_ms: u32,
    pub end_ms: u32,
    pub flags: u16,
    /// 主歌词；`flags & HAS_TRANSLATION != 0` 时以 `\0` 分隔翻译。
    pub text: String,
}

#[derive(Debug, Clone)]
pub struct CoverImage {
    pub width: u32,
    pub height: u32,
    pub stride: u32,
    /// BGRA8，长度必须等于 `stride * height`。
    pub bgra: Vec<u8>,
}

// ---------------------------------------------------------------- state

pub fn encode_state(dst: &mut [u8], snapshot: &StateSnapshot) {
    assert!(dst.len() >= STATE_BYTES, "state buffer too small");
    // 保留 seq（8..16），写侧 seqlock 依赖它保持奇数。
    dst[..8].fill(0);
    dst[16..STATE_BYTES].fill(0);
    put_u32(dst, 0, STATE_MAGIC);
    put_u16(dst, 4, PROTOCOL_VERSION);
    put_u16(dst, 6, STATE_BYTES as u16);
    put_u8(dst, 16, snapshot.status);
    put_u8(dst, 17, snapshot.repeat);
    put_u8(dst, 18, u8::from(snapshot.shuffle));
    put_u8(dst, 19, snapshot.quality);
    put_u32(dst, 20, snapshot.flags);
    put_f32(dst, 24, snapshot.volume);
    put_f32(dst, 28, snapshot.rate);
    put_u64(dst, 32, snapshot.position_ms);
    put_i64(dst, 40, snapshot.sampled_at_epoch_ms);
    put_u64(dst, 48, snapshot.duration_ms);
    put_u32(dst, 56, snapshot.queue_index);
    put_u32(dst, 60, snapshot.queue_length);
    put_u32(dst, 64, snapshot.accent_rgb);
    put_u16(dst, 68, snapshot.error_code);
    put_str(dst, 72, 48, &snapshot.track_id);
    put_str(dst, 120, 128, &snapshot.title);
    put_str(dst, 248, 128, &snapshot.artists);
    put_str(dst, 376, 96, &snapshot.album);
    put_str(dst, 472, 80, &snapshot.cover_key);
    put_u32(dst, 552, snapshot.queue_version);
    let count = snapshot.queue.len().min(STATE_MAX_QUEUE);
    put_u32(dst, 556, count as u32);
    for (index, item) in snapshot.queue.iter().take(count).enumerate() {
        let base = STATE_QUEUE_OFFSET + index * QUEUE_ITEM_BYTES;
        put_str(dst, base, 48, &item.id);
        put_str(dst, base + 48, 128, &item.title);
        put_str(dst, base + 176, 48, &item.artists);
        put_u32(dst, base + 224, item.duration_ms);
    }
}

pub fn decode_state(src: &[u8]) -> Option<StateSnapshot> {
    if src.len() < STATE_BYTES || get_u32(src, 0) != STATE_MAGIC {
        return None;
    }
    if get_u16(src, 4) != PROTOCOL_VERSION || get_u16(src, 6) as usize != STATE_BYTES {
        return None;
    }
    let count = (get_u32(src, 556) as usize).min(STATE_MAX_QUEUE);
    let mut queue = Vec::with_capacity(count);
    for index in 0..count {
        let base = STATE_QUEUE_OFFSET + index * QUEUE_ITEM_BYTES;
        queue.push(QueueItemSnapshot {
            id: get_str(src, base, 48),
            title: get_str(src, base + 48, 128),
            artists: get_str(src, base + 176, 48),
            duration_ms: get_u32(src, base + 224),
        });
    }
    Some(StateSnapshot {
        status: get_u8(src, 16),
        repeat: get_u8(src, 17),
        shuffle: get_u8(src, 18) != 0,
        quality: get_u8(src, 19),
        flags: get_u32(src, 20),
        volume: get_f32(src, 24),
        rate: get_f32(src, 28),
        position_ms: get_u64(src, 32),
        sampled_at_epoch_ms: get_i64(src, 40),
        duration_ms: get_u64(src, 48),
        queue_index: get_u32(src, 56),
        queue_length: get_u32(src, 60),
        accent_rgb: get_u32(src, 64),
        error_code: get_u16(src, 68),
        track_id: get_str(src, 72, 48),
        title: get_str(src, 120, 128),
        artists: get_str(src, 248, 128),
        album: get_str(src, 376, 96),
        cover_key: get_str(src, 472, 80),
        queue_version: get_u32(src, 552),
        queue,
    })
}

/// # Safety
/// `base` 必须指向至少 [`STATE_BYTES`] 字节、8 字节对齐的可写映射。
pub unsafe fn write_state(base: *mut u8, snapshot: &StateSnapshot) {
    let seq = seqlock::begin_write(base, STATE_SEQ_OFFSET);
    let dst = std::slice::from_raw_parts_mut(base, STATE_BYTES);
    encode_state(dst, snapshot);
    seqlock::end_write(base, STATE_SEQ_OFFSET, seq);
}

/// # Safety
/// `base` 必须指向至少 [`STATE_BYTES`] 字节、8 字节对齐的可读映射。
pub unsafe fn read_state(base: *const u8) -> Option<StateSnapshot> {
    for _ in 0..3 {
        let seq = seqlock::begin_read(base, STATE_SEQ_OFFSET)?;
        let src = std::slice::from_raw_parts(base, STATE_BYTES);
        let decoded = decode_state(src);
        if seqlock::end_read(base, STATE_SEQ_OFFSET, seq) {
            return decoded;
        }
    }
    None
}

// ---------------------------------------------------------------- lyric

pub fn encode_lyric(
    dst: &mut [u8],
    track_hash: u64,
    format: u16,
    lines: &[LyricLineData],
) -> (u32, u32) {
    assert!(dst.len() >= LYRIC_BYTES, "lyric buffer too small");
    // 保留 seq（8..16）。
    dst[..8].fill(0);
    dst[16..LYRIC_BYTES].fill(0);
    put_u32(dst, 0, LYRIC_MAGIC);
    put_u16(dst, 4, PROTOCOL_VERSION);
    put_u16(dst, 6, format);
    put_u64(dst, 16, track_hash);
    let mut cursor = 0usize;
    let mut count = 0usize;
    for line in lines.iter().take(LYRIC_MAX_LINES) {
        let text = truncate_utf8(&line.text, u16::MAX as usize);
        let need = 12 + text.len();
        if cursor + need > LYRIC_DATA_BYTES {
            break;
        }
        let offset = LYRIC_DATA_OFFSET + cursor;
        put_u32(dst, offset, line.start_ms);
        put_u32(dst, offset + 4, line.end_ms);
        put_u16(dst, offset + 8, line.flags);
        put_u16(dst, offset + 10, text.len() as u16);
        dst[offset + 12..offset + 12 + text.len()].copy_from_slice(text.as_bytes());
        put_u32(dst, 32 + count * 4, cursor as u32);
        cursor += need;
        count += 1;
    }
    put_u32(dst, 24, count as u32);
    put_u32(dst, 28, cursor as u32);
    (count as u32, cursor as u32)
}

pub fn decode_lyric(src: &[u8]) -> Option<(u64, u16, Vec<LyricLineData>)> {
    if src.len() < LYRIC_BYTES || get_u32(src, 0) != LYRIC_MAGIC {
        return None;
    }
    if get_u16(src, 4) != PROTOCOL_VERSION {
        return None;
    }
    let format = get_u16(src, 6);
    let track_hash = get_u64(src, 16);
    let count = (get_u32(src, 24) as usize).min(LYRIC_MAX_LINES);
    let text_bytes = (get_u32(src, 28) as usize).min(LYRIC_DATA_BYTES);
    let mut lines = Vec::with_capacity(count);
    for index in 0..count {
        let cursor = get_u32(src, 32 + index * 4) as usize;
        if cursor + 12 > text_bytes {
            break;
        }
        let offset = LYRIC_DATA_OFFSET + cursor;
        let start_ms = get_u32(src, offset);
        let end_ms = get_u32(src, offset + 4);
        let flags = get_u16(src, offset + 8);
        let len = get_u16(src, offset + 10) as usize;
        if cursor + 12 + len > text_bytes {
            break;
        }
        let text = String::from_utf8_lossy(&src[offset + 12..offset + 12 + len]).into_owned();
        lines.push(LyricLineData {
            start_ms,
            end_ms,
            flags,
            text,
        });
    }
    Some((track_hash, format, lines))
}

/// # Safety
/// `base` 必须指向至少 [`LYRIC_BYTES`] 字节、8 字节对齐的可写映射。
pub unsafe fn write_lyric(
    base: *mut u8,
    track_hash: u64,
    format: u16,
    lines: &[LyricLineData],
) -> (u32, u32) {
    let seq = seqlock::begin_write(base, STATE_SEQ_OFFSET);
    let dst = std::slice::from_raw_parts_mut(base, LYRIC_BYTES);
    let result = encode_lyric(dst, track_hash, format, lines);
    seqlock::end_write(base, STATE_SEQ_OFFSET, seq);
    result
}

/// # Safety
/// `base` 必须指向至少 [`LYRIC_BYTES`] 字节、8 字节对齐的可读映射。
pub unsafe fn read_lyric(base: *const u8) -> Option<(u64, u16, Vec<LyricLineData>)> {
    for _ in 0..3 {
        let seq = seqlock::begin_read(base, STATE_SEQ_OFFSET)?;
        let src = std::slice::from_raw_parts(base, LYRIC_BYTES);
        let decoded = decode_lyric(src);
        if seqlock::end_read(base, STATE_SEQ_OFFSET, seq) {
            return decoded;
        }
    }
    None
}

// ---------------------------------------------------------------- cover

pub fn encode_cover(dst: &mut [u8], track_hash: u64, image: &CoverImage) -> bool {
    if dst.len() < COVER_BYTES {
        return false;
    }
    if image.width == 0 || image.height == 0 {
        return false;
    }
    if image.stride < image.width.saturating_mul(4) {
        return false;
    }
    let needed = image.stride as usize * image.height as usize;
    if needed > COVER_PIXELS || image.bgra.len() < needed {
        return false;
    }
    // 保留 seq（8..16）。
    dst[..8].fill(0);
    dst[16..COVER_BYTES].fill(0);
    put_u32(dst, 0, COVER_MAGIC);
    put_u16(dst, 4, PROTOCOL_VERSION);
    put_u16(dst, 6, 0); // BGRA8
    put_u64(dst, 16, track_hash);
    put_u32(dst, 24, image.width);
    put_u32(dst, 28, image.height);
    put_u32(dst, 32, image.stride);
    put_u32(dst, 36, needed as u32);
    dst[COVER_HEADER_OFFSET..COVER_HEADER_OFFSET + needed].copy_from_slice(&image.bgra[..needed]);
    true
}

pub fn decode_cover(src: &[u8]) -> Option<(u64, CoverImage)> {
    if src.len() < COVER_BYTES || get_u32(src, 0) != COVER_MAGIC {
        return None;
    }
    if get_u16(src, 4) != PROTOCOL_VERSION || get_u16(src, 6) != 0 {
        return None;
    }
    let track_hash = get_u64(src, 16);
    let width = get_u32(src, 24);
    let height = get_u32(src, 28);
    let stride = get_u32(src, 32);
    let bytes = get_u32(src, 36) as usize;
    if width == 0 || height == 0 || bytes > COVER_PIXELS || stride < width.saturating_mul(4) {
        return None;
    }
    Some((
        track_hash,
        CoverImage {
            width,
            height,
            stride,
            bgra: src[COVER_HEADER_OFFSET..COVER_HEADER_OFFSET + bytes].to_vec(),
        },
    ))
}

/// # Safety
/// `base` 必须指向至少 [`COVER_BYTES`] 字节、8 字节对齐的可写映射。
pub unsafe fn write_cover(base: *mut u8, track_hash: u64, image: &CoverImage) -> bool {
    let seq = seqlock::begin_write(base, STATE_SEQ_OFFSET);
    let dst = std::slice::from_raw_parts_mut(base, COVER_BYTES);
    let ok = encode_cover(dst, track_hash, image);
    seqlock::end_write(base, STATE_SEQ_OFFSET, seq);
    ok
}

/// # Safety
/// `base` 必须指向至少 [`COVER_BYTES`] 字节、8 字节对齐的可读映射。
pub unsafe fn read_cover(base: *const u8) -> Option<(u64, CoverImage)> {
    for _ in 0..3 {
        let seq = seqlock::begin_read(base, STATE_SEQ_OFFSET)?;
        let src = std::slice::from_raw_parts(base, COVER_BYTES);
        let decoded = decode_cover(src);
        if seqlock::end_read(base, STATE_SEQ_OFFSET, seq) {
            return decoded;
        }
    }
    None
}

// ---------------------------------------------------------------- theme

const THEME_REVISION_OFFSET: usize = 16;
const THEME_LEN_OFFSET: usize = 24;
const THEME_JSON_OFFSET: usize = 32;
const THEME_JSON_BYTES: usize = THEME_BYTES - THEME_JSON_OFFSET;

/// 写入主题块。`json` 是内核 `theme.get` 的原文；超长或缓冲区过小返回 false。
pub fn encode_theme(dst: &mut [u8], revision: u64, json: &str) -> bool {
    if dst.len() < THEME_BYTES {
        return false;
    }
    let bytes = json.as_bytes();
    if bytes.len() > THEME_JSON_BYTES {
        return false;
    }
    // 保留 seq（8..16）。
    dst[..8].fill(0);
    dst[16..THEME_BYTES].fill(0);
    put_u32(dst, 0, THEME_MAGIC);
    put_u16(dst, 4, PROTOCOL_VERSION);
    put_u16(dst, 6, 0);
    put_u64(dst, THEME_REVISION_OFFSET, revision);
    put_u32(dst, THEME_LEN_OFFSET, bytes.len() as u32);
    dst[THEME_JSON_OFFSET..THEME_JSON_OFFSET + bytes.len()].copy_from_slice(bytes);
    true
}

pub fn decode_theme(src: &[u8]) -> Option<(u64, String)> {
    if src.len() < THEME_BYTES || get_u32(src, 0) != THEME_MAGIC {
        return None;
    }
    if get_u16(src, 4) != PROTOCOL_VERSION {
        return None;
    }
    let len = get_u32(src, THEME_LEN_OFFSET) as usize;
    if len > THEME_JSON_BYTES {
        return None;
    }
    let json = String::from_utf8_lossy(&src[THEME_JSON_OFFSET..THEME_JSON_OFFSET + len]).into_owned();
    Some((get_u64(src, THEME_REVISION_OFFSET), json))
}

/// # Safety
/// `base` 必须指向至少 [`THEME_BYTES`] 字节、8 字节对齐的可写映射。
pub unsafe fn write_theme(base: *mut u8, revision: u64, json: &str) -> bool {
    let seq = seqlock::begin_write(base, STATE_SEQ_OFFSET);
    let dst = std::slice::from_raw_parts_mut(base, THEME_BYTES);
    let ok = encode_theme(dst, revision, json);
    seqlock::end_write(base, STATE_SEQ_OFFSET, seq);
    ok
}

/// # Safety
/// `base` 必须指向至少 [`THEME_BYTES`] 字节、8 字节对齐的可读映射。
pub unsafe fn read_theme(base: *const u8) -> Option<(u64, String)> {
    for _ in 0..3 {
        let seq = seqlock::begin_read(base, STATE_SEQ_OFFSET)?;
        let src = std::slice::from_raw_parts(base, THEME_BYTES);
        let decoded = decode_theme(src);
        if seqlock::end_read(base, STATE_SEQ_OFFSET, seq) {
            return decoded;
        }
    }
    None
}

/// 只读修订号：渲染线程每帧调用，避免在主题未变时反复拷贝 JSON。
///
/// # Safety
/// `base` 必须指向至少 [`THEME_BYTES`] 字节、8 字节对齐的可读映射。
pub unsafe fn theme_revision(base: *const u8) -> Option<u64> {
    for _ in 0..3 {
        let seq = seqlock::begin_read(base, STATE_SEQ_OFFSET)?;
        let src = std::slice::from_raw_parts(base, THEME_BYTES);
        let valid = get_u32(src, 0) == THEME_MAGIC && get_u16(src, 4) == PROTOCOL_VERSION;
        let revision = get_u64(src, THEME_REVISION_OFFSET);
        if seqlock::end_read(base, STATE_SEQ_OFFSET, seq) {
            return valid.then_some(revision);
        }
    }
    None
}

// ---------------------------------------------------------------- helpers

fn truncate_utf8(value: &str, max: usize) -> &str {
    if value.len() <= max {
        return value;
    }
    let mut end = max;
    while end > 0 && !value.is_char_boundary(end) {
        end -= 1;
    }
    &value[..end]
}

fn put_str(dst: &mut [u8], offset: usize, capacity: usize, value: &str) {
    let bytes = truncate_utf8(value, capacity).as_bytes();
    dst[offset..offset + bytes.len()].copy_from_slice(bytes);
}

fn get_str(src: &[u8], offset: usize, capacity: usize) -> String {
    let slice = &src[offset..offset + capacity];
    let end = slice.iter().position(|byte| *byte == 0).unwrap_or(capacity);
    String::from_utf8_lossy(&slice[..end]).into_owned()
}

fn put_u8(dst: &mut [u8], offset: usize, value: u8) {
    dst[offset] = value;
}

fn put_u16(dst: &mut [u8], offset: usize, value: u16) {
    dst[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
}

fn put_u32(dst: &mut [u8], offset: usize, value: u32) {
    dst[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}

fn put_u64(dst: &mut [u8], offset: usize, value: u64) {
    dst[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
}

fn put_i64(dst: &mut [u8], offset: usize, value: i64) {
    dst[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
}

fn put_f32(dst: &mut [u8], offset: usize, value: f32) {
    dst[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}

fn get_u8(src: &[u8], offset: usize) -> u8 {
    src[offset]
}

fn get_u16(src: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes([src[offset], src[offset + 1]])
}

fn get_u32(src: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes([
        src[offset],
        src[offset + 1],
        src[offset + 2],
        src[offset + 3],
    ])
}

fn get_u64(src: &[u8], offset: usize) -> u64 {
    let mut bytes = [0u8; 8];
    bytes.copy_from_slice(&src[offset..offset + 8]);
    u64::from_le_bytes(bytes)
}

fn get_i64(src: &[u8], offset: usize) -> i64 {
    let mut bytes = [0u8; 8];
    bytes.copy_from_slice(&src[offset..offset + 8]);
    i64::from_le_bytes(bytes)
}

fn get_f32(src: &[u8], offset: usize) -> f32 {
    f32::from_le_bytes([
        src[offset],
        src[offset + 1],
        src[offset + 2],
        src[offset + 3],
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_state() -> StateSnapshot {
        StateSnapshot {
            status: status::PLAYING,
            repeat: repeat::ALL,
            shuffle: true,
            quality: quality::FLAC,
            flags: flags::CAN_SEEK | flags::LOGGED_IN,
            volume: 0.75,
            rate: 1.0,
            position_ms: 42_500,
            sampled_at_epoch_ms: 1_700_000_000_000,
            duration_ms: 245_000,
            queue_index: 1,
            queue_length: 3,
            accent_rgb: 0x3366ff,
            error_code: 0,
            track_id: "wy:123".into(),
            title: "晴天".into(),
            artists: "周杰伦".into(),
            album: "叶惠美".into(),
            cover_key: "wy:123".into(),
            queue_version: 7,
            queue: (0..3)
                .map(|index| QueueItemSnapshot {
                    id: format!("wy:{index}"),
                    title: format!("song-{index}"),
                    artists: "artist".into(),
                    duration_ms: 180_000,
                })
                .collect(),
        }
    }

    #[test]
    fn state_layout_matches_contract() {
        assert_eq!(STATE_BYTES, 16 * 1024);
        assert_eq!(COMMAND_BYTES, 64);
        assert_eq!(COMMAND_SLOTS, 256);
        assert_eq!(RING_BYTES, 128 + 16 * 1024);
        assert_eq!(LYRIC_BYTES, 512 * 1024);
        assert_eq!(COVER_BYTES, 4 * 1024 * 1024 + 64);
        let mut bytes = vec![0u8; STATE_BYTES];
        encode_state(&mut bytes, &sample_state());
        assert_eq!(&bytes[0..4], b"CPST");
        assert_eq!(get_u16(&bytes, 4), 1);
        assert_eq!(get_u16(&bytes, 6), STATE_BYTES as u16);
        // 头部 + 64 条队列仍在块内。
        assert!(STATE_QUEUE_OFFSET + STATE_MAX_QUEUE * QUEUE_ITEM_BYTES <= STATE_BYTES);
        assert_eq!(get_u32(&bytes, 552), 7);
    }

    #[test]
    fn state_roundtrip_handles_utf8_and_truncation() {
        let mut bytes = vec![0u8; STATE_BYTES];
        let mut state = sample_state();
        state.title = "长".repeat(200);
        state.queue[0].artists = "艺".repeat(60);
        encode_state(&mut bytes, &state);
        let decoded = decode_state(&bytes).unwrap();
        assert_eq!(decoded.position_ms, 42_500);
        assert_eq!(decoded.volume, 0.75);
        assert!(decoded.title.chars().all(|ch| ch == '长'));
        assert!(decoded.title.len() <= 128);
        assert!(decoded.queue[0].artists.len() <= 48);
        assert_eq!(decoded.queue.len(), 3);
    }

    #[test]
    fn command_roundtrip_and_rejects_bad_magic() {
        let command = CommandV1 {
            op: ops::SEEK,
            flags: 3,
            seq: 99,
            a: 12_345,
            b: 1,
            c: 2,
            token_hash: 0xabcd,
        };
        assert_eq!(CommandV1::decode(&command.encode()), Some(command));
        let mut bytes = command.encode();
        bytes[0] = 0;
        assert!(CommandV1::decode(&bytes).is_none());
    }

    #[test]
    fn lyric_roundtrip_and_bounds() {
        let lines: Vec<LyricLineData> = (0..3)
            .map(|index| LyricLineData {
                start_ms: index * 1000,
                end_ms: index * 1000 + 900,
                flags: if index == 0 {
                    lyric_flags::HAS_TRANSLATION
                } else {
                    0
                },
                text: format!("line-{index}\u{0}translation"),
            })
            .collect();
        let mut bytes = vec![0u8; LYRIC_BYTES];
        let (count, _) = encode_lyric(&mut bytes, 0x1234, 2, &lines);
        assert_eq!(count, 3);
        let (hash, format, decoded) = decode_lyric(&bytes).unwrap();
        assert_eq!(hash, 0x1234);
        assert_eq!(format, 2);
        assert_eq!(decoded, lines);

        let huge: Vec<LyricLineData> = (0..5000)
            .map(|index| LyricLineData {
                start_ms: index,
                end_ms: index + 1,
                flags: 0,
                text: "x".repeat(300),
            })
            .collect();
        let (count, _) = encode_lyric(&mut bytes, 1, 0, &huge);
        assert!(count as usize <= LYRIC_MAX_LINES);
        assert_eq!(decode_lyric(&bytes).unwrap().2.len(), count as usize);
    }

    #[test]
    fn seqlock_sequence_survives_encoding() {
        let mut storage = vec![0u64; (COVER_BYTES + 7) / 8];
        let base = storage.as_mut_ptr() as *mut u8;
        unsafe {
            write_state(base, &sample_state());
            let seq = (base.add(8) as *const u64).read_unaligned();
            assert_eq!(seq, 2, "state 写完后 seq 应为偶数");
            assert!(read_state(base).is_some());

            write_lyric(
                base,
                7,
                0,
                &[LyricLineData {
                    start_ms: 0,
                    end_ms: 1,
                    flags: 0,
                    text: "x".into(),
                }],
            );
            let seq = (base.add(8) as *const u64).read_unaligned();
            assert_eq!(seq, 4, "lyric 写完后 seq 应为偶数");
            assert_eq!(read_lyric(base).unwrap().0, 7);

            write_cover(
                base,
                9,
                &CoverImage {
                    width: 1,
                    height: 1,
                    stride: 4,
                    bgra: vec![1, 2, 3, 4],
                },
            );
            let seq = (base.add(8) as *const u64).read_unaligned();
            assert_eq!(seq, 6, "cover 写完后 seq 应为偶数");
            assert_eq!(read_cover(base).unwrap().0, 9);
        }
    }

    #[test]
    fn cover_fits_1024_square() {
        let mut bytes = vec![0u8; COVER_BYTES];
        let needed = 1024 * 1024 * 4;
        let image = CoverImage {
            width: 1024,
            height: 1024,
            stride: 4096,
            bgra: vec![0x5au8; needed],
        };
        assert!(encode_cover(&mut bytes, 11, &image));
        let (hash, decoded) = decode_cover(&bytes).unwrap();
        assert_eq!(hash, 11);
        assert_eq!(decoded.width, 1024);
        assert_eq!(decoded.bgra.len(), needed);
    }

    #[test]
    fn cover_roundtrip_and_rejects_oversize() {
        let image = CoverImage {
            width: 2,
            height: 2,
            stride: 8,
            bgra: vec![7u8; 16],
        };
        let mut bytes = vec![0u8; COVER_BYTES];
        assert!(encode_cover(&mut bytes, 0x55, &image));
        let (hash, decoded) = decode_cover(&bytes).unwrap();
        assert_eq!(hash, 0x55);
        assert_eq!(decoded.width, 2);
        assert_eq!(decoded.bgra, vec![7u8; 16]);
        let too_wide = CoverImage {
            width: 2048,
            height: 2048,
            stride: 8192,
            bgra: vec![0u8; 8192 * 2048],
        };
        assert!(!encode_cover(&mut bytes, 1, &too_wide));
    }

    #[test]
    fn theme_roundtrip_and_bounds() {
        assert_eq!(THEME_BYTES, 16 * 1024);
        let json = r##"{"mode":"dark","accent":"#c97b3d"}"##;
        let mut bytes = vec![0u8; THEME_BYTES];
        assert!(encode_theme(&mut bytes, 7, json));
        assert_eq!(&bytes[0..4], b"CPTH");
        let (revision, decoded) = decode_theme(&bytes).unwrap();
        assert_eq!(revision, 7);
        assert_eq!(decoded, json);

        let mut storage = vec![0u64; (THEME_BYTES + 7) / 8];
        let base = storage.as_mut_ptr() as *mut u8;
        unsafe {
            assert!(write_theme(base, 3, json));
            assert_eq!(theme_revision(base), Some(3));
            assert_eq!(read_theme(base).unwrap().1, json);
            assert!(write_theme(base, 4, json));
            assert_eq!(theme_revision(base), Some(4));
        }

        let oversize = "x".repeat(THEME_JSON_BYTES + 1);
        assert!(!encode_theme(&mut bytes, 8, &oversize));
        assert!(!encode_theme(&mut vec![0u8; 64], 8, json));
    }

    #[test]
    fn theme_revision_is_none_before_first_publish() {
        let storage = vec![0u64; (THEME_BYTES + 7) / 8];
        let base = storage.as_ptr() as *const u8;
        unsafe {
            assert_eq!(theme_revision(base), None);
            assert!(read_theme(base).is_none());
        }
    }
}
