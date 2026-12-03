# Finding XS 4.12.03 更新日志

> 本日志覆盖 4.9.00 → 4.12.03 的全部变更，按主题分九节。
> 所有条目均可溯源至代码与验证记录（历史单测 28 项、WebUI 协议验证 36/36、渲染分支 19/19、打包哈希 18/18 零差异）。

## 1. 调度架构 · 三层分工的独立链路

- 调度重组为三层，写入权限互不重叠：**频率层**（fxd，IFAS ioctl + sf_compat cpufreq 直写）、**线程层**（xtsd，sched_setaffinity + uclamp + cpuset）、**采集层**（fx-agent，只读聚合）。
- 频率引擎与线程引擎共享同一前台门控：目标应用不在前台即自动暂停，切回自动恢复。
- 旧 `AFFINITY_MODE` 单点 uclamp 提升被线程调度全面取代，`THREAD_SCHED=1` 时自动让位，避免两套 per-task uclamp 互相覆盖。
- 生命周期全量闭环：engage 接管、release/切目标/退出还原；崩溃残留由 `threads.bak` 在下次启动或 `fxd recover` 时修复。
- 守护看护升级：watchdog 每 15s 校验三个引擎，任一退出即拉回；`ENABLED` 只门控频率引擎，线程与采集独立开关。

## 2. GPU 波动守护 · gpuguard

- 全新 **gpuguard** 模块：GPU 频率此前完全交由内核 devfreq governor 自主决策，短窗口采样产生频率锯齿，表现为帧时间抖动。现在由用户态检测并干预。
- 双检测器：**负载波动率**（滑动窗口变异系数 CV）与**负载-频差背离**（高负载但频率未跟上）。
- 三态机：**Idle → Boost（托底 min_clock）/ Damp（抑抖 max_clock）→ Idle**，两态互斥、后到覆盖。
- 写入安全（修复 4.12.00 的 min>max 缺陷）：Boost 先抬 max 再写 min，Damp 先钳 min 再写 max，**联动保证 min ≤ max 恒成立**；写后回读校验，异常立即还原。
- 全程可回退：原值备份 `gpuguard.bak`，release / 切后台 / 超时（默认 30s）/ 退出 / `fxd recover` 全量还原；devfreq 节点缺失或写入被拒时整体自动旁路，不影响其它调度。
- 与 IFAS GPU ioctl 通道完全解耦，杜绝双写互搏。
- 7 个独立配置键（`GPU_GUARD` / `GPU_CV_THRESHOLD` / `GPU_BUSY_HIGH` / `GPU_BOOST_MIN_PCT` / `GPU_DAMP_MAX_PCT` / `GPU_HOLD_MS` / `GPU_CONFIRM`），全部带值域钳位。

## 3. 动态帧率 · 帧事件节奏跟随屏幕

- `TARGET_FPS=0` 进入动态档位：按 `FPS_TIERS`（默认 **60 · 90 · 120 · 144 · 165 · 185 · 240**）自动选择不超过当前刷新率的最高档。
- 每 5 秒探测显示模式，刷新率切换时帧事件间隔、内核 `fixed_target_fps`、SF ioctl 的 ttd 三处同步跟随。
- 档位表可自定义；显式设置 `TARGET_FPS` 非 0 则固定节奏。
- sf_compat 的 jank 基线（golden_ns）随档位切换自动重标，避免换刷新率后误判。

## 4. WebUI · 独立管理界面回归

- 全新四页签界面：**状态 / 配置 / 内核参数 / 日志**，暗色单栏，适配 KernelSU / APatch 管理器与 WebUIX。
- 状态页：三引擎存活指示（`/proc/cmdline` 校验，杜绝 PID 复用误判）、实时负载、帧事件计数、GPU 卡（当前频率、频率区间、波动率、干预状态：**托底中** / **抑抖中**）。
- 配置页：findingx.conf / sf.conf / xts.conf 三份配置在线编辑，base64 传输防截断，保存即热生效（SIGUSR1）。
- 内核参数页：ifas 参数读写，`ifas_enable` 等三键由引擎托管、拒绝手写，其余写后回读确认。
- 日志页：五份日志（fxd / agent / xtsd / sf / fx）一键查看。
- 总开关三键（频率调度 / 线程调度 / 状态采集）页面直切，1 秒热生效。
- 引擎离线时总开关保留最后已知状态，不再显示误导性信息。

