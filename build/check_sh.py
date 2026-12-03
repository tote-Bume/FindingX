#!/usr/bin/env python3
"""静态检查：shell 脚本配对 + 配置键一致性 + module.prop 必需字段。

由 build/check.ps1 调用；退出码非 0 表示有错误。
"""

import os
import re
import shlex
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
FINDINGX = os.path.join(ROOT, "findingx")

SHELLS = [
    "service.sh",
    "customize.sh",
    "uninstall.sh",
    "post-fs-data.sh",
    "bin/fx.sh",
    "bin/watchdog.sh",
    "bin/scene_bridge.sh",
]

errors = []

# 1) shell 关键字配对（shlex 能正确处理引号与转义）
for rel in SHELLS:
    p = os.path.join(FINDINGX, rel)
    if not os.path.isfile(p):
        errors.append(f"missing {rel}")
        continue
    s = open(p, encoding="utf-8").read()
    try:
        toks = list(shlex.shlex(s, posix=True, punctuation_chars=True))
    except ValueError as e:
        errors.append(f"{rel}: lex error: {e}")
        continue
    for a, b in (("case", "esac"), ("if", "fi"), ("do", "done")):
        na, nb = toks.count(a), toks.count(b)
        if na != nb:
            errors.append(f"{rel}: {a}/{b} {na}/{nb}")

# Watchdog state must remain keyed by engine name after set -- parses values.
watchdog = open(os.path.join(FINDINGX, "bin", "watchdog.sh"), encoding="utf-8").read()
for fn in ("may_restart", "mark_alive"):
    match = re.search(r"(?ms)^" + fn + r"\(\)\s*\{(.*?)^\}", watchdog)
    if not match or not re.search(r"(?m)^\s*NAME=\$1\s*$", match.group(1)):
        errors.append(f"watchdog {fn}: preserve engine name before set --")
if 'st_put "$NAME"' not in watchdog:
    errors.append("watchdog: state writes must use preserved engine name")

# 2) 配置键 vs Zig config parser
conf = open(os.path.join(FINDINGX, "config", "findingx.conf"), encoding="utf-8").read()
rules = open(os.path.join(ROOT, "fxd-zig", "src", "config.zig"), encoding="utf-8").read()
conf_keys = set(re.findall(r"(?m)^([A-Z][A-Z0-9_]*)=", conf))
parsed = set(re.findall(r'"([A-Z][A-Z0-9_]*)"\)', rules))
# These keys belong to sibling processes or the shared migration marker.
non_fxd_keys = {"AGENT_ENABLE", "THREAD_DAEMON", "CONF_VERSION"}
missing = sorted((conf_keys - non_fxd_keys) - parsed)
if missing:
    errors.append(f"conf keys not parsed by Zig config.zig: {missing}")

# 3) module.prop 必需字段
prop = open(os.path.join(FINDINGX, "module.prop"), encoding="utf-8").read()
for key in ("id=", "name=", "version=", "versionCode=", "author=", "description="):
    if key not in prop:
        errors.append(f"module.prop missing {key}")

if errors:
    print("check_sh: FAIL")
    for e in errors:
        print("  -", e)
    sys.exit(1)

print(
    "check_sh: OK (%d shells, %d conf keys, all parsed)"
    % (len(SHELLS), len(conf_keys))
)
