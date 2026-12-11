# Android APK signing from GameNative/tools/Build-DirectGameApk.ps1.
function Get-DirectReleaseSigningConfiguration {
    $propertiesValue = [string]$env:GAMELAUCHER_PACKED_ANDROID_SIGNING_PROPERTIES
    if ([string]::IsNullOrWhiteSpace($propertiesValue)) {
        throw 'Direct Release signing requires GAMELAUCHER_PACKED_ANDROID_SIGNING_PROPERTIES.'
    }
    if (-not [IO.Path]::IsPathRooted($propertiesValue)) {
        throw 'GAMELAUCHER_PACKED_ANDROID_SIGNING_PROPERTIES must be an absolute file path.'
    }
    $propertiesPath = [IO.Path]::GetFullPath($propertiesValue)
    if (-not (Test-Path -LiteralPath $propertiesPath -PathType Leaf)) {
        throw "Direct Release signing properties are unavailable: $propertiesPath"
    }

    $properties = @{}
    foreach ($line in Get-Content -LiteralPath $propertiesPath -Encoding utf8) {
        $trimmed = $line.Trim()
        if ([string]::IsNullOrWhiteSpace($trimmed) -or $trimmed.StartsWith('#')) { continue }
        $separator = $trimmed.IndexOf('=')
        if ($separator -le 0) { continue }
        $properties[$trimmed.Substring(0, $separator).Trim()] = $trimmed.Substring($separator + 1).Trim()
    }

    $storeFileValue = [string]$properties['storeFile']
    $keyAlias = [string]$properties['keyAlias']
    if ([string]::IsNullOrWhiteSpace($storeFileValue) -or [string]::IsNullOrWhiteSpace($keyAlias)) {
        throw 'Release signing properties must define storeFile and keyAlias.'
    }
    $storePasswordEnvironmentVariable = if ([string]::IsNullOrWhiteSpace([string]$properties['storePasswordEnv'])) {
        'GAMELAUCHER_PACKED_ANDROID_KEYSTORE_PASSWORD'
    } else {
        [string]$properties['storePasswordEnv']
    }
    $keyPasswordEnvironmentVariable = if ([string]::IsNullOrWhiteSpace([string]$properties['keyPasswordEnv'])) {
        'GAMELAUCHER_PACKED_ANDROID_KEY_PASSWORD'
    } else {
        [string]$properties['keyPasswordEnv']
    }
    foreach ($environmentVariable in @($storePasswordEnvironmentVariable, $keyPasswordEnvironmentVariable)) {
        if ($environmentVariable -notmatch '^[A-Za-z_][A-Za-z0-9_]*$') {
            throw "Release signing password environment variable name is invalid: $environmentVariable"
        }
        if ([string]::IsNullOrEmpty([Environment]::GetEnvironmentVariable($environmentVariable, 'Process'))) {
            throw "Release signing requires process environment variable: $environmentVariable"
        }
    }

    $storeFile = if ([IO.Path]::IsPathRooted($storeFileValue)) {
        $storeFileValue
    } else {
        Join-Path (Split-Path -Parent $propertiesPath) $storeFileValue
    }
    if (-not (Test-Path -LiteralPath $storeFile -PathType Leaf)) {
        throw "Direct Release signing keystore is unavailable: $storeFile"
    }
    return [pscustomobject]@{
        PropertiesPath = (Resolve-Path -LiteralPath $propertiesPath).Path
        KeystorePath = (Resolve-Path -LiteralPath $storeFile).Path
        KeyAlias = $keyAlias
        StorePasswordEnvironmentVariable = $storePasswordEnvironmentVariable
        KeyPasswordEnvironmentVariable = $keyPasswordEnvironmentVariable
    }
}

function Get-DirectApkSignaturePolicy {
    param([Parameter(Mandatory)][ValidateRange(21, 36)][int]$EffectiveMinSdk)
    return [pscustomobject]@{
        EffectiveMinSdk = $EffectiveMinSdk
        V1Enabled = $EffectiveMinSdk -lt 24
        V2Enabled = $true
        V3Enabled = $true
    }
}

