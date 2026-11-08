# -*- coding: utf-8 -*-
"""Build the Finding XT APK (no Gradle): aapt2 + javac + d8 + zipalign + apksigner.

Assets are maintained independently in apkxt/assets (no longer copied from the X line).
"""
import os
import shutil
import subprocess
import zipfile

ROOT = r"D:\XM-3\apkxt"
BT = r"D:\Android\build-tools\36.1.0"
JAR = r"D:\Android\platforms\android-36\android.jar"
KS = os.path.join(os.environ["USERPROFILE"], ".android", "debug.keystore")
OUT = r"D:\XM-3\FindingXT-3.0.20.apk"

BUILD = os.path.join(ROOT, "build")
if os.path.exists(BUILD):
    shutil.rmtree(BUILD)
os.makedirs(BUILD)

# ---------- assets（独立维护） ----------
assets = os.path.join(ROOT, "assets")
for f in ("index.html", "app.js", "style.css"):
    assert os.path.exists(os.path.join(assets, f)), "assets/" + f + " missing"
print("assets:", sorted(os.listdir(assets)))


def run(cmd, cwd=None):
    print(">", " ".join(cmd))
    r = subprocess.run(cmd, cwd=cwd, capture_output=True, text=True)
    if r.returncode != 0:
        print(r.stdout[-3000:])
        print(r.stderr[-3000:])
        raise SystemExit("failed: " + " ".join(cmd))
    return r


# ---------- 编译 TypeScript 前端 ----------
TSC = r"C:\Users\XIUMU\AppData\Local\Temp\reasonix-session-tmp-3070130742\ts7\package\lib\tsc.exe"
run([TSC, "-p", os.path.join(ROOT, "tsconfig.json")])
assert os.path.exists(os.path.join(assets, "app.js")), "tsc did not emit assets/app.js"
print("TS -> assets/app.js OK, size:", os.path.getsize(os.path.join(assets, "app.js")))


# ---------- aapt2 ----------
run([os.path.join(BT, "aapt2.exe"), "compile", "--dir", os.path.join(ROOT, "res"),
     "-o", os.path.join(BUILD, "res.zip")])

gen = os.path.join(BUILD, "gen")
os.makedirs(gen)
run([os.path.join(BT, "aapt2.exe"), "link",
     "-o", os.path.join(BUILD, "base.apk"),
     "-I", JAR,
     "--manifest", os.path.join(ROOT, "AndroidManifest.xml"),
     "-R", os.path.join(BUILD, "res.zip"),
     "--java", gen,
     "-A", assets,
     "--auto-add-overlay",
     "--min-sdk-version", "26",
     "--target-sdk-version", "35"])

# ---------- javac ----------
classes = os.path.join(BUILD, "classes")
os.makedirs(classes)
rjava = os.path.join(gen, "com", "findingx", "xt", "R.java")
run(["javac", "-source", "17", "-target", "17", "-encoding", "UTF-8",
     "-classpath", JAR, "-d", classes,
     rjava, os.path.join(ROOT, "java", "com", "findingx", "xt", "MainActivity.java")])

# ---------- d8 ----------
jarfile = os.path.join(BUILD, "classes.jar")
run(["jar", "cf", jarfile, "-C", classes, "."])
dexdir = os.path.join(BUILD, "dex")
os.makedirs(dexdir)
run([os.path.join(BT, "d8.bat"), "--lib", JAR, "--release",
     "--output", dexdir, jarfile])

# ---------- 把 classes.dex 塞进 base.apk ----------
dex = os.path.join(dexdir, "classes.dex")
assert os.path.exists(dex), "classes.dex missing"
base = os.path.join(BUILD, "base.apk")
tmp = os.path.join(BUILD, "withdex.apk")
with zipfile.ZipFile(base, "a", zipfile.ZIP_DEFLATED) as z:
    z.write(dex, "classes.dex")
shutil.copyfile(base, tmp)

# ---------- zipalign ----------
aligned = os.path.join(BUILD, "aligned.apk")
run([os.path.join(BT, "zipalign.exe"), "-p", "-f", "4", tmp, aligned])

# ---------- apksigner ----------
if os.path.exists(OUT):
    os.remove(OUT)
run([os.path.join(BT, "apksigner.bat"), "sign",
     "--ks", KS, "--ks-pass", "pass:android",
     "--ks-key-alias", "androiddebugkey",
     "--out", OUT, aligned])

print("APK:", OUT, os.path.getsize(OUT), "bytes")
