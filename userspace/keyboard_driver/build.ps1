$ErrorActionPreference = "Stop"
Set-Location -Path $PSScriptRoot

cargo build --release --target x86_64-unknown-none
if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }

Copy-Item target\x86_64-unknown-none\release\keyboard_driver ..\..\kernel\src\resources\keyboard_driver.elf -Force
Write-Host "Copied keyboard_driver ELF to kernel resources" -ForegroundColor Green
