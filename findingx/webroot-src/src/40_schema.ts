/*
 * Finding XS - 配置表单 schema（TypeScript 源：40_schema.ts）
 * CONF_SCHEMA：findingx.conf / 内核参数；SF_SCHEMA：sf.conf。
 */
const FXSchema = (function (): { CONF_SCHEMA: FxSchemaGroup[]; SF_SCHEMA: FxSchemaGroup[] } {
  const CONF_SCHEMA = [
    {
      title: "引擎", items: [
        { key: "ENABLED", type: "toggle", label: "启用 IFAS 引擎",
          desc: "关闭后只运行 SF 引擎，service.sh 不拉起 fxd" },
        { key: "TARGET_FPS", type: "number", label: "目标帧率", desc: "事件节奏基准", min: 24, max: 240, step: 1, unit: "fps" },
        { key: "SAMPLE_MS", type: "number", label: "采样周期", desc: "越小越及时，也越费电", min: 4, max: 100, step: 1, unit: "ms" },
    { key: "LEVEL", type: "number", label: "性能档位", desc: "1 性能优先 / 2 均衡 / 3 轻度节能 / 4 明显节能；应用页可单独覆盖", min: 1, max: 4, step: 1 },
      ],
    },
    {
      title: "负载判定", items: [
        { key: "BUSY_HIGH", type: "range", label: "升频阈值", desc: "整机 CPU 占用（非空闲占比，与 PerfDog 同口径）达到该值开始投递帧事件", min: 5, max: 100, step: 1, unit: "%" },
        { key: "BUSY_LOW", type: "range", label: "释放阈值", desc: "低到该值并连续确认后停止投递。整机口径下建议 8-15", min: 0, max: 90, step: 1, unit: "%" },
        { key: "RELEASE_CONFIRM", type: "number", label: "释放确认拍数", desc: "连续多少拍低于释放阈值才松手；太小会让频率反复甩", min: 1, max: 30, step: 1 },
        { key: "COOLDOWN_MS", type: "number", label: "冷却期", desc: "一次释放后多久才允许再次升频", min: 0, max: 5000, step: 50, unit: "ms" },
      ],
    },
    {
      title: "内核通道", items: [
        { key: "ENABLE_GPU_POLICY", type: "toggle", label: "解锁 GPU 策略",
          desc: "enable_gpu_policy。反汇编确认它有真实读取点，默认 0 时 GPU 事件全部无效" },
        { key: "ENABLE_GPU_EVENTS", type: "toggle", label: "发送 GPU 帧事件",
          desc: "真机实测会与厂商 HAL 互搏（SOC 107.8℃），默认关闭" },
        { key: "IDENT", type: "hex", label: "identifier", desc: "固定值复用同一 buffer，避免内核 25 项防泄漏瞬断" },
      ],
    },
    {
      title: "温度门控", items: [
        { key: "TEMP_LIMIT", type: "range", label: "上限温度", desc: "达到即停止升频并按下一项压制频率上限；别设成温度曲线中位值，否则门控会反复跨线", min: 40, max: 100, step: 1, unit: "℃" },
        { key: "TEMP_RESUME", type: "range", label: "恢复温度", desc: "降到该值以下才恢复升频（应比上限低 8℃ 左右）", min: 30, max: 95, step: 1, unit: "℃" },
        { key: "TEMP_CEILING", type: "number", label: "超温时频率上限", desc: "原最高频的百分比。压得太狠会直接掉帧，85 是较温和的档位", min: 20, max: 100, step: 5, unit: "%" },
      ],
    },
    {
      title: "目标与其他", items: [
        { key: "TARGET_APPS", type: "apps", label: "目标应用", desc: "点击右侧按钮进入列表勾选；全部取消 = 全局模式（tid=1）" },
        { key: "SCAN_MS", type: "number", label: "目标扫描周期", desc: "查找前台进程的间隔", min: 200, max: 10000, step: 100, unit: "ms" },
      ],
    },

    /* ---- 以下直接读写 /sys/module/ifas/parameters（改完立即生效，重启丢失）----
       ifas_enable 与 enable_gpu_policy 不在此列：由 fxd 启动时接管并负责还原。 */
    {
      title: "内核 · CPU 负载门控", advanced: true, items: [
        { key: "cpu_loading_enable", source: "param", type: "toggle", label: "启用 CPU 负载门控",
          desc: "厂商默认 1。关掉后升降频完全由 jank 计数驱动" },
        { key: "cpu_loading_high", source: "param", type: "range", label: "升频负载阈值",
          desc: "高于该负载才升频。厂商默认 100 = 永远不触发，等于废掉门控", min: 0, max: 100, step: 1, unit: "%" },
        { key: "cpu_loading_low", source: "param", type: "range", label: "降频负载阈值",
          desc: "低于该负载才降频。厂商默认 0 = 永远不降", min: 0, max: 100, step: 1, unit: "%" },
        { key: "scaling_cur_freq_enable", source: "param", type: "toggle", label: "按当前频率缩放",
          desc: "以 scaling_cur_freq 为基准计算步进（而非 max_freq）" },
        { key: "rescue_freq_level_up", source: "param", type: "number", label: "救援升频档数", desc: "jank 时一次性跳几档", min: 0, max: 20, step: 1 },
        { key: "rescue_freq_level_down", source: "param", type: "number", label: "救援降频档数", desc: "连续正常帧后回落几档", min: 0, max: 20, step: 1 },
      ],
    },
    {
      title: "内核 · 帧判定", advanced: true, items: [
        { key: "fixed_target_fps", source: "param", type: "number", label: "固定目标帧率",
          desc: "内核用于换算帧周期的目标值，≤29 会被钳到 60", min: 0, max: 240, step: 1, unit: "fps" },
        { key: "normal_frame_keep_count", source: "param", type: "number", label: "正常帧保留数", desc: "判定为正常帧需要连续多少帧", min: 0, max: 240, step: 1 },
        { key: "jank_frame_keep_count", source: "param", type: "number", label: "jank 帧保留数", desc: "jank 判定的统计窗口帧数", min: 0, max: 240, step: 1 },
        { key: "jank_frame_delta", source: "param", type: "number", label: "jank 判定阈值", desc: "帧时长超出目标多少算一次 jank", min: 0, max: 500, step: 1, unit: "ms" },
        { key: "ifas_detect_cpu_jank", source: "param", type: "toggle", label: "检测 CPU 侧 jank", desc: "开启后 CPU 通道也参与 jank 统计" },
        { key: "delay_num_frame", source: "param", type: "number", label: "自动释放延迟",
          desc: "停止喂事件后多少帧触发降频；<120 会被钳到 120（默认 300 ≈ 5s@60fps）", min: 120, max: 3000, step: 10, unit: "帧" },
        { key: "single_frame_boost", source: "param", type: "number", label: "单帧冲刺频率", desc: "遇到单帧超时时的冲击频率", min: 0, max: 5000, step: 50, unit: "MHz" },
        { key: "single_frame_up", source: "param", type: "toggle", label: "启用单帧冲刺", desc: "允许因单帧超时直接拉高一次" },
      ],
    },
    {
      title: "内核 · 步进系数", advanced: true, items: [
        { key: "scaling_a", source: "param", type: "number", label: "缩放系数 A", desc: "负载→频率映射的乘数项", min: 0, max: 2000, step: 1 },
        { key: "scaling_b", source: "param", type: "number", label: "缩放系数 B", desc: "负载→频率映射的加数项", min: 0, max: 1000, step: 1 },
        { key: "scaling_c", source: "param", type: "number", label: "缩放系数 C", desc: "步长的除数项", min: 0, max: 100, step: 1 },
        { key: "target_scaling", source: "param", type: "number", label: "目标缩放", desc: "目标频率的整体缩放因子", min: 0, max: 100, step: 1 },
        { key: "load_scaling_x", source: "param", type: "number", label: "负载缩放 X", desc: "负载值的横向缩放", min: 0, max: 100, step: 1 },
        { key: "load_scaling_y", source: "param", type: "number", label: "负载缩放 Y", desc: "负载值的纵向缩放", min: 0, max: 100, step: 1 },
        { key: "load_reset", source: "param", type: "toggle", label: "负载重算", desc: "每次评估前是否重置累计负载" },
      ],
    },
    {
      title: "内核 · GPU 策略", advanced: true, items: [
        { key: "gpu_loading_high", source: "param", type: "range", label: "GPU 升频阈值", desc: "默认 100 = 不触发", min: 0, max: 100, step: 1, unit: "%" },
        { key: "gpu_loading_low", source: "param", type: "range", label: "GPU 降频阈值", desc: "默认 0 = 不降", min: 0, max: 100, step: 1, unit: "%" },
        { key: "gpu_stepup_scaling", source: "param", type: "range", label: "GPU 升频步长", desc: "每次升频跨越的档位比例", min: 0, max: 100, step: 1, unit: "%" },
        { key: "gpu_stepdown_scaling", source: "param", type: "range", label: "GPU 降频步长", desc: "每次降频跨越的档位比例", min: 0, max: 100, step: 1, unit: "%" },
        { key: "gpu_frame_match_count", source: "param", type: "number", label: "GPU 帧匹配计数", desc: "参与 GPU 策略的连续帧数", min: 0, max: 240, step: 1 },
        { key: "gpu_frame_match_count_gate", source: "param", type: "number", label: "GPU 帧匹配门限", desc: "达到多少帧才允许调频", min: 0, max: 240, step: 1 },
        { key: "gpu_max_pwrlevel_ceiling", source: "param", type: "number", label: "GPU 最高档位上限", desc: "0 = 不限制，数值越小频率上限越低", min: 0, max: 64, step: 1 },
        { key: "rescue_gpu_level_up", source: "param", type: "number", label: "GPU 救援升档", desc: "jank 时一次跳几档", min: 0, max: 20, step: 1 },
        { key: "rescue_gpu_level_down", source: "param", type: "number", label: "GPU 救援降档", desc: "回落时一次降几档", min: 0, max: 20, step: 1 },
      ],
    },
    {
      title: "内核 · 用户态频率接受", advanced: true, items: [
        { key: "accept_userset_freq_max", source: "param", type: "toggle", label: "接受用户态最高频", desc: "允许外部写入的 max_freq 生效" },
        { key: "accept_userset_freq_min", source: "param", type: "toggle", label: "接受用户态最低频", desc: "允许外部写入的 min_freq 生效" },
        { key: "accept_userset_gpu_freq_max", source: "param", type: "toggle", label: "接受 GPU 最高档", desc: "允许外部写入的 GPU 上限生效" },
        { key: "accept_userset_gpu_freq_min", source: "param", type: "toggle", label: "接受 GPU 最低档", desc: "允许外部写入的 GPU 下限生效" },
        { key: "ifas_log_enable", source: "param", type: "toggle", label: "内核日志", desc: "打开后 dmesg 会有 IFAS 调试输出，刷得很快" },
      ],
    },
  ];

  const SF_SCHEMA = [
    {
      title: "SF 引擎", items: [
        { key: "SF_ENABLED", type: "toggle", label: "启用 SF 引擎", desc: "关闭后开机不写任何 debug.sf.* 属性" },
        { key: "SF_GL_BACKPRESSURE", type: "toggle", label: "合成背压", desc: "把集中丢帧摊平为均匀轻微延迟（低风险）" },
        { key: "SF_PREDICTIVE_BACKPRESSURE", type: "toggle", label: "预测式背压", desc: "提前一帧预判，效果优于普通背压（Android 13+）" },
        { key: "SF_LAYER_CACHING", type: "toggle", label: "图层缓存", desc: "缓存未变化图层，减少每帧重复合成开销" },
        { key: "SF_FRAME_RATE_OVERRIDE", type: "toggle", label: "帧率覆盖", desc: "让 SF 按内容决定帧率（中风险，默认开）" },
        { key: "SF_FRAME_RATE_MULTIPLE_THRESHOLD", type: "number", label: "帧率倍数阈值", desc: "仅在上项开启时生效，0 = 不设", min: 0, max: 100, step: 1 },
        { key: "SF_IDLE_TIMER_MS", type: "number", label: "空闲计时", desc: "0 = 系统默认", min: 0, max: 10000, step: 100, unit: "ms" },
        { key: "SF_LATCH_UNSIGNALED", type: "toggle", label: "不等 vsync 提交", desc: "降低约一帧延迟，可能撕裂（中高风险）" },
        { key: "SF_BOOST_CPUSET", type: "toggle", label: "SF cpuset 提升", desc: "把 surfaceflinger 放进指定 cpuset 组，避免被后台挤占（运行时生效，service 重启应用）" },
        { key: "SF_CPUSET_GROUP", type: "select", label: "cpuset 组", options: [
          { label: "top-app", value: "top-app" },
          { label: "foreground", value: "foreground" },
        ], desc: "组不存在时 service.sh 记录日志并跳过" },
      ],
    },
  ];

  return { CONF_SCHEMA, SF_SCHEMA };
})();
