# AGENTS.md

## 项目与命名

- 本仓库是附加模块模板，不定义铜内核行为。内核契约以 Launcher 实际源码和 [hostSdkV1.ts](src/sdk/hostSdkV1.ts) 对照为准；不得臆造能力、伪造业务结果或隐藏真实错误。
- 文件名写用途，不使用步骤编号。新增重要功能更新 [开发指南](docs/开发指南.md)、[模块契约](docs/模块契约.md) 或 [发布流程](docs/发布流程.md) 对应章节，真实记录实现、验证与限制。

## 同窗口前端

- 清单固定为同窗口 v3：`schema_version: "3"`、`api_version: 1`（索引）、`frontend.sdk_version: 1`（宿主 SDK）。不得声明 `backend`、`runtime`；不引入 Rust DLL、Helper 或 Node 运行时。Node 24 仅用于开发。
- 在 [src/register.ts](src/register.ts) 具名导出同步 `activate(host)`。通过 SDK 注册 UI、语言包与事件，登记所有清理函数；不可导入宿主私有文件、直接调用 Tauri、依赖全局运行时桥或自行注册宿主路由。
- `getCapability(name, version)` 返回空表示不可用；界面明确显示此状态。把持久状态写入 SDK 模块专属存储，禁止使用宿主内部数据库、全局共享存储或未授权原生文件接口。写入失败不得覆盖本地已保存状态或丢弃用户草稿。
- 使用 `var(--copper-*)` 令牌、微色阶与阴影；禁止在生产模块硬编码颜色和全局改写宿主样式。图标只用 `@lucide/vue`，禁用 emoji。页面操作经 `host.ui.titlebarTarget` Teleport；长列表按需渲染。
- 可见文案走 SDK i18n。简体中文与英语语言包使用扁平键且键集一致；清单 `i18n_namespace` 采用单段命名，宿主自动挂载前缀。

## 权限与交付

- 权限最小化；模板 `permissions: []`。新增权限必须按实际能力需要，并在 README 与 CHANGELOG 说明。SDK 不是 OS 沙箱；不要把权限描述成对同窗口第三方 JS 的安全隔离。
- `npm ci`、`npm run schema:check`、`npm run build`、`npm test`、本地打包与校验均必须验证。测试不得以假组件替代生产包或放宽真正断言；独立预览只验证 UI，不等于真实联调。
- 维护者未批准不得改模块版本、打标签、提交或公开发布。更新第三方依赖时检查随包许可，保留要求的完整声明。
