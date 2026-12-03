param(
    [string]$Version = "0.0.1",
    [string]$Code = "1",
    [switch]$SkipChangelog
)

$ErrorActionPreference = "Stop"
Set-Location (Split-Path $PSScriptRoot -Parent)

function Find-Zig {
    if ($env:ZIG -and (Test-Path $env:ZIG)) { return (Resolve-Path $env:ZIG).Path }
    $local = Join-Path $PWD ".tmp\tools\zig\zig.exe"
    if (Test-Path $local) { return (Resolve-Path $local).Path }
    $cmd = Get-Command zig -ErrorAction SilentlyContinue
    if ($cmd) { return $cmd.Source }
    throw "未找到 Zig 0.17.1：请设置 ZIG，或放置到 .tmp/tools/zig/zig.exe"
}

$zig = Find-Zig
$zigVersion = (& $zig version).Trim()
if ($zigVersion -ne "0.17.1") { throw "需要 Zig 0.17.1，实际版本为 $zigVersion" }
$target = "aarch64-linux-musl"
Write-Host "==> Zig: $zig ($zigVersion)" -ForegroundColor Cyan
Write-Host "==> target: $target" -ForegroundColor Cyan

function Zig-Build([string]$dir, [string]$label) {
    Push-Location $dir
    try {
        Write-Host "==> zig build $label" -ForegroundColor Cyan
        & $zig build "-Dtarget=$target" -Drelease=true
        if ($LASTEXITCODE -ne 0) { throw "$label build failed" }
    } finally { Pop-Location }
}

Write-Host "==> Zig unit tests" -ForegroundColor Cyan
Push-Location fxd-zig
try {
    & $zig build test -Drelease=true
    if ($LASTEXITCODE -ne 0) { throw "fxd-zig tests failed" }
} finally { Pop-Location }
Push-Location xts
try {
    & $zig build test -Drelease=true
    if ($LASTEXITCODE -ne 0) { throw "xts tests failed" }
} finally { Pop-Location }

Zig-Build "fxd-zig" "fxd-zig"
Zig-Build "xts" "xtsd"
Zig-Build "agent" "fx-agent"

Write-Host "==> sync Zig binaries" -ForegroundColor Cyan
Copy-Item fxd-zig\zig-out\bin\fxd-zig findingx\bin\fxd -Force
Copy-Item xts\zig-out\bin\xtsd findingx\bin\xtsd -Force
Copy-Item agent\zig-out\bin\fx-agent findingx\bin\fx-agent -Force

Write-Host "==> direct ELF checks" -ForegroundColor Cyan
foreach ($name in @("fxd", "xtsd", "fx-agent")) {
    $path = Join-Path "findingx\bin" $name
    if (-not (Test-Path $path)) { throw "missing $path" }
    $bytes = [System.IO.File]::ReadAllBytes($path)
    if ($bytes.Length -lt 64 -or $bytes[0] -ne 0x7f -or $bytes[1] -ne 0x45 -or $bytes[2] -ne 0x4c -or $bytes[3] -ne 0x46) {
        throw "$name is not an ELF binary"
    }
    Write-Host "  $name $($bytes.Length) bytes"
}

Write-Host "==> shell/config checks" -ForegroundColor Cyan
python build\check_sh.py
if ($LASTEXITCODE -ne 0) { throw "shell/config checks failed" }

Write-Host "==> pack" -ForegroundColor Cyan
$packArgs = @("build\pack.py", "--version", $Version, "--code", $Code)
if ($SkipChangelog) { $packArgs += "--skip-changelog" }
python @packArgs
if ($LASTEXITCODE -ne 0) { throw "pack failed" }

Write-Host "==> pure Zig build complete" -ForegroundColor Green
