//! 登录二维码：把后端给的 data URL 变成可绘制的图形。
//!
//! 后端有两种来源：
//! - 文本二维码（网易云等）：后端用 `qrcode` crate 生成 SVG，格式固定为
//!   `viewBox="0 0 W H"` + 一条 `M{left} {top}h{w}v{h}H{left}V{top}` 的 path；
//! - 服务端图片（QQ 音乐 / 酷狗）：`data:image/png;base64,...`，用 WIC 在后台线程解码，
//!   解码结果作为第二张贴图（索引 1）交给 D3D11 上传。
//!
//! 渲染线程只读解析结果，不做解码。

use copper_mod_render::components::{display, UiCtx};
use copper_mod_render::Rect;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

/// 解码后的位图（BGRA，与封面同一格式）。
#[derive(Debug, Clone, PartialEq)]
pub struct QrImage {
    pub width: u32,
    pub height: u32,
    pub stride: u32,
    pub bgra: Vec<u8>,
}

/// 文本二维码：模块坐标系里的宽高与暗块矩形。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct QrSvg {
    pub width: u32,
    pub height: u32,
    /// 每个暗块：`[left, top, width, height]`（模块单位）。
    pub rects: Vec<[u32; 4]>,
}

/// 一张二维码的解析结果。
#[derive(Debug, Clone, PartialEq)]
pub enum QrPayload {
    /// 文本二维码（SVG）。
    Svg(QrSvg),
    /// 图片二维码：解码完成后才有内容。
    Image(Arc<QrImage>),
}

static JOB: OnceLock<Mutex<Option<Vec<u8>>>> = OnceLock::new();
static RESULT: OnceLock<Mutex<Option<Arc<QrImage>>>> = OnceLock::new();
static CURRENT: OnceLock<Mutex<Option<(u64, Arc<QrImage>)>>> = OnceLock::new();
static NEXT_ID: AtomicU64 = AtomicU64::new(1);
static STARTED: OnceLock<()> = OnceLock::new();

fn job_slot() -> &'static Mutex<Option<Vec<u8>>> {
    JOB.get_or_init(|| Mutex::new(None))
}

fn result_slot() -> &'static Mutex<Option<Arc<QrImage>>> {
    RESULT.get_or_init(|| Mutex::new(None))
}

fn current_slot() -> &'static Mutex<Option<(u64, Arc<QrImage>)>> {
    CURRENT.get_or_init(|| Mutex::new(None))
}

/// 启动解码线程（幂等）。必须在非渲染线程调用一次。
pub fn start() {
    STARTED.get_or_init(|| {
        let _ = std::thread::Builder::new()
            .name("copper-qr".to_owned())
            .spawn(|| loop {
                let job = job_slot().lock().ok().and_then(|mut slot| slot.take());
                let Some(bytes) = job else {
                    std::thread::sleep(std::time::Duration::from_millis(60));
                    continue;
                };
                if let Some(image) = decode_image(&bytes) {
                    if let Ok(mut slot) = result_slot().lock() {
                        *slot = Some(Arc::new(image));
                    }
                }
            });
    });
}

/// 请求解码一张图片二维码（PNG / JPEG 的原始字节）。
pub fn request_decode(bytes: Vec<u8>) {
    if let Ok(mut slot) = job_slot().lock() {
        *slot = Some(bytes);
    }
}

/// 取走后台解码结果。
pub fn take_decoded() -> Option<Arc<QrImage>> {
    result_slot().lock().ok().and_then(|mut slot| slot.take())
}

/// 指定当前要显示的图片二维码（`None` 表示不显示）。
pub fn show_image(image: Option<Arc<QrImage>>) {
    if let Ok(mut slot) = current_slot().lock() {
        *slot = image.map(|image| (NEXT_ID.fetch_add(1, Ordering::Relaxed), image));
    }
}

/// D3D11 后端取用：当前图片二维码及其编号（编号变了才重新上传）。
pub fn current_image() -> Option<(u64, Arc<QrImage>)> {
    current_slot().lock().ok().and_then(|slot| slot.clone())
}

