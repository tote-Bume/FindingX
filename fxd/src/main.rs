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
use std::io::Write;
use std::os::unix::io::AsRawFd;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, Ordering};
use std::sync::Arc;
use std::thread;
use std::thread::sleep;
use std::time::{Duration, Instant};
use fxd::rules::{app_level, parse_config, profile_of, Config};
use fxd::engine;
use fxd::sampler;
use fxd::sf_compat;
use fxd::guard::Guard;
use fxd::writer::CpuWriter;
use std::path::Path;

// ---------------- 常量 ----------------

const DEV_PATH: &str = "/proc/perfmgr/perf_ioctl";
const PARAM_DIR: &str = "/sys/module/ifas/parameters";
const SYSFS_IFAS: &str = "/sys/kernel/ifas";
const DATA_DIR: &str = "/data/adb/findingx";
const LOG_PATH: &str = "/data/adb/findingx/log/fxd.log";
const STATE_PATH: &str = "/data/adb/findingx/state.json";
const PID_PATH: &str = "/data/adb/findingx/fxd.pid";
const PARAMS_BAK: &str = "/data/adb/findingx/backup/params.bak";
const CEIL_BAK: &str = "/data/adb/findingx/backup/ceiling.bak";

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

/// 配置保存后由 webui.sh 发 SIGUSR1：立即重载，不等 5s 轮询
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
// 旧 ko 没有这个命令，会返回 -1，所以默认关闭（ENABLE_SF_IOCTL=0）。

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
fn detect_kernel() -> String {
    let rel = fs::read_to_string("/proc/sys/kernel/osrelease").unwrap_or_default();
    let rel = rel.trim();
    let mut it = rel.split('.');
    let major = it.next().unwrap_or("");
    let minor = it.next().unwrap_or("");
    if major.is_empty() || minor.is_empty() {
        String::new()
    } else {
        format!("{}.{}", major, minor)
    }
}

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

// ---------------- 日志 ----------------
// 不再分级：等级开关对使用者没有实际用处（要么看要么不看），
// 却让人误以为调高等级能得到更多信息。现在一律写入。

fn logf(msg: &str) {
    // 日志轮转：超过 512KB 时截断保留后半段，避免长期运行把 /data 写满
    const LOG_MAX_BYTES: u64 = 512 * 1024;
    if let Ok(md) = fs::metadata(LOG_PATH) {
        if md.len() > LOG_MAX_BYTES {
            if let Ok(data) = fs::read(LOG_PATH) {
                let keep = &data[data.len() / 2..];
                let _ = fs::write(LOG_PATH, keep);
            }
        }
    }
    if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(LOG_PATH) {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        // 秒级时间戳（无 libc localtime；模块日志有 date 前缀即可读）
        let _ = writeln!(f, "[{}:{}] {}", now / 3600 % 24, now / 60 % 60, msg);
    }
}

// ---------------- sysfs 小工具 ----------------

fn read_i64(path: &str) -> Option<i64> {
    fs::read_to_string(path).ok()?.trim().parse::<i64>().ok()
}

fn read_u64(path: &str) -> Option<u64> {
    fs::read_to_string(path).ok()?.trim().parse::<u64>().ok()
}

fn write_str(path: &str, val: &str) -> bool {
    match fs::write(path, val) {
        Ok(()) => true,
        Err(_) => false,
    }
}

fn param_path(name: &str) -> String {
    format!("{}/{}", PARAM_DIR, name)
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

fn now_ms() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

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
        self.last_pct = self.smooth_pct(pct.clamp(0, 100) as i32);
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

// ---------------- thermal HAL（TYPE_SOC） ----------------
//
// framework.jar 的 android.os.Temperature 定义了 TYPE_SOC（=7），但
// HardwarePropertiesManager.DeviceTemperatureType 只有 CPU/GPU/SKIN/BATTERY，
// 没有 SOC —— 系统 API 拿不到 SoC 温度，它只存在于 thermal HAL。
// sysfs 的 thermal_zone 名是厂商自定义的，只能猜。
// 因此这里优先读 `dumpsys thermalservice` 里 HAL 返回的 SoC 项（mType=7），
// sysfs 作为回退。dumpsys 一次可能几百毫秒，必须放独立线程，
// 否则会卡住 16ms 的帧投递节奏。

struct HalTemp {
    val: AtomicI32,
    ts_ms: AtomicU64,
    is_soc: AtomicBool,   // true = HAL 的 TYPE_SOC，false = CPU 兜底
}

impl HalTemp {
    fn new() -> Self {
        HalTemp {
            val: AtomicI32::new(-1),
            ts_ms: AtomicU64::new(0),
            is_soc: AtomicBool::new(false),
        }
    }

    fn store(&self, v: i32, soc: bool) {
        if v > 0 && v <= 150 {
            self.val.store(v, Ordering::Relaxed);
            self.ts_ms.store(now_ms() as u64, Ordering::Relaxed);
            self.is_soc.store(soc, Ordering::Relaxed);
        }
    }

    fn is_soc(&self) -> bool {
        self.is_soc.load(Ordering::Relaxed)
    }

    /// 15 秒内更新过才算可用，避免 dumpsys 偶发失败导致温度源来回切换
    fn get(&self) -> i32 {
        let ts = self.ts_ms.load(Ordering::Relaxed) as u128;
        if ts == 0 || now_ms().wrapping_sub(ts) > 15_000 {
            return -1;
        }
        self.val.load(Ordering::Relaxed)
    }
}

fn field_of<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    let i = line.find(key)? + key.len();
    let rest = &line[i..];
    let end = rest.find(|c: char| c == ',' || c == '}').unwrap_or(rest.len());
    Some(rest[..end].trim())
}

