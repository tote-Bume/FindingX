// fxd - Finding X IFAS 引擎守护进程
//
// 内核侧语义全部来自 ifas.ko 反汇编验证（docs/IFAS-KO-VERIFICATION.md）：
//   * ioctl 命令：CPU 0x40286701 / GPU 0x4028671e / CONNECT 0x4028670f
//   * CPU 包 startend 字段必须为 0（非 0 → 静默无操作）
//   * GPU startend=1/0 是帧开始/结束时间戳，(end-start) 即内核眼中的帧时长
//   * connect api=1 登记 buffer，api=0 摘除并触发 do_maxfreq_release
//   * GPU 通道被 enable_gpu_policy 门控（内核默认 0，需置 1）
//   * 固定 identifier：复用同一 connected_buffer，避免 25 项防泄漏瞬断
//
// 分工：用户态只控制事件流的节奏与开关；升降频由内核侧
// cpu_loading 门控（get_cpu_idle_time 真实测量）+ jank 逻辑自行决定。

use std::fs;
use std::os::unix::io::AsRawFd;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::thread::sleep;
use std::time::{Duration, Instant};
use fxd::rules::{app_level, parse_config, profile_of, Config};
use fxd::sampler;
use fxd::eas::EasSync;
use fxd::affinity::SoftAffinity;
use fxd::decide;
use fxd::frame_loop;
use fxd::logging::{logf, LOG_PATH};
use fxd::gfrc;
use fxd::params;
use fxd::thermal::{read_hal_soc_temp, HalTemp, Thermal};
use fxd::sysfs::{detect_kernel, now_ms, param_path, write_state, write_str, DATA_DIR, STATE_PATH};

// ---------------- 常量 ----------------

const DEV_PATH: &str = "/proc/perfmgr/perf_ioctl";
const PID_PATH: &str = "/data/adb/findingx/fxd.pid";

const CMD_CPU: u64 = 0x40286701;
const CMD_GPU: u64 = 0x4028671e;
const CMD_CONNECT: u64 = 0x4028670f;

const SIGINT: i32 = 2;
const SIGTERM: i32 = 15;
const SIGUSR1: i32 = 10;

static STOP: AtomicBool = AtomicBool::new(false);
static RELOAD: AtomicBool = AtomicBool::new(false);

extern "C" {
    // fx_zig_abi 启用时走 fx_ioctl，这条 libc 声明只在回退路径用。
    #[allow(dead_code)]
    fn ioctl(fd: i32, request: u64, arg: *mut u8) -> i32;
    fn signal(sig: i32, handler: extern "C" fn(i32)) -> usize;
    fn kill(pid: i32, sig: i32) -> i32;
    fn getpid() -> i32;
}

// ---------------- ABI 层（P2：Rust + Zig） ----------------
// build.rs 在 zig 可用时会编译 abi/fxabi.zig 并注入 fx_zig_abi；
// 否则回退到 libc 的 ioctl。两个实现都只做一次 syscall 转发。
#[cfg(fx_zig_abi)]
extern "C" {
    fn fx_ioctl(fd: i32, request: u64, arg: usize) -> i32;
}

#[cfg(fx_zig_abi)]
unsafe fn sys_ioctl(fd: i32, request: u64, arg: *mut u8) -> i32 {
    fx_ioctl(fd, request, arg as usize)
}

#[cfg(not(fx_zig_abi))]
unsafe fn sys_ioctl(fd: i32, request: u64, arg: *mut u8) -> i32 {
    ioctl(fd, request, arg)
}

extern "C" fn on_signal(_sig: i32) {
    STOP.store(true, Ordering::SeqCst);
}

/// 配置保存后由 fx.sh / 外部脚本发 SIGUSR1：立即重载，不等 5s 轮询
extern "C" fn on_usr1(_sig: i32) {
    RELOAD.store(true, Ordering::SeqCst);
}

// ---------------- ioctl 包（40 字节，identifier@+0x20） ----------------

#[repr(C)]
struct Pkg {
    tid: u32,        // +0x00
    startend: u32,   // +0x04（CPU 通道必须为 0；GPU 1=start 0=end）
    pad0: u64,       // +0x08
    pad1: u64,       // +0x10
    pad2: u64,       // +0x18
    identifier: u64, // +0x20
}

const _: () = assert!(std::mem::size_of::<Pkg>() == 0x28);

fn ioctl_pkg(fd: i32, cmd: u64, tid: u32, startend: u32, ident: u64) -> bool {
    let mut p = Pkg {
        tid,
        startend,
        pad0: 0,
        pad1: 0,
        pad2: 0,
        identifier: ident,
    };
    let rc = unsafe {
        sys_ioctl(fd, cmd, &mut p as *mut Pkg as *mut u8)
    };
    rc >= 0
}

