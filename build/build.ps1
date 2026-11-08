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

Write-Host "==> webui (tsc)" -ForegroundColor Cyan
python build\webui.py
if ($LASTEXITCODE -ne 0) { throw "webui build failed" }

Write-Host "==> pack" -ForegroundColor Cyan
python build\pack.py --version $Version --code $Code
if ($LASTEXITCODE -ne 0) { throw "pack failed" }

Write-Host "==> done" -ForegroundColor Green
