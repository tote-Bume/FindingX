"""Build the optional FindingX WebUI companion package.

The core module intentionally excludes webroot and webui.sh. This package
installs only the WebUI assets/backend into an existing FindingX module.
"""
import argparse
import hashlib
import os
import shutil
import tempfile
import zipfile

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
SRC = os.path.join(ROOT, "findingx")
META = os.path.join(ROOT, "webui-module")


def fail(msg):
    raise SystemExit("FAIL: " + msg)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--version", default="0.0.15")
    ap.add_argument("--code", default="15")
    ap.add_argument("--out", default=None)
    ap.add_argument("--webroot", default=None,
                    help="alternate WebUI asset directory, such as typescript/findingx-webui/staging")
    args = ap.parse_args()
    out = args.out or os.path.join(ROOT, f"FindingX-WebUI补全计划-{args.version}-{args.code}.zip")
    for rel in ("module.prop", "customize.sh"):
        if not os.path.exists(os.path.join(META, rel)):
            fail("missing webui-module/" + rel)
    webroot = os.path.abspath(args.webroot) if args.webroot else os.path.join(SRC, "webroot")
    if not os.path.exists(os.path.join(webroot, "index.html")):
        fail("missing webroot/index.html in " + webroot)
    if not os.path.exists(os.path.join(SRC, "bin/webui.sh")):
        fail("missing bin/webui.sh")
    if args.webroot:
        for rel in ("ui.js", "app.js"):
            if not os.path.exists(os.path.join(webroot, rel)):
                fail("migration webroot missing " + rel)
    stage = tempfile.mkdtemp(prefix="findingx-webui-")
    try:
        shutil.copyfile(os.path.join(META, "module.prop"), os.path.join(stage, "module.prop"))
        shutil.copyfile(os.path.join(META, "customize.sh"), os.path.join(stage, "customize.sh"))
        shutil.copyfile(os.path.join(SRC, "bin/webui.sh"), os.path.join(stage, "webui.sh"))
        companion = os.path.join(ROOT, "mesop-server")
        if os.path.isdir(companion):
            shutil.copytree(companion, os.path.join(stage, "mesop-server"),
                            ignore=shutil.ignore_patterns("__pycache__", "*.pyc", "*.md", "*.MD"))
        shutil.copytree(webroot, os.path.join(stage, "webroot"),
                        ignore=shutil.ignore_patterns("*.md", "*.MD"))
        if os.path.exists(out):
            os.remove(out)
        with zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as z:
            for root, _, files in os.walk(stage):
                for fn in files:
                    full = os.path.join(root, fn)
                    rel = os.path.relpath(full, stage).replace("\\", "/")
                    z.write(full, rel)
        with zipfile.ZipFile(out) as z:
            if z.testzip() is not None:
                fail("crc error")
            names = z.namelist()
            if any(n.lower().endswith(".md") for n in names):
                fail("Markdown files must not be packed")
            for need in ("module.prop", "customize.sh", "webui.sh", "webroot/index.html"):
                if need not in names:
                    fail("missing " + need)
            if os.path.isdir(os.path.join(ROOT, "mesop-server")):
                for need in ("mesop-server/app.py", "mesop-server/mesop.css", "mesop-server/requirements.txt"):
                    if need not in names:
                        fail("missing " + need)
            prop = z.read("module.prop").decode("utf-8")
            if "id=findingx_webui" not in prop or "webui=true" not in prop:
                fail("invalid WebUI extension module.prop")
        sha = hashlib.sha256(open(out, "rb").read()).hexdigest()
        print(f"OK {out} {os.path.getsize(out)} bytes, {len(names)} entries")
        print("SHA256:", sha)
    finally:
        shutil.rmtree(stage, ignore_errors=True)


if __name__ == "__main__":
    main()
