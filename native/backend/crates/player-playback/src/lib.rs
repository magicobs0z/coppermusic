//! 播放状态机：独占队列、当前曲目、位置锚点与模式；所有指令串行处理。

mod actor;
mod clock;
mod events;
mod mode;
mod queue;
mod resolve;

pub use actor::{spawn, PlaybackConfig, PlaybackHandle};
pub use events::PlaybackEvent;
pub use resolve::{SourceResolver, TrackResolver};
