//! 鼠标与键盘输入：低层钩子采集，渲染线程换算成覆盖层坐标与按键事件。
//!
//! 钩子只记录屏幕坐标、按键边沿与按键码；「指针是否落在组件上」「哪个控件持有
//! 键盘焦点」由渲染线程按每帧登记的命中区域判定，再通过 [`set_pointer_over_ui`]
//! 与 [`set_text_focus`] 回传，钩子据此吞掉输入，避免操作覆盖层时游戏也收到输入。
//!
//! 按键成对处理：被吞掉的按下事件，其松开事件也必须吞掉（反之亦然），
//! 否则游戏侧的按键状态会错位，后续事件被系统判成重复按下而丢弃。

use copper_mod_render::components::{Key, KeyEvent};
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

/// 钩子线程看到的原始指针状态（屏幕坐标）。
#[derive(Debug, Clone, Copy, Default)]
struct Raw {
    screen_x: i32,
    screen_y: i32,
    down: bool,
    pressed: bool,
    released: bool,
    /// 累计滚轮增量（正值向下），渲染线程取走后清零。
    wheel: f32,
    seen: bool,
}

static RAW: OnceLock<Mutex<Raw>> = OnceLock::new();
static OVER_UI: AtomicBool = AtomicBool::new(false);
/// `OVER_UI` 最后一次被渲染线程刷新的时刻（毫秒，相对 [`BASE`]）。
static OVER_UI_AT: AtomicU64 = AtomicU64::new(0);
/// 本次按下是否被覆盖层吞掉；松开时据此决定是否一起吞掉。
static SWALLOW_BUTTON: AtomicBool = AtomicBool::new(false);
/// 是否有输入框持有键盘焦点：焦点在时吞掉按键。
static TEXT_FOCUS: AtomicBool = AtomicBool::new(false);
/// `TEXT_FOCUS` 最后一次被渲染线程刷新的时刻（毫秒，相对 [`BASE`]）。
static TEXT_FOCUS_AT: AtomicU64 = AtomicU64::new(0);
/// 本帧待处理的按键事件。
static KEYS: OnceLock<Mutex<Vec<KeyEvent>>> = OnceLock::new();
/// 已被吞掉按下事件的虚拟键：其松开事件也要吞掉。
static SWALLOWED_KEYS: OnceLock<Mutex<HashSet<u32>>> = OnceLock::new();
/// 毫秒计时基准。
static BASE: OnceLock<Instant> = OnceLock::new();

/// 渲染线程超过这么久没有刷新「指针在 UI 上」「输入框有焦点」，钩子就当作没有：
/// 覆盖层隐藏、游戏窗口转后台、渲染线程卡住或退出时，都不能继续吞用户输入。
const STATE_TTL_MS: u64 = 500;

fn now_ms() -> u64 {
    BASE.get_or_init(Instant::now).elapsed().as_millis() as u64
}

/// 标记位是否仍然新鲜：为真且最近 [`STATE_TTL_MS`] 内被刷新过。
fn fresh(flag: &AtomicBool, at: &AtomicU64) -> bool {
    fresh_at(
        flag.load(Ordering::Acquire),
        at.load(Ordering::Acquire),
        now_ms(),
    )
}

/// [`fresh`] 的纯函数部分：便于单元测试。
fn fresh_at(flag: bool, at: u64, now: u64) -> bool {
    flag && now.saturating_sub(at) < STATE_TTL_MS
}

fn raw() -> &'static Mutex<Raw> {
    RAW.get_or_init(|| Mutex::new(Raw::default()))
}

fn keys() -> &'static Mutex<Vec<KeyEvent>> {
    KEYS.get_or_init(|| Mutex::new(Vec::new()))
}

fn swallowed_keys() -> &'static Mutex<HashSet<u32>> {
    SWALLOWED_KEYS.get_or_init(|| Mutex::new(HashSet::new()))
}

/// 渲染线程每帧回传：指针是否落在某个组件上。
pub fn set_pointer_over_ui(over: bool) {
    OVER_UI.store(over, Ordering::Release);
    OVER_UI_AT.store(now_ms(), Ordering::Release);
}

/// 渲染线程每帧回传：是否有输入框持有键盘焦点。
pub fn set_text_focus(focused: bool) {
    TEXT_FOCUS.store(focused, Ordering::Release);
    TEXT_FOCUS_AT.store(now_ms(), Ordering::Release);
}

