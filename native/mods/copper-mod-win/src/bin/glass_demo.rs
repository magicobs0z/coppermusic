//! 独立液态玻璃验证窗口：创建交换链，先画彩色背景，再让同一套玻璃管线
//! 采样并模糊背景，验证模糊、加深、边缘折射和弹簧动画。

use copper_mod_render::{Color, DrawList, PaintRect, Rect};
use std::time::{Duration, Instant};
use windows::core::{w, Result};
use windows::Win32::Foundation::{HINSTANCE, HMODULE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDeviceAndSwapChain, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION,
    ID3D11Device, ID3D11DeviceContext,
};
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_FEATURE_LEVEL_11_0};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_MODE_DESC, DXGI_MODE_SCALING_UNSPECIFIED,
    DXGI_MODE_SCANLINE_ORDER_UNSPECIFIED, DXGI_RATIONAL, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    IDXGISwapChain, DXGI_PRESENT, DXGI_SWAP_CHAIN_DESC, DXGI_SWAP_EFFECT_DISCARD,
    DXGI_USAGE_RENDER_TARGET_OUTPUT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    AdjustWindowRect, CreateWindowExW, DefWindowProcW, DispatchMessageW, GetClientRect,
    LoadCursorW, PeekMessageW, PostQuitMessage, RegisterClassW, ShowWindow, TranslateMessage,
    CS_HREDRAW, CS_VREDRAW, CW_USEDEFAULT, IDC_ARROW, MSG, PM_REMOVE, SW_SHOW, WM_DESTROY,
    WM_KEYDOWN, WM_QUIT, WNDCLASSW, WS_CAPTION, WS_MINIMIZEBOX, WS_OVERLAPPED, WS_SYSMENU,
};

const WIDTH: i32 = 1280;
const HEIGHT: i32 = 720;

unsafe extern "system" fn wndproc(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match message {
        WM_DESTROY => {
            PostQuitMessage(0);
            LRESULT(0)
        }
        WM_KEYDOWN if wparam.0 == 0x1B => {
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, message, wparam, lparam),
    }
}