/// 从 `dumpsys thermalservice` 的输出里取 HAL 温度。
/// 形如：Temperature{mValue=36.2, mType=7, mName=SOC, mStatus=0}
///
/// 依据 framework.jar：`android.os.Temperature.TYPE_SOC = 7`，
/// 但 `HardwarePropertiesManager` 只暴露 CPU/GPU/SKIN/BATTERY —— 很多设备
/// 的 HAL 根本不报 SOC。所以这里：
///   1) 有 TYPE_SOC（或名字含 soc）就用它；
///   2) 没有就取 TYPE_CPU（mType=0）的最大值兜底 —— CPU 与 SoC 同封装，
///      比 sysfs 里猜 zone 名更接近真实；
///   3) 返回 (温度, 是否 SOC)。
///
/// 用 `timeout 3` 包一层：boot 早期 / 软重启期间 system_server 还没就绪，
/// dumpsys 会阻塞在 binder 上。没有超时的话，线程会一直挂起，
/// 而且每 5s 再起一个，进程越堆越多——这是软重启卡死的主要嫌疑。
fn read_hal_soc_temp() -> (i32, bool) {
    let out = std::process::Command::new("timeout")
        .arg("3")
        .arg("dumpsys")
        .arg("thermalservice")
        .output()
        .or_else(|_| {
            // 没有 timeout 命令（极少数 ROM）就退回直接调用
            std::process::Command::new("dumpsys")
                .arg("thermalservice")
                .output()
        });
    let Ok(out) = out else { return (-1, false) };
    if !out.status.success() {
        return (-1, false);
    }
    let s = String::from_utf8_lossy(&out.stdout);
    let mut soc = -1i32;
    let mut cpu = -1i32;
    for line in s.lines() {
        let l = line.trim();
        if !l.contains("Temperature{") {
            continue;
        }
        let ty = field_of(l, "mType=").and_then(|v| v.parse::<i32>().ok());
        let low = l.to_ascii_lowercase();
        let is_soc = ty == Some(7) || low.contains("soc");
        let is_cpu = ty == Some(0) || low.contains("cpu");
        if let Some(v) = field_of(l, "mValue=").and_then(|v| v.parse::<f64>().ok()) {
            if v > 0.0 && v < 150.0 {
                let iv = v.round() as i32;
                if is_soc && iv > soc {
                    soc = iv;
                }
                if is_cpu && iv > cpu {
                    cpu = iv;
                }
            }
        }
    }
    if soc > 0 {
        (soc, true)
    } else if cpu > 0 {
        (cpu, false)
    } else {
        (-1, false)
    }
}

// ---------------- 温度：多 zone 最大值 + 速率限制 ----------------

struct TempZone {
    path: String,
    score: i32,   // soc=10, cpu=6, gpu=3（temp_zone_score）
    val: i32,
    ns: u128,
}

struct Thermal {
    zones: Vec<TempZone>,
    probed: bool,
    last_ms: u128,
    cached: i32,
    hal: Arc<HalTemp>,
    src: &'static str,   // "hal" | "sysfs" | "none"，写进 state.json 供 UI 展示
}

const TEMP_MAX_RISE_CPS: f64 = 4.0;
const TEMP_MAX_FALL_CPS: f64 = 12.0;
const TEMP_MAX_ZONES: usize = 8;

fn temp_zone_score(t: &str) -> i32 {
    let t = t.to_ascii_lowercase();
    // trip point 是硬件跳变阈值（恒 105℃ 之类），不是实时温度；
    // llc 是缓存温度，也不是 CPU 负载温度——两者混进来会把读数顶到 100℃+，
    // 真机上实测 socd=60℃ 被 cpu-hw-trip=105℃ 顶掉，门控因此误触发。
    if t.contains("trip") || t.contains("llc") {
        return 0;
    }
    // 明确不是 SoC 的传感器（framework/services jar 里这些是独立温度源：
    // 电池、皮肤、USB、功放、充电、调制解调器、显示）
    if t.contains("battery")
        || t.contains("skin")
        || t.contains("usb")
        || t.contains("pa_therm")
        || t.contains("pa-therm")
        || t.contains("charger")
        || t.contains("modem")
        || t.contains("display")
        || t.contains("vbat")
        || t.contains("bcl")
    {
        return 0;
    }
    // 分层：soc 单独一组，其次 cpu 簇，最后 gpu（gpu 是 SoC 的一部分，仅作兜底）
    if t.contains("soc") {
        return 10;
    }
    if t.contains("cpuss") || t.contains("apc") || t.contains("cpu") {
        return 6;
    }
    if t.contains("gpu") {
        return 3;
    }
    0
}

fn temp_read_one(path: &str) -> i32 {
    let Some(mut v) = read_i64(path) else { return -1 };
    if v <= 0 {
        return -1;
    }
    // 单位不统一，必须按值域判断：
    //   毫摄氏度（50000 = 50℃）、0.1℃（500 = 50℃）、摄氏度（50 = 50℃）
    // 旧实现只处理 v>1000 /1000 一种，把 0.1℃ 单位的 500 当成 500℃ 后丢弃，
    // 表现为部分机型“读不到温度”或只读到大核温度。
    if v > 150 {
        let milli = v / 1000;
        if (1..=150).contains(&milli) {
            v = milli;
        } else {
            let deci = v / 100;
            if (1..=150).contains(&deci) {
                v = deci;
            } else {
                return -1;
            }
        }
    }
    // 跳闸阈值 zone（cpu-hw-trip-*、cpu-1-1-1 等）恒为 105℃，名字不一定含 trip，
    // 只能按值域判断：真实手机 SoC 温度不会长时间高于 100℃，>100 一律丢弃。
    if v <= 0 || v > 100 {
        return -1;
    }
    v as i32
}

