# ifas.ko 静态验证报告（Finding X 前置）

**对象**：`D:\xiazai\ifas.ko`（1,232,872 字节，SHA256 `AC3C2271…078`，与 XM-2 会话附件同一文件）
**工具**：NDK 29 `llvm-objdump / llvm-nm / llvm-readelf`，自写 relocation 标注脚本（`annotate.py`/`summarize.py`，scratch 目录）
**目的**：反汇编核实由 deepseek-v4.1-flash 产出的 IFAS/SF 逻辑，逐项判定对错，作为 Finding X 的设计依据。

---

## 1. ELF 基本事实

| 项 | 值 |
|---|---|
| 架构 | elf64-littleaarch64，可重定位模块（.ko） |
| vermagic | `6.12.23-maybe-dirty-4k SMP preempt mod_unload modversions aarch64` |
| 模块名 | `ifas`（description `zte ifas`，author ZTE Inc.，GPL） |
| 依赖 | `ifas_inner` |
| modinfo 参数 | **37 个**（`ifas_enable` … `gpu_max_pwrlevel_ceiling`） |
| 特殊参数 | **无 `enable_sf_policy`** → SF 通道在本 ko 不存在 |

37 参数与 FASS `ko-detect.sh` 的 `ifas-37p` 分类一致。

## 2. ioctl 通道（device_ioctl @ 0xde0）

```
copy_from_user(sp, arg, 0x28)          // 包大小 40 字节，确认
0x4028671e  → perfmgr_notify_qudeq_gpu(w0=tid, w1=startend, x2=identifier)
0x4028670f  → perfmgr_notify_connect(w0=tid, w2=api, x1=identifier)
0x40286701  → perfmgr_notify_qudeq(w0=tid, x1=identifier)
其它命令     → _printk("unhandled push type") + return -1
```

- 三个命令字与 deepseek 产出的 `CMD_CPU/CMD_GPU/CMD_CONNECT` **完全一致** ✔
- **SF 命令 `0x4040672d` 不存在**：发过去落入 unknown 分支返回 -1。deepseek 后期把 `ENABLE_SF` 默认改 0、加“连续失败 3 次自动关”，处置正确 ✔
- **CPU 路径前置判断**（0xf0c–0xf14）：`[pkg+0x4]`（startend）非 0 → 直接返回 0，**静默无操作**。deepseek 的 `push_cpu` 显式置 0 并写注释，正确 ✔

## 3. 通道门控（核对 deepseek 的关键论断）

| 通道 | 门控（反汇编证据） | deepseek 的说法 | 判定 |
|---|---|---|---|
| CPU qudeq | `ifas_enable`（0x978/0x980 → .bss+0） | 只受 ifas_enable 控制 | ✔ |
| GPU qudeq | `ifas_enable`（0xad8）**且 `enable_gpu_policy`（0xae8，LDST 于 0xaf0）** | **“本构建未发现代码读取它，GPU 通道实际只受 ifas_enable 控制”** | ✘ **错误** |
| connect | 无 ifas 门控，直接 kmalloc+queue_work | — | — |

**这是最重要的纠错点**：`perfmgr_notify_qudeq_gpu` 在 0xae8 处 `adrp/ldr enable_gpu_policy`，为 0 即返回。设备实测参数备份（`params(1).bak`）里 `enable_gpu_policy=0`——**deepseek 版本的所有 `push_gpu()` 从一开始就是无操作，GPU 通道从未生效过**。FASS 的 `ifas-params.sh` 甚至把这个参数标注为“无读取点”，属于对反汇编的误读。

## 4. connect 的 api 语义（第二处关键纠错）

`perfmgr_notify_connect(pid, api, identifier)` → 工作队列 → `perfmgr_notify_connect_cb`：

```
0x154: cbz w2, 0x26c        // api == 0 → 断开路径
0x158…: api != 0            // 查重后 kmalloc 0xdc0，加入 connected_buffer_list
0x26c…: api == 0            // 按 identifier 找到条目 → 摘链 → kfree
        随后清点列表 → do_maxfreq_release（必然调用，0x350 或空表 0x3d4）
        若列表 ≥ 25 项 → ifas_enable 置 0 → 清空整表 → 恢复 1（防泄漏保护）
```

