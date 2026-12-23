$ErrorActionPreference = "Stop"

$RootDir = Split-Path -Parent (Split-Path -Parent $MyInvocation.MyCommand.Path)
Set-Location $RootDir

if (-not (Test-Path "dist")) {
    New-Item -ItemType Directory -Path "dist" | Out-Null
}

Write-Host "==> Compilando Kiru v3.0 portable para Windows..."
cargo build --release

$BinSrc = "target\release\kiru.exe"
$BinDst = "dist\kiru.exe"
Copy-Item -Force $BinSrc $BinDst

Write-Host "==> Binario listo: $BinDst"
Get-Item $BinDst | Select-Object FullName, Length