impl Thermal {
    fn new(hal: Arc<HalTemp>) -> Self {
        Thermal {
            zones: Vec::new(),
            probed: false,
            last_ms: 0,
            cached: -1,
            hal,
            src: "none",
        }
    }

    fn probe(&mut self) {
        self.probed = true;
        self.zones.clear();
        let Ok(rd) = fs::read_dir("/sys/class/thermal") else { return };
        let mut cand: Vec<(i32, String, String)> = Vec::new();
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if !name.starts_with("thermal_zone") {
                continue;
            }
            let temp_path = format!("/sys/class/thermal/{}/temp", name);
            if temp_read_one(&temp_path) < 0 {
                continue;
            }
            let type_path = format!("/sys/class/thermal/{}/type", name);
            let ty = fs::read_to_string(&type_path)
                .unwrap_or_default()
                .trim()
                .to_string();
            let score = temp_zone_score(&ty);
            if score <= 0 {
                continue;
            }
            cand.push((score, temp_path, ty));
        }
        cand.sort_by(|a, b| b.0.cmp(&a.0));
        // 不再只保留最高分组：CPU 温度取所有 CPU/SoC 类 zone 的最大值
        // （vtools 的做法）。GPU 仅作兜底，见 read()。
        let mut names: Vec<String> = Vec::new();
        for (score, p, ty) in cand.iter().take(TEMP_MAX_ZONES) {
            self.zones.push(TempZone { path: p.clone(), score: *score, val: -1, ns: 0 });
            names.push(ty.clone());
        }
        if self.zones.is_empty() {
            logf("thermal: 未找到可识别的 CPU/SoC thermal zone，温度门控停用");
        } else {
            // 打印所有可用 zone（type=读数），真机上可与 vtools 逐项对照
            let mut all: Vec<String> = Vec::new();
            for (_, p, ty) in cand.iter() {
                all.push(format!("{}={}℃", ty, temp_read_one(p)));
            }
            logf(&format!("thermal: 钉住 {} 个 zone（{}）；全部：{}",
                self.zones.len(), names.join(","), all.join(" ")));
        }
    }

    fn read(&mut self) -> i32 {
        let t = now_ms();
        if self.last_ms > 0 && t.wrapping_sub(self.last_ms) < 300 {
            return self.cached;
        }
        self.last_ms = t;

        // 1) sysfs 优先（与 vtools 一致）。
        //    vtools 直接读 /sys/class/thermal/thermal_zone*/{type,temp}，
        //    取所有 CPU 类 zone 的最大值；HAL 的口径在不同 ROM 上不一致，
        //    它只作最后兜底。
        if !self.probed || self.zones.is_empty() {
            self.probe();
        }
        if !self.zones.is_empty() {
            let mut soc_max = -1;
            let mut cpu_max = -1;
            let mut gpu_max = -1;
            let mut alive = 0;
            for z in self.zones.iter_mut() {
                let raw = temp_read_one(&z.path);
                if raw < 0 {
                    z.val = -1;
                    continue;
                }
                alive += 1;
                if z.val < 0 || z.ns == 0 {
                    z.val = raw;
                    z.ns = t;
                } else {
                    let dt = (t.wrapping_sub(z.ns)) as f64 / 1000.0;
                    let dt = if dt <= 0.0 { 0.5 } else { dt };
                    let mut delta = (raw - z.val) as f64;
                    if delta > TEMP_MAX_RISE_CPS * dt {
                        delta = TEMP_MAX_RISE_CPS * dt;
                    }
                    if delta < -TEMP_MAX_FALL_CPS * dt {
                        delta = -TEMP_MAX_FALL_CPS * dt;
                    }
                    z.val += delta.round() as i32;
                    z.ns = t;
                }
                if z.score >= 10 {
                    if z.val > soc_max {
                        soc_max = z.val;
                    }
                } else if z.score >= 6 {
                    if z.val > cpu_max {
                        cpu_max = z.val;
                    }
                } else if z.val > gpu_max {
                    gpu_max = z.val;
                }
            }
            if alive == 0 {
                self.probed = false;
                self.zones.clear();
            } else {
                if soc_max > 0 {
                    if self.src != "sysfs-soc" {
                        logf(&format!("thermal: sysfs SoC 温度 {}℃", soc_max));
                        self.src = "sysfs-soc";
                    }
                    self.cached = soc_max;
                    return soc_max;
                }
                if cpu_max > 0 {
                    if self.src != "sysfs" {
                        logf(&format!("thermal: sysfs CPU 温度 {}℃", cpu_max));
                        self.src = "sysfs";
                    }
                    self.cached = cpu_max;
                    return cpu_max;
                }
                if gpu_max > 0 {
                    if self.src != "sysfs-gpu" {
                        logf(&format!("thermal: sysfs GPU 兜底温度 {}℃", gpu_max));
                        self.src = "sysfs-gpu";
                    }
                    self.cached = gpu_max;
                    return gpu_max;
                }
            }
        }

        // 2) HAL 最后兜底
        let hv = self.hal.get();
        if hv > 0 {
            let src: &'static str = if self.hal.is_soc() { "hal" } else { "hal-cpu" };
            if self.src != src {
                logf(&format!("thermal: 使用 thermal HAL 温度 {}℃（{}）", hv, src));
                self.src = src;
            }
            self.cached = hv;
            return hv;
        }
        if self.src == "hal" || self.src == "hal-cpu" {
            logf("thermal: HAL 温度不可用");
            self.src = "none";
        }
        self.cached
    }
}

