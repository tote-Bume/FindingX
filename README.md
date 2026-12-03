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
  bin/sf-cpuset.sh
  post-fs-data.sh
  config/findingx.conf、sf.conf、xts.conf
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
| `ENABLE_GPU_POLICY` / `ENABLE_GPU_EVENTS` | GPU 策略与事件 |
| `IDENT` | 内核 buffer identifier |
| `TARGET_APPS` | 目标包名；空 = 全局 |
| `SCAN_MS` | 目标扫描间隔 |
| `LEVEL` / `APP_PROFILES` | IFAS 档位与按应用覆盖 |
| `SF_COMPAT` | 0 关 / 1 强制 / auto |
| `SF_JANK_RATIO_L0-2` / `SF_MATCH_COUNT` | sf_compat 阈值与窗口 |
| `KERNEL_PROFILE` | auto / 6.6 / 6.12 / 6.18 |
| `SIDELOAD` | 1 = 开机尝试侧载 `bin/ifas.ko` |

## Scene 联动

Scene（包名 `com.omarea.vtools`）可通过 Root 自定义命令调用模块内的 `bin/scene_bridge.sh`，让 Scene 的性能模式覆盖 FindingX 配置。覆盖文件为 `/data/adb/findingx/scene.override.conf`，由 `fxd` 热重载读取；删除覆盖即可恢复主配置。

示例：

```sh
/data/adb/modules/findingx/bin/scene_bridge.sh set PROFILE gaming
/data/adb/modules/findingx/bin/scene_bridge.sh set TARGET_FPS 120
/data/adb/modules/findingx/bin/scene_bridge.sh set LEVEL 4
/data/adb/modules/findingx/bin/scene_bridge.sh clear
```

Scene 自定义动作应在进入游戏/性能模式时调用 `set`，退出时调用 `clear`。脚本只接受白名单配置键和值，不执行任意命令。

## GPU 波动守护

`gpuguard` 在频率引擎 engage 期间监视 GPU 负载波动（滑动窗口变异系数）与"高负载但频率未跟上"的背离，触发时临时写 kgsl devfreq 的 min/max_clock（托底下限或压低上限），退出/切后台/超时自动还原原值（gpuguard.bak）。与 IFAS GPU ioctl 通道完全解耦。

| 键 | 默认 | 说明 |
|---|---|---|
| `GPU_GUARD` | 1 | 总开关，0 = 完全旁路 |
| `GPU_CV_THRESHOLD` | 35 | 波动率判定阈值（%） |
| `GPU_BUSY_HIGH` | 70 | 背离判定的高负载线（%） |
| `GPU_BOOST_MIN_PCT` | 60 | 托底时 min_clock 取峰值频率的百分比 |
| `GPU_DAMP_MAX_PCT` | 85 | 抑抖时 max_clock 取峰值频率的百分比 |
| `GPU_HOLD_MS` | 30000 | 单次锁频最长持续时间 |
| `GPU_CONFIRM` | 8 | 背离确认采样数 |

状态页 GPU 卡实时显示当前频率、频率区间、负载波动率与干预状态。
## SF 属性引擎

`post-fs-data.sh` 在 SurfaceFlinger 启动前写 `debug.sf.*`，开机生效；配置 `/data/adb/findingx/sf.conf`：

| 键 | 默认 |
|---|---|
| `ENABLED` | 1 |
| `SF_GL_BACKPRESSURE` | 1 |
| `SF_PREDICTIVE_BACKPRESSURE` | 1 |
| `SF_LAYER_CACHING` | 0 |
| `SF_FRAME_RATE_OVERRIDE` | 1 |
| `SF_FRAME_RATE_MULTIPLE_THRESHOLD` | 0 |
| `SF_IDLE_TIMER_MS` | 0 |
| `SF_LATCH_UNSIGNALED` | 0 |
| `SF_BOOST_CPUSET` | 1 |
| `SF_CPUSET_GROUP` | top-app |

`SF_LAYER_CACHING`/`SF_LATCH_UNSIGNALED` 保持 0（撕裂风险）；`SF_IDLE_TIMER_MS=0` 避免静止/挂机界面掉帧；`SF_FRAME_RATE_MULTIPLE_THRESHOLD=0` 不写该属性，避免 0.9 阈值把游戏钉在高刷上造成帧率震荡。cpuset 由 `bin/sf-cpuset.sh` 在开机后 60 秒内校正。
## 内核适配

6.6 / 6.12 / 6.18 的 CPU/GPU/CONNECT ABI 一致；6.18 额外有 SF 通道。旧内核 SF 调用失败后由 `sf_compat` 接管。

## 边界

- SF 64 字节包字段由反汇编推断，未真机验证。
- 不内置 `ifas.ko`。
- 控制面为配置与 CLI。

## 可选 WebUI

核心模块不内置 WebUI。需要管理界面的用户另刷 `FindingX-WebUI-*.zip`，
它只提供 `webui.sh` 和 `webroot/`，通过现有 `fx-agent`/状态协议读取状态，
配置写入仍由后端校验并通知 fxd 热加载。
