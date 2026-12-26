#requires -Version 7.0
[CmdletBinding()]
param(
    [string]$FlutterRoot = 'D:\vibecoding\project\gamelaucher\project\gamelaucher_flutter',
    [string]$VendoredRoot = (Join-Path (Split-Path -Parent (Split-Path -Parent $PSScriptRoot)) 'project\gamelaucher_must_you'),
    [Parameter(Mandatory)][string]$OutputDirectory
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

$manifests = @(
    'assets/engines/windows/native-wine-engine.json',
    'assets/engines/windows/wine-android-abi-assets.json',
    'assets/engines/windows/pc-engine-components.json'
)
foreach ($manifest in $manifests) {
    $name = Split-Path -Leaf $manifest
    $flutterPath = Join-Path $FlutterRoot ($manifest -replace '/', '\')
    $vendoredPath = Join-Path $VendoredRoot ($manifest -replace '/', '\')
    if (!(Test-Path -LiteralPath $flutterPath -PathType Leaf)) { throw "Flutter manifest missing: $flutterPath" }
    if (!(Test-Path -LiteralPath $vendoredPath -PathType Leaf)) { throw "Vendored manifest missing: $vendoredPath" }
    $flutterHash = (Get-FileHash -LiteralPath $flutterPath -Algorithm SHA256).Hash
    $vendoredHash = (Get-FileHash -LiteralPath $vendoredPath -Algorithm SHA256).Hash
    if ($flutterHash -ne $vendoredHash) {
        throw "Vendored manifest differs from Flutter: $name; update project/gamelaucher_must_you/$manifest"
    }
}

$componentManifestPath = Join-Path $FlutterRoot 'assets\engines\windows\pc-engine-components.json'
$componentManifest = Get-Content -LiteralPath $componentManifestPath -Raw -Encoding utf8 | ConvertFrom-Json
if ($componentManifest.schema -ne 1) { throw "Unsupported component manifest schema: $($componentManifest.schema)" }
$assets = [ordered]@{}
foreach ($manifest in $manifests) { $assets["flutter_assets/$manifest"] = $null }
foreach ($component in $componentManifest.components) {
    foreach ($file in $component.files) {
        $assets[$file.asset] = $file.sha256.ToLowerInvariant()
    }
}

$outputFull = [IO.Path]::GetFullPath($OutputDirectory)
$null = New-Item -ItemType Directory -Path $outputFull -Force
$total = 0L
foreach ($entry in $assets.GetEnumerator()) {
    $key = [string]$entry.Key
    if (!$key.StartsWith('flutter_assets/', [StringComparison]::Ordinal)) { throw "Unsupported asset key: $key" }
    $source = Join-Path $FlutterRoot ($key.Substring('flutter_assets/'.Length) -replace '/', '\')
    if (!(Test-Path -LiteralPath $source -PathType Leaf)) { throw "Flutter asset missing: $source" }
    $destination = Join-Path $outputFull ($key -replace '/', '\')
    $parent = Split-Path -Parent $destination
    $null = New-Item -ItemType Directory -Path $parent -Force
    Copy-Item -LiteralPath $source -Destination $destination -Force
    if ($null -ne $entry.Value) {
        $hash = (Get-FileHash -LiteralPath $destination -Algorithm SHA256).Hash.ToLowerInvariant()
        if ($hash -ne [string]$entry.Value) { throw "Bundled component hash mismatch: $key" }
    }
    $total += (Get-Item -LiteralPath $destination).Length
}
[ordered]@{ assets = $assets.Count; bytes = $total; output = $outputFull } | ConvertTo-Json -Compress
