//! Windows 客户端：打开后端创建的命名映射与事件，只读状态，写命令环。

use crate::descriptor::ChannelInfo;
use player_ipc::{
    ring::{RingProducer, RING_LAYOUT_BYTES},
    CommandV1, CoverImage, LyricLineData, StateSnapshot, COVER_BYTES, LYRIC_BYTES, RING_BYTES,
    STATE_BYTES, THEME_BYTES,
};
use std::sync::Mutex;
use std::time::Duration;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, BOOL, HANDLE};
use windows::Win32::System::Memory::FILE_MAP;
use windows::Win32::System::Memory::{
    MapViewOfFile, OpenFileMappingW, UnmapViewOfFile, FILE_MAP_ALL_ACCESS, FILE_MAP_READ,
    MEMORY_MAPPED_VIEW_ADDRESS,
};
use windows::Win32::System::Threading::{
    OpenEventW, ResetEvent, SetEvent, WaitForSingleObject, EVENT_MODIFY_STATE,
    SYNCHRONIZATION_ACCESS_RIGHTS,
};

const SYNCHRONIZE: u32 = 0x0010_0000;

struct Mapping {
    handle: HANDLE,
    view: *mut u8,
}

unsafe impl Send for Mapping {}
unsafe impl Sync for Mapping {}

impl Mapping {
    fn open(name: &str, size: usize, access: FILE_MAP) -> Result<Self, String> {
        let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
        let handle = unsafe { OpenFileMappingW(access.0, BOOL(0), PCWSTR(wide.as_ptr())) }
            .map_err(|error| format!("OpenFileMappingW({name}): {error}"))?;
        let view = unsafe { MapViewOfFile(handle, access, 0, 0, size) };
        if view.Value.is_null() {
            unsafe {
                let _ = CloseHandle(handle);
            }
            return Err(format!("MapViewOfFile({name}) failed"));
        }
        Ok(Self {
            handle,
            view: view.Value as *mut u8,
        })
    }

    fn ptr(&self) -> *mut u8 {
        self.view
    }
}

impl Drop for Mapping {
    fn drop(&mut self) {
        unsafe {
            let _ = UnmapViewOfFile(MEMORY_MAPPED_VIEW_ADDRESS {
                Value: self.view as *mut _,
            });
            let _ = CloseHandle(self.handle);
        }
    }
}

pub struct WinClient {
    state: Mapping,
    lyric: Mapping,
    cover: Mapping,
    /// 主题块：后端未提供时为 `None`，模组回退内置令牌表。
    theme: Option<Mapping>,
    _command: Mapping,
    state_event: HANDLE,
    command_event: HANDLE,
    producer: Mutex<RingProducer>,
}

unsafe impl Send for WinClient {}
unsafe impl Sync for WinClient {}

impl WinClient {
    pub fn open(info: &ChannelInfo) -> Result<Self, String> {
        let state = Mapping::open(&info.state_name, STATE_BYTES, FILE_MAP_READ)?;
        let lyric = Mapping::open(&info.lyric_name, LYRIC_BYTES, FILE_MAP_READ)?;
        let cover = Mapping::open(&info.cover_name, COVER_BYTES, FILE_MAP_READ)?;
        let theme = match info.theme_name.as_deref() {
            Some(name) => Some(Mapping::open(name, THEME_BYTES, FILE_MAP_READ)?),
            None => None,
        };
        let command = Mapping::open(&info.command_name, RING_BYTES, FILE_MAP_ALL_ACCESS)?;
        debug_assert!(RING_LAYOUT_BYTES <= RING_BYTES);
        let state_event = open_event(&info.event_name)?;
        let command_event = open_event(&info.command_event_name())?;
        let producer = unsafe { RingProducer::new(command.ptr()) };
        Ok(Self {
            state,
            lyric,
            cover,
            theme,
            _command: command,
            state_event,
            command_event,
            producer: Mutex::new(producer),
        })
    }

    pub fn read_state(&self) -> Option<StateSnapshot> {
        unsafe { player_ipc::layout::read_state(self.state.ptr()) }
    }

    pub fn read_lyric(&self) -> Option<(u64, u16, Vec<LyricLineData>)> {
        unsafe { player_ipc::layout::read_lyric(self.lyric.ptr()) }
    }

    pub fn read_cover(&self) -> Option<(u64, CoverImage)> {
        unsafe { player_ipc::layout::read_cover(self.cover.ptr()) }
    }

    pub fn read_theme(&self) -> Option<(u64, String)> {
        let theme = self.theme.as_ref()?;
        unsafe { player_ipc::layout::read_theme(theme.ptr()) }
    }

    pub fn theme_revision(&self) -> Option<u64> {
        let theme = self.theme.as_ref()?;
        unsafe { player_ipc::layout::theme_revision(theme.ptr()) }
    }

    pub fn wait_state(&self, timeout: Duration) -> bool {
        let milliseconds = timeout.as_millis().min(u32::MAX as u128) as u32;
        let result = unsafe { WaitForSingleObject(self.state_event, milliseconds) };
        if result.0 != 0 {
            return false;
        }
        unsafe {
            let _ = ResetEvent(self.state_event);
        }
        true
    }

    pub fn send(&self, command: CommandV1) -> bool {
        let ok = {
            let mut producer = self
                .producer
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            producer.push(command)
        };
        if ok {
            unsafe {
                let _ = SetEvent(self.command_event);
            }
        }
        ok
    }
}

impl Drop for WinClient {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.state_event);
            let _ = CloseHandle(self.command_event);
        }
    }
}

fn open_event(name: &str) -> Result<HANDLE, String> {
    let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        OpenEventW(
            SYNCHRONIZATION_ACCESS_RIGHTS(EVENT_MODIFY_STATE.0 | SYNCHRONIZE),
            BOOL(0),
            PCWSTR(wide.as_ptr()),
        )
    }
    .map_err(|error| format!("OpenEventW({name}): {error}"))
}
