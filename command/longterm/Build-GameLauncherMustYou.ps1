#requires -Version 7.0
[CmdletBinding()]
param(
    [ValidateSet('Release', 'Debug')][string]$Configuration = 'Release',
    [string]$Version = '1.3.3',
    [string]$ProjectName = 'gamelaucher_must_you',
    [string]$Platform = 'windows',
    [string]$BuildType = 'release',
    [string]$CargoTargetDir = 'H:/vibecoding/gamelaucher_must_youtarget',
    [string]$BuildGate = 'D:/vibecoding/command/codexmax.exe'
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
$workspace = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
if (-not $env:CODEXMAX_RELEASE_DIR) {
    $versionFolder = "v$Version"
    $forward = @(
        '-NoProfile', '-File', $PSCommandPath,
        '-Configuration', $Configuration,
        '-Version', $Version,
        '-ProjectName', $ProjectName,
        '-Platform', $Platform,
        '-BuildType', $BuildType,
        '-CargoTargetDir', $CargoTargetDir,
        '-BuildGate', $BuildGate
    )
    & $BuildGate build --release $ProjectName $Platform $BuildType $versionFolder -- (Get-Process -Id $PID).Path @forward
    if ($LASTEXITCODE) { throw "Failed to queue $ProjectName release build" }
    exit 0
}

. (Join-Path $workspace 'command\Initialize-ProjectSdkEnvironment.ps1')
$project = Join-Path $workspace 'project\gamelaucher_must_you'
$manifest = Join-Path $project 'Cargo.toml'
if (-not (Test-Path -LiteralPath $manifest -PathType Leaf)) {
    throw "RustUI project manifest missing: $manifest"
}
$env:CARGO_TARGET_DIR = $CargoTargetDir
$cargo = Join-Path $env:CARGO_HOME 'bin\cargo.exe'
if (-not (Test-Path -LiteralPath $cargo -PathType Leaf)) {
    throw "Pinned cargo missing: $cargo"
}
$cargoArguments = @('build', '--offline', '--locked', '--manifest-path', $manifest)
if ($Configuration -eq 'Release') { $cargoArguments += '--release' }
Push-Location -LiteralPath $project
try {
    & $cargo @cargoArguments
    if ($LASTEXITCODE) { throw "cargo build failed (exit $LASTEXITCODE)" }
} finally {
    Pop-Location
}
$profile = if ($Configuration -eq 'Release') { 'release' } else { 'debug' }
$built = Join-Path $CargoTargetDir "$profile\gamelaucher_must_you.exe"
if (-not (Test-Path -LiteralPath $built -PathType Leaf)) {
    throw "Built executable missing: $built"
}
$releaseRoot = [IO.Path]::GetFullPath(($env:CODEXMAX_RELEASE_DIR -replace '^\\\\\?\\', '')).TrimEnd('\')
New-Item -ItemType Directory -Force -Path $releaseRoot | Out-Null
$destination = Join-Path $releaseRoot 'gamelaucher_must_you.exe'
Copy-Item -LiteralPath $built -Destination $destination -Force
$size = (Get-Item -LiteralPath $destination).Length
if ($size -le 0) { throw 'Copied release executable is empty.' }
$hash = (Get-FileHash -LiteralPath $destination -Algorithm SHA256).Hash.ToLowerInvariant()
[ordered]@{
    executable = $destination
    bytes = $size
    sha256 = $hash
    version = $Version
    configuration = $Configuration
} | ConvertTo-Json | Write-Output
exit 0
