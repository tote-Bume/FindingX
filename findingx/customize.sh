#!/system/bin/sh
#
# Finding XS - customize.sh
#
# 只做环境检查与数据目录初始化，不修改任何内核状态。
# 文件由 Magisk/KernelSU 自动解压到 $MODPATH。
#

SKIPUNZIP=0

ui_print "****************************************"
ui_print " Finding XS, Achieving Success"
ui_print " IFAS + SF 双引擎（反汇编修正版）"
ui_print "****************************************"

# ---- 架构检查 ----
ARCH=$(getprop ro.product.cpu.abi)
if [ "$ARCH" != "arm64-v8a" ]; then
    ui_print "! 当前架构：$ARCH"
    ui_print "! 仅支持 arm64-v8a，安装中止"
    abort
fi
ui_print "- 架构检查通过：arm64-v8a"

# ---- ko 存在性检查（只警告，不中断） ----
if [ -e /proc/perfmgr/perf_ioctl ]; then
    ui_print "- 检测到 /proc/perfmgr/perf_ioctl：IFAS 通道可用"
else
    ui_print "! 未找到 /proc/perfmgr/perf_ioctl"
    ui_print "! IFAS 引擎将空转（SF 引擎不受影响）"
fi

NPARAM=$(ls /sys/module/ifas/parameters 2>/dev/null | wc -l | tr -d ' ')
if [ -n "$NPARAM" ] && [ "$NPARAM" -gt 0 ]; then
    ui_print "- ifas.ko 参数节点：$NPARAM 个"
else
    ui_print "! /sys/module/ifas/parameters 不可读，参数校准跳过"
fi

# 内置 ko：系统未加载时由 service.sh 尝试侧载（GKI 强制签名下可能被拒绝）
if [ -f "$MODPATH/bin/ifas.ko" ]; then
    ui_print "- 检测到 bin/ifas.ko（系统未加载时可开机侧载）"
else
    ui_print "- 未内置 ifas.ko（需要侧载时按内核版本自行放入 bin/）"
fi

# ---- 数据目录 ----
DATA=/data/adb/findingx
mkdir -p "$DATA/log" "$DATA/backup"
chmod 755 "$DATA"

# 默认配置：已存在则保留用户改动
if [ ! -f "$DATA/findingx.conf" ]; then
    cp "$MODPATH/config/findingx.conf" "$DATA/findingx.conf"
    ui_print "- 已安装默认主配置（$DATA/findingx.conf）"
else
    # 1.9.5 迁移：81/81 的旧配置（上限 = 恢复温度，门控会在边界反复抖动）改为 60/52
    OLD_LIMIT=$(grep -m1 '^TEMP_LIMIT=' "$DATA/findingx.conf" 2>/dev/null | cut -d= -f2)
    OLD_RESUME=$(grep -m1 '^TEMP_RESUME=' "$DATA/findingx.conf" 2>/dev/null | cut -d= -f2)
    if [ "$OLD_LIMIT" = "81" ] && [ "$OLD_RESUME" = "81" ]; then
        TMP="$DATA/findingx.conf.tmp.$$"
        while IFS= read -r line || [ -n "$line" ]; do
            case "$line" in
            TEMP_LIMIT=*) printf 'TEMP_LIMIT=60\n' >> "$TMP" ;;
            TEMP_RESUME=*) printf 'TEMP_RESUME=52\n' >> "$TMP" ;;
            *) printf '%s\n' "$line" >> "$TMP" ;;
            esac
        done < "$DATA/findingx.conf"
        if [ -s "$TMP" ]; then
            mv "$TMP" "$DATA/findingx.conf"
            ui_print "- 迁移温度配置：81/81 → 60/52（回差不足会导致门控抖动）"
        else
            rm -f "$TMP"
        fi
    else
        ui_print "- 已有主配置，保留用户改动"
    fi
fi
if [ ! -f "$DATA/sf.conf" ]; then
    cp "$MODPATH/config/sf.conf" "$DATA/sf.conf"
    ui_print "- 已安装默认 SF 配置（$DATA/sf.conf）"
else
    ui_print "- 已有 SF 配置，保留用户改动"
fi

# ---- 内核版本识别（刷入时完成，决定运行策略）----
# ifas.ko 随内核有三代，CPU/GPU/CONNECT 的 ABI 相同（0x4028 系列 + 40 字节），
# 只有 6.18 多了 SF 通道（0x4040672d + 64 字节）：
#   6.6.x   36 参数，无 SF
#   6.12.x  37 参数，无 SF
#   6.18.x  52 参数，含 SF
# 4.0.04 起 SF 通道不再按内核版本门控：所有内核都尝试发送，
# 旧内核没有 0x4040672d，失败后自动降级为每 60s 探测一次。
KREL=$(uname -r 2>/dev/null)
[ -z "$KREL" ] && KREL=$(cat /proc/sys/kernel/osrelease 2>/dev/null)
KMAJ=$(printf '%s' "$KREL" | cut -d. -f1)
KMIN=$(printf '%s' "$KREL" | cut -d. -f2)
KPROFILE="$KMAJ.$KMIN"
case "$KPROFILE" in
    6.6)
        ui_print "- 内核 $KREL -> 策略 6.6（36 参数；SF 通道仍会尝试，失败自动降级）"
        ;;
    6.12)
        ui_print "- 内核 $KREL -> 策略 6.12（37 参数；SF 通道仍会尝试，失败自动降级）"
        ;;
    6.18)
        ui_print "- 内核 $KREL -> 策略 6.18（52 参数，含 SF 通道 0x4040672d）"
        ;;
    *)
        ui_print "- 内核 $KREL -> 未识别，按旧 ABI 运行（SF 通道仍会尝试，失败自动降级）"
        KPROFILE="auto"
        ;;
esac

# 写进主配置：已有则替换，没有则追加
if [ -f "$DATA/findingx.conf" ]; then
    KPTMP="$DATA/findingx.conf.kp.$$"
    KPFOUND=0
    while IFS= read -r kpline; do
        case "$kpline" in
            KERNEL_PROFILE=*)
                printf 'KERNEL_PROFILE=%s\n' "$KPROFILE"
                KPFOUND=1
                ;;
            *)
                printf '%s\n' "$kpline"
                ;;
        esac
    done < "$DATA/findingx.conf" > "$KPTMP"
    if [ "$KPFOUND" = "0" ]; then
        printf '\n# 刷入时识别到的内核策略（customize.sh 写入）\nKERNEL_PROFILE=%s\n' "$KPROFILE" >> "$KPTMP"
    fi
    mv "$KPTMP" "$DATA/findingx.conf"
    ui_print "- 已写入 KERNEL_PROFILE=$KPROFILE"
fi

# ---- 权限 ----
set_perm_recursive "$MODPATH" 0 0 0755 0644
set_perm "$MODPATH/bin/fxd" 0 0 0755
set_perm "$MODPATH/bin/fx.sh" 0 0 0755
set_perm "$MODPATH/bin/watchdog.sh" 0 0 0755
set_perm "$MODPATH/post-fs-data.sh" 0 0 0755
set_perm "$MODPATH/service.sh" 0 0 0755
set_perm "$MODPATH/uninstall.sh" 0 0 0755

ui_print "- 安装完成：重启后生效"
ui_print "  IFAS 引擎：开机由 service.sh 拉起 fxd 守护"
ui_print "  SF  引擎：post-fs-data 阶段写属性，本次开机即生效"
ui_print "  控制：编辑 /data/adb/findingx/findingx.conf 或使用 bin/fx.sh（4.1.00 起无 WebUI）"
ui_print "****************************************"
