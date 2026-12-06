//! 进程内内存通道：Linux/CI 上的服务端实现，也是模组核心的测试传输。
//!
//! 真实跨进程在 Windows 上用命名映射实现（`player-channel`），但布局、seqlock
//! 与命令环完全复用本模块的同一组函数。

use crate::layout::{
    self, CommandV1, CoverImage, LyricLineData, StateSnapshot, COVER_BYTES, LYRIC_BYTES,
    RING_BYTES, STATE_BYTES, THEME_BYTES,
};
use crate::ring::{RingConsumer, RingProducer, RING_LAYOUT_BYTES};
use std::cell::UnsafeCell;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

pub const STATE_OFFSET: usize = 0;
pub const RING_OFFSET: usize = STATE_OFFSET + STATE_BYTES;
pub const LYRIC_OFFSET: usize = RING_OFFSET + RING_BYTES;
pub const COVER_OFFSET: usize = LYRIC_OFFSET + LYRIC_BYTES;
pub const THEME_OFFSET: usize = COVER_OFFSET + COVER_BYTES;
pub const MEMORY_BYTES: usize = THEME_OFFSET + THEME_BYTES;

struct MemoryInner {
    data: UnsafeCell<Box<[u64]>>,
    producer: Mutex<RingProducer>,
    consumer: Mutex<RingConsumer>,
    state_event: Mutex<bool>,
    state_cv: Condvar,
    command_event: Mutex<bool>,
    command_cv: Condvar,
}

// 裸指针只在该块内存的生命周期内使用；Arc 保证块在通道存活期间不移动。
unsafe impl Send for MemoryInner {}
unsafe impl Sync for MemoryInner {}

impl MemoryInner {
    fn base(&self) -> *mut u8 {
        unsafe { (*self.data.get()).as_ptr() as *mut u8 }
    }
}

#[derive(Clone)]
pub struct MemoryChannel {
    inner: Arc<MemoryInner>,
}

impl Default for MemoryChannel {
    fn default() -> Self {
        Self::create()
    }
}

impl MemoryChannel {
    pub fn create() -> Self {
        let words = (MEMORY_BYTES + 7) / 8;
        let data = UnsafeCell::new(vec![0u64; words].into_boxed_slice());
        let base = unsafe { (*data.get()).as_ptr() as *mut u8 };
        let inner = MemoryInner {
            data,
            // SAFETY: base 指向的数据由 Arc 持有，地址稳定且覆盖环布局。
            producer: Mutex::new(unsafe { RingProducer::new(base.add(RING_OFFSET)) }),
            consumer: Mutex::new(unsafe { RingConsumer::new(base.add(RING_OFFSET)) }),
            state_event: Mutex::new(false),
            state_cv: Condvar::new(),
            command_event: Mutex::new(false),
            command_cv: Condvar::new(),
        };
        // 环布局断言：编译期常量之间不会重叠。
        debug_assert!(RING_LAYOUT_BYTES <= RING_BYTES);
        Self {
            inner: Arc::new(inner),
        }
    }

    /// 另一端的句柄。内存实现里两端共享同一块内存。
    pub fn attach(&self) -> Self {
        self.clone()
    }

    pub fn publish_state(&self, snapshot: &StateSnapshot) {
        // SAFETY: 偏移与长度由常量保证。
        unsafe { layout::write_state(self.inner.base().add(STATE_OFFSET), snapshot) };
        self.signal_state();
    }

    pub fn read_state(&self) -> Option<StateSnapshot> {
        unsafe { layout::read_state(self.inner.base().add(STATE_OFFSET)) }
    }

    /// 等待状态变化（自动消费标记），超时返回 false。
    pub fn wait_state(&self, timeout: Duration) -> bool {
        let mut flag = self
            .inner
            .state_event
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if !*flag {
            let (guard, result) = self
                .inner
                .state_cv
                .wait_timeout(flag, timeout)
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            flag = guard;
            if result.timed_out() && !*flag {
                return false;
            }
        }
        *flag = false;
        true
    }

    pub fn signal_state(&self) {
        let mut flag = self
            .inner
            .state_event
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *flag = true;
        self.inner.state_cv.notify_all();
    }

    pub fn push_command(&self, command: CommandV1) -> bool {
        let ok = {
            let mut producer = self
                .inner
                .producer
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            producer.push(command)
        };
        if ok {
            let mut flag = self
                .inner
                .command_event
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            *flag = true;
            self.inner.command_cv.notify_one();
        }
        ok
    }

    /// 非阻塞取一条命令。
    pub fn try_next_command(&self) -> Option<CommandV1> {
        self.inner
            .consumer
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .pop()
    }