// ---------------- 频率上限（超温兜底） ----------------

struct Ceiling {
    orig: Vec<(String, String)>, // (path, 原始读数原文) —— 写回原文，单位安全
    applied_pct: i32,
}

impl Ceiling {
    fn new() -> Self {
        Ceiling { orig: Vec::new(), applied_pct: -1 }
    }

    fn save_orig(&mut self) {
        self.orig.clear();
        for c in 0..3 {
            let p = format!("{}/cpu_max_freq_ceiling_cluster{}", SYSFS_IFAS, c);
            let Ok(md) = fs::metadata(&p) else { continue };
            if md.permissions().readonly() {
                continue;
            }
            if let Ok(v) = fs::read_to_string(&p) {
                let v = v.trim().to_string();
                if !v.is_empty() {
                    self.orig.push((p, v));
                }
            }
        }
        // 备份到文件（崩溃恢复用）
        if !self.orig.is_empty() {
            let mut s = String::new();
            for (p, v) in &self.orig {
                s.push_str(&format!("{} {}\n", p, v));
            }
            let _ = fs::create_dir_all(format!("{}/backup", DATA_DIR));
            let _ = fs::write(CEIL_BAK, s);
        }
    }

    /// pct<100 → 压制；pct>=100 → 写回原值
    fn set_pct(&mut self, pct: i32) -> bool {
        if pct >= 100 {
            if self.applied_pct <= 0 {
                return true;
            }
            let mut ok = 0;
            for (p, v) in &self.orig {
                if write_str(p, v) {
                    ok += 1;
                }
            }
            if ok > 0 || self.orig.is_empty() {
                self.applied_pct = 0;
                let _ = fs::remove_file(CEIL_BAK);
                return true;
            }
            return false;
        }
        if pct == self.applied_pct {
            return true;
        }
        // 按 cpuinfo_max_freq 分簇换算 MHz（写入单位：MHz）
        let mut freqs: Vec<u64> = Vec::new();
        for i in 0..32 {
            if let Some(f) = read_u64(&format!(
                "/sys/devices/system/cpu/cpu{}/cpufreq/cpuinfo_max_freq",
                i
            )) {
                if freqs.last() != Some(&f) {
                    freqs.push(f);
                }
            }
        }
        let mut wrote = 0;
        for (idx, (p, _)) in self.orig.iter().enumerate() {
            let Some(&maxkhz) = freqs.get(idx) else { break };
            let mhz = maxkhz / 1000 * pct as u64 / 100;
            if write_str(p, &mhz.to_string()) {
                wrote += 1;
            }
        }
        if wrote > 0 {
            self.applied_pct = pct;
            true
        } else {
            false
        }
    }

    /// 崩溃恢复：把备份文件里的原值写回
    fn recover_from_bak() -> bool {
        let Ok(s) = fs::read_to_string(CEIL_BAK) else { return false };
        let mut ok = 0;
        for line in s.lines() {
            let Some((p, v)) = line.split_once(' ') else { continue };
            if write_str(p, v) {
                ok += 1;
            }
        }
        let _ = fs::remove_file(CEIL_BAK);
        ok > 0
    }
}

// ---------------- 内核参数备份/还原 ----------------

fn params_backup() {
    let _ = fs::create_dir_all(format!("{}/backup", DATA_DIR));
    let mut s = String::new();
    for k in ["ifas_enable", "enable_gpu_policy", "fixed_target_fps"] {
        if let Ok(v) = fs::read_to_string(param_path(k)) {
            s.push_str(&format!("{} {}\n", k, v.trim()));
        }
    }
    if !s.is_empty() {
        let _ = fs::write(PARAMS_BAK, s);
    }
}

fn params_restore_from_text(text: &str) -> usize {
    let mut n = 0;
    for line in text.lines() {
        let Some((k, v)) = line.split_once(' ') else { continue };
        if write_str(&param_path(k), v) {
            n += 1;
        }
    }
    n
}

/// 应用网页端保存的内核参数（/data/adb/findingx/kernel_params.conf）。
/// 这些是用户改过的 ifas.ko 参数：网页写入时立即生效，重启后由这里重新应用。
fn params_apply_saved() -> usize {
    let Ok(s) = fs::read_to_string(format!("{}/kernel_params.conf", DATA_DIR)) else {
        return 0;
    };
    let mut n = 0;
    for line in s.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((k, v)) = line.split_once('=') else { continue };
        let k = k.trim();
        let v = v.trim();
        if k.is_empty() || v.is_empty() {
            continue;
        }
        // 这三个由 fxd 自己接管，不能用保存值覆盖
        if k == "ifas_enable" || k == "enable_gpu_policy" || k == "fixed_target_fps" {
            continue;
        }
        if write_str(&param_path(k), v) {
            n += 1;
        }
    }
    n
}

fn params_restore_bak() -> usize {
    let Ok(s) = fs::read_to_string(PARAMS_BAK) else { return 0 };
    let n = params_restore_from_text(&s);
    let _ = fs::remove_file(PARAMS_BAK);
    n
}

