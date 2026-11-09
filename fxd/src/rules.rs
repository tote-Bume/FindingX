//! 纯逻辑：配置解析、值域校验、档位与内核策略判定。
//!
//! 这里不碰任何系统调用（ioctl / 文件 / 进程），因此可以在 host 上直接
//! `cargo test --lib` 验证。`main.rs` 只负责 I/O 与循环。

#[derive(Clone, Debug, PartialEq)]
pub struct Config {
    pub enabled: bool,
    pub target_fps: u32,
    pub sample_ms: u64,
    pub busy_high: i32,
    pub busy_low: i32,
    pub release_confirm: u32,
    pub cooldown_ms: u64,
    pub enable_gpu_policy: bool,
    pub enable_gpu_events: bool,
    pub ident: u64,
    pub temp_limit: i32,
    pub temp_resume: i32,
    pub temp_ceiling: i32,
    pub temp_stages: Vec<(i32, i32)>,
    pub temp_rise_rate: i32,
    pub target_apps: Vec<String>,
    pub scan_ms: u64,
    pub level: u8,
    pub app_levels: Vec<(String, u8)>,
    pub enable_sf_ioctl: bool,
    pub sf_compat: u8,      // 0=off 1=on 2=auto（SF 降级后启用用户态兼容层）
    pub sf_jank_l0: u32,
    pub sf_jank_l1: u32,
    pub sf_jank_l2: u32,
    pub sf_match_count: u32,
    pub kernel_profile: String,
    pub fas_mode: bool,        // FAS：帧时间直控（放弃 IFAS 决策）
    pub boost_up_pct: i32,     // 短窗升档阈值（目标 ×115）
    pub boost_down_pct: i32,   // 慢窗降档阈值（目标 ×90）
    pub short_ms: u64,         // 快窗
    pub long_ms: u64,          // 慢窗
    pub cool_up_ms: u64,       // 升档冷却
    pub cool_down_ms: u64,     // 降档间隔
    pub fas_thermal: bool,     // 温度乘法折减
}

impl Default for Config {
    fn default() -> Self {
        Config {
            enabled: true,
            target_fps: 60,
            sample_ms: 16,
            busy_high: 25,
            busy_low: 10,
            release_confirm: 8,
            cooldown_ms: 600,
            enable_gpu_policy: false,
            enable_gpu_events: false,
            ident: 0x5858_5858_5858_5858,
            temp_limit: 60,
            temp_resume: 52,
            temp_ceiling: 85,
            temp_stages: Vec::new(),
            temp_rise_rate: 20,
            target_apps: Vec::new(),
            scan_ms: 1000,
            level: 2,
            app_levels: Vec::new(),
            enable_sf_ioctl: true,
            sf_compat: 2,
            sf_jank_l0: 10,
            sf_jank_l1: 20,
            sf_jank_l2: 30,
            sf_match_count: 8,
            kernel_profile: "auto".to_string(),
            fas_mode: false,
            boost_up_pct: 115,
            boost_down_pct: 90,
            short_ms: 500,
            long_ms: 5000,
            cool_up_ms: 5000,
            cool_down_ms: 10000,
            fas_thermal: false,
        }
    }
}

pub fn parse_bool(v: &str) -> bool {
    matches!(v.trim(), "1" | "true" | "yes" | "on")
}

pub fn parse_u64(v: &str) -> Option<u64> {
    let t = v.trim();
    if let Some(hex) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        u64::from_str_radix(hex, 16).ok()
    } else {
        t.parse::<u64>().ok()
    }
}

/// 当前生效档位：命中包名有单独设置就用它，否则全局 LEVEL
pub fn app_level(cfg: &Config, pkg: &str) -> u8 {
    if !pkg.is_empty() {
        if let Some((_, lv)) = cfg.app_levels.iter().find(|(p, _)| p == pkg) {
            return *lv;
        }
    }
    cfg.level.clamp(1, 4)
}

/// 解析 `TEMP_STAGES=60:90,65:85,70:80,75:70`（温度:压制百分比，逗号分隔）
pub fn parse_temp_stages(v: &str) -> Vec<(i32, i32)> {
    let mut out = Vec::new();
    for item in v.split(|c| c == ' ' || c == ',') {
        let item = item.trim();
        if item.is_empty() {
            continue;
        }
        let Some((t, p)) = item.split_once(':') else { continue };
        let (Ok(t), Ok(p)) = (t.trim().parse::<i32>(), p.trim().parse::<i32>()) else { continue };
        if (20..=120).contains(&t) && (10..=100).contains(&p) {
            out.push((t, p));
        }
    }
    out.sort_by_key(|(t, _)| *t);
    out
}

/// 实际生效的内核策略：配置为 auto/空时用检测值。
pub fn profile_of(kernel: &str, configured: &str) -> String {
    let c = configured.trim();
    if c.is_empty() || c.eq_ignore_ascii_case("auto") {
        kernel.trim().to_string()
    } else {
        c.to_string()
    }
}

