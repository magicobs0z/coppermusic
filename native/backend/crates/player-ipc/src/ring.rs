//! 单生产者/单消费者命令环。
//!
//! 布局：`head`（消费者）位于环首 64 B，`tail`（生产者）位于偏移 64 B，
//! 槽位从偏移 128 B 开始，每槽 [`COMMAND_BYTES`] 字节。head/tail 各占一条缓存行。

use crate::layout::{CommandV1, COMMAND_BYTES, COMMAND_SLOTS};
use std::sync::atomic::{AtomicU64, Ordering};

pub const RING_HEAD: usize = 0;
pub const RING_TAIL: usize = 64;
pub const RING_SLOTS: usize = 128;
pub const RING_LAYOUT_BYTES: usize = RING_SLOTS + COMMAND_SLOTS * COMMAND_BYTES;

fn atomic_at(base: *mut u8, offset: usize) -> &'static AtomicU64 {
    debug_assert_eq!(offset % 8, 0);
    unsafe { &*(base.add(offset) as *const AtomicU64) }
}

/// 生产端。只应由一个线程创建/使用。
pub struct RingProducer {
    base: *mut u8,
    next_seq: u64,
}

/// 消费端。只应由一个线程创建/使用。
pub struct RingConsumer {
    base: *mut u8,
}

unsafe impl Send for RingProducer {}
unsafe impl Send for RingConsumer {}

impl RingProducer {
    /// # Safety
    /// `base` 至少覆盖 [`RING_LAYOUT_BYTES`] 字节且 8 字节对齐。
    pub unsafe fn new(base: *mut u8) -> Self {
        Self { base, next_seq: 0 }
    }

    /// 写入一条命令；环满返回 false（调用方决定丢弃策略）。
    pub fn push(&mut self, command: CommandV1) -> bool {
        let tail = atomic_at(self.base, RING_TAIL).load(Ordering::Relaxed);
        let head = atomic_at(self.base, RING_HEAD).load(Ordering::Acquire);
        if tail.wrapping_sub(head) >= COMMAND_SLOTS as u64 {
            return false;
        }
        let slot = (tail as usize) % COMMAND_SLOTS;
        let offset = RING_SLOTS + slot * COMMAND_BYTES;
        let mut command = command;
        self.next_seq = self.next_seq.wrapping_add(1);
        command.seq = self.next_seq;
        let bytes = command.encode();
        unsafe {
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), self.base.add(offset), COMMAND_BYTES);
        }
        atomic_at(self.base, RING_TAIL).store(tail.wrapping_add(1), Ordering::Release);
        true
    }

    /// 批量写入，返回成功条数。
    pub fn push_batch(&mut self, commands: impl IntoIterator<Item = CommandV1>) -> usize {
        let mut written = 0;
        for command in commands {
            if !self.push(command) {
                break;
            }
            written += 1;
        }
        written
    }
}

impl RingConsumer {
    /// # Safety
    /// `base` 至少覆盖 [`RING_LAYOUT_BYTES`] 字节且 8 字节对齐。
    pub unsafe fn new(base: *mut u8) -> Self {
        Self { base }
    }

    /// 取出一条命令；空环返回 None。
    pub fn pop(&mut self) -> Option<CommandV1> {
        let head = atomic_at(self.base, RING_HEAD).load(Ordering::Relaxed);
        let tail = atomic_at(self.base, RING_TAIL).load(Ordering::Acquire);
        if head == tail {
            return None;
        }
        let slot = (head as usize) % COMMAND_SLOTS;
        let offset = RING_SLOTS + slot * COMMAND_BYTES;
        let mut bytes = [0u8; COMMAND_BYTES];
        unsafe {
            std::ptr::copy_nonoverlapping(self.base.add(offset), bytes.as_mut_ptr(), COMMAND_BYTES);
        }
        atomic_at(self.base, RING_HEAD).store(head.wrapping_add(1), Ordering::Release);
        CommandV1::decode(&bytes)
    }

