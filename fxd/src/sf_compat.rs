//! 6.6/6.12 内核的 SF 引擎兼容层（用户态实现）。
//!
//! 6.18 的 ifas.ko 有 SF 通道（0x4040672d），内核按帧 TTD 调频。旧内核没有
//! 该通道，本模块用用户态实现同等语义：
//!
//! ```text
//! dumpsys SurfaceFlinger --latency 采样帧间隔
//!   → jank 比例（超过目标帧预算 110% 的帧占比）
//!   → 三档基础频率（L0/L1/L2，对应 sf_base_freq_l0-2 的百分比形态）
//!   → cpufreq 直写（复用 writer + guard 回写）
//! ```
//!
//! 由 main.rs 在 SF ioctl 连续失败（内核无 0x4040672d）后接管；
//! 参数语义对齐内核 SF 策略：`sf_jank_ratio_l0-2`、`sf_frame_match_count`。

/// 帧超时判定：帧间隔超过目标帧预算的 110% 即视为 jank 帧。
pub const JANK_BASE_PCT: u64 = 110;

/// 与内核 SF 参数对齐的用户态配置。
#[derive(Debug, Clone)]
pub struct SfCompatCfg {
    /// 目标帧预算（1e9 / target_fps）
    pub golden_ns: u64,
    /// jank 比例低于该值（%）时降档
    pub jank_l0: u32,
    /// 达到该值（%）升到 L1
    pub jank_l1: u32,
    /// 达到该值（%）升到 L2
    pub jank_l2: u32,
    /// 判定窗口帧数；也是降档所需的连续正常窗口数
    pub match_count: u32,
}

impl Default for SfCompatCfg {
    fn default() -> Self {
        SfCompatCfg {
            golden_ns: 16_666_666,
            jank_l0: 10,
            jank_l1: 20,
            jank_l2: 30,
            match_count: 8,
        }
    }
}

#[derive(Debug, Default)]
pub struct SfCompatState {
    /// 0 = L0（基线）/ 1 = L1 / 2 = L2
    pub level: u8,
    good_windows: u32,
}

impl SfCompatState {
    /// 喂一窗帧间隔，返回档位变化（None = 保持不变）。
    pub fn feed(&mut self, intervals: &[u64], cfg: &SfCompatCfg) -> Option<u8> {
        if intervals.is_empty() || cfg.golden_ns == 0 {
            return None;
        }
        let limit = cfg.golden_ns * JANK_BASE_PCT / 100;
        let n = cfg.match_count.max(1) as usize;
        let start = intervals.len().saturating_sub(n);
        let win = &intervals[start..];
        let jank = win.iter().filter(|&&d| d > limit).count();
        let ratio = (jank * 100 / win.len()) as u32;

        let prev = self.level;
        if ratio >= cfg.jank_l2 {
            self.level = 2;
            self.good_windows = 0;
        } else if ratio >= cfg.jank_l1 {
            self.level = self.level.max(1);
            self.good_windows = 0;
        } else if ratio < cfg.jank_l0 {
            // 低 jank：连续两个正常窗口才降一档，避免在边界抖动
            self.good_windows += 1;
            if self.good_windows >= 2 && self.level > 0 {
                self.level -= 1;
                self.good_windows = 0;
            }
        } else {
            self.good_windows = 0;
        }

        if self.level != prev {
            Some(self.level)
        } else {
            None
        }
    }
}

/// SF 三档 → engine::LEVELS 的下标（复用 writer 的档位直写）。
/// L0 → (40/70)，L1 → (60/95)，L2 → (80/100)。
pub fn level_to_index(level: u8) -> usize {
    match level {
        0 => 1,
        1 => 3,
        _ => 5,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> SfCompatCfg {
        SfCompatCfg {
            golden_ns: 16_666_000,
            jank_l0: 10,
            jank_l1: 20,
            jank_l2: 30,
            match_count: 8,
        }
    }

    #[test]
    fn raises_on_high_jank() {
        let mut st = SfCompatState::default();
        let bad = vec![25_000_000u64; 8]; // 全超时
        assert_eq!(st.feed(&bad, &cfg()), Some(2));
        assert_eq!(st.level, 2);
    }

    #[test]
    fn lowers_after_two_good_windows() {
        let mut st = SfCompatState {
            level: 2,
            good_windows: 0,
        };
        let good = vec![16_000_000u64; 8];
        assert_eq!(st.feed(&good, &cfg()), None); // 第一个正常窗口只计数
        assert_eq!(st.feed(&good, &cfg()), Some(1)); // 第二个窗口降档
        assert_eq!(st.level, 1);
    }

    #[test]
    fn holds_in_mid_band() {
        let mut st = SfCompatState {
            level: 1,
            good_windows: 0,
        };
        let mut mid = vec![16_000_000u64; 8];
        mid[0] = 25_000_000;
        mid[1] = 25_000_000; // 2/8 = 25% → 落在 L1 阈值带
        assert_eq!(st.feed(&mid, &cfg()), None);
        assert_eq!(st.level, 1);
    }

    #[test]
    fn level_mapping() {
        assert_eq!(level_to_index(0), 1);
        assert_eq!(level_to_index(1), 3);
        assert_eq!(level_to_index(2), 5);
    }
}