/// 解析 data URL。SVG 直接解析；图片交给后台线程解码（本帧先返回 `None`）。
pub fn parse_data_url(url: &str) -> Option<QrPayload> {
    let (meta, payload) = url.split_once(',')?;
    if !meta.starts_with("data:") {
        return None;
    }
    if !meta.contains(";base64") {
        return None;
    }
    let bytes = base64_decode(payload)?;
    if meta.contains("image/svg") {
        let text = String::from_utf8(bytes).ok()?;
        return parse_svg(&text).map(QrPayload::Svg);
    }
    request_decode(bytes);
    None
}

/// 解析 `qrcode` crate 生成的 SVG：读 `viewBox` 拿模块宽高，再把 path 拆成暗块矩形。
pub fn parse_svg(text: &str) -> Option<QrSvg> {
    let view_box = between(text, "viewBox=\"", "\"")?;
    let mut parts = view_box.split_whitespace();
    let _ = parts.next()?;
    let _ = parts.next()?;
    let width: u32 = parts.next()?.parse().ok()?;
    let height: u32 = parts.next()?.parse().ok()?;
    let path = between(text, " d=\"", "\"")?;

    // 数字与命令字母分开收集：每个 `M` 开启一个矩形，后面六个数字里前四个是
    // left / top / width / height（后两个是 H / V 回到原点）。
    let mut numbers: Vec<u32> = Vec::new();
    let mut commands: Vec<(char, usize)> = Vec::new();
    let mut current = String::new();
    for ch in path.chars() {
        if ch.is_ascii_digit() {
            current.push(ch);
        } else {
            if !current.is_empty() {
                if let Ok(value) = current.parse::<u32>() {
                    numbers.push(value);
                }
                current.clear();
            }
            if ch.is_ascii_alphabetic() {
                commands.push((ch, numbers.len()));
            }
        }
    }
    if !current.is_empty() {
        if let Ok(value) = current.parse::<u32>() {
            numbers.push(value);
        }
    }

    let mut rects = Vec::new();
    for (index, (command, at)) in commands.iter().enumerate() {
        if *command != 'M' {
            continue;
        }
        // 下一个 `M` 之前的数字都属于这个矩形。
        let end = commands[index + 1..]
            .iter()
            .find(|(command, _)| *command == 'M')
            .map(|(_, at)| *at)
            .unwrap_or(numbers.len());
        if end < at + 4 {
            continue;
        }
        rects.push([
            numbers[*at],
            numbers[*at + 1],
            numbers[*at + 2],
            numbers[*at + 3],
        ]);
    }
    if width == 0 || height == 0 {
        return None;
    }
    Some(QrSvg {
        width,
        height,
        rects,
    })
}

fn between<'a>(text: &'a str, start: &str, end: &str) -> Option<&'a str> {
    let from = text.find(start)? + start.len();
    let rest = &text[from..];
    let to = rest.find(end)?;
    Some(&rest[..to])
}

/// 标准 base64 解码（忽略空白与换行）。
pub fn base64_decode(input: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(input.len() / 4 * 3);
    let mut buffer = 0u32;
    let mut bits = 0u32;
    for byte in input.bytes() {
        let value = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => break,
            b'\r' | b'\n' | b' ' | b'\t' => continue,
            _ => return None,
        } as u32;
        buffer = (buffer << 6) | value;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((buffer >> bits) & 0xff) as u8);
        }
    }
    Some(out)
}

/// 标准 base64 编码（演示数据用）。
pub fn base64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = *chunk.get(1).unwrap_or(&0) as u32;
        let b2 = *chunk.get(2).unwrap_or(&0) as u32;
        let value = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((value >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((value >> 12) & 0x3f) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((value >> 6) & 0x3f) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(value & 0x3f) as usize] as char
        } else {
            '='
        });
    }
    out
}

