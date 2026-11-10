//! GfRC 插帧/超分开关代理（厂商私有属性，可选，默认关）。
//!
//! 插帧/超分在 GPU 驱动 / 合成器层实现，用户态只能写厂商属性：
//!   - `vendor.gpp.frc.enable`：总开关（1 = 开启）
//!   - `gfrc.interp.rate`：插帧倍率（0 = 不写，沿用系统/游戏空间设置）
//!
//! 本模块只做「启动时写、退出还原」，不做持续回写——避免与红魔游戏空间
//! 的开关互相覆盖；需要游戏空间优先时保持 `GFRC_ENABLE=0`。
//!
//! 注意：开启插帧会改变 `dumpsys SurfaceFlinger --latency` 的呈现间隔，
//! FAS / sf_compat 的帧时间采样可能把「显示帧率」当成「渲染帧率」，
//! 两套模式同时使用时需要重新标定。

use crate::logging::logf;
use crate::rules::Config;
use std::fs;
use std::path::Path;
use std::process::Command;

pub const GFRC_BAK: &str = "/data/adb/findingx/backup/gfrc.bak";

const ENABLE_PROP: &str = "vendor.gpp.frc.enable";
const RATE_PROP: &str = "gfrc.interp.rate";

fn getprop(key: &str) -> Option<String> {
    let out = Command::new("getprop").arg(key).output().ok()?;
    if !out.status.success() {
        return None;
    }
    let v = String::from_utf8_lossy(&out.stdout).trim().to_string();
    Some(v)
}

fn setprop(key: &str, val: &str) -> bool {
    Command::new("setprop")
        .arg(key)
        .arg(val)
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

/// 启动时：备份原值（首次）并写入开关。`GFRC_ENABLE=0` 时不做任何事。
pub fn apply(cfg: &Config) -> bool {
    if !cfg.gfrc_enable {
        return false;
    }

    if !Path::new(GFRC_BAK).exists() {
        let mut s = String::new();
        for key in [ENABLE_PROP, RATE_PROP] {
            let v = getprop(key).unwrap_or_default();
            s.push_str(&format!("{}={}\n", key, v));
        }
        if let Some(dir) = Path::new(GFRC_BAK).parent() {
            let _ = fs::create_dir_all(dir);
        }
        let _ = fs::write(GFRC_BAK, s);
    }

    let ok = setprop(ENABLE_PROP, "1");
    if ok {
        logf(&format!("gfrc: {} = 1", ENABLE_PROP));
    } else {
        logf(&format!(
            "gfrc: 写入 {} 失败（属性不存在或只读，保持系统设置）",
            ENABLE_PROP
        ));
    }

    if cfg.gfrc_interp_rate > 0 {
        let v = cfg.gfrc_interp_rate.to_string();
        if setprop(RATE_PROP, &v) {
            logf(&format!("gfrc: {} = {}", RATE_PROP, v));
        } else {
            logf(&format!("gfrc: 写入 {} 失败", RATE_PROP));
        }
    }
    ok
}

/// 退出时：按备份还原；没有备份则不做任何事。
pub fn restore() -> bool {
    let Ok(s) = fs::read_to_string(GFRC_BAK) else {
        return false;
    };
    let mut ok = 0;
    for line in s.lines() {
        let Some((k, v)) = line.split_once('=') else { continue };
        if setprop(k, v) {
            ok += 1;
        }
    }
    let _ = fs::remove_file(GFRC_BAK);
    if ok > 0 {
        logf(&format!("gfrc: 已还原 {} 个属性", ok));
    }
    ok > 0
}