/// SF 通道不再按内核版本门控（4.0.04）：所有内核都尝试发送。
/// 旧内核的 ifas 没有 0x4040672d，调用返回 -1，由 main.rs 的失败降级处理。
pub fn sf_allowed(_profile: &str) -> bool {
    true
}

/// 解析配置文本，并做值域校验（非法值回退默认，避免 "abc" 静默变 0）。
pub fn parse_config(text: &str) -> Config {
    let mut c = Config::default();
    let d = Config::default();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((k, v)) = line.split_once('=') else { continue };
        let v = v.trim();
        match k.trim() {
            "ENABLED" => c.enabled = parse_bool(v),
            "TARGET_FPS" => {
                // 0 = 自动检测刷新率；其余限 30..=240
                c.target_fps = match v.parse::<u32>() {
                    Ok(0) => 0,
                    Ok(n) if (30..=240).contains(&n) => n,
                    _ => d.target_fps,
                }
            }
            "SAMPLE_MS" => {
                c.sample_ms = v.parse::<u64>().unwrap_or(d.sample_ms).clamp(1, 1000)
            }
            "BUSY_HIGH" => {
                c.busy_high = v.parse::<i32>().unwrap_or(d.busy_high);
                if !(0..=100).contains(&c.busy_high) {
                    c.busy_high = d.busy_high;
                }
            }
            "BUSY_LOW" => {
                c.busy_low = v.parse::<i32>().unwrap_or(d.busy_low);
                if !(0..=100).contains(&c.busy_low) {
                    c.busy_low = d.busy_low;
                }
            }
            "RELEASE_CONFIRM" => {
                c.release_confirm = v.parse::<u32>().unwrap_or(d.release_confirm).clamp(1, 64)
            }
            "COOLDOWN_MS" => {
                c.cooldown_ms = v.parse::<u64>().unwrap_or(d.cooldown_ms).clamp(0, 10000)
            }
            "ENABLE_GPU_POLICY" => c.enable_gpu_policy = parse_bool(v),
            "ENABLE_GPU_EVENTS" => c.enable_gpu_events = parse_bool(v),
            "IDENT" => c.ident = parse_u64(v).unwrap_or(d.ident),
            "TEMP_LIMIT" => {
                c.temp_limit = v.parse::<i32>().unwrap_or(d.temp_limit);
                if !(0..=120).contains(&c.temp_limit) {
                    c.temp_limit = d.temp_limit;
                }
            }
            "TEMP_RESUME" => {
                c.temp_resume = v.parse::<i32>().unwrap_or(d.temp_resume);
                if !(0..=120).contains(&c.temp_resume) {
                    c.temp_resume = d.temp_resume;
                }
            }
            "TEMP_CEILING" => {
                c.temp_ceiling = v.parse::<i32>().unwrap_or(d.temp_ceiling).clamp(1, 100)
            }
            "TEMP_STAGES" => c.temp_stages = parse_temp_stages(v),
            "TEMP_RISE_RATE" => {
                c.temp_rise_rate = v.parse::<i32>().unwrap_or(d.temp_rise_rate).clamp(0, 200)
            }
            "TARGET_APPS" => {
                c.target_apps = v
                    .split(|ch| ch == ' ' || ch == ',')
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .collect();
            }
            "SCAN_MS" => c.scan_ms = v.parse::<u64>().unwrap_or(d.scan_ms).clamp(100, 10000),
            "ENABLE_SF_IOCTL" => c.enable_sf_ioctl = parse_bool(v),
            "SF_COMPAT" => {
                c.sf_compat = match v.trim() {
                    "1" => 1,
                    "0" => 0,
                    _ => 2, // auto
                }
            }
            "SF_JANK_RATIO_L0" => c.sf_jank_l0 = v.parse::<u32>().unwrap_or(10).clamp(0, 100),
            "SF_JANK_RATIO_L1" => c.sf_jank_l1 = v.parse::<u32>().unwrap_or(20).clamp(0, 100),
            "SF_JANK_RATIO_L2" => c.sf_jank_l2 = v.parse::<u32>().unwrap_or(30).clamp(0, 100),
            "SF_MATCH_COUNT" => c.sf_match_count = v.parse::<u32>().unwrap_or(8).clamp(2, 60),
            "FAS_MODE" => c.fas_mode = parse_bool(v),
            "FAS_BOOST_UP" => c.boost_up_pct = v.parse::<i32>().unwrap_or(115).clamp(100, 200),
            "FAS_BOOST_DOWN" => c.boost_down_pct = v.parse::<i32>().unwrap_or(90).clamp(50, 100),
            "FAS_SHORT_MS" => c.short_ms = v.parse::<u64>().unwrap_or(500).clamp(100, 5000),
            "FAS_LONG_MS" => c.long_ms = v.parse::<u64>().unwrap_or(5000).clamp(1000, 60000),
            "FAS_COOL_UP" => c.cool_up_ms = v.parse::<u64>().unwrap_or(5000).clamp(0, 60000),
            "FAS_COOL_DOWN" => c.cool_down_ms = v.parse::<u64>().unwrap_or(10000).clamp(0, 120000),
            "FAS_THERMAL" => c.fas_thermal = parse_bool(v),
            "KERNEL_PROFILE" => {
                let t = v.trim();
                if !t.is_empty() {
                    c.kernel_profile = t.to_string();
                }
            }
            "LEVEL" => c.level = v.parse::<u8>().unwrap_or(d.level).clamp(1, 4),
            "APP_PROFILES" => {
                c.app_levels = v
                    .split(|ch| ch == ' ' || ch == ',')
                    .filter_map(|item| {
                        let (pkg, lv) = item.split_once(':')?;
                        let pkg = pkg.trim();
                        if pkg.is_empty() {
                            return None;
                        }
                        Some((pkg.to_string(), lv.trim().parse().unwrap_or(2).clamp(1, 4)))
                    })
                    .collect();
            }
            _ => {}
        }
    }
    c
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_safe() {
        let c = Config::default();
        assert_eq!(c.temp_limit, 60);
        assert!(c.enable_sf_ioctl, "4.0.04 起 SF 默认开启");
        assert_eq!(c.kernel_profile, "auto");
        assert_eq!(c.level, 2);
    }

    #[test]
    fn parses_basic_values() {
        let c = parse_config(
            "ENABLED=0\nTARGET_FPS=120\nSAMPLE_MS=8\nBUSY_HIGH=40\nBUSY_LOW=15\nLEVEL=4\n",
        );
        assert!(!c.enabled);
        assert_eq!(c.target_fps, 120);
        assert_eq!(c.sample_ms, 8);
        assert_eq!(c.busy_high, 40);
        assert_eq!(c.busy_low, 15);
        assert_eq!(c.level, 4);
    }

    #[test]
    fn rejects_out_of_range_values() {
        let c = parse_config("BUSY_HIGH=150\nBUSY_LOW=-3\nTARGET_FPS=999\nTEMP_LIMIT=500\nLEVEL=9\n");
        assert_eq!(c.busy_high, 25);
        assert_eq!(c.busy_low, 10);
        assert_eq!(c.target_fps, 60);
        assert_eq!(c.temp_limit, 60);
        assert_eq!(c.level, 4, "level is clamped, not defaulted");
    }

    #[test]
    fn accepts_zero_fps_for_auto() {
        let c = parse_config("TARGET_FPS=0\n");
        assert_eq!(c.target_fps, 0);
    }

    #[test]
    fn parses_temp_stages_sorted_and_filtered() {
        let v = parse_temp_stages("75:70, 60:90, bad, 5:50, 65:85");
        assert_eq!(v, vec![(60, 90), (65, 85), (75, 70)]);
    }

    #[test]
    fn app_level_overrides_global() {
        let mut c = Config::default();
        c.level = 2;
        c.app_levels = vec![("com.kurogame.wutheringwaves".into(), 1)];
        assert_eq!(app_level(&c, "com.kurogame.wutheringwaves"), 1);
        assert_eq!(app_level(&c, "other.pkg"), 2);
        assert_eq!(app_level(&c, ""), 2);
    }

    #[test]
    fn profile_resolution() {
        assert_eq!(profile_of("6.18", "auto"), "6.18");
        assert_eq!(profile_of("6.12", "6.6"), "6.6");
        assert!(sf_allowed("6.12"), "4.0.04 起不再按内核版本门控");
        assert!(sf_allowed("6.18"));
    }

    #[test]
    fn parses_hex_ident_and_app_profiles() {
        let c = parse_config("IDENT=0xDEADBEEF01\nAPP_PROFILES=a.b:3,c.d:9\n");
        assert_eq!(c.ident, 0xDEAD_BEEF01);
        assert_eq!(c.app_levels.len(), 2);
        assert_eq!(c.app_levels[1].1, 4, "level clamped to 4");
    }

    #[test]
    fn parses_fas_config() {
        let c = parse_config(
            "FAS_MODE=1\nFAS_BOOST_UP=120\nFAS_BOOST_DOWN=85\nFAS_THERMAL=1\n",
        );
        assert!(c.fas_mode);
        assert_eq!(c.boost_up_pct, 120);
        assert_eq!(c.boost_down_pct, 85);
        assert!(c.fas_thermal);
        assert_eq!(c.short_ms, 500);
        assert_eq!(c.long_ms, 5000);
    }

    #[test]
    fn fas_range_clamps() {
        let c = parse_config(
            "FAS_BOOST_UP=50\nFAS_BOOST_DOWN=200\nFAS_SHORT_MS=5\nFAS_LONG_MS=99999\n",
        );
        assert_eq!(c.boost_up_pct, 100, "clamped to 100");
        assert_eq!(c.boost_down_pct, 100, "clamped to 100");
        assert_eq!(c.short_ms, 100);
        assert_eq!(c.long_ms, 60000);
    }
}
