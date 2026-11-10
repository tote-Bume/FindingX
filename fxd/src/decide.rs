//! engage / release 判定（纯函数，便于单元测试）。
//!
//! 这些条件原来内联在 `cmd_run` 的循环里，无法单独测试；抽出来后
//! 前台门控、负载门控与冷却逻辑都有回归保护。

/// 是否允许 engage（开始投递帧事件）。
///
/// - `target_apps_empty`：全局模式（不按应用过滤）
/// - `tid`：当前目标进程（1 = 无目标）
/// - `fg_active`：目标进程是否在前台
/// - `busy` / `busy_high`：负载与升频阈值
/// - `cooldown_ok`：距上次 release 已过冷却期
pub fn should_engage(
    target_apps_empty: bool,
    tid: u32,
    fg_active: bool,
    busy: i32,
    busy_high: i32,
    cooldown_ok: bool,
) -> bool {
    let gate = target_apps_empty || (tid != 1 && fg_active);
    gate && busy >= busy_high && cooldown_ok
}

/// 是否应该 release（停止投递）。
///
/// - `target_apps_empty`：全局模式
/// - `tid`：目标进程（1 = 无目标）
/// - `fg_active`：目标进程是否在前台
/// - `busy` / `busy_low`：负载与释放阈值
/// - `low_cnt` / `release_confirm`：连续低负载拍数与确认拍数
pub fn should_release(
    target_apps_empty: bool,
    tid: u32,
    fg_active: bool,
    busy: i32,
    busy_low: i32,
    low_cnt: u32,
    release_confirm: u32,
) -> bool {
    let load_release = busy <= busy_low && low_cnt >= release_confirm;
    let target_gone = !target_apps_empty && (tid == 1 || !fg_active);
    load_release || target_gone
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn global_mode_engages_on_load() {
        assert!(should_engage(true, 1, true, 30, 25, true));
        assert!(!should_engage(true, 1, true, 20, 25, true), "低负载不 engage");
        assert!(!should_engage(true, 1, true, 30, 25, false), "冷却期内不 engage");
    }

    #[test]
    fn target_background_never_engages() {
        // 目标进程存在但不在前台（游戏切后台）
        assert!(!should_engage(false, 1234, false, 80, 25, true));
        // 目标在前台
        assert!(should_engage(false, 1234, true, 80, 25, true));
        // 目标消失（tid=1）
        assert!(!should_engage(false, 1, false, 80, 25, true));
    }

    #[test]
    fn releases_on_load_or_target_gone() {
        // 连续低负载达到确认拍数
        assert!(should_release(false, 1234, true, 5, 10, 8, 8));
        // 负载高且目标在前台：不释放
        assert!(!should_release(false, 1234, true, 40, 10, 0, 8));
        // 目标回后台：立即释放
        assert!(should_release(false, 1234, false, 80, 10, 0, 8));
        // 全局模式：fg_active 不参与释放判定
        assert!(!should_release(true, 1, false, 80, 10, 0, 8));
    }

    #[test]
    fn confirm_threshold_respected() {
        assert!(!should_release(false, 1234, true, 5, 10, 7, 8), "未达确认拍数");
        assert!(should_release(false, 1234, true, 5, 10, 8, 8));
    }
}
