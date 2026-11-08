//! cpufreq 守卫：外部（如红魔 Cube / ZPerfCubeService）改写
//! `scaling_max_freq` / `scaling_min_freq` 后，把 FAS 的目标值写回去。
//!
//! 两路检测：
//! - inotify 监听每个 policy 的两个节点（sysfs 多数情况下不上报事件，仅作加速）
//! - 50ms 轮询兜底，偏差即回写
//!
//! 自己写入也会产生事件，但回写判定是「当前值 != 目标值」，所以不会自激；
//! 内核拒绝写入时对该 policy 退避 5s，避免日志和 CPU 抖动。

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

#[derive(Clone, Debug)]
pub struct Target {
    pub dir: PathBuf,
    pub min: i64,
    pub max: i64,
}

pub type TargetSet = Arc<Mutex<Vec<Target>>>;

const IN_MODIFY: u32 = 0x0000_0002;
const IN_CLOSE_WRITE: u32 = 0x0000_0008;
const IN_NONBLOCK: i32 = 0o4000;
const IN_CLOEXEC: i32 = 0o2000000;

extern "C" {
    fn inotify_init1(flags: i32) -> i32;
    fn inotify_add_watch(fd: i32, pathname: *const u8, mask: u32) -> i32;
    fn read(fd: i32, buf: *mut u8, count: usize) -> isize;
    fn close(fd: i32) -> i32;
}

pub struct Guard {
    stop: Arc<AtomicBool>,
    targets: TargetSet,
    handle: Option<JoinHandle<()>>,
}

impl Guard {
    /// 启动守卫线程；此时还没有目标，`update` 之前不会写任何节点。
    pub fn start() -> Guard {
        let stop = Arc::new(AtomicBool::new(false));
        let targets: TargetSet = Arc::new(Mutex::new(Vec::new()));
        let (t, s) = (targets.clone(), stop.clone());
        let handle = thread::spawn(move || run(t, s));
        Guard { stop, targets, handle: Some(handle) }
    }

    /// FAS 每次 apply 后调用，更新期望的 min/max。
    pub fn update(&self, ts: Vec<Target>) {
        if let Ok(mut g) = self.targets.lock() {
            *g = ts;
        }
    }

    /// 停止并等待线程退出；应在 `CpuWriter::restore` 之前调用。
    pub fn stop(mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

fn read_khz(p: &Path) -> Option<i64> {
    fs::read_to_string(p).ok()?.trim().parse().ok()
}

fn run(targets: TargetSet, stop: Arc<AtomicBool>) {
    let fd = unsafe { inotify_init1(IN_NONBLOCK | IN_CLOEXEC) };
    let mut watches: Vec<String> = Vec::new();
    let mut buf = [0u8; 4096];
    let mut backoff: Vec<(PathBuf, Instant)> = Vec::new();
    let mut last_log: Vec<(PathBuf, Instant)> = Vec::new();
    let mut tick = Instant::now();

    while !stop.load(Ordering::SeqCst) {
        let snapshot = match targets.lock() {
            Ok(g) => g.clone(),
            Err(_) => Vec::new(),
        };

        // 新出现的 policy 补注册 watch
        if fd >= 0 {
            for t in &snapshot {
                for name in ["scaling_max_freq", "scaling_min_freq"] {
                    let p = t.dir.join(name);
                    let key = p.to_string_lossy().to_string();
                    if watches.iter().any(|w| w == &key) {
                        continue;
                    }
                    let c = format!("{}\0", key);
                    let wd = unsafe {
                        inotify_add_watch(fd, c.as_ptr(), IN_MODIFY | IN_CLOSE_WRITE)
                    };
                    if wd >= 0 {
                        watches.push(key);
                    }
                }
            }
            // 事件只用于尽快唤醒，判定统一走下面的值比较
            loop {
                let n = unsafe { read(fd, buf.as_mut_ptr(), buf.len()) };
                if n <= 0 {
                    break;
                }
            }
        }

        if tick.elapsed() >= Duration::from_millis(50) {
            tick = Instant::now();
            for t in &snapshot {
                let mx = read_khz(&t.dir.join("scaling_max_freq"));
                let mn = read_khz(&t.dir.join("scaling_min_freq"));
                let max_bad = mx.map_or(false, |v| v != t.max);
                let min_bad = mn.map_or(false, |v| v != t.min);
                if !(max_bad || min_bad) {
                    continue;
                }

                let now = Instant::now();
                if backoff.iter().any(|(p, until)| p == &t.dir && *until > now) {
                    continue;
                }

                // 若目标上限低于当前下限，先降 min 再写 max，避免内核拒绝
                let mut ok = true;
                if t.max < mn.unwrap_or(t.min) {
                    ok &= fs::write(t.dir.join("scaling_min_freq"), t.min.to_string()).is_ok();
                    ok &= fs::write(t.dir.join("scaling_max_freq"), t.max.to_string()).is_ok();
                } else {
                    ok &= fs::write(t.dir.join("scaling_max_freq"), t.max.to_string()).is_ok();
                    ok &= fs::write(t.dir.join("scaling_min_freq"), t.min.to_string()).is_ok();
                }

                if ok {
                    let quiet = last_log
                        .iter()
                        .any(|(p, at)| p == &t.dir && now.duration_since(*at) < Duration::from_secs(2));
                    if !quiet {
                        last_log.retain(|(p, _)| p != &t.dir);
                        last_log.push((t.dir.clone(), now));
                        logf(&format!(
                            "guard: 外部改写被覆盖 {} min={} max={}",
                            t.dir.display(),
                            t.min,
                            t.max
                        ));
                    }
                } else {
                    backoff.retain(|(p, _)| p != &t.dir);
                    backoff.push((t.dir.clone(), now + Duration::from_secs(5)));
                    logf(&format!(
                        "guard: 回写被拒绝 {}（内核/权限），5s 后重试",
                        t.dir.display()
                    ));
                }
            }
        }

        thread::sleep(Duration::from_millis(20));
    }

    if fd >= 0 {
        unsafe {
            close(fd);
        }
    }
}

fn logf(msg: &str) {
    use std::io::Write;
    if let Ok(mut f) = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open("/data/adb/findingx/log/fxd.log")
    {
        let _ = writeln!(f, "{}", msg);
    }
}
