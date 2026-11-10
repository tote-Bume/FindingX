//! 帧时间采样循环（FAS / sf_compat 共用骨架）。
//!
//! 两者的差异只在"怎么根据帧数据决定档位"，其余（IFAS 隔离、writer 备份、
//! guard 回写、前台门控、遥测、state.json、退出还原）完全一致，抽到这里。

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crate::engine;
use crate::guard::Guard;
use crate::logging::logf;
use crate::rules::{profile_of, Config};
use crate::sampler;
use crate::sf_compat;
use crate::sysfs::{detect_kernel, param_path, write_state};
use crate::thermal::{HalTemp, Thermal};
use crate::writer::CpuWriter;

/// 帧数据 → 档位 的决策器。
pub trait FrameDecider {
    /// 喂一窗帧数据，返回档位变化（None = 不变）
    fn feed(&mut self, last_stamp: u64, intervals: &[u64]) -> Option<u8>;
    /// 档位 → `CpuWriter::apply` 的索引
    fn apply_index(&self, level: u8) -> usize;
    /// 模式名（日志前缀）
    fn name(&self) -> &'static str;
    /// 循环间隔（ms）
    fn interval_ms(&self) -> u64;
    /// 启动日志
    fn banner(&self) -> String;
    /// 当前档位
    fn level(&self) -> u8;
    /// 设置档位（无目标应用时回到 idle）
    fn set_level(&mut self, level: u8);
    /// idle 档位
    fn idle_level(&self) -> u8 {
        0
    }
    /// idle 日志文案
    fn idle_msg(&self) -> &'static str;
    /// state.json 里的档位标签（FAS: "3"；sf_compat: "L1"）
    fn level_label(&self, level: u8) -> String;
    /// state.json 额外字段（以逗号开头）
    fn state_extra(&self, ft_us: u32) -> String;
}

fn read_val(p: &Path) -> String {
    std::fs::read_to_string(p)
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|_| "?".to_string())
}

fn gpu_freq_str() -> String {
    const PATHS: [&str; 2] = [
        "/sys/class/kgsl/kgsl-3d0/gpuclk",
        "/sys/class/kgsl/kgsl-3d0/devfreq/cur_freq",
    ];
    for p in PATHS {
        if let Ok(s) = std::fs::read_to_string(p) {
            if let Ok(v) = s.trim().parse::<u64>() {
                return format!("{}MHz", v / 1_000_000);
            }
        }
    }
    "?".to_string()
}