## 5. 健壮性 · 损坏自愈与协议防护

- `state.json` / `agent.json` / `xtsState` 嵌入 status 前经 `json_or()` 防护：空、半行、NUL 污染、非对象内容一律替换为安全值，**损坏不再导致 WebUI 整页"未连接"**。
- fxd 启动时 `heal_state()` 自愈损坏的 state.json。
- fx.sh stop / uninstall 停机顺序修正：先停 watchdog，再 agent → xtsd → fxd；独立 XTS 模块存在时不误停其守护。
- 全脚本统一 `pid_is` 校验（读 `/proc/<pid>/cmdline`），陈旧 pidfile 不再误杀无关进程。
- 卸载时完整清理：`debug.sf.*` 七项属性逐个 `resetprop --delete`，线程属性由 xtsd 自身 stop 还原后清理。

## 6. 加密 · 全二进制三层加密

- 加密链路从单 payload 泛化为多 payload：`encrypt_payload.py --name fxd/xtsd/agent`，**三个二进制全部纳入三层加密**（FXD3 → FXD2 → FXDI，SHA256-CTR + HMAC-SHA256）。
- 密钥拆分存储：三份 key 各拆 4 段并以 salt 掩码，二进制中不存在连续密钥或明文 salt；诱饵块干扰按魔数扫描的提取。
- 明文回退路径修复：临时文件写入后立即 `unlink`，经 `/proc/self/fd` 执行，明文 core 不在文件系统存活。
- 运行加固：`PR_SET_DUMPABLE=0`、`MFD_CLOEXEC`、TracerPid 检测。
- 加密后体积：fxd 243,520 B、xtsd 99,552 B、fx-agent 88,784 B（明文分别为 425,520 / 185,448 / 163,112 B）。

## 7. 配置迁移 · 版本化一次到位

- 引入 `CONF_VERSION`（当前 3）与集中迁移表：升级时按版本区间自动补缺失键，已存在的用户改动永不覆盖。
- 迁移范围：动态 FPS 2 键、GPU 守护 7 键、SF 属性 10 键、XTS 默认 8 键——此后新增配置只需在迁移表登记一处。
- XTS 配置首次纳入安装初始化；三份默认配置自带版本号，新装零迁移。

## 8. SF 属性 · 回归低风险默认

- 吸收 SF-Smooth 1.0.0 属性引擎（`post-fs-data` 阶段写入，SurfaceFlinger 启动时读取）。
- 真机 PerfDog 反馈修正：`SF_FRAME_RATE_MULTIPLE_THRESHOLD` 0.9 会把游戏钉死在高刷造成帧率震荡（实测 JITTER 17.7%），`SF_LATCH_UNSIGNALED=1` 有撕裂风险——两者均已回归 0。
- 保留低风险项：合成背压、预测式背压、帧率覆盖开启；图层缓存与 idle 降帧保持关闭。
- SurfaceFlinger cpuset 由 `sf-cpuset.sh` 在开机后 60 秒窗口内校正。
- 旧内核（6.6/6.12）无 SF ioctl 通道时自动由 sf_compat 用户态接管。

## 9. 工程质量 · 可验证性基建

- 平台层抽象注入：线程调度与 perf 探测的 syscall/fs 操作收敛为 trait，host 单测覆盖"记录失败不修改、还原写回原值、条目截断、符号链接不跟随"等此前无法测的路径。
- 单测从 18 项增至 **28 项**（gpuguard 决策表 9 项、配置迁移与解析、联动语义回归）。
- WebUI 验证基建：协议模拟器（`webui.sh` 八动作语义 1:1）+ 前端渲染结构断言，共 **55 项检查**，host 可复跑。
- GitHub Actions CI：历史构建测试 → 三段加密构建 → 打包守卫（条目数、关键文件、版本号）→ SHA256 → artifact，push 即全链验证。
- 构建流水线重写：core + 双 Zig 构建 → 三 payload 独立加密 → 三 stub 编译 → 同步，任一环节失败即中止。
- 打包守卫升级：必需文件清单纳入 xtsd / fx-agent / webroot，配置默认值漂移与厂商关键词检查保留。
- 全库注释与空行清理：脚本源码零注释（按需求约定），压缩冗余空行 18 个文件。
