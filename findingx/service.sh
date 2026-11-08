#!/system/bin/sh
#
# Finding XS - service.sh
#
# 开机（late_start/service 阶段）拉起 fxd 守护进程。
# fxd 自身完成：内核参数备份与校准 → 采样循环 → 退出时全量还原。
# 也就是说 service.sh 只负责"拉起"，不做任何内核状态修改。
#

MODDIR=${0%/*}
DATA=/data/adb/findingx
LOG="$DATA/log/fx.log"

mkdir -p "$DATA/log" 2>/dev/null

log() {
    printf '%s %s\n' "$(date '+%m-%d %H:%M:%S' 2>/dev/null)" "$*" >>"$LOG" 2>/dev/null
}

# 数据配置缺则补（卸载重装/首次安装兜底）
# 注意用 MODDIR：service.sh 里没有 MODPATH（那是 customize.sh 才有的变量），
# 之前写 $MODPATH 时路径为空，配置文件一旦缺失就永远补不回来。
[ -f "$DATA/findingx.conf" ] || cp "$MODDIR/config/findingx.conf" "$DATA/findingx.conf" 2>/dev/null
[ -f "$DATA/sf.conf" ] || cp "$MODDIR/config/sf.conf" "$DATA/sf.conf" 2>/dev/null

# 清理上次残留的 fxd。
# 模块更新后，旧进程仍在跑旧代码（二进制被替换，进程还持有旧 inode），
# 新版本再起一个就会有两个实例同时写内核参数。先终止旧的再启动。
if [ -f "$DATA/fxd.pid" ]; then
    OLDPID=$(cat "$DATA/fxd.pid" 2>/dev/null)
    if [ -n "$OLDPID" ] && kill -0 "$OLDPID" 2>/dev/null; then
        log "终止残留 fxd：$OLDPID"
        kill -TERM "$OLDPID" 2>/dev/null
        sleep 1
        kill -KILL "$OLDPID" 2>/dev/null
    elif [ -n "$OLDPID" ]; then
        log "清理残留 pidfile：$OLDPID"
    fi
    rm -f "$DATA/fxd.pid"
fi

log "=== service start ==="

# SF cpuset（SF-Smooth 补全项）：SF_BOOST_CPUSET=1 时把 surfaceflinger
# 放进指定 cpuset 组。运行时生效，不需重启；改 sf.conf 后重启服务应用。
# 放在 ENABLED 检查之前：ENABLED=0（仅 SF 引擎）时同样生效。
SF_BOOST_CPUSET=$(grep -m1 '^SF_BOOST_CPUSET=' "$DATA/sf.conf" 2>/dev/null | cut -d= -f2-)
[ -z "$SF_BOOST_CPUSET" ] && SF_BOOST_CPUSET=0
if [ "$SF_BOOST_CPUSET" = "1" ]; then
    GROUP=$(grep -m1 '^SF_CPUSET_GROUP=' "$DATA/sf.conf" 2>/dev/null | cut -d= -f2-)
    [ -z "$GROUP" ] && GROUP=top-app
    CSET_DIR="/dev/cpuset/$GROUP"
    if [ -d "$CSET_DIR" ] && [ -w "$CSET_DIR/tasks" ]; then
        N=0
        for p in $(pidof surfaceflinger 2>/dev/null); do
            if echo "$p" > "$CSET_DIR/tasks" 2>/dev/null; then
                N=$((N + 1))
            fi
        done
        log "sf cpuset: 已移动 $N 个 surfaceflinger 进程到 $GROUP"
    else
        log "! sf cpuset: 组不存在或不可写：$CSET_DIR"
    fi
fi

# 侧载 ifas.ko：仅在 SIDELOAD=1 时尝试。
# 1.10.4 起默认关闭：insmod -f 强制加载未签名 ko 在 Zygisk/LSPosed
# 环境会把内核拖死（开机卡死，需安全模式恢复）。
SIDELOAD=$(grep -m1 '^SIDELOAD=' "$DATA/findingx.conf" 2>/dev/null | cut -d= -f2-)
[ -z "$SIDELOAD" ] && SIDELOAD=0

if [ "$SIDELOAD" != "1" ]; then
    log "SIDELOAD=0，跳过侧载（模块不再内置 ko；需要时把对应内核版本的 ifas.ko 放到 bin/ 再设 SIDELOAD=1）"
elif [ ! -d /sys/module/ifas ]; then
    if [ -f "$MODDIR/bin/ifas.ko" ]; then
        if insmod "$MODDIR/bin/ifas.ko" 2>/dev/null; then
            log "侧载 ifas.ko 成功"
        elif insmod -f "$MODDIR/bin/ifas.ko" 2>/dev/null; then
            log "侧载 ifas.ko 成功（强制模式）"
        else
            log "! 侧载 ifas.ko 失败（签名/vermagic 限制），IFAS 通道不可用"
        fi
    else
        log "! 未找到 bin/ifas.ko（请按内核版本自行放入），跳过侧载"
    fi
else
    log "ifas.ko 已由系统加载，跳过侧载"
fi

# IFAS 引擎总开关（配置里 ENABLED=0 可只跑 SF）
ENABLED=$(grep -m1 '^ENABLED=' "$DATA/findingx.conf" 2>/dev/null | cut -d= -f2-)
[ -z "$ENABLED" ] && ENABLED=1

if [ "$ENABLED" != "1" ]; then
    log "ENABLED=0，不启动 fxd（仅 SF 引擎生效）"
    exit 0
fi

if [ ! -x "$MODDIR/bin/fxd" ]; then
    log "! 缺少 fxd 二进制：$MODDIR/bin/fxd"
    exit 1
fi

nohup "$MODDIR/bin/fxd" run >/dev/null 2>&1 &
NEWPID=$!
echo "$NEWPID" > "$DATA/fxd.pid"
log "fxd 已启动 pid=$NEWPID"

# 等一拍确认它活着（启动即崩要有日志可查）
sleep 2
if kill -0 "$NEWPID" 2>/dev/null; then
    log "fxd 存活确认 pid=$NEWPID"
else
    log "! fxd 启动后 2s 内退出，查看 $DATA/log/fxd.log"
fi

# 看护进程：软重启（stop; start）只重启 framework，本脚本不会重跑；
# 若 fxd 被带走，由 watchdog 每 15s 检查并拉起。
if [ -x "$MODDIR/bin/watchdog.sh" ]; then
    nohup "$MODDIR/bin/watchdog.sh" >/dev/null 2>&1 &
    log "watchdog 已启动 pid=$!"
else
    log "! 缺少 watchdog.sh，软重启后不会自动恢复"
fi

log "=== service done ==="
exit 0
