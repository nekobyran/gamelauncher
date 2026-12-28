function Invoke-DirectApkZipflinger {
    param([Parameter(Mandatory)][string[]]$Arguments)
    $java = if (-not [string]::IsNullOrWhiteSpace($env:JAVA_HOME)) {
        Join-Path $env:JAVA_HOME 'bin/java.exe'
    } else {
        $command = Get-Command java -ErrorAction SilentlyContinue | Select-Object -First 1
        if ($null -eq $command) { throw 'Java is required to update the direct APK.' }
        $command.Source
    }
    if (-not (Test-Path -LiteralPath $java -PathType Leaf)) { throw "Java executable is unavailable: $java" }
    $versionFile = Join-Path $PSScriptRoot '../gradle/libs.versions.toml'
    $agpLine = @(Select-String -LiteralPath $versionFile -Pattern '^agp\s*=\s*"([^"]+)"')
    if ($agpLine.Count -ne 1) { throw 'Cannot determine the Android Gradle Plugin version.' }
    $agpVersion = $agpLine[0].Matches[0].Groups[1].Value
    $gradleHome = if (-not [string]::IsNullOrWhiteSpace($env:GRADLE_USER_HOME)) {
        $env:GRADLE_USER_HOME
    } else { Join-Path $env:USERPROFILE '.gradle' }
    $zipflingerCache = Join-Path $gradleHome "caches/modules-2/files-2.1/com.android/zipflinger/$agpVersion"
    if (-not (Test-Path -LiteralPath $zipflingerCache -PathType Container)) {
        throw "Android Gradle Plugin Zipflinger is missing from the Gradle cache: $zipflingerCache"
    }
    $jar = Get-ChildItem -LiteralPath $zipflingerCache -Recurse -File -Filter "zipflinger-$agpVersion.jar" |
        Select-Object -First 1 -ExpandProperty FullName
    if (-not $jar) { throw "Android Gradle Plugin Zipflinger JAR is unavailable: $zipflingerCache" }
    $source = Join-Path $PSScriptRoot 'DirectGameNativeApk.java'
    & $java '-Xmx512m' '-cp' $jar $source @Arguments
    if ($LASTEXITCODE -ne 0) { throw "Zipflinger APK update failed with exit code $LASTEXITCODE" }
}

function Update-DirectApkPackedManifest {
    param(
        [Parameter(Mandatory)][string]$ApkPath,
        [Parameter(Mandatory)][string]$ManifestPath
    )
    Invoke-DirectApkZipflinger -Arguments @('--replace-manifest', $ApkPath, $ManifestPath)
}

function Remove-NonXrNativePayload {
    param(
        [Parameter(Mandatory)][string]$InputApk,
        [Parameter(Mandatory)][string]$OutputApk,
        [string]$PatchedBox64 = ''
    )
    $entryName = 'lib/arm64-v8a/libopenxr_loader.so'
    $box64Name = 'lib/arm64-v8a/libbox64.so'
    $licenseName = 'assets/licenses/Box64-MIT.txt'
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $archive = [IO.Compression.ZipFile]::OpenRead($InputApk)
    try {
        $entries = @($archive.Entries | Where-Object { $_.FullName -ceq $entryName })
        if ($entries.Count -gt 1) { throw "Direct APK contains duplicate $entryName entries." }
        $unexpected = @($archive.Entries | Where-Object {
            $_.FullName -match '^lib/[^/]+/libopenxr_loader\.so$' -and $_.FullName -cne $entryName
        })
        if ($unexpected.Count -ne 0) { throw 'OpenXR loader remains in a non-XR direct APK.' }
        if ($PatchedBox64 -and (@($archive.Entries | Where-Object { $_.FullName -ceq $box64Name }).Count -ne 1 -or
                @($archive.Entries | Where-Object { $_.FullName -ceq $licenseName }).Count -gt 1)) {
            throw 'Direct APK must contain exactly one Box64 executable and at most one Box64 license.'
        }
        $removedBytes = if ($entries.Count -eq 1) { [long]$entries[0].Length } else { 0L }
        [string[]]$removedEntries = if ($entries.Count -eq 1) { @($entryName) } else { @() }
    } finally { $archive.Dispose() }

    $license = Join-Path $PSScriptRoot 'Box64-MIT.txt'
    if ($PatchedBox64 -and (-not (Test-Path -LiteralPath $PatchedBox64 -PathType Leaf) -or
            -not (Test-Path -LiteralPath $license -PathType Leaf))) {
        throw 'The patched Box64 executable or its MIT license is missing.'
    }
    Copy-Item -LiteralPath $InputApk -Destination $OutputApk -Force
    $box64Argument = if ($PatchedBox64) { $PatchedBox64 } else { '-' }
    Invoke-DirectApkZipflinger -Arguments @($OutputApk, $box64Argument, $license)
    return [ordered]@{
        schema = 'gamelaucher.non-xr-native-pruning/v1'
        removedEntries = $removedEntries
        removedUncompressedBytes = $removedBytes
        reason = 'Modern ARM64 direct packaging is non-XR; OpenXR loader is outside the selected runtime closure'
    }
}