/// 启动时：先还原上次崩溃残留的备份，再重新备份当前值并应用目标值。
fn params_prepare(cfg: &Config) {
    if fs::metadata(PARAMS_BAK).is_ok() {
        let n = params_restore_bak();
        if n > 0 {
            logf(&format!("params: 还原上次崩溃残留备份（{} 项）", n));
        }
    }
    if fs::metadata(CEIL_BAK).is_ok() {
        if Ceiling::recover_from_bak() {
            logf("ceiling: 还原上次崩溃残留的频率上限");
        }
    }
    params_backup();
    // ifas_enable：总闸（备份后强制打开）
    if write_str(&param_path("ifas_enable"), "1") {
        logf("params: ifas_enable=1");
    } else {
        logf("params: ifas_enable 写入失败（节点不存在？IFAS 空转）");
    }
    // enable_gpu_policy：GPU 通道门控（反汇编结论 §3：默认 0 = GPU 事件无效）
    if fs::metadata(param_path("enable_gpu_policy")).is_ok() {
        if cfg.enable_gpu_policy {
            if write_str(&param_path("enable_gpu_policy"), "1") {
                logf("params: enable_gpu_policy=1（GPU 通道已解锁）");
            }
        } else {
            logf("params: ENABLE_GPU_POLICY=0，保持内核默认");
        }
    } else {
        logf("params: 无 enable_gpu_policy 节点（本 ko 无 GPU 策略）");
    }
    // fixed_target_fps：内核换算帧周期的目标值，跟随 TARGET_FPS。
    // 高刷（144/165）时不同步，内核仍按 60fps 的帧预算衡量事件间隔。
    if fs::metadata(param_path("fixed_target_fps")).is_ok() {
        let v = cfg.target_fps.to_string();
        if write_str(&param_path("fixed_target_fps"), &v) {
            logf(&format!("params: fixed_target_fps={}（跟随 TARGET_FPS）", cfg.target_fps));
        }
    }
    // 重新应用网页端保存过的内核参数（重启后保留）
    let n = params_apply_saved();
    if n > 0 {
        logf(&format!("params: 已重新应用 {} 项保存的内核参数", n));
    }
}

fn params_restore_all() {
    let n = params_restore_bak();
    if n > 0 {
        logf(&format!("params: 已还原 {} 项（退出）", n));
    }
}

// ---------------- 目标进程 ----------------

/// 四个性能档位：(BUSY_HIGH, BUSY_LOW, RELEASE_CONFIRM, COOLDOWN_MS)
/// 1 性能优先 / 2 均衡 / 3 轻度节能 / 4 明显节能
const LEVEL_PARAMS: [(i32, i32, u32, u64); 4] = [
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

fn write_state(s: &str) {
    let tmp = format!("{}.tmp", STATE_PATH);
    if fs::write(&tmp, s).is_ok() {
        let _ = fs::rename(&tmp, STATE_PATH);
    }
}

// ---------------- 主循环 ----------------

struct Stats {
    frames: u64,
    events: u64,
    engage_cnt: u64,
    release_cnt: u64,
}

#[allow(unused_assignments)]
// ---------------- FAS 模式：帧时间直控 ----------------

/// 应用档位并同步 guard 目标（run_fas / run_sf_compat 共用）。
fn apply_and_sync(w: &mut CpuWriter, guard: &Guard, lv: usize, temp_c: i32, thermal: bool) {
    let _ = w.apply(lv, temp_c, thermal);
    let targets = w.guard_targets();
    guard.update(
        targets
            .iter()
            .map(|(dir, min, max)| fxd::guard::Target {
                dir: dir.clone(),
                min: *min,
                max: *max,
            })
            .collect(),
    );
    let t: Vec<String> = targets
        .iter()
        .map(|(dir, mn, mx)| {
            let name = dir
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();
            format!("{}={}/{}", name, mn, mx)
        })
        .collect();
    logf(&format!(
        "apply: level={} 目标[{}] gpu={}",
        lv,
        t.join(" "),
        gpu_freq_str()
    ));
}

fn read_val(p: &Path) -> String {
    fs::read_to_string(p)
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|_| "?".to_string())
}

/// GPU 频率：Adreno kgsl 优先，取不到返回 "?"
fn gpu_freq_str() -> String {
    const PATHS: [&str; 2] = [
        "/sys/class/kgsl/kgsl-3d0/gpuclk",
        "/sys/class/kgsl/kgsl-3d0/devfreq/cur_freq",
    ];
    for p in PATHS {
        if let Ok(s) = fs::read_to_string(p) {
            if let Ok(v) = s.trim().parse::<u64>() {
                return format!("{}MHz", v / 1_000_000);
            }
        }
    }
    "?".to_string()
}

