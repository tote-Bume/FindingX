//! cpufreq 百分比直写：`scaling_min/max_freq = cpuinfo_max_freq × 档位百分比`。
//!
//! 簇级差异化（FAS ClusterPolicy）：第一个簇（小核）cpuMax-10，
//! 最后一个簇（大核）恒 100，中间簇跟档。
//! 安全规则：S1 min% ≤ max% 前置 clamp；S3 `cpuinfo_max_freq` 读失败
//! fallback 到当前 `scaling_max_freq` 作基准。
//! 备份还原：cpufreq.bak（首次写入前存原值；启动时存在即视为崩溃残留并还原）。

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

pub const CPUFREQ_BAK: &str = "/data/adb/findingx/backup/cpufreq.bak";

pub struct CpuWriter {
    policies: Vec<Policy>,
    orig: Vec<(i64, i64)>, // (min_khz, max_khz)
    targets: Vec<(i64, i64)>, // 最近一次 apply 的目标 (min_khz, max_khz)，供 guard 回写
    backed_up: bool,
    applied: bool,
}

struct Policy {
    dir: PathBuf,
    #[allow(dead_code)] // 排序键；BTreeMap 已按它排序，保留便于调试
    first_cpu: u32,
}

impl CpuWriter {
    /// 枚举 cpufreq policy：`affected_cpus` 去重，按首 CPU 升序
    /// （升序排列下第一簇=小核、最后一簇=大核，与 FAS ClusterPolicy 一致）
    pub fn discover() -> CpuWriter {
        let base = Path::new("/sys/devices/system/cpu");
        let mut map: BTreeMap<u32, PathBuf> = BTreeMap::new();
        for n in 0..64u32 {
            let dir = base.join(format!("cpu{}", n)).join("cpufreq");
            if !dir.join("scaling_max_freq").exists() {
                continue;
            }
            let aff = fs::read_to_string(dir.join("affected_cpus")).unwrap_or_default();
            let first = aff
                .split_whitespace()
                .next()
                .and_then(|s| s.parse().ok())
                .unwrap_or(n);
            map.entry(first).or_insert(dir);
        }
        let policies = map
            .into_iter()
            .map(|(first_cpu, dir)| Policy { dir, first_cpu })
            .collect();
        CpuWriter {
            policies,
            orig: Vec::new(),
            targets: Vec::new(),
            backed_up: false,
            applied: false,
        }
    }

    pub fn count(&self) -> usize {
        self.policies.len()
    }

    fn read_freq(&self, pol: &Policy, name: &str) -> Option<i64> {
        fs::read_to_string(pol.dir.join(name)).ok()?.trim().parse().ok()
    }

    fn write_freq(&self, pol: &Policy, name: &str, khz: i64) -> bool {
        fs::write(pol.dir.join(name), format!("{}", khz)).is_ok()
    }

    /// 崩溃残留还原：bak 文件存在则写回并删除
    pub fn recover_from_bak(&mut self) -> bool {
        let Ok(text) = fs::read_to_string(CPUFREQ_BAK) else { return false };
        let mut ok = true;
        for line in text.lines() {
            let Some((path, val)) = line.split_once('=') else { continue };
            ok &= fs::write(path, val.trim()).is_ok();
        }
        let _ = fs::remove_file(CPUFREQ_BAK);
        if ok {
            logf_safe("fas: 还原上次崩溃残留的 cpufreq 备份");
        }
        ok
    }

    /// 首次写入前备份原值（bak 文件持久化，崩溃后下次启动还原）
    pub fn backup(&mut self) {
        if self.backed_up {
            return;
        }
        self.orig = self
            .policies
            .iter()
            .map(|p| {
                (
                    self.read_freq(p, "scaling_min_freq").unwrap_or(-1),
                    self.read_freq(p, "scaling_max_freq").unwrap_or(-1),
                )
            })
            .collect();
        self.backed_up = true;
        let _ = fs::create_dir_all(Path::new(CPUFREQ_BAK).parent().unwrap());
        let mut text = String::new();
        for (i, p) in self.policies.iter().enumerate() {
            let (mn, mx) = self.orig[i];
            text += &format!(
                "{}/scaling_min_freq={}\n{}/scaling_max_freq={}\n",
                p.dir.display(),
                mn,
                p.dir.display(),
                mx
            );
        }
        let _ = fs::write(CPUFREQ_BAK, text);
    }