- **api=0 是断开**：摘除 buffer 并**必然触发 `do_maxfreq_release`**（释放已抬升的频率限制）。
- deepseek 的 ifasd 在切前台时调用 `do_connect(pid, 0, ident)`，注释写“建立连接”——**语义标反**。实际效果是“每次切前台 = 断开 + 全量释放”。
- 之所以功能上没坏：CPU/GPU 的 qudeq 回调在 identifier 未命中列表时会**自动补连接**（0x540 / 0x784：`perfmgr_notify_connect(pid, ident, api=1)`）。真正的连接是内核自己补的，不是 do_connect 建的。
- 副作用：频繁 connect(0) 会反复触发 do_maxfreq_release 与 25 项防泄漏路径，扰动调度。

## 5. startend 的真实语义（第三处纠错）

`perfmgr_notify_qudeq_gpu_cb`（0x6d4）找到 identifier 对应 buffer 后：

```
0x73c: cbz w21, 0x74c        // startend != 0 → ktime_get 存 [buffer+0x58]（帧开始时间戳），不跑策略
0x74c: startend == 0         → ktime_get 存 [buffer+0x60]（帧结束时间戳）
                               → perfmgr_do_policy_gpu(buffer)
```

`perfmgr_do_policy_gpu` 用 (结束-开始) 作为帧时长，对照目标帧周期（`frame_time()`: 30→33333µs, 60→16666, 90→11111, 120→8333），结合 `gpu_frame_match_count[_gate]`、`gpu_loading_*`、`gpu_step*scaling` 决定 step_up/step_down。

- **正确用法是成对发送 (startend=1, startend=0)，间隔≈真实帧周期。**
- deepseek 的 ifasd 在 boost 发 `push_gpu(pid, 1)`、release 发 `push_gpu(pid, 0)`：release 时结束-开始 = 数秒 → 内核看到“超长帧”→ 按 jank 处理 → **释放路径反而把频率往上推**，方向与意图相反。

## 6. CPU 通道的帧感知方式

`perfmgr_do_policy_cpu`（0x10f8）不接收外部帧时长：`device_ioctl` 的 CPU 分支只取 `w0=tid, x1=identifier`。策略内部：

- 帧周期取自参数 `fixed_target_fps`（.data+0xc，≤29 时钳到 60），经 `frame_time()` 换算成 µs 参与步进/释放判定；
- 负载是真实测量：`update_cpu_loading_locked` → `get_cpu_idle_time`，按 cluster 维护，门控为 `cpu_loading_high/low`；
- 每收到一个 qudeq 事件评估一次，事件流停止即停止评估；
- `queue_delayed_work_on(msecs_to_jiffies(…))` 安排 `do_maxfreq_release_work`（0x2044）自动降频，延迟由 `delay_num_frame`（.data+0x30，<120 时钳到 120；设备默认 300 ≈ 5s@60fps）折算——事件停发后内核有超时兜底。

推论：

- 事件按帧节奏发送 = 让策略以帧率频率评估，与内核语义一致 ✔
- **`REFRESH_MS=800/1000` 的“续期”没有任何内核语义支撑**：它把策略评估频率降到 1.25Hz，并与 `delay_num_frame` 的自动释放计时相互错位——续期期间内核既得不到帧率级评估，也拿不到“仍在渲染”的真实信号。
- 用户态不必高频“释放”：停止喂事件，内核超时自己降频。

## 7. 其余核对（正确的部分）

- 包结构 40 字节、identifier@+0x20：`__arch_copy_from_user(…, 0x28)` ✔（ifasctl.c 的 ABI 断言一致）
- `frame_time()` 帧周期表（30/60/90/120/缺省 1e6/fps）✔
- CPU loading 门控参数 `cpu_loading_high/low/enable` 确在 `do_cpu_maxfreq_step_up/down` 与 `update_cpu_loading_locked` 中读取；设备默认 100/0/1 等于把门控放在极端值（厂商选择）✔ deepseek 的 profile 分析成立
- `ifas_enable` 是 CPU/GPU 共同总闸 ✔
- SF 侧（`debug.sf.*` 属性）与 ko 无关，属标准 Android 知识，无需反汇编修正

## 8. 修正清单 → Finding X 设计决定

