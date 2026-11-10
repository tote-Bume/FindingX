# FAS × Finding X 融合方案（v1 草案）

> **状态：已归档（2026-11，4.1.x）**。本文是 4.0 之前的融合规划；实际路线已调整为：
> 无 WebUI、IFAS 默认、调频不受温度限制、SF 全内核强开（旧内核转 `sf_compat`）、
> IFAS+EAS 联动。与本文冲突处，以源码与 `findingx/docs/IFAS-KO-VERIFICATION.md` 为准。

前提：**放弃 cube / IFAS 内核决策路线**。ifas.ko 不再是信号源与决策核心，仅作为可选遗留兼容。
核心信号：**每帧真实渲染耗时**（帧时间）。
本文给出信号源、决策权、写入方式三个维度的取舍结论与可落地的融合架构。

---

## 1. 三个维度的取舍结论

### 1.1 信号源 → 取「帧时间」（FAS 方案）

| 候选 | 结论 |
|---|---|
| 整机 CPU busy（FX 现状） | 降级为辅助信号。利用率不等于体验：busy 高但帧时间达标 = 不必干预 |
| **帧渲染耗时（FAS）** | **主信号**。`dumpsys SurfaceFlinger --latency` 一次返回最近 ~127 帧纳秒时间戳（历史缓冲），每 500ms~1s 轮询一次即可覆盖全程，无需逐帧订阅 |
| 温度 | 折减系数（FAS derate bands），fxd 已有 thermal 模块可直接复用 |
| 前台应用 | `dumpsys activity activities ResumedActivity`，与 TARGET_APPS 门控合并 |

采样过滤（沿用 FAS）：`dt ∈ (0, 200ms)` 排除切换/暂停；样本数 > 5 才判定有效。

### 1.2 决策权 → 取「用户态」（FAS 方案，吸收 FX 工程化）

决策引擎搬进 fxd，采用 FAS 的**双窗滞回 + 五态判定**：

- 快窗 500ms：帧时间 > 目标 × 115% → `boost_level + 1`，冷却 5s
- 慢窗 5s：帧时间 < 目标 × 90% 且冷却结束 → `boost_level - 1`，每档间隔 ≥ 10s
- `boost_level ∈ [0, 5]`，映射六档百分比

五态（目标 16600µs @60fps）：

| 状态 | 判定 | 动作 |
|---|---|---|
| 不足 | ft > 目标×1.15 持续 N 帧 | 档位 +1 |
| 达标波动 | ±15% 内但方差大 | 收紧 min%（防止 governor 掉坑） |
| 达标稳定 | ±10% 内持续 M 秒 | 档位 -1，试探最低可维持档 |
| 过剩 | ft ≪ 目标且稳定 | 深度降档（cpuMin 压低） |
| 温度墙 | SoC 超阈值 | 降帧率目标（锁 40fps）而非硬限频 |

### 1.3 频率写入 → 取「百分比直写 cpufreq」（FAS 方案）

```
scaling_max_freq = cpuinfo_max_freq × cpuMax%
scaling_min_freq = cpuinfo_max_freq × cpuMin%
```

- 只写上限/下限，governor（schedutil）在上限内自主调频——比硬锁频率优雅，也是 FAS 的核心优点
- 簇级差异化：小核 `cpuMax-10`、中核跟档、大核恒 100（FAS ClusterPolicy）
- 簇枚举复用 fxd 现有 `cpu_max_freq_ceiling_cluster*` 的遍历逻辑；`affected_cpus` 自动识别做双重校验
- 安全规则（FAS S1-S3 全收）：min% ≤ max% 前置 clamp；`cpuinfo_max_freq` 读取失败 fallback 到当前 `scaling_max_freq` 作基准
- **备份还原**：新增 `cpufreq.bak`（退出/崩溃还原原值），复用 fxd 现有 params.bak/ceiling.bak 模式

### 1.4 与 IFAS 的隔离（关键决策）

放弃 cube 路线意味着 **两套频率管理者不能并存**：

- fxd 启动时检测 `/sys/module/ifas`：存在则把 `ifas_enable` 写 **0** 并记录日志（IFAS 的 cpu_loading 监测与自动决策必须停摆，否则与直写冲突）
- IFAS ioctl 投递通道降级为 **legacy**：配置 `IFAS_MODE=1` 时才启用（保留给想回退的用户），默认 0
- SF ioctl（0x4040672d）随 IFAS 路线一起归档
- `ENABLE_GPU_POLICY` / `ENABLE_GPU_EVENTS` 在 FAS 模式下强制无效

## 2. 融合后的架构

