# Builds HorionRS and packs it as a Cinnabar mod component.
#
#   .\build.ps1 -Cinnabar C:\path\to\cinnabar
#
# -Cinnabar is a Cinnabar source checkout; its mod-host tool wraps the WebAssembly
# module as a component and embeds grants.json as the mod's permission request.
param(
    [Parameter(Mandatory = $true)][string]$Cinnabar,
    [string]$Output
)
# Windows PowerShell 5.1 leaves $PSScriptRoot empty while parameter defaults are evaluated.
$root = if ($PSScriptRoot) { $PSScriptRoot } else { Split-Path -Parent $MyInvocation.MyCommand.Path }
if (-not $Output) { $Output = Join-Path $root 'dist\horion_rs.wasm' }
# Cargo reports progress on stderr, which Windows PowerShell turns into errors under
# 'Stop'; failures are detected through $LASTEXITCODE instead.
$ErrorActionPreference = 'Continue'

# Both projects pin Rust 1.99.0, which rustup resolves to the MSVC host on Windows. Without
# the Visual Studio build tools, fall back to the GNU host when MinGW is installed:
#   rustup toolchain install 1.99.0-x86_64-pc-windows-gnu --target wasm32-unknown-unknown
$vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
if (-not $env:RUSTUP_TOOLCHAIN -and -not (Test-Path $vswhere) `
        -and (Get-Command gcc.exe -ErrorAction SilentlyContinue)) {
    $env:RUSTUP_TOOLCHAIN = '1.99.0-x86_64-pc-windows-gnu'
}

$module = Join-Path $root 'target\wasm32-unknown-unknown\release\horion_rs.wasm'
$grants = Join-Path $root 'grants.json'
New-Item -ItemType Directory -Force (Split-Path $Output) | Out-Null

Push-Location $root
try {
    cargo build --target wasm32-unknown-unknown --release
    if ($LASTEXITCODE -ne 0) { throw 'building the mod failed' }
} finally { Pop-Location }

Push-Location $Cinnabar
try {
    cargo run -p mod-host --bin mod-host --locked -- pack --grants $grants $module $Output
    if ($LASTEXITCODE -ne 0) { throw 'packing the component failed' }
} finally { Pop-Location }

Write-Host "Packed $Output"
