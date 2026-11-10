# Finding XS 一键检查（4.1.02）
# 用法：powershell -ExecutionPolicy Bypass -File build\check.ps1
#
# 覆盖：cargo test --lib、cargo clippy（-D warnings）、shell/配置静态检查、
# 打包守卫（用 0.0.0 临时版本，不产出正式包）。

$ErrorActionPreference = "Stop"
Set-Location (Split-Path $PSScriptRoot -Parent)

# ---- NDK 探测（与 build.ps1 同逻辑）----
function Find-Ndk {
    if ($env:ANDROID_NDK_HOME -and (Test-Path $env:ANDROID_NDK_HOME)) { return $env:ANDROID_NDK_HOME }
    foreach ($base in @("D:/Android/ndk", "$env:LOCALAPPDATA/Android/Sdk/ndk")) {
        if (-not (Test-Path $base)) { continue }
        $cand = Get-ChildItem -Directory $base -ErrorAction SilentlyContinue |
            Sort-Object Name -Descending | Select-Object -First 1
        if ($cand) { return $cand.FullName }
    }
    return $null
}

$ndk = Find-Ndk
$haveCargo = $false
if ($ndk) {
    $llvmBin = Join-Path $ndk "toolchains/llvm/prebuilt/windows-x86_64/bin"
    if (Test-Path $llvmBin) {
        $env:PATH = "$llvmBin;$env:PATH"
        if (-not $env:CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER) {
            $env:CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER = Join-Path $llvmBin "aarch64-linux-android26-clang.cmd"
        }
        $haveCargo = $true
        Write-Host "==> NDK: $ndk" -ForegroundColor Cyan
    }
}
if (-not $haveCargo) {
    Write-Host "! 未找到 NDK，跳过 cargo test / clippy（仅做静态检查）" -ForegroundColor Yellow
}

if ($haveCargo) {
    Push-Location fxd
    try {
        Write-Host "==> cargo test --lib" -ForegroundColor Cyan
        cargo test --lib
        if ($LASTEXITCODE -ne 0) { throw "cargo test failed" }

        Write-Host "==> cargo clippy (-D warnings)" -ForegroundColor Cyan
        cargo clippy --target aarch64-linux-android -- -D warnings
        if ($LASTEXITCODE -ne 0) { throw "clippy failed" }
    } finally {
        Pop-Location
    }
}

Write-Host "==> shell/config checks" -ForegroundColor Cyan
python build\check_sh.py
if ($LASTEXITCODE -ne 0) { throw "shell/config checks failed" }

if (-not (Test-Path findingx\bin\fxd)) {
    Write-Host "! findingx/bin/fxd 不存在（未构建），跳过打包守卫" -ForegroundColor Yellow
} else {
    Write-Host "==> pack guards" -ForegroundColor Cyan
    $tmpZip = Join-Path $env:TEMP "fx-check.zip"
    python build\pack.py --version 0.0.0 --code 0 --out $tmpZip | Out-Host
    if ($LASTEXITCODE -ne 0) { throw "pack guard failed" }
    Remove-Item $tmpZip -ErrorAction SilentlyContinue
}

Write-Host "==> all checks passed" -ForegroundColor Green
