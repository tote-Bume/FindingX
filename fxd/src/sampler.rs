//! 帧时间采样：`dumpsys SurfaceFlinger --latency`（主）/ `dumpsys gfxinfo`（备选）。
//!
//! 输出宽容解析：每行取「最后一个纳秒级时间戳」作为 present 时刻，
//! 相邻 present 之差（∈ (0, 200ms)）即帧间隔样本。首行刷新周期（单数值行）自动跳过。

use std::process::Command;

const FT_MIN_NS: u64 = 1_000_000; // 1ms：过滤异常小值
const FT_MAX_NS: u64 = 200_000_000; // 200ms：过滤切换/暂停
const TS_MIN: u64 = 1_000_000_000_000; // 开机超过 ~16 分钟才可能超过；排除周期行

/// 从 dumpsys 输出提取 present 时间戳序列（每行取最后一个 ns 级时间戳）。
pub fn present_stamps(out: &str) -> Vec<u64> {
    let mut v = Vec::new();
    for line in out.lines() {
        let vals: Vec<u64> = line
            .split_whitespace()
            .filter_map(|t| t.parse::<u64>().ok())
            .filter(|&t| t > TS_MIN)
            .collect();
        if vals.len() >= 2 {
            if let Some(&last) = vals.last() {
                v.push(last);
            }
        }
    }
    v.sort_unstable();
    v
}

/// 相邻时间戳之差 ∈ (0, 200ms) → 帧间隔样本（ns）
pub fn intervals(stamps: &[u64]) -> Vec<u64> {
    let mut out = Vec::new();
    for w in stamps.windows(2) {
        let dt = w[1].saturating_sub(w[0]);
        if (FT_MIN_NS..FT_MAX_NS).contains(&dt) {
            out.push(dt);
        }
    }
    out
}

/// 一次采样：返回 (最后一个 present 时间戳, 帧间隔样本)。失败返回空。
pub fn sample() -> (u64, Vec<u64>) {
    if let Ok(o) = Command::new("dumpsys")
        .args(["SurfaceFlinger", "--latency"])
        .output()
    {
        if o.status.success() {
            let stamps = present_stamps(&String::from_utf8_lossy(&o.stdout));
            let iv = intervals(&stamps);
            if let (Some(&last), false) = (stamps.last(), iv.is_empty()) {
                return (last, iv);
            }
        }
    }
    // 备选：gfxinfo framestats（需要包名，格式宽容解析同上）
    if let Ok(o) = Command::new("dumpsys").args(["gfxinfo", "framestats"]).output() {
        if o.status.success() {
            let stamps = present_stamps(&String::from_utf8_lossy(&o.stdout));
            let iv = intervals(&stamps);
            if let (Some(&last), false) = (stamps.last(), iv.is_empty()) {
                return (last, iv);
            }
        }
    }
    (0, Vec::new())
}

/// 前台包名：`dumpsys activity activities` 的 ResumedActivity 行
pub fn foreground_pkg() -> Option<String> {
    let out = Command::new("dumpsys")
        .args(["activity", "activities"])
        .output()
        .ok()?;
    let s = String::from_utf8_lossy(&out.stdout);
    for line in s.lines() {
        let l = line.trim();
        if let Some(rest) = l.strip_prefix("ResumedActivity:") {
            for tok in rest.split_whitespace() {
                if tok.contains('/') {
                    let pkg = tok.split('/').next().unwrap_or("");
                    if !pkg.is_empty() {
                        return Some(pkg.to_string());
                    }
                }
            }
        }
    }
    None
}

/// 中位数（µs）
pub fn median_us(samples_ns: &[u64]) -> Option<u32> {
    if samples_ns.is_empty() {
        return None;
    }
    let mut s: Vec<u64> = samples_ns.to_vec();
    s.sort_unstable();
    Some((s[s.len() / 2] / 1000) as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skips_period_line_and_extracts_last_stamp() {
        let out = "16666666\n1000000000001 1000000000002 1000000000003\n1000000000167 1000000000168 1000000000169\n";
        let stamps = present_stamps(out);
        assert_eq!(stamps, vec![1_000_000_000_003, 1_000_000_000_169]);
    }

    #[test]
    fn intervals_filtered_by_dt_range() {
        let stamps = vec![1_000_000_000_000, 1_000_016_000_000, 1_000_100_000_000, 1_000_100_000_100];
        // 16ms ✓、84ms ✓、100ns ✗（< 1ms）
        let iv = intervals(&stamps);
        assert_eq!(iv, vec![16_000_000, 84_000_000]);
    }

    #[test]
    fn median_us_basic() {
        assert_eq!(median_us(&[17_000_000, 33_000_000, 8_000_000]), Some(17_000));
        assert_eq!(median_us(&[]), None);
    }
}
