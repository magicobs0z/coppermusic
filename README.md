# cgl-modles 附加模块模板

铜傀儡独立附加模块模板。真实仓库为 `https://github.com/copper-lamp/cgl-modles.git`。示例 `copper-lamp.demo-tools` 的 namespace 为 `demo-tools`，不需要同级 CopperCore 源码即可构建。

## 需求

- Node.js 24、npm、Rust stable；当前承诺平台仅 `windows-x86_64`。
- 宿主需包含本次本地修复源码中的外部模块前端桥及 Helper 插件加载器。`launcher.min = 0.0.3` 与当前内核 crate/Tauri 版本一致，并经本轮 ABI/桥贯通验证；这不是对旧已发布 0.0.3 安装包含有未发布新桥的保证。未修改模块自身版本或内核版本。
- 示例演示概览、笔记 CRUD、探活、意图、模块活动与下载事件。浏览器预览没有后端，调用失败会如实显示，不伪造数据。

## 构建与安装

```sh
npm ci
npm run build:frontend
npm run build:backend
cargo test --manifest-path src-tauri/Cargo.toml
npm test
npm run schema:check
npm run package -- --platform windows-x86_64 --backend src-tauri/target/release/copper_module_demo.dll
```

`npm run dev` 仅是浏览器预览，端口 1520，不是启动器运行验证。Windows 本机联合工作区验证必须先按主仓库环境检查脚本加载 MSVC/OpenSSL/TEMP 配置；普通独立 clone 只需正常 Rust 工具链，ABI 本身不依赖 OpenSSL。

产物位于 `dist-package/<id>-<version>-windows-x86_64.cglm` 与同名 `.sha256`。`.cglm` 是 ZIP，包含 `module.json`、逐文件 `manifest.sha256`、`backend/*.dll`、`frontend/register.js` 及其 chunks/styles、图标和许可 notices。

在包含此次宿主修复的启动器中，从设置 → 模块导入本地 `.cglm`，或从已审批收录条目安装；安装后重启加载。无热加载承诺。实际 GUI 尚需人工启动验证；自动协议/Helper 验证不能冒充 GUI 点击已通过。`npm run import:dev` 是开发目录同步，不是正式签名/审核安装入口。

## 架构

- 后端保持 Helper cdylib，不切换 Node。`src-tauri/Cargo.toml` 只引用本仓库 `vendor/copper-module-abi`。
- ABI 是第一方真实源码快照，来源 commit、工作区状态及源/副本逐文件 SHA-256 见 `vendor/copper-module-abi/PROVENANCE.json`。未伪造公开 SDK 包名、下载地址或发布版本。
- `frontend/src/host.ts` 在 `register.js` 导入期间捕获 `window.__COPPER_HOST__`；宿主清理全局后 lazy 页面仍保留本模块身份。缺桥直接失败，不建立私有假注册表。
- `registerModule({nav,routes})` 由宿主绑定 id。命令经捕获桥 `invoke` → 宿主 `module_invoke` → Helper，`api.ts` 拆插件 `ok/data/error` 信封。
- `registerI18n` 提交按 locale 分组的扁平语言包；namespace 由宿主 descriptor 绑定。`t` 接收扁平键，`locale/onLocaleChange` 保持宿主语言一致。
- `listen` 只可订阅宿主依据真实 manifest 声明允许的事件。事件从 `.` 转为 `-`，不是假设的 `module:<id>:` 前缀。
- Vue/vue-router 由宿主 import map 提供；不导入 CopperCore 私有源码或裸 Tauri API。样式消费 `--copper-*`，使用微色阶与阴影，不新增装饰描边。

## 权限与安全

示例申请 `intents:request`，理由是演示 `expose.version` 意图请求；没有新增 account/network/process 权限。`events.subscribe/publish` 声明分别限制事件方向，并经宿主转换为内部事件能力，不能给九项公开权限枚举添加不存在的 `events` 值。

Helper 是独立进程，但不是操作系统沙箱。宿主能力 RPC 会执法；插件自行调用 Rust 文件/进程 API 不会自动受该 RPC 限制。只安装信任的代码，不能把权限声明宣传成完整 OS 隔离。

## 备注与发布限制

原模板骨架为 MIT，根 LICENSE 和原版权未覆盖。所含第一方 ABI 的 Cargo 声明是 GPL-3.0，原 LICENSE 文本为 GPLv3-or-later，均保留。组合 DLL **不是纯 MIT**；清单 MIT 目前只记录原模板来源，不能完整表达组合分发义务。确认组合许可、清单表达与源码提供方式前，公开 Release job 显式阻断。详见 `DISTRIBUTION_NOTICE.md` 和 `THIRD_PARTY_NOTICES.md`。本地构建/安装协议验证可继续，未执行发布、push、tag 或版本变更。

文档入口：`docs/开发指南.md`、`docs/模块契约.md`、`docs/发布流程.md`；主仓库 `docs/cgl-models.md` 顶部现状说明优先于历史设计。