//! EGL 钩子：在 `eglSwapBuffers` 前绘制覆盖层。
//!
//! Android 上真正的符号拦截依赖加载器（启动器把模组放在游戏的 linker
//! namespace 前部）；同时导出 `copper_mod_render_frame` 供桥接层直接调用。

use crate::{gles, CORE, VISIBLE};
use std::ffi::{c_char, c_void};
use std::sync::atomic::Ordering;
use std::sync::{Mutex, OnceLock};

type EglSwapBuffers = unsafe extern "C" fn(*mut c_void, *mut c_void) -> u32;
type EglQuerySurface = unsafe extern "C" fn(*mut c_void, *mut c_void, i32, *mut i32) -> u32;

const EGL_WIDTH: i32 = 0x3057;
const EGL_HEIGHT: i32 = 0x3056;

static REAL_SWAP: OnceLock<usize> = OnceLock::new();
static GL: Mutex<Option<glow::Context>> = Mutex::new(None);

pub fn egl_proc(name: &str) -> *const c_void {
    let Ok(symbol) = std::ffi::CString::new(name) else {
        return std::ptr::null();
    };
    unsafe { libc::dlsym(libc::RTLD_DEFAULT, symbol.as_ptr() as *const c_char) }
}

fn real_swap_buffers() -> Option<EglSwapBuffers> {
    let value = REAL_SWAP.get_or_init(|| unsafe {
        let symbol = libc::dlsym(libc::RTLD_NEXT, c"eglSwapBuffers".as_ptr() as *const c_char);
        symbol as usize
    });
    if *value == 0 {
        None
    } else {
        Some(unsafe { std::mem::transmute::<usize, EglSwapBuffers>(*value) })
    }
}

unsafe fn query_surface_size(display: *mut c_void, surface: *mut c_void) -> (i32, i32) {
    let symbol = libc::dlsym(
        libc::RTLD_DEFAULT,
        c"eglQuerySurface".as_ptr() as *const c_char,
    );
    if symbol.is_null() {
        return (0, 0);
    }
    let query: EglQuerySurface = std::mem::transmute(symbol);
    let mut width = 0i32;
    let mut height = 0i32;
    if query(display, surface, EGL_WIDTH, &mut width) == 0
        || query(display, surface, EGL_HEIGHT, &mut height) == 0
    {
        return (0, 0);
    }
    (width, height)
}

/// 用当前 EGL 上下文的函数指针绘制。调用方保证当前上下文有效。
pub unsafe fn render_with_current_context(width: i32, height: i32) {
    if width <= 0 || height <= 0 {
        return;
    }
    let Some(core) = CORE.get() else {
        return;
    };
    let mut guard = match GL.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };
    if guard.is_none() {
        *guard = Some(glow::Context::from_loader_function(|name| egl_proc(name)));
    }
    if let Some(gl) = guard.as_ref() {
        gles::render(gl, width, height, core);
    }
}

#[no_mangle]
pub unsafe extern "C" fn eglSwapBuffers(display: *mut c_void, surface: *mut c_void) -> u32 {
    let Some(real) = real_swap_buffers() else {
        return 0;
    };
    if VISIBLE.load(Ordering::Relaxed) {
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let (width, height) = query_surface_size(display, surface);
            render_with_current_context(width, height);
        }));
    }
    real(display, surface)
}