/// 覆盖层隐藏或渲染停止时复位：不能因为上一帧的状态继续吞掉用户输入。
///
/// 隐藏覆盖层后渲染线程不再刷新 [`OVER_UI`] / [`TEXT_FOCUS`]，如果只依赖心跳，
/// 用户在隐藏后的半秒内仍然点不动；这里立即清掉，做到「隐藏即放行」。
pub fn reset() {
    OVER_UI.store(false, Ordering::Release);
    OVER_UI_AT.store(0, Ordering::Release);
    TEXT_FOCUS.store(false, Ordering::Release);
    TEXT_FOCUS_AT.store(0, Ordering::Release);
    SWALLOW_BUTTON.store(false, Ordering::Release);
    swallowed_keys()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clear();
    let mut state = raw().lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    state.down = false;
    state.pressed = false;
    state.released = false;
    state.wheel = 0.0;
}

/// 取走本帧累积的按键事件。
pub fn take_keys() -> Vec<KeyEvent> {
    let mut queue = keys().lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    std::mem::take(&mut *queue)
}

/// 启动钩子线程；失败时覆盖层保持不可交互（仍可显示）。
pub fn start() {
    std::thread::Builder::new()
        .name("copper-mod-input".into())
        .spawn(hook_thread)
        .ok();
}

/// 换算成覆盖层坐标的指针快照。指针不在游戏窗口内时返回 `None`。
pub fn pointer(overlay_width: f32, overlay_height: f32) -> Option<copper_mod_render::components::Pointer> {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::Graphics::Gdi::ScreenToClient;
    use windows::Win32::UI::WindowsAndMessaging::{GetClientRect, WindowFromPoint};

    let state = *raw().lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if !state.seen {
        return None;
    }
    let mut point = POINT {
        x: state.screen_x,
        y: state.screen_y,
    };
    unsafe {
        let window = WindowFromPoint(point);
        if window.0.is_null() {
            return None;
        }
        let mut rect = windows::Win32::Foundation::RECT::default();
        if GetClientRect(window, &mut rect).is_err() {
            return None;
        }
        let client_width = (rect.right - rect.left).max(1) as f32;
        let client_height = (rect.bottom - rect.top).max(1) as f32;
        if !ScreenToClient(window, &mut point).as_bool() {
            return None;
        }
        let x = point.x as f32 * overlay_width / client_width;
        let y = point.y as f32 * overlay_height / client_height;
        Some(copper_mod_render::components::Pointer {
            x,
            y,
            down: state.down,
            pressed: state.pressed,
            released: state.released,
            wheel: state.wheel,
        })
    }
}

/// 消费本帧边沿：渲染线程取完快照后调用，避免边沿被重复看到。
pub fn clear_edges() {
    let mut state = raw().lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    state.pressed = false;
    state.released = false;
    state.wheel = 0.0;
}

fn hook_thread() {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::WindowsAndMessaging::{
        GetMessageW, SetWindowsHookExW, UnhookWindowsHookEx, MSG, WH_KEYBOARD_LL, WH_MOUSE_LL,
    };

    unsafe {
        let module = match GetModuleHandleW(None) {
            Ok(module) => module,
            Err(_) => return,
        };
        let mouse = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_hook_proc), module, 0);
        let keyboard = SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard_hook_proc), module, 0);
        match mouse {
            Ok(_) => crate::diag::log("输入：鼠标钩子已安装"),
            Err(_) => crate::diag::log("输入：鼠标钩子安装失败，覆盖层不可拖动"),
        }
        match keyboard {
            Ok(_) => crate::diag::log("输入：键盘钩子已安装"),
            Err(_) => crate::diag::log("输入：键盘钩子安装失败，无法输入文本"),
        }
        if mouse.is_err() && keyboard.is_err() {
            return;
        }
        let mut message = MSG::default();
        while GetMessageW(&mut message, HWND::default(), 0, 0).as_bool() {
            // 低层钩子只需要消息循环活着；事件在 hook_proc 里处理。
        }
        if let Ok(hook) = mouse {
            let _ = UnhookWindowsHookEx(hook);
        }
        if let Ok(hook) = keyboard {
            let _ = UnhookWindowsHookEx(hook);
        }
    }
}

