# Windows EXE for one Rust app (x64; the WebView2 that comes with Windows 10 and 11 shows the pages).
#   pwsh windows.ps1 CRATE FILE_STEM
param([string]$Crate, [string]$Stem)
$ErrorActionPreference = "Stop"
Set-Location (Join-Path $PSScriptRoot "..")
cargo build --release -p $Crate
if ($LASTEXITCODE -ne 0) { exit 1 }
$out = if ($env:OUT) { $env:OUT } else { Join-Path $PWD "out" }
New-Item -ItemType Directory $out -Force | Out-Null
Copy-Item "target\release\$Crate.exe" (Join-Path $out "$Stem.exe")
Get-ChildItem $out