    /// 最多取 `max` 条。
    pub fn drain(&mut self, max: usize) -> Vec<CommandV1> {
        let mut out = Vec::with_capacity(max.min(16));
        for _ in 0..max {
            match self.pop() {
                Some(command) => out.push(command),
                None => break,
            }
        }
        out
    }

    pub fn is_empty(&self) -> bool {
        atomic_at(self.base, RING_HEAD).load(Ordering::Acquire)
            == atomic_at(self.base, RING_TAIL).load(Ordering::Acquire)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::ops;
    use std::sync::atomic::{AtomicBool, AtomicUsize};
    use std::sync::Arc;

    fn region() -> Vec<u64> {
        vec![0u64; RING_LAYOUT_BYTES / 8 + 1]
    }

    #[test]
    fn wraps_and_preserves_order() {
        let mut storage = region();
        let base = storage.as_mut_ptr() as *mut u8;
        let mut producer = unsafe { RingProducer::new(base) };
        let mut consumer = unsafe { RingConsumer::new(base) };
        for round in 0..(COMMAND_SLOTS * 2 + 7) {
            assert!(producer.push(CommandV1::new(ops::SEEK, 1, 0)));
            let command = consumer.pop().unwrap();
            assert_eq!(command.op, ops::SEEK);
            assert_eq!(command.seq, round as u64 + 1);
        }
    }

    #[test]
    fn rejects_when_full() {
        let mut storage = region();
        let base = storage.as_mut_ptr() as *mut u8;
        let mut producer = unsafe { RingProducer::new(base) };
        for _ in 0..COMMAND_SLOTS {
            assert!(producer.push(CommandV1::new(ops::PING, 1, 0)));
        }
        assert!(!producer.push(CommandV1::new(ops::PING, 1, 0)));

        let mut consumer = unsafe { RingConsumer::new(base) };
        assert_eq!(consumer.drain(COMMAND_SLOTS).len(), COMMAND_SLOTS);
        assert!(consumer.pop().is_none());
        assert!(producer.push(CommandV1::new(ops::PING, 1, 0)));
    }

    #[test]
    fn concurrent_spsc_has_no_loss_or_reorder() {
        let mut storage = region();
        let base = storage.as_mut_ptr() as *mut u8;
        let base = base as usize;
        let total = 200_000usize;
        let done = Arc::new(AtomicBool::new(false));
        let consumed = Arc::new(AtomicUsize::new(0));

        let consumer_done = Arc::clone(&done);
        let consumer_count = Arc::clone(&consumed);
        let consumer = std::thread::spawn(move || {
            let mut consumer = unsafe { RingConsumer::new(base as *mut u8) };
            let mut expected = 0u64;
            loop {
                match consumer.pop() {
                    Some(command) => {
                        assert_eq!(command.seq, expected + 1, "commands must stay ordered");
                        assert_eq!(command.a, expected, "payload must follow sequence");
                        expected += 1;
                    }
                    None => {
                        if consumer_done.load(Ordering::Acquire) {
                            // 再清空一次，避免生产者在置位后才写入。
                            while let Some(command) = consumer.pop() {
                                assert_eq!(command.seq, expected + 1);
                                assert_eq!(command.a, expected);
                                expected += 1;
                            }
                            break;
                        }
                        std::hint::spin_loop();
                    }
                }
            }
            assert_eq!(expected as usize, total);
            consumer_count.store(expected as usize, Ordering::Release);
        });

        let mut producer = unsafe { RingProducer::new(base as *mut u8) };
        for index in 0..total {
            let mut command = CommandV1::new(ops::SEEK, 0, 0);
            command.a = index as u64;
            while !producer.push(command) {
                std::hint::spin_loop();
            }
        }
        done.store(true, Ordering::Release);
        consumer.join().unwrap();
        assert_eq!(consumed.load(Ordering::Acquire), total);
    }
}
