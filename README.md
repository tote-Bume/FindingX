# Finding XS

红魔（nubia / ZTE）设备的帧感知调度模块。IFAS 引擎按帧节奏向厂商 `ifas` 内核模块投递事件；内核没有 SF 通道时由 `sf_compat` 接管。

## 目录

```
findingx/        Magisk / KernelSU 模块
  bin/fxd        Zig 守护进程（aarch64）
  bin/fx.sh      CLI：status / start / stop / log / param / recover
  bin/xtsd       Zig 线程调度（aarch64）
  bin/fx-agent   Zig 只读控制面（aarch64）
  bin/watchdog.sh
  config/findingx.conf、xts.conf
fxd-zig/         Zig 核心守护进程源码
build/           构建入口
archive/xt/      已归档的 XT 线
release/         发布资料
```

## 构建

```powershell
powershell -File build\build.ps1 -Version 0.0.7 -Code 700
```

前置：Zig 0.17.1、Python 3。

可选 WebUI 扩展单独构建：

```powershell
python build\pack_webui.py --version 0.0.1 --code 1
```

核心模块与 WebUI 扩展可分开安装。WebUI 扩展依赖已安装的核心模块，独立负责界面资源与 WebUI 后端，不参与 fxd/xtsd 的调度决策。

项目采用纯 Zig 运行时：`fxd-zig/`、`xts/` 与 `agent/` 直接生成 AArch64 ELF。

Finding XS 只管理 IFAS 帧事件和可选 XTS 线程调度。GPU 频率、SurfaceFlinger 属性、触摸加速与场景自动切换交给系统或用户配置的外部工具管理；模块不再写入这些子系统。

## 配置

`/data/adb/findingx/findingx.conf`：

| 键 | 说明 |
|---|---|
| `ENABLED` | 1 = 启动 fxd |
| `TARGET_FPS` | 帧事件节奏；0 = 按 `FPS_TIERS` 动态选择，非 0 = 固定 |
| `FPS_TIERS` | 动态档位列表，默认 `60,90,120,144,165,185` |
| `SAMPLE_MS` | 采样间隔 |
| `BUSY_HIGH` / `BUSY_LOW` | engage / release 负载阈值 |
| `RELEASE_CONFIRM` / `COOLDOWN_MS` | 释放确认拍数与冷却 |
| `IDENT` | 内核 buffer identifier |
| `TARGET_APPS` | 目标包名；空 = 全局 |
| `SCAN_MS` | 目标扫描间隔 |
| `LEVEL` / `APP_PROFILES` | IFAS 档位与按应用覆盖 |
| `ENABLE_GPU_POLICY` / `ENABLE_GPU_EVENTS` | IFAS 内核自带的 GPU 策略与帧事件通道 |
| `KERNEL_PROFILE` | auto / 6.6 / 6.12 / 6.18 |
| `SIDELOAD` | 1 = 开机尝试侧载 `bin/ifas.ko` |

## 调度范围

Finding XS 只管理 IFAS 帧事件和可选 XTS 线程调度。GPU 频率、SurfaceFlinger 属性、触摸加速与场景自动切换由系统及用户明确配置的外部工具管理；模块不再写入这些子系统。
## 内核适配

6.6 / 6.12 / 6.18 的 CPU/GPU/CONNECT ABI 由 IFAS 内核接口决定；模块只调用 IFAS 帧事件接口。

## 边界

- 不内置 `ifas.ko`。
- 控制面为配置与 CLI。

## 可选 WebUI

核心模块不内置 WebUI。需要管理界面的用户另刷 `FindingX-WebUI-*.zip`，
它只提供 `webui.sh` 和 `webroot/`，通过现有 `fx-agent`/状态协议读取状态，
配置写入仍由后端校验并通知 fxd 热加载。
