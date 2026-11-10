# Finding X 一键构建
#
# 用法：
#   powershell -File build\build.ps1 -Version 2.2.21 -Code 10076
#
# 前置：
#   - cargo 已安装 aarch64-linux-android target
#   - fxd\.cargo\config.toml 里的 NDK linker 路径有效
#   - Python 3
param(
    [Parameter(Mandatory = $true)][string]$Version,
    [Parameter(Mandatory = $true)][string]$Code
)

$ErrorActionPreference = "Stop"
Set-Location (Split-Path $PSScriptRoot -Parent)

# ---- NDK 探测（可移植，4.1.02）----
# 顺序：ANDROID_NDK_HOME -> D:/Android/ndk/<最新> -> LOCALAPPDATA/Android/Sdk/ndk/<最新>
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
if (-not $ndk) {
    throw "未找到 Android NDK：请设置 ANDROID_NDK_HOME，或安装到 D:/Android/ndk / LOCALAPPDATA/Android/Sdk/ndk"
}
$llvmBin = Join-Path $ndk "toolchains/llvm/prebuilt/windows-x86_64/bin"
if (-not (Test-Path $llvmBin)) {
    throw "NDK 中缺少 llvm 工具链：$llvmBin"
}
$env:PATH = "$llvmBin;$env:PATH"
if (-not $env:CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER) {
    $env:CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER = Join-Path $llvmBin "aarch64-linux-android26-clang.cmd"
}
Write-Host "==> NDK: $ndk" -ForegroundColor Cyan

Write-Host "==> cargo build (aarch64-linux-android, release)" -ForegroundColor Cyan
# 必须在 fxd/ 目录内构建，cargo 才会读取 fxd/.cargo/config.toml 里的 NDK linker
Push-Location fxd
try {
    cargo build --target aarch64-linux-android --release
    if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }
} finally {
    Pop-Location
}

Write-Host "==> sync fxd" -ForegroundColor Cyan
Copy-Item fxd\target\aarch64-linux-android\release\fxd findingx\bin\fxd -Force

Write-Host "==> pack" -ForegroundColor Cyan
python build\pack.py --version $Version --code $Code
if ($LASTEXITCODE -ne 0) { throw "pack failed" }

Write-Host "==> done" -ForegroundColor Green
