//! 内核参数备份/还原。
//!
//! 启动时：先还原上次崩溃残留的备份，再重新备份当前值并应用目标值；
//! 退出时恢复备份。用户通过网页/CLI 改过的参数（kernel_params.conf）
//! 会在每次启动时重新应用。

use crate::logging::logf;
use crate::rules::Config;
use crate::sysfs::{param_path, write_str, DATA_DIR};
use std::fs;

pub const PARAMS_BAK: &str = "/data/adb/findingx/backup/params.bak";

pub fn backup() {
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

pub fn restore_from_text(text: &str) -> usize {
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
pub fn apply_saved() -> usize {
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

pub fn restore_bak() -> usize {
    let Ok(s) = fs::read_to_string(PARAMS_BAK) else {
        return 0;
    };
    let n = restore_from_text(&s);
    let _ = fs::remove_file(PARAMS_BAK);
    n
}

/// 启动时：先还原上次崩溃残留的备份，再重新备份当前值并应用目标值。
pub fn prepare(cfg: &Config) {
    if fs::metadata(PARAMS_BAK).is_ok() {
        let n = restore_bak();
        if n > 0 {
            logf(&format!("params: 还原上次崩溃残留备份（{} 项）", n));
        }
    }
    backup();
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
            logf(&format!(
                "params: fixed_target_fps={}（跟随 TARGET_FPS）",
                cfg.target_fps
            ));
        }
    }
    // 重新应用网页端保存过的内核参数（重启后保留）
    let n = apply_saved();
    if n > 0 {
        logf(&format!("params: 已重新应用 {} 项保存的内核参数", n));
    }
}

pub fn restore_all() {
    let n = restore_bak();
    if n > 0 {
        logf(&format!("params: 已还原 {} 项（退出）", n));
    }
}