fn main() -> Result<()> {
    unsafe {
        let instance = GetModuleHandleW(None)?;
        let class_name = w!("CopperGlassDemo");
        let window_class = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wndproc),
            hInstance: HINSTANCE(instance.0),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            hbrBackground: windows::Win32::Graphics::Gdi::HBRUSH(6 as *mut _),
            lpszClassName: class_name,
            ..Default::default()
        };
        RegisterClassW(&window_class);

        let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;
        let mut rect = windows::Win32::Foundation::RECT {
            left: 0,
            top: 0,
            right: WIDTH,
            bottom: HEIGHT,
        };
        AdjustWindowRect(&mut rect, style, false)?;
        let hwnd = CreateWindowExW(
            Default::default(),
            class_name,
            w!("Copper Player - Liquid Glass"),
            style,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            rect.right - rect.left,
            rect.bottom - rect.top,
            None,
            None,
            HINSTANCE(instance.0),
            None,
        )?;
        let _ = ShowWindow(hwnd, SW_SHOW);

        let swap_desc = DXGI_SWAP_CHAIN_DESC {
            BufferDesc: DXGI_MODE_DESC {
                Width: WIDTH as u32,
                Height: HEIGHT as u32,
                RefreshRate: DXGI_RATIONAL {
                    Numerator: 60,
                    Denominator: 1,
                },
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                ScanlineOrdering: DXGI_MODE_SCANLINE_ORDER_UNSPECIFIED,
                Scaling: DXGI_MODE_SCALING_UNSPECIFIED,
            },
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: 2,
            OutputWindow: hwnd,
            Windowed: true.into(),
            SwapEffect: DXGI_SWAP_EFFECT_DISCARD,
            Flags: 0,
        };
        let mut swapchain: Option<IDXGISwapChain> = None;
        let mut device: Option<ID3D11Device> = None;
        let mut context: Option<ID3D11DeviceContext> = None;
        let mut feature = D3D_FEATURE_LEVEL_11_0;
        D3D11CreateDeviceAndSwapChain(
            None,
            D3D_DRIVER_TYPE_HARDWARE,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            Some(&[D3D_FEATURE_LEVEL_11_0]),
            D3D11_SDK_VERSION,
            Some(&swap_desc),
            Some(&mut swapchain),
            Some(&mut device),
            Some(&mut feature),
            Some(&mut context),
        )?;
        let swapchain = swapchain.expect("swapchain");
        let _device = device.expect("device");
        let _context = context.expect("context");
        let _ = feature;

        let started = Instant::now();
        // 截图自检用：COPPER_DEMO_TAB 指定导航项，COPPER_DEMO_ADJUST=1 切到调整位置模式，
        // COPPER_DEMO_POPOVER 指定要强制打开的弹层（queue / add / quality / device）。
        let demo_tab = std::env::var("COPPER_DEMO_TAB")
            .ok()
            .and_then(|value| value.parse::<usize>().ok())
            .unwrap_or(0);
        let demo_adjust = std::env::var("COPPER_DEMO_ADJUST")
            .map(|value| value == "1")
            .unwrap_or(false);
        let demo_popover = std::env::var("COPPER_DEMO_POPOVER").ok();
        // 详情页自检：COPPER_DEMO_PAGE 指定要强制打开的页面（search / playlist / artist）。
        let demo_page = std::env::var("COPPER_DEMO_PAGE").ok();
        // 基础设施自检页：文本输入、裁剪、虚拟列表、Toast。
        let demo_infra = std::env::var("COPPER_DEMO_INFRA")
            .map(|value| value == "1")
            .unwrap_or(false);
        if demo_infra {
            CopperPlayerMod::demo_input_start();
        }
        // 封面流自检：COPPER_DEMO_COVER 给了封面地址时启动拉取线程。
        if std::env::var("COPPER_DEMO_COVER").is_ok() {
            CopperPlayerMod::demo_cover_stream_start();
        }
        // 正常游戏模式自检：COPPER_DEMO_GAME=1 关掉主界面，只留不响应输入的小组件。
        if std::env::var("COPPER_DEMO_GAME")
            .map(|value| value == "1")
            .unwrap_or(false)
        {
            CopperPlayerMod::demo_set_main_open(false);
        }
        let mut message = MSG::default();
        // 截图自检用：COPPER_DEMO_DUMP 指定 BMP 路径，把后备缓冲读回磁盘
        // （无显示器的会话里屏幕抓取拿不到 D3D 内容，读回是唯一可靠的自检方式）。
        let dump_path = std::env::var("COPPER_DEMO_DUMP").ok();
        let dump_frame = std::env::var("COPPER_DEMO_DUMP_FRAME")
            .ok()
            .and_then(|value| value.parse::<u32>().ok())
            .unwrap_or(30);
        let mut frame = 0u32;
        loop {
            while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                if message.message == WM_QUIT {
                    return Ok(());
                }
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
            let mut client = windows::Win32::Foundation::RECT::default();
            GetClientRect(hwnd, &mut client)?;
            let width = client.right as f32;
            let height = client.bottom as f32;
            if width > 1.0 && height > 1.0 {
                let time = started.elapsed().as_secs_f32();
                let mut background =
                    DrawList::new(Rect::new(0.0, 0.0, width, height));
                paint_background(&mut background, width, height, time);
                CopperPlayerMod::render_draw_list(&swapchain, &background, false);
                let glass = if demo_infra {
                    CopperPlayerMod::infra_demo_list(width, height)
                } else {
                    CopperPlayerMod::glass_demo_list_at(
                        width,
                        height,
                        demo_tab,
                        demo_adjust,
                        demo_popover.as_deref(),
                        demo_page.as_deref(),
                    )
                };
                CopperPlayerMod::render_draw_list(&swapchain, &glass, true);
                frame += 1;
                if let Some(path) = dump_path.as_deref() {
                    if frame == dump_frame {
                        dump_backbuffer(&swapchain, path)?;
                    }
                }
                let _ = swapchain.Present(1, DXGI_PRESENT(0));
            }
            std::thread::sleep(Duration::from_millis(16));
        }
    }
}