function Invoke-CapturedAndroidTool {
    param(
        [Parameter(Mandatory)][string]$FilePath,
        [Parameter(Mandatory)][string[]]$Arguments,
        [AllowNull()][string]$StandardInput
    )
    $command = Get-Command $FilePath -ErrorAction Stop
    $resolved = if ($command.Source) { $command.Source } else { $command.Path }
    if ([string]::IsNullOrWhiteSpace($resolved)) { throw "Unable to resolve Android tool: $FilePath" }

    $startInfo = [Diagnostics.ProcessStartInfo]::new()
    $startInfo.WorkingDirectory = (Get-Location).Path
    $startInfo.UseShellExecute = $false
    $startInfo.CreateNoWindow = $true
    $startInfo.RedirectStandardOutput = $true
    $startInfo.RedirectStandardError = $true
    $startInfo.RedirectStandardInput = $PSBoundParameters.ContainsKey('StandardInput')
    $extension = [IO.Path]::GetExtension($resolved)
    if ($extension -in @('.bat', '.cmd')) {
        $cmd = if (-not [string]::IsNullOrWhiteSpace($env:ComSpec)) { $env:ComSpec } else { Join-Path $env:SystemRoot 'System32\cmd.exe' }
        $startInfo.FileName = $cmd
        foreach ($argument in @('/d', '/s', '/c', $resolved)) { [void]$startInfo.ArgumentList.Add($argument) }
    } else {
        $startInfo.FileName = $resolved
    }
    foreach ($argument in @($Arguments)) { [void]$startInfo.ArgumentList.Add([string]$argument) }

    $process = [Diagnostics.Process]::new()
    $process.StartInfo = $startInfo
    try {
        if (-not $process.Start()) { throw "Unable to start Android tool: $FilePath" }
        if ($startInfo.RedirectStandardInput) {
            $process.StandardInput.Write($StandardInput)
            $process.StandardInput.Close()
        }
        $stdoutTask = $process.StandardOutput.ReadToEndAsync()
        $stderrTask = $process.StandardError.ReadToEndAsync()
        $process.WaitForExit()
        $stdout = $stdoutTask.GetAwaiter().GetResult()
        $stderr = $stderrTask.GetAwaiter().GetResult()
        $lines = [Collections.Generic.List[string]]::new()
        foreach ($text in @($stdout, $stderr)) {
            if (-not [string]::IsNullOrEmpty($text)) {
                foreach ($line in @($text -split "`r?`n" | Where-Object { $_ -ne '' })) { $lines.Add($line) }
            }
        }
        return [pscustomobject]@{
            ExitCode = $process.ExitCode
            StdOut = $stdout
            StdErr = $stderr
            Lines = @($lines)
        }
    } finally {
        $process.Dispose()
    }
}

function Get-AndroidApkMinSdk {
    param(
        [Parameter(Mandatory)][string]$AaptPath,
        [Parameter(Mandatory)][string]$ApkPath
    )
    $result = Invoke-CapturedAndroidTool -FilePath $AaptPath -Arguments @('dump', 'badging', $ApkPath)
    if ($result.ExitCode -ne 0) {
        $tail = @($result.Lines | Select-Object -Last 4) -join [Environment]::NewLine
        throw "aapt could not read the built APK manifest ($($result.ExitCode)).`n$tail"
    }
    $text = $result.Lines -join "`n"
    $match = [regex]::Match($text, "(?m)^sdkVersion:'([0-9]+)'\s*$")
    if (-not $match.Success) { throw 'aapt did not report a numeric effective minSdk.' }
    return [int]$match.Groups[1].Value
}