```
fxd (Rust, 单进程)
├── sampler    帧时间采样（dumpsys 轮询 + 过滤 + 滑窗统计）
│             前台包名检测（与 TARGET_APPS 门控）
├── thermal    温度折减系数（复用现有 thermal 模块）
├── engine     双窗滞回决策（boost_level 0-5，五态）
├── writer     cpufreq 百分比直写（min/max，分簇，备份/还原）
│             GPU 直写（Adreno kgsl）—— Phase 3
├── ifas-legacy  IFAS ioctl 投递（IFAS_MODE=1 时才活跃）
├── config/rules 配置解析 + 值域校验（rules.rs 已有测试）
└── state.json   状态输出（4.1.00 起移除 WebUI 后端）
```

保留的 Finding X 资产：Rust 工程、rules.rs 校验与测试、WebUI 全套（60 主题/搜索/折叠/环境入口）、watchdog、日志轮转、备份还原、打包守卫、build.ps1。
废弃/归档：IFAS ioctl 主通道、`BUSY_HIGH/BUSY_LOW` 门控（FAS 模式下）、`ENABLE_GPU_*`、SF ioctl。

## 3. 六档百分比表（替换 LEVEL_PARAMS）

| 档 | 名称 | cpuMin | cpuMax | gpuMax | schedBoost |
|---|---|---|---|---|---|
| 0 | 深度省电 | 30 | 55 | 40 | 0 |
| 1 | 基础 | 40 | 70 | 55 | 200 |
| 2 | 标准（默认） | 50 | 85 | 70 | 400 |
| 3 | Boost | 60 | 95 | 85 | 600 |
| 4 | 满血 | 70 | 100 | 95 | 800 |
| 5 | 竞技 | 80 | 100 | 100 | 1000 |

- `schedBoost`（EAS/walt）Phase 3 再接；前四列 Phase 2 即可
- 小核簇 `cpuMax-10`；大核簇固定 100（瞬时负载靠 min% 与决策延迟控功耗）
- 温度折减：`<75 → 100%`、`75-89 → 85%`、`90-94 → 70%`、`95+ → 55%`；`最终 maxPct = 档位 × derate%`
- 温度联动默认关（沿用「温控交给系统」的用户决策），`FAS_THERMAL=1` 时启用

## 4. 分期路线

| Phase | 内容 | 前置 |
|---|---|---|
| **1（真机，用户）** | 游戏前台时执行 `dumpsys SurfaceFlinger --latency` 与 `--list`，贴回输出；同时记录 `dumpsys gfxinfo <pkg> framestats` 备选格式 | 无 |
| **2（代码）** | sampler + engine + writer（CPU only）；`FAS_MODE=1` 开关，默认 0 与 IFAS 路线并存；备份 cpufreq.bak；WebUI 状态加帧时间/boost_level/当前百分比 | Phase 1 |
| **3（代码）** | GPU 直写（Adreno 优先，Mali 按机型）；EAS schedBoost；降权采样（setuidgid）；分应用配置 `config/apps/<pkg>.conf` | Phase 2 真机数据 |
| **4（切换）** | `FAS_MODE` 默认 1；IFAS 路线归档；卸载建议更新 | Phase 3 稳定 |

## 5. 风险与前置验证

| 风险 | 缓解 |
|---|---|
| dumpsys 在游戏全屏返回空/无权限 | Phase 1 验证；fallback 到 gfxinfo framestats |
| 采样开销（fork+exec 50-200ms） | 间隔 ≥500ms；127 行是历史缓冲，可放宽到 1s |
| IFAS 未停摆导致双写 | 启动时强制 `ifas_enable=0` 并日志确认 |
| governor（schedutil）在 min/max 内不积极 | min% 抬升 + 「达标波动」态收紧 min，真机对比 |
| GPU 直写与 devfreq 冲突 | Phase 3 且默认关 |
| 应用切换时图层失效 | dt 过滤 + 前台包名门控已有 |
| 帧时间在非游戏场景无意义 | TARGET_APPS 门控保留 |

## 6. 配置草案（findingx.conf 新增段）

```ini
# ---- FAS 模式（帧时间直控，放弃 IFAS 决策）----
FAS_MODE=0            # 1 = 帧时间采样 + 百分比直写 cpufreq
FAS_BOOST_UP=115      # 短窗升档阈值（目标帧时间 ×115%）
FAS_BOOST_DOWN=90     # 慢窗降档阈值（×90%）
FAS_SHORT_MS=500      # 快窗
FAS_LONG_MS=5000      # 慢窗
FAS_COOL_UP=5000      # 升档冷却
FAS_COOL_DOWN=10000   # 降档间隔
FAS_THERMAL=0         # 1 = 启用温度乘法折减
IFAS_MODE=0           # 1 = 旧 IFAS ioctl 投递（legacy）
```