// ---------------- SF 通道（64 字节，0x4040672d） ----------------
// ifas-12.ko（6.18.21）新增：perfmgr_do_policy_sf + sf_l0/l1/l2_handler。
// 包布局来自 device_ioctl 反汇编：
//   缓冲区 0x40 字节；读取 sp+0x10（=buf+0x00 两个 u32）、
//   sp+0x30（=buf+0x20 两个 u64）、sp+0x40（=buf+0x30 两个 u64）。
// 4.1.00 起无开关、全内核强开；旧 ko 返回 -1 后由失败降级处理。

const CMD_SF: u64 = 0x4040672d;

#[repr(C)]
struct PkgSf {
    pid: u32,          // +0x00
    ttd: u32,          // +0x04
    rsvd0: [u8; 0x18], // +0x08
    f0: u64,           // +0x20
    f1: u64,           // +0x28
    f2: u64,           // +0x30
    f3: u64,           // +0x38
}

const _: () = assert!(std::mem::size_of::<PkgSf>() == 0x40);

fn ioctl_sf(fd: i32, pid: u32, ttd_ns: u32) -> bool {
    let mut p = PkgSf {
        pid,
        ttd: ttd_ns,
        rsvd0: [0; 0x18],
        f0: 0,
        f1: 0,
        f2: 0,
        f3: 0,
    };
    let rc = unsafe { sys_ioctl(fd, CMD_SF, &mut p as *mut PkgSf as *mut u8) };
    rc >= 0
}

/// 读内核版本（major.minor，如 "6.18"）。读不到返回空串。
/// 用于决定 SF 通道是否可用：只有 6.18 的 ifas 模块带 0x4040672d。
/// 检测屏幕刷新率（TARGET_FPS=0 时用）。失败返回 0。
fn detect_refresh_rate() -> u32 {
    if let Ok(o) = std::process::Command::new("timeout")
        .arg("2")
        .arg("dumpsys")
        .arg("SurfaceFlinger")
        .output()
    {
        let s = String::from_utf8_lossy(&o.stdout);
        for line in s.lines() {
            let l = line.trim();
            if let Some(rest) = l.strip_prefix("refresh-rate:") {
                if let Some(v) = rest.split_whitespace().next() {
                    if let Ok(f) = v.parse::<f64>() {
                        if (30.0..=240.0).contains(&f) {
                            return f.round() as u32;
                        }
                    }
                }
            }
        }
    }
    for p in ["/sys/class/display/mode", "/sys/class/graphics/fb0/mode"] {
        if let Ok(s) = std::fs::read_to_string(p) {
            if let Some(at) = s.split('@').nth(1) {
                if let Ok(f) = at.trim().parse::<f64>() {
                    if (30.0..=240.0).contains(&f) {
                        return f.round() as u32;
                    }
                }
            }
        }
    }
    0
}

fn load_config(path: &str) -> Config {
    let Ok(text) = fs::read_to_string(path) else {
        return Config::default();
    };
    parse_config(&text)
}

// ---------------- 采样：GPU busy ----------------

struct GpuBusy {
    direct_ok: Option<bool>,
    prev_busy: u64,
    prev_total: u64,
    ref_ms: u128,
    last_pct: i32,
    zero_cnt: u32,
    smooth: i32,
}

const GPU_DIRECT: &str = "/sys/class/kgsl/kgsl-3d0/gpu_busy_percentage";
const GPU_BUSY: &str = "/sys/class/kgsl/kgsl-3d0/gpubusy";
const GPU_DIFF_MIN_MS: u128 = 250;

impl GpuBusy {
    fn new() -> Self {
        GpuBusy {
            direct_ok: None,
            prev_busy: 0,
            prev_total: 0,
            ref_ms: 0,
            last_pct: -1,
            zero_cnt: 0,
            smooth: -1,
        }
    }

    fn smooth_pct(&mut self, pct: i32) -> i32 {
        if self.smooth < 0 {
            self.smooth = pct;
        } else {
            self.smooth = (self.smooth * 3 + pct + 2) / 4;
        }
        self.smooth
    }

