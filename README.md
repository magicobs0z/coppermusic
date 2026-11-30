# 铜傀儡同窗口附加模块模板

本仓库是铜傀儡 Launcher 的独立 Vue 附加模块模板。自带 **示例工具 / Demo Tools**：从启动器读取实际的实例列表，在模块专属存储中新增、编辑和删除配置笔记。支持简体中文、英语和宿主主题。成品不需要 DLL、Helper、Node 或模块后端；Node 24 与 npm 仅用于开发和打包。

## 本地开发与打包

```sh
npm ci
npm run schema:check
npm run build
npm test
npm run package -- --platform windows-x86_64
npm run check:release -- --dir dist-package
npm run submit
```

- `npm run dev`：在 `http://127.0.0.1:1520` 独立预览页面与主题，没有真实启动器服务或存储；页面会明确显示能力不可用。不是实际 addon 联调入口。
- **真实联调**：从宿主根目录运行 `CopperCore/dev.cmd` 前设置 `COPPER_DEV_MODULE` 为本仓库绝对路径；确保宿主与模块都安装了前端依赖。宿主 Vite 从本仓库的 [src/register.ts](src/register.ts) 加载，可热更新其 Vue、CSS 和语言包。详见 [开发指南](docs/开发指南.md)。
- **正式界面**：`npm run build` 输出 [module.json](module.json) 声明的 `frontend/dist`，打包成 `dist-package/*.cglm` 及同名 `.sha256`。本地安装时选择 `.cglm`，仅在可信来源允许未签名包；不打开 Vite 也能运行。最低启动器版本标记为 0.0.6；**仅有版本号不足以兼容**，较早缺少 schema 3 / SDK v1 的 0.0.6 构建仍不能安装或加载本模块。

## 原生后端样例（可选）

默认模块、CI 和提交索引流程仍使用 v3。Windows x64 的 v4 联调样例单独构建：参见 [构建步骤](docs/发布流程.md#v4-本地联调包) 和 [SDK 契约](docs/模块契约.md#原生后端-sdk)。它通过宿主私有管道调用包内 Rust 后端，演示回显、模块私有笔记、超时、取消和退出。未增加宿主能力授权；原生代码仍以当前用户权限执行，只导入并启用可信来源。

## 清单与权限

[module.json](module.json) 的 `schema_version: "3"` 选择同窗口装载格式，`api_version: 1` 是索引兼容门槛，`frontend.sdk_version: 1` 选择前端 SDK。不得声明 `backend` 或 `runtime`。唯一导出入口为具名 `activate(host)`；源码类型见 [hostSdkV1.ts](src/sdk/hostSdkV1.ts)。

示例声明 `permissions: []`，使用 [SDK](docs/模块契约.md) 只读实例服务与模块隔离存储。笔记不会外传；不直接访问文件、启动进程、发网络请求或调用 Tauri。模块与宿主在同一窗口运行；SDK 的能力约束不等于浏览器安全沙箱，只安装信任的作者代码。当前 manifest 只声明已支持的 `windows-x86_64`，不要因产物无原生代码就擅自承诺更多平台。

模板代码为 [MIT](LICENSE)；图标等第三方声明见 [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md)；未签名与公开发布边界见 [DISTRIBUTION_NOTICE.md](DISTRIBUTION_NOTICE.md) 和 [发布流程](docs/发布流程.md)。
