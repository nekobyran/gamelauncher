#requires -Version 7.0
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$UpstreamApk,
    [Parameter(Mandatory)][string]$OverlayList,
    [Parameter(Mandatory)][string]$ApplicationId,
    [Parameter(Mandatory)][string]$OutputApk,
    [Parameter(Mandatory)][string]$WorkDirectory,
    [Parameter(Mandatory)][string]$AndroidBuildTools,
    [Parameter(Mandatory)][string]$Python,
    [string]$ScopedDex,
    [string]$WindowsResources,
    [ValidateRange(2, 2100000000)][int]$VersionCode,
    [switch]$ReviseExisting,
    [switch]$Debuggable,
    [string]$LibMainSo,
    [string]$VersionName
)

$ErrorActionPreference = 'Stop'
$UpstreamApk = (Resolve-Path -LiteralPath $UpstreamApk).Path
$OutputApk = [IO.Path]::GetFullPath($OutputApk)
$WorkDirectory = [IO.Path]::GetFullPath($WorkDirectory)
if ((Test-Path -LiteralPath $WorkDirectory) -or (Test-Path -LiteralPath $OutputApk)) {
    throw '输出 APK 和本次构建目录必须是新路径。'
}
$overlays = @(Get-Content -Raw -LiteralPath $OverlayList | ConvertFrom-Json)
if (-not $overlays.Count) { throw '未提供游戏资产覆盖目录。' }
if ($LibMainSo) { $LibMainSo = (Resolve-Path -LiteralPath $LibMainSo).Path }
if ($PSBoundParameters.ContainsKey('VersionName') -and
    ($VersionName -notmatch '^[0-9A-Za-z][0-9A-Za-z._+-]{0,63}$' -or $VersionName.EndsWith('.'))) {
    throw 'VersionName 必须是 1-64 位 ASCII 字母、数字、点、下划线、加号或减号，且以字母或数字开头。'
}

. (Join-Path $PSScriptRoot 'DirectApkSigning.ps1')

$signing = Get-DirectReleaseSigningConfiguration
$aapt = Join-Path $AndroidBuildTools 'aapt.exe'
$signer = Join-Path $AndroidBuildTools 'apksigner.bat'
$zipalign = Join-Path $AndroidBuildTools 'zipalign.exe'
New-Item -ItemType Directory -Path $WorkDirectory | Out-Null
$unsigned = Join-Path $WorkDirectory 'unsigned.apk'
$aligned = Join-Path $WorkDirectory 'aligned.apk'
$signed = Join-Path $WorkDirectory 'signed.apk'
$prepare = Join-Path $PSScriptRoot 'Prepare-IkemenNativeApk.py'
$prepareArguments = @($prepare, '--upstream', $UpstreamApk, '--app-id', $ApplicationId)
foreach ($root in $overlays) { $prepareArguments += @('--overlay', (Resolve-Path -LiteralPath $root).Path) }
if ($ScopedDex) { $prepareArguments += @('--scoped-dex', (Resolve-Path -LiteralPath $ScopedDex).Path) }
if ($WindowsResources) { $prepareArguments += @('--windows-resources', (Resolve-Path -LiteralPath $WindowsResources).Path) }
if ($LibMainSo) { $prepareArguments += @('--libmain-so', $LibMainSo) }
if ($Debuggable) { $prepareArguments += '--debuggable' }
if ($PSBoundParameters.ContainsKey('VersionCode')) { $prepareArguments += @('--version-code', $VersionCode) }
if ($PSBoundParameters.ContainsKey('VersionName')) { $prepareArguments += @('--version-name', $VersionName) }
if ($ReviseExisting) {
    if ($ScopedDex -or -not $PSBoundParameters.ContainsKey('VersionCode')) {
        throw '资源修订需要更新版本号，不能替换签名包的 DEX。'
    }
    $patch = Join-Path $WorkDirectory 'entries'
    $prepareArguments += @('--revision-dir', $patch)
} else {
    $prepareArguments += @('--output', $unsigned)
}
& $Python @prepareArguments
if ($LASTEXITCODE) { throw '未能生成原生游戏资产包。' }
if ($ReviseExisting) {
    $plan = Get-Content -Raw -LiteralPath (Join-Path $patch 'entries.json') | ConvertFrom-Json
    Copy-Item -LiteralPath $UpstreamApk -Destination $unsigned
    $remove = [string[]]$plan.remove
    $add = [string[]]$plan.add
    Push-Location -LiteralPath $patch
    try {
        & $aapt remove $unsigned @remove
        if ($LASTEXITCODE) { throw '替换资源前无法移除旧 APK 条目。' }
        & $aapt add $unsigned @add
        if ($LASTEXITCODE) { throw '无法写入修订的 APK 条目。' }
    } finally { Pop-Location }
}

