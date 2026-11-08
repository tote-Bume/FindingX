# -*- coding: utf-8 -*-
"""Finding X 模块打包（唯一入口）。

用法：
    python build/pack.py --version 2.2.21 --code 10076
    python build/pack.py --version 2.2.21 --code 10076 --out D:/XM-3/FindingX-2.2.21-10076.zip

约定：
- 源目录固定为仓库根下的 findingx/，产物写到仓库根。
- module.prop 的 version / versionCode 由参数覆盖，其余（name/author/description）沿用源文件。
- 打包前执行守卫，任一失败即中止（退出码 1）。
"""
import argparse
import os
import re
import shutil
import sys
import zipfile

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
SRC = os.path.join(ROOT, "findingx")
FILES = ["bin", "config", "docs", "webroot", "customize.sh",
         "post-fs-data.sh", "service.sh", "uninstall.sh", "webui.sh"]

FORBIDDEN = ("thread_allocation", "miui", "joyose", "oiface", "oplus", "hyperos", "coloros")


def fail(msg):
    print("FAIL:", msg)
    sys.exit(1)


def build_prop(version, code):
    src = os.path.join(SRC, "module.prop")
    if not os.path.exists(src):
        fail("missing findingx/module.prop")
    out = []
    for line in open(src, encoding="utf-8").read().splitlines():
        if line.startswith("version="):
            out.append("version=" + version)
        elif line.startswith("versionCode="):
            out.append("versionCode=" + str(code))
        else:
            out.append(line)
    return "\n".join(out) + "\n"


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--version", required=True)
    ap.add_argument("--code", required=True)
    ap.add_argument("--out", default=None)
    ap.add_argument("--stage-suffix", default=None)
    args = ap.parse_args()

    out = args.out or os.path.join(ROOT, "FindingXS-%s-%s.zip" % (args.version, args.code))
    stage = os.path.join(os.environ.get("TMPDIR", "/tmp"),
                         "fx-stage-" + args.version + "-" + str(args.code))
    if os.path.exists(stage):
        shutil.rmtree(stage)
    os.makedirs(stage)

    for name in FILES:
        s = os.path.join(SRC, name)
        if not os.path.exists(s):
            fail("missing " + s)
        d = os.path.join(stage, name)
        if os.path.isdir(s):
            shutil.copytree(s, d)
        else:
            shutil.copyfile(s, d)

    prop = build_prop(args.version, args.code)
    with open(os.path.join(stage, "module.prop"), "w", encoding="utf-8", newline="\n") as f:
        f.write(prop)

    # 文本文件统一 LF
    for root, _, files in os.walk(stage):
        for fn in files:
            if fn.endswith((".sh", ".conf", ".prop", ".css", ".js", ".html")):
                p = os.path.join(root, fn)
                data = open(p, "rb").read().replace(b"\r\n", b"\n")
                open(p, "wb").write(data)

    if os.path.exists(out):
        os.remove(out)
    with zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED) as z:
        for root, _, files in os.walk(stage):
            for fn in files:
                full = os.path.join(root, fn)
                rel = os.path.relpath(full, stage).replace("\\", "/")
                z.write(full, rel)

    # ---- 守卫 ----
    with zipfile.ZipFile(out) as z:
        names = sorted(z.namelist())
        if z.testzip() is not None:
            fail("crc error")
        if "README.md" in names:
            fail("README.md must not be packed")
        if any(n == "bin/ifas.ko" for n in names):
            fail("bin/ifas.ko must not be bundled")
        if not any(n.startswith("webroot/") for n in names):
            fail("webroot missing")
        for need in ("bin/fxd", "bin/fx.sh", "bin/watchdog.sh", "webui.sh"):
            if need not in names:
                fail("missing " + need)

        conf = z.read("config/findingx.conf").decode("utf-8")
        for key in ("TEMP_LIMIT=0", "ENABLE_SF_IOCTL=0", "KERNEL_PROFILE=auto"):
            if key not in conf:
                fail("config default drift: expected " + key)

        for n in names:
            if n.endswith((".sh", ".conf")):
                text = z.read(n).decode("utf-8", "ignore").lower()
                for bad in FORBIDDEN:
                    if bad in text:
                        fail("forbidden content in %s: %s" % (n, bad))

        prop_z = z.read("module.prop").decode("utf-8")
        if ("version=" + args.version) not in prop_z:
            fail("version not written")
        if ("versionCode=" + str(args.code)) not in prop_z:
            fail("versionCode not written")

        print("OK %s  %d bytes, %d entries" % (out, os.path.getsize(out), len(names)))
        print("   " + " | ".join(prop_z.splitlines()[1:4]))
        print("   bin/fxd: %d B" % z.getinfo("bin/fxd").file_size)


if __name__ == "__main__":
    main()
