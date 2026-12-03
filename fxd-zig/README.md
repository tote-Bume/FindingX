# fxd-zig

FindingX 核心守护进程的纯 Zig 实现。它与 `xts/`、`agent/` 一起直接生成生产 ELF。

## Build

需要仓库内 Zig 0.17.1：

```powershell
..\.tmp\tools\zig\zig.exe build -Dtarget=aarch64-linux-musl -Drelease=true
```

在宿主机运行 IFAS ABI 布局测试：

```powershell
..\.tmp\tools\zig\zig.exe build test -Drelease=true
```

产物：`zig-out/bin/fxd-zig`。

## Migration stages

1. ABI 包布局与 ioctl 命令常量独立化，编译期断言/单测保护。
2. 配置解析、JSON state、日志和文件操作拆成可单测模块。
3. CPU/GPU/温度采样及 engage/release 与既有发布行为做同输入差分测试。
4. 在设备上验证 SIGTERM/SIGUSR1、IFAS 注册/释放、状态字段和资源占用。
5. 通过设备验证后继续拆分采样、调度和热管理模块。
