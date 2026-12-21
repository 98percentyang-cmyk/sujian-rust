# 速剪Rust self-check: build -> unit tests -> doctor -> probe -> end-to-end -> verify output
# Usage: powershell -ExecutionPolicy Bypass -File scripts\selfcheck.ps1 [-SkipE2E]
param([switch]$SkipE2E)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Set-Location -LiteralPath $root

function Find-Cargo {
    $c = Get-Command cargo -ErrorAction SilentlyContinue
    if ($c) { return $c.Source }
    $guess = Join-Path $env:USERPROFILE '.rustup\toolchains\stable-x86_64-pc-windows-gnu\bin\cargo.exe'
    if (Test-Path $guess) { return $guess }
    throw 'cargo not found'
}
$cargo = Find-Cargo
Write-Host "[1/6] cargo = $cargo"

Write-Host '[2/6] cargo test'
& $cargo test --workspace --quiet
if ($LASTEXITCODE -ne 0) { throw "unit tests failed (exit $LASTEXITCODE)" }

Write-Host '[3/6] cargo build --release'
& $cargo build --release --quiet
if ($LASTEXITCODE -ne 0) { throw "release build failed (exit $LASTEXITCODE)" }

$exe = Join-Path $root 'target\release\sujian.exe'
if (-not (Test-Path $exe)) { throw "binary missing: $exe" }
$size = (Get-Item $exe).Length
Write-Host ("      binary = {0} ({1:N0} bytes)" -f $exe, $size)

Write-Host '[4/6] doctor'
& $exe doctor
if ($LASTEXITCODE -ne 0) { throw 'doctor failed' }

if ($SkipE2E) { Write-Host '[5/6] skipped e2e'; exit 0 }

# pick a short sample video from the runtime package if present
$sample = $null
$candidates = @(
    'E:\BaiduNetdiskDownload\速剪AI\速剪AI破解版\运行版\BaseData\DuanjuGouxue'
)
foreach ($c in $candidates) {
    if (Test-Path $c) {
        $sample = Get-ChildItem $c -Recurse -Filter *.mp4 -ErrorAction SilentlyContinue |
            Sort-Object Length | Select-Object -First 1
        if ($sample) { break }
    }
}
if (-not $sample) { Write-Host '[5/6] no sample video found, skip e2e'; exit 0 }
Write-Host "[5/6] probe + e2e on $($sample.FullName)"

& $exe probe $sample.FullName
if ($LASTEXITCODE -ne 0) { throw 'probe failed' }

$out = Join-Path $env:TEMP ('sujian_selfcheck_' + (Get-Date -Format 'HHmmss'))
New-Item -ItemType Directory -Path $out -Force | Out-Null
& $exe run --in $sample.FullName --out $out --profile zhichu --no-subs
if ($LASTEXITCODE -ne 0) { throw 'pipeline failed' }

$produced = Get-ChildItem $out -Filter *.mp4 | Select-Object -First 1
if (-not $produced) { throw 'no output mp4 produced' }
Write-Host ("      output = {0} ({1:N0} bytes)" -f $produced.Name, $produced.Length)
if ($produced.Length -lt 10000) { throw 'output suspiciously small' }

Write-Host '[6/6] verify output is decodable'
& $exe probe $produced.FullName
if ($LASTEXITCODE -ne 0) { throw 'output not decodable' }

Write-Host ''
Write-Host 'SELF-CHECK PASSED'