/// 画二维码：SVG 走暗块矩形，图片走第二张贴图。返回是否画出了内容。
pub fn draw(ctx: &mut UiCtx, rect: Rect, payload: Option<&QrPayload>) -> bool {
    let tokens = *ctx.tokens;
    match payload {
        Some(QrPayload::Svg(svg)) => {
            // 二维码必须高对比：底用前景色、模块用背景色（内容区是深色令牌）。
            ctx.fill(rect, tokens.radius.md, tokens.text);
            let modules = svg.width.max(svg.height) as f32;
            let scale = rect.w.min(rect.h) / modules;
            let origin_x = rect.x + (rect.w - svg.width as f32 * scale) * 0.5;
            let origin_y = rect.y + (rect.h - svg.height as f32 * scale) * 0.5;
            for [left, top, width, height] in &svg.rects {
                let module = Rect::new(
                    origin_x + *left as f32 * scale,
                    origin_y + *top as f32 * scale,
                    *width as f32 * scale,
                    *height as f32 * scale,
                );
                ctx.fill(module, 0.0, tokens.bg);
            }
            true
        }
        Some(QrPayload::Image(_)) => {
            display::cover(ctx, rect, 1, 1.0);
            true
        }
        None => false,
    }
}

/// 演示用二维码：按 `qrcode` crate 的 SVG 格式造一张假图案，只为检查排版。
pub fn demo_data_url() -> String {
    let size = 25u32;
    let mut dark = vec![false; (size * size) as usize];
    // 三个定位角。
    for (cx, cy) in [(0, 0), (size - 7, 0), (0, size - 7)] {
        for y in 0..7 {
            for x in 0..7 {
                let border = x == 0 || y == 0 || x == 6 || y == 6;
                let center = (3..=3).contains(&x) && (3..=3).contains(&y);
                let ring = (2..=4).contains(&x) && (2..=4).contains(&y);
                dark[((cy + y) * size + cx + x) as usize] = border || ring || center;
            }
        }
    }
    // 伪随机模块（固定种子，图案稳定）。
    let mut seed = 0x2545_f491u32;
    for y in 0..size {
        for x in 0..size {
            let in_finder = (x < 8 && y < 8) || (x >= size - 8 && y < 8) || (x < 8 && y >= size - 8);
            if in_finder {
                continue;
            }
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            dark[(y * size + x) as usize] = seed & 0b11 == 0;
        }
    }
    let mut path = String::new();
    for y in 0..size {
        let mut x = 0;
        while x < size {
            if !dark[(y * size + x) as usize] {
                x += 1;
                continue;
            }
            let start = x;
            while x < size && dark[(y * size + x) as usize] {
                x += 1;
            }
            let width = x - start;
            path.push_str(&format!("M{start} {y}h{width}v1H{start}V{y}"));
        }
    }
    let svg = format!(
        concat!(
            r#"<?xml version="1.0" standalone="yes"?>"#,
            r#"<svg xmlns="http://www.w3.org/2000/svg" version="1.1" width="{w}" height="{h}""#,
            r#" viewBox="0 0 {w} {h}" shape-rendering="crispEdges">"#,
            r##"<rect x="0" y="0" width="{w}" height="{h}" fill="#ffffff"/>"##,
            r##"<path fill="#000000" d="{path}"/></svg>"##
        ),
        w = size,
        h = size,
        path = path
    );
    format!(
        "data:image/svg+xml;base64,{}",
        base64_encode(svg.as_bytes())
    )
}

/// 用 WIC 解码 PNG / JPEG。只能在后台线程调用。
#[cfg(windows)]
fn decode_image(bytes: &[u8]) -> Option<QrImage> {
    decode_impl(bytes, None)
}

/// 解码并缩放到 `size × size`，返回 BGRA 字节。只能在后台线程调用。
#[cfg(windows)]
pub fn decode_scaled(bytes: &[u8], size: u32) -> Option<Vec<u8>> {
    decode_impl(bytes, Some(size)).map(|image| image.bgra)
}

