#!/system/bin/sh
ui_print "- FindingX-WebUI补全计划 0.0.15"
CORE=/data/adb/modules/findingx
[ -d "$CORE" ] || abort "请先安装 FindingX 核心模块"
[ -x "$CORE/bin/fx-agent" ] || abort "核心模块 fx-agent 不可用"
[ -f "$MODPATH/webroot/index.html" ] || abort "WebUI 文件缺失"
set_perm_recursive "$MODPATH" 0 0 0755 0644
set_perm "$MODPATH/customize.sh" 0 0 0755
set_perm "$MODPATH/webui.sh" 0 0 0755
ui_print "- 静态 WebUI 可在模块管理器中直接使用"
ui_print "- Mesop companion 位于 mesop-server/，需在 Python 主机安装依赖后启动"
