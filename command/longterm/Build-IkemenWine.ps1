param(
    [Parameter(Mandatory)][string]$Compact,
    [Parameter(Mandatory)][string]$BaseApk,
    [Parameter(Mandatory)][string]$Work,
    [Parameter(Mandatory)][string]$BrandingApk,
    [Parameter(Mandatory)][string]$PreviousApk,
    [Parameter(Mandatory)][string]$StageTool,
    [string]$Ffmpeg='H:/vibecoding/sdk/ffmpeg/bin/ffmpeg.exe',
    [switch]$ResumeSigning
)
$ErrorActionPreference='Stop'
$root=Split-Path (Split-Path $PSScriptRoot)
$env:JAVA_HOME='D:/vibecoding/sdk/gamelaucher-android-jdk21'
$env:PATH="$env:JAVA_HOME/bin;$env:PATH"
$sign=ConvertFrom-StringData (Get-Content "$root/project/gamelaucher_flutter/android/release.properties" -Raw)
$env:GAMELAUCHER_PACKED_ANDROID_KEYSTORE_PASSWORD=$sign.storePassword
$env:GAMELAUCHER_PACKED_ANDROID_KEY_PASSWORD=$sign.keyPassword
$env:GAMELAUCHER_PACKED_ANDROID_SIGNING_PROPERTIES='H:/vibecoding/gamelauchertarget/touhu-vore-android-20261122/signing/android-release.properties'
. "$root/command/DirectApkSigning.ps1"
. "$root/resource/code/windows-compat/GameNative/tools/DirectGameGlibcBox64.ps1"
$signing=Get-DirectReleaseSigningConfiguration
$tools='D:/vibecoding/sdk/android/build-tools/36.0.0'
$zipalign="$tools/zipalign.exe"
$aapt="$tools/aapt.exe"
$signer="$tools/apksigner.bat"
$unsigned="$Work/unsigned.apk"
$aligned="$Work/aligned.apk"
$signed="$Work/signed.apk"
if(!$ResumeSigning){
New-Item -ItemType Directory $Work|Out-Null
$archive=[IO.Compression.ZipFile]::OpenRead($BaseApk)
try {
    [IO.Compression.ZipFileExtensions]::ExtractToFile($archive.GetEntry('lib/arm64-v8a/libbox64.so'),"$Work/base-box64.so")
} finally { $archive.Dispose() }
Write-GlibcBox64ForApplication -Box64Executable "$Work/base-box64.so" -ApplicationId app.gamelauncher.touhu.wine -OutputPath "$Work/libbox64.so"
. "$PSScriptRoot/Resolve-Box64GameEnvironment.ps1"
$runtimeEnv=Resolve-Box64GameEnvironment "$Compact/Ikemen_GO.exe" 'WINEESYNC=0 PULSE_LATENCY_MSEC=144' 'virgl'
$stage="$Work/mobile.sff"
& $StageTool "$Compact/stages/silver.sff" $stage
if($LASTEXITCODE){throw 'Stage conversion failed'}
& D:/vibecoding/sdk/python312/python.exe -X utf8 "$PSScriptRoot/Pack-IkemenWine.py" $BaseApk $Compact $unsigned $BrandingApk "$Work/libbox64.so" $runtimeEnv $PreviousApk $stage $Ffmpeg
if($LASTEXITCODE){throw 'Wine payload failed'}
$align = Invoke-CapturedAndroidTool -FilePath $zipalign -Arguments @('-f', '-P', '16', '4', $unsigned, $aligned)
if ($align.ExitCode -ne 0) { throw "APK 对齐失败。$($align.Lines -join ' ')" }
}
Assert-DirectApkGlibcBox64 -ApkPath $aligned -ApplicationId app.gamelauncher.touhu.wine
$minSdk = Get-AndroidApkMinSdk -AaptPath $aapt -ApkPath $aligned
$null = Invoke-DirectApkSigning -ApkSignerPath $signer -InputApkPath $aligned -OutputApkPath $signed `
    -KeystorePath $signing.KeystorePath -KeyAlias $signing.KeyAlias `
    -StorePasswordEnvironmentVariable $signing.StorePasswordEnvironmentVariable `
    -KeyPasswordEnvironmentVariable $signing.KeyPasswordEnvironmentVariable -EffectiveMinSdk $minSdk
$signature = Assert-DirectApkSignatureContract -ApkSignerPath $signer -ApkPath $signed -EffectiveMinSdk $minSdk
$meta = Invoke-CapturedAndroidTool -FilePath $aapt -Arguments @('dump', 'badging', $signed)
if($meta.ExitCode -or $meta.StdOut -notmatch "package: name='app.gamelauncher.touhu.wine'" -or $meta.StdOut -notmatch "native-code: 'arm64-v8a'"){throw 'Wine package metadata failed'}
$meta.Lines|Where-Object {$_ -match '^(package:|native-code:|application-label:)'}
$signature|Select-Object V1Verified,V2Verified,V3Verified
Copy-Item -LiteralPath $signed -Destination (Join-Path $env:CODEXMAX_RELEASE_DIR 'TouhuVore-Ikemen-Wine-ARM64-1.0.0-r18.apk')