| # | deepseek 产出的问题 | Finding X 的做法 |
|---|---|---|
| 1 | 声称 `enable_gpu_policy` 无读取点 | 守护启动时写 `enable_gpu_policy=1`（备份原值，退出还原）；GPU 通道才真正可用 |
| 2 | `do_connect(pid, 0, …)` 当“连接”用 | engage 时 connect(tid, api=1) 显式登记 buffer；disengage 时 connect(tid, api=0) 触发内核 `do_maxfreq_release` 即时释放 |
| 3 | GPU boost 发 1 / release 发 0（帧语义反转） | GPU 事件按真实帧节奏成对发 (1, 0)，间隔 = 帧预算；busy 门控只决定发不发 |
| 4 | REFRESH_MS 800/1000 续期（制造假 jank） | 去掉续期：升频期间持续 16ms 节奏发事件；停止即交给内核 `delay_num_frame` 超时释放 |
| 5 | push_sf/ENABLE_SF 死通道 | 整个删除，不保留开关 |
| 6 | 温控/BOOST_MAX_MS 用户态棘轮 | 保留（多 zone 最大值 + 迟滞是实测有效的），但释放动作不再依赖 connect(0) |
| 7 | SF 引擎 | 照搬 sf-smooth 的属性集（post-fs-data 写入、重启生效），默认值沿用其 1.0.3 |

## 9. 可行性结论

**可实现。** 依据：
- CPU 通道链路完整且已被实测验证（XM-2 真机日志：ceiling 生效、busy 采样正常）；
- GPU 通道在补上 `enable_gpu_policy=1` 后具备完整内核支持（门控、帧配对、step_up/down、release work 全部存在）；
- SF 通道确认不存在，删除后无损失；
- 所有修正点都有反汇编地址级证据（见上），不存在“猜测的语义”。

残余风险（写进模块 README）：
- `enable_gpu_policy=1` 是全局开关，厂商 HAL 若也在发 GPU 事件，两边事件流会互相干扰——Finding X 只在“前台无 HAL 竞争”假设下运行，日志里有竞争计数；
- 25 项防泄漏路径触发时会瞬断 ifas_enable，守护需容忍并恢复；
- 帧配对节奏若与真实渲染脱节（我们仍是用户态合成事件，不是 hook libgui），GPU 策略看到的是合成帧时长——与 fas-rs 的差异和 FASS 一致，属已知边界。


---

## 附录：三代 ifas.ko 对照（2026-11 新增）

| 文件 | vermagic | 参数数 | depends | ioctl 命令 | 包结构 | SF 通道 |
|---|---|---|---|---|---|---|
| `ifas-10.ko` | 6.6.30-android15-8 | 36 | `ifas_inner` | `0x40286701` / `1e` / `0f` | 40 B | 无 |
| `ifas-11.ko` | 6.12.23 | 37 | `ifas_inner` | `0x40286701` / `1e` / `0f` | 40 B | 无 |
| `ifas-12.ko` | 6.18.21-android17-5 | 52 | `clk-qcom` | 同上 + **`0x4040672d`** | 40 B / **SF 64 B** | **有** |

关键结论：

- 三代 ko 的 **CPU / GPU / CONNECT 命令字与 40 字节包结构完全一致**（tid@0x00、startend@0x04、identifier@0x20），现有投递逻辑跨内核无需改动。
- 只有 6.18 新增 SF 策略：`perfmgr_do_policy_sf`、`sf_l0/l1/l2_handler`、`sf_calculate_frequency_by_ttd`、`sf_enhanced_freq_by_frame_drop_window`、`sf_apply_boost`、`do_sf_maxfreq_release_work`，对应参数 `enable_sf_policy`、`sf_stepup/down_scaling`、`sf_base_freq_l0-2`、`sf_jank_ratio_l0-2`、`sf_k_factor`、`sf_golden_ns`、`sf_frame_match_count(_gate)`、`ifas_detect_sf_bottleneck`。
- 6.18 的 SF 包为 64 字节，字段布局由反汇编推断：`0x00 u32` / `0x04 u32` / `0x20 u64` / `0x28 u64` / `0x30 u64` / `0x38 u64`。**尚未真机验证；4.1.00 起 SF 全内核强开（无开关），旧内核失败后由 `sf_compat` 接管。**
- `perfmgr_notify_qudeq` 在 6.18 中不再作为导出符号出现，但 CPU 分支仍按 40 字节包处理，行为未变。

