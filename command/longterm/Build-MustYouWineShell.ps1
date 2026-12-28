#requires -Version 7.0
[CmdletBinding()]
param(
    [string]$SigningProperties = $env:GAMELAUCHER_PACKED_ANDROID_SIGNING_PROPERTIES,
    [string]$Box64Executable = 'H:/vibecoding/gamelauchertarget/gamenative-box64-glibc/box64-pie-stripped',
    [string]$TemplateExecutable,
    [string]$RuntimeDirectory,
    [string]$OutputDirectory = $env:CODEXMAX_RELEASE_DIR
)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
. "$root/command/Initialize-ProjectSdkEnvironment.ps1"
$env:JAVA_HOME = 'D:/vibecoding/sdk/gamelaucher-android-jdk21'
$env:PATH = "$env:JAVA_HOME/bin;$env:PATH"
if (-not $OutputDirectory) { throw 'Set OutputDirectory or use codexmax build --release.' }
$OutputDirectory = $OutputDirectory -replace '^\\\\\?\\', ''
if (-not $SigningProperties) { throw 'Direct APK signing properties path is required.' }
$env:GAMELAUCHER_PACKED_ANDROID_SIGNING_PROPERTIES = (Resolve-Path -LiteralPath $SigningProperties).Path
$native = Join-Path $root 'resource/code/windows-compat/GameNative'
if (!$RuntimeDirectory) {
    $RuntimeDirectory = Join-Path $root 'release/gamenative_runtime/offline-bundles/modernarm64-box64-x86_64-glibc'
}
if (!$TemplateExecutable) {
    $TemplateExecutable = Join-Path $root 'resource/test-games/windows-smoke/hello-wine.exe'
}
$entry = Get-Item -LiteralPath $TemplateExecutable
# TemplateMode reads a real PE for the builder's entry check but never includes its contents.
& "$native/tools/Build-DirectGameApk.ps1" `
    -GameDirectory $entry.DirectoryName -StartFile $entry.Name `
    -IconPath "$native/app/src/main/res/mipmap-xxxhdpi/ic_launcher_foreground.png" `
    -GameName 'Windows' -ApplicationId 'app.gamelauncher.template' `
    -Flavor ModernArm64 -BuildType Release -MinSdk 29 -TargetSdk 35 `
    -GlibcBox64Executable $Box64Executable -ContainerVariant glibc -WineVersion wine-9.2-x86_64 -Emulator Box64 `
    -GraphicsDriver virgl -GraphicsDriverVersion 23.1.9 -GraphicsDriverConfig 'version=23.1.9,presentMode=mailbox' `
    -DisplayRenderer gl -DxWrapper wined3d -RuntimeDelivery bundled -BundledRuntimeDirectory $RuntimeDirectory `
    -WindowsComponents 'direct3d=0,directsound=0,directinput8=0,directinput=0,directmusic=0,directshow=0,directplay=0,vcrun2010=0,wmdecoder=0,opengl=1' `
    -EnvironmentVariables 'WINEESYNC=1 MESA_VK_WSI_DEBUG=sw,noshm PULSE_LATENCY_MSEC=144' `
    -GameAssetCompression Deflate -TemplateMode -OutputDirectory $OutputDirectory