$align = Invoke-CapturedAndroidTool -FilePath $zipalign -Arguments @('-f', '-P', '16', '4', $unsigned, $aligned)
if ($align.ExitCode -ne 0) { throw "APK 对齐失败。$($align.Lines -join ' ')" }
$minSdk = Get-AndroidApkMinSdk -AaptPath $aapt -ApkPath $aligned
$null = Invoke-DirectApkSigning -ApkSignerPath $signer -InputApkPath $aligned -OutputApkPath $signed `
    -KeystorePath $signing.KeystorePath -KeyAlias $signing.KeyAlias `
    -StorePasswordEnvironmentVariable $signing.StorePasswordEnvironmentVariable `
    -KeyPasswordEnvironmentVariable $signing.KeyPasswordEnvironmentVariable -EffectiveMinSdk $minSdk
$signature = Assert-DirectApkSignatureContract -ApkSignerPath $signer -ApkPath $signed -EffectiveMinSdk $minSdk
$meta = Invoke-CapturedAndroidTool -FilePath $aapt -Arguments @('dump', 'badging', $signed)
$packageLine = "package: name='$ApplicationId'"
if ($meta.ExitCode -ne 0 -or -not $meta.StdOut.StartsWith($packageLine) -or
    $meta.StdOut -notmatch "(?m)^native-code: 'arm64-v8a'" -or
    (($meta.StdOut -match '(?m)^application-debuggable\r?$') -ne [bool]$Debuggable)) {
    throw 'APK 包名、架构或调试设置不符合本次构建配置。'
}
if ($PSBoundParameters.ContainsKey('VersionCode') -and
    $meta.StdOut -notmatch "(?m)\bversionCode='$VersionCode'") {
    throw 'APK versionCode 与本次构建配置不符。'
}
if ($PSBoundParameters.ContainsKey('VersionName') -and
    $meta.StdOut -notmatch ("(?m)\bversionName='" + [regex]::Escape($VersionName) + "'")) {
    throw 'APK versionName 与本次构建配置不符。'
}
if ($ScopedDex -and $meta.StdOut -match 'android\.permission\.(?:MANAGE|READ|WRITE)_EXTERNAL_STORAGE') {
    throw '应用专属目录版本仍声明共享存储权限。'
}
New-Item -ItemType Directory -Path (Split-Path -Parent $OutputApk) -Force | Out-Null
Move-Item -LiteralPath $signed -Destination $OutputApk
$actualVersionName = [regex]::Match($meta.StdOut, "(?m)^package: [^\r\n]*\bversionName='([^']*)'").Groups[1].Value
[pscustomobject]@{
    Apk = $OutputApk
    ApplicationId = $ApplicationId
    MinSdk = $minSdk
    Version = ($meta.Lines | Where-Object { $_.StartsWith('package:') } | Select-Object -First 1)
    VersionName = $actualVersionName
    LibMainSo = $LibMainSo
    SignatureV1 = $signature.V1Verified
    SignatureV2 = $signature.V2Verified
    SignatureV3 = $signature.V3Verified
}