unsafe extern "system" fn mouse_hook_proc(
    code: i32,
    wparam: windows::Win32::Foundation::WPARAM,
    lparam: windows::Win32::Foundation::LPARAM,
) -> windows::Win32::Foundation::LRESULT {
    use windows::Win32::Foundation::LRESULT;
    use windows::Win32::UI::WindowsAndMessaging::{
        CallNextHookEx, MSLLHOOKSTRUCT, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL,
    };

    if code < 0 {
        return CallNextHookEx(None, code, wparam, lparam);
    }
    let message = wparam.0 as u32;
    let data = (lparam.0 as *const MSLLHOOKSTRUCT).read();
    {
        let mut state = raw().lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        state.screen_x = data.pt.x;
        state.screen_y = data.pt.y;
        state.seen = true;
        match message {
            WM_MOUSEMOVE => {}
            WM_LBUTTONDOWN => {
                state.down = true;
                state.pressed = true;
            }
            WM_LBUTTONUP => {
                state.down = false;
                state.released = true;
            }
            WM_MOUSEWHEEL => {
                // 高位字是有符号的滚动量，一格 120；向前滚为正，这里翻成向下为正。
                let delta = ((wparam.0 >> 16) as i16) as f32 / 120.0;
                state.wheel += -delta;
            }
            _ => {}
        }
    }
    // 指针压在组件上时吞掉按键事件：覆盖层吃掉点击，游戏不会误触。
    // 用带心跳的判断：渲染线程停了、覆盖层隐藏了，钩子必须放行。
    match message {
        WM_LBUTTONDOWN => {
            if fresh(&OVER_UI, &OVER_UI_AT) {
                SWALLOW_BUTTON.store(true, Ordering::Release);
                return LRESULT(1);
            }
            SWALLOW_BUTTON.store(false, Ordering::Release);
        }
        WM_LBUTTONUP => {
            if SWALLOW_BUTTON.swap(false, Ordering::AcqRel) {
                return LRESULT(1);
            }
        }
        _ => {}
    }
    CallNextHookEx(None, code, wparam, lparam)
}

unsafe extern "system" fn keyboard_hook_proc(
    code: i32,
    wparam: windows::Win32::Foundation::WPARAM,
    lparam: windows::Win32::Foundation::LPARAM,
) -> windows::Win32::Foundation::LRESULT {
    use windows::Win32::Foundation::LRESULT;
    use windows::Win32::UI::WindowsAndMessaging::{
        CallNextHookEx, KBDLLHOOKSTRUCT, WM_KEYDOWN, WM_KEYUP, WM_SYSKEYDOWN, WM_SYSKEYUP,
    };

    if code < 0 {
        return CallNextHookEx(None, code, wparam, lparam);
    }
    let message = wparam.0 as u32;
    let data = (lparam.0 as *const KBDLLHOOKSTRUCT).read();
    let vk = data.vkCode;
    let down = matches!(message, WM_KEYDOWN | WM_SYSKEYDOWN);
    let up = matches!(message, WM_KEYUP | WM_SYSKEYUP);
    if !down && !up {
        return CallNextHookEx(None, code, wparam, lparam);
    }

    if down {
        let focus = fresh(&TEXT_FOCUS, &TEXT_FOCUS_AT);
        // 主界面快捷键优先：命中就切换主界面并吃掉这一下（松开事件由成对逻辑吞掉）。
        // 录入新键时无条件生效；平时若输入框持有焦点且绑定的是字符键，则让位给输入。
        let hotkey_ok = crate::hotkey::is_recording()
            || !focus
            || !crate::hotkey::blocks_text(crate::hotkey::current().1);
        if hotkey_ok && crate::hotkey::handle_key_down(vk, modifiers()) {
            swallowed_keys()
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .insert(vk);
            return LRESULT(1);
        }
        if !focus {
            return CallNextHookEx(None, code, wparam, lparam);
        }
        swallowed_keys()
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .insert(vk);
        if let Some(event) = translate(vk, data.scanCode) {
            let mut queue = keys().lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            // 队列有上限：渲染线程卡住时不能无限增长。
            if queue.len() < 64 {
                queue.push(event);
            }
        }
        return LRESULT(1);
    }

    // 松开：只有按下被吞掉的键才吞掉，保持游戏侧按键状态成对。
    let swallowed = swallowed_keys()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .remove(&vk);
    if swallowed {
        return LRESULT(1);
    }
    CallNextHookEx(None, code, wparam, lparam)
}

/// 当前按住的修饰键位（[`crate::hotkey`] 的 `MOD_*`）。
unsafe fn modifiers() -> u32 {
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_CONTROL, VK_MENU, VK_SHIFT};

    let down = |key: windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY| {
        GetKeyState(key.0 as i32) as u16 & 0x8000 != 0
    };
    let mut mods = 0;
    if down(VK_CONTROL) {
        mods |= crate::hotkey::MOD_CTRL;
    }
    if down(VK_SHIFT) {
        mods |= crate::hotkey::MOD_SHIFT;
    }
    if down(VK_MENU) {
        mods |= crate::hotkey::MOD_ALT;
    }
    mods
}

