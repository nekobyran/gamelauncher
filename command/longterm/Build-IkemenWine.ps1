param(
    [Parameter(Mandatory)][string]$Compact,
    [Parameter(Mandatory)][string]$BaseApk,
    [Parameter(Mandatory)][string]$Work,
    [Parameter(Mandatory,ParameterSetName='Full')][string]$BrandingApk,
    [Parameter(Mandatory,ParameterSetName='Full')][string]$PreviousApk,
    [Parameter(Mandatory,ParameterSetName='Full')][string]$StageTool,
    [Parameter(Mandatory,ParameterSetName='Revision')][switch]$EngineOnly,
    [string]$Ffmpeg='H:/vibecoding/sdk/ffmpeg/bin/ffmpeg.exe',
    [string]$Box64Executable='H:/vibecoding/gamelauchertarget/gamenative-box64-glibc/box64-pie-stripped',
    [string]$Box64SourceRevision,
    [int]$VersionCode=129,
    [int]$Revision=25,
    [switch]$ResumeSigning
)
$ErrorActionPreference='Stop'
$versionName="1.0.$Revision"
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
if($EngineOnly){
    New-Item -ItemType Directory $Work|Out-Null
    & D:/vibecoding/sdk/python312/python.exe -X utf8 "$PSScriptRoot/Pack-IkemenWine.py" --engine-only $BaseApk $Compact $unsigned $versionName $VersionCode
    if($LASTEXITCODE){throw 'Wine 引擎升级打包失败'}
}else{
if($Box64SourceRevision){
    $provenance=Get-GlibcBox64Authority -Box64Executable $Box64Executable
    if($provenance.record.result -ne 'pass' -or $provenance.record.sourceRevision -ne $Box64SourceRevision){
        throw "指定的 Box64 构建记录与所需上游版本 $Box64SourceRevision 不一致"
    }
    Write-Output "Box64 $($provenance.record.sourceRevision) built from $($provenance.record.sourceProjectRevision)"
}
New-Item -ItemType Directory $Work|Out-Null
Write-GlibcBox64ForApplication -Box64Executable $Box64Executable -ApplicationId app.gamelauncher.touhu.wine -OutputPath "$Work/libbox64.so"
. "$PSScriptRoot/Resolve-Box64GameEnvironment.ps1"
$runtimeEnv=Resolve-Box64GameEnvironment "$Compact/Ikemen_GO.exe" 'WINEESYNC=0 PULSE_LATENCY_MSEC=144' 'virgl'
$stage="$Work/mobile.sff"
& $StageTool "$Compact/stages/silver.sff" $stage
if($LASTEXITCODE){throw 'Stage conversion failed'}
& D:/vibecoding/sdk/python312/python.exe -X utf8 "$PSScriptRoot/Pack-IkemenWine.py" $BaseApk $Compact $unsigned $BrandingApk "$Work/libbox64.so" $runtimeEnv $PreviousApk $stage $Ffmpeg $versionName $VersionCode
if($LASTEXITCODE){throw 'Wine payload failed'}
}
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
if(!$meta.StdOut.Contains("versionCode='$VersionCode'") -or !$meta.StdOut.Contains("versionName='$versionName'")){throw 'Wine APK 版本与本次构建不一致'}
$meta.Lines|Where-Object {$_ -match '^(package:|native-code:|application-label:)'}
$signature|Select-Object V1Verified,V2Verified,V3Verified
Copy-Item -LiteralPath $signed -Destination (Join-Path $env:CODEXMAX_RELEASE_DIR "TouhuVore-Ikemen-Wine-ARM64-1.0.0-r$Revision.apk")
