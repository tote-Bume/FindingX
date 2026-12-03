# Finding XS 一键检查（4.1.02）
# 用法：powershell -ExecutionPolicy Bypass -File build\check.ps1
#
# 覆盖：Zig 单测、shell/配置静态检查、打包守卫。

$ErrorActionPreference = "Stop"
Set-Location (Split-Path $PSScriptRoot -Parent)

Write-Host "==> Zig tests" -ForegroundColor Cyan
$zig = if ($env:ZIG) { $env:ZIG } else { Join-Path $PWD ".tmp\tools\zig\zig.exe" }
if (-not (Test-Path -LiteralPath $zig -PathType Leaf)) { throw "未找到 Zig: $zig" }
$zigVersion = (& $zig version).Trim()
if ($zigVersion -ne "0.17.1") { throw "需要 Zig 0.17.1，实际版本为 $zigVersion" }
Push-Location fxd-zig
try { & $zig build test -Drelease=true; if ($LASTEXITCODE -ne 0) { throw "fxd-zig tests failed" } } finally { Pop-Location }
Push-Location xts
try { & $zig build test -Drelease=true; if ($LASTEXITCODE -ne 0) { throw "xts tests failed" } } finally { Pop-Location }

Write-Host "==> shell/config checks" -ForegroundColor Cyan
python build\check_sh.py
if ($LASTEXITCODE -ne 0) { throw "shell/config checks failed" }

if (-not (Test-Path findingx\bin\fxd)) {
    Write-Host "! findingx/bin/fxd 不存在（未构建），跳过打包守卫" -ForegroundColor Yellow
} else {
    foreach ($name in @("fxd", "xtsd", "fx-agent")) {
        $path = Join-Path "findingx\bin" $name
        if (-not (Test-Path -LiteralPath $path -PathType Leaf)) { throw "missing $path" }
        $bytes = [System.IO.File]::ReadAllBytes($path)
        if ($bytes.Length -lt 4 -or $bytes[0] -ne 0x7f -or $bytes[1] -ne 0x45 -or $bytes[2] -ne 0x4c -or $bytes[3] -ne 0x46) {
            throw "$name is not an ELF binary"
        }
    }
    Write-Host "==> pack guards" -ForegroundColor Cyan
    $tmpZip = Join-Path $env:TEMP "fx-check.zip"
    python build\pack.py --version 0.0.0 --code 0 --out $tmpZip --skip-changelog | Out-Host
    if ($LASTEXITCODE -ne 0) { throw "pack guard failed" }
    Remove-Item $tmpZip -ErrorAction SilentlyContinue
}

Write-Host "==> all checks passed" -ForegroundColor Green