策略识别：`customize.sh` 在刷入时读 `uname -r` 写入 `KERNEL_PROFILE`；`fxd` 启动时若为 `auto` 则现场读 `/proc/sys/kernel/osrelease`。4.0.04 起 SF 通道不再按内核版本门控（`sf_allowed` 恒真），所有内核都尝试发送。

## 10. Xs 分支逐项核对（2026-11-08，Finding XS 4.0.02）

对照 §8 修正清单，逐项核对 Xs 分支 `fxd` 的落实状态：

| # | deepseek 产出的问题 | Xs 落实状态 | 代码位置 |
|---|---|---|---|
| 1 | 声称 `enable_gpu_policy` 无读取点 | ✅ `params_prepare` 按配置写 1，备份/还原齐全；真机反馈后 `ENABLE_GPU_POLICY` 默认 0（4.1.2 起） | `main.rs params_prepare` |
| 2 | `do_connect(pid,0,…)` 当"连接"用 | ✅ engage = `connect(tid, api=1)`；disengage = gpu_end + cpu + `connect(api=0)` → `do_maxfreq_release` | `cmd_run` engage/disengage 闭包 |
| 3 | GPU boost 发 1 / release 发 0（帧语义反转） | ✅ engaged 期间每帧成对发 (1, 0)，间隔 = 帧周期 | `cmd_run` 帧节奏投递段 |
| 4 | `REFRESH_MS` 800/1000 续期 | ✅ 已删除：engaged 按帧节奏持续投递，空闲 200ms 轮询，内核 `delay_num_frame` 超时兜底 | `cmd_run` |
| 5 | `push_sf`/`ENABLE_SF` 死通道 | ✅ 按附录三代对照演进：0x4040672d 在 6.18 ko（52 参数版）真实存在，4.1.00 起 SF 全内核强开（无开关、无内核版本门控），旧内核失败后由 `sf_compat` 接管。§8-5 的"整个删除"基于旧 ko 结论，已被附录修正 | `main.rs ioctl_sf / sf_allowed` |
| 6 | 温控/BOOST_MAX_MS 用户态棘轮 | ✅ 保留 Ceiling（分级 + 迟滞 + 上升率预判），释放动作不依赖 connect(0) | `cmd_run` 温度段 |
| 7 | SF 引擎照搬 sf-smooth | ✅ `sf.conf` 由 post-fs-data 写入 `debug.sf.*` | `sf.conf / post-fs-data.sh` |

补充核对结论：

- 全仓无 `REFRESH_MS` / `push_sf` / `BOOST_MAX_MS` / `do_connect` 残留（仅本报告的历史记录中提及）；`rules.rs` 的 Config 字段干净。
- CPU 包 startend 恒 0（CPU 通道前置判断，§2）；固定 identifier 防 25 项防泄漏瞬断（§4）；`ifas_enable` 每 5s 守护重置（§4 防泄漏路径容错）；退出时 disengage + ceiling 还原 + params 还原，链路完整（§9 残余风险 1/2 已覆盖）。
- 本节同时清理：`IFAS_MODE` 死配置键——`rules.rs` 解析该键但 `cmd_run` 从未使用（FAS 合并时遗留）；IFAS ioctl 投递本来就是 `cmd_run` 的默认路径。设备上旧 conf 残留的 `IFAS_MODE=0` 行会被 `load_config` 的未知键分支忽略，无需手动清理。

## 11. IFAS-Steady 1.0.0 / SF-Smooth 1.0.0 对照补记（2026-11-08）

两份原始模块（deepseek 产出的 1.0.0 版）与本仓库实现逐项对照后的补充结论。

### 11.1 IFAS-Steady 1.0.0 的 TTD 语义矛盾

IFAS-Steady 1.0.0 README「技术背景」称：**"模块内部用 ktime_get() 计算 TTD，用户态
只需给绝对纳秒时间戳"**，并按「负载高 → 投递 SF 包（低 TTD）+ GPU 包」设计补频。

这与本报告 §2/§5 的反汇编结论直接冲突：GPU 包 +0x04 是 **startend**（1 = 帧开始，
0 = 帧结束），内核自己调 `ktime_get()` 两次存入 `[buffer+0x58]` / `[buffer+0x60]`，
**(end − start) 才是内核眼中的帧时长**——用户态给什么都不参与计算。

