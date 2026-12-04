//! JNI 壳。真正的绘制入口既可由 `eglSwapBuffers` 钩子触发，也可由启动器
//! 通过 `copper_mod_render_frame` 直接调用。

use std::ffi::c_void;

const JNI_VERSION_1_6: i32 = 0x0001_0006;

#[no_mangle]
pub unsafe extern "system" fn JNI_OnLoad(_vm: *mut c_void, _reserved: *mut c_void) -> i32 {
    eprintln!("[copper-mod] JNI_OnLoad");
    JNI_VERSION_1_6
}

#[no_mangle]
pub unsafe extern "system" fn JNI_OnUnload(_vm: *mut c_void, _reserved: *mut c_void) {}