#[cfg(windows)]
fn decode_impl(bytes: &[u8], size: Option<u32>) -> Option<QrImage> {
    use windows::Win32::Graphics::Imaging::{
        CLSID_WICImagingFactory, GUID_WICPixelFormat32bppBGRA, IWICBitmapScaler, IWICImagingFactory,
        WICBitmapDitherTypeNone, WICBitmapInterpolationModeFant, WICBitmapPaletteTypeCustom,
        WICDecodeMetadataCacheOnDemand,
    };
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED,
    };

    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let stream = factory.CreateStream().ok()?;
        stream.InitializeFromMemory(bytes).ok()?;
        let decoder = factory
            .CreateDecoderFromStream(
                &stream,
                std::ptr::null(),
                WICDecodeMetadataCacheOnDemand,
            )
            .ok()?;
        let frame = decoder.GetFrame(0).ok()?;
        let converter = factory.CreateFormatConverter().ok()?;
        // 需要缩放时先过一层缩放器，再转成 BGRA。
        match size {
            Some(size) => {
                let scaler: IWICBitmapScaler = factory.CreateBitmapScaler().ok()?;
                scaler
                    .Initialize(&frame, size, size, WICBitmapInterpolationModeFant)
                    .ok()?;
                converter
                    .Initialize(
                        &scaler,
                        &GUID_WICPixelFormat32bppBGRA,
                        WICBitmapDitherTypeNone,
                        None,
                        0.0,
                        WICBitmapPaletteTypeCustom,
                    )
                    .ok()?;
            }
            None => {
                converter
                    .Initialize(
                        &frame,
                        &GUID_WICPixelFormat32bppBGRA,
                        WICBitmapDitherTypeNone,
                        None,
                        0.0,
                        WICBitmapPaletteTypeCustom,
                    )
                    .ok()?;
            }
        }
        let mut width = 0u32;
        let mut height = 0u32;
        converter.GetSize(&mut width, &mut height).ok()?;
        if width == 0 || height == 0 {
            return None;
        }
        let stride = width * 4;
        let mut bgra = vec![0u8; (stride * height) as usize];
        converter
            .CopyPixels(std::ptr::null(), stride, &mut bgra)
            .ok()?;
        Some(QrImage {
            width,
            height,
            stride,
            bgra,
        })
    }
}

#[cfg(not(windows))]
fn decode_image(_bytes: &[u8]) -> Option<QrImage> {
    None
}

#[cfg(not(windows))]
pub fn decode_scaled(_bytes: &[u8], _size: u32) -> Option<Vec<u8>> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_round_trips() {
        let data = b"copper golem qr";
        let encoded = base64_encode(data);
        assert_eq!(base64_decode(&encoded).as_deref(), Some(&data[..]));
        assert_eq!(base64_decode("YQ==").as_deref(), Some(&b"a"[..]));
        assert_eq!(base64_decode("YWI=").as_deref(), Some(&b"ab"[..]));
    }

    #[test]
    fn parse_svg_reads_view_box_and_rects() {
        let svg = concat!(
            r##"<svg viewBox="0 0 21 21"><rect x="0" y="0" width="21" height="21" fill="#fff"/>"##,
            r##"<path fill="#000" d="M0 0h7v1H0V0M0 1h1v1H0V1"/></svg>"##
        );
        let parsed = parse_svg(svg).expect("svg");
        assert_eq!(parsed.width, 21);
        assert_eq!(parsed.height, 21);
        assert_eq!(parsed.rects, vec![[0, 0, 7, 1], [0, 1, 1, 1]]);
    }

    #[test]
    fn demo_data_url_parses_back() {
        let url = demo_data_url();
        let payload = parse_data_url(&url).expect("payload");
        let QrPayload::Svg(svg) = payload else {
            panic!("演示二维码应是 SVG");
        };
        assert_eq!(svg.width, 25);
        assert!(!svg.rects.is_empty());
    }

    #[test]
    fn parse_data_url_rejects_non_base64() {
        assert!(parse_data_url("https://example.invalid/a.png").is_none());
        assert!(parse_data_url("data:image/svg+xml,<svg/>").is_none());
    }
}
