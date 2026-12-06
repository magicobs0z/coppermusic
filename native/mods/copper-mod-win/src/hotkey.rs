//! 主界面快捷键：默认 F7 打开 / 关闭主界面，设置页可以改成任意按键。
//!
//! 快捷键不走 `RegisterHotKey`（容易被别的程序占用，且改键要重新注册），而是直接在
//! 已经装好的低层键盘钩子里判定：钩子线程每帧读一个打包的原子量，改键立即生效。
//!
//! 「主界面是否打开」也是这里的唯一事实源：渲染线程每帧读 [`main_open`]，关闭按钮与
//! 快捷键都写它。关掉主界面后立刻放行输入（[`crate::input::reset`]），不等下一帧。

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

/// 配置文件名（位于模块数据目录）。
const FILE: &str = "ui-hotkey.json";
/// 默认虚拟键：F7。
const DEFAULT_VK: u32 = 0x76;

/// 修饰键位。
pub const MOD_CTRL: u32 = 1;
pub const MOD_SHIFT: u32 = 2;
pub const MOD_ALT: u32 = 4;

/// 打包的快捷键：低 8 位修饰键，高 24 位虚拟键。
static PACKED: AtomicU32 = AtomicU32::new(DEFAULT_VK << 8);
/// 主界面是否打开。
static MAIN_OPEN: AtomicBool = AtomicBool::new(true);
/// 是否正在录入新快捷键。
static RECORDING: AtomicBool = AtomicBool::new(false);

fn pack(mods: u32, vk: u32) -> u32 {
    (mods & 0xff) | (vk << 8)
}

fn unpack(value: u32) -> (u32, u32) {
    (value & 0xff, value >> 8)
}

/// 当前快捷键：（修饰键位，虚拟键）。
pub fn current() -> (u32, u32) {
    unpack(PACKED.load(Ordering::Acquire))
}

/// 快捷键的可读名称，例如 `F7`、`Ctrl + Shift + M`。
pub fn label() -> String {
    let (mods, vk) = current();
    let mut parts: Vec<String> = Vec::with_capacity(4);
    if mods & MOD_CTRL != 0 {
        parts.push("Ctrl".to_owned());
    }
    if mods & MOD_SHIFT != 0 {
        parts.push("Shift".to_owned());
    }
    if mods & MOD_ALT != 0 {
        parts.push("Alt".to_owned());
    }
    parts.push(vk_name(vk));
    parts.join(" + ")
}

/// 虚拟键的可读名称。
fn vk_name(vk: u32) -> String {
    match vk {
        0x08 => return "Backspace".to_owned(),
        0x09 => return "Tab".to_owned(),
        0x0D => return "Enter".to_owned(),
        0x14 => return "CapsLock".to_owned(),
        0x20 => return "Space".to_owned(),
        0x21 => return "PageUp".to_owned(),
        0x22 => return "PageDown".to_owned(),
        0x23 => return "End".to_owned(),
        0x24 => return "Home".to_owned(),
        0x25 => return "Left".to_owned(),
        0x26 => return "Up".to_owned(),
        0x27 => return "Right".to_owned(),
        0x28 => return "Down".to_owned(),
        0x2D => return "Insert".to_owned(),
        0x2E => return "Delete".to_owned(),
        0x30..=0x39 | 0x41..=0x5A => {
            return char::from_u32(vk).map(String::from).unwrap_or_default();
        }
        0x60..=0x69 => return format!("Num{}", vk - 0x60),
        0x6A..=0x6F => {
            return ["Num*", "Num+", "Num-", "Num.", "Num/", "NumEnter"][(vk - 0x6A) as usize]
                .to_owned();
        }
        0x70..=0x87 => return format!("F{}", vk - 0x6F),
        0xBA => return ";".to_owned(),
        0xBB => return "=".to_owned(),
        0xBC => return ",".to_owned(),
        0xBD => return "-".to_owned(),
        0xBE => return ".".to_owned(),
        0xBF => return "/".to_owned(),
        0xC0 => return "`".to_owned(),
        0xDB => return "[".to_owned(),
        0xDC => return "\\".to_owned(),
        0xDD => return "]".to_owned(),
        0xDE => return "'".to_owned(),
        _ => {}
    }
    format!("VK{vk:#04X}")
}

/// 纯修饰键：录入时不能当作快捷键本身。
fn is_modifier(vk: u32) -> bool {
    matches!(
        vk,
        0x10 | 0x11 | 0x12 | 0x5B | 0x5C | 0xA0 | 0xA1 | 0xA2 | 0xA3 | 0xA4 | 0xA5
    )
}

/// 这个虚拟键会不会打出字符：会的话，输入框持有焦点时不能拿它当快捷键，
/// 否则那个字符就再也打不出来了（功能键不受影响）。
pub fn blocks_text(vk: u32) -> bool {
    matches!(vk, 0x30..=0x39 | 0x41..=0x5A | 0x60..=0x6F | 0xBA..=0xC0 | 0xDB..=0xDE)
}

/// 主界面是否打开。
pub fn main_open() -> bool {
    MAIN_OPEN.load(Ordering::Acquire)
}

/// 设定主界面开关；关闭时立刻放行输入（钩子不能等下一帧）。
pub fn set_main_open(open: bool) {
    let before = MAIN_OPEN.swap(open, Ordering::AcqRel);
    if before && !open {
        crate::input::reset();
    }
}

/// 切换主界面开关。
pub fn toggle_main_open() {
    set_main_open(!main_open());
}

