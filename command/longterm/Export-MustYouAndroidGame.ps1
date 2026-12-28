#requires -Version 7.0
# Executes the exact same job as the package editor. Use with codexmax build --release.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Launcher,
    [Parameter(Mandatory)][string]$SettingsFile,
    [Parameter(Mandatory)][string]$TemplateApk,
    [Parameter(Mandatory)][string]$RequestDirectory,
    [string]$SigningProperties=$env:GAMELAUCHER_PACKED_ANDROID_SIGNING_PROPERTIES
)
$ErrorActionPreference='Stop'
$root=Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
. "$root/command/Initialize-ProjectSdkEnvironment.ps1"
$env:JAVA_HOME='D:/vibecoding/sdk/gamelaucher-android-jdk21'
$env:PATH="$env:JAVA_HOME/bin;$env:PATH"
$env:GAMELAUNCHER_ANDROID_SHELL=(Resolve-Path -LiteralPath $TemplateApk).Path
$env:GAMELAUNCHER_REQUEST_DIRECTORY=[IO.Path]::GetFullPath($RequestDirectory)
if ($env:CODEXMAX_RELEASE_DIR) { $env:CODEXMAX_RELEASE_DIR=$env:CODEXMAX_RELEASE_DIR -replace '^\\\\\?\\','' }
if ($SigningProperties) {
    . "$root/command/DirectApkSigning.ps1"
    $env:GAMELAUCHER_PACKED_ANDROID_SIGNING_PROPERTIES=(Resolve-Path -LiteralPath $SigningProperties).Path
    $config=Get-DirectReleaseSigningConfiguration
    $env:RUSTUI_ANDROID_KEYSTORE=$config.KeystorePath
    $env:RUSTUI_ANDROID_KEY_ALIAS=$config.KeyAlias
    $env:RUSTUI_ANDROID_STORE_PASS=[Environment]::GetEnvironmentVariable($config.StorePasswordEnvironmentVariable)
    $env:RUSTUI_ANDROID_KEY_PASS=[Environment]::GetEnvironmentVariable($config.KeyPasswordEnvironmentVariable)
}
$start=[Diagnostics.ProcessStartInfo]::new()
$start.FileName=(Resolve-Path -LiteralPath $Launcher).Path
$start.WorkingDirectory=$root
$start.UseShellExecute=$false
$start.CreateNoWindow=$true
$start.RedirectStandardOutput=$true
$start.RedirectStandardError=$true
$start.ArgumentList.Add('--package-game')
$start.ArgumentList.Add((Resolve-Path -LiteralPath $SettingsFile).Path)
$process=[Diagnostics.Process]::Start($start)
try {
    $err=$process.StandardError.ReadToEndAsync()
    while ($null -ne ($line=$process.StandardOutput.ReadLine())) { Write-Output $line }
    $process.WaitForExit()
    $detail=$err.GetAwaiter().GetResult()
    if ($process.ExitCode) { throw "Android export failed ($($process.ExitCode)) $detail" }
    if ($detail) { Write-Warning $detail }
} finally { $process.Dispose() }