    /// 应用档位：`最终 maxPct = 档位 cpuMax% × derate%`（FAS Formula）
    pub fn apply(&mut self, level_idx: usize, temp_c: i32, thermal: bool) -> Result<(), String> {
        if self.policies.is_empty() {
            return Err("no cpufreq policies".into());
        }
        self.backup();
        let lv = crate::engine::LEVELS
            .get(level_idx)
            .ok_or_else(|| "level out of range".to_string())?;
        let derate = if thermal { crate::engine::derate(temp_c) } else { 100 };
        let n = self.policies.len();
        let mut targets = Vec::with_capacity(n);
        for (i, pol) in self.policies.iter().enumerate() {
            let max_pct = if i + 1 == n {
                100 // 大核簇恒 100
            } else if i == 0 {
                (lv.1 - 10).max(30) // 小核簇 -10
            } else {
                lv.1 // 中核簇跟档
            };
            let base = self
                .read_freq(pol, "cpuinfo_max_freq")
                .or_else(|| self.read_freq(pol, "scaling_max_freq")) // S3 fallback
                .ok_or_else(|| "cpuinfo_max_freq read failed".to_string())?;
            let max = (base as i64 * max_pct as i64 * derate as i64) / (100 * 100);
            // min 上限 50%：4.0.00 真机数据（CPU 恒定最高频、9.6W、帧率无改善）
            // 说明 min 顶到 70-80% 会让 governor 失去降频空间
            let min_pct = lv.0.min(50);
            let min = (base as i64 * min_pct as i64) / 100;
            let (min, max) = if min > max { (max, max) } else { (min, max) }; // S1
            targets.push((min, max));

            // 写入顺序：扩张方向先写，避免 min>max 被 cpufreq 拒绝
            let cur_max = self.read_freq(pol, "scaling_max_freq").unwrap_or(max);
            if max > cur_max {
                self.write_freq(pol, "scaling_max_freq", max);
                self.write_freq(pol, "scaling_min_freq", min);
            } else {
                self.write_freq(pol, "scaling_min_freq", min);
                self.write_freq(pol, "scaling_max_freq", max);
            }
        }
        self.targets = targets;
        self.applied = true;
        Ok(())
    }

    /// 最近一次 apply 的目标值 (dir, min_khz, max_khz)，供 cpufreq 守卫回写
    pub fn guard_targets(&self) -> Vec<(PathBuf, i64, i64)> {
        self.policies
            .iter()
            .zip(self.targets.iter())
            .map(|(p, (mn, mx))| (p.dir.clone(), *mn, *mx))
            .collect()
    }

    /// 还原原值（退出/SIGTERM）
    pub fn restore(&mut self) -> bool {
        if !self.applied || !self.backed_up {
            return false;
        }
        let mut ok = true;
        for (i, pol) in self.policies.iter().enumerate() {
            let (mn, mx) = self.orig[i];
            if mn >= 0 {
                ok &= self.write_freq(pol, "scaling_min_freq", mn);
            }
            if mx >= 0 {
                ok &= self.write_freq(pol, "scaling_max_freq", mx);
            }
        }
        if ok {
            self.applied = false;
            let _ = fs::remove_file(CPUFREQ_BAK);
        }
        ok
    }
}

/// 独立 logf（writer 在 lib 中，main 的 logf 不可达；追加到同一日志文件）
fn logf_safe(msg: &str) {
    use std::io::Write;
    if let Ok(mut f) = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open("/data/adb/findingx/log/fxd.log")
    {
        let _ = writeln!(f, "{}", msg);
    }
}
