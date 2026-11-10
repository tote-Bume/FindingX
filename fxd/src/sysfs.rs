//! sysfs / 内核参数路径小工具。

use std::fs;

pub const DATA_DIR: &str = "/data/adb/findingx";
pub const PARAM_DIR: &str = "/sys/module/ifas/parameters";

pub const STATE_PATH: &str = "/data/adb/findingx/state.json";

pub fn read_i64(path: &str) -> Option<i64> {
    fs::read_to_string(path).ok()?.trim().parse::<i64>().ok()
}

pub fn write_str(path: &str, val: &str) -> bool {
    fs::write(path, val).is_ok()
}

pub fn param_path(name: &str) -> String {
    format!("{}/{}", PARAM_DIR, name)
}

/// 原子写 state.json（tmp + rename）
pub fn write_state(s: &str) {
    let tmp = format!("{}.tmp", STATE_PATH);
    if fs::write(&tmp, s).is_ok() {
        let _ = fs::rename(&tmp, STATE_PATH);
    }
}

pub fn now_ms() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}


pub fn detect_kernel() -> String {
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
