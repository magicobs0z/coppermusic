//! Windows 命名共享内存与事件实现。
//!
//! 映射名含 128 位随机 token；安全描述符限制为当前用户（Owner Rights）。
//! 状态/歌词/封面共用一个手动重置事件，命令用自动重置事件。

use super::ChannelResult;
use player_domain::ChannelDescriptor;
use player_ipc::{
    ring::{RingConsumer, RING_LAYOUT_BYTES},
    CommandV1, CoverImage, LyricLineData, StateSnapshot, COVER_BYTES, LYRIC_BYTES, RING_BYTES,
    STATE_BYTES, THEME_BYTES,
};
use std::sync::Mutex;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{
    CloseHandle, LocalFree, BOOL, HANDLE, HLOCAL, INVALID_HANDLE_VALUE,
};
use windows::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
use windows::Win32::System::Memory::{
    CreateFileMappingW, MapViewOfFile, UnmapViewOfFile, FILE_MAP_ALL_ACCESS,
    MEMORY_MAPPED_VIEW_ADDRESS, PAGE_READWRITE,
};
use windows::Win32::System::Threading::{CreateEventW, SetEvent, WaitForSingleObject, INFINITE};

struct Mapping {
    handle: HANDLE,
    view: *mut u8,
}

unsafe impl Send for Mapping {}
unsafe impl Sync for Mapping {}

impl Mapping {
    fn create(name: &str, size: usize) -> ChannelResult<Self> {
        let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
        // D:P(A;;GA;;;OW)：仅对象所有者（当前用户）可完全访问，不继承。
        let mut descriptor = PSECURITY_DESCRIPTOR::default();
        let mut attributes = SECURITY_ATTRIBUTES::default();
        let sddl_ok = unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                w!("D:P(A;;GA;;;OW)"),
                SDDL_REVISION_1,
                &mut descriptor,
                None,
            )
            .is_ok()
        };
        let attributes_ptr = if sddl_ok {
            attributes.nLength = std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32;
            attributes.lpSecurityDescriptor = descriptor.0;
            attributes.bInheritHandle = BOOL(0);
            Some(&attributes as *const SECURITY_ATTRIBUTES)
        } else {
            None
        };
        let handle = unsafe {
            CreateFileMappingW(
                INVALID_HANDLE_VALUE,
                attributes_ptr,
                PAGE_READWRITE,
                0,
                size as u32,
                PCWSTR(wide.as_ptr()),
            )
        };
        if sddl_ok {
            unsafe {
                let _ = LocalFree(HLOCAL(descriptor.0));
            }
        }
        let handle = handle.map_err(|error| format!("CreateFileMappingW({name}): {error}"))?;
        let view = unsafe { MapViewOfFile(handle, FILE_MAP_ALL_ACCESS, 0, 0, size) };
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

pub struct WinChannel {
    state: Mapping,
    _command: Mapping,
    lyric: Mapping,
    cover: Mapping,
    theme: Mapping,
    state_event: HANDLE,
    command_event: HANDLE,
    consumer: Mutex<RingConsumer>,
}

unsafe impl Send for WinChannel {}
unsafe impl Sync for WinChannel {}

impl WinChannel {
    pub fn create(descriptor: &ChannelDescriptor) -> ChannelResult<Self> {
        let state = Mapping::create(&descriptor.state_name, STATE_BYTES)?;
        let command = Mapping::create(&descriptor.command_name, RING_BYTES)?;
        let lyric = Mapping::create(&descriptor.lyric_name, LYRIC_BYTES)?;
        let cover = Mapping::create(&descriptor.cover_name, COVER_BYTES)?;
        let theme_name = descriptor
            .theme_name
            .as_deref()
            .ok_or_else(|| "通道描述缺少主题映射名".to_owned())?;
        let theme = Mapping::create(theme_name, THEME_BYTES)?;
        let state_event = create_event(&descriptor.event_name, true)?;
        let command_event = create_event(&descriptor.command_event_name(), false)?;
        let consumer = unsafe { RingConsumer::new(command.ptr()) };
        debug_assert!(RING_LAYOUT_BYTES <= RING_BYTES);
        Ok(Self {
            state,
            _command: command,
            lyric,
            cover,
            theme,
            state_event,
            command_event,
            consumer: Mutex::new(consumer),
        })
    }

    pub fn publish_state(&self, snapshot: &StateSnapshot) {
        // SAFETY: 映射大小与 alignment 由 Mapping::create 保证。
        unsafe { player_ipc::layout::write_state(self.state.ptr(), snapshot) };
        self.signal_state();
    }

    pub fn publish_lyric(
        &self,
        track_hash: u64,
        format: u16,
        lines: &[LyricLineData],
    ) -> (u32, u32) {
        let result =
            unsafe { player_ipc::layout::write_lyric(self.lyric.ptr(), track_hash, format, lines) };
        self.signal_state();
        result
    }

    pub fn publish_cover(&self, track_hash: u64, image: &CoverImage) -> bool {
        let ok = unsafe { player_ipc::layout::write_cover(self.cover.ptr(), track_hash, image) };
        if ok {
            self.signal_state();
        }
        ok
    }

    pub fn publish_theme(&self, revision: u64, json: &str) -> bool {
        let ok = unsafe { player_ipc::layout::write_theme(self.theme.ptr(), revision, json) };
        if ok {
            self.signal_state();
        }
        ok
    }

    pub fn wait_commands(&self, timeout: std::time::Duration) -> Vec<CommandV1> {
        let milliseconds = timeout.as_millis().min(INFINITE as u128) as u32;
        let result = unsafe { WaitForSingleObject(self.command_event, milliseconds) };
        if result.0 != 0 {
            return Vec::new();
        }
        let mut consumer = self
            .consumer
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let commands = consumer.drain(64);
        if !consumer.is_empty() {
            // 自动重置事件已被本次等待消费，仍有积压时重新置位。
            unsafe {
                let _ = SetEvent(self.command_event);
            }
        }
        commands
    }

    fn signal_state(&self) {
        unsafe {
            let _ = SetEvent(self.state_event);
        }
    }
}

impl Drop for WinChannel {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.state_event);
            let _ = CloseHandle(self.command_event);
        }
    }
}

fn create_event(name: &str, manual: bool) -> ChannelResult<HANDLE> {
    let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
    let handle = unsafe { CreateEventW(None, BOOL(manual as i32), BOOL(0), PCWSTR(wide.as_ptr())) }
        .map_err(|error| format!("CreateEventW({name}): {error}"))?;
    Ok(handle)
}
