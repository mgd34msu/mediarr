# Builds Mediarr for Windows on a Windows machine: the web interface, then mediarr.exe for
# x86_64-pc-windows-msvc (or another target given as -Target), packed with the licence, the
# notices of the third-party code in it, the documentation and the service files into
# target\dist\mediarr-<version>-<target>.zip.
#
#   powershell -ExecutionPolicy Bypass -File scripts\build-windows.ps1
#   powershell -ExecutionPolicy Bypass -File scripts\build-windows.ps1 -Target aarch64-pc-windows-msvc
#
# Needs: Visual Studio Build Tools with the "Desktop development with C++" workload, Rust from
# rustup, bun, CMake and NASM (winget install Kitware.CMake NASM.NASM) for the TLS library.
#
# -CargoProfile release builds faster than the default dist profile. -SkipWeb uses web\dist as it is.

param(
    [string]$Target = "x86_64-pc-windows-msvc",
    [string]$CargoProfile = "dist",
    [switch]$SkipWeb
)

$ErrorActionPreference = "Stop"
Set-Location (Join-Path $PSScriptRoot "..")

$version = (Select-String -Path Cargo.toml -Pattern '^version = "(.*)"' | Select-Object -First 1).Matches[0].Groups[1].Value
$out = "target\dist"

if (-not $SkipWeb) {
    Push-Location web
    bun install --frozen-lockfile
    if ($LASTEXITCODE -ne 0) { throw "bun install failed" }
    bun run build
    if ($LASTEXITCODE -ne 0) { throw "the web interface did not build" }
    Pop-Location
}
if (-not (Test-Path "web\dist\index.html")) { throw "web\dist\index.html is missing" }

rustup target add $Target | Out-Null
cargo build --locked --profile $CargoProfile --target $Target -p mediarr-server --bin mediarr
if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }

$name = "mediarr-$version-$Target"
$stage = Join-Path $out $name
if (Test-Path $stage) { Remove-Item -Recurse -Force $stage }
New-Item -ItemType Directory -Force -Path (Join-Path $stage "docs"), (Join-Path $stage "service"), (Join-Path $stage "packaging\reverse-proxy") | Out-Null
Copy-Item "target\$Target\$CargoProfile\mediarr.exe" $stage
Copy-Item LICENSE, README.md, CHANGELOG.md, SECURITY.md $stage
Copy-Item docs\*.md (Join-Path $stage "docs")
Copy-Item packaging\reverse-proxy\* (Join-Path $stage "packaging\reverse-proxy")
Copy-Item packaging\windows\mediarr-service.xml (Join-Path $stage "service")
bun scripts\third-party-licences.ts --target $Target --out (Join-Path $stage "THIRD-PARTY-LICENSES.txt")
if ($LASTEXITCODE -ne 0) { throw "the third-party notices could not be collected" }

$zip = Join-Path $out "$name.zip"
if (Test-Path $zip) { Remove-Item -Force $zip }
Compress-Archive -Path $stage -DestinationPath $zip
Remove-Item -Recurse -Force $stage
(Get-FileHash -Algorithm SHA256 $zip).Hash.ToLower() + "  $name.zip" | Set-Content -Encoding ascii "$zip.sha256"
Write-Host "build-windows: wrote $zip"
