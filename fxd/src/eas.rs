//! IFAS + EAS 联动（4.1.00；4.1.01 增加原值落盘与残留修正）。
//!
//! IFAS 负责内核频率决策，EAS（Energy Aware Scheduling）负责调度器选核/选频。
//! 两者目标一致但互不知道对方状态：IFAS 抬频时调度器仍可能把线程压在小核。
//! 本模块在 engage 时提升 top-app 的 uclamp / schedtune 下限，release 时还原，
//! 让 EAS 与 IFAS 同向发力。
//!
//! 原值落盘（4.1.01）：boost 前把节点原值写入 `eas.bak`；崩溃/强杀后再启动时
//! 先按备份恢复，再重新备份。若没有备份、但当前值恰好等于 engage 值（上次残留），
//! 按基线 0 处理——避免把污染值永久当作原值。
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

pub const EAS_BAK: &str = "/data/adb/findingx/backup/eas.bak";

pub struct EasSync {
    /// (path, 原值, engage 值)
    nodes: Vec<(PathBuf, String, String)>,
    /// 是否探测到可写节点
    pub probed: bool,
    /// 启动时修正的崩溃残留节点数
    pub residue_fixed: usize,
}

impl EasSync {
    pub fn probe() -> EasSync {
        // 上次未正常还原的原值（path value 每行一项）
        let saved: Vec<(String, String)> = fs::read_to_string(EAS_BAK)
            .ok()
            .map(|s| {
                s.lines()
                    .filter_map(|l| {
                        let (a, b) = l.split_once(' ')?;
                        Some((a.trim().to_string(), b.trim().to_string()))
                    })
                    .collect()
            })
            .unwrap_or_default();

        let mut nodes = Vec::new();
        let mut residue_fixed = 0;
        for (p, boost) in TARGETS {
            let path = Path::new(p);
            if !path.exists() {
                continue;
            }
            let Ok(cur) = fs::read_to_string(path) else { continue };
            let cur = cur.trim().to_string();
            if cur.is_empty() {
                continue;
            }
            let from_bak = saved
                .iter()
                .find(|(sp, _)| sp == p)
                .map(|(_, v)| v.clone());
            let (orig, residue) = match from_bak {
                Some(v) => (v, false),
                // 没有备份但当前值就是 engage 值：上次残留
                None if cur == boost => ("0".to_string(), true),
                None => (cur, false),
            };
            if residue {
                residue_fixed += 1;
            }
            if residue || saved.iter().any(|(sp, _)| sp == p) {
                // 立刻恢复基线，后续再按需 boost
                let _ = fs::write(path, &orig);
            }
            nodes.push((path.to_path_buf(), orig, boost.to_string()));
        }

        EasSync {
            probed: !nodes.is_empty(),
            residue_fixed,
            nodes,
        }
    }

    /// engage 时提升；首次提升前把原值落盘
    pub fn boost(&self) -> usize {
        if self.nodes.is_empty() {
            return 0;
        }
        if !Path::new(EAS_BAK).exists() {
            let mut s = String::new();
            for (p, orig, _) in &self.nodes {
                s.push_str(&format!("{} {}\n", p.display(), orig));
            }
            if let Some(dir) = Path::new(EAS_BAK).parent() {
                let _ = fs::create_dir_all(dir);
            }
            let _ = fs::write(EAS_BAK, s);
        }
        let mut n = 0;
        for (p, _orig, boost) in &self.nodes {
            if fs::write(p, boost).is_ok() {
                n += 1;
            }
        }
        n
    }

    /// release / 退出时还原并删除备份
    pub fn restore(&self) -> usize {
        let mut n = 0;
        for (p, orig, _boost) in &self.nodes {
            if fs::write(p, orig).is_ok() {
                n += 1;
            }
        }
        let _ = fs::remove_file(EAS_BAK);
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
        let _ = e.residue_fixed;
        let _ = e.boost();
        let _ = e.restore();
    }
}