    fn read(&mut self) -> i32 {
        // 1) 直读百分比节点
        if self.direct_ok != Some(false) {
            if let Ok(s) = fs::read_to_string(GPU_DIRECT) {
                if let Ok(v) = s.trim().parse::<i32>() {
                    if (0..=100).contains(&v) {
                        self.direct_ok = Some(true);
                        return self.smooth_pct(v);
                    }
                }
            }
            if self.direct_ok.is_none() {
                self.direct_ok = Some(false);
            }
        }
        // 2) gpubusy 差分（250ms 最小窗口；空闲归零语义）
        let Ok(s) = fs::read_to_string(GPU_BUSY) else {
            return -1;
        };
        let mut it = s.split_whitespace();
        let (Some(busy), Some(total)) = (it.next(), it.next()) else {
            return -1;
        };
        let (Ok(busy), Ok(total)) = (busy.parse::<u64>(), total.parse::<u64>()) else {
            return -1;
        };
        if total == 0 {
            // KGSL 空闲时两计数器一起归零：连续 3 次才算真空闲
            self.zero_cnt += 1;
            if self.zero_cnt >= 3 {
                self.prev_busy = 0;
                self.prev_total = 0;
                self.ref_ms = now_ms();
                self.last_pct = self.smooth_pct(0);
                return self.last_pct;
            }
            return self.last_pct;
        }
        self.zero_cnt = 0;
        let t = now_ms();
        let growing = total > self.prev_total;
        if self.ref_ms > 0 && self.prev_total > 0 && growing {
            // 窗口未满：沿用上次结果，不算短窗口差分
            if t.wrapping_sub(self.ref_ms) < GPU_DIFF_MIN_MS {
                return self.last_pct;
            }
        }
        let db = busy.saturating_sub(self.prev_busy) as f64;
        let dt = total.saturating_sub(self.prev_total) as f64;
        let pct = if dt > 0.0 { (db / dt * 100.0) as i32 } else { 0 };
        self.prev_busy = busy;
        self.prev_total = total;
        self.ref_ms = t;
        self.last_pct = self.smooth_pct(pct.clamp(0, 100));
        self.last_pct
    }
}

// ---------------- 采样：目标进程 CPU% ----------------

struct ProcCpu {
    prev_ticks: u64,
    prev_ms: u128,
    ncpu: u32,
    ncpu_ms: u128,
    // 全局模式（tid<=1）用：/proc/stat 首行的 total 与 idle+iowait 差分
    prev_total: u64,
    prev_idle: u64,
}

impl ProcCpu {
    fn new() -> Self {
        ProcCpu {
            prev_ticks: 0,
            prev_ms: 0,
            ncpu: 0,
            ncpu_ms: 0,
            prev_total: 0,
            prev_idle: 0,
        }
    }

    fn ncpu_online(&mut self) -> u32 {
        let t = now_ms();
        if self.ncpu > 0 && t.wrapping_sub(self.ncpu_ms) < 5000 {
            return self.ncpu;
        }
        let mut n = 0u32;
        if let Ok(stat) = fs::read_to_string("/proc/stat") {
            for line in stat.lines() {
                if line.starts_with("cpu") && line.len() > 3 {
                    if let Some(c) = line.as_bytes().get(3) {
                        if c.is_ascii_digit() {
                            n += 1;
                        }
                    }
                }
            }
        }
        self.ncpu = if n > 0 && n <= 64 { n } else { 1 };
        self.ncpu_ms = t;
        self.ncpu
    }

    /// utime+stime 差分，归一化到整机 0-100。读不到返回 -1（≠空闲）。
    ///
    /// pid<=1 表示全局模式（无目标应用）。旧实现直接返回 -1，结果全局模式下
    /// 完全没有 CPU 负载来源：GPU busy 读不到时 busy 恒为 -1，engage 永不触发，
    /// 模块等于没启动（2026-10-31 真机 PerfDog 数据佐证：整机 CPU 31-33%，
    /// FPS 仅 54-55 且与厂商默认几乎无差）。现在改为读 /proc/stat 整机非空闲占比。
    fn read(&mut self, pid: u32) -> i32 {
        if pid <= 1 {
            return self.read_system();
        }
        let Ok(stat) = fs::read_to_string(format!("/proc/{}/stat", pid)) else {
            return -1;
        };
        let Some(rp) = stat.rfind(')') else { return -1 };
        let rest = &stat[rp + 1..];
        let fields: Vec<&str> = rest.split_whitespace().collect();
        // ) 后：state(0) ppid(1) pgrp(2) session(3) tty(4) tpgid(5) flags(6)
        // minflt(7) cminflt(8) majflt(9) cmajflt(10) utime(11) stime(12)
        if fields.len() < 13 {
            return -1;
        }
        let (Ok(u), Ok(s)) = (fields[11].parse::<u64>(), fields[12].parse::<u64>()) else {
            return -1;
        };
        let ticks = u + s;
        let t = now_ms();
        if self.prev_ms == 0 {
            self.prev_ticks = ticks;
            self.prev_ms = t;
            return -1; // 首次调用无基准
        }
        let dt_ms = t.wrapping_sub(self.prev_ms);
        if dt_ms == 0 {
            return -1;
        }
        let dticks = ticks.saturating_sub(self.prev_ticks);
        self.prev_ticks = ticks;
        self.prev_ms = t;
        let ncpu = self.ncpu_online().max(1) as f64;
        // USER_HZ = 100 on Android
        let pct = (dticks as f64 * 1000.0 / (dt_ms as f64 * 100.0)) / ncpu * 100.0;
        pct.clamp(0.0, 100.0) as i32
    }

