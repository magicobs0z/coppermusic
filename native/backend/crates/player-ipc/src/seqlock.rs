//! 单写者/多读者 seqlock。
//!
//! 写侧把序号置为奇数 → 写数据 → 置为偶数；读侧前后各读一次序号，
//! 不一致或为奇数表示撕裂，重试。所有操作面向裸指针，供 mmap 与内存通道共用。

use std::sync::atomic::{fence, AtomicU64, Ordering};

#[inline]
fn sequence(base: *const u8, offset: usize) -> &'static AtomicU64 {
    debug_assert_eq!(offset % 8, 0);
    // 映射与内存块都按 8 字节对齐；生命周期由调用方保证。
    unsafe { &*(base.add(offset) as *const AtomicU64) }
}

/// # Safety
/// `base` 必须 8 字节对齐，且至少覆盖 `offset + 8` 字节。
pub unsafe fn begin_write(base: *mut u8, offset: usize) -> u64 {
    let seq = sequence(base, offset);
    let current = seq.load(Ordering::Relaxed);
    seq.store(current.wrapping_add(1), Ordering::Release);
    fence(Ordering::Release);
    current
}

/// # Safety
/// 与 [`begin_write`] 配对。
pub unsafe fn end_write(base: *mut u8, offset: usize, start: u64) {
    fence(Ordering::Release);
    sequence(base, offset).store(start.wrapping_add(2), Ordering::Release);
}

/// # Safety
/// `base` 必须 8 字节对齐，且至少覆盖 `offset + 8` 字节。
pub unsafe fn begin_read(base: *const u8, offset: usize) -> Option<u64> {
    let seq = sequence(base, offset).load(Ordering::Acquire);
    if seq & 1 == 1 {
        None
    } else {
        Some(seq)
    }
}

/// # Safety
/// 与 [`begin_read`] 配对。
pub unsafe fn end_read(base: *const u8, offset: usize, start: u64) -> bool {
    fence(Ordering::Acquire);
    sequence(base, offset).load(Ordering::Acquire) == start
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicBool;
    use std::sync::Arc;

    #[test]
    fn writer_reader_never_tears() {
        let mut storage = vec![0u64; 512];
        let base = storage.as_mut_ptr() as *mut u8;
        let seq_offset = 8;
        let data_offset = 64;
        let stop = Arc::new(AtomicBool::new(false));
        // 初始快照必须自洽：counter=0 时第 i 个值为 i。
        for index in 0..8 {
            unsafe {
                (base.add(data_offset + index * 8) as *mut u64).write_unaligned(index as u64);
            }
        }

        let writer_base = base as usize;
        let writer_stop = Arc::clone(&stop);
        let writer = std::thread::spawn(move || {
            let base = writer_base as *mut u8;
            let mut counter = 0u64;
            while !writer_stop.load(Ordering::Relaxed) {
                let seq = unsafe { begin_write(base, seq_offset) };
                unsafe {
                    for index in 0..8 {
                        (base.add(data_offset + index * 8) as *mut u64)
                            .write_unaligned(counter.wrapping_add(index as u64));
                    }
                    (base.add(seq_offset + 8) as *mut u64).write_unaligned(counter);
                }
                unsafe { end_write(base, seq_offset, seq) };
                counter += 1;
            }
        });

        let mut reads = 0;
        for _ in 0..200_000 {
            let Some(seq) = (unsafe { begin_read(base, seq_offset) }) else {
                continue;
            };
            let mut values = [0u64; 8];
            for index in 0..8 {
                values[index] =
                    unsafe { (base.add(data_offset + index * 8) as *const u64).read_unaligned() };
            }
            if unsafe { end_read(base, seq_offset, seq) } {
                for index in 1..8 {
                    assert_eq!(values[index], values[0].wrapping_add(index as u64));
                }
                reads += 1;
            }
        }
        stop.store(true, Ordering::Relaxed);
        writer.join().unwrap();
        assert!(reads > 0);
    }
}
