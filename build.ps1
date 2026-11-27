# SuperZip build helper
#
#   .\build.ps1                 # debug build
#   .\build.ps1 -Release        # optimized build
#   .\build.ps1 -Release -Test  # build and run the unit tests
#   .\build.ps1 -Install        # release build, then install for the current user
#   .\build.ps1 -Package        # release build, then dist\SuperZip-Setup-<version>.exe
#
# Uninstall from Settings > Apps > Installed apps.
#
# The Rust toolchain version is pinned by rust-toolchain.toml; rustup installs it
# automatically on first use.

param(
    [switch]$Release,
    [switch]$Test,
    [switch]$Install,
    [switch]$Package,
    [switch]$Clean
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $MyInvocation.MyCommand.Path
Set-Location $root

function Write-Step($text) {
    Write-Host ""
    Write-Host "==> $text" -ForegroundColor Cyan
}

$profile = if ($Release -or $Install -or $Package) { 'release' } else { 'debug' }
$version = (Select-String -Path (Join-Path $root 'Cargo.toml') -Pattern '^version\s*=\s*"([^"]+)"' |
    Select-Object -First 1).Matches[0].Groups[1].Value
$cargoArgs = @('build')
if ($profile -eq 'release') { $cargoArgs += '--release' }

if ($Clean) {
    Write-Step 'Cleaning'
    cargo clean
}

if ($Test) {
    Write-Step 'Running tests'
    cargo test --lib
}

Write-Step "Building ($profile)"
& cargo @cargoArgs
if ($LASTEXITCODE -ne 0) { throw "cargo build failed with exit code $LASTEXITCODE" }

$outDir = Join-Path $root "target\$profile"
$binaries = @('superzip.exe', 'sz.exe', 'superzip-sfx.exe', 'superzip-setup.exe')
foreach ($b in $binaries) {
    $p = Join-Path $outDir $b
    if (-not (Test-Path $p)) { throw "missing build output: $p" }
    $size = [math]::Round((Get-Item $p).Length / 1MB, 2)
    Write-Host ("    {0,-20} {1,7} MB" -f $b, $size)
}

if ($Package) {
    Write-Step "Packaging SuperZip $version"
    $dist = Join-Path $root 'dist'
    New-Item -ItemType Directory -Force -Path $dist | Out-Null
    $setup = Join-Path $dist "SuperZip-Setup-$version.exe"
    # The setup program packs the binaries into itself (zstd) to make the installer.
    & (Join-Path $outDir 'superzip-setup.exe') --make-installer $setup --source $outDir | Out-Host
    if ($LASTEXITCODE -ne 0 -or -not (Test-Path $setup)) { throw 'creating the installer failed' }
    $size = [math]::Round((Get-Item $setup).Length / 1MB, 1)
    Write-Host "    $setup ($size MB)"
}

if (-not $Install) {
    Write-Step 'Done'
    Write-Host "Binaries in $outDir"
    return
}

Write-Step 'Installing for the current user'
$p = Start-Process -FilePath (Join-Path $outDir 'superzip-setup.exe') -ArgumentList @('--silent', '--source', $outDir) -Wait -PassThru -NoNewWindow
if ($p.ExitCode -ne 0) { throw "install failed with exit code $($p.ExitCode)" }
Write-Step 'Done'
Write-Host "Installed. Uninstall from Settings > Apps > Installed apps."
