param([Parameter(Mandatory)][string]$Compact,[Parameter(Mandatory)][string]$Cache,[Parameter(Mandatory)][int]$VersionCode)
$ErrorActionPreference='Stop'
$root=Split-Path (Split-Path $PSScriptRoot)
$env:JAVA_HOME='D:/vibecoding/sdk/gamelaucher-android-jdk21'
$env:PATH="$env:JAVA_HOME/bin;$env:PATH"
$sign=ConvertFrom-StringData (Get-Content "$root/project/gamelaucher_flutter/android/release.properties" -Raw)
$env:GAMELAUCHER_PACKED_ANDROID_KEYSTORE_PASSWORD=$sign.storePassword
$env:GAMELAUCHER_PACKED_ANDROID_KEY_PASSWORD=$sign.keyPassword
$env:GAMELAUCHER_PACKED_ANDROID_SIGNING_PROPERTIES='H:/vibecoding/gamelauchertarget/touhu-vore-android-20261122/signing/android-release.properties'
$work=Join-Path (Split-Path $Compact) "native-arm64-r$VersionCode"
New-Item -ItemType Directory -Path $work | Out-Null
$overlay="$work/platform.json"
ConvertTo-Json -InputObject @("$root/resource/config/ikemen-native") | Set-Content $overlay -Encoding utf8
$package="TouhuVore-Ikemen-ARM64-1.0.0-r$VersionCode.apk"
$arguments=@{
    OverlayList=$overlay
    WindowsResources=$Compact
    ApplicationId='app.gamelauncher.touhu.go01'
    UpstreamApk="$Cache/analysis/ikemen-go-v1.0.0/ikemen-go.apk"
    ScopedDex="$Cache/ikemen-migration/scoped-boot/classes2.dex"
    AndroidBuildTools='D:/vibecoding/sdk/android/build-tools/36.0.0'
    Python='D:/vibecoding/sdk/python312/python.exe'
    WorkDirectory="$work/package"
    VersionCode=$VersionCode
    OutputApk=(Join-Path $env:CODEXMAX_RELEASE_DIR $package)
}
& "$root/command/Build-IkemenNativeApk.ps1" @arguments
