//! IFAS + EAS 联动（4.1.00）。
//!
//! IFAS 负责内核频率决策，EAS（Energy Aware Scheduling）负责调度器选核/选频。
//! 两者目标一致但互不知道对方状态：IFAS 抬频时调度器仍可能把线程压在小核。
//! 本模块在 engage 时提升 top-app 的 uclamp / schedtune 下限，release 时还原，
//! 让 EAS 与 IFAS 同向发力。
//!
//! EAS 节点在不同内核/ROM 上布局差异很大（cgroup v1 / v2），全部探测失败时
//! 静默降级，不影响 IFAS 主流程。

use std::fs;
use std::path::{Path, PathBuf};

/// (节点路径, engage 时写入值)
const TARGETS: [(&str, &str); 4] = [
    ("/dev/stune/top-app/schedtune.boost", "10"),
    ("/dev/stune/top-app/uclamp.min", "1024"),
    ("/dev/cpuctl/top-app/cpu.uclamp.min", "1024"),
    ("/sys/fs/cgroup/cpu/top-app/cpu.uclamp.min", "1024"),
];

pub struct EasSync {
    /// (path, 原值, engage 值)
    nodes: Vec<(PathBuf, String, String)>,
    /// 是否探测到可写节点
    pub probed: bool,
}

impl EasSync {
    pub fn probe() -> EasSync {
        let mut nodes = Vec::new();
        for (p, boost) in TARGETS {
            let path = Path::new(p);
            if !path.exists() {
                continue;
            }
            if let Ok(orig) = fs::read_to_string(path) {
                let orig = orig.trim().to_string();
                if orig.is_empty() {
                    continue;
                }
                nodes.push((path.to_path_buf(), orig, boost.to_string()));
            }
        }
        EasSync {
            probed: !nodes.is_empty(),
            nodes,
        }
    }

    /// engage 时提升；返回成功写入的节点数
    pub fn boost(&self) -> usize {
        let mut n = 0;
        for (p, _orig, boost) in &self.nodes {
            if fs::write(p, boost).is_ok() {
                n += 1;
            }
        }
        n
    }

    /// release / 退出时还原；返回成功还原的节点数
    pub fn restore(&self) -> usize {
        let mut n = 0;
        for (p, orig, _boost) in &self.nodes {
            if fs::write(p, orig).is_ok() {
                n += 1;
            }
        }
        n
    }

    /// 供日志：节点列表（短路径）
    pub fn describe(&self) -> String {
        self.nodes
            .iter()
            .map(|(p, _, _)| {
                p.file_name()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_else(|| p.display().to_string())
            })
            .collect::<Vec<_>>()
            .join(", ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn probe_never_panics() {
        let e = EasSync::probe();
        // 测试机（Windows）上通常探测不到节点，probed=false 是合法结果
        let _ = e.probed;
        let _ = e.boost();
        let _ = e.restore();
    }
}
