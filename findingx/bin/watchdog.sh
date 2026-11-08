#!/system/bin/sh
#
# Finding X - watchdog.sh
#
# 看护 fxd：每 15 秒检查一次，不存活就拉起。
#
# 为什么需要它：软重启（stop; start）只重启 Android framework，内核不重启，
# 而 service.sh 只在开机时由 init 执行一次——软重启后若 fxd 被带走，
# 没有任何人会把它拉回来。这个脚本由 service.sh 以 nohup 启动，常驻到下次开机。
#

DATA=/data/adb/findingx
MODDIR=${0%/*}/..
FXD="$MODDIR/bin/fxd"
CONF="$DATA/findingx.conf"
PIDF="$DATA/fxd.pid"
WATCH_PID="$DATA/watchdog.pid"

echo $$ > "$WATCH_PID" 2>/dev/null

while :; do
    sleep 15

    # 配置文件不在（卸载中）就静默等待
    if [ ! -f "$CONF" ]; then
        continue
    fi

    # ENABLED=0 时什么都不做
    EN=$(grep -m1 '^ENABLED=' "$CONF" 2>/dev/null | cut -d= -f2-)
    if [ "$EN" != "1" ]; then
        continue
    fi

    # fxd 还活着就跳过
    if [ -f "$PIDF" ]; then
        P=$(cat "$PIDF" 2>/dev/null)
        if [ -n "$P" ] && kill -0 "$P" 2>/dev/null; then
            continue
        fi
    fi

    # 拉起（fxd 自带防双实例，重复拉起会自行退出）
    nohup "$FXD" run >/dev/null 2>&1 &
    echo $! > "$PIDF"
done