    /// 全局模式：/proc/stat 首行，整机非空闲占比（与 PerfDog 的 CPU Usage 同口径）。
    /// 字段：cpu user nice system idle iowait irq softirq steal ...
    fn read_system(&mut self) -> i32 {
        let Ok(stat) = fs::read_to_string("/proc/stat") else {
            return -1;
        };
        let Some(line) = stat.lines().next() else {
            return -1;
        };
        let mut it = line.split_whitespace();
        if it.next() != Some("cpu") {
            return -1;
        }
        let nums: Vec<u64> = it.filter_map(|x| x.parse::<u64>().ok()).collect();
        if nums.len() < 4 {
            return -1;
        }
        let total: u64 = nums.iter().sum();
        let idle = nums[3] + nums.get(4).copied().unwrap_or(0); // idle + iowait
        if self.prev_total == 0 {
            self.prev_total = total;
            self.prev_idle = idle;
            return -1;
        }
        let dt = total.saturating_sub(self.prev_total);
        let di = idle.saturating_sub(self.prev_idle);
        self.prev_total = total;
        self.prev_idle = idle;
        if dt == 0 {
            return -1;
        }
        (((dt - di) as f64 / dt as f64) * 100.0).clamp(0.0, 100.0) as i32
    }
}

// ---------------- 目标进程 ----------------

/// IFAS 模式的性能档位（对应配置 LEVEL 1-4）：
/// (BUSY_HIGH, BUSY_LOW, RELEASE_CONFIRM, COOLDOWN_MS)
/// 1 性能优先 / 2 均衡 / 3 轻度节能 / 4 明显节能
///
/// 注意：这是 IFAS 的负载阈值档位，与 `engine::LEVELS`（FAS / sf_compat 的
/// 0-5 百分比档位）是两套体系，配置 LEVEL 只影响 IFAS 模式。
const IFAS_LEVEL_PARAMS: [(i32, i32, u32, u64); 4] = [
    (20, 10, 8, 600),
    (25, 10, 6, 600),
    (32, 12, 4, 800),
    (40, 15, 3, 1000),
];

/// 找目标进程，同时返回命中的包名（用于查应用档位）
fn find_pid_and_pkg(name: &str) -> (u32, String) {
    let Ok(rd) = fs::read_dir("/proc") else { return (0, String::new()) };
    for e in rd.flatten() {
        let fname = e.file_name().to_string_lossy().to_string();
        if fname.is_empty() || !fname.as_bytes()[0].is_ascii_digit() {
            continue;
        }
        let Ok(cmd) = fs::read_to_string(format!("/proc/{}/cmdline", fname)) else { continue };
        let first = cmd.split('\0').next().unwrap_or("");
        let base = first.rsplit('/').next().unwrap_or("");
        if base == name {
            return (fname.parse().unwrap_or(0), name.to_string());
        }
        if let Some(prefix) = base.strip_prefix(name) {
            if prefix.starts_with(':') {
                return (fname.parse().unwrap_or(0), name.to_string());
            }
        }
    }
    (0, String::new())
}

// ---------------- state.json ----------------

// ---------------- 主循环 ----------------

struct Stats {
    frames: u64,
    events: u64,
    engage_cnt: u64,
    release_cnt: u64,
}

/// 应用档位并同步 guard 目标（run_fas / run_sf_compat 共用）。
/// GPU 频率：Adreno kgsl 优先，取不到返回 "?"
fn run_fas(cfg: &Config) -> i32 {
    let mut d = frame_loop::FasDecider::new(cfg);
    frame_loop::run(cfg, &mut d, &STOP)
}


// ---------------- SF 兼容模式：6.6/6.12 用户态替代 ----------------

/// 内核无 SF 通道（0x4040672d）时的用户态等价实现：
/// dumpsys 帧间隔 → jank 比例 → 三档基础频率直写（对齐内核 SF 策略语义）。
fn run_sf_compat(cfg: &Config) -> i32 {
    let mut d = frame_loop::SfCompatDecider::new(cfg);
    frame_loop::run(cfg, &mut d, &STOP)
}

