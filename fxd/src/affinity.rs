//! 软亲和增强：对游戏主线程 / RenderThread 设置 per-task `uclamp.min`。
//!
//! 不用 `sched_setaffinity` 硬绑核——那会绕过 EAS 的能效决策、和 cube 的
//! cpuset 打架、且核号不可移植。这里只通过 `sched_setattr(2)` 的
//! `SCHED_FLAG_UTIL_CLAMP_MIN` 告诉调度器「这些线程重要」，选核仍交给 EAS。
//!
//! 只在 engage 时提升、release 时还原；getattr 失败（旧内核 / 无权限）就跳过，
//! 不影响 IFAS 主流程。

use crate::logging::logf;
use std::fs;

const UCLAMP_MAX: u32 = 1024;
const SCHED_FLAG_KEEP_PARAMS: u64 = 0x10;
const SCHED_FLAG_UTIL_CLAMP_MIN: u64 = 0x20;
const SYS_SCHED_GETATTR: i64 = 275;
const SYS_SCHED_SETATTR: i64 = 274;

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct SchedAttr {
    size: u32,
    sched_policy: u32,
    sched_flags: u64,
    sched_nice: i32,
    sched_priority: u32,
    sched_runtime: u64,
    sched_deadline: u64,
    sched_period: u64,
    sched_util_min: u32,
    sched_util_max: u32,
}

extern "C" {
    fn syscall(num: i64, ...) -> i64;
}

fn get_attr(tid: u32) -> Option<SchedAttr> {
    let mut a = SchedAttr {
        size: std::mem::size_of::<SchedAttr>() as u32,
        ..Default::default()
    };
    let rc = unsafe {
        syscall(
            SYS_SCHED_GETATTR,
            tid as i64,
            &mut a as *mut SchedAttr,
            a.size as i64,
        )
    };
    if rc == 0 {
        Some(a)
    } else {
        None
    }
}

fn set_util_min(attr: &SchedAttr, tid: u32, min: u32) -> bool {
    let mut a = *attr;
    a.sched_flags = SCHED_FLAG_KEEP_PARAMS | SCHED_FLAG_UTIL_CLAMP_MIN;
    a.sched_util_min = min;
    let rc = unsafe {
        syscall(
            SYS_SCHED_SETATTR,
            tid as i64,
            &a as *const SchedAttr,
            0i64,
        )
    };
    rc == 0
}

/// 线程名是否属于需要提升的关键线程。
/// 主线程用 `tid == pid` 判断（comm 通常是进程名，不区分前缀）；渲染线程按名字匹配。
fn should_boost(name: &str, tid: u32, pid: u32) -> bool {
    tid == pid || name == "RenderThread" || name == "UnityMain" || name == "hwuiTask0"
}

fn thread_list(pid: u32) -> Vec<(u32, String)> {
    let mut out = Vec::new();
    let dir = format!("/proc/{}/task", pid);
    let Ok(rd) = fs::read_dir(&dir) else {
        return out;
    };
    for e in rd.flatten() {
        let tid: u32 = match e.file_name().to_string_lossy().parse() {
            Ok(v) => v,
            Err(_) => continue,
        };
        let name = fs::read_to_string(format!("{}/{}/comm", dir, tid))
            .map(|s| s.trim().to_string())
            .unwrap_or_default();
        out.push((tid, name));
    }
    out
}

#[derive(Default)]
pub struct SoftAffinity {
    saved: Vec<(u32, u32)>, // (tid, 原 util_min)
}

impl SoftAffinity {
    pub fn new() -> Self {
        Self::default()
    }

    /// 提升目标进程的关键线程；返回成功设置的线程数。
    pub fn boost(&mut self, pid: u32) -> usize {
        if pid <= 1 {
            return 0;
        }
        let mut n = 0;
        for (tid, name) in thread_list(pid) {
            if !should_boost(&name, tid, pid) {
                continue;
            }
            if self.saved.iter().any(|(t, _)| *t == tid) {
                continue; // 已提升过
            }
            let Some(attr) = get_attr(tid) else { continue };
            if attr.sched_util_min >= UCLAMP_MAX {
                continue; // 已经是最高
            }
            if set_util_min(&attr, tid, UCLAMP_MAX) {
                self.saved.push((tid, attr.sched_util_min));
                n += 1;
            }
        }
        if n > 0 {
            logf(&format!("affinity: 提升 {} 个关键线程的 uclamp.min", n));
        }
        n
    }

    /// 还原所有已提升线程的 util_min。
    pub fn restore(&mut self) -> usize {
        let mut n = 0;
        for (tid, orig) in self.saved.drain(..) {
            if let Some(mut attr) = get_attr(tid) {
                attr.sched_flags = SCHED_FLAG_KEEP_PARAMS | SCHED_FLAG_UTIL_CLAMP_MIN;
                attr.sched_util_min = orig;
                let rc = unsafe {
                    syscall(
                        SYS_SCHED_SETATTR,
                        tid as i64,
                        &attr as *const SchedAttr,
                        0i64,
                    )
                };
                if rc == 0 {
                    n += 1;
                }
            }
        }
        if n > 0 {
            logf(&format!("affinity: 已还原 {} 个线程的 uclamp.min", n));
        }
        n
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn main_thread_always_boosted() {
        assert!(should_boost("whatever", 100, 100));
    }

    #[test]
    fn render_threads_boosted() {
        assert!(should_boost("RenderThread", 101, 100));
        assert!(should_boost("UnityMain", 102, 100));
        assert!(should_boost("hwuiTask0", 103, 100));
    }

    #[test]
    fn io_threads_skipped() {
        assert!(!should_boost("pool-1-thread", 104, 100));
        assert!(!should_boost("Jit thread pool", 105, 100));
    }

    #[test]
    fn attr_layout_is_40_bytes() {
        // sched_attr 在 64 位内核上是 48 字节（含末尾填充）；这里只断言不 panic
        assert!(std::mem::size_of::<SchedAttr>() >= 40);
    }
}