fn run_fas(cfg: &Config) -> i32 {
    // IFAS 隔离：存在则停用其策略，避免与直写双写冲突
    if Path::new("/sys/module/ifas").exists() {
        let p = format!("{}/ifas_enable", PARAM_DIR);
        if fs::read_to_string(&p)
            .map(|s| s.trim().to_string())
            .unwrap_or_default()
            != "0"
        {
            if fs::write(&p, "0").is_ok() {
                logf("fas: IFAS 策略停摆（ifas_enable=0），cpufreq 由 FAS 接管");
            }
        }
    }

    let mut w = CpuWriter::discover();
    w.recover_from_bak();
    w.backup();
    if w.count() == 0 {
        logf("fas: 未发现 cpufreq policy，退出");
        let _ = fs::remove_file(PID_PATH);
        return 1;
    }

    let ecfg = engine::FasCfg {
        boost_up_pct: cfg.boost_up_pct,
        boost_down_pct: cfg.boost_down_pct,
        short_ms: cfg.short_ms,
        long_ms: cfg.long_ms,
        cool_up_ns: cfg.cool_up_ms * 1_000_000,
        cool_down_ns: cfg.cool_down_ms * 1_000_000,
    };
    // cpufreq 守卫：外部（Cube/ZPerfCubeService）改写 scaling_min/max_freq 后回写 FAS 目标
    let guard = Guard::start();
    let mut st = engine::FasState::default();
    let hal_temp = Arc::new(HalTemp::new());
    let mut temp = Thermal::new(hal_temp);
    temp.probe();
    let target_ns = 1_000_000_000u64 / cfg.target_fps.max(1) as u64;
    let mut due = Instant::now();
    let mut state_due = Instant::now();
    let mut tel_due = Instant::now();
    let mut last_ft: Option<u32> = None;
    logf(&format!(
        "fas: 启动（fps={} boost={}/{} 窗={}/{}ms 冷却={}/{}ms thermal={}）",
        cfg.target_fps,
        cfg.boost_up_pct,
        cfg.boost_down_pct,
        cfg.short_ms,
        cfg.long_ms,
        cfg.cool_up_ms,
        cfg.cool_down_ms,
        cfg.fas_thermal
    ));

    loop {
        if STOP.load(Ordering::SeqCst) {
            break;
        }
        let now = Instant::now();
        if now < due {
            sleep(due - now);
            continue;
        }
        due = now + Duration::from_millis(cfg.short_ms.max(200));

        // 前台门控
        let fg = sampler::foreground_pkg();
        let active = cfg.target_apps.is_empty()
            || fg.as_deref().map_or(false, |p| {
                cfg.target_apps.iter().any(|t| p == t || p.starts_with(t))
            });
        let (last_stamp, intervals) = sampler::sample();
        let temp_c = temp.read();

        if !active || intervals.is_empty() {
            if st.level != 0 {
                st.level = 0;
                apply_and_sync(&mut w, &guard, 0, temp_c, cfg.fas_thermal);
                logf("fas: 无目标应用 → 深度省电档（0）");
            }
        } else if let Some(lv) = st.feed(&ecfg, last_stamp, &intervals, target_ns) {
            apply_and_sync(&mut w, &guard, lv as usize, temp_c, cfg.fas_thermal);
            logf(&format!(
                "fas: level={} ft={}µs derate={}",
                lv,
                sampler::median_us(&intervals).unwrap_or(0),
                if cfg.fas_thermal { engine::derate(temp_c) } else { 100 }
            ));
        }
        last_ft = sampler::median_us(&intervals);

        if Instant::now() >= tel_due {
            tel_due = Instant::now() + Duration::from_secs(5);
            let mut parts = Vec::new();
            for (dir, _mn, _mx) in w.guard_targets() {
                let name = dir
                    .file_name()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_default();
                parts.push(format!(
                    "{}={}/{}",
                    name,
                    read_val(&dir.join("scaling_min_freq")),
                    read_val(&dir.join("scaling_max_freq"))
                ));
            }
            logf(&format!(
                "fas: 实测 level={} gpu={} {}",
                st.level,
                gpu_freq_str(),
                parts.join(" ")
            ));
        }

        if Instant::now() >= state_due {
            state_due = Instant::now() + Duration::from_secs(1);
            let fas_target_us = target_ns / 1000;
            write_state(&format!(
                "{{\"engaged\":{},\"tid\":0,\"busy\":{},\"temp\":{},\"overTemp\":false,\"ceilingLow\":false,\"frames\":{},\"events\":{},\"engages\":{},\"releases\":{},\"dev\":true,\"kernel\":\"{}\",\"kernelProfile\":\"{}\",\"fasLevel\":{},\"fasFt\":{},\"fasTarget\":{}}}",
                st.level > 0,
                last_ft.unwrap_or(0),
                temp_c,
                0,
                0,
                st.level as u64,
                0,
                detect_kernel(),
                profile_of(&detect_kernel(), &cfg.kernel_profile),
                st.level,
                last_ft.unwrap_or(0),
                fas_target_us
            ));
        }
    }

    logf("fas: 退出，还原 cpufreq 原值");
    guard.stop();
    let _ = w.restore();
    let _ = fs::remove_file(PID_PATH);
    0
}


// ---------------- SF 兼容模式：6.6/6.12 用户态替代 ----------------

