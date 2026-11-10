# Finding XS

红魔（nubia / ZTE）设备的帧感知混合方案：4.1.00 起默认启用 IFAS 引擎（用户态守护进程按帧节奏向厂商 `ifas` 内核模块投递事件），搭配 SF 通道全内核强开与 6.6/6.12 用户态兼容层；调频不受温度限制，模块不再包含 WebUI。

## 目录结构

```
findingx/        Magisk / KernelSU 模块本体（打包进 zip 的部分）
  bin/fxd        Rust 守护进程（aarch64；由 build.ps1 构建生成，不入库）
  bin/fx.sh      CLI：status / start / stop / log / param / recover
  bin/watchdog.sh  软重启后自动拉起 fxd（每 15s）
  config/        findingx.conf（主配置）、sf.conf（SF 属性开关）
  docs/          内核模块反汇编验证报告
fxd/             Rust 源码
  src/main.rs    守护进程主体
  abi/fxabi.zig  Zig 写的 ioctl syscall 封装
  abi/fxabi.o    预编译对象（build.rs 链接）
  build.rs       链接 Zig 对象并注入 cfg(fx_zig_abi)
build/           构建入口
  build.ps1      一键构建：cargo build → 同步 → 打包
  pack.py        唯一的打包器（含全部守卫）
archive/xt/      已冻结的 XT 线（Zig 实现 + APK 工程 + 3.0.20 产物）
docs/            文章与发布资料
release/         酷安发布文案与配图
```

## 构建

```powershell
powershell -File build\build.ps1 -Version 2.2.21 -Code 10076
```

前置条件：

- Rust 工具链，已安装 `aarch64-linux-android` target
- `fxd/.cargo/config.toml` 里的 NDK linker 路径有效
- Python 3（只用于打包）

`build/pack.py` 会校验：README 不打包、不含内嵌 ko、不含 `thread_allocation`、配置默认值未被改回、`module.prop` 版本正确、`.sh/.conf` 不含厂商分支关键词。

## 内核模块适配

| 内核 | ko 参数 | CPU/GPU/CONNECT | SF 通道 |
|---|---|---|---|
| 6.6.x | 36 | `0x4028` 系列 + 40 B | 无 |
| 6.12.x | 37 | `0x4028` 系列 + 40 B | 无 |
| 6.18.x | 52 | `0x4028` 系列 + 40 B | `0x4040672d` + 64 B |

- 刷入时 `customize.sh` 读 `uname -r`，把 `KERNEL_PROFILE` 写入配置，并在安装输出里打印识别结果。
- `fxd` 启动时若 `KERNEL_PROFILE=auto` 则现场检测；SF 通道 4.1.00 起全内核强开。
- CPU/GPU/CONNECT 的 ABI 三代一致，不需要按内核切换代码路径。

## 配置要点

`/data/adb/findingx/findingx.conf`（升级不覆盖）：

| 键 | 说明 |
|---|---|
| `ENABLED` | 1 = 启动 IFAS 引擎（fxd）；0 = 只保留 SF 属性 |
| `TARGET_FPS` | 帧事件节奏基准；0 = 自动读刷新率 |
| `SAMPLE_MS` | 采样周期 |
| `BUSY_HIGH` / `BUSY_LOW` | 整机 CPU 占用门控（与 PerfDog 同口径） |
| `LEVEL` / `APP_PROFILES` | IFAS 性能档位（1 性能优先 … 4 明显节能）与按应用覆盖；FAS/sf_compat 档位自动 |
| `EAS_SYNC` | 1 = IFAS+EAS 联动（engage 提升 top-app uclamp/schedtune，默认开） |
| `GFRC_ENABLE` | 1 = 启动写 `vendor.gpp.frc.enable=1`（退出还原，默认关；与游戏空间开关可能冲突） |
| `GFRC_INTERP_RATE` | 插帧倍率（`gfrc.interp.rate`）；0 = 不写 |
| `AFFINITY_MODE` | 1 = engage 时提升游戏主线程/RenderThread 的 per-task `uclamp.min`（`sched_setattr`，不绑核；默认关） |
| （无） | SF 通道 4.1.00 起全内核强开，无开关 |
| `KERNEL_PROFILE` | auto / 6.6 / 6.12 / 6.18（刷入时写入） |
| `SIDELOAD` | 1 = 开机尝试 insmod 放在 `bin/ifas.ko` 的模块（默认 0） |

`sf.conf` 的 `debug.sf.*` 属性在 `post-fs-data` 阶段写入，改完需重启生效。
4.1.06 起默认「除图层缓存外全部开启」：`SF_LAYER_CACHING` 会让部分机器的屏幕闪一下，唯一保持 `0`。

## 已知限制

1. **SF 通道未经真机验证**：64 字节包字段是反汇编推断的；4.1.00 起 SF 全内核强开，旧内核失败后自动降级到 `sf_compat`。
2. **模块不内置 ko**：需要侧载时按内核版本自行放入 `bin/ifas.ko`；`insmod -f` 在强制签名内核上会失败甚至拖死系统，默认不尝试。
3. **温控已移除（4.1.00）**：温度只做显示，不参与升降档，不再提供 `TEMP_*` 配置。
4. **无 WebUI（4.1.00 起）**：控制面为 `findingx.conf` 与 `bin/fx.sh`，不再打包 webroot/webui.sh。

## 分支与归档

- `Xs`：当前开发线（4.1.x），唯一的活跃分支。
- `fx`：冻结基线（FindingX 2.2.25），只读参考，不再更新。
- `archive/xt`：XT 线（Zig 实现 + APK 工程）冻结归档，不参与当前构建。
- `docs/FAS-FUSION-PLAN.md`：4.0 之前的融合规划，已标注归档；以源码与
  `findingx/docs/IFAS-KO-VERIFICATION.md` 为准。

## 版本

- XS 线：`4.1.x / 4010x`（4.1.00 起：无 WebUI、IFAS 默认、调频不受温度限制）
- X 线（历史）：`2.2.x / 1006x`
- XT 线（冻结）：`3.0.20 / 10076`，产物在 `archive/xt/`
