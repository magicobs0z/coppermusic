# 产物组成与发布边界

本模块为 v4 原生后端模块。`*.cglm` 归档包含：清单、校验表、前端 ESM 与样式、模板图标、`backend/` 下的 Windows x64 后端可执行文件、`LICENSE` 与 `THIRD_PARTY_NOTICES.md`。Vue 使用宿主共享运行时，不放入归档。

本模块以 GPL-3.0-or-later 分发（见 [LICENSE](LICENSE)），因此分发包含后端的归档时必须同时提供完整对应源码。洛雪音乐 AM（Apache-2.0）与 DangoMusic（GPL-3.0）的来源与许可声明见 [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md)。

后端可执行文件由 `x86_64-pc-windows-msvc` 构建，打包脚本会校验 PE 头。Linux/Android 产物不在当前清单内；Android 在宿主支持原生后端前不声明，避免安装即失败。

本地及 CI 输出均为**未签名** ZIP 及 SHA-256。哈希校验能检测完整性，不能代替发布者签名或来源验证。公开发布仍需仓库维护者授权，详见 [docs/发布流程.md](docs/发布流程.md)。
