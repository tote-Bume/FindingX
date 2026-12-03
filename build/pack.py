"""FindingX 模块打包（唯一入口）。

用法:
    python build/pack.py --version 0.0.1 --code 1
    python build/pack.py --version 0.0.1 --code 1 --out D:/XM-3/FindingX-0.0.1-1.zip

约定:
- 源目录固定为仓库根下的 findingx/，产物写到仓库根。
- module.prop 的 version / versionCode 由参数覆盖，其余（name/author/description）沿用源文件。
- 打包前执行守卫，任一失败即中止（退出码 1）。
- CHANGELOG 单一来源:打包成功后自动把本版本条目(产物名/字节数/SHA256/UTC 时间)
  前插进仓库根 CHANGELOG.md——本地构建与 CI 共用这一条写入路径,消除
  "pack.py 写 module.prop / CI 提取 tag / CHANGELOG 手工记"三处漂移。
  已存在同版本条目时跳过(重复打包不重复记)。
- Markdown 文档不随模块发布；CHANGELOG 仅保留在源码仓库。
"""
import argparse
import datetime
import hashlib
import os
import re
import shutil
import sys
import zipfile

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
SRC = os.path.join(ROOT, "findingx")
FILES = ["bin", "config", "customize.sh", "post-fs-data.sh",
         "service.sh", "uninstall.sh"]

FORBIDDEN = ("miui", "joyose", "oiface", "oplus", "hyperos", "coloros")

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

def changelog_upsert(version, zip_path, zip_bytes, sha256):
    """把本版本条目前插进根 CHANGELOG.md。已存在同版本条目则跳过。

    返回动作字符串("inserted"/"skipped"/"created")。
    """
    log_path = os.path.join(ROOT, "CHANGELOG.md")
    ts = datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")
    entry = (
        "## %s\n\n"
        "- 产物: `%s` (%d bytes)\n"
        "- SHA256: `%s`\n"
        "- 构建时间: %s\n\n"
    ) % (version, os.path.basename(zip_path), zip_bytes, sha256, ts)

    if os.path.exists(log_path):
        text = open(log_path, encoding="utf-8").read()
        if re.search(r"^## %s\s*$" % re.escape(version), text, re.M):
            return "skipped"
        open(log_path, "w", encoding="utf-8", newline="\n").write(entry + text)
        return "inserted"
    open(log_path, "w", encoding="utf-8", newline="\n").write(
        "# Finding XS Changelog\n\n" + entry)
    return "created"

def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--version", required=True)
    ap.add_argument("--code", required=True)
    ap.add_argument("--out", default=None)
    ap.add_argument("--stage-suffix", default=None)
    ap.add_argument("--skip-changelog", action="store_true",
                    help="do not write a changelog entry (for CI validation builds)")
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

    for junk in (os.path.join(stage, "webroot"),
                 os.path.join(stage, "bin", "webui.sh")):
        if os.path.isdir(junk):
            shutil.rmtree(junk)
        elif os.path.exists(junk):
            os.remove(junk)

    prop = build_prop(args.version, args.code)
    with open(os.path.join(stage, "module.prop"), "w", encoding="utf-8", newline="\n") as f:
        f.write(prop)

    for root, _, files in os.walk(stage):
        for fn in files:
            if fn.lower().endswith(".md"):
                os.remove(os.path.join(root, fn))
                continue
            if fn.endswith((".sh", ".conf", ".prop", ".css", ".js", ".html", ".md")):
                p = os.path.join(root, fn)
                data = open(p, "rb").read().replace(b"\r\n", b"\n")
                open(p, "wb").write(data)

    if os.path.exists(out):
        os.remove(out)
    with zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as z:
        for root, _, files in os.walk(stage):
            for fn in files:
                full = os.path.join(root, fn)
                rel = os.path.relpath(full, stage).replace("\\", "/")
                z.write(full, rel)

    with zipfile.ZipFile(out) as z:
        names = sorted(z.namelist())
        if z.testzip() is not None:
            fail("crc error")
        if "README.md" in names:
            fail("README.md must not be packed")
        if any(n.lower().endswith(".md") for n in names):
            fail("Markdown files must not be packed")
        if any(n == "bin/ifas.ko" for n in names):
            fail("bin/ifas.ko must not be bundled")

        if "bin/webui.sh" in names or any(n.startswith("webroot/") for n in names):
            fail("WebUI must not be bundled (removed in 4.31.01)")
        for need in ("bin/fxd", "bin/fx.sh", "bin/watchdog.sh", "bin/xtsd", "bin/fx-agent", "bin/scene_bridge.sh"):
            if need not in names:
                fail("missing " + need)

        conf = z.read("config/findingx.conf").decode("utf-8")
        for key in ("KERNEL_PROFILE=auto",):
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

    sha256 = hashlib.sha256(open(out, "rb").read()).hexdigest()
    if args.skip_changelog:
        print("   changelog: skipped")
    else:
        action = changelog_upsert(args.version, out, os.path.getsize(out), sha256)
        print("   changelog: %s (entry %s)" % (action, args.version))

if __name__ == "__main__":
    main()