因此 1.0.0 的整条投递语义（SF 低 TTD 包 + GPU 包 + `HOLD_MS`/`COOLDOWN_MS`/
`REFRESH_MS` 节流）建立在对 ABI 的误读上，与本报告 §8-3/§8-4 的修正一致。
Xs 分支（fxd）不采用该语义。

注意：SF 包（64 B，仅 6.18 ko）的 +0x04 语义尚无反汇编结论（附录只推断出字段布局），
"绝对时间戳"的说法在 SF 通道上**未证伪也未证实**——6.18 真机 Phase 1 验证时一并核对。

### 11.2 `*_store` 的 MHz→kHz 不对称

IFAS-Steady 记录：`*_store` 接收 MHz 后 ×1000 存 kHz，`*_show` 直接返回存储值，
因此「写 1200 读回 1200000」是预期行为而非 bug。

对 fxd 的影响：`fx.sh param` 只读；WebUI `param_set_many` 写后回读显示原值，
无单位换算需求。但用户**手动写参数**时必须知道这一不对称（写 MHz，读 kHz）。
`params_prepare` / `params_apply_saved` 写的参数（ifas_enable、enable_gpu_policy、
fixed_target_fps 等）均为整数计数，不受影响。

### 11.3 SF-Smooth 1.0.0 与 findingx sf.conf 差异

4.1.06 起默认值改为「除图层缓存外全部开启」：真机上 `SF_LAYER_CACHING=1`
会让复用的旧图层与当前内容不一致，表现为屏幕闪一下，因此唯一保持关闭。

| 键 | SF-Smooth 1.0.0 默认 | findingx 默认 | 说明 |
|---|---|---|---|
| `SF_PREDICTIVE_BACKPRESSURE` | 1 | 1 | 4.1.06 起开启；桌面滑动发涩时设 0 |
| `SF_LAYER_CACHING` | 1 | **0** | 开启会闪屏，保持关闭 |
| `SF_FRAME_RATE_OVERRIDE` | 1 | 1 | 4.1.06 起开启；进桌面卡顿时设 0 |
| `SF_FRAME_RATE_MULTIPLE_THRESHOLD` | 0.9 | 0.9 | 随 OVERRIDE 开启 |
| `SF_IDLE_TIMER_MS` | 0 | 0 | 非开关；开启会在静止界面降帧 |
| `SF_LATCH_UNSIGNALED` | 0 | 1 | 4.1.06 起开启；撕裂时设 0 |
| `SF_BOOST_CPUSET` | 1 | 1 | 4.0.03 起补全 |
| `SF_CPUSET_GROUP` | top-app | top-app | 4.0.03 起补全 |

差异是有意的"低风险优先"用户决策，非残留缺陷；唯一功能缺口是 cpuset 调度，
已在 4.0.03 补全（sf.conf + service.sh，运行时生效）。

### 11.4 IFAS-Steady conf 键 → fxd 对照

| IFAS-Steady 1.0.0 | fxd 对应 | 说明 |
|---|---|---|
| `REFRESH_MS=800` 续期 | 无（已删除，§8-4） | 停止投递 → 内核 `delay_num_frame` 超时自动释放 |
| `HOLD_MS` / `COOLDOWN_MS` | `BUSY_LOW` + `RELEASE_CONFIRM` + `COOLDOWN_MS` | 释放由拍数确认 + 冷却承担，不靠续期 |
| `ENABLE_GPU=1` | `ENABLE_GPU_EVENTS`（默认 0，4.1.2 真机反馈） | GPU 帧配对语义不同（§8-3） |
| `CEILING_PCT=100` | `TEMP_LIMIT/TEMP_STAGES` + `Ceiling`（超温压频） | 温控换成温度驱动形态，默认关闭（TEMP_LIMIT=0） |
| `LOG_LEVEL` | 日志常开 + `fx.sh log` | — |

## 12. SF 兼容模式（4.0.05，6.6/6.12 用户态替代）

6.18 的 SF 通道（0x4040672d）在旧内核不存在。4.0.04 起 SF 不再按内核版本门控，
连续 3 次 ioctl 失败后进入降级；4.0.05 起降级不再只是暂停，而是自动切换到
用户态兼容层 `sf_compat`（`fxd/src/sf_compat.rs`）：