fn cmd_run() -> i32 {
    // 防双实例：pidfile 里的进程还活着就直接退出。
    // service.sh 与 watchdog 可能同时拉起，双实例会重复投递事件。
    let my_pid = unsafe { getpid() };
    if let Ok(s) = fs::read_to_string(PID_PATH) {
        if let Ok(pid) = s.trim().parse::<i32>() {
            if pid > 0 && pid != my_pid && unsafe { kill(pid, 0) } == 0 {
                eprintln!("fxd 已在运行 (pid={})", pid);
                return 0;
            }
        }
    }
    let _ = fs::write(PID_PATH, my_pid.to_string());
    unsafe {
        signal(SIGTERM, on_signal);
        signal(SIGINT, on_signal);
        signal(SIGUSR1, on_usr1);
    }
    let _ = fs::create_dir_all(format!("{}/log", DATA_DIR));
    let _ = fs::create_dir_all(format!("{}/backup", DATA_DIR));

    let conf_path = format!("{}/findingx.conf", DATA_DIR);
    let mut cfg = load_config(&conf_path);
    // TARGET_FPS=0：自动检测屏幕刷新率（失败回落 60）
    if cfg.target_fps == 0 {
        let r = detect_refresh_rate();
        cfg.target_fps = if r > 0 { r } else { 60 };
        logf(&format!("config: TARGET_FPS=0 自动检测刷新率 → {}", cfg.target_fps));
    }
    logf(&format!("fxd 启动 v{}（fps={} sample={}ms）", env!("CARGO_PKG_VERSION"), cfg.target_fps, cfg.sample_ms));

    if !cfg.enabled {
        logf("ENABLED=0，守护退出（不修改任何内核状态）");
        return 0;
    }

    // FAS 模式：帧时间直控（放弃 IFAS 决策），cpufreq 百分比直写
    if cfg.fas_mode {
        logf("mode: FAS（帧时间直控，IFAS 决策停用）");
        let rc = run_fas(&cfg);
        let _ = fs::remove_file(PID_PATH);
        return rc;
    }

    params::prepare(&cfg);
    gfrc::apply(&cfg);

    // 打开设备
    let dev: Option<std::fs::File> = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(DEV_PATH)
        .ok();
    let fd = match &dev {
        Some(f) => f.as_raw_fd(),
        None => {
            logf(&format!("dev_open: {} 打不开（IFAS 引擎空转）", DEV_PATH));
            -1
        }
    };

    let mut gpu = GpuBusy::new();
    let mut pcpu = ProcCpu::new();
    // thermal HAL 的 SoC 温度：独立线程每 5s 调一次 dumpsys，
    // 避免几百毫秒的进程调用卡住 16ms 的帧投递节奏。
    // 启动后先等 30 秒：boot 早期 system_server 未就绪，dumpsys 会卡在
    // binder 上，此时反复调用会堆积进程并拖慢启动（软重启卡死的根因）。
    let hal_temp = Arc::new(HalTemp::new());
    {
        let h = hal_temp.clone();
        thread::spawn(move || {
            sleep(Duration::from_secs(15));
            let mut fails: u32 = 0;
            loop {
                let (v, is_soc) = read_hal_soc_temp();
                h.store(v, is_soc);
                if v > 0 {
                    fails = 0;
                } else {
                    fails = fails.saturating_add(1);
                }
                // 连续失败退避到 60s：在不支持 / 被裁剪的 ROM 上不要反复起进程
                let wait = if fails >= 3 { 30 } else { 3 };
                sleep(Duration::from_secs(wait));
            }
        });
    }
    let mut thermal = Thermal::new(hal_temp.clone());

    // EAS 联动：engage 时提升 top-app uclamp/schedtune，release 还原
    let eas = EasSync::probe();
    let mut soft_aff = SoftAffinity::new();
    if eas.probed {
        logf(&format!("eas: 联动节点 {}", eas.describe()));
        if eas.residue_fixed > 0 {
            logf(&format!(
                "eas: 修正上次残留 {} 个节点（原值基线 0）",
                eas.residue_fixed
            ));
        }
    } else {
        logf("eas: 未发现 uclamp/schedtune 节点，联动跳过");
    }

    let mut engaged = false;
    let mut tid: u32 = 1; // 全局模式：tid=1 稳定标识
    let mut cur_pkg = String::new(); // 当前命中的目标包名（查应用档位）
    let mut scan_due = Instant::now();
    let mut low_cnt: u32 = 0;
    let mut last_release: Option<Instant> = None;
    let mut busy: i32 = -1;
    let mut bg: i32 = -1;
    let mut bc: i32 = -1;
    let mut temp_c: i32;
    let mut sample_due = Instant::now();
    // 目标进程是否在前台（全局模式 / 未配置 TARGET_APPS 时恒真）
    let mut fg_active = cfg.target_apps.is_empty();
    let mut stats = Stats { frames: 0, events: 0, engage_cnt: 0, release_cnt: 0 };
    let mut cfg_reload_due = Instant::now();
    let mut state_due = Instant::now();
    let mut sf_fail_cnt: u32 = 0;
    let mut sf_next_probe = Instant::now();
    let mut switch_to_sf_compat = false;

    let ident = cfg.ident;

    // 内核策略：配置里 auto 时按 /proc/sys/kernel/osrelease 现场识别。
    // 6.6 / 6.12 的 ifas 只有 40 字节包；6.18 才多出 SF（0x4040672d）。
    let kernel = detect_kernel();
    let profile: String = profile_of(&kernel, &cfg.kernel_profile);
    logf(&format!(
        "kernel: {}（策略 {}，SF {}）",
        if kernel.is_empty() { "未知" } else { kernel.as_str() },
        if profile.is_empty() { "未知" } else { profile.as_str() },
        if profile == "6.18" { "可用" } else { "关闭" }
    ));

    // engage：显式登记 buffer（api=1）；反汇编结论 §4
    let engage = |fd: i32, tid: u32| -> bool {
        ioctl_pkg(fd, CMD_CONNECT, tid, 1, ident)
    };
    // disengage：gpu_end + cpu 收尾，然后 connect(api=0) → 内核 do_maxfreq_release
    let disengage = |fd: i32, tid: u32, gpu_events: bool| -> bool {
        let mut ok = true;
        if gpu_events
            && !ioctl_pkg(fd, CMD_GPU, tid, 0, ident) {
                ok = false;
            }
        if !ioctl_pkg(fd, CMD_CPU, tid, 0, ident) {
            ok = false;
        }
        if !ioctl_pkg(fd, CMD_CONNECT, tid, 0, ident) {
            ok = false;
        }
        ok
    };

    loop {
        if STOP.load(Ordering::SeqCst) {
            break;
        }
        if switch_to_sf_compat {
            break;
        }
        // SIGUSR1：配置刚保存，立即重载（格式与 5s 轮询一致）
        if RELOAD.swap(false, Ordering::SeqCst) {
            let nc = load_config(&conf_path);
            if nc.target_fps != cfg.target_fps {
                logf(&format!("config: fps {} -> {}（热重载）", cfg.target_fps, nc.target_fps));
                let _ = write_str(&param_path("fixed_target_fps"), &nc.target_fps.to_string());
            }
            cfg = nc;
            logf("config: SIGUSR1 热重载完成");
        }

        // 配置热重载（5s）
        if Instant::now() >= cfg_reload_due {
            cfg_reload_due = Instant::now() + Duration::from_secs(5);
            let nc = load_config(&conf_path);
            if nc.target_fps != cfg.target_fps {
                logf(&format!("config: fps {} -> {}", cfg.target_fps, nc.target_fps));
                // 帧率联动：内核 fixed_target_fps 同步跟随
                let _ = write_str(&param_path("fixed_target_fps"), &nc.target_fps.to_string());
            }
            cfg = nc;
            // ifas_enable 守护：内核 25 项防泄漏或其它模块可能把它重置为 0；
            // 一旦为 0，整个 IFAS 策略停摆（投递的事件全部无效）。
            let cur = fs::read_to_string(param_path("ifas_enable")).unwrap_or_default();
            if cur.trim() != "1"
                && write_str(&param_path("ifas_enable"), "1") {
                    logf(&format!("params: ifas_enable 被重置为 [{}]，已重新置 1", cur.trim()));
                }
        }

        // 目标扫描
        if !cfg.target_apps.is_empty() && Instant::now() >= scan_due {
            scan_due = Instant::now() + Duration::from_millis(cfg.scan_ms);
            let mut found: u32 = 0;
            let mut found_pkg = String::new();
            for name in &cfg.target_apps {
                let (p, pk) = find_pid_and_pkg(name);
                if p > 0 {
                    found = p;
                    found_pkg = pk;
                    break;
                }
            }
            // 前台校验（4.1.01）：进程存在但切到后台时不投递
            let fg = if found > 0 {
                sampler::foreground_pkg()
            } else {
                None
            };
            let is_fg = cfg.target_apps.is_empty()
                || (found > 0
                    && fg.as_deref().is_some_and(|f| {
                        f == found_pkg.as_str() || f.starts_with(&format!("{}.", found_pkg))
                    }));
            if found > 0 && !is_fg && fg_active {
                logf(&format!(
                    "target: {} 不在前台（前台 {}），暂停投递",
                    found_pkg,
                    fg.clone().unwrap_or_else(|| "?".into())
                ));
            } else if found > 0 && is_fg && !fg_active {
                logf(&format!("target: {} 回到前台", found_pkg));
            }
            fg_active = is_fg;

            if found > 0 && found != tid {
                if engaged && fd >= 0 {
                    // 换目标：先完整释放旧 buffer（旧 tid）
                    disengage(fd, tid, cfg.enable_gpu_events);
                    engaged = false;
                    stats.release_cnt += 1;
                    if cfg.eas_sync {
                        eas.restore();
                    }
                    if cfg.affinity_mode != 0 {
                        soft_aff.restore();
                    }
                }
                tid = found;
                cur_pkg = found_pkg;
                logf(&format!("target: tid={}（{}，档位 {}）", tid, cur_pkg, app_level(&cfg, &cur_pkg)));
            } else if found == 0 && tid != 1 {
                // 目标消失
                if engaged && fd >= 0 {
                    disengage(fd, tid, cfg.enable_gpu_events);
                    engaged = false;
                    stats.release_cnt += 1;
                    logf("release: 目标进程退出");
                    if cfg.eas_sync {
                        eas.restore();
                    }
                    if cfg.affinity_mode != 0 {
                        soft_aff.restore();
                    }
                }
                tid = 1;
                cur_pkg.clear();
            }
        }

        // 采样（按 SAMPLE_MS 节流；4.1.01 起配置真正生效）
        if Instant::now() >= sample_due {
            sample_due = Instant::now() + Duration::from_millis(cfg.sample_ms.max(1));
            bg = gpu.read();
            bc = pcpu.read(tid);
            if bg < 0 && bc < 0 {
                sleep(Duration::from_millis(200));
                continue;
            }
            busy = if bg < 0 {
                bc
            } else if bc < 0 {
                bg
            } else {
                bg.max(bc)
            };
        }

        // 温度
        temp_c = thermal.read();

        // 性能档位：当前目标应用优先，否则用全局档位
        let (eff_high, eff_low, eff_confirm, eff_cooldown) =
            IFAS_LEVEL_PARAMS[(app_level(&cfg, &cur_pkg) - 1) as usize];

        // 释放确认计数
        if busy <= eff_low {
            low_cnt += 1;
        } else {
            low_cnt = 0;
        }

        // 状态转移
        if engaged {
            let should_release = decide::should_release(
                cfg.target_apps.is_empty(),
                tid,
                fg_active,
                busy,
                eff_low,
                low_cnt,
                eff_confirm,
            );
            if should_release && fd >= 0 {
                disengage(fd, tid, cfg.enable_gpu_events);
                engaged = false;
                stats.release_cnt += 1;
                last_release = Some(Instant::now());
                if cfg.eas_sync {
                    eas.restore();
                }
                if cfg.affinity_mode != 0 {
                    soft_aff.restore();
                }
                if !cfg.target_apps.is_empty() && tid == 1 {
                    logf("release: 目标应用不在前台");
                } else {
                    logf(&format!("release: busy={}% 连续{}拍", busy, low_cnt));
                }
            }
        } else if fd >= 0
            && decide::should_engage(
                cfg.target_apps.is_empty(),
                tid,
                fg_active,
                busy,
                eff_high,
                last_release
                    .is_none_or(|t| t.elapsed() >= Duration::from_millis(eff_cooldown)),
            )
        {
            if engage(fd, tid) {
                engaged = true;
                stats.engage_cnt += 1;
                logf(&format!("engage: tid={} busy={}%（gpu={} cpu={}）", tid, busy, bg, bc));
                if cfg.eas_sync {
                    let n = eas.boost();
                    if n > 0 {
                        logf(&format!("eas: 提升 top-app 调度下限（{} 个节点）", n));
                    }
                }
                if cfg.affinity_mode != 0 {
                    soft_aff.boost(tid);
                }
            } else {
                logf("engage: connect 失败（dev 不可用？）");
            }
        }

        // 帧节奏投递（engaged 期间：每帧 start → 等帧周期 → end + cpu）
        if engaged && fd >= 0 {
            // 每次循环重算：TARGET_FPS 支持 5s 热重载
            let frame_period =
                Duration::from_nanos(1_000_000_000u64 / (cfg.target_fps.max(1)) as u64);
            let t0 = Instant::now();
            if cfg.enable_gpu_events {
                if ioctl_pkg(fd, CMD_GPU, tid, 1, ident) {
                    stats.events += 1;
                }
                // 等待帧预算：让 (end-start) ≈ 帧周期 = 内核眼中的帧时长
                let target = t0 + frame_period;
                if target > Instant::now() {
                    sleep(target - Instant::now());
                }
                if ioctl_pkg(fd, CMD_GPU, tid, 0, ident) {
                    stats.events += 1;
                }
            } else {
                // CPU-only：事件间隔即帧时长
                let target = t0 + frame_period;
                if target > Instant::now() {
                    sleep(target - Instant::now());
                }
            }
            if ioctl_pkg(fd, CMD_CPU, tid, 0, ident) {
                stats.events += 1;
            }
            // SF 通道（4.0.04 起不再按内核版本门控）：所有内核都尝试发送。
            // 旧内核 ifas 没有 0x4040672d，调用返回 -1；连续失败后自动降级为
            // 每 60s 探测一次，CPU/GPU 通道不受影响。
            if Instant::now() >= sf_next_probe {
                let frame_ns = (1_000_000_000u64 / cfg.target_fps.max(1) as u64) as u32;
                if ioctl_sf(fd, tid, frame_ns) {
                    if sf_fail_cnt > 0 {
                        logf(&format!("sf: 通道恢复（此前连续失败 {} 次）", sf_fail_cnt));
                    }
                    sf_fail_cnt = 0;
                    stats.events += 1;
                } else {
                    sf_fail_cnt += 1;
                    if sf_fail_cnt == 1 {
                        logf("sf: SF ioctl 失败（当前内核可能无 0x4040672d），继续探测");
                    } else if sf_fail_cnt >= 3 {
                        if cfg.sf_compat != 0 {
                            logf("sf: 连续 3 次失败，启用用户态 SF 兼容模式（sf_compat）");
                            switch_to_sf_compat = true;
                        } else {
                            logf("sf: 连续 3 次失败，暂停 SF 发送 60s（CPU/GPU 通道不受影响）");
                            sf_fail_cnt = 0;
                            sf_next_probe = Instant::now() + Duration::from_secs(60);
                        }
                    }
                }
            }
            // 帧计数：engaged 期间每次循环计一帧（与 GPU 开关解耦；
            // 之前只在 GPU 帧对分支里 +1，默认关闭 GPU 事件时恒为 0）
            stats.frames += 1;
        } else {
            // 空闲：按 SAMPLE_MS 轮询（下限 16ms，避免 1ms 配置导致 busy loop）
            sleep(Duration::from_millis(cfg.sample_ms.clamp(16, 200)));
        }

        // state.json（1s 一次）
        // 注意：这里不放 "fps"。用户态拿不到真实渲染帧率（那需要 hook libgui，
        // 属 fas-rs 那类 eBPF/zygisk 方案）。旧版曾把 cfg.target_fps 写进
        // "fps" 字段，前端画成曲线，读起来像"实测 60 帧"——那是造假。
        if Instant::now() >= state_due {
            state_due = Instant::now() + Duration::from_secs(1);
            let s = format!(
                "{{\"engaged\":{},\"tid\":{},\"busy\":{},\"temp\":{},\"overTemp\":{},\"ceilingLow\":{},\"frames\":{},\"events\":{},\"engages\":{},\"releases\":{},\"dev\":{},\"kernel\":\"{}\",\"kernelProfile\":\"{}\"}}",
                engaged,
                tid,
                busy,
                temp_c,
                false,
                false,
                stats.frames,
                stats.events,
                stats.engage_cnt,
                stats.release_cnt,
                fd >= 0,
                kernel,
                profile_of(&kernel, &cfg.kernel_profile)
            );
            write_state(&s);
        }
    }

    // ---- 退出清理：全量还原 ----
    logf("fxd 退出：开始还原");
    if engaged && fd >= 0 {
        disengage(fd, tid, cfg.enable_gpu_events);
        logf("release: 退出前归还（connect api=0 → do_maxfreq_release）");
    }
    if cfg.eas_sync {
        eas.restore();
    }
    if cfg.affinity_mode != 0 {
        soft_aff.restore();
    }
    drop(dev);
    params::restore_all();
    gfrc::restore();
    write_state("{\"engaged\":false,\"exited\":true}");
    logf("fxd 退出：还原完成");
    if switch_to_sf_compat {
        let rc = run_sf_compat(&cfg);
        let _ = fs::remove_file(PID_PATH);
        return rc;
    }
    0
}

