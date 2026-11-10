//! 温度读取：thermal HAL（TYPE_SOC）优先，sysfs 多 zone 兜底。
//!
//! framework.jar 的 android.os.Temperature 定义了 TYPE_SOC（=7），但
//! HardwarePropertiesManager 只暴露 CPU/GPU/SKIN/BATTERY —— 很多设备的
//! HAL 根本不报 SOC，因此 sysfs 多 zone 作为主要来源、HAL 作最后兜底。
//!
//! dumpsys 一次可能几百毫秒，必须放独立线程（main.rs 的 hal_temp 线程），
//! 否则会卡住 16ms 的帧投递节奏。

use std::fs;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, Ordering};
use std::sync::Arc;

use crate::logging::logf;
use crate::sysfs::{now_ms, read_i64};

// ---------------- thermal HAL（TYPE_SOC） ----------------
//
// framework.jar 的 android.os.Temperature 定义了 TYPE_SOC（=7），但
// HardwarePropertiesManager.DeviceTemperatureType 只有 CPU/GPU/SKIN/BATTERY，
// 没有 SOC —— 系统 API 拿不到 SoC 温度，它只存在于 thermal HAL。
// sysfs 的 thermal_zone 名是厂商自定义的，只能猜。
// 因此这里优先读 `dumpsys thermalservice` 里 HAL 返回的 SoC 项（mType=7），
// sysfs 作为回退。dumpsys 一次可能几百毫秒，必须放独立线程，
// 否则会卡住 16ms 的帧投递节奏。

pub struct HalTemp {
    val: AtomicI32,
    ts_ms: AtomicU64,
    is_soc: AtomicBool,   // true = HAL 的 TYPE_SOC，false = CPU 兜底
}

impl HalTemp {
    pub fn new() -> Self {
        HalTemp {
            val: AtomicI32::new(-1),
            ts_ms: AtomicU64::new(0),
            is_soc: AtomicBool::new(false),
        }
    }

    pub fn store(&self, v: i32, soc: bool) {
        if v > 0 && v <= 150 {
            self.val.store(v, Ordering::Relaxed);
            self.ts_ms.store(now_ms() as u64, Ordering::Relaxed);
            self.is_soc.store(soc, Ordering::Relaxed);
        }
    }

    pub fn is_soc(&self) -> bool {
        self.is_soc.load(Ordering::Relaxed)
    }

    /// 15 秒内更新过才算可用，避免 dumpsys 偶发失败导致温度源来回切换
    pub fn get(&self) -> i32 {
        let ts = self.ts_ms.load(Ordering::Relaxed) as u128;
        if ts == 0 || now_ms().wrapping_sub(ts) > 15_000 {
            return -1;
        }
        self.val.load(Ordering::Relaxed)
    }
}

impl Default for HalTemp {
    fn default() -> Self {
        Self::new()
    }
}

fn field_of<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    let i = line.find(key)? + key.len();
    let rest = &line[i..];
    let end = rest.find([',', '}']).unwrap_or(rest.len());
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
pub fn read_hal_soc_temp() -> (i32, bool) {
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

pub struct Thermal {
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
    pub fn new(hal: Arc<HalTemp>) -> Self {
        Thermal {
            zones: Vec::new(),
            probed: false,
            last_ms: 0,
            cached: -1,
            hal,
            src: "none",
        }
    }

    pub fn probe(&mut self) {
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
        cand.sort_by_key(|x| std::cmp::Reverse(x.0));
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

    pub fn read(&mut self) -> i32 {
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

