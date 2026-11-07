# SuperZip build helper
#
#   .\build.ps1                 # debug build
#   .\build.ps1 -Release        # optimized build
#   .\build.ps1 -Release -Test  # build and run the unit tests
#   .\build.ps1 -Install        # release build, then install for the current user
#
# The Rust toolchain version is pinned by rust-toolchain.toml; rustup installs it
# automatically on first use.

param(
    [switch]$Release,
    [switch]$Test,
    [switch]$Install,
    [switch]$Clean
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $MyInvocation.MyCommand.Path
Set-Location $root

function Write-Step($text) {
    Write-Host ""
    Write-Host "==> $text" -ForegroundColor Cyan
}

$profile = if ($Release -or $Install) { 'release' } else { 'debug' }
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
$binaries = @('superzip.exe', 'sz.exe', 'superzip-sfx.exe')
foreach ($b in $binaries) {
    $p = Join-Path $outDir $b
    if (-not (Test-Path $p)) { throw "missing build output: $p" }
    $size = [math]::Round((Get-Item $p).Length / 1MB, 2)
    Write-Host ("    {0,-20} {1,7} MB" -f $b, $size)
}

if (-not $Install) {
    Write-Step 'Done'
    Write-Host "Binaries in $outDir"
    return
}

Write-Step 'Installing for the current user'
$target = Join-Path $env:LOCALAPPDATA 'Programs\SuperZip'
New-Item -ItemType Directory -Force -Path $target | Out-Null
foreach ($b in $binaries) {
    Copy-Item (Join-Path $outDir $b) (Join-Path $target $b) -Force
}
Write-Host "    copied to $target"

# Add to the user PATH (only when missing).
$userPath = [Environment]::GetEnvironmentVariable('Path', 'User')
if ($null -eq $userPath) { $userPath = '' }
$parts = $userPath -split ';' | Where-Object { $_ -ne '' }
if ($parts -notcontains $target) {
    $newPath = (@($parts) + $target) -join ';'
    [Environment]::SetEnvironmentVariable('Path', $newPath, 'User')
    Write-Host "    added $target to the user PATH (open a new terminal to pick it up)"
} else {
    Write-Host '    PATH already contains the install folder'
}

# Associate the archive extensions with SuperZip (per user, no admin needed).
$extensions = @(
    '.zip', '.zipx', '.7z', '.rar', '.tar', '.gz', '.tgz', '.bz2', '.tbz', '.tbz2',
    '.xz', '.txz', '.zst', '.tzst', '.lzh', '.lha', '.cab', '.iso', '.alz', '.egg',
    '.zpaq', '.001'
)
$exe = Join-Path $target 'superzip.exe'
foreach ($ext in $extensions) {
    $progId = "SuperZip$($ext.Replace('.', '').ToUpper())"
    $key = "HKCU:\Software\Classes\$progId"
    New-Item -Path $key -Force | Out-Null
    Set-ItemProperty -Path $key -Name '(Default)' -Value "SuperZip archive ($ext)"
    New-Item -Path "$key\DefaultIcon" -Force | Out-Null
    Set-ItemProperty -Path "$key\DefaultIcon" -Name '(Default)' -Value "`"$exe`",0"
    New-Item -Path "$key\shell\open\command" -Force | Out-Null
    Set-ItemProperty -Path "$key\shell\open\command" -Name '(Default)' -Value "`"$exe`" `"%1`""
    New-Item -Path "HKCU:\Software\Classes\$ext\OpenWithProgids" -Force | Out-Null
    New-ItemProperty -Path "HKCU:\Software\Classes\$ext\OpenWithProgids" -Name $progId `
        -Value ([byte[]]@()) -PropertyType Binary -Force | Out-Null
}
Write-Host "    registered $($extensions.Count) extensions for the current user"

Write-Step 'Done'
Write-Host "Run 'superzip' or 'sz /?' from a new terminal."
