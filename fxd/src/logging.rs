//! 守护进程日志：单文件追加 + 512KB 轮转。
//!
//! 不分级：等级开关对使用者没有实际用处（要么看要么不看），现在一律写入。

use std::fs;
use std::io::Write;

pub const LOG_PATH: &str = "/data/adb/findingx/log/fxd.log";

pub fn logf(msg: &str) {
    // 日志轮转：超过 512KB 时截断保留后半段，避免长期运行把 /data 写满
    const LOG_MAX_BYTES: u64 = 512 * 1024;
    if let Ok(md) = fs::metadata(LOG_PATH) {
        if md.len() > LOG_MAX_BYTES {
            if let Ok(data) = fs::read(LOG_PATH) {
                let keep = &data[data.len() / 2..];
                let _ = fs::write(LOG_PATH, keep);
            }
        }
    }
    if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(LOG_PATH) {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        // 秒级时间戳（无 libc localtime；模块日志有 date 前缀即可读）
        let _ = writeln!(f, "[{}:{}] {}", now / 3600 % 24, now / 60 % 60, msg);
    }
}
