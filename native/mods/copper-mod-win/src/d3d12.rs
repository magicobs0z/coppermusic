//! D3D12 探测。v1 不默认启用覆盖层：只识别设备并提示，避免与游戏命令队列竞争。

use windows::Win32::Graphics::Direct3D12::ID3D12Device;
use windows::Win32::Graphics::Dxgi::IDXGISwapChain;

/// 交换链 `GetDevice` 能取到 `ID3D12Device` 即为 DX12 设备。
pub fn detect(swapchain: &IDXGISwapChain) -> bool {
    unsafe { swapchain.GetDevice::<ID3D12Device>().is_ok() }
}
