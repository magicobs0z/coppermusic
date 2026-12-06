//! 鼠标输入：低层钩子采集指针状态，渲染线程换算成覆盖层坐标。
//!
//! 钩子只记录屏幕坐标与按键边沿；「指针是否落在组件上」由渲染线程按每帧登记的
//! 命中区域判定，再通过 [`set_pointer_over_ui`] 回传，钩子在按键事件上据此吞掉
//! 输入，避免点覆盖层时游戏也收到点击。

use copper_mod_render::components::Pointer;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};

/// 钩子线程看到的原始状态（屏幕坐标）。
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
/// 本次按下是否被覆盖层吞掉；松开时据此决定是否一起吞掉。
static SWALLOW_BUTTON: AtomicBool = AtomicBool::new(false);

fn raw() -> &'static Mutex<Raw> {
    RAW.get_or_init(|| Mutex::new(Raw::default()))
}

/// 渲染线程每帧回传：指针是否落在某个组件上。
pub fn set_pointer_over_ui(over: bool) {
    OVER_UI.store(over, Ordering::Release);
}

/// 启动钩子线程；失败时覆盖层保持不可交互（仍可显示）。
pub fn start() {
    std::thread::Builder::new()
        .name("copper-mod-input".into())
        .spawn(hook_thread)
        .ok();
}

/// 换算成覆盖层坐标的指针快照。指针不在游戏窗口内时返回 `None`。
pub fn pointer(overlay_width: f32, overlay_height: f32) -> Option<Pointer> {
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
        Some(Pointer {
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
        GetMessageW, SetWindowsHookExW, UnhookWindowsHookEx, MSG, WH_MOUSE_LL,
    };

    unsafe {
        let module = match GetModuleHandleW(None) {
            Ok(module) => module,
            Err(_) => return,
        };
        let hook = SetWindowsHookExW(WH_MOUSE_LL, Some(hook_proc), module, 0);
        let Ok(hook) = hook else {
            crate::diag::log("输入：SetWindowsHookExW 失败，覆盖层不可拖动");
            return;
        };
        crate::diag::log("输入：鼠标钩子已安装");
        let mut message = MSG::default();
        while GetMessageW(&mut message, HWND::default(), 0, 0).as_bool() {
            // 低层钩子只需要消息循环活着；事件在 hook_proc 里处理。
        }
        let _ = UnhookWindowsHookEx(hook);
    }
}

unsafe extern "system" fn hook_proc(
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
    // 按下与松开必须成对处理：只吞一半会让游戏认为按键还按着（反之亦然），
    // 之后的事件会被系统判成重复按下而丢弃。
    match message {
        WM_LBUTTONDOWN => {
            if OVER_UI.load(Ordering::Acquire) {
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
