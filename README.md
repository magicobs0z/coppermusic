# 铜傀儡播放器

铜傀儡 Launcher 的音乐附加模块：启动器内浏览、搜索与播放多个平台的音乐，游戏内浮层遥控。模块由 **Vue 同窗口前端** 与 **随包分发的 Rust 原生后端** 组成；两者通过宿主 `moduleBackend` 与后端自身的本机 WebSocket/HTTP 服务通信。

当前状态：**后端与游戏内模组后端已完成**，Vue 前端与模组 UI 尚未实现（见 [docs/验收-后端.md](docs/验收-后端.md)）。

## 架构

- 原生后端位于 [native/backend](native/backend)，Cargo workspace 分层为 `player-domain` / `player-store` / `player-cache` / `player-source` / `player-audio` / `player-playback` / `player-application` / `player-rpc` / `player-backend`。
- 游戏内模组后端位于 [native/mods](native/mods)：`copper-mod-core`（共享内存通道/状态/命令）、`copper-mod-render`（DrawList 与 HLSL/GLSL 着色器）、`copper-mod-win`（D3D11 钩子）、`copper-mod-android`（GLES/EGL）。
- 五平台目录：网易云（wy）、QQ（tx）、酷狗（kg）、酷我（kw）、咪咕（mg）。wy/tx/kg 支持扫码登录与播放；kw/mg 仅目录与歌词。
- 详细设计见 [docs/设计-铜傀儡播放器.md](docs/设计-铜傀儡播放器.md)、[docs/设计-后端架构.md](docs/设计-后端架构.md) 与 [docs/设计-游戏内模组.md](docs/设计-游戏内模组.md)。

## 构建与测试

前端（下一阶段）：

```sh
npm ci
npm run schema:check
npm run build
npm test
```

原生后端：

```sh
cd native/backend
cargo test -p player-domain -p player-store -p player-cache -p player-source \
  -p player-audio -p player-playback -p player-application -p player-rpc \
  -p player-backend -p copper-native-module-protocol
cargo build --release
```

vendored `lx-*` crate 自带的 live 测试会访问真实平台接口，网络抖动时可能失败，不属于模块自身验证范围。

Windows x64 发布包需要 `x86_64-pc-windows-msvc` 目标产物：

```sh
cd native/backend
cargo build --release --target x86_64-pc-windows-msvc
cd ../..
COPPER_BACKEND_EXE=native/backend/target/x86_64-pc-windows-msvc/release/copper-player-backend.exe \
  npm run package:native -- --out dist-package
```

后端如何注册方法、事件、错误码与懒启动契约，见 [验收文档](docs/验收-后端.md)。

## 清单与权限

[module.json](module.json) 使用 `schema_version: "4"`，声明一个 Windows x64 原生后端入口与 60 个后端方法；`permissions` 为 `[]`。扫码 cookie 由后端用 Windows DPAPI 加密存放在模块数据目录，不使用宿主凭据库。`backend.capabilities` 暂为 `[]`：游戏内注入需要宿主先扩展 `game:inject` 授权，未扩展前后端返回 `HOST_UNSUPPORTED`。

本模块以 [GPL-3.0-or-later](LICENSE) 分发；洛雪音乐 AM（Apache-2.0）、DangoMusic（GPL-3.0）等第三方声明见 [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md)；未签名与公开发布边界见 [DISTRIBUTION_NOTICE.md](DISTRIBUTION_NOTICE.md)。
