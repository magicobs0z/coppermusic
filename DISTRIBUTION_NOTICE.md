# 组合产物许可与发布边界

## 原始权利声明

- 根 `LICENSE` 保留模板作者原有 MIT 版权与许可，未覆盖、未重新授权。
- `vendor/copper-module-abi` 是第一方真实源码快照，不是已发布的 MIT SDK。来源与逐文件 SHA-256 见 `vendor/copper-module-abi/PROVENANCE.json`。
- 上游 Cargo workspace 声明 `GPL-3.0`；上游 `LICENSE` 正文写 GNU GPL version 3 or later。这里保留这两项原始声明，不自行消除差异或推断额外授权。
- 原始上游许可全文随包放在 `licenses/copper-module-abi-LICENSE`，根 `LICENSE` 仍是原模板 MIT 许可。

## 本地产物

当前 DLL 链接上述 ABI 实现，组合包不能被描述为“纯 MIT”。`module.json.license = MIT` 记录原模板许可，尚不能完整表达组合 DLL 的分发义务。本地构建、安装和协议测试继续进行，但测试成功不代表已取得额外分发授权。

## 公开发布限制

维护者需先确认组合分发义务、Cargo SPDX 与许可正文差异、清单中的准确许可表达和对应源码提供方式。确认前，`module-package` 的公开 Release job 显式失败，不上传公开资产。不得只删除检查来掩盖该限制；本次未执行任何公开发布、push 或 tag。