/// 把交换链的后备缓冲读回并写成 24 位 BMP（自检用，不依赖桌面合成）。
unsafe fn dump_backbuffer(swapchain: &IDXGISwapChain, path: &str) -> Result<()> {
    use windows::Win32::Graphics::Direct3D11::{
        D3D11_CPU_ACCESS_READ, D3D11_MAPPED_SUBRESOURCE, D3D11_MAP_READ, D3D11_TEXTURE2D_DESC,
        D3D11_USAGE_STAGING, ID3D11Texture2D,
    };

    let device: ID3D11Device = swapchain.GetDevice()?;
    let context: ID3D11DeviceContext = device.GetImmediateContext()?;
    let back: ID3D11Texture2D = swapchain.GetBuffer(0)?;
    let mut desc = D3D11_TEXTURE2D_DESC::default();
    back.GetDesc(&mut desc);
    let staging_desc = D3D11_TEXTURE2D_DESC {
        Usage: D3D11_USAGE_STAGING,
        CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
        BindFlags: 0,
        ..desc
    };
    let mut staging: Option<ID3D11Texture2D> = None;
    device.CreateTexture2D(&staging_desc, None, Some(&mut staging))?;
    let staging = staging.expect("staging");
    context.CopyResource(&staging, &back);
    let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
    context.Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))?;
    let pitch = mapped.RowPitch as usize;
    let width = desc.Width as usize;
    let height = desc.Height as usize;
    let pixels = std::slice::from_raw_parts(mapped.pData as *const u8, pitch * height);

    let row_size = (width * 3 + 3) / 4 * 4;
    let mut bmp = Vec::with_capacity(54 + row_size * height);
    bmp.extend_from_slice(b"BM");
    bmp.extend_from_slice(&((54 + row_size * height) as u32).to_le_bytes());
    bmp.extend_from_slice(&0u32.to_le_bytes());
    bmp.extend_from_slice(&54u32.to_le_bytes());
    bmp.extend_from_slice(&40u32.to_le_bytes());
    bmp.extend_from_slice(&(width as i32).to_le_bytes());
    bmp.extend_from_slice(&(height as i32).to_le_bytes());
    bmp.extend_from_slice(&1u16.to_le_bytes());
    bmp.extend_from_slice(&24u16.to_le_bytes());
    bmp.extend_from_slice(&0u32.to_le_bytes());
    bmp.extend_from_slice(&((row_size * height) as u32).to_le_bytes());
    bmp.extend_from_slice(&[0u8; 16]);
    for row in (0..height).rev() {
        let line = &pixels[row * pitch..row * pitch + width * 4];
        for column in 0..width {
            bmp.push(line[column * 4]);
            bmp.push(line[column * 4 + 1]);
            bmp.push(line[column * 4 + 2]);
        }
        bmp.resize(bmp.len() + (row_size - width * 3), 0);
    }
    context.Unmap(&staging, 0);
    std::fs::write(path, bmp)?;
    eprintln!("[copper-mod] 已读回 {width}x{height} 到 {path}");
    Ok(())
}

fn paint_background(list: &mut DrawList, width: f32, height: f32, time: f32) {
    list.push_rect(PaintRect::filled(
        Rect::new(0.0, 0.0, width, height),
        0.0,
        Color::rgba(10, 12, 18, 255),
    ));
    // 彩色光斑与斜带，给玻璃层提供可观察的模糊/折射内容。
    let blobs = [
        (0.16, 0.22, 0.34, Color::rgba(255, 96, 84, 150)),
        (0.42, 0.12, 0.28, Color::rgba(255, 176, 74, 120)),
        (0.72, 0.28, 0.36, Color::rgba(92, 200, 168, 130)),
        (0.30, 0.72, 0.40, Color::rgba(84, 132, 255, 120)),
        (0.78, 0.76, 0.30, Color::rgba(210, 96, 220, 110)),
    ];
    for (index, (x, y, size, color)) in blobs.iter().enumerate() {
        let drift = (time * 0.22 + index as f32).sin() * 18.0;
        list.push_rect(PaintRect::filled(
            Rect::new(
                width * x + drift,
                height * y + drift * 0.6,
                width * size,
                width * size,
            ),
            width * size * 0.5,
            *color,
        ));
    }
    // 细斜线增强玻璃边缘折射的可见度。
    for index in 0..26 {
        let offset = index as f32 * 34.0 - 160.0;
        list.push_rect(PaintRect::filled(
            Rect::new(offset + time * 8.0, 0.0, 3.0, height),
            0.0,
            Color::rgba(255, 255, 255, 34),
        ));
    }
    // 高频点阵与细纹：位于主卡和灵动岛下方，用于对比玻璃内外的清晰度。
    for row in 0..4 {
        for col in 0..8 {
            let x = 56.0 + col as f32 * 30.0 + (time * 1.7).sin() * 2.0;
            let y = 470.0 + row as f32 * 28.0;
            list.push_rect(PaintRect::filled(
                Rect::new(x, y, 10.0, 10.0),
                5.0,
                Color::rgba(255, 255, 255, 70),
            ));
        }
    }
    for index in 0..22 {
        let x = 344.0 + index as f32 * 15.0;
        list.push_rect(PaintRect::filled(
            Rect::new(x, 32.0, 4.0, 54.0),
            2.0,
            Color::rgba(255, 255, 255, 52),
        ));
    }
    // 大尺寸棋盘：放在主卡右侧空白区，模糊后仍能辨认轮廓。
    for (row, col) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
        let light = (row + col) % 2 == 0;
        list.push_rect(PaintRect::filled(
            Rect::new(
                302.0 + col as f32 * 58.0,
                566.0 + row as f32 * 58.0,
                58.0,
                58.0,
            ),
            12.0,
            if light {
                Color::rgba(255, 255, 255, 150)
            } else {
                Color::rgba(255, 186, 96, 160)
            },
        ));
    }
    // 灵动岛右侧的粗竖条，验证边缘折射。
    for index in 0..4 {
        list.push_rect(PaintRect::filled(
            Rect::new(772.0 + index as f32 * 20.0, 34.0, 12.0, 50.0),
            6.0,
            Color::rgba(150, 236, 255, 150),
        ));
    }
}