/// 内核无 SF 通道（0x4040672d）时的用户态等价实现：
/// dumpsys 帧间隔 → jank 比例 → 三档基础频率直写（对齐内核 SF 策略语义）。
fn run_sf_compat(cfg: &Config) -> i32 {
    // 停 IFAS 决策，避免与用户态直写双写
    if Path::new("/sys/module/ifas").exists() {
        let p = param_path("ifas_enable");
        let cur = fs::read_to_string(&p).unwrap_or_default();
        if cur.trim() != "0" && write_str(&p, "0") {
            logf("sf-compat: ifas_enable=0（内核策略停摆）");
        }
    }

    let mut w = CpuWriter::discover();
    w.recover_from_bak();
    w.backup();
    if w.count() == 0 {
        logf("sf-compat: 未发现 cpufreq policy，退出");
        return 1;
    }

    let golden_ns = 1_000_000_000u64 / cfg.target_fps.max(1) as u64;
    let scfg = sf_compat::SfCompatCfg {
        golden_ns,
        jank_l0: cfg.sf_jank_l0,
        jank_l1: cfg.sf_jank_l1,
        jank_l2: cfg.sf_jank_l2,
        match_count: cfg.sf_match_count,
    };
    let mut st = sf_compat::SfCompatState::default();
    let guard = Guard::start();
    let hal_temp = Arc::new(HalTemp::new());
    let mut temp = Thermal::new(hal_temp);
    temp.probe();

    let mut due = Instant::now();
    let mut state_due = Instant::now();
    let mut tel_due = Instant::now();
    logf(&format!(
        "sf-compat: 启动（golden={}ns jank={}/{}/{}% match={}）",
        golden_ns, scfg.jank_l0, scfg.jank_l1, scfg.jank_l2, scfg.match_count
    ));

    loop {
        if STOP.load(Ordering::SeqCst) {
            break;
        }
        let now = Instant::now();
        if now < due {
            sleep(due - now);
            continue;
        }
        due = now + Duration::from_millis(200);

        let fg = sampler::foreground_pkg();
        let active = cfg.target_apps.is_empty()
            || fg.as_deref().map_or(false, |p| {
                cfg.target_apps.iter().any(|t| p == t || p.starts_with(t))
            });
        let (_stamp, intervals) = sampler::sample();
        let temp_c = temp.read();

        if !active || intervals.is_empty() {
            if st.level != 0 {
                st.level = 0;
                apply_and_sync(
                    &mut w,
                    &guard,
                    sf_compat::level_to_index(0),
                    temp_c,
                    cfg.fas_thermal,
                );
                logf("sf-compat: 无目标应用 → L0");
            }
        } else if let Some(lv) = st.feed(&intervals, &scfg) {
            apply_and_sync(
                &mut w,
                &guard,
                sf_compat::level_to_index(lv),
                temp_c,
                cfg.fas_thermal,
            );
            logf(&format!(
                "sf-compat: level=L{} ft={}µs",
                lv,
                sampler::median_us(&intervals).unwrap_or(0)
            ));
        }

        if Instant::now() >= state_due {
            state_due = Instant::now() + Duration::from_secs(1);
            write_state(&format!(
                "{{\"engaged\":{},\"tid\":0,\"busy\":{},\"temp\":{},\"overTemp\":false,\"ceilingLow\":false,\"frames\":0,\"events\":0,\"engages\":0,\"releases\":0,\"dev\":true,\"kernel\":\"{}\",\"kernelProfile\":\"{}\",\"fasLevel\":{},\"sfCompat\":true}}",
                st.level > 0,
                sampler::median_us(&intervals).unwrap_or(0),
                temp_c,
                detect_kernel(),
                profile_of(&detect_kernel(), &cfg.kernel_profile),
                st.level
            ));
        }

        if Instant::now() >= tel_due {
            tel_due = Instant::now() + Duration::from_secs(5);
            let mut parts = Vec::new();
            for (dir, _mn, _mx) in w.guard_targets() {
                let name = dir
                    .file_name()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_default();
                parts.push(format!(
                    "{}={}/{}",
                    name,
                    read_val(&dir.join("scaling_min_freq")),
                    read_val(&dir.join("scaling_max_freq"))
                ));
            }
            logf(&format!(
                "sf-compat: 实测 level={} gpu={} {}",
                st.level,
                gpu_freq_str(),
                parts.join(" ")
            ));
        }
    }

    logf("sf-compat: 退出，还原 cpufreq 原值");
    guard.stop();
    let _ = w.restore();
    0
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
    // 防御：恢复温度 >= 上限会让门控在边界反复跨越（81/81 的典型症状），
    // 自动拉开 8℃ 回差并写日志，避免用户配错后门控抖动。
    if cfg.temp_limit > 0 && cfg.temp_resume >= cfg.temp_limit {
        let fixed = (cfg.temp_limit - 8).max(30);
        logf(&format!(
            "config: TEMP_RESUME({}) >= TEMP_LIMIT({})，自动改为 {}",
            cfg.temp_resume, cfg.temp_limit, fixed
        ));
        cfg.temp_resume = fixed;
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

    params_prepare(&cfg);

    let mut ceiling = Ceiling::new();
    ceiling.save_orig();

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

    let mut engaged = false;
    let mut tid: u32 = 1; // 全局模式：tid=1 稳定标识
    let mut cur_pkg = String::new(); // 当前命中的目标包名（查应用档位）
    let mut scan_due = Instant::now();
    let mut low_cnt: u32 = 0;
    let mut over_temp = false;
    let mut ceiling_low_pct: i32 = 0;
    let mut last_thermal: Option<(Instant, i32)> = None;
    let mut rise_rate_cps: f64 = 0.0;
    let mut last_release: Option<Instant> = None;
    let mut busy: i32 = -1;
    let mut temp_c: i32 = -1;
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
        if gpu_events {
            if !ioctl_pkg(fd, CMD_GPU, tid, 0, ident) {
                ok = false;
            }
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
            if cur.trim() != "1" {
                if write_str(&param_path("ifas_enable"), "1") {
                    logf(&format!("params: ifas_enable 被重置为 [{}]，已重新置 1", cur.trim()));
                }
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
            if found > 0 && found != tid {
                if engaged && fd >= 0 {
                    // 换目标：先完整释放旧 buffer（旧 tid）
                    disengage(fd, tid, cfg.enable_gpu_events);
                    engaged = false;
                    stats.release_cnt += 1;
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
                }
                tid = 1;
                cur_pkg.clear();
            }
        }

        // 采样
        let bg = gpu.read();
        let bc = pcpu.read(tid);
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

        // 温度
        temp_c = thermal.read();

        // 温度变化率（预判用）：间隔 ≥0.5s 才更新
        let now_t = Instant::now();
        if let Some((lt, lv)) = last_thermal {
            let dt = now_t.duration_since(lt).as_secs_f64();
            if dt >= 0.5 && lv >= 0 && temp_c >= 0 {
                rise_rate_cps = (temp_c - lv) as f64 / dt;
                last_thermal = Some((now_t, temp_c));
            }
        } else {
            last_thermal = Some((now_t, temp_c));
        }

        // 温度分级：找当前温度对应的压制档位（空表 = 单阈值逻辑）
        let mut stage_pct: i32 = 100;
        if cfg.temp_limit > 0 && temp_c >= 0 {
            if cfg.temp_stages.is_empty() {
                if temp_c >= cfg.temp_limit {
                    stage_pct = cfg.temp_ceiling;
                }
            } else {
                for (t, p) in &cfg.temp_stages {
                    if temp_c >= *t && *p < stage_pct {
                        stage_pct = *p;
                    }
                }
                // 预判：上升过快且接近门控线，提前压到起始档
                if rise_rate_cps > (cfg.temp_rise_rate as f64 / 10.0)
                    && temp_c >= cfg.temp_limit - 5
                    && stage_pct > cfg.temp_ceiling
                {
                    stage_pct = cfg.temp_ceiling;
                }
            }
            // 迟滞：不急于恢复已压的档
            if ceiling_low_pct > 0 && stage_pct > ceiling_low_pct && temp_c > cfg.temp_resume {
                stage_pct = ceiling_low_pct;
            }
        }
        over_temp = cfg.temp_limit > 0 && temp_c >= 0 && temp_c >= cfg.temp_limit;

        // 应用压制 / 恢复
        // 只在有目标应用（或正在投递）时压频。桌面/空闲不压：
        // 否则开机热机阶段温度摸到 60℃ 就会写死 ceiling，
        // 迟滞又要等降到 52℃ 才恢复——表现就是"进桌面发涩"。
        let active_target = tid != 1 || !cur_pkg.is_empty() || engaged;
        if active_target {
            if stage_pct < 100 {
                if ceiling.set_pct(stage_pct) && ceiling_low_pct != stage_pct {
                    ceiling_low_pct = stage_pct;
                    logf(&format!(
                        "thermal: {}℃ → 最高频压至 {}%（温度变化 {:+.1}℃/s）",
                        temp_c, stage_pct, rise_rate_cps
                    ));
                }
            } else if ceiling_low_pct > 0 {
                if ceiling.set_pct(100) {
                    logf("thermal: 温度恢复，最高频上限已还原");
                    ceiling_low_pct = 0;
                }
            }
        } else if ceiling_low_pct > 0 {
            if ceiling.set_pct(100) {
                logf("thermal: 无目标应用，频率上限已还原");
                ceiling_low_pct = 0;
            }
        }

        // 性能档位：当前目标应用优先，否则用全局档位
        let (eff_high, eff_low, eff_confirm, eff_cooldown) =
            LEVEL_PARAMS[(app_level(&cfg, &cur_pkg) - 1) as usize];

        // 释放确认计数
        if busy <= eff_low {
            low_cnt += 1;
        } else {
            low_cnt = 0;
        }

        // 状态转移
        if engaged {
            let should_release = over_temp
                || (busy <= eff_low && low_cnt >= eff_confirm)
                || (cfg.target_apps.is_empty() == false && tid == 1);
            if should_release && fd >= 0 {
                disengage(fd, tid, cfg.enable_gpu_events);
                engaged = false;
                stats.release_cnt += 1;
                last_release = Some(Instant::now());
                if over_temp {
                    logf(&format!("release: 超温保护 busy={}%", busy));
                } else if !cfg.target_apps.is_empty() && tid == 1 {
                    logf("release: 目标应用不在前台");
                } else {
                    logf(&format!("release: busy={}% 连续{}拍", busy, low_cnt));
                }
            }
        } else if !over_temp
            // 目标应用不在前台（tid=1）时不做全局投递：否则会 engage 后
            // 立刻被 should_release 的“非目标前台”条件释放，形成空转
            && (cfg.target_apps.is_empty() || tid != 1)
            && busy >= eff_high
            && fd >= 0
            && last_release
                .map_or(true, |t| t.elapsed() >= Duration::from_millis(eff_cooldown))
        {
            if engage(fd, tid) {
                engaged = true;
                stats.engage_cnt += 1;
                logf(&format!("engage: tid={} busy={}%（gpu={} cpu={}）", tid, busy, bg, bc));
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
            if cfg.enable_sf_ioctl && Instant::now() >= sf_next_probe {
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
            // 空闲：低频轮询
            sleep(Duration::from_millis(200));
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
                over_temp,
                ceiling_low_pct > 0,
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
    drop(dev);
    if ceiling_low_pct > 0 {
        ceiling.set_pct(100);
    }
    params_restore_all();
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
    if fs::metadata(PARAMS_BAK).is_ok() {
        n += params_restore_bak() as u32;
    }
    if fs::metadata(CEIL_BAK).is_ok() {
        if Ceiling::recover_from_bak() {
            n += 1;
        }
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
