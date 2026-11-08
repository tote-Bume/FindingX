#!/system/bin/sh
#
# Finding XS - uninstall.sh
#
# 先让 fxd 走一遍正常的退出还原（SIGTERM → 内核参数/频率上限原值写回），
# 再清数据目录。SF 属性是开机时读取的，卸载后下次开机自然回到系统默认，
# 无需（也无法）在运行中还原。
#

MODDIR=${0%/*}
DATA=/data/adb/findingx

if [ -f "$DATA/fxd.pid" ]; then
    PID=$(cat "$DATA/fxd.pid" 2>/dev/null)
    if [ -n "$PID" ] && kill -0 "$PID" 2>/dev/null; then
        kill -TERM "$PID" 2>/dev/null
        # 给守护进程一点时间做还原
        i=0
        while [ $i -lt 10 ] && kill -0 "$PID" 2>/dev/null; do
            sleep 1
            i=$((i + 1))
        done
        kill -KILL "$PID" 2>/dev/null
    fi
    rm -f "$DATA/fxd.pid"
fi

# 先停看护，避免卸载过程中又被拉起
if [ -f "$DATA/watchdog.pid" ]; then
    WP=$(cat "$DATA/watchdog.pid" 2>/dev/null)
    if [ -n "$WP" ]; then
        kill -TERM "$WP" 2>/dev/null
    fi
fi

rm -rf "$DATA"
exit 0
