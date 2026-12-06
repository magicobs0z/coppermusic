//! 模组与后端之间的固定布局快速通道。
//!
//! 本 crate 不依赖 `player-domain`、不依赖 OS：Windows 服务端与模组客户端都
//! 按这里的常量/偏移直接读写同一块映射；Linux 上用 [`MemoryChannel`] 做双端测试。

pub mod hash;
pub mod layout;
pub mod memory;
pub mod ring;
pub mod seqlock;

pub use hash::stable_hash64;
pub use layout::{flags, lyric_flags, ops, quality, repeat, status};
pub use layout::{
    CommandV1, CoverImage, LyricLineData, QueueItemSnapshot, StateSnapshot, COMMAND_BYTES,
    COMMAND_MAGIC, COMMAND_OPS, COMMAND_SLOTS, COVER_BYTES, COVER_MAGIC, LYRIC_BYTES, LYRIC_MAGIC,
    RING_BYTES, STATE_BYTES, STATE_MAGIC, THEME_BYTES, THEME_MAGIC,
};
pub use memory::{MemoryChannel, MEMORY_BYTES};
pub use ring::{RingConsumer, RingProducer};
