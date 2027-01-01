param(
    [Parameter(Mandatory)][Alias('WindowsResources')][string]$Compact,
    [string]$Cache,
    [Parameter(Mandatory)][int]$VersionCode,
    [string]$UpstreamApk,
    [string]$LibMainSo,
    [string]$VersionName,
    [string]$ScopedDex,
    [string]$WorkDirectory,
    [string]$OutputApk,
    [switch]$EngineOnly
)
$ErrorActionPreference='Stop'
$root=Split-Path (Split-Path $PSScriptRoot)
$Compact=(Resolve-Path -LiteralPath $Compact).Path
if($PSBoundParameters.ContainsKey('VersionName') -and
   ($VersionName -notmatch '^[0-9A-Za-z][0-9A-Za-z._+-]{0,63}$' -or $VersionName.EndsWith('.'))){
    throw 'VersionName 必须是 1-64 位 ASCII 字母、数字、点、下划线、加号或减号，且以字母或数字开头。'
}
if($PSBoundParameters.ContainsKey('LibMainSo')){
    if([string]::IsNullOrWhiteSpace($LibMainSo)){ throw 'LibMainSo 不得为空。' }
    $LibMainSo=(Resolve-Path -LiteralPath $LibMainSo).Path
}
if([string]::IsNullOrWhiteSpace($UpstreamApk)){
    if($PSBoundParameters.ContainsKey('UpstreamApk')){ throw 'UpstreamApk 不得为空。' }
    if([string]::IsNullOrWhiteSpace($Cache)){ throw '必须提供 -UpstreamApk 或旧版 -Cache。' }
    $UpstreamApk=Join-Path $Cache 'analysis/ikemen-go-v1.0.0/ikemen-go.apk'
}
if(-not (Test-Path -LiteralPath $UpstreamApk -PathType Leaf)){ throw "上游 APK 不存在：$UpstreamApk" }
$UpstreamApk=(Resolve-Path -LiteralPath $UpstreamApk).Path
$env:JAVA_HOME='D:/vibecoding/sdk/gamelaucher-android-jdk21'
$env:PATH="$env:JAVA_HOME/bin;$env:PATH"
$sign=ConvertFrom-StringData (Get-Content "$root/project/gamelaucher_flutter/android/release.properties" -Raw)
$env:GAMELAUCHER_PACKED_ANDROID_KEYSTORE_PASSWORD=$sign.storePassword
$env:GAMELAUCHER_PACKED_ANDROID_KEY_PASSWORD=$sign.keyPassword
$env:GAMELAUCHER_PACKED_ANDROID_SIGNING_PROPERTIES='H:/vibecoding/gamelauchertarget/touhu-vore-android-20261122/signing/android-release.properties'
$work=if($WorkDirectory){$WorkDirectory}else{Join-Path (Split-Path $Compact) "native-arm64-r$VersionCode"}
New-Item -ItemType Directory -Path $work | Out-Null
$Python='D:/vibecoding/sdk/python312/python.exe'
if($EngineOnly){
    if(!$LibMainSo -or !$VersionName -or !$OutputApk){throw '需要引擎库、版本名和输出文件。'}
    $notices=New-Item -ItemType Directory -Path "$work/notices"
    foreach($name in 'SPRITE-PNG-LICENSES.txt','GOPHER-LUA-LICENSE.txt','GO-MP3-LICENSE.txt'){
        Copy-Item -LiteralPath (Join-Path $Compact $name) -Destination $notices.FullName
    }
    $overlay="$work/platform.json"
    ConvertTo-Json -InputObject @($notices.FullName) | Set-Content $overlay -Encoding utf8
    & "$root/command/Build-IkemenNativeApk.ps1" -ReviseExisting -UpstreamApk $UpstreamApk `
        -OverlayList $overlay -ApplicationId app.gamelauncher.touhu.go01 -LibMainSo $LibMainSo `
        -VersionCode $VersionCode -VersionName $VersionName -OutputApk $OutputApk `
        -WorkDirectory "$work/package" -AndroidBuildTools D:/vibecoding/sdk/android/build-tools/36.0.0 -Python $Python
    return
}
$scopedDexPath=''
if($PSBoundParameters.ContainsKey('ScopedDex')){
    if([string]::IsNullOrWhiteSpace($ScopedDex)){ throw 'ScopedDex 不得为空。' }
    $scopedDexPath=(Resolve-Path -LiteralPath $ScopedDex).Path
} elseif(-not $PSBoundParameters.ContainsKey('UpstreamApk') -and -not [string]::IsNullOrWhiteSpace($Cache)){
    $legacyScoped=Join-Path $Cache 'ikemen-migration/scoped-boot/classes2.dex'
    if(Test-Path -LiteralPath $legacyScoped -PathType Leaf){
        $scopedDexPath=(Resolve-Path -LiteralPath $legacyScoped).Path
    }
}
if(-not $scopedDexPath){
    $scopedDir=Join-Path $work 'scoped-boot'
    New-Item -ItemType Directory -Path $scopedDir -Force | Out-Null
    $scopedDexPath=Join-Path $scopedDir 'classes2.dex'
    & $Python "$root/command/Patch-IkemenScopedStorage.py" --apk $UpstreamApk --output $scopedDexPath
    if($LASTEXITCODE){ throw '无法从当前上游 APK 生成 scoped storage DEX。' }
    $scopedDexPath=(Resolve-Path -LiteralPath $scopedDexPath).Path
}
$overlay="$work/platform.json"
ConvertTo-Json -InputObject @("$root/resource/config/ikemen-native") | Set-Content $overlay -Encoding utf8
$package="TouhuVore-Ikemen-ARM64-1.0.0-r$VersionCode.apk"
if($PSBoundParameters.ContainsKey('OutputApk')){
    if([string]::IsNullOrWhiteSpace($OutputApk)){ throw 'OutputApk 不得为空。' }
} else {
    if([string]::IsNullOrWhiteSpace($env:CODEXMAX_RELEASE_DIR)){ throw '未设置 CODEXMAX_RELEASE_DIR，且未提供 -OutputApk。' }
    $OutputApk=Join-Path $env:CODEXMAX_RELEASE_DIR $package
}
$arguments=@{
    OverlayList=$overlay
    WindowsResources=$Compact
    ApplicationId='app.gamelauncher.touhu.go01'
    UpstreamApk=$UpstreamApk
    ScopedDex=$scopedDexPath
    AndroidBuildTools='D:/vibecoding/sdk/android/build-tools/36.0.0'
    Python=$Python
    WorkDirectory="$work/package"
    VersionCode=$VersionCode
    OutputApk=$OutputApk
}
if($PSBoundParameters.ContainsKey('LibMainSo')){ $arguments.LibMainSo=$LibMainSo }
if($PSBoundParameters.ContainsKey('VersionName')){ $arguments.VersionName=$VersionName }
& "$root/command/Build-IkemenNativeApk.ps1" @arguments
