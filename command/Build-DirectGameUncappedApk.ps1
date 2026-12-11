#requires -Version 7.0
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$BaseApk,
    [Parameter(Mandatory)][string]$OutputApk,
    [Parameter(Mandatory)][string]$WorkDirectory,
    [Parameter(Mandatory)][string]$AndroidBuildTools,
    [Parameter(Mandatory)][string]$Python,
    [Parameter(Mandatory)][string]$VersionName,
    [Parameter(Mandatory)][ValidateRange(2, 2100000000)][int]$VersionCode,
    [string]$GameFileMap,
    [string]$RuntimeEnvMap,
    [string]$SigningReferenceApk,
    [switch]$ResumeSigning
)

$ErrorActionPreference = 'Stop'
$BaseApk = (Resolve-Path -LiteralPath $BaseApk).Path
$SigningReferenceApk = if ($SigningReferenceApk) { (Resolve-Path -LiteralPath $SigningReferenceApk).Path } else { $BaseApk }
$OutputApk = [IO.Path]::GetFullPath($OutputApk)
$WorkDirectory = [IO.Path]::GetFullPath($WorkDirectory)
if ((Test-Path -LiteralPath $OutputApk) -or (-not $ResumeSigning -and (Test-Path -LiteralPath $WorkDirectory))) {
    throw 'The output APK and any new work directory must not exist.'
}

$builder = Join-Path $PSScriptRoot '../resource/code/windows-compat/GameNative/tools/Build-DirectGameApk.ps1'
$tokens = $null; $parseErrors = $null
$ast = [Management.Automation.Language.Parser]::ParseFile($builder, [ref]$tokens, [ref]$parseErrors)
if ($parseErrors.Count) { throw 'The direct game builder cannot be parsed.' }
foreach ($name in @('Get-DirectReleaseSigningConfiguration', 'Get-DirectApkSignaturePolicy',
        'Invoke-CapturedAndroidTool', 'Get-AndroidApkMinSdk', 'Invoke-DirectApkSigning',
        'Assert-DirectApkSignatureContract')) {
    $definition = $ast.Find({ param($node)
        $node -is [Management.Automation.Language.FunctionDefinitionAst] -and $node.Name -ceq $name
    }, $true)
    if ($null -eq $definition) { throw "Missing direct builder function: $name" }
    . ([scriptblock]::Create($definition.Extent.Text))
}
$signing = Get-DirectReleaseSigningConfiguration
$aapt = Join-Path $AndroidBuildTools 'aapt.exe'
$signer = Join-Path $AndroidBuildTools 'apksigner.bat'
$zipalign = Join-Path $AndroidBuildTools 'zipalign.exe'
$prepare = Join-Path $PSScriptRoot 'Prepare-DirectGameUncappedApk.py'
$prepareArguments = @($prepare, '--base', $BaseApk, '--version', $VersionName, '--code', $VersionCode)
if ($GameFileMap) {
    $prepareArguments += @('--game-file-map', (Resolve-Path -LiteralPath $GameFileMap).Path)
}
if ($RuntimeEnvMap) {
    $prepareArguments += @('--runtime-env-map', (Resolve-Path -LiteralPath $RuntimeEnvMap).Path)
}
$patch = Join-Path $WorkDirectory 'entries'
$patched = Join-Path $WorkDirectory 'patched.apk'
$aligned = Join-Path $WorkDirectory 'aligned.apk'
$signed = Join-Path $WorkDirectory 'signed.apk'

if (-not $ResumeSigning) {
    & $Python @prepareArguments --patch-directory $patch
    if ($LASTEXITCODE) { throw 'Could not prepare APK metadata.' }
    $entries = @(Get-ChildItem -LiteralPath $patch -Recurse -File | ForEach-Object {
        [IO.Path]::GetRelativePath($patch, $_.FullName).Replace('\', '/')
    })
    Copy-Item -LiteralPath $BaseApk -Destination $patched
    Push-Location -LiteralPath $patch
    try {
        & $aapt remove $patched @entries
        if ($LASTEXITCODE) { throw 'Could not remove the old APK metadata entries.' }
        & $aapt add $patched @entries
        if ($LASTEXITCODE) { throw 'Could not write the new APK metadata entries.' }
    } finally { Pop-Location }

    $alignment = Invoke-CapturedAndroidTool -FilePath $zipalign -Arguments @('-f', '-P', '16', '4', $patched, $aligned)
    if ($alignment.ExitCode -ne 0) { throw "APK alignment failed. $($alignment.Lines -join ' ')" }
}
$minSdk = Get-AndroidApkMinSdk -AaptPath $aapt -ApkPath $aligned
$null = Invoke-DirectApkSigning -ApkSignerPath $signer -InputApkPath $aligned -OutputApkPath $signed `
    -KeystorePath $signing.KeystorePath -KeyAlias $signing.KeyAlias `
    -StorePasswordEnvironmentVariable $signing.StorePasswordEnvironmentVariable `
    -KeyPasswordEnvironmentVariable $signing.KeyPasswordEnvironmentVariable -EffectiveMinSdk $minSdk
$signature = Assert-DirectApkSignatureContract -ApkSignerPath $signer -ApkPath $signed -EffectiveMinSdk $minSdk
$certificates = foreach ($apk in @($SigningReferenceApk, $signed)) {
    $info = Invoke-CapturedAndroidTool -FilePath $signer -Arguments @('verify', '--print-certs', $apk)
    $certificate = [regex]::Match($info.Lines -join "`n", '(?im)^Signer #1 certificate SHA-256 digest: ([a-f0-9]{64})$')
    if ($info.ExitCode -ne 0 -or -not $certificate.Success) { throw 'Could not verify the APK signing identity.' }
    $certificate.Groups[1].Value
}
if ($certificates[0] -cne $certificates[1]) { throw 'The signing identity differs from the reference APK.' }

& $Python @prepareArguments --verify-apk $signed
if ($LASTEXITCODE) { throw 'The APK did not match the unchanged-payload release contract.' }
New-Item -ItemType Directory -Path (Split-Path -Parent $OutputApk) -Force | Out-Null
Move-Item -LiteralPath $signed -Destination $OutputApk
[pscustomobject]@{
    Apk = $OutputApk
    VersionName = $VersionName
    VersionCode = $VersionCode
    SignatureV2 = $signature.V2Verified
    SignatureV3 = $signature.V3Verified
}