    pub fn next_command(&self, timeout: Duration) -> Option<CommandV1> {
        {
            let mut flag = self
                .inner
                .command_event
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if !*flag {
                let (guard, result) = self
                    .inner
                    .command_cv
                    .wait_timeout(flag, timeout)
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                flag = guard;
                if result.timed_out() && !*flag {
                    return None;
                }
            }
            *flag = false;
        }
        let command = {
            let mut consumer = self
                .inner
                .consumer
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            consumer.pop()
        };
        if command.is_some() {
            let mut flag = self
                .inner
                .command_event
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let consumer = self
                .inner
                .consumer
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if !consumer.is_empty() {
                *flag = true;
                self.inner.command_cv.notify_one();
            }
        }
        command
    }

    pub fn publish_lyric(
        &self,
        track_hash: u64,
        format: u16,
        lines: &[LyricLineData],
    ) -> (u32, u32) {
        let result = unsafe {
            layout::write_lyric(
                self.inner.base().add(LYRIC_OFFSET),
                track_hash,
                format,
                lines,
            )
        };
        self.signal_state();
        result
    }

    pub fn read_lyric(&self) -> Option<(u64, u16, Vec<LyricLineData>)> {
        unsafe { layout::read_lyric(self.inner.base().add(LYRIC_OFFSET)) }
    }

    pub fn publish_cover(&self, track_hash: u64, image: &CoverImage) -> bool {
        let ok =
            unsafe { layout::write_cover(self.inner.base().add(COVER_OFFSET), track_hash, image) };
        if ok {
            self.signal_state();
        }
        ok
    }

    pub fn read_cover(&self) -> Option<(u64, CoverImage)> {
        unsafe { layout::read_cover(self.inner.base().add(COVER_OFFSET)) }
    }

    pub fn publish_theme(&self, revision: u64, json: &str) -> bool {
        let ok =
            unsafe { layout::write_theme(self.inner.base().add(THEME_OFFSET), revision, json) };
        if ok {
            self.signal_state();
        }
        ok
    }

    pub fn read_theme(&self) -> Option<(u64, String)> {
        unsafe { layout::read_theme(self.inner.base().add(THEME_OFFSET)) }
    }

    pub fn theme_revision(&self) -> Option<u64> {
        unsafe { layout::theme_revision(self.inner.base().add(THEME_OFFSET)) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::{ops, status};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;

    #[test]
    fn state_roundtrip_through_shared_memory() {
        let channel = MemoryChannel::create();
        let client = channel.attach();
        let mut state = StateSnapshot {
            status: status::PLAYING,
            title: "test".into(),
            position_ms: 1_000,
            ..Default::default()
        };
        channel.publish_state(&state);
        assert_eq!(client.read_state().unwrap().title, "test");
        state.position_ms = 2_000;
        channel.publish_state(&state);
        assert_eq!(client.read_state().unwrap().position_ms, 2_000);
        assert!(client.wait_state(Duration::from_millis(10)));
    }

    #[test]
    fn command_ring_wakes_consumer() {
        let channel = MemoryChannel::create();
        let client = channel.attach();
        let received = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&received);
        let handle = std::thread::spawn(move || {
            let command = client.next_command(Duration::from_secs(2)).unwrap();
            flag.store(true, Ordering::Release);
            command
        });
        assert!(channel.push_command(CommandV1::new(ops::TOGGLE, 7, 0)));
        let command = handle.join().unwrap();
        assert_eq!(command.op, ops::TOGGLE);
        assert_eq!(command.token_hash, 7);
        assert!(received.load(Ordering::Acquire));
        assert!(channel
            .attach()
            .next_command(Duration::from_millis(10))
            .is_none());
    }

    #[test]
    fn lyric_and_cover_roundtrip() {
        let channel = MemoryChannel::create();
        let lines = vec![LyricLineData {
            start_ms: 0,
            end_ms: 100,
            flags: 0,
            text: "hello".into(),
        }];
        channel.publish_lyric(9, 1, &lines);
        let (hash, format, decoded) = channel.read_lyric().unwrap();
        assert_eq!((hash, format), (9, 1));
        assert_eq!(decoded, lines);

        let image = CoverImage {
            width: 1,
            height: 1,
            stride: 4,
            bgra: vec![1, 2, 3, 4],
        };
        assert!(channel.publish_cover(9, &image));
        let (hash, decoded) = channel.read_cover().unwrap();
        assert_eq!(hash, 9);
        assert_eq!(decoded.bgra, vec![1, 2, 3, 4]);
    }

    #[test]
    fn theme_roundtrip_and_revision_probe() {
        let channel = MemoryChannel::create();
        let client = channel.attach();
        assert_eq!(client.theme_revision(), None);
        assert!(channel.publish_theme(5, r#"{"mode":"light"}"#));
        assert_eq!(client.theme_revision(), Some(5));
        assert_eq!(client.read_theme().unwrap().1, r#"{"mode":"light"}"#);
    }
}
