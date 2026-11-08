#!/system/bin/sh
#
# Finding X - root shell 控制入口
#
# 用法：
#   sh /data/adb/modules/findingx/bin/fx.sh status    状态（含 state.json）
#   sh /data/adb/modules/findingx/bin/fx.sh start     启动 fxd（同 service.sh）
#   sh /data/adb/modules/findingx/bin/fx.sh stop      停止并还原内核参数
#   sh /data/adb/modules/findingx/bin/fx.sh log       查看日志
#   sh /data/adb/modules/findingx/bin/fx.sh param     查看/设置 ifas 参数
#   sh /data/adb/modules/findingx/bin/fx.sh recover   手动还原参数备份
#   sh /data/adb/modules/findingx/bin/fx.sh version   版本
#

MODDIR=${0%/*}
[ -d "$MODDIR" ] || MODDIR=/data/adb/modules/findingx
DATA=/data/adb/findingx
LOG="$DATA/log"

die() { echo "错误: $*"; exit 1; }

cmd_status() {
    "$MODDIR/bin/fxd" status
}

cmd_start() {
    if [ -f "$DATA/fxd.pid" ]; then
        PID=$(cat "$DATA/fxd.pid" 2>/dev/null)
        if [ -n "$PID" ] && kill -0 "$PID" 2>/dev/null; then
            echo "fxd 已在运行 pid=$PID"
            exit 0
        fi
        rm -f "$DATA/fxd.pid"
    fi
    nohup "$MODDIR/bin/fxd" run >/dev/null 2>&1 &
    PID=$!
    echo "$PID" > "$DATA/fxd.pid"
    sleep 1
    if kill -0 "$PID" 2>/dev/null; then
        echo "fxd 已启动 pid=$PID"
    else
        echo "启动失败，查看 $LOG/fxd.log"
        exit 1
    fi
}

cmd_stop() {
    [ -f "$DATA/fxd.pid" ] || die "没有 pidfile（fxd 未运行？）"
    PID=$(cat "$DATA/fxd.pid" 2>/dev/null)
    [ -n "$PID" ] || die "pidfile 为空"
    kill -TERM "$PID" 2>/dev/null || die "进程不存在：$PID"
    i=0
    while [ $i -lt 10 ] && kill -0 "$PID" 2>/dev/null; do
        sleep 1
        i=$((i + 1))
    done
    kill -KILL "$PID" 2>/dev/null
    rm -f "$DATA/fxd.pid"
    echo "fxd 已停止（内核参数已还原，见 $LOG/fxd.log）"
}

cmd_log() {
    for f in fx.log fxd.log sf.log; do
        [ -f "$LOG/$f" ] || continue
        echo "===== $f（末 60 行）====="
        tail -n 60 "$LOG/$f"
    done
}

cmd_param() {
    P=/sys/module/ifas/parameters
    if [ -z "$2" ]; then
        ls "$P" 2>/dev/null | while read -r k; do
            printf '%s=%s\n' "$k" "$(cat "$P/$k" 2>/dev/null)"
        done
        return
    fi
    case "$2" in
        *=*) echo "仅支持查看：fx.sh param 或 fx.sh param <name>" ;;
        *) cat "$P/$2" 2>/dev/null || echo "无此参数：$2" ;;
    esac
}

cmd_recover() {
    "$MODDIR/bin/fxd" recover
}

case "$1" in
status) cmd_status "$@" ;;
start) cmd_start ;;
stop) cmd_stop ;;
log) cmd_log ;;
param) cmd_param "$@" ;;
recover) cmd_recover ;;
version)
    grep -E '^(version|versionCode)=' "$MODDIR/module.prop"
    "$MODDIR/bin/fxd" version
    ;;
"") die "用法：fx.sh status|start|stop|log|param|recover|version" ;;
*) die "未知命令：$1" ;;
esac
exit 0
