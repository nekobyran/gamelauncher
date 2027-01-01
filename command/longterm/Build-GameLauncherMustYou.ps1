#requires -Version 7.0
[CmdletBinding()]
param(
    [ValidateSet('Release', 'Debug')][string]$Configuration = 'Release',
    [string]$Version,
    [string]$ProjectName = 'gamelaucher_must_you',
    [string]$Platform = 'windows',
    [string]$BuildType = 'release',
    [string]$ShellDirectory,
    [string]$EngineDirectory,
    [string]$SkiaArchive,
    [string]$CargoTargetDir = 'H:/vibecoding/gamelaucher_must_youtarget',
    [string]$BuildGate = 'D:/vibecoding/command/codexmax.exe'
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
$workspace = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
if (!$Version) {
    $manifest = Join-Path $workspace 'project/gamelaucher_must_you/Cargo.toml'
    $Version = (Select-String -LiteralPath $manifest -Pattern '^version = "([^"]+)"').Matches[0].Groups[1].Value
}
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
    if ($ShellDirectory) { $forward += @('-ShellDirectory', (Resolve-Path -LiteralPath $ShellDirectory).Path) }
    if ($EngineDirectory) { $forward += @('-EngineDirectory', (Resolve-Path -LiteralPath $EngineDirectory).Path) }
    if ($SkiaArchive) { $forward += @('-SkiaArchive', (Resolve-Path -LiteralPath $SkiaArchive).Path) }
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
$cargoArguments = @('build', '--offline', '--locked', '--jobs', '2', '--manifest-path', $manifest)
if ($SkiaArchive) {
    $env:SKIA_BINARIES_URL='file://'+(Resolve-Path -LiteralPath $SkiaArchive).Path.Replace('\','/')
    $cargoArguments+=@('--features','flutter-skia')
}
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
Copy-Item -LiteralPath "$project/assets/APK-NOTICES.txt" -Destination $releaseRoot
Copy-Item -LiteralPath "$project/README.md" -Destination "$releaseRoot/README.md"
Copy-Item -LiteralPath "$workspace/LICENSE" -Destination $releaseRoot
Copy-Item -LiteralPath "$workspace/resource/code/launcher-core-rust/THIRD_PARTY_NOTICES.md" -Destination "$releaseRoot/CORE-NOTICES.md"
& "$PSScriptRoot/Stage-MustYouRuntimeNotices.ps1" -OutputDirectory $releaseRoot
$shells = @()
if ($ShellDirectory) {
    $shells = @(Get-ChildItem -LiteralPath $ShellDirectory -File -Filter '*-android-shell-*.apk')
    if (!$shells.Count) { throw "No Android packaging template in $ShellDirectory" }
    $shellOutput = Join-Path $releaseRoot 'packaging-shell'
    New-Item -ItemType Directory -Path $shellOutput -Force | Out-Null
    foreach ($shell in $shells) {
        Copy-Item -LiteralPath $shell.FullName -Destination (Join-Path $shellOutput $shell.Name)
    }
    if ($EngineDirectory) {
        $abi=Split-Path -Leaf (Resolve-Path -LiteralPath $EngineDirectory).Path
        if ("krkr-android-shell-$abi.apk" -notin $shells.Name) {
            throw "Missing KRKR packaging template for $abi"
        }
        $libraries=Join-Path $shellOutput "krkr/$abi"
        $null=New-Item -ItemType Directory -Force -Path $libraries
        foreach($name in 'libengine_api.so','libSDL2.so','libomp.so','libc++_shared.so','libengine_api_compat.so') {
            $source=Join-Path $EngineDirectory $name
            if ($name -eq 'libengine_api_compat.so' -and !(Test-Path -LiteralPath $source)) { continue }
            Copy-Item -LiteralPath $source -Destination $libraries
        }
    }
    if ($shells.Name -like 'wine-android-shell-*') {
        $native = Join-Path $workspace 'resource/code/windows-compat/GameNative'
        Copy-Item -LiteralPath "$native/LICENSE" -Destination "$shellOutput/GameNative-LICENSE.txt"
        Copy-Item -LiteralPath "$native/THIRD_PARTY_NOTICES" -Destination "$shellOutput/GameNative-NOTICES.txt"
    }
}
$size = (Get-Item -LiteralPath $destination).Length
if ($size -le 0) { throw 'Copied release executable is empty.' }
$bundle = Join-Path $releaseRoot "MustYou-$Version-windows-x64.zip"
$entries = @($destination, "$releaseRoot/README.md", "$releaseRoot/APK-NOTICES.txt", "$releaseRoot/LICENSE", "$releaseRoot/CORE-NOTICES.md", "$releaseRoot/RUNTIME-NOTICES.txt")
if ($shells.Count) {
    $entries += @(Get-ChildItem -LiteralPath $shellOutput -File -Recurse | Select-Object -ExpandProperty FullName)
}
$archive = [IO.Compression.ZipFile]::Open($bundle, [IO.Compression.ZipArchiveMode]::Create)
try {
    foreach ($entry in $entries) {
        $name = [IO.Path]::GetRelativePath($releaseRoot, $entry).Replace('\', '/')
        $level = if ($entry.EndsWith('.apk')) {
            [IO.Compression.CompressionLevel]::NoCompression
        } else {
            [IO.Compression.CompressionLevel]::Optimal
        }
        $null = [IO.Compression.ZipFileExtensions]::CreateEntryFromFile($archive, $entry, $name, $level)
    }
} finally {
    $archive.Dispose()
}
[ordered]@{
    executable = $destination
    archive = $bundle
    bytes = $size
    version = $Version
    configuration = $Configuration
    androidShells = @($shells | ForEach-Object { $_.Name })
} | ConvertTo-Json | Write-Output
exit 0
