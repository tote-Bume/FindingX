#!/usr/bin/env python3
"""Finding XS WebUI 构建：findingx/webroot-src/*.ts -> findingx/webroot/ui.js

用法：
    python build/webui.py            # 编译并覆盖 findingx/webroot/ui.js
    python build/webui.py --dry-run  # 只编译到 webroot-src/dist 并校验，不覆盖 ui.js

工具链查找顺序：XS_TSC 环境变量 -> 仓库旁 .tmp/tools/tsc/tsc.exe -> PATH 上的 tsc。
找不到 tsc 时退出码为 0（保留现有 ui.js），只打印警告——保证没有工具链时
构建流程不会被打断。
"""

import argparse
import os
import shutil
import subprocess
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
SRC_DIR = os.path.join(ROOT, "findingx", "webroot-src")
DIST_DIR = os.path.join(SRC_DIR, "dist")
OUT = os.path.join(ROOT, "findingx", "webroot", "ui.js")

HEADER = "/* Finding XS WebUI - generated from webroot-src by build/webui.py; do not edit */\n"


def find_tsc():
    env = os.environ.get("XS_TSC")
    if env and os.path.isfile(env):
        return env
    cand = os.path.join(ROOT, ".tmp", "tools", "tsc", "tsc.exe")
    if os.path.isfile(cand):
        return cand
    found = shutil.which("tsc") or shutil.which("tsc.exe")
    return found


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--dry-run", action="store_true", help="编译并校验，不覆盖 ui.js")
    args = ap.parse_args()

    tsc = find_tsc()
    if not tsc:
        print("! 未找到 tsc（XS_TSC / .tmp/tools/tsc/tsc.exe / PATH），跳过 WebUI 编译")
        return 0

    if os.path.isdir(DIST_DIR):
        shutil.rmtree(DIST_DIR)

    r = subprocess.run([tsc, "-p", SRC_DIR], capture_output=True, text=True)
    if r.stdout.strip():
        print(r.stdout.strip())
    if r.returncode != 0:
        if r.stderr.strip():
            print(r.stderr.strip(), file=sys.stderr)
        return 1

    if not os.path.isdir(DIST_DIR):
        print("! tsc 未产出 dist/，检查 tsconfig.json 的 outDir")
        return 1

    files = sorted(f for f in os.listdir(DIST_DIR) if f.endswith(".js"))
    if not files:
        print("! dist 为空，检查 src/*.ts")
        return 1

    chunks = [HEADER]
    for f in files:
        chunks.append("/* ---- %s ---- */\n" % f)
        chunks.append(open(os.path.join(DIST_DIR, f), encoding="utf-8").read())
    out = "\n".join(chunks)

    node = shutil.which("node")
    if args.dry_run:
        tmp = os.path.join(DIST_DIR, "_ui.js")
        open(tmp, "w", encoding="utf-8", newline="\n").write(out)
        print("dry-run: %d modules -> %d bytes" % (len(files), len(out)))
        if node:
            r = subprocess.run([node, "--check", tmp], capture_output=True, text=True)
            if r.returncode != 0:
                print(r.stderr.strip(), file=sys.stderr)
                return 1
            print("node --check: OK")
        return 0

    open(OUT, "w", encoding="utf-8", newline="\n").write(out)
    print("OK %s  %d bytes, %d modules" % (OUT, len(out), len(files)))

    if node:
        r = subprocess.run([node, "--check", OUT], capture_output=True, text=True)
        if r.returncode != 0:
            print(r.stderr.strip(), file=sys.stderr)
            return 1
        print("node --check: OK")
    return 0


if __name__ == "__main__":
    sys.exit(main())
