# 产物组成与发布边界

v3 的 `*.cglm` 仅含清单、校验表、前端 ESM 与样式、模板图标、许可和归属说明。本模板保留原有 MIT [LICENSE](LICENSE)，包内 Lucide/Feather 图标的 ISC/MIT 许可见 [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md)。Vue 使用宿主共享运行时，不放入归档。

历史 DLL/Helper 组合产物存在独立的 GPL 分发义务；v3 归档未编译或包含旧后端及其 ABI。此处仅说明 v3 归档的组成，不授权重新分发历史原生包。

本地及 CI 输出均为**未签名** ZIP 及 SHA-256。哈希校验能检测完整性，不能代替发布者签名或来源验证。CI 仅上传工作流构建产物；公开发布仍需仓库维护者授权，详见 [docs/发布流程.md](docs/发布流程.md)。