/// 把虚拟键换算成 [`KeyEvent`]：功能键直接映射，其余用 `ToUnicodeEx` 取字符。
unsafe fn translate(vk: u32, scan: u32) -> Option<KeyEvent> {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        GetKeyboardLayout, GetKeyboardState, GetKeyState, ToUnicodeEx, VK_CONTROL, VK_SHIFT,
    };

    let ctrl = GetKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000 != 0;
    let shift = GetKeyState(VK_SHIFT.0 as i32) as u16 & 0x8000 != 0;
    let key = match vk {
        0x08 => Key::Backspace,
        0x2E => Key::Delete,
        0x0D => Key::Enter,
        0x1B => Key::Escape,
        0x25 => Key::Left,
        0x27 => Key::Right,
        0x24 => Key::Home,
        0x23 => Key::End,
        _ => {
            let mut state = [0u8; 256];
            if GetKeyboardState(&mut state).is_err() {
                return None;
            }
            let mut buffer = [0u16; 8];
            let layout = GetKeyboardLayout(0);
            let written = ToUnicodeEx(vk, scan, &state, &mut buffer, 0, layout);
            if written <= 0 {
                return Some(KeyEvent::with_mods(Key::Other, ctrl, shift));
            }
            let text = String::from_utf16_lossy(&buffer[..written as usize]);
            let ch = text.chars().next()?;
            if ch.is_control() {
                return Some(KeyEvent::with_mods(Key::Other, ctrl, shift));
            }
            Key::Char(ch)
        }
    };
    Some(KeyEvent::with_mods(key, ctrl, shift))
}

/// 把文本写入剪贴板（CF_UNICODETEXT）。
pub fn set_clipboard_text(text: &str) -> bool {
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
    };
    use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
    use windows::Win32::System::Ole::CF_UNICODETEXT;

    unsafe {
        if OpenClipboard(None).is_err() {
            return false;
        }
        let _ = EmptyClipboard();
        let wide: Vec<u16> = text.encode_utf16().chain(Some(0)).collect();
        let Ok(handle) = GlobalAlloc(GMEM_MOVEABLE, wide.len() * 2) else {
            let _ = CloseClipboard();
            return false;
        };
        let pointer = GlobalLock(handle) as *mut u16;
        if pointer.is_null() {
            let _ = CloseClipboard();
            return false;
        }
        std::ptr::copy_nonoverlapping(wide.as_ptr(), pointer, wide.len());
        let _ = GlobalUnlock(handle);
        let ok = SetClipboardData(CF_UNICODETEXT.0 as u32, HANDLE(handle.0)).is_ok();
        let _ = CloseClipboard();
        ok
    }
}

/// 读剪贴板里的文本（CF_UNICODETEXT）。
pub fn clipboard_text() -> Option<String> {
    use windows::Win32::System::DataExchange::{CloseClipboard, GetClipboardData, OpenClipboard};
    use windows::Win32::System::Memory::{GlobalLock, GlobalUnlock};
    use windows::Win32::System::Ole::CF_UNICODETEXT;

    unsafe {
        if OpenClipboard(None).is_err() {
            return None;
        }
        let handle = GetClipboardData(CF_UNICODETEXT.0 as u32).ok();
        let text = handle.and_then(|handle| {
            if handle.0.is_null() {
                return None;
            }
            let global = windows::Win32::Foundation::HGLOBAL(handle.0);
            let pointer = GlobalLock(global) as *const u16;
            if pointer.is_null() {
                return None;
            }
            let mut length = 0usize;
            while *pointer.add(length) != 0 && length < 1 << 16 {
                length += 1;
            }
            let text = String::from_utf16_lossy(std::slice::from_raw_parts(pointer, length));
            let _ = GlobalUnlock(global);
            Some(text)
        });
        let _ = CloseClipboard();
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 心跳过期后钩子必须放行：这是「隐藏覆盖层后整个屏幕点不动」的根因防线。
    #[test]
    fn stale_flags_stop_swallowing_input() {
        let now = 10_000u64;
        // 刚刷新过：吞输入。
        assert!(fresh_at(true, now - 100, now));
        // 超过 TTL：放行。
        assert!(!fresh_at(true, now - STATE_TTL_MS, now));
        assert!(!fresh_at(true, now - STATE_TTL_MS - 1, now));
        // 标记本身就是 false：放行。
        assert!(!fresh_at(false, now, now));
        // 时间戳为 0（从未刷新）：放行。
        assert!(!fresh_at(true, 0, now));
    }

    #[test]
    fn reset_releases_every_swallow_state() {
        set_pointer_over_ui(true);
        set_text_focus(true);
        SWALLOW_BUTTON.store(true, Ordering::Release);
        swallowed_keys()
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .insert(0x41);
        {
            let mut state = raw().lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            state.down = true;
            state.pressed = true;
            state.wheel = 1.0;
        }

        reset();

        assert!(!fresh(&OVER_UI, &OVER_UI_AT));
        assert!(!fresh(&TEXT_FOCUS, &TEXT_FOCUS_AT));
        assert!(!SWALLOW_BUTTON.load(Ordering::Acquire));
        assert!(swallowed_keys()
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .is_empty());
        let state = *raw().lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        assert!(!state.down);
        assert!(!state.pressed);
        assert_eq!(state.wheel, 0.0);
    }
}