// ---------------- 子命令 ----------------

fn cmd_status() -> i32 {
    let running = fs::read_to_string(PID_PATH)
        .ok()
        .and_then(|s| s.trim().parse::<u32>().ok())
        .map(|pid| {
            fs::metadata(format!("/proc/{}", pid)).is_ok()
        })
        .unwrap_or(false);
    println!("fxd v{}", env!("CARGO_PKG_VERSION"));
    println!("running: {}", running);
    let conf = load_config(&format!("{}/findingx.conf", DATA_DIR));
    println!("sideload: {}", conf.sideload);
    let ie = fs::read_to_string(param_path("ifas_enable")).unwrap_or_else(|_| "?".into());
    let egp = fs::read_to_string(param_path("enable_gpu_policy")).unwrap_or_else(|_| "?".into());
    println!("ifas_enable: {}", ie.trim());
    println!("enable_gpu_policy: {}", egp.trim());
    println!("dev: {}", if fs::metadata(DEV_PATH).is_ok() { "present" } else { "absent" });
    match fs::read_to_string(STATE_PATH) {
        Ok(s) => println!("state: {}", s.trim()),
        Err(_) => println!("state: (none)"),
    }
    0
}

fn cmd_recover() -> i32 {
    let mut n = 0;
    if fs::metadata(params::PARAMS_BAK).is_ok() {
        n += params::restore_bak() as u32;
    }
    if n > 0 {
        println!("已还原 {} 项（详见 {}）", n, LOG_PATH);
    } else {
        println!("没有需要恢复的备份");
    }
    0
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let cmd = args.get(1).map(|s| s.as_str()).unwrap_or("");
    let code = match cmd {
        "run" => cmd_run(),
        "status" => cmd_status(),
        "recover" => cmd_recover(),
        "version" | "-v" => {
            println!("fxd {}", env!("CARGO_PKG_VERSION"));
            0
        }
        _ => {
            eprintln!("用法: fxd run|status|recover|version");
            2
        }
    };
    std::process::exit(code);
}
