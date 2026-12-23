# Builds ZapretGUI.exe and ZapretGUI.exe.sha256 (needs Rust: https://rustup.rs).
# Run:  powershell -ExecutionPolicy Bypass -File build.ps1
$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot
cargo build --release --locked
if ($LASTEXITCODE -ne 0) { throw 'build failed' }
$out = "$PSScriptRoot\ZapretGUI.exe"
Copy-Item "$PSScriptRoot\target\release\ZapretGUI.exe" $out -Force
$hash = (Get-FileHash -Algorithm SHA256 $out).Hash.ToLowerInvariant()
[System.IO.File]::WriteAllText("$out.sha256", "$hash  ZapretGUI.exe`n")
Write-Host "SHA256: $hash"