function Invoke-DirectApkSigning {
    param(
        [Parameter(Mandatory)][string]$ApkSignerPath,
        [Parameter(Mandatory)][string]$InputApkPath,
        [Parameter(Mandatory)][string]$OutputApkPath,
        [Parameter(Mandatory)][string]$KeystorePath,
        [Parameter(Mandatory)][string]$KeyAlias,
        [Parameter(Mandatory)][ValidatePattern('^[A-Za-z_][A-Za-z0-9_]*$')][string]$StorePasswordEnvironmentVariable,
        [Parameter(Mandatory)][ValidatePattern('^[A-Za-z_][A-Za-z0-9_]*$')][string]$KeyPasswordEnvironmentVariable,
        [Parameter(Mandatory)][ValidateRange(21, 36)][int]$EffectiveMinSdk
    )
    $policy = Get-DirectApkSignaturePolicy -EffectiveMinSdk $EffectiveMinSdk
    $v1 = $policy.V1Enabled.ToString().ToLowerInvariant()
    $result = Invoke-CapturedAndroidTool -FilePath $ApkSignerPath -Arguments @(
        'sign',
        '--ks', $KeystorePath,
        '--ks-key-alias', $KeyAlias,
        '--ks-pass', "env:$StorePasswordEnvironmentVariable",
        '--key-pass', "env:$KeyPasswordEnvironmentVariable",
        '--min-sdk-version', $EffectiveMinSdk.ToString([Globalization.CultureInfo]::InvariantCulture),
        '--v1-signing-enabled', $v1,
        '--v2-signing-enabled', 'true',
        '--v3-signing-enabled', 'true',
        '--v4-signing-enabled', 'false',
        '--out', $OutputApkPath,
        $InputApkPath
    )
    if ($result.ExitCode -ne 0) {
        $tail = @($result.Lines | Select-Object -Last 6) -join [Environment]::NewLine
        throw "APK signing failed ($($result.ExitCode)).`n$tail"
    }
    return $policy
}

function Assert-DirectApkSignatureContract {
    param(
        [Parameter(Mandatory)][string]$ApkSignerPath,
        [Parameter(Mandatory)][string]$ApkPath,
        [Parameter(Mandatory)][ValidateRange(21, 36)][int]$EffectiveMinSdk
    )
    $policy = Get-DirectApkSignaturePolicy -EffectiveMinSdk $EffectiveMinSdk
    $checks = [Collections.Generic.List[object]]::new()
    if ($policy.V1Enabled) {
        $checks.Add([pscustomobject]@{
            Name = 'v1'
            Pattern = '(?im)^Verified using v1 scheme .*:\s*true\s*$'
            Arguments = @(
                'verify', '--verbose',
                '--min-sdk-version', $EffectiveMinSdk.ToString([Globalization.CultureInfo]::InvariantCulture),
                '--max-sdk-version', '23',
                $ApkPath
            )
        })
    }
    $checks.Add([pscustomobject]@{
        Name = 'v2'
        Pattern = '(?im)^Verified using v2 scheme .*:\s*true\s*$'
        Arguments = @('verify', '--verbose', '--min-sdk-version', '24', '--max-sdk-version', '27', $ApkPath)
    })
    $checks.Add([pscustomobject]@{
        Name = 'v3'
        Pattern = '(?im)^Verified using v3 scheme .*:\s*true\s*$'
        Arguments = @('verify', '--verbose', '--min-sdk-version', '28', '--max-sdk-version', '36', $ApkPath)
    })

    $verified = [ordered]@{ v1 = $false; v2 = $false; v3 = $false }
    foreach ($check in $checks) {
        $result = Invoke-CapturedAndroidTool -FilePath $ApkSignerPath -Arguments $check.Arguments
        $text = $result.Lines -join "`n"
        if ($result.ExitCode -ne 0 -or $text -notmatch $check.Pattern) {
            $tail = @($result.Lines | Select-Object -Last 6) -join [Environment]::NewLine
            throw "APK $($check.Name) signature contract verification failed ($($result.ExitCode)).`n$tail"
        }
        $verified[$check.Name] = $true
    }
    return [pscustomobject]@{
        EffectiveMinSdk = $EffectiveMinSdk
        V1Required = [bool]$policy.V1Enabled
        V1Verified = [bool]$verified.v1
        V2Verified = [bool]$verified.v2
        V3Verified = [bool]$verified.v3
    }
}
