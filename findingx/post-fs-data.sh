#!/system/bin/sh
#
# Finding X - post-fs-data.sh
#
# SF 引擎：debug.sf.* 属性由 SurfaceFlinger 在进程启动时读取一次，
# 运行中修改无效。本阶段是 root 能介入的最早时机，属性统一在此写入。
# 语义与 SF-Smooth 1.0.3 对齐（默认值不冲突）。
#
# 本脚本只写属性，不动任何文件、不杀任何进程。
#

MODDIR=${0%/*}
CFG="/data/adb/findingx/sf.conf"
[ -f "$CFG" ] || CFG="$MODDIR/config/sf.conf"
LOG="/data/adb/findingx/log/sf.log"

mkdir -p /data/adb/findingx/log 2>/dev/null

log() {
    printf '%s %s\n' "$(date '+%m-%d %H:%M:%S' 2>/dev/null)" "$*" >>"$LOG" 2>/dev/null
}

cfg_get() {
    _k="$1"; _d="$2"
    _v=$(grep -m1 "^${_k}=" "$CFG" 2>/dev/null | cut -d= -f2-)
    [ -z "$_v" ] && echo "$_d" || echo "$_v"
}

# 属性服务在 boot 早期可能未就绪，resetprop 会阻塞。
# 用 timeout 包一层，避免单个属性写不进去把整个 post-fs-data 卡住
# （Magisk 的 post-fs-data 有超时，但被拖慢同样会延长启动）。
TO=""
command -v timeout >/dev/null 2>&1 && TO="timeout 2"

setprop2() {
    if command -v resetprop >/dev/null 2>&1; then
        ${TO} resetprop "$1" "$2" 2>/dev/null && log "  resetprop $1=$2" && return 0
    fi
    ${TO} setprop "$1" "$2" 2>/dev/null && log "  setprop $1=$2" && return 0
    log "  FAILED $1=$2"
    return 1
}

log "=== post-fs-data start ==="

if [ ! -f "$CFG" ]; then
    log "配置不存在，跳过：$CFG"
    exit 0
fi

if [ "$(cfg_get SF_ENABLED 1)" != "1" ]; then
    log "SF_ENABLED 不为 1，不写入任何属性"
    exit 0
fi

# ---------- 合成背压（默认开） ----------
[ "$(cfg_get SF_GL_BACKPRESSURE 1)" = "1" ] && setprop2 debug.sf.enable_gl_backpressure 1
[ "$(cfg_get SF_PREDICTIVE_BACKPRESSURE 1)" = "1" ] && setprop2 debug.sf.enable_predictive_backpressure 1

# ---------- 图层缓存（默认关：部分设备会闪屏） ----------
[ "$(cfg_get SF_LAYER_CACHING 0)" = "1" ] && setprop2 debug.sf.enable_layer_caching 1

# ---------- 帧率策略（默认开，风险中） ----------
if [ "$(cfg_get SF_FRAME_RATE_OVERRIDE 1)" = "1" ]; then
    setprop2 debug.sf.enable_frame_rate_override 1
    THRESH=$(cfg_get SF_FRAME_RATE_MULTIPLE_THRESHOLD "")
    [ -n "$THRESH" ] && [ "$THRESH" != "0" ] && setprop2 debug.sf.frame_rate_multiple_threshold "$THRESH"
fi

IDLE=$(cfg_get SF_IDLE_TIMER_MS 0)
[ -n "$IDLE" ] && [ "$IDLE" != "0" ] && setprop2 debug.sf.set_idle_timer_ms "$IDLE"

# ---------- 高风险项（默认开） ----------
if [ "$(cfg_get SF_LATCH_UNSIGNALED 1)" = "1" ]; then
    log "警告：启用 latch_unsignaled（可能出现画面撕裂）"
    setprop2 debug.sf.latch_unsignaled 1
fi

log "=== post-fs-data done ==="
exit 0
