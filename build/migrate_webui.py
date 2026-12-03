"""Compile the TypeScript WebUI into an isolated staging directory."""
import argparse
import os
import shutil
import subprocess
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
WEBUI = os.path.join(ROOT, "typescript", "findingx-webui")
PRODUCTION = os.path.join(ROOT, "findingx", "webroot")
DEFAULT_OUT = os.path.join(WEBUI, "staging")
TSC = os.path.join(ROOT, ".tools", "typescript", "package", "lib", "tsc.exe")


def fail(message):
    raise SystemExit("FAIL: " + message)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--out", default=DEFAULT_OUT)
    args = parser.parse_args()
    if not os.path.isfile(TSC):
        fail("missing TypeScript compiler: " + TSC)
    if not os.path.isdir(PRODUCTION):
        fail("missing production webroot")
    dist = os.path.join(WEBUI, "dist-migration")
    subprocess.run([TSC, "--project", os.path.join(WEBUI, "tsconfig.migration.json"),
                    "--outDir", dist, "--pretty", "false"], check=True)
    for required in ("ui.js", "app.js"):
        if not os.path.isfile(os.path.join(dist, required)):
            fail("compiler did not emit " + required)
    out = os.path.abspath(args.out)
    if os.path.exists(out):
        shutil.rmtree(out)
    shutil.copytree(PRODUCTION, out)
    shutil.copyfile(os.path.join(dist, "ui.js"), os.path.join(out, "ui.js"))
    shutil.copyfile(os.path.join(dist, "app.js"), os.path.join(out, "app.js"))
    index = os.path.join(out, "index.html")
    text = open(index, "r", encoding="utf-8").read()
    marker = '<script src="ui.js"></script>'
    if '<script src="app.js"></script>' not in text:
        if marker not in text:
            fail("index.html is missing ui.js script marker")
        text = text.replace(marker, marker + '\n<script src="app.js"></script>')
        open(index, "w", encoding="utf-8", newline="").write(text)
    print("OK staged TypeScript WebUI:", out)
    print("Production webroot unchanged:", PRODUCTION)


if __name__ == "__main__":
    try:
        main()
    except subprocess.CalledProcessError as error:
        sys.exit(error.returncode)