/// 开始录入新快捷键：下一次按键按下即生效（Esc 取消）。
pub fn begin_record() {
    RECORDING.store(true, Ordering::Release);
}

/// 是否正在录入。
pub fn is_recording() -> bool {
    RECORDING.load(Ordering::Acquire)
}

/// 取消录入。
pub fn cancel_record() {
    RECORDING.store(false, Ordering::Release);
}

/// 钩子线程：按键按下时调用。返回 `true` 表示这一下被吃掉（切换主界面或录入新键）。
pub fn handle_key_down(vk: u32, mods: u32) -> bool {
    if RECORDING.load(Ordering::Acquire) {
        // Esc 取消录入；纯修饰键继续等真正的按键。
        if vk == 0x1B {
            RECORDING.store(false, Ordering::Release);
            return true;
        }
        if is_modifier(vk) {
            return false;
        }
        RECORDING.store(false, Ordering::Release);
        set(vk, mods);
        return true;
    }
    let (want_mods, want_vk) = current();
    if vk == want_vk && mods == want_mods {
        toggle_main_open();
        return true;
    }
    false
}

/// 设定并持久化快捷键。
pub fn set(vk: u32, mods: u32) {
    PACKED.store(pack(mods, vk), Ordering::Release);
    save(vk, mods);
}

fn path() -> Option<std::path::PathBuf> {
    crate::module_data_dir().map(|dir| dir.join(FILE))
}

/// 启动时读取持久化的快捷键；文件缺失或损坏时保持默认值。
pub fn load() {
    let Some(path) = path() else {
        return;
    };
    let Ok(content) = std::fs::read_to_string(path) else {
        return;
    };
    let Ok(value) = serde_json::from_str::<serde_json::Value>(&content) else {
        return;
    };
    let vk = value.get("vk").and_then(serde_json::Value::as_u64);
    let mods = value.get("modifiers").and_then(serde_json::Value::as_u64);
    let (Some(vk), Some(mods)) = (vk, mods) else {
        return;
    };
    if vk == 0 || vk > 0xFF || is_modifier(vk as u32) {
        return;
    }
    PACKED.store(pack(mods as u32 & 0xff, vk as u32), Ordering::Release);
}

fn save(vk: u32, mods: u32) {
    let Some(path) = path() else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let value = serde_json::json!({ "version": 1, "modifiers": mods, "vk": vk });
    if let Err(error) = std::fs::write(&path, value.to_string()) {
        crate::diag::log(&format!("快捷键持久化失败: {error}"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 快捷键状态是全局的：切换与录入流程放在同一个用例里串行跑，结束还原默认。
    #[test]
    fn toggle_and_record_flow() {
        assert_eq!(current(), (0, DEFAULT_VK));
        assert_eq!(label(), "F7");

        // 命中快捷键：切换主界面并吃掉这一下。
        assert!(handle_key_down(DEFAULT_VK, 0));
        assert!(!main_open());
        assert!(handle_key_down(DEFAULT_VK, 0));
        assert!(main_open());

        // 不匹配（换键或多了修饰键）：放行给游戏。
        assert!(!handle_key_down(0x4D, 0));
        assert!(!handle_key_down(DEFAULT_VK, MOD_CTRL));

        // 录入：Esc 取消，保留原键。
        begin_record();
        assert!(is_recording());
        assert!(handle_key_down(0x1B, 0));
        assert!(!is_recording());
        assert_eq!(current(), (0, DEFAULT_VK));

        // 录入：纯修饰键继续等，真正的按键才生效。
        begin_record();
        assert!(!handle_key_down(0x11, MOD_CTRL));
        assert!(is_recording());
        assert!(handle_key_down(0x4D, MOD_CTRL | MOD_SHIFT));
        assert!(!is_recording());
        assert_eq!(current(), (MOD_CTRL | MOD_SHIFT, 0x4D));
        assert_eq!(label(), "Ctrl + Shift + M");
        assert!(handle_key_down(0x4D, MOD_CTRL | MOD_SHIFT));
        assert!(!main_open());
        set_main_open(true);

        PACKED.store(pack(0, DEFAULT_VK), Ordering::Release);
    }

    #[test]
    fn names_cover_function_keys_and_letters() {
        assert_eq!(vk_name(0x70), "F1");
        assert_eq!(vk_name(0x87), "F24");
        assert_eq!(vk_name(0x4D), "M");
        assert_eq!(vk_name(0x31), "1");
        assert_eq!(vk_name(0x20), "Space");
    }

    #[test]
    fn modifiers_are_never_a_hotkey_by_themselves() {
        for vk in [0x10, 0x11, 0x12, 0x5B, 0xA2] {
            assert!(is_modifier(vk), "{vk:#x} 应被判为修饰键");
        }
        assert!(!is_modifier(0x76));
    }

    #[test]
    fn pack_round_trips() {
        assert_eq!(
            unpack(pack(MOD_CTRL | MOD_SHIFT, 0x4D)),
            (MOD_CTRL | MOD_SHIFT, 0x4D)
        );
    }

    #[test]
    fn character_keys_block_typing() {
        // 字母、数字、小键盘与标点会打出字符：输入框有焦点时不能当快捷键。
        for vk in [0x41, 0x31, 0x60, 0xBA, 0xDE] {
            assert!(blocks_text(vk), "{vk:#x} 应让位给输入框");
        }
        // 功能键与方向键不产出字符：随时可以触发。
        for vk in [0x76, 0x70, 0x25, 0x20] {
            assert!(!blocks_text(vk), "{vk:#x} 不应让位");
        }
    }
}
