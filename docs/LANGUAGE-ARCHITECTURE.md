# FindingX 双语言架构

## Zig

Zig 是设备端唯一的原生运行时：

- `fxd-zig`：IFAS 核心守护进程
- `xts`：线程调度守护进程
- `agent`：状态与控制面

这些程序直接生成 AArch64 ELF，并由模块启动脚本运行。

## TypeScript

TypeScript 是 WebUI 的目标源码语言，负责类型化 backend bridge、策略表单和状态模型。编译产物放入 `findingx/webroot/`，逐步替换现有单文件 `ui.js`。

当前已验证的 TypeScript 源码位于 `typescript/findingx-webui/src/`，使用项目工具链编译到 `typescript/findingx-webui/dist/`。

## 边界

- TypeScript 不自行拼接未转义的 shell 参数。
- Zig 只消费经过格式校验的配置和 Scene override 文件。
- Android 设备端不引入 Haskell 或其他额外运行时。