fn apply_and_sync(w: &mut CpuWriter, guard: &Guard, lv: usize) {
    let _ = w.apply(lv);
    let targets = w.guard_targets();
    guard.update(
        targets
            .iter()
            .map(|(dir, min, max)| crate::guard::Target {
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

/// 通用帧循环：IFAS 隔离 → writer/guard → 采样 → 决策 → 直写 → 遥测 → 退出还原。
pub fn run<D: FrameDecider>(cfg: &Config, decider: &mut D, stop: &AtomicBool) -> i32 {
    let name = decider.name();

    // IFAS 隔离：停内核策略，避免与直写双写冲突
    if Path::new("/sys/module/ifas").exists() {
        let p = param_path("ifas_enable");
        let cur = std::fs::read_to_string(&p).unwrap_or_default();
        if cur.trim() != "0" && std::fs::write(&p, "0").is_ok() {
            logf(&format!("{name}: IFAS 策略停摆（ifas_enable=0）"));
        }
    }

    let mut w = CpuWriter::discover();
    w.recover_from_bak();
    w.backup();
    if w.count() == 0 {
        logf(&format!("{name}: 未发现 cpufreq policy，退出"));
        return 1;
    }

    let guard = Guard::start();
    let hal_temp = std::sync::Arc::new(HalTemp::new());
    let mut temp = Thermal::new(hal_temp);
    temp.probe();

    let mut due = Instant::now();
    let mut state_due = Instant::now();
    let mut tel_due = Instant::now();
    let mut last_ft: u32;
    logf(&decider.banner());

    loop {
        if stop.load(Ordering::SeqCst) {
            break;
        }
        let now = Instant::now();
        if now < due {
            std::thread::sleep(due - now);
            continue;
        }
        due = now + Duration::from_millis(decider.interval_ms());

        // 前台门控
        let fg = sampler::foreground_pkg();
        let active = cfg.target_apps.is_empty()
            || fg
                .as_deref()
                .is_some_and(|p| cfg.target_apps.iter().any(|t| p == t || p.starts_with(t)));
        let (last_stamp, intervals) = sampler::sample();
        let temp_c = temp.read();

        if !active || intervals.is_empty() {
            if decider.level() != decider.idle_level() {
                let lv = decider.idle_level();
                decider.set_level(lv);
                apply_and_sync(&mut w, &guard, decider.apply_index(lv));
                logf(&format!("{name}: {}", decider.idle_msg()));
            }
        } else if let Some(lv) = decider.feed(last_stamp, &intervals) {
            apply_and_sync(&mut w, &guard, decider.apply_index(lv));
            logf(&format!(
                "{name}: level={} ft={}µs",
                decider.level_label(lv),
                sampler::median_us(&intervals).unwrap_or(0)
            ));
        }
        last_ft = sampler::median_us(&intervals).unwrap_or(0);

        // 遥测（5s）
        if Instant::now() >= tel_due {
            tel_due = Instant::now() + Duration::from_secs(5);
            let mut parts = Vec::new();
            for (dir, _mn, _mx) in w.guard_targets() {
                let pname = dir
                    .file_name()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_default();
                parts.push(format!(
                    "{}={}/{}",
                    pname,
                    read_val(&dir.join("scaling_min_freq")),
                    read_val(&dir.join("scaling_max_freq"))
                ));
            }
            logf(&format!(
                "{name}: 实测 level={} gpu={} {}",
                decider.level_label(decider.level()),
                gpu_freq_str(),
                parts.join(" ")
            ));
        }

        // state.json（1s）
        if Instant::now() >= state_due {
            state_due = Instant::now() + Duration::from_secs(1);
            write_state(&format!(
                "{{\"engaged\":{},\"tid\":0,\"busy\":{},\"temp\":{},\"overTemp\":false,\"ceilingLow\":false,\"frames\":0,\"events\":0,\"engages\":0,\"releases\":0,\"dev\":true,\"kernel\":\"{}\",\"kernelProfile\":\"{}\",\"fasLevel\":{}{}}}",
                decider.level() > 0,
                last_ft,
                temp_c,
                detect_kernel(),
                profile_of(&detect_kernel(), &cfg.kernel_profile),
                decider.level(),
                decider.state_extra(last_ft)
            ));
        }
    }

    logf(&format!("{name}: 退出，还原 cpufreq 原值"));
    guard.stop();
    let _ = w.restore();
    0
}

// ---------------- FAS 决策器 ----------------

pub struct FasDecider {
    st: engine::FasState,
    cfg: engine::FasCfg,
    target_ns: u64,
    fps: u32,
}

impl FasDecider {
    pub fn new(cfg: &Config) -> Self {
        FasDecider {
            st: engine::FasState::default(),
            cfg: engine::FasCfg {
                boost_up_pct: cfg.boost_up_pct,
                boost_down_pct: cfg.boost_down_pct,
                short_ms: cfg.short_ms,
                long_ms: cfg.long_ms,
                cool_up_ns: cfg.cool_up_ms * 1_000_000,
                cool_down_ns: cfg.cool_down_ms * 1_000_000,
            },
            target_ns: 1_000_000_000u64 / cfg.target_fps.max(1) as u64,
            fps: cfg.target_fps,
        }
    }
}

impl FrameDecider for FasDecider {
    fn feed(&mut self, last_stamp: u64, intervals: &[u64]) -> Option<u8> {
        self.st
            .feed(&self.cfg, last_stamp, intervals, self.target_ns)
    }
    fn apply_index(&self, level: u8) -> usize {
        level as usize
    }
    fn name(&self) -> &'static str {
        "fas"
    }
    fn interval_ms(&self) -> u64 {
        self.cfg.short_ms.max(200)
    }
    fn banner(&self) -> String {
        format!(
            "fas: 启动（fps={} boost={}/{} 窗={}/{}ms 冷却={}/{}ms）",
            self.fps,
            self.cfg.boost_up_pct,
            self.cfg.boost_down_pct,
            self.cfg.short_ms,
            self.cfg.long_ms,
            self.cfg.cool_up_ns / 1_000_000,
            self.cfg.cool_down_ns / 1_000_000
        )
    }
    fn level(&self) -> u8 {
        self.st.level
    }
    fn set_level(&mut self, level: u8) {
        self.st.level = level;
    }
    fn idle_msg(&self) -> &'static str {
        "无目标应用 → 深度省电档（0）"
    }
    fn level_label(&self, level: u8) -> String {
        level.to_string()
    }
    fn state_extra(&self, ft_us: u32) -> String {
        format!(",\"fasFt\":{},\"fasTarget\":{}", ft_us, self.target_ns / 1000)
    }
}

// ---------------- SF 兼容决策器 ----------------

pub struct SfCompatDecider {
    st: sf_compat::SfCompatState,
    cfg: sf_compat::SfCompatCfg,
}

impl SfCompatDecider {
    pub fn new(cfg: &Config) -> Self {
        let golden_ns = 1_000_000_000u64 / cfg.target_fps.max(1) as u64;
        SfCompatDecider {
            st: sf_compat::SfCompatState::default(),
            cfg: sf_compat::SfCompatCfg {
                golden_ns,
                jank_l0: cfg.sf_jank_l0,
                jank_l1: cfg.sf_jank_l1,
                jank_l2: cfg.sf_jank_l2,
                match_count: cfg.sf_match_count,
            },
        }
    }
}

impl FrameDecider for SfCompatDecider {
    fn feed(&mut self, _last_stamp: u64, intervals: &[u64]) -> Option<u8> {
        self.st.feed(intervals, &self.cfg)
    }
    fn apply_index(&self, level: u8) -> usize {
        sf_compat::level_to_index(level)
    }
    fn name(&self) -> &'static str {
        "sf-compat"
    }
    fn interval_ms(&self) -> u64 {
        200
    }
    fn banner(&self) -> String {
        format!(
            "sf-compat: 启动（golden={}ns jank={}/{}/{}% match={}）",
            self.cfg.golden_ns, self.cfg.jank_l0, self.cfg.jank_l1, self.cfg.jank_l2, self.cfg.match_count
        )
    }
    fn level(&self) -> u8 {
        self.st.level
    }
    fn set_level(&mut self, level: u8) {
        self.st.level = level;
    }
    fn idle_msg(&self) -> &'static str {
        "无目标应用 → L0"
    }
    fn level_label(&self, level: u8) -> String {
        format!("L{level}")
    }
    fn state_extra(&self, _ft_us: u32) -> String {
        ",\"sfCompat\":true".to_string()
    }
}
