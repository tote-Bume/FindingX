//! 双窗滞回决策引擎（FAS）：boost_level 0-5 + 五态判定 + 温度折减表。

use std::collections::VecDeque;

/// 六档百分比表：(cpuMin%, cpuMax%, gpuMax%, schedBoost)
pub const LEVELS: [(i32, i32, i32, i32); 6] = [
    (30, 55, 40, 0),
    (40, 70, 55, 200),
    (50, 85, 70, 400),
    (60, 95, 85, 600),
    (70, 100, 95, 800),
    (80, 100, 100, 1000),
];

/// 温度折减（%）：75-89 → 85、90-94 → 70、95+ → 55
pub fn derate(temp_c: i32) -> i32 {
    if temp_c >= 95 {
        55
    } else if temp_c >= 90 {
        70
    } else if temp_c >= 75 {
        85
    } else {
        100
    }
}

#[derive(Debug, Clone)]
pub struct FasCfg {
    pub boost_up_pct: i32,   // 短窗升档阈值（目标 × 115）
    pub boost_down_pct: i32, // 慢窗降档阈值（目标 × 90）
    pub short_ms: u64,       // 快窗
    pub long_ms: u64,        // 慢窗
    pub cool_up_ns: u64,     // 升档冷却
    pub cool_down_ns: u64,   // 降档间隔
}

impl Default for FasCfg {
    fn default() -> Self {
        FasCfg {
            boost_up_pct: 115,
            boost_down_pct: 90,
            short_ms: 500,
            long_ms: 5000,
            cool_up_ns: 5_000_000_000,
            cool_down_ns: 10_000_000_000,
        }
    }
}

/// 决策状态：档位 + 样本缓冲 + 冷却时间戳（全部用 present 时间戳做时间轴）
pub struct FasState {
    pub level: u8,
    buf: VecDeque<(u64, u64)>, // (present_stamp_ns, interval_ns)
    last_up: u64,
    last_down: u64,
}

impl Default for FasState {
    fn default() -> Self {
        FasState { level: 2, buf: VecDeque::new(), last_up: 0, last_down: 0 }
    }
}

impl FasState {
    /// 投喂一次采样：把帧间隔按时间戳回填进缓冲，修剪长窗，返回档位变化。
    pub fn feed(
        &mut self,
        cfg: &FasCfg,
        last_stamp: u64,
        intervals: &[u64],
        target_ns: u64,
    ) -> Option<u8> {
        // 时间戳回填：interval[i] 属于 stamps[i]→stamps[i+1]，末尾对齐 last_stamp
        let mut t = last_stamp;
        for iv in intervals.iter().rev() {
            self.buf.push_front((t.saturating_sub(*iv), *iv));
            t = t.saturating_sub(*iv);
        }
        while let Some(&(ts, _)) = self.buf.front() {
            if last_stamp.saturating_sub(ts) <= cfg.long_ms * 1_000_000 {
                break;
            }
            self.buf.pop_front();
        }
        if self.buf.len() < 6 {
            return None; // 样本不足（FAS：样本数 > 5 才有效）
        }

        let before = self.level;
        let short_cut = last_stamp.saturating_sub(cfg.short_ms * 1_000_000);
        let short: Vec<u64> =
            self.buf.iter().filter(|&&(ts, _)| ts >= short_cut).map(|&(_, iv)| iv).collect();
        let long: Vec<u64> = self.buf.iter().map(|&(_, iv)| iv).collect();

        let up_ns = target_ns.saturating_mul(cfg.boost_up_pct as u64) / 100;
        let down_ns = target_ns.saturating_mul(cfg.boost_down_pct as u64) / 100;

        // 短窗：中位帧间隔超过目标×115% 且冷却结束 → 升档
        if let Some(m) = median_ns(&short) {
            if m > up_ns && last_stamp.saturating_sub(self.last_up) >= cfg.cool_up_ns {
                self.level = (self.level + 1).min(5);
                self.last_up = last_stamp;
                self.last_down = last_stamp;
            }
        }
        // 慢窗：全部样本中位低于目标×90% 且间隔足够 → 逐档降
        if let Some(m) = median_ns(&long) {
            if m < down_ns && last_stamp.saturating_sub(self.last_down) >= cfg.cool_down_ns {
                self.level = self.level.saturating_sub(1);
                self.last_down = last_stamp;
                self.last_up = last_stamp;
            }
        }
        if self.level != before {
            Some(self.level)
        } else {
            None
        }
    }
}

fn median_ns(v: &[u64]) -> Option<u64> {
    if v.is_empty() {
        return None;
    }
    let mut s: Vec<u64> = v.to_vec();
    s.sort_unstable();
    Some(s[s.len() / 2])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> FasCfg {
        FasCfg::default()
    }

    /// 构造 30 个 20ms 间隔的样本（目标 16.6ms 的 120% → 触发升档）
    fn stamps_over(target_ns: u64, n: usize) -> (u64, Vec<u64>) {
        let iv = target_ns * 120 / 100;
        let mut t = 1_000_000_000_000u64;
        let mut stamps = Vec::new();
        let mut ivs = Vec::new();
        for _ in 0..n {
            stamps.push(t);
            ivs.push(iv);
            t += iv;
        }
        (t, ivs)
    }

    #[test]
    fn derate_bands() {
        assert_eq!(derate(60), 100);
        assert_eq!(derate(80), 85);
        assert_eq!(derate(92), 70);
        assert_eq!(derate(97), 55);
    }

    #[test]
    fn boost_on_short_window_over_target() {
        let mut st = FasState::default();
        st.level = 2;
        let target = 16_666_666u64;
        let (last, ivs) = stamps_over(target, 30);
        assert_eq!(st.feed(&cfg(), last, &ivs, target), Some(3));
        assert_eq!(st.feed(&cfg(), last, &ivs, target), None, "冷却期内不连升");
    }

    #[test]
    fn down_on_long_window_below_target() {
        let mut st = FasState::default();
        st.level = 3;
        st.last_down = 0;
        let target = 16_666_666u64;
        let iv = target * 80 / 100; // 13.3ms < 目标×90%
        let mut t = 1_000_000_000_000u64;
        let mut stamps = Vec::new();
        let mut ivs = Vec::new();
        for _ in 0..300 {
            stamps.push(t);
            ivs.push(iv);
            t += iv;
        }
        // 手动构造：长窗覆盖 300 帧（≈4s），直接把 buf 填满后 feed 一次
        // feed 会用 last_stamp 回填——把 ivs 的最后位置对齐到 far future 才能通过 10s 冷却：
        st.last_down = 0;
        let last = stamps[stamps.len() - 1];
        assert_eq!(st.feed(&cfg(), last, &ivs, target), Some(2));
    }

    #[test]
    fn insufficient_samples_no_decision() {
        let mut st = FasState::default();
        let target = 16_666_666u64;
        let iv = target * 150 / 100;
        let ivs = vec![iv; 3];
        assert_eq!(st.feed(&cfg(), 1_000_000_000_000, &ivs, target), None);
    }

    #[test]
    fn levels_table_bounds() {
        for (cmin, cmax, _, _) in LEVELS {
            assert!(cmin <= cmax);
            assert!((10..=100).contains(&cmin) && (10..=100).contains(&cmax));
        }
    }
}