| 内核 SF 语义 | 用户态等价实现 |
|---|---|
| 采样来源：SF 帧事件（TTD） | `dumpsys SurfaceFlinger --latency` 帧间隔 |
| jank 判定：TTD 超过 `sf_golden_ns` | 帧间隔 > 目标帧预算 ×110% |
| `sf_jank_ratio_l0-2` | `SF_JANK_RATIO_L0/1/2`（默认 10/20/30%） |
| `sf_frame_match_count` | `SF_MATCH_COUNT`（默认 8 帧窗口） |
| `sf_base_freq_l0-2` | 三档映射到 `engine::LEVELS` 下标 1/3/5（40/70、60/95、80/100） |
| `sf_stepup/down_scaling` | 升档直达目标档；降档需连续 2 个正常窗口（迟滞） |
| 内核直写 cpufreq | `CpuWriter::apply` + `guard` 回写 |

触发与退出：

- `SF_COMPAT=auto`（默认）在 SF ioctl 连续失败（旧内核无 0x4040672d）后接管；
  `1` = 强制启用，`0` = 关闭（保持 60s 探测）。
- 接管前写 `ifas_enable=0` 避免与内核策略双写；退出时 `CpuWriter::restore()` 还原。
- 日志前缀 `sf-compat:`，`state.json` 带 `"sfCompat":true`；每 5 秒输出
  level / GPU 频率 / 各 policy 的 min-max 实测值。

局限：仍然依赖 `dumpsys SurfaceFlinger --latency` 作为帧时间来源（与 FAS 模式
相同），不是 hook libgui；帧时间口径与内核 SF 的 TTD 有差异，属已知边界。

## 13. IFAS + EAS 联动（4.1.00）

IFAS 管内核频率，EAS 管调度选核/选频，两者互不知道对方状态。engage 时提升
top-app 的 uclamp / schedtune 下限，release 还原，让二者同向发力：

| 探测节点（按序） | engage 写入值 |
|---|---|
| `/dev/stune/top-app/schedtune.boost` | 10 |
| `/dev/stune/top-app/uclamp.min` | 1024 |
| `/dev/cpuctl/top-app/cpu.uclamp.min` | 1024 |
| `/sys/fs/cgroup/cpu/top-app/cpu.uclamp.min` | 1024 |

- 配置 `EAS_SYNC=1`（默认开）；节点不存在时自动跳过，只记一条日志。
- 只在 IFAS 模式（`cmd_run`）生效；FAS / sf_compat 模式不叠加。
- 退出与每次 release 都会写回原值，崩溃残留由下次启动的探测/写入覆盖。

## 14. GfRC 插帧/超分开关代理（4.1.04）

插帧/超分在 GPU 驱动 / 合成器层实现，用户态只能写厂商属性：

- `vendor.gpp.frc.enable`：总开关
- `gfrc.interp.rate`：插帧倍率

配置 `GFRC_ENABLE=0`（默认关）+ `GFRC_INTERP_RATE=0`（不写倍率）。开启后启动
写属性、退出按 `gfrc.bak` 还原，不做持续回写——避免与红魔游戏空间的开关互相覆盖。

已知副作用：开启插帧会改变 `dumpsys SurfaceFlinger --latency` 的呈现间隔，
FAS / sf_compat 的帧时间采样可能把「显示帧率」当成「渲染帧率」，需要重新标定。

## 15. 软亲和增强（4.1.05）

不使用 `sched_setaffinity` 硬绑核：它会绕过 EAS 的能效选核、与 cube 的
`/dev/cpuset/{top-app,foreground}` 策略冲突，且大小核编号不可移植。

`AFFINITY_MODE=1` 时，engage 后枚举 `/proc/<pid>/task/*/comm`，对：

- 主线程（`tid == pid`）
- `RenderThread` / `UnityMain` / `hwuiTask0`

通过 `sched_setattr(2)` 的 `SCHED_FLAG_UTIL_CLAMP_MIN` 设置 `uclamp.min=1024`
（保留原 policy/nice/priority），release 时按 `sched_getattr` 读到的原值还原。

限制：旧内核无 UTIL_CLAMP 支持时 `sched_getattr` 失败，自动跳过（只记日志）；
只在 engage 时提升当时已存在的线程，engage 期间新建的线程不会被覆盖。
