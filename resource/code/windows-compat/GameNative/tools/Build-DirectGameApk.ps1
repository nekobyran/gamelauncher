[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$GameDirectory,
    [Parameter(Mandatory)][string]$StartFile,
    [string]$GameClosureManifestJson = '',
    [string]$DuplicateResourceManifest = '',
    [string]$PreviousGameManifestJson = '',
    [Parameter(Mandatory)][ValidateSet('ModernArm64', 'ModernX64', 'LegacyArmv7')][string]$Flavor,
    [ValidateSet('Auto', 'Legacy', 'Modern')][string]$AndroidApiMode = 'Auto',
    [string]$ApplicationId = '',
    [string]$GameName = '',
    [ValidateRange(1, 2100000000)][int]$VersionCode = 1,
    [ValidateLength(1, 64)][string]$VersionName = '1.0.0',
    [ValidateRange(21, 35)][int]$MinSdk = 0,
    [ValidateRange(21, 35)][int]$TargetSdk = 0,
    [ValidateSet('unspecified', 'landscape', 'portrait', 'sensorLandscape', 'sensorPortrait', 'fullSensor')]
    [string]$Orientation = 'sensorLandscape',
    [string]$IconPath = '',
    [string]$OutputDirectory = '',
    [ValidateSet('network-first-time', 'bundled')][string]$RuntimeDelivery = 'bundled',
    [string]$BundledRuntimeDirectory = '',
    [string]$X64ProjectJniDirectory = '',
    [string]$GlibcBox64Executable = 'H:\vibecoding\gamelauchertarget\gamenative-box64-glibc\box64-pie-stripped',
    [string]$RuntimeSettingsJson = '',
    [string]$LauncherPackageMetadataJson = '',
    [string]$ContainerVariant = '',
    [string]$WineVersion = '',
    [string]$Emulator = '',
    [ValidatePattern('^[1-9][0-9]{2,4}x[1-9][0-9]{2,4}$')][string]$ScreenSize = '1280x720',
    [ValidateSet('fifo', 'mailbox', 'immediate', 'relaxed')][string]$PresentMode = 'mailbox',
    [AllowEmptyString()][ValidateSet('', 'vulkan', 'surfaceflinger', 'gl')][string]$DisplayRenderer = '',
    [string]$GraphicsDriver = '',
    [string]$GraphicsDriverVersion = '',
    [string]$GraphicsDriverConfig = '',
    [string]$DxWrapper = '',
    [string]$DxWrapperConfig = '',
    [string]$AudioDriver = 'pulseaudio',
    [string]$EnvironmentVariables = '',
    [string]$WindowsComponents = '',
    [string]$ExecutableArguments = '',
    [ValidateRange(128, 32768)][int]$VideoMemoryMiB = 2048,
    [ValidatePattern('^[A-Za-z0-9_-]{1,32}$')][string]$Language = 'schinese',
    [Nullable[bool]]$ShowFps = $null,
    [Nullable[bool]]$Wow64Mode = $null,
    [Nullable[bool]]$TouchscreenMode = $null,
    [Nullable[bool]]$EnableXInput = $null,
    [Nullable[bool]]$EnableDInput = $null,
        [string[]]$AdditionalGradleProperty = @(),
    [string]$GradleInitScript = '',
    [ValidateSet('Debug', 'Release')][string]$BuildType = 'Debug',
    [ValidateSet('Full', 'DdlcSlim')][string]$RuntimeProfile = 'Full',
    [ValidateSet('Stored', 'Deflate')][string]$GameAssetCompression = 'Stored',
    [ValidateRange(0, [long]::MaxValue)][long]$MaximumApkSizeBytes = 0,
    [string]$ReuseBuiltApkPath = '',
    [switch]$TemplateMode,
    [switch]$KeepStaging,
    [string[]]$ExcludeGameRelativePath = @(),
    [switch]$StreamGamePayload
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

. (Join-Path $PSScriptRoot 'DirectGamePayload.ps1')
. (Join-Path $PSScriptRoot 'DirectGameIcons.ps1')
. (Join-Path $PSScriptRoot 'DirectGameGlibcBox64.ps1')
. (Join-Path $PSScriptRoot 'DirectGameNativeApk.ps1')

$gameNativeRoot = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..')).Path
$workspaceRoot = (Resolve-Path -LiteralPath (Join-Path $gameNativeRoot '..\..\..\..')).Path
$mainAssetRoot = Join-Path $gameNativeRoot 'app\src\main\assets'
$modernAssetRoot = Join-Path $gameNativeRoot 'app\src\modern\assets'
$legacyAssetRoot = Join-Path $gameNativeRoot 'app\src\legacy\assets'
$logRoot = Join-Path $workspaceRoot 'log'
$mandatoryStoredGameAssetExtensions = if ($GameAssetCompression -eq 'Stored') {
    @('exe', 'dll', 'rpa', 'tzst', 'txz', 'zip', '7z', 'rar', 'ico')
} else {
    @('rpa', 'tzst', 'txz', 'zip', '7z', 'rar', 'ico')
}
New-Item -ItemType Directory -Force -Path $logRoot | Out-Null

function Get-DirectAndroidBuildRoot {
    param([AllowEmptyString()][string]$RequestedRoot = '')
    $defaultRoot = 'H:\vibecoding\gamelauchertarget\gamenative-direct'
    $value = if ([string]::IsNullOrWhiteSpace($RequestedRoot)) { $defaultRoot } else { $RequestedRoot.Trim() }
    if (-not [IO.Path]::IsPathRooted($value)) {
        throw "Android build root must be an absolute path: $value"
    }
    return [IO.Path]::GetFullPath($value)
}

function New-DirectGradleBuildLayoutInitScript {
    param([Parameter(Mandatory)][string]$Path)
    $content = @'
def externalBuildRoot = System.getenv("GAMELAUCHER_ANDROID_BUILD_ROOT")
if (externalBuildRoot == null || externalBuildRoot.trim().isEmpty()) {
    throw new GradleException("GAMELAUCHER_ANDROID_BUILD_ROOT is required for external Android build output.")
}
def externalBuildRootDir = new File(externalBuildRoot).canonicalFile
gradle.beforeProject { project ->
    def relativeProjectPath = project.path == ":" ? "root" : project.path.substring(1).replace(":", "/")
    project.layout.buildDirectory.set(new File(externalBuildRootDir, relativeProjectPath))
}
'@
    New-Item -ItemType Directory -Force -Path (Split-Path -Parent $Path) | Out-Null
    Set-Content -LiteralPath $Path -Value $content -Encoding utf8
    return (Resolve-Path -LiteralPath $Path).Path
}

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

function Get-NormalizedRelativePath {
    param([Parameter(Mandatory)][string]$Value)
    $normalized = $Value.Replace('\', '/').Trim()
    if ([string]::IsNullOrWhiteSpace($normalized) -or [IO.Path]::IsPathRooted($normalized)) {
        throw "Relative path required: $Value"
    }
    $parts = $normalized.Split('/')
    if ($parts.Count -eq 0 -or $parts | Where-Object { $_ -in @('', '.', '..') }) {
        throw "Unsafe relative path: $Value"
    }
    if ($normalized.Length -gt 512 -or $normalized.IndexOf([char]0) -ge 0) {
        throw "Relative path is too long or contains NUL: $Value"
    }
    return ($parts -join '/')
}

function Read-PreviousGameManifest {
    param(
        [Parameter(Mandatory)][string]$Path,
        [Parameter(Mandatory)][string]$Title,
        [Parameter(Mandatory)][string]$StartFile
    )
    try {
        $inputFile = Get-Item -LiteralPath $Path -ErrorAction Stop
        if ($inputFile -isnot [IO.FileInfo] -or $inputFile.Length -lt 1 -or $inputFile.Length -gt 1MB) {
            throw 'Invalid previous manifest file.'
        }
        $bytes = [IO.File]::ReadAllBytes($inputFile.FullName)
        $text = [Text.UTF8Encoding]::new($false, $true).GetString($bytes).TrimStart([char]0xFEFF)
        $document = ConvertFrom-Json -InputObject $text -AsHashtable -NoEnumerate
        if ($document -isnot [Collections.IDictionary] -or $bytes.Length -gt 1MB) {
            throw 'Invalid previous manifest JSON.'
        }
        $format = $document['packageFormat'] ?? $document['schemaVersion']
        $entries = $document['files']
        if ($format -notin @(2, 3) -or $entries -isnot [array] -or $entries.Count -lt 1 -or $entries.Count -gt 100000 -or
            [string]$document['title'] -cne $Title -or
            [string]($document['safeName'] ?? $document['title']) -cne $Title -or
            [string]($document['gameAssetRoot'] ?? 'gamelaucher_packed_game/game') -cne 'gamelaucher_packed_game/game' -or
            [string]$document['startFile'] -cne $StartFile -or
            ($null -ne $document['runtime'] -and $document['runtime'] -isnot [Collections.IDictionary])) {
            throw 'Previous manifest package identity mismatch.'
        }
        $byPath = [Collections.Generic.Dictionary[string, object]]::new([StringComparer]::OrdinalIgnoreCase)
        [long]$size = 0
        foreach ($entry in $entries) {
            $relative = [string]$entry['path']
            $entrySize = $entry['sizeBytes']
            if ($entry -isnot [Collections.IDictionary] -or (Get-NormalizedRelativePath $relative) -cne $relative -or
                $relative -match '\p{Cc}' -or [string]$entry['sha256'] -notmatch '\A[0-9a-f]{64}\z' -or
                ($entrySize -isnot [int] -and $entrySize -isnot [long]) -or
                $entrySize -lt 0 -or $entrySize -gt [long]::MaxValue - $size -or -not $byPath.TryAdd($relative, $entry)) {
                throw 'Invalid previous manifest file entry.'
            }
            $size += $entrySize
        }
        foreach ($entry in $entries) {
            if (-not $entry.Contains('aliasOf')) { continue }
            $target = [string]$entry['aliasOf']
            if ($format -ne 3 -or -not $byPath.ContainsKey($target) -or
                [IO.Path]::GetExtension([string]$entry['path']) -notin @('.sff', '.snd', '.png') -or
                [IO.Path]::GetExtension($target) -notin @('.sff', '.snd', '.png')) {
                throw 'Invalid previous manifest alias.'
            }
            $canonical = $byPath[$target]
            if ($canonical.Contains('aliasOf') -or [string]$canonical['path'] -cne $target -or
                $canonical['sizeBytes'] -ne $entry['sizeBytes'] -or $canonical['sha256'] -ne $entry['sha256']) {
                throw 'Invalid previous manifest alias target.'
            }
        }
        $previousId = $document['gameId']
        $declaredSize = $document['totalSizeBytes'] ?? $size
        $identitySize = $document['gameIdentitySizeBytes'] ?? $size
        if (-not $byPath.ContainsKey($StartFile) -or ($previousId -isnot [int] -and $previousId -isnot [long]) -or
            $previousId -lt 1 -or $previousId -gt [int]::MaxValue -or
            ($declaredSize -isnot [int] -and $declaredSize -isnot [long]) -or $declaredSize -ne $size -or
            ($identitySize -isnot [int] -and $identitySize -isnot [long]) -or $identitySize -lt 0) {
            throw 'Invalid previous manifest game ID, start file or total size.'
        }
        return [pscustomobject]@{ Bytes = $bytes; GameId = [int]$previousId; IdentitySizeBytes = [long]$identitySize }
    } catch {
        throw 'PreviousGameManifestJson must contain the original manifest of this game package (format 2 or 3).'
    }
}

function Resolve-ActualCasePath {
    param(
        [Parameter(Mandatory)][string]$Root,
        [Parameter(Mandatory)][string]$RelativePath
    )
    $actualSegments = [Collections.Generic.List[string]]::new()
    $current = $Root
    foreach ($segment in $RelativePath.Replace('\', '/').Split('/')) {
        $matches = @(Get-ChildItem -LiteralPath $current -Force | Where-Object {
            [string]::Equals($_.Name, $segment, [StringComparison]::OrdinalIgnoreCase)
        })
        if ($matches.Count -eq 0) {
            throw "Path segment not found while resolving case: $RelativePath (segment=$segment)"
        }
        if ($matches.Count -gt 1) {
            throw "Ambiguous case-insensitive path segment: $RelativePath (segment=$segment)"
        }
        $current = $matches[0].FullName
        $actualSegments.Add($matches[0].Name)
    }
    return [pscustomobject]@{
        RelativePath = $actualSegments -join '/'
        FullPath = $current
    }
}

function Get-RelativePath {
    param([Parameter(Mandatory)][string]$Root, [Parameter(Mandatory)][string]$Path)
    return ([IO.Path]::GetRelativePath($Root, $Path)).Replace('\', '/')
}

function Test-IgnoredGamePath {
    param([Parameter(Mandatory)][string]$RelativePath)
    $segments = $RelativePath.Split('/')
    if ($segments | Where-Object { $_ -in @('.git', '.svn', '.hg') }) { return $true }
    return $segments[-1] -in @('Thumbs.db', 'desktop.ini', '.DS_Store')
}

function Test-PortableExecutable {
    param([Parameter(Mandatory)][string]$Path)
    $stream = [IO.File]::Open($Path, [IO.FileMode]::Open, [IO.FileAccess]::Read, [IO.FileShare]::Read)
    try {
        if ($stream.Length -lt 64) { return $false }
        $reader = [IO.BinaryReader]::new($stream)
        try {
            if ($reader.ReadUInt16() -ne 0x5A4D) { return $false }
            $stream.Position = 0x3C
            $peOffset = $reader.ReadInt32()
            if ($peOffset -lt 64 -or $peOffset + 4 -gt $stream.Length) { return $false }
            $stream.Position = $peOffset
            return $reader.ReadUInt32() -eq 0x00004550
        } finally {
            $reader.Dispose()
        }
    } finally {
        $stream.Dispose()
    }
}

function Add-FileByLinkOrCopy {
    param(
        [Parameter(Mandatory)][string]$Source,
        [Parameter(Mandatory)][string]$Destination,
        [switch]$Replace
    )
    if (-not (Test-Path -LiteralPath $Source -PathType Leaf)) { throw "Required file missing: $Source" }
    if (Test-Path -LiteralPath $Destination) {
        if (-not $Replace) { throw "Staging collision: $Destination" }
        Remove-Item -LiteralPath $Destination -Force
    }
    New-Item -ItemType Directory -Force -Path (Split-Path -Parent $Destination) | Out-Null
    try {
        New-Item -ItemType HardLink -Path $Destination -Target $Source -ErrorAction Stop | Out-Null
    } catch {
        Copy-Item -LiteralPath $Source -Destination $Destination -Force
    }
}

function Add-AuthorityDeclaredRuntimeBundle {
    param(
        [Parameter(Mandatory)][string]$SourceRoot,
        [Parameter(Mandatory)][string]$DestinationRoot,
        [AllowEmptyCollection()][string[]]$SelectedAssetPaths = @(),
        [switch]$SourceSizeAuthority
    )
    $source = (Resolve-Path -LiteralPath $SourceRoot).Path
    $reparse = Get-ChildItem -LiteralPath $source -Force -Recurse | Where-Object {
        ($_.Attributes -band [IO.FileAttributes]::ReparsePoint) -ne 0
    } | Select-Object -First 1
    if ($reparse) { throw "Runtime directory contains a reparse point: $($reparse.FullName)" }

    $authorityPath = Join-Path $source 'offline-runtime-authority.json'
    if (-not (Test-Path -LiteralPath $authorityPath -PathType Leaf)) {
        throw "Bundled runtime authority is missing: $authorityPath"
    }
    $authorityFile = Get-Item -LiteralPath $authorityPath
    if ($authorityFile.Length -le 0 -or $authorityFile.Length -gt 4MB) {
        throw "Bundled runtime authority is empty or oversized: $authorityPath"
    }
    try {
        $authority = Get-Content -LiteralPath $authorityPath -Raw -Encoding utf8 | ConvertFrom-Json
    } catch {
        throw "Bundled runtime authority is invalid JSON: $authorityPath"
    }
    if ([int]$authority.schemaVersion -ne 1 -or [string]$authority.result -ne 'pass') {
        throw 'Bundled runtime authority schema/result is not accepted.'
    }
    if ($SourceSizeAuthority -and ([string]$authority.schema -ne 'gamelaucher.offline-native-x64-source-size/v1' -or
            [string]$authority.verification -ne 'source-and-size' -or [string]$authority.flavor -ne 'ModernX64')) {
        throw 'Native x86_64 runtime authority source/size contract is not accepted.'
    }
    $artifacts = @($authority.artifacts)
    if ($artifacts.Count -lt 1 -or $artifacts.Count -gt 512) {
        throw "Bundled runtime authority artifact count is invalid: $($artifacts.Count)"
    }

    $seen = [Collections.Generic.HashSet[string]]::new([StringComparer]::OrdinalIgnoreCase)
    $validatedArtifacts = [Collections.Generic.List[object]]::new()
    [long]$validatedBytes = 0
    foreach ($artifact in $artifacts) {
        $relative = Get-NormalizedRelativePath ([string]$artifact.assetPath)
        if ($relative -eq 'offline-runtime-authority.json' -or
            $relative -notmatch '^[A-Za-z0-9._+-]+(?:/[A-Za-z0-9._+-]+)*$' -or
            -not $seen.Add($relative)) {
            throw "Bundled runtime authority contains an unsafe or duplicate path: $relative"
        }
        $runtimeFile = Join-Path $source ($relative -replace '/', [IO.Path]::DirectorySeparatorChar)
        if (-not (Test-Path -LiteralPath $runtimeFile -PathType Leaf)) {
            throw "Authority-declared runtime asset is missing: $relative"
        }
        $expectedSize = [long]$artifact.sizeBytes
        $expectedHash = if ($SourceSizeAuthority) { '' } else { [string]$artifact.sha256 }
        $actualFile = Get-Item -LiteralPath $runtimeFile
        if ($expectedSize -le 0 -or [long]$actualFile.Length -ne $expectedSize) {
            throw "Authority-declared runtime asset size mismatch: $relative"
        }
        if (-not $SourceSizeAuthority -and $expectedHash -notmatch '^[A-Fa-f0-9]{64}$') {
            throw "Authority-declared runtime asset hash is invalid: $relative"
        }
        if (-not $SourceSizeAuthority) {
            $actualHash = (Get-FileHash -LiteralPath $runtimeFile -Algorithm SHA256).Hash
            if (-not $actualHash.Equals($expectedHash, [StringComparison]::OrdinalIgnoreCase)) {
                throw "Authority-declared runtime asset hash mismatch: $relative"
            }
        } elseif ([string]::IsNullOrWhiteSpace([string]$artifact.source)) {
            throw "Authority-declared runtime asset source is missing: $relative"
        }
        $validatedArtifacts.Add([pscustomobject]@{
            RelativePath = $relative
            SourcePath = $runtimeFile
            AuthorityRecord = $artifact
        })
        $validatedBytes += $expectedSize
    }
    if ($null -eq $authority.PSObject.Properties['artifactCount'] -or
        [int]$authority.artifactCount -ne $validatedArtifacts.Count -or
        $null -eq $authority.PSObject.Properties['totalBytes'] -or
        [long]$authority.totalBytes -ne $validatedBytes) {
        throw 'Bundled runtime authority artifactCount/totalBytes does not match its verified artifacts.'
    }

    $selection = [Collections.Generic.HashSet[string]]::new([StringComparer]::OrdinalIgnoreCase)
    foreach ($selectedPath in @($SelectedAssetPaths)) {
        $relative = Get-NormalizedRelativePath ([string]$selectedPath)
        if (-not $selection.Add($relative)) {
            throw "Bundled runtime selection contains a duplicate path: $relative"
        }
        if (-not $seen.Contains($relative)) {
            throw "Bundled runtime selection is absent from the verified authority: $relative"
        }
    }
    $selectedArtifacts = if ($selection.Count -eq 0) {
        @($validatedArtifacts)
    } else {
        @($validatedArtifacts | Where-Object { $selection.Contains($_.RelativePath) })
    }
    foreach ($artifact in $selectedArtifacts) {
        Add-FileByLinkOrCopy `
            -Source $artifact.SourcePath `
            -Destination (Join-Path $DestinationRoot ($artifact.RelativePath -replace '/', [IO.Path]::DirectorySeparatorChar)) `
            -Replace
    }
    $destinationAuthority = Join-Path $DestinationRoot 'offline-runtime-authority.json'
    if ($selection.Count -eq 0) {
        Add-FileByLinkOrCopy `
            -Source $authorityPath `
            -Destination $destinationAuthority `
            -Replace
    } else {
        $selectedRecords = @($selectedArtifacts | ForEach-Object { $_.AuthorityRecord })
        [long]$selectedBytes = 0
        foreach ($record in $selectedRecords) { $selectedBytes += [long]$record.sizeBytes }
        $derivedAuthority = [ordered]@{
            schema = 'gamelaucher.offline-runtime-authority-selected-subset/v1'
            schemaVersion = 1
            result = 'pass'
            flavor = [string]$authority.flavor
            modernRuntimeKind = if ($null -ne $authority.PSObject.Properties['modernRuntimeKind']) { [string]$authority.modernRuntimeKind } else { '' }
            runtimeDelivery = [string]$authority.runtimeDelivery
            selectionMode = 'explicit-allow-list'
            sourceAuthoritySha256 = if ($SourceSizeAuthority) { $null } else { (Get-FileHash -LiteralPath $authorityPath -Algorithm SHA256).Hash }
            verification = if ($SourceSizeAuthority) { 'source-and-size' } else { 'sha256' }
            sourceArtifactCount = $validatedArtifacts.Count
            sourceArtifactPaths = @($validatedArtifacts | ForEach-Object { $_.RelativePath })
            artifactCount = $selectedRecords.Count
            totalBytes = $selectedBytes
            artifacts = $selectedRecords
            runtimeChain = if ($null -ne $authority.PSObject.Properties['runtimeChain']) {
                $authority.runtimeChain
            } else {
                $null
            }
            runtimeClaim = 'verified source authority; explicit packaged runtime subset'
            generatedAt = (Get-Date).ToString('o')
        }
        $derivedAuthority | ConvertTo-Json -Depth 12 |
            Set-Content -LiteralPath $destinationAuthority -Encoding utf8
    }
    return $selectedArtifacts.Count
}

function Test-RuntimeOwnedDefaultAssetPath {
    param([Parameter(Mandatory)][string]$RelativePath)
    $normalized = (Get-NormalizedRelativePath $RelativePath).ToLowerInvariant()
    # The archives under wincomponents/ are runtime-authority owned, but this small
    # descriptor is launcher setup metadata and must remain available even in slim APKs.
    if ($normalized -eq 'wincomponents/wincomponents.json') { return $false }
    if ($normalized -match '^(box86_64|fexcore|wowbox64|dxwrapper|graphics_driver|wincomponents|wine)/') {
        return $true
    }
    if ($normalized -match '^(box64|box86|fexcore)_env_vars\.json$') { return $true }
    if ($normalized -match '^(arm64ec|x86_64)_input_dlls\.tzst$') { return $true }
    if ($normalized -match '^pulseaudio-[^/]+\.tzst$') { return $true }
    if ($normalized -in @(
            'container_files_download.json',
            'graphics_driver_download.json',
            'dxwrapper_download.json',
            'wincomponents_download.json',
            'common_dlls.json',
            'gpu_cards.json',
            'wine_debug_channels.json',
            'wine_startmenu.json',
            'redirect.tzst'
        )) {
        return $true
    }
    return $false
}

function Add-CuratedDefaultAssets {
    param(
        [Parameter(Mandatory)][string[]]$SourceRoots,
        [Parameter(Mandatory)][string]$RuntimeRoot,
        [Parameter(Mandatory)][string]$DestinationRoot
    )
    $runtimePaths = [Collections.Generic.HashSet[string]]::new([StringComparer]::OrdinalIgnoreCase)
    foreach ($runtimeFile in @(Get-ChildItem -LiteralPath $RuntimeRoot -Force -Recurse -File)) {
        [void]$runtimePaths.Add((Get-NormalizedRelativePath (Get-RelativePath -Root $RuntimeRoot -Path $runtimeFile.FullName)))
    }

    $stagedPaths = [Collections.Generic.HashSet[string]]::new([StringComparer]::OrdinalIgnoreCase)
    $count = 0
    foreach ($sourceRootValue in $SourceRoots) {
        $sourceRoot = (Resolve-Path -LiteralPath $sourceRootValue).Path
        $reparse = Get-ChildItem -LiteralPath $sourceRoot -Force -Recurse | Where-Object {
            ($_.Attributes -band [IO.FileAttributes]::ReparsePoint) -ne 0
        } | Select-Object -First 1
        if ($reparse) { throw "Default asset directory contains a reparse point: $($reparse.FullName)" }

        foreach ($file in @(Get-ChildItem -LiteralPath $sourceRoot -Force -Recurse -File | Sort-Object FullName)) {
            $relative = Get-NormalizedRelativePath (Get-RelativePath -Root $sourceRoot -Path $file.FullName)
            if ($runtimePaths.Contains($relative) -or (Test-RuntimeOwnedDefaultAssetPath -RelativePath $relative)) {
                continue
            }
            if ($RuntimeProfile -eq 'DdlcSlim' -and
                $relative -match '^(?i:steampipe|lsfg_vk)/') {
                # A direct DDLC package launches the bundled executable and disables
                # frame generation. Steam-pipe replacement DLLs and LSFG are launcher
                # features, not members of this game's runtime closure.
                continue
            }
            Add-FileByLinkOrCopy `
                -Source $file.FullName `
                -Destination (Join-Path $DestinationRoot ($relative -replace '/', [IO.Path]::DirectorySeparatorChar)) `
                -Replace
            [void]$stagedPaths.Add($relative)
            $count++
        }
    }

    $undeclaredBox64 = @(Get-ChildItem -LiteralPath (Join-Path $DestinationRoot 'box86_64') -File -Filter 'box64-*.tzst' -ErrorAction SilentlyContinue)
    if ($undeclaredBox64.Count -gt 0) {
        throw "Undeclared Box64 runtime asset reached curated defaults: $(@($undeclaredBox64.Name) -join ', ')"
    }
    foreach ($runtimePath in $runtimePaths) {
        if ($stagedPaths.Contains($runtimePath)) {
            throw "Curated default asset overlaps locked runtime authority: $runtimePath"
        }
    }
    return $count
}

function Get-RuntimeOverrides {
    param([string]$Value)
    if ([string]::IsNullOrWhiteSpace($Value)) { return @{} }
    $raw = if (Test-Path -LiteralPath $Value -PathType Leaf) {
        Get-Content -LiteralPath $Value -Raw -Encoding utf8
    } else {
        $Value
    }
    $parsed = $raw | ConvertFrom-Json -AsHashtable
    if ($parsed -isnot [Collections.IDictionary]) { throw 'RuntimeSettingsJson must be a JSON object or a path to one.' }
    return $parsed
}

function Get-LauncherPackageMetadata {
    param([string]$Value)
    if ([string]::IsNullOrWhiteSpace($Value)) { return $null }
    $raw = if (Test-Path -LiteralPath $Value -PathType Leaf) {
        Get-Content -LiteralPath $Value -Raw -Encoding utf8
    } else {
        $Value
    }
    if ($raw.IndexOf([char]0) -ge 0) { throw 'LauncherPackageMetadataJson contains NUL.' }
    if ([Text.Encoding]::UTF8.GetByteCount($raw) -gt 1MB) {
        throw 'LauncherPackageMetadataJson exceeds the 1 MiB safety limit.'
    }
    $parsed = $raw | ConvertFrom-Json -AsHashtable
    if ($parsed -isnot [Collections.IDictionary]) {
        throw 'LauncherPackageMetadataJson must be a JSON object or a path to one.'
    }
    $hasProfile = $parsed.Contains('builtInVirtualControlProfile')
    $enabledValue = if ($parsed.Contains('builtInVirtualControlProfileEnabled')) { $parsed['builtInVirtualControlProfileEnabled'] } else { $null }
    $profileEnabled = if ($null -eq $enabledValue) {
        $hasProfile
    } elseif ($enabledValue -is [bool]) {
        $enabledValue
    } elseif ($enabledValue -is [ValueType]) {
        $number = [math]::Truncate([double]$enabledValue)
        if ($number -notin @(0, 1)) { throw 'builtInVirtualControlProfileEnabled must be a boolean or 0/1.' }
        $number -eq 1
    } else {
        $flag = ([string]$enabledValue).Trim().ToLowerInvariant()
        if ($flag -in @('1', 'true', 'on', 'yes')) { $true }
        elseif ($flag -in @('0', 'false', 'off', 'no')) { $false }
        else { throw 'builtInVirtualControlProfileEnabled must be a boolean or 0/1.' }
    }
    if ($profileEnabled) {
        $profile = if ($hasProfile) { $parsed['builtInVirtualControlProfile'] } else { $null }
        if ($profile -isnot [Collections.IDictionary]) { throw 'Enabled builtInVirtualControlProfile must be a JSON object.' }
        $codec = 'gamelaucher.virtual-control-profile.v2'
        if (-not $profile.Contains('codec') -or [string]$profile['codec'] -cne $codec) {
            throw 'builtInVirtualControlProfile codec must be gamelaucher.virtual-control-profile.v2.'
        }
        if (-not $parsed.Contains('builtInVirtualControlProfileCodec')) {
            $parsed['builtInVirtualControlProfileCodec'] = $codec
        } elseif ([string]$parsed['builtInVirtualControlProfileCodec'] -cne $codec) {
            throw 'builtInVirtualControlProfileCodec must match the profile codec.'
        }
    } elseif ($hasProfile -and $null -ne $parsed['builtInVirtualControlProfile']) {
        throw 'Disabled builtInVirtualControlProfileEnabled must not contain a profile.'
    }
    return $parsed
}

function Assert-LauncherPackageMetadataMatchesRuntime {
    param(
        [AllowNull()][Collections.IDictionary]$Metadata,
        [Parameter(Mandatory)][Collections.IDictionary]$Runtime
    )
    if ($null -eq $Metadata) { return }
    if (-not $Metadata.Contains('runtimeSettingsSnapshot') -or
        $Metadata.runtimeSettingsSnapshot -isnot [Collections.IDictionary]) {
        throw 'Launcher package metadata must contain an object runtimeSettingsSnapshot.'
    }
    $snapshot = [Collections.IDictionary]$Metadata.runtimeSettingsSnapshot
    $mode = ([string]$snapshot.runtimeWineDirectXMode).Trim().ToLowerInvariant()
    if ($mode -in @('off', 'builtin')) { $mode = 'wined3d' }
    $isArm64 = [string]$Runtime.androidAbi -eq 'arm64-v8a'
    $isLegacySystemVulkan = -not $isArm64 -and [string]$Runtime.graphicsDriver -ceq 'system-vulkan'
    switch ($mode) {
        'dxvk' {
            $expectedWrapper = 'dxvk'
            if ($isLegacySystemVulkan) {
                $runtimeVersion = [regex]::Match([string]$Runtime.dxwrapperConfig, '(?:^|,)version=([^,]+)').Groups[1].Value
                $expectedLabel = "DXVK $runtimeVersion"
                $expectedApi = 'D3D8/9/10/11 -> Vulkan'
                $expectedBackend = 'launcher-owned-system-vulkan-dxvk'
            } else {
                $expectedLabel = 'DXVK'
                $expectedApi = 'D3D9-D3D11 -> Vulkan'
                $expectedBackend = if ([string]$Runtime.androidAbi -eq 'x86_64') { 'launcher-owned-native-x64-dxvk-vulkan' } elseif ($isArm64) { 'launcher-owned-wrapper-dxvk-vulkan' } else { 'launcher-owned-virgl-dxvk-vulkan' }
            }
        }
                'vkd3d' {
            $expectedWrapper = 'vkd3d'
            $expectedLabel = 'VKD3D'
            $expectedApi = 'D3D12 -> Vulkan'
            $expectedBackend = if ($isArm64) {
                'launcher-owned-wrapper-vkd3d-vulkan'
            } elseif ($isLegacySystemVulkan) {
                'launcher-owned-system-vulkan-vkd3d'
            } else {
                'launcher-owned-virgl-vkd3d-vulkan'
            }
        }
        'wined3d' {
            $expectedWrapper = 'wined3d'
            $expectedLabel = 'WineD3D'
            $expectedApi = 'D3D -> OpenGL/GDI'
            $expectedBackend = if ([string]$Runtime.androidAbi -eq 'x86_64') {
                'launcher-owned-native-x64-wined3d'
            } elseif ($isArm64 -and [string]$Runtime.graphicsDriver -cne 'virgl') {
                'launcher-owned-wrapper-wined3d'
            } else {
                'launcher-owned-virgl-wined3d'
            }
        }
        default { throw "Unsupported launcher metadata DirectX mode: $mode" }
    }
    foreach ($comparison in @(
            [pscustomobject]@{ Name = 'runtime dxwrapper'; Actual = [string]$Runtime.dxwrapper; Expected = $expectedWrapper },
            [pscustomobject]@{ Name = 'runtime displayRenderer'; Actual = [string]$Runtime.displayRenderer; Expected = [string]$snapshot.runtimeWineDisplayRenderer },
            [pscustomobject]@{ Name = 'runtime rendererPresentMode'; Actual = [string]$Runtime.rendererPresentMode; Expected = [string]$snapshot.runtimeWinePresentMode },
            [pscustomobject]@{ Name = 'runtimeWineDirectXModeLabel'; Actual = [string]$snapshot.runtimeWineDirectXModeLabel; Expected = $expectedLabel },
            [pscustomobject]@{ Name = 'runtimeWineDirectXApi'; Actual = [string]$snapshot.runtimeWineDirectXApi; Expected = $expectedApi },
            [pscustomobject]@{ Name = 'runtimeWineDirectXModePlatformBackendId'; Actual = [string]$snapshot.runtimeWineDirectXModePlatformBackendId; Expected = $expectedBackend },
            [pscustomobject]@{ Name = 'runtimeWineDirectXModeBlocker'; Actual = [string]$snapshot.runtimeWineDirectXModeBlocker; Expected = 'physical_runtime_proof_required' }
        )) {
        if ($comparison.Actual -cne $comparison.Expected) {
            throw "Launcher metadata/runtime contract mismatch for $($comparison.Name): actual='$($comparison.Actual)' expected='$($comparison.Expected)'."
        }
    }
    if ($mode -eq 'dxvk') {
        $runtimeVersion = [regex]::Match([string]$Runtime.dxwrapperConfig, '(?:^|,)version=([^,]+)').Groups[1].Value
        $snapshotVersion = if ($snapshot.Contains('runtimeWineDxvkVersion')) {
            [string]$snapshot.runtimeWineDxvkVersion
        } else {
            ''
        }
        if ([string]::IsNullOrWhiteSpace($snapshotVersion) -and $isLegacySystemVulkan) {
            $snapshotVersion = [regex]::Match(
                [string]$snapshot.runtimeWineDirectXModeLabel,
                '^DXVK (.+)$'
            ).Groups[1].Value
        }
        if ($snapshotVersion -eq 'default') { $snapshotVersion = '2.7.1' }
        if ([string]::IsNullOrWhiteSpace($runtimeVersion) -or $runtimeVersion -cne $snapshotVersion) {
            throw "Launcher metadata/runtime DXVK version mismatch: runtime='$runtimeVersion' snapshot='$snapshotVersion'."
        }
    }
}

function Copy-LegacyAsset {
    param([Parameter(Mandatory)][string]$RelativePath, [Parameter(Mandatory)][string]$RuntimeRoot)
    $source = Join-Path $legacyAssetRoot $RelativePath
    $destination = Join-Path $RuntimeRoot $RelativePath
    Add-FileByLinkOrCopy -Source $source -Destination $destination -Replace
}

function Copy-ModernAsset {
    param([Parameter(Mandatory)][string]$RelativePath, [Parameter(Mandatory)][string]$RuntimeRoot)
    $source = Join-Path $modernAssetRoot $RelativePath
    $destination = Join-Path $RuntimeRoot $RelativePath
    Add-FileByLinkOrCopy -Source $source -Destination $destination -Replace
}

function Get-LegacyRuntimeArchivePaths {
    param([Parameter(Mandatory)][Collections.IDictionary]$Runtime)

    $archives = [Collections.Generic.List[string]]::new()
    $driver = [string]$Runtime.graphicsDriver
    switch ($driver) {
                'system-vulkan' {
            if ([string]$Runtime.displayRenderer -cne 'vulkan') {
                throw 'LegacyArmv7 system-vulkan requires displayRenderer=vulkan.'
            }
            if ([string]$Runtime.dxwrapper -notin @('dxvk', 'vkd3d')) {
                throw 'LegacyArmv7 system-vulkan requires dxwrapper=dxvk or vkd3d.'
            }
        }
        'virgl' {
            if ([string]$Runtime.displayRenderer -cne 'gl') {
                throw 'LegacyArmv7 virgl requires displayRenderer=gl.'
            }
            $version = if ($Runtime.graphicsDriverVersion) { [string]$Runtime.graphicsDriverVersion } else { '23.1.9' }
            if ($version -cne '23.1.9') {
                throw "LegacyArmv7 virgl requires the verified 23.1.9 asset; received '$version'."
            }
            $archives.Add("graphics_driver\virgl-$version.tzst")
        }
        'vortek' {
            $archives.Add('graphics_driver\vortek-2.1.tzst')
            $archives.Add('graphics_driver\zink-22.2.5.tzst')
        }
        'turnip' {
            $version = if ($Runtime.graphicsDriverVersion) { [string]$Runtime.graphicsDriverVersion } else { '25.2.0' }
            $archives.Add("graphics_driver\turnip-$version.tzst")
        }
        default { throw "Legacy direct packaging cannot statically resolve graphics driver assets for: $driver" }
    }

    $dxwrapper = [string]$Runtime.dxwrapper
    switch ($dxwrapper) {
        { $_ -in @('wined3d', 'builtin') } {}
                'dxvk' {
            $matches = [regex]::Matches([string]$Runtime.dxwrapperConfig, '(?:^|,)version=([^,]+)')
            if ($matches.Count -ne 1) {
                throw 'Legacy DXVK requires exactly one version=<asset version> in dxwrapperConfig.'
            }
            $version = $matches[0].Groups[1].Value
            if ($version -notmatch '^[A-Za-z0-9][A-Za-z0-9._-]{0,63}$') {
                throw "Legacy DXVK asset version is invalid: '$version'."
            }
            $archives.Add("dxwrapper\dxvk-$version.tzst")
            if ($driver -cne 'system-vulkan') {
                $archives.Add('dxwrapper\d8vk-1.0.tzst')
            }
        }
        'vkd3d' {
            if ($driver -cne 'system-vulkan') {
                throw 'Legacy VKD3D direct packaging requires graphicsDriver=system-vulkan.'
            }
            $dxvkMatches = [regex]::Matches([string]$Runtime.dxwrapperConfig, '(?:^|,)version=([^,]+)')
            $vkd3dMatches = [regex]::Matches([string]$Runtime.dxwrapperConfig, '(?:^|,)vkd3dVersion=([^,]+)')
            if ($dxvkMatches.Count -ne 1 -or $vkd3dMatches.Count -ne 1) {
                throw 'Legacy VKD3D requires exactly one version=<DXVK companion> and one vkd3dVersion=<VKD3D asset> in dxwrapperConfig.'
            }
            $dxvkVersion = $dxvkMatches[0].Groups[1].Value
            $vkd3dVersion = $vkd3dMatches[0].Groups[1].Value
            foreach ($versionEntry in @(
                    [pscustomobject]@{ Name = 'DXVK companion'; Value = $dxvkVersion },
                    [pscustomobject]@{ Name = 'VKD3D'; Value = $vkd3dVersion }
                )) {
                if ($versionEntry.Value -notmatch '^[A-Za-z0-9][A-Za-z0-9._-]{0,63}$') {
                    throw "Legacy $($versionEntry.Name) asset version is invalid: '$($versionEntry.Value)'."
                }
            }
            $archives.Add("dxwrapper\dxvk-$dxvkVersion.tzst")
            $archives.Add("dxwrapper\vkd3d-$vkd3dVersion.tzst")
        }
        default { throw "Legacy direct packaging cannot statically resolve DX wrapper: $dxwrapper" }
    }
    return [string[]]$archives.ToArray()
}

function Get-LegacyArmv7AuthorityAssetPaths {
    param(
        [Parameter(Mandatory)][Collections.IDictionary]$Runtime,
        [AllowEmptyCollection()][string[]]$EnabledWindowsComponents = @()
    )
    $paths = [Collections.Generic.List[string]]::new()
    foreach ($path in @(
            'container_files_download.json',
            'common_dlls.json',
            'gpu_cards.json',
            'wine_debug_channels.json',
            'wine_startmenu.json',
            'redirect.tzst',
            'container_pattern_common.tzst',
            'extras.tzst',
            'imagefs_gamenative.txz',
            'imagefs_patches_gamenative.tzst',
            'wine/wine-9.2-x86.txz',
                        'container_pattern_gamenative_win32.tzst',
            'x86_64_input_dlls.tzst',
            'box86_env_vars.json',
            'box86_64/box86-0.3.9.tzst',
            'licenses/ARMv7-Audio-XRandR-Closure-Licenses.txt'
        )) {
        $paths.Add($path)
    }
    switch ([string]$Runtime.graphicsDriver) {
        'virgl' {
            if ([string]$Runtime.displayRenderer -cne 'gl' -or
                [string]$Runtime.dxwrapper -cne 'wined3d') {
                throw 'Legacy VirGL authority selection requires virgl + GL + WineD3D.'
            }
            $version = if ($Runtime.graphicsDriverVersion) { [string]$Runtime.graphicsDriverVersion } else { '23.1.9' }
            if ($version -cne '23.1.9') {
                throw "Legacy VirGL authority selection requires graphicsDriverVersion=23.1.9; received '$version'."
            }
            foreach ($path in @(
                    'graphics_driver_download.json',
                    'graphics_driver/virgl-23.1.9.tzst',
                    'graphics_driver/virgl-23.1.9-provenance.json',
                    'licenses/Mesa-23.1.9-license.rst'
                )) {
                $paths.Add($path)
            }
        }
                'system-vulkan' {
            if ([string]$Runtime.displayRenderer -cne 'vulkan' -or
                [string]$Runtime.dxwrapper -notin @('dxvk', 'vkd3d')) {
                throw 'Legacy system-vulkan authority selection requires system-vulkan + Vulkan + DXVK/VKD3D.'
            }
            $paths.Add('dxwrapper_download.json')
            foreach ($archive in @(Get-LegacyRuntimeArchivePaths -Runtime $Runtime)) {
                $paths.Add(($archive -replace '\\', '/'))
            }
        }
        default {
            throw "Legacy ARMv7 authority selection does not support graphicsDriver=$($Runtime.graphicsDriver)."
        }
    }
    if ([string]$Runtime.audioDriver -ceq 'pulseaudio') {
        $paths.Add('pulseaudio-gamenative-20260612.tzst')
    }
    if ($EnabledWindowsComponents.Count -gt 0) {
        $paths.Add('wincomponents_download.json')
        foreach ($component in $EnabledWindowsComponents) {
            $paths.Add("wincomponents/$component.tzst")
        }
    }
    return [string[]]$paths.ToArray()
}

function Get-ModernArm64WrapperAssetPath {
    param(
        [Parameter(Mandatory)][string]$GraphicsDriver,
        [switch]$WindowsPath
    )
    $assetName = switch -CaseSensitive ($GraphicsDriver) {
        'Wrapper-v2' { 'wrapper-v2.tzst'; break }
        'Wrapper-leegao' { 'wrapper-leegao.tzst'; break }
        default { throw "Modern ARM64 Wrapper authority does not support graphicsDriver=$GraphicsDriver." }
    }
    $path = "graphics_driver/$assetName"
    if ($WindowsPath) { return $path.Replace('/', '\') }
    return $path
}

function Get-ModernArm64AuthorityAssetPaths {
    param(
        [Parameter(Mandatory)][Collections.IDictionary]$Runtime,
        [AllowEmptyCollection()][string[]]$EnabledWindowsComponents = @()
    )
    $paths = [Collections.Generic.List[string]]::new()
    $isGlibc = [string]$Runtime.containerVariant -ceq 'glibc'
    foreach ($path in @(
            'container_files_download.json',
            'common_dlls.json',
            'gpu_cards.json',
            'wine_debug_channels.json',
            'wine_startmenu.json',
            'redirect.tzst',
            'container_pattern_common.tzst',
            'extras.tzst',
            $(if ($isGlibc) { 'imagefs_gamenative.txz' } else { 'imagefs_bionic.txz' }),
            'box64_env_vars.json',
            $(if ($isGlibc) {
                    "box86_64/box64-$($Runtime.box64Version).tzst"
                } else {
                    "box86_64/box64-$($Runtime.box64Version)-bionic.tzst"
                })
        )) {
        $paths.Add($path)
    }
    if (-not $isGlibc) {
        foreach ($path in @(
                'x86_64_input_dlls.tzst',
                'proton-10.0-gamelauncher-modern-x86_64_container_pattern.tzst',
                'proton-10.0-gamelauncher-modern-x86_64.txz'
            )) {
            $paths.Add($path)
        }
    } else {
        $paths.Add('container_pattern_gamenative.tzst')
    }
    if ([string]$Runtime.graphicsDriver -ceq 'virgl') {
        if (-not $isGlibc -or
            [string]$Runtime.displayRenderer -cne 'gl' -or
            [string]$Runtime.dxwrapper -notin @('wined3d', 'builtin')) {
            throw 'Modern ARM64 VirGL authority requires glibc + virgl + GL + WineD3D/builtin.'
        }
        $version = if ($Runtime.graphicsDriverVersion) { [string]$Runtime.graphicsDriverVersion } else { '23.1.9' }
        if ($version -cne '23.1.9') {
            throw "Modern ARM64 VirGL requires graphicsDriverVersion=23.1.9; received '$version'."
        }
        foreach ($path in @(
                'graphics_driver_download.json',
                'graphics_driver/virgl-23.1.9-arm64.tzst',
                'graphics_driver/virgl-23.1.9-arm64-provenance.json',
                'licenses/Mesa-23.1.9-license.rst'
            )) {
            $paths.Add($path)
        }
    } elseif ([string]$Runtime.graphicsDriver -clike 'Wrapper*') {
        if ($isGlibc) { throw 'Modern ARM64 Wrapper/Zink authority requires the bionic container.' }
        $selectedWrapperAsset = Get-ModernArm64WrapperAssetPath -GraphicsDriver ([string]$Runtime.graphicsDriver)
        foreach ($path in @(
                'graphics_driver_download.json',
                $selectedWrapperAsset,
                'graphics_driver/extra_libs.tzst',
                'graphics_driver/zink_dlls.tzst'
            )) {
            $paths.Add($path)
        }
    } else {
        throw "Modern ARM64 authority does not support graphicsDriver=$($Runtime.graphicsDriver)."
    }
    if ([string]$Runtime.dxwrapper -ceq 'dxvk') {
        $paths.Add('dxwrapper_download.json')
        $paths.Add('dxwrapper/dxvk-2.7.1.tzst')
        $paths.Add('dxwrapper/d8vk-1.0.tzst')
    }
    if ([string]$Runtime.audioDriver -ceq 'pulseaudio') {
        $paths.Add('pulseaudio-gamenative-20260612.tzst')
    }
    if ($EnabledWindowsComponents.Count -gt 0) {
        $paths.Add('wincomponents_download.json')
        foreach ($component in $EnabledWindowsComponents) {
            $paths.Add("wincomponents/$component.tzst")
        }
    }
    return [string[]]$paths.ToArray()
}

function Get-ModernX64AuthorityAssetPaths {
    param(
        [Parameter(Mandatory)][Collections.IDictionary]$Runtime,
        [AllowEmptyCollection()][string[]]$EnabledWindowsComponents = @()
    )
    $paths = [Collections.Generic.List[string]]::new()
    foreach ($path in @(
            'container_files_download.json',
            'common_dlls.json',
            'gpu_cards.json',
            'wine_debug_channels.json',
            'wine_startmenu.json',
            'redirect.tzst',
            'container_pattern_common.tzst',
            'extras.tzst',
            'imagefs_bionic.txz',
            'bionic-libs-x86_64-20261110.tzst',
            'vulkan-x86_64-20261110.tzst',
            'x86_64_input_dlls.tzst',
            "$($Runtime.wineVersion).txz"
        )) {
        $paths.Add($path)
    }
    if ([string]$Runtime.audioDriver -ceq 'pulseaudio') {
        $paths.Add('pulseaudio-gamenative-x86_64-20260827.tzst')
    }
    if ([string]$Runtime.dxwrapper -ceq 'dxvk') {
        $paths.Add('dxwrapper_download.json')
        $paths.Add('dxwrapper/dxvk-2.7.1.tzst')
        $paths.Add('dxwrapper/d8vk-1.0.tzst')
    } elseif ([string]$Runtime.dxwrapper -notin @('wined3d', 'builtin')) {
        throw "Modern x86_64 authority does not support dxwrapper=$($Runtime.dxwrapper)."
    }
    if ($EnabledWindowsComponents.Count -gt 0) {
        $paths.Add('wincomponents_download.json')
        foreach ($component in $EnabledWindowsComponents) {
            $paths.Add("wincomponents/$component.tzst")
        }
    }
    return [string[]]$paths.ToArray()
}

function Get-ModernX64NativeLibraryNames {
    return @(
        'libwinlator.so',
        'libwinlator_11.so',
        'libgpuimage.so',
        'libasurface_renderer.so',
        'libvulkan_renderer.so',
        'libvirglrenderer.so',
        'libexec-redirect.so',
        'libgamelaucher-wine-locale.so',
        'libextras.so',
        'libandroid-shmem.so',
        'libandroid-sysvshm.so',
        'libevshim.so',
        'libpatchelf.so',
        'libxconnectorpatch.so',
        'libltdl.so',
        'libpulse.so',
        'libpulseaudio.so',
        'libpulsecommon-13.0.so',
        'libpulsecore-13.0.so',
        'libsndfile.so'
    )
}

function Assert-ModernX64NativeClosure {
    param([Parameter(Mandatory)][string]$JniRoot)

    foreach ($libraryName in @(Get-ModernX64NativeLibraryNames)) {
        $libraryPath = Join-Path $JniRoot $libraryName
        if (-not (Test-Path -LiteralPath $libraryPath -PathType Leaf)) {
            throw "Modern x86_64 JNI closure is incomplete before Gradle: $libraryName"
        }
        $header = [IO.File]::ReadAllBytes($libraryPath)
        if ($header.Length -lt 20 -or $header[0] -ne 0x7f -or $header[1] -ne 0x45 -or
            $header[2] -ne 0x4c -or $header[3] -ne 0x46 -or $header[4] -ne 2 -or
            $header[5] -ne 1 -or $header[18] -ne 0x3e -or $header[19] -ne 0x00) {
            throw "Modern x86_64 JNI closure contains a non-ELF64-x86_64 library: $libraryName"
        }
    }
}

function Assert-DirectRuntimeConfiguration {
    param([Parameter(Mandatory)][Collections.IDictionary]$Runtime)
    if ($Runtime.runtimeDelivery -ne 'bundled') {
        throw 'Direct packages must bundle the complete runtime; cache/network fallback is forbidden.'
    }
    if ([string]$Runtime.audioDriver -notin @('pulseaudio', 'alsa', 'disabled')) {
        throw "Unsupported direct-package audio driver: $($Runtime.audioDriver)"
    }
    if ($Runtime.androidAbi -eq 'x86_64') {
        if ([string]$Runtime.containerVariant -cne 'bionic' -or
            [string]$Runtime.emulator -cne 'Native' -or
            [string]$Runtime.wineVersion -cne 'proton-10.0-4-x86_64-1' -or
            -not [bool]$Runtime.wow64Mode) {
            throw 'Modern x86_64 direct packages require Native + bionic + proton-10.0-4-x86_64-1 + WoW64.'
        }
        if ([string]$Runtime.graphicsDriver -cne 'System' -or
            [string]$Runtime.displayRenderer -cne 'vulkan') {
            throw 'Modern x86_64 direct packages require graphicsDriver=System and displayRenderer=vulkan.'
        }
        if ([string]$Runtime.dxwrapper -notin @('dxvk', 'wined3d', 'builtin')) {
            throw "Modern x86_64 direct packages do not support dxwrapper=$($Runtime.dxwrapper)."
        }
        $contract = [pscustomobject]@{
            Kind = 'ModernX64Native'
            ContainerPatternAsset = 'prefixPack.txz'
            InputDllAsset = 'x86_64_input_dlls.tzst'
            ProtonArchiveAsset = "$($Runtime.wineVersion).txz"
            BundleDirectoryName = 'modernx64-native'
        }
    } elseif ($Runtime.androidAbi -eq 'arm64-v8a') {
        if ($Runtime.containerVariant -notin @('bionic', 'glibc') -or -not [bool]$Runtime.wow64Mode) {
            throw 'ARM64 direct packages require bionic/glibc + WoW64.'
        }
        $isGlibc = [string]$Runtime.containerVariant -ceq 'glibc'
        $expectedWineVersion = if ($isGlibc) { 'wine-9.2-x86_64' } else { 'proton-10.0-gamelauncher-modern-x86_64' }
        if ($Runtime.emulator -eq 'Box64' -and $Runtime.wineVersion -eq $expectedWineVersion) {
            $contract = [pscustomobject]@{
                Kind = if ($isGlibc) { 'Box64X86_64Glibc' } else { 'Box64X86_64' }
                ContainerPatternAsset = if ($isGlibc) { 'container_pattern_gamenative.tzst' } else { 'proton-10.0-gamelauncher-modern-x86_64_container_pattern.tzst' }
                InputDllAsset = if ($isGlibc) { '' } else { 'x86_64_input_dlls.tzst' }
                ProtonArchiveAsset = if ($isGlibc) { '' } else { 'proton-10.0-gamelauncher-modern-x86_64.txz' }
                BundleDirectoryName = if ($isGlibc) {
                    'modernarm64-box64-x86_64-glibc'
                } else {
                    'modernarm64-box64-x86_64'
                }
            }
        } else {
            throw "ARM64 direct packages require Box64 + $expectedWineVersion for $($Runtime.containerVariant); received $($Runtime.emulator) + $($Runtime.wineVersion)."
        }
        if ([string]$Runtime.dxwrapper -eq 'dxvk') {
            if ([string]$Runtime.containerVariant -cne 'bionic' -or
                [string]$Runtime.graphicsDriver -cnotin @('Wrapper-v2', 'Wrapper-leegao') -or
                [string]$Runtime.displayRenderer -cne 'vulkan') {
                throw 'Modern ARM64 DXVK packages require bionic + Wrapper-v2/Wrapper-leegao + Vulkan compositor.'
            }
            $dxvkVersion = [regex]::Match([string]$Runtime.dxwrapperConfig, '(?:^|,)version=([^,]+)').Groups[1].Value
            if ($dxvkVersion -cne '2.7.1') {
                throw "Modern ARM64 offline authority requires DXVK 2.7.1; received '$dxvkVersion'."
            }
        } elseif ([string]$Runtime.graphicsDriver -ceq 'virgl') {
            if ([string]$Runtime.containerVariant -cne 'glibc' -or
                [string]$Runtime.displayRenderer -cne 'gl' -or
                [string]$Runtime.dxwrapper -notin @('wined3d', 'builtin')) {
                throw 'Modern ARM64 VirGL packages require glibc + virgl + GL + WineD3D/builtin.'
            }
            if ([string]$Runtime.box64Version -cne '0.3.6') {
                throw "Modern ARM64 glibc VirGL authority requires Box64 0.3.6; received '$($Runtime.box64Version)'."
            }
            $version = if ($Runtime.graphicsDriverVersion) { [string]$Runtime.graphicsDriverVersion } else { '23.1.9' }
            if ($version -cne '23.1.9') {
                throw "Modern ARM64 VirGL packages require graphicsDriverVersion=23.1.9; received '$version'."
            }
        }
    } elseif ($Runtime.androidAbi -eq 'armeabi-v7a') {
        if ($Runtime.containerVariant -ne 'glibc' -or $Runtime.wineVersion -ne 'wine-9.2-x86' -or
            $Runtime.emulator -ne 'Box86' -or [bool]$Runtime.wow64Mode) {
            throw 'ARMv7 direct packages require glibc + Wine32/Box86 with WoW64 disabled.'
        }
        if ([string]$Runtime.graphicsDriver -eq 'vortek') {
            throw 'LegacyArmv7 Vortek is unsupported because no verified armeabi-v7a Vortek JNI renderer exists; select virgl instead.'
        }
        if ([string]$Runtime.graphicsDriver -ceq 'virgl' -and
            [string]$Runtime.displayRenderer -cne 'gl') {
            throw 'LegacyArmv7 virgl requires displayRenderer=gl.'
        }
        $contract = [pscustomobject]@{
            Kind = 'Box86Wine32'
            ContainerPatternAsset = 'container_pattern_gamenative_win32.tzst'
            InputDllAsset = 'x86_64_input_dlls.tzst'
            ProtonArchiveAsset = ''
            BundleDirectoryName = 'legacyarmv7'
        }
        $null = @(Get-LegacyRuntimeArchivePaths -Runtime $Runtime)
    } else {
        throw "Unsupported direct-package Android ABI: $($Runtime.androidAbi)"
    }
    if ($Runtime.emulator -notin @('Native', 'Box64', 'Box86')) { throw "Unsupported emulator: $($Runtime.emulator)" }
    if ($Runtime.screenSize -notmatch '^[1-9][0-9]{2,4}x[1-9][0-9]{2,4}$') { throw 'Invalid runtime screenSize.' }
    if ([string]$Runtime.displayRenderer -notin @('vulkan', 'surfaceflinger', 'gl')) {
        throw "Unsupported direct-package display renderer: $($Runtime.displayRenderer)"
    }
    if ([string]$Runtime.rendererPresentMode -notin @('fifo', 'mailbox', 'immediate', 'relaxed')) {
        throw "Unsupported direct-package present mode: $($Runtime.rendererPresentMode)"
    }
    $expectedPresentMode = [string]$Runtime.rendererPresentMode
    $mesaPresentModes = [regex]::Matches(
        [string]$Runtime.envVars,
        '(?:^|\s)MESA_VK_WSI_PRESENT_MODE=([^\s]+)',
        [Text.RegularExpressions.RegexOptions]::IgnoreCase
    )
    if ($mesaPresentModes.Count -ne 1 -or
        -not $mesaPresentModes[0].Groups[1].Value.Equals($expectedPresentMode, [StringComparison]::OrdinalIgnoreCase)) {
        throw "Direct-package Mesa present mode must occur exactly once and match rendererPresentMode=$expectedPresentMode."
    }
    if ([string]$Runtime.graphicsDriver -clike 'Wrapper*') {
        $wrapperPresentModes = [regex]::Matches(
            [string]$Runtime.graphicsDriverConfig,
            '(?:^|,)presentMode=([^,]+)',
            [Text.RegularExpressions.RegexOptions]::IgnoreCase
        )
        if ($wrapperPresentModes.Count -ne 1 -or
            -not $wrapperPresentModes[0].Groups[1].Value.Equals($expectedPresentMode, [StringComparison]::OrdinalIgnoreCase)) {
            throw "Direct-package Wrapper present mode must occur exactly once and match rendererPresentMode=$expectedPresentMode."
        }
    }
    foreach ($field in @('envVars', 'dxwrapperConfig', 'execArgs')) {
        if ([string]$Runtime[$field] -match "`0") { throw "$field contains NUL." }
    }
    return $contract
}

function Assert-RuntimeMatchesFlavor {
    param(
        [Parameter(Mandatory)][Collections.IDictionary]$Runtime,
        [Parameter(Mandatory)][string]$ExpectedAndroidAbi
    )
    if ([string]$Runtime.androidAbi -ne $ExpectedAndroidAbi) {
        throw "Runtime androidAbi $($Runtime.androidAbi) does not match the selected build flavor ABI $ExpectedAndroidAbi."
    }
}

function Get-RequiredLegacyArmv7NativeLibraryNames {
    param(
        [Parameter(Mandatory)]
        [ValidateSet('vulkan', 'surfaceflinger', 'gl')]
        [string]$DisplayRenderer,
        [Parameter(Mandatory)][string]$GraphicsDriver,
        [Parameter(Mandatory)]
        [ValidateSet('pulseaudio', 'alsa', 'disabled')]
        [string]$AudioDriver
    )
    $libraries = [Collections.Generic.List[string]]::new()
    foreach ($library in @(
        'libbox86.so',
        'libXau.so',
        'libXdmcp.so',
        'libxcb.so',
        'libX11.so',
        'libXext.so',
        'libXrender.so',
        'libXrandr.so',
        'libXfixes.so',
        'libXi.so',
        'libXcursor.so',
        'libXinerama.so',
        'libXxf86vm.so',
        'libXcomposite.so',
        'libexpat.so',
        'libfreetype.so',
        'libfontconfig.so',
        'libextras.so',
        'libevshim.so',
        'libgpuimage.so',
        'libwinlator.so',
        'libvirglrenderer.so',
        'libxconnectorpatch.so'
    )) {
        $libraries.Add($library)
    }
    if ($GraphicsDriver -ceq 'virgl') {
        if ($DisplayRenderer -cne 'gl') {
            throw 'LegacyArmv7 virgl requires displayRenderer=gl.'
        }
        $libraries.Add('libGL.so')
        $libraries.Add('libglapi.so')
    } elseif ($DisplayRenderer -ceq 'vulkan') {
        $libraries.Add('libvulkan_renderer.so')
    }
    if ($AudioDriver -ceq 'alsa') {
        foreach ($library in Get-DirectApkAlsaNativeLibraryNames) {
            $libraries.Add($library)
        }
    }
    return @($libraries)
}

function Get-RequiredLegacyArmv7NativeApkEntries {
    param(
        [Parameter(Mandatory)][string]$expectedAbi,
        [Parameter(Mandatory)]
        [ValidateSet('vulkan', 'surfaceflinger', 'gl')]
        [string]$DisplayRenderer,
        [Parameter(Mandatory)][string]$GraphicsDriver,
        [Parameter(Mandatory)]
        [ValidateSet('pulseaudio', 'alsa', 'disabled')]
        [string]$AudioDriver
    )
    return @(
        Get-RequiredLegacyArmv7NativeLibraryNames -DisplayRenderer $DisplayRenderer -GraphicsDriver $GraphicsDriver -AudioDriver $AudioDriver |
            ForEach-Object { "lib/$expectedAbi/$_" }
    )
}

function Get-DirectApkPulseAudioNativeLibraryNames {
    return @(
        'libpulse.so',
        'libpulseaudio.so',
        'libpulsecommon-13.0.so',
        'libpulsecore-13.0.so'
    )
}

function Get-DirectApkAlsaNativeLibraryNames {
    return @(
        'libandroid-shmem.so',
        'libandroid-sysv-semaphore.so',
        'libasound.so',
        'libasound_module_pcm_android_aserver.so'
    )
}

function Get-DirectApkExcludedNativeLibraryNames {
    param(
        [Parameter(Mandatory)][Collections.IDictionary]$Runtime,
        [Parameter(Mandatory)][bool]$IsArm64,
        [Parameter(Mandatory)][bool]$IsModernX64
    )

    $excluded = [Collections.Generic.HashSet[string]]::new([StringComparer]::Ordinal)
    if (-not $IsArm64 -and -not $IsModernX64) {
        if ([string]$Runtime.graphicsDriver -ceq 'virgl') {
            $null = $excluded.Add('libvulkan_renderer.so')
        } elseif ([string]$Runtime.graphicsDriver -ceq 'system-vulkan') {
            $null = $excluded.Add('libGL.so')
            $null = $excluded.Add('libglapi.so')
        }
    }
    if ([string]$Runtime.audioDriver -cne 'pulseaudio') {
        foreach ($library in Get-DirectApkPulseAudioNativeLibraryNames) {
            $null = $excluded.Add($library)
        }
    }
    if (-not $IsArm64 -and -not $IsModernX64 -and [string]$Runtime.audioDriver -cne 'alsa') {
        foreach ($library in Get-DirectApkAlsaNativeLibraryNames) {
            $null = $excluded.Add($library)
        }
    }
    return @($excluded | Sort-Object)
}

function Get-DirectApkLlvmReadElfPath {
    param([Parameter(Mandatory)][string]$GameNativeRoot)

    $localProperties = Join-Path $GameNativeRoot 'local.properties'
    $sdkRootLine = Get-Content -LiteralPath $localProperties -ErrorAction Stop |
        Where-Object { $_ -match '^sdk\.dir=' } |
        Select-Object -First 1
    if (-not $sdkRootLine) { throw 'sdk.dir is missing from local.properties.' }
    $sdkRoot = (($sdkRootLine -replace '^sdk\.dir=', '') -replace '\\:', ':' -replace '\\\\', '\')
    $ndkRoot = Join-Path $sdkRoot 'ndk'
    $readElf = Get-ChildItem -LiteralPath $ndkRoot -Directory -ErrorAction Stop |
        Sort-Object { try { [Version]$_.Name } catch { [Version]'0.0' } } -Descending |
        ForEach-Object { Join-Path $_.FullName 'toolchains\llvm\prebuilt\windows-x86_64\bin\llvm-readelf.exe' } |
        Where-Object { Test-Path -LiteralPath $_ -PathType Leaf } |
        Select-Object -First 1
    if (-not $readElf) { throw "llvm-readelf is required for direct APK JNI dependency validation: $ndkRoot" }
    return [IO.Path]::GetFullPath($readElf)
}

function Assert-DirectApkExcludedNativeDependencyClosure {
    param(
        [Parameter(Mandatory)][string[]]$JniRoots,
        [Parameter(Mandatory)][string[]]$ExcludedLibraryNames,
        [Parameter(Mandatory)][string]$ReadElfPath
    )

    if (-not (Test-Path -LiteralPath $ReadElfPath -PathType Leaf)) {
        throw "llvm-readelf is required for direct APK JNI dependency validation: $ReadElfPath"
    }
    $excluded = [Collections.Generic.HashSet[string]]::new(
        [string[]]$ExcludedLibraryNames,
        [StringComparer]::Ordinal
    )
    $libraries = @(
        $JniRoots |
            Where-Object { Test-Path -LiteralPath $_ -PathType Container } |
            ForEach-Object { Get-ChildItem -LiteralPath $_ -File -Filter '*.so' } |
            Where-Object { -not $excluded.Contains($_.Name) } |
            Sort-Object FullName -Unique
    )
    if ($libraries.Count -eq 0) {
        throw 'Direct APK JNI dependency validation found no retained native libraries.'
    }
    $evidence = foreach ($library in $libraries) {
        $dynamicResult = Invoke-CapturedAndroidTool -FilePath $ReadElfPath -Arguments @('--dynamic', '--wide', $library.FullName)
        if ($dynamicResult.ExitCode -ne 0) {
            throw "llvm-readelf dynamic inspection failed for retained JNI library: $($library.FullName)"
        }
        $dynamicOutput = @($dynamicResult.Lines)
        $needed = @(
            [regex]::Matches(($dynamicOutput -join "`n"), 'Shared library: \[(?<name>[^\]]+)\]') |
                ForEach-Object { $_.Groups['name'].Value }
        )
        $forbiddenDependencies = @($needed | Where-Object { $excluded.Contains($_) })
        if ($forbiddenDependencies.Count -gt 0) {
            throw "Retained direct APK JNI library $($library.Name) depends on excluded native libraries: $($forbiddenDependencies -join ', ')"
        }
        [ordered]@{
            library = $library.Name
            sha256 = (Get-FileHash -LiteralPath $library.FullName -Algorithm SHA256).Hash
            dtNeeded = @($needed)
        }
    }
    return @($evidence)
}

function Get-EnabledWindowsComponentNames {
    param([AllowEmptyString()][string]$Configuration)

    $knownNames = [Collections.Generic.HashSet[string]]::new(
        [string[]]@(
            'direct3d', 'directsound', 'directinput8', 'directinput', 'directmusic',
            'directshow', 'directplay', 'xaudio', 'vcrun2010', 'wmdecoder', 'opengl'
        ),
        [StringComparer]::Ordinal
    )
    $archiveBackedNames = [Collections.Generic.HashSet[string]]::new(
        [string[]]@(
            'direct3d', 'directsound', 'directmusic', 'directshow', 'directplay',
            'xaudio', 'vcrun2010', 'wmdecoder', 'opengl'
        ),
        [StringComparer]::Ordinal
    )
    $seen = [Collections.Generic.HashSet[string]]::new([StringComparer]::Ordinal)
    $enabled = [Collections.Generic.List[string]]::new()
    if ([string]::IsNullOrWhiteSpace($Configuration)) { return [string[]]@() }

    foreach ($rawToken in $Configuration.Split(',')) {
        $token = $rawToken.Trim()
        if ([string]::IsNullOrWhiteSpace($token)) { throw 'wincomponents contains an empty token.' }
        $pair = $token -split '=', 2
        if ($pair.Count -ne 2) { throw "Invalid wincomponents token: $token" }
        $name = $pair[0].Trim()
        $state = $pair[1].Trim()
        if (-not $knownNames.Contains($name)) { throw "Unknown WinComponent: $name" }
        if ($state -notin @('0', '1')) { throw "WinComponent $name must be 0 or 1." }
        if (-not $seen.Add($name)) { throw "Duplicate WinComponent: $name" }
        if ($state -eq '1') {
            if (-not $archiveBackedNames.Contains($name)) {
                throw "WinComponent $name has no archive-backed native payload and cannot be enabled in a direct package."
            }
            $enabled.Add($name)
        }
    }
    return [string[]]$enabled.ToArray()
}

function Resolve-LauncherOwnedApplicationId {
    param(
        [string]$RequestedApplicationId,
        [Parameter(Mandatory)][string]$ArtifactSlug,
        [Parameter(Mandatory)][string]$ShortHash
    )
    if ([string]::IsNullOrWhiteSpace($RequestedApplicationId)) {
        $prefix = 'app.gamelauncher.game'
        $hashSegment = "h$ShortHash"
        $readable = $ArtifactSlug -replace ('-{0}$' -f [regex]::Escape($ShortHash)), ''
        $readable = ($readable -replace '[^a-z0-9]+', '').Trim()
        if ([string]::IsNullOrWhiteSpace($readable)) { $readable = 'game' }
        if ($readable[0] -match '[0-9]') { $readable = "g$readable" }
        $readableBudget = 60 - [Text.Encoding]::UTF8.GetByteCount($prefix) -
            [Text.Encoding]::UTF8.GetByteCount($hashSegment) - 2
        if ($readable.Length -gt $readableBudget) {
            $readable = $readable.Substring(0, $readableBudget)
        }
        $resolved = "$prefix.$readable.$hashSegment"
    } else {
        $resolved = $RequestedApplicationId.Trim()
    }
    if ($resolved.Length -ge 128 -or $resolved -notmatch '^[A-Za-z][A-Za-z0-9_]*(\.[A-Za-z][A-Za-z0-9_]*)+$') {
        throw "Invalid Android application id: $resolved"
    }
    if ([Text.Encoding]::UTF8.GetByteCount($resolved) -gt 60) {
        throw 'Direct game application id exceeds the 60-byte AF_UNIX socket budget.'
    }
    return $resolved
}

function Get-EffectiveDirectMinSdk {
    param(
        [Parameter(Mandatory)][ValidateSet('ModernArm64', 'ModernX64', 'LegacyArmv7')][string]$Flavor,
        [Parameter(Mandatory)][ValidateRange(21, 36)][int]$RequestedMinSdk,
        [ValidateSet('Auto', 'Legacy', 'Modern')][string]$AndroidApiMode = 'Auto'
    )
    $usesModernAndroidApi = $AndroidApiMode -eq 'Modern' -or
        ($AndroidApiMode -eq 'Auto' -and $Flavor -in @('ModernArm64', 'ModernX64'))
    if ($usesModernAndroidApi) {
        return [Math]::Max(29, $RequestedMinSdk)
    }
    return $RequestedMinSdk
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

function Publish-ValidatedArtifactSet {
    param(
        [Parameter(Mandatory)][object[]]$Artifacts,
        [Parameter(Mandatory)][string]$TransactionDirectory
    )
    if ($Artifacts.Count -eq 0) { throw 'At least one validated artifact is required for publication.' }
    $transactionRoot = (Resolve-Path -LiteralPath $TransactionDirectory -ErrorAction Stop).Path
    $transactionPrefix = $transactionRoot.TrimEnd('\', '/') + [IO.Path]::DirectorySeparatorChar
    $seenTargets = [Collections.Generic.HashSet[string]]::new([StringComparer]::OrdinalIgnoreCase)
    $records = [Collections.Generic.List[object]]::new()
    $index = 0
    foreach ($artifact in $Artifacts) {
        $candidate = [IO.Path]::GetFullPath([string]$artifact.CandidatePath)
        $target = [IO.Path]::GetFullPath([string]$artifact.TargetPath)
        if (-not $candidate.StartsWith($transactionPrefix, [StringComparison]::OrdinalIgnoreCase)) {
            throw "Publication candidate is outside the private transaction directory: $candidate"
        }
        if (-not (Test-Path -LiteralPath $candidate -PathType Leaf)) {
            throw "Validated publication candidate is missing: $candidate"
        }
        if (-not $seenTargets.Add($target)) { throw "Duplicate publication target: $target" }
        $targetParent = Split-Path -Parent $target
        if (-not (Test-Path -LiteralPath $targetParent -PathType Container)) {
            throw "Publication target directory is missing: $targetParent"
        }
        if ([IO.Path]::GetPathRoot($candidate) -ne [IO.Path]::GetPathRoot($target)) {
            throw 'Validated artifacts must be published on the same volume as their targets.'
        }
        if (Test-Path -LiteralPath $target -PathType Container) {
            throw "Publication target is a directory: $target"
        }
        $records.Add([pscustomobject]@{
            CandidatePath = $candidate
            TargetPath = $target
            BackupPath = Join-Path $transactionRoot ("rollback-{0:D2}.bak" -f $index)
            DiscardPath = Join-Path $transactionRoot ("discard-{0:D2}.bak" -f $index)
            HadOriginal = Test-Path -LiteralPath $target -PathType Leaf
        })
        $index++
    }

    try {
        foreach ($record in $records) {
            if ($record.HadOriginal) {
                [IO.File]::Replace($record.CandidatePath, $record.TargetPath, $record.BackupPath, $true)
            } else {
                [IO.File]::Move($record.CandidatePath, $record.TargetPath)
            }
            if (-not (Test-Path -LiteralPath $record.TargetPath -PathType Leaf)) {
                throw "Published artifact is missing after atomic replacement: $($record.TargetPath)"
            }
        }
    } catch {
        $publicationError = $_
        $rollbackErrors = [Collections.Generic.List[string]]::new()
        for ($i = $records.Count - 1; $i -ge 0; $i--) {
            $record = $records[$i]
            try {
                if (Test-Path -LiteralPath $record.BackupPath -PathType Leaf) {
                    if (Test-Path -LiteralPath $record.TargetPath -PathType Leaf) {
                        try {
                            [IO.File]::Replace($record.BackupPath, $record.TargetPath, $record.DiscardPath, $true)
                            Remove-Item -LiteralPath $record.DiscardPath -Force -ErrorAction SilentlyContinue
                        } catch {
                            Remove-Item -LiteralPath $record.TargetPath -Force -ErrorAction Stop
                            [IO.File]::Move($record.BackupPath, $record.TargetPath)
                        }
                    } else {
                        [IO.File]::Move($record.BackupPath, $record.TargetPath)
                    }
                } elseif (-not $record.HadOriginal -and
                    -not (Test-Path -LiteralPath $record.CandidatePath -PathType Leaf) -and
                    (Test-Path -LiteralPath $record.TargetPath -PathType Leaf)) {
                    Remove-Item -LiteralPath $record.TargetPath -Force
                }
            } catch {
                $rollbackErrors.Add("$($record.TargetPath): $($_.Exception.Message)")
            }
        }
        if ($rollbackErrors.Count -gt 0) {
            throw "Validated artifact publication failed and rollback was incomplete: $($publicationError.Exception.Message); $($rollbackErrors -join '; ')"
        }
        throw $publicationError
    }

    foreach ($record in $records) {
        if (Test-Path -LiteralPath $record.BackupPath -PathType Leaf) {
            Remove-Item -LiteralPath $record.BackupPath -Force -ErrorAction SilentlyContinue
        }
        if (Test-Path -LiteralPath $record.DiscardPath -PathType Leaf) {
            Remove-Item -LiteralPath $record.DiscardPath -Force -ErrorAction SilentlyContinue
        }
    }
}

$sourceRoot = (Resolve-Path -LiteralPath $GameDirectory).Path.TrimEnd('\', '/')
if (-not (Test-Path -LiteralPath $sourceRoot -PathType Container)) { throw "Game directory not found: $GameDirectory" }
$requestedStartRelative = Get-NormalizedRelativePath -Value $StartFile
$actualStartPath = Resolve-ActualCasePath -Root $sourceRoot -RelativePath $requestedStartRelative
$startRelative = $actualStartPath.RelativePath
$startPath = $actualStartPath.FullPath
$rootPrefix = $sourceRoot + [IO.Path]::DirectorySeparatorChar
if (-not $startPath.StartsWith($rootPrefix, [StringComparison]::OrdinalIgnoreCase)) { throw 'StartFile escapes GameDirectory.' }
if (-not (Test-Path -LiteralPath $startPath -PathType Leaf)) { throw "Start EXE not found: $startPath" }
if (-not $startRelative.EndsWith('.exe', [StringComparison]::OrdinalIgnoreCase) -or -not (Test-PortableExecutable $startPath)) {
    throw "StartFile is not a real Windows PE executable: $startRelative"
}
if (Test-IgnoredGamePath $startRelative) { throw 'StartFile is excluded by the safe staging rules.' }
$excludedGamePaths = Get-ExcludedGamePaths -Values $ExcludeGameRelativePath -StartFile $startRelative
$gameClosure = Read-WindowsGameClosureManifest `
    -ManifestPath $GameClosureManifestJson `
    -SourceRoot $sourceRoot `
    -StartRelative $startRelative
$duplicateResources = Read-DuplicateResourceManifest `
    -ManifestPath $DuplicateResourceManifest `
    -SourceRoot $sourceRoot `
    -Closure $gameClosure `
    -TemplateMode:$TemplateMode
if ($null -ne $duplicateResources) {
    foreach ($duplicatePath in $duplicateResources.OriginalPaths) {
        if ($excludedGamePaths.Contains([string]$duplicatePath)) {
            throw "An excluded game path belongs to a duplicate-resource group: $duplicatePath"
        }
    }
}

if ([string]::IsNullOrWhiteSpace($GameName)) { $GameName = [IO.Path]::GetFileNameWithoutExtension($startPath) }
if ($GameName.Length -notin 1..128 -or @($GameName.ToCharArray() | Where-Object { [char]::IsControl($_) }).Count -gt 0) {
    throw 'GameName must contain 1..128 non-control characters.'
}
$nameHashBytes = [Security.Cryptography.SHA256]::HashData([Text.Encoding]::UTF8.GetBytes("$GameName|$startRelative"))
$shortHash = -join ($nameHashBytes[0..3] | ForEach-Object { $_.ToString('x2') })
$artifactSlug = (($GameName.ToLowerInvariant() -replace '[^a-z0-9]+', '-') -replace '^-|-$', '')
if ([string]::IsNullOrWhiteSpace($artifactSlug)) { $artifactSlug = 'game' }
$artifactSlug = ($artifactSlug.Substring(0, [Math]::Min(40, $artifactSlug.Length))).Trim('-') + "-$shortHash"
$ApplicationId = Resolve-LauncherOwnedApplicationId `
    -RequestedApplicationId $ApplicationId `
    -ArtifactSlug $artifactSlug `
    -ShortHash $shortHash

$isArm64 = $Flavor -eq 'ModernArm64'
$isModernX64 = $Flavor -eq 'ModernX64'
$abi = if ($isArm64) { 'arm64-v8a' } elseif ($isModernX64) { 'x86_64' } else { 'armeabi-v7a' }
if (-not $isArm64 -and -not $isModernX64 -and $AndroidApiMode -eq 'Modern') {
    throw 'LegacyArmv7 cannot use the Modern Android API flavor.'
}
if ($isModernX64 -and $AndroidApiMode -eq 'Legacy') {
    throw 'ModernX64 cannot use the Legacy Android API flavor.'
}
$gradleFlavor = if ($AndroidApiMode -eq 'Auto') {
    if ($isArm64) { 'Modern' } elseif ($isModernX64) { 'ModernX64' } else { 'Legacy' }
} elseif ($isModernX64) {
    'ModernX64'
} else {
    $AndroidApiMode
}
if ($MinSdk -eq 0) {
    $MinSdk = if ($isArm64 -or $isModernX64) {
        if ($gradleFlavor -in @('Modern', 'ModernX64')) { 29 } else { 26 }
    } else {
        31
    }
}
if ($TargetSdk -eq 0) {
    $TargetSdk = if ($isArm64 -or $isModernX64) {
        if ($gradleFlavor -in @('Modern', 'ModernX64')) { 35 } else { 28 }
    } else {
        31
    }
}
if ($TargetSdk -lt $MinSdk) { throw 'TargetSdk cannot be lower than MinSdk.' }
$requestedMinSdk = $MinSdk
$expectedEffectiveMinSdk = Get-EffectiveDirectMinSdk `
    -Flavor $Flavor `
    -RequestedMinSdk $requestedMinSdk `
    -AndroidApiMode $AndroidApiMode
if ($TargetSdk -lt $expectedEffectiveMinSdk) { throw 'TargetSdk cannot be lower than the selected flavor effective MinSdk.' }
$effectiveDisplayRenderer = if (-not [string]::IsNullOrWhiteSpace($DisplayRenderer)) {
    $DisplayRenderer
} elseif ($isArm64) {
    'vulkan'
} elseif ($isModernX64) {
    'vulkan'
} else {
    'gl'
}
$effectiveGraphicsDriver = if ($GraphicsDriver) {
    $GraphicsDriver
} elseif ($isArm64) {
    'Wrapper-v2'
} elseif ($isModernX64) {
    'System'
} else {
    'virgl'
}

$effectiveEnvironmentVariables = if ($EnvironmentVariables) {
    $EnvironmentVariables.Trim()
} elseif ($isModernX64) {
    "WINEESYNC=1 MESA_VK_WSI_DEBUG=sw,noshm PULSE_LATENCY_MSEC=144 MESA_VK_WSI_PRESENT_MODE=$PresentMode"
} else {
    'WRAPPER_MAX_IMAGE_COUNT=0 ZINK_DESCRIPTORS=lazy ZINK_DEBUG=compact,deck_emu MESA_SHADER_CACHE_DISABLE=false MESA_SHADER_CACHE_MAX_SIZE=512MB mesa_glthread=true WINEESYNC=1 TU_DEBUG=noconform VKD3D_SHADER_MODEL=6_0 PULSE_LATENCY_MSEC=144'
}
if ($isArm64) {
    . "$workspaceRoot/command/longterm/Resolve-Box64GameEnvironment.ps1"
    $effectiveEnvironmentVariables = Resolve-Box64GameEnvironment $startPath $effectiveEnvironmentVariables $effectiveGraphicsDriver
}
$requestedMesaModes = [regex]::Matches(
    $effectiveEnvironmentVariables,
    '(?:^|\s)MESA_VK_WSI_PRESENT_MODE=([^\s]+)',
    [Text.RegularExpressions.RegexOptions]::IgnoreCase
)
if ($requestedMesaModes.Count -gt 1 -or
    ($requestedMesaModes.Count -eq 1 -and
        -not $requestedMesaModes[0].Groups[1].Value.Equals($PresentMode, [StringComparison]::OrdinalIgnoreCase))) {
    throw "EnvironmentVariables present mode conflicts with -PresentMode $PresentMode."
}
if ($requestedMesaModes.Count -eq 0) {
    $effectiveEnvironmentVariables = "$effectiveEnvironmentVariables MESA_VK_WSI_PRESENT_MODE=$PresentMode".Trim()
}

$effectiveGraphicsDriverConfig = if ($GraphicsDriverConfig) {
    $GraphicsDriverConfig.Trim().Trim(',')
} else {
    'vulkanVersion=1.3,version=System,blacklistedExtensions=,maxDeviceMemory=0,syncFrame=0,disablePresentWait=0,resourceType=auto,bcnEmulation=auto,bcnEmulationType=compute,bcnEmulationCache=0,gpuName=Device'
}
$requestedWrapperModes = [regex]::Matches(
    $effectiveGraphicsDriverConfig,
    '(?:^|,)presentMode=([^,]+)',
    [Text.RegularExpressions.RegexOptions]::IgnoreCase
)
if ($requestedWrapperModes.Count -gt 1 -or
    ($requestedWrapperModes.Count -eq 1 -and
        -not $requestedWrapperModes[0].Groups[1].Value.Equals($PresentMode, [StringComparison]::OrdinalIgnoreCase))) {
    throw "GraphicsDriverConfig present mode conflicts with -PresentMode $PresentMode."
}
if ($requestedWrapperModes.Count -eq 0) {
    $effectiveGraphicsDriverConfig = "$effectiveGraphicsDriverConfig,presentMode=$PresentMode"
}

$runtime = [ordered]@{
    androidAbi = $abi
    containerVariant = if ($ContainerVariant) { $ContainerVariant } elseif ($isArm64 -or $isModernX64) { 'bionic' } else { 'glibc' }
    wineVersion = if ($WineVersion) {
        $WineVersion
    } elseif ($isArm64 -and $ContainerVariant -eq 'glibc') {
        'wine-9.2-x86_64'
    } elseif ($isModernX64) {
        'proton-10.0-4-x86_64-1'
    } elseif ($isArm64) {
        'proton-10.0-gamelauncher-modern-x86_64'
    } else {
        'wine-9.2-x86'
    }
    emulator = if ($Emulator) { $Emulator } elseif ($isModernX64) { 'Native' } elseif ($isArm64) { 'Box64' } else { 'Box86' }
    runtimeDelivery = $RuntimeDelivery
    screenSize = $ScreenSize
    envVars = $effectiveEnvironmentVariables
    graphicsDriver = $effectiveGraphicsDriver
    graphicsDriverVersion = $GraphicsDriverVersion
    graphicsDriverConfig = $effectiveGraphicsDriverConfig
    rendererPresentMode = $PresentMode
    displayRenderer = $effectiveDisplayRenderer
    dxwrapper = if ($DxWrapper) { $DxWrapper } elseif ($isArm64) { 'dxvk' } else { 'wined3d' }
    dxwrapperConfig = if ($DxWrapperConfig) { $DxWrapperConfig } else { 'version=2.7.1,framerate=0,maxDeviceMemory=0,async=1,asyncCache=0,vkd3dVersion=3.0b,vkd3dLevel=12_1,ddrawrapper=none,csmt=3,gpuName=NVIDIA GeForce GTX 480,videoMemorySize=2048,strict_shader_math=1,OffscreenRenderingMode=fbo,renderer=gl' }
    audioDriver = $AudioDriver
    wincomponents = if ($WindowsComponents) { $WindowsComponents } else { 'direct3d=0,directsound=0,directinput8=0,directinput=0,directmusic=0,directshow=0,directplay=0,vcrun2010=0,wmdecoder=0,opengl=0' }
    execArgs = $ExecutableArguments
    showFps = if ($null -eq $ShowFps) { $false } else { [bool]$ShowFps }
    wow64Mode = if ($null -eq $Wow64Mode) { $isArm64 -or $isModernX64 } else { [bool]$Wow64Mode }
    touchscreenMode = if ($null -eq $TouchscreenMode) { $true } else { [bool]$TouchscreenMode }
    enableXInput = if ($null -eq $EnableXInput) { $true } else { [bool]$EnableXInput }
    enableDInput = if ($null -eq $EnableDInput) { $true } else { [bool]$EnableDInput }
    box86Version = '0.3.9'
    box64Version = if ($isArm64 -and $ContainerVariant -eq 'glibc') { '0.3.6' } else { '0.4.3' }
    videoMemorySize = $VideoMemoryMiB.ToString([Globalization.CultureInfo]::InvariantCulture)
    language = $Language
    nativeClosureSchema = if ($isModernX64) { 'gamelaucher.modern-x64-native-closure/v1' } elseif ($isArm64) { 'not-applicable' } else { 'gamelaucher.legacy-armv7-native-closure/v1' }
    nativeClosureLibraries = if ($isModernX64) { @(Get-ModernX64NativeLibraryNames) } elseif ($isArm64) { @() } else {
        @(Get-RequiredLegacyArmv7NativeLibraryNames `
            -DisplayRenderer ([string]$effectiveDisplayRenderer) `
            -GraphicsDriver ([string]$effectiveGraphicsDriver) `
            -AudioDriver ([string]$AudioDriver))
    }
}
$allowedRuntimeKeys = [Collections.Generic.HashSet[string]]::new([string[]]$runtime.Keys, [StringComparer]::Ordinal)
foreach ($entry in (Get-RuntimeOverrides -Value $RuntimeSettingsJson).GetEnumerator()) {
    if (-not $allowedRuntimeKeys.Contains([string]$entry.Key)) { throw "Unknown runtime setting: $($entry.Key)" }
    $runtime[$entry.Key] = $entry.Value
}
if ($isModernX64 -and [string]$runtime.dxwrapper -eq 'builtin') { $runtime.dxwrapper = 'wined3d' }
if (-not $isArm64 -and -not $isModernX64) {
    $runtime.nativeClosureLibraries = @(
        Get-RequiredLegacyArmv7NativeLibraryNames `
            -DisplayRenderer ([string]$runtime.displayRenderer) `
            -GraphicsDriver ([string]$runtime.graphicsDriver) `
            -AudioDriver ([string]$runtime.audioDriver)
    )
}
Assert-RuntimeMatchesFlavor -Runtime $runtime -ExpectedAndroidAbi $abi
$runtimeContract = Assert-DirectRuntimeConfiguration -Runtime $runtime
$glibcBox64Authority = $null
if ($isArm64 -and $runtimeContract.Kind -eq 'Box64X86_64Glibc') {
    if (-not (Test-Path -LiteralPath $GlibcBox64Executable -PathType Leaf)) { throw "glibc Box64 PIE build input is unavailable: $GlibcBox64Executable" }
    $glibcBox64Authority = Get-GlibcBox64Authority -Box64Executable $GlibcBox64Executable
    $null = ConvertTo-GlibcBox64ForApplication -Bytes ([IO.File]::ReadAllBytes($GlibcBox64Executable)) -ApplicationId $ApplicationId
}
$enabledWindowsComponents = @(Get-EnabledWindowsComponentNames -Configuration ([string]$runtime.wincomponents))
if ($RuntimeProfile -eq 'DdlcSlim') {
    if ($BuildType -ne 'Release') {
        throw 'DdlcSlim requires a release build with R8 and resource shrinking enabled.'
    }
    if (-not $isArm64 -or [string]$runtime.runtimeDelivery -ne 'bundled' -or
        [string]$runtime.emulator -ne 'Box64' -or
        [string]$runtime.wineVersion -ne 'proton-10.0-gamelauncher-modern-x86_64') {
        throw 'DdlcSlim requires the bundled ModernArm64 Box64 GameLauncher Proton runtime.'
    }
    if ([string]$runtime.dxwrapper -notin @('builtin', 'wined3d')) {
        throw 'DdlcSlim is an OpenGL-focused DDLC closure and must use builtin/wined3d instead of DXVK.'
    }
    if ($enabledWindowsComponents.Count -ne 0) {
        throw 'DdlcSlim does not accept optional WinComponent payloads.'
    }
}
    $launcherPackageMetadata = Get-LauncherPackageMetadata -Value $LauncherPackageMetadataJson
    Assert-LauncherPackageMetadataMatchesRuntime -Metadata $launcherPackageMetadata -Runtime $runtime
if ([string]$runtime.runtimeDelivery -eq 'bundled' -and [string]::IsNullOrWhiteSpace($BundledRuntimeDirectory)) {
    $bundleName = [string]$runtimeContract.BundleDirectoryName
    $BundledRuntimeDirectory = Join-Path $workspaceRoot "release\gamenative_runtime\offline-bundles\$bundleName"
}
if ([string]$runtime.runtimeDelivery -eq 'bundled' -and -not (Test-Path -LiteralPath $BundledRuntimeDirectory -PathType Container)) {
    throw "Bundled direct runtime directory is missing: $BundledRuntimeDirectory"
}
$releaseSigningConfiguration = if ($BuildType -eq 'Release') {
    Get-DirectReleaseSigningConfiguration
} else {
    $null
}

if ([string]::IsNullOrWhiteSpace($OutputDirectory)) {
    $OutputDirectory = Join-Path $workspaceRoot "release\gamenative_direct\$artifactSlug\$($Flavor.ToLowerInvariant())"
}
New-Item -ItemType Directory -Force -Path $OutputDirectory | Out-Null
$OutputDirectory = (Resolve-Path -LiteralPath $OutputDirectory).Path

$androidBuildRoot = Get-DirectAndroidBuildRoot -RequestedRoot ([string]$env:GAMELAUCHER_ANDROID_BUILD_ROOT)
$packageBuildRoot = Join-Path $androidBuildRoot "direct-game-packages\$artifactSlug-$($Flavor.ToLowerInvariant())"
$gradleBuildRoot = Join-Path $packageBuildRoot 'gradle'
$gradleProjectCacheRoot = Join-Path $packageBuildRoot 'project-cache'
$gradleLayoutInitScript = New-DirectGradleBuildLayoutInitScript -Path (Join-Path $gradleBuildRoot 'launcher-owned-build-layout.init.gradle')
$stagingRoot = Join-Path $packageBuildRoot "staging-$([guid]::NewGuid().ToString('N'))"
$gameAssetsRoot = Join-Path $stagingRoot 'game-assets'
$deferredStage = Join-Path $stagingRoot 'deferred-game-assets'
$gameStage = if ($StreamGamePayload) { $deferredStage } else { Join-Path $gameAssetsRoot 'gamelaucher_packed_game\game' }
if ($StreamGamePayload) { Write-Host 'game_payload_staging=streamed' }
$runtimeStage = Join-Path $stagingRoot 'runtime-assets'
$defaultAssetsStage = Join-Path $stagingRoot 'default-assets'
$iconStage = Join-Path $stagingRoot 'icon-res'
New-Item -ItemType Directory -Force -Path $gameStage, $runtimeStage, $defaultAssetsStage, $iconStage | Out-Null
$extraJniStage = ''
if ($isModernX64) {
    if ([string]::IsNullOrWhiteSpace($X64ProjectJniDirectory)) {
        throw 'ModernX64 requires -X64ProjectJniDirectory containing project-built JNI libraries.'
    }
    $projectJniRoot = (Resolve-Path -LiteralPath $X64ProjectJniDirectory).Path
    $extraJniStage = Join-Path $stagingRoot 'extra-jni'
    $extraX64JniStage = Join-Path $extraJniStage 'x86_64'
    foreach ($library in @(Get-ModernX64NativeLibraryNames)) {
        $root = if ($library -in @('libwinlator.so', 'libvulkan_renderer.so', 'libgpuimage.so', 'libasurface_renderer.so', 'libxconnectorpatch.so', 'libvirglrenderer.so')) { $projectJniRoot } else { Join-Path $gameNativeRoot 'app/src/modernX64/jniLibs/x86_64' }
        Add-FileByLinkOrCopy -Source (Join-Path $root $library) -Destination (Join-Path $extraX64JniStage $library)
    }
    Assert-ModernX64NativeClosure -JniRoot $extraX64JniStage
} elseif ($isArm64 -and $gradleFlavor -eq 'Legacy') {
    $extraJniStage = Join-Path $stagingRoot 'extra-jni'
    $extraArm64JniStage = Join-Path $extraJniStage 'arm64-v8a'
    $legacyArm64JniRoot = Join-Path $gameNativeRoot 'app\src\legacy\jniLibs\arm64-v8a'
    $modernArm64JniRoot = Join-Path $gameNativeRoot 'app\src\modern\jniLibs\arm64-v8a'
    foreach ($jniRoot in @($legacyArm64JniRoot, $modernArm64JniRoot)) {
        if (-not (Test-Path -LiteralPath $jniRoot -PathType Container)) {
            throw "ARM64 JNI source directory is missing: $jniRoot"
        }
        foreach ($library in @(Get-ChildItem -LiteralPath $jniRoot -Filter '*.so' -File | Sort-Object Name)) {
            if ($library.Name -ceq 'libgamenative_glibc_loader.so' -and
                [string]$runtime.containerVariant -cne 'glibc') {
                continue
            }
            Add-FileByLinkOrCopy `
                -Source $library.FullName `
                -Destination (Join-Path $extraArm64JniStage $library.Name) `
                -Replace
        }
    }
    foreach ($requiredLibraryName in @('libvulkan_renderer.so', 'libwinlator.so')) {
        $requiredLibrary = Join-Path $extraArm64JniStage $requiredLibraryName
        if (-not (Test-Path -LiteralPath $requiredLibrary -PathType Leaf)) {
            throw "Current ARM64 JNI overlay is incomplete: $requiredLibrary"
        }
    }
    if ([string]$runtime.containerVariant -ceq 'glibc' -and
        -not (Test-Path -LiteralPath (Join-Path $extraArm64JniStage 'libgamenative_glibc_loader.so') -PathType Leaf)) {
        throw 'Current ARM64 glibc loader is missing from the staged JNI closure.'
    }
}
$buildStarted = Get-Date
$publicationRoot = ''
$publicationCommitted = $false

try {
    $reparse = Get-ChildItem -LiteralPath $sourceRoot -Force -Recurse | Where-Object {
        ($_.Attributes -band [IO.FileAttributes]::ReparsePoint) -ne 0
    } | Select-Object -First 1
    if ($reparse) { throw "Game directory contains a reparse point: $($reparse.FullName)" }

    $seenPaths = [Collections.Generic.HashSet[string]]::new([StringComparer]::OrdinalIgnoreCase)
    $sourceFileCount = 0
    [long]$sourceGameBytes = 0
    $packedSourceFileCount = 0
    [long]$prunedGameBytes = 0
    $prunedGameEntries = [Collections.Generic.List[object]]::new()
    foreach ($file in Get-ChildItem -LiteralPath $sourceRoot -Force -Recurse -File) {
        $relative = Get-RelativePath -Root $sourceRoot -Path $file.FullName
        if (Test-IgnoredGamePath $relative) { continue }
        $relative = Get-NormalizedRelativePath $relative
        if ($excludedGamePaths.Contains($relative)) { continue }
        if (-not $seenPaths.Add($relative)) { throw "Case-insensitive path collision: $relative" }
        $sourceFileCount++
        $sourceGameBytes += [long]$file.Length
        $selected = -not $TemplateMode -and (Test-GamePathInClosure -RelativePath $relative -Closure $gameClosure)
        if ($selected) {
            if ($null -eq $duplicateResources -or -not $duplicateResources.AliasByPath.ContainsKey($relative)) {
                Add-FileByLinkOrCopy -Source $file.FullName -Destination (Join-Path $gameStage $relative)
                $packedSourceFileCount++
            }
        } else {
            $prunedGameBytes += [long]$file.Length
            $prunedGameEntries.Add([ordered]@{
                path = $relative
                sizeBytes = [long]$file.Length
                sha256 = (Get-FileHash -LiteralPath $file.FullName -Algorithm SHA256).Hash.ToLowerInvariant()
                reason = if ($TemplateMode) { 'empty-template-payload' } else { 'outside-exact-windows-closure' }
            })
        }
    }
    if ($sourceFileCount -eq 0) { throw 'Selected game source contains no files.' }
    if (-not $TemplateMode -and $packedSourceFileCount -eq 0) { throw 'No game files remain after closure staging.' }
    if (-not $TemplateMode -and -not (Test-Path -LiteralPath (Join-Path $gameStage ($startRelative -replace '/', '\')) -PathType Leaf)) {
        throw 'StartFile is not present in staged game files.'
    }

    $masterIcon = New-GameIconResources -ExecutablePath $startPath -CustomIconPath $IconPath -ResourceRoot $iconStage
    # The generated launcher icon is packaging metadata only. Never inject it into the game
    # payload: manifest v2/v3 must remain an exact, filtered copy of the selected source tree.

    if ($RuntimeProfile -eq 'Full') {
        Copy-LegacyAsset -RelativePath 'container_pattern_common.tzst' -RuntimeRoot $runtimeStage
    }
    if ($isArm64 -and $RuntimeProfile -eq 'Full') {
        Copy-LegacyAsset -RelativePath 'container_pattern_gamenative.tzst' -RuntimeRoot $runtimeStage
        if ([string]$runtime.containerVariant -cne 'glibc') {
            Copy-LegacyAsset -RelativePath ([string]$runtimeContract.ContainerPatternAsset) -RuntimeRoot $runtimeStage
        }
    } elseif (-not $isArm64 -and -not $isModernX64) {
        Add-FileByLinkOrCopy `
                        -Source (Join-Path $legacyAssetRoot 'container_pattern_gamenative_win32.tzst') `
            -Destination (Join-Path $runtimeStage 'container_pattern_gamenative_win32.tzst') `
            -Replace
    }
    if ($isArm64 -and $RuntimeProfile -eq 'Full' -and [string]$runtime.graphicsDriver -ceq 'virgl') {
        Copy-ModernAsset -RelativePath 'graphics_driver\virgl-23.1.9-arm64.tzst' -RuntimeRoot $runtimeStage
        Copy-ModernAsset -RelativePath 'graphics_driver\virgl-23.1.9-arm64-provenance.json' -RuntimeRoot $runtimeStage
        Copy-LegacyAsset -RelativePath 'licenses\Mesa-23.1.9-license.rst' -RuntimeRoot $runtimeStage
    } elseif ($isArm64 -and $RuntimeProfile -eq 'Full') {
        $selectedWrapperArchive = Get-ModernArm64WrapperAssetPath -GraphicsDriver ([string]$runtime.graphicsDriver) -WindowsPath
        foreach ($asset in @(
                $selectedWrapperArchive,
                'graphics_driver\extra_libs.tzst',
                'graphics_driver\zink_dlls.tzst'
            )) {
            Copy-LegacyAsset -RelativePath $asset -RuntimeRoot $runtimeStage
        }
        if ([string]$runtime.dxwrapper -ceq 'dxvk') {
            foreach ($asset in @(
                    'dxwrapper\dxvk-2.7.1.tzst',
                    'dxwrapper\d8vk-1.0.tzst'
                )) {
                Copy-LegacyAsset -RelativePath $asset -RuntimeRoot $runtimeStage
            }
        }
    }
    if (-not $isArm64 -and -not $isModernX64) {
        Copy-LegacyAsset -RelativePath 'extras.tzst' -RuntimeRoot $runtimeStage
        foreach ($asset in @(Get-LegacyRuntimeArchivePaths -Runtime $runtime)) {
            Copy-LegacyAsset -RelativePath $asset -RuntimeRoot $runtimeStage
        }
        if ([string]$runtime.graphicsDriver -ceq 'virgl') {
            foreach ($asset in @(
                    'graphics_driver\virgl-23.1.9-provenance.json',
                    'licenses\Mesa-23.1.9-license.rst'
                )) {
                Copy-LegacyAsset -RelativePath $asset -RuntimeRoot $runtimeStage
            }
        }
        foreach ($component in $enabledWindowsComponents) {
            Copy-LegacyAsset -RelativePath "wincomponents\$component.tzst" -RuntimeRoot $runtimeStage
        }
    }
    if (-not [string]::IsNullOrWhiteSpace($BundledRuntimeDirectory)) {
        $selectedAuthorityAssets = @(
            if ($isArm64) {
                Get-ModernArm64AuthorityAssetPaths `
                    -Runtime $runtime `
                    -EnabledWindowsComponents $enabledWindowsComponents
            } elseif ($isModernX64) {
                Get-ModernX64AuthorityAssetPaths `
                    -Runtime $runtime `
                    -EnabledWindowsComponents $enabledWindowsComponents
            } else {
                Get-LegacyArmv7AuthorityAssetPaths `
                    -Runtime $runtime `
                    -EnabledWindowsComponents $enabledWindowsComponents
            }
        )
        if ($selectedAuthorityAssets.Count -eq 0) {
            throw 'Direct runtime authority selection resolved to an empty set.'
        }
        Add-AuthorityDeclaredRuntimeBundle `
            -SourceRoot $BundledRuntimeDirectory `
            -DestinationRoot $runtimeStage `
            -SelectedAssetPaths $selectedAuthorityAssets `
            -SourceSizeAuthority:$isModernX64 | Out-Null
    }
    if ($RuntimeProfile -eq 'DdlcSlim') {
        foreach ($requiredSlimAsset in @(
                'container_pattern_common.tzst',
                'extras.tzst',
                [string]$runtimeContract.ContainerPatternAsset,
                $(Get-ModernArm64WrapperAssetPath -GraphicsDriver ([string]$runtime.graphicsDriver) -WindowsPath),
                'graphics_driver\extra_libs.tzst',
                'graphics_driver\zink_dlls.tzst'
            )) {
            if (-not (Test-Path -LiteralPath (Join-Path $runtimeStage $requiredSlimAsset) -PathType Leaf)) {
                throw "DdlcSlim runtime is missing required asset: $requiredSlimAsset"
            }
        }
    }
    # Direct packages must not inherit every historical translator/runtime archive from the
    # regular launcher source set. Stage only non-runtime app assets here and keep all runtime
    # payloads under the exact offline authority above. This makes the APK runtime closure both
    # deterministic and materially smaller without removing launcher-only source assets.
    $defaultAssetRoots = @($mainAssetRoot)
    if ($isArm64) { $defaultAssetRoots += $modernAssetRoot }
    $curatedDefaultAssetCount = Add-CuratedDefaultAssets `
        -SourceRoots $defaultAssetRoots `
        -RuntimeRoot $runtimeStage `
        -DestinationRoot $defaultAssetsStage
    if ([string]$runtime.runtimeDelivery -eq 'bundled') {
        $imageFsName = if (($isArm64 -or $isModernX64) -and [string]$runtime.containerVariant -cne 'glibc') {
            'imagefs_bionic.txz'
        } else {
            'imagefs_gamenative.txz'
        }
        if (-not (Test-Path -LiteralPath (Join-Path $runtimeStage $imageFsName) -PathType Leaf)) {
            throw "Bundled runtime delivery requires $imageFsName in -BundledRuntimeDirectory."
        }
        if ($isArm64 -and [string]$runtime.containerVariant -cne 'glibc' -and
            -not (Test-Path -LiteralPath (Join-Path $runtimeStage "$($runtime.wineVersion).txz") -PathType Leaf)) {
            throw "Bundled ARM64 delivery requires $($runtime.wineVersion).txz."
        }
        if (-not $isArm64 -and -not $isModernX64 -and -not (Test-Path -LiteralPath (Join-Path $runtimeStage 'imagefs_patches_gamenative.tzst') -PathType Leaf)) {
            throw 'Bundled ARMv7 delivery requires imagefs_patches_gamenative.tzst.'
        }
        if (-not $isArm64 -and -not $isModernX64 -and -not (Test-Path -LiteralPath (Join-Path $runtimeStage 'wine\wine-9.2-x86.txz') -PathType Leaf)) {
            throw 'Bundled ARMv7 delivery requires the locked wine/wine-9.2-x86.txz guest runtime.'
        }
        foreach ($component in $enabledWindowsComponents) {
            $componentAsset = Join-Path $runtimeStage "wincomponents\$component.tzst"
            if (-not (Test-Path -LiteralPath $componentAsset -PathType Leaf)) {
                throw "Bundled runtime delivery requires enabled WinComponent asset wincomponents/$component.tzst."
            }
        }
        $pulseAsset = if ($isModernX64) { 'pulseaudio-gamenative-x86_64-20260827.tzst' } else { 'pulseaudio-gamenative-20260612.tzst' }
        if ([string]$runtime.audioDriver -eq 'pulseaudio' -and
            -not (Test-Path -LiteralPath (Join-Path $runtimeStage $pulseAsset) -PathType Leaf)) {
            throw "Bundled PulseAudio delivery requires $pulseAsset in the locked runtime authority."
        }
    }

    $manifestFiles = [Collections.Generic.List[object]]::new()
    $physicalManifestByPath = [Collections.Generic.Dictionary[string, object]]::new([StringComparer]::Ordinal)
    [long]$totalSize = 0
    $stagedGameFiles = @(Get-ChildItem -LiteralPath $gameStage -Force -Recurse -File | Sort-Object FullName)
    if ($stagedGameFiles.Count -gt 100000) { throw 'Direct package contains more than 100000 game files.' }
    $extensions = @($stagedGameFiles | ForEach-Object { $_.Extension.TrimStart('.').ToLowerInvariant() } |
        Where-Object { $_ } | Sort-Object -Unique)
    if ($GameAssetCompression -eq 'Stored' -and $extensions.Count -gt 128) {
        throw 'Too many distinct game file extensions for deterministic stored AAPT packaging.'
    }
    $noCompressExtensions = if ($GameAssetCompression -eq 'Stored') { @($extensions) } else { @() }
    $gameAssetCompressionPolicy = [ordered]@{
        schema = 'gamelaucher.game-asset-compression/v1'
        policy = $GameAssetCompression
        zipMethod = if ($GameAssetCompression -eq 'Deflate') { 'deflate' } else { 'stored' }
        storeAllEntries = ($GameAssetCompression -eq 'Stored' -and $RuntimeProfile -ne 'DdlcSlim')
        mandatoryStoredExtensions = @($mandatoryStoredGameAssetExtensions)
        noCompressExtensions = @($noCompressExtensions)
    }
    foreach ($file in $stagedGameFiles) {
        $relative = Get-NormalizedRelativePath (Get-RelativePath -Root $gameStage -Path $file.FullName)
        $hash = (Get-FileHash -LiteralPath $file.FullName -Algorithm SHA256).Hash.ToLowerInvariant()
        if ([long]$file.Length -gt [long]::MaxValue - $totalSize) { throw 'Packed game size exceeds Int64.' }
        $totalSize += [long]$file.Length
        $entry = [ordered]@{ path = $relative; sizeBytes = [long]$file.Length; sha256 = $hash }
        $manifestFiles.Add($entry)
        $physicalManifestByPath.Add($relative, $entry)
    }
    if ($null -ne $duplicateResources) {
        foreach ($aliasPath in @($duplicateResources.AliasByPath.Keys | Sort-Object)) {
            $canonicalPath = [string]$duplicateResources.AliasByPath[$aliasPath]
            if (-not $physicalManifestByPath.ContainsKey($canonicalPath)) {
                throw "Duplicate resource canonical file was not staged: $canonicalPath"
            }
            $canonicalEntry = $physicalManifestByPath[$canonicalPath]
            $manifestFiles.Add([ordered]@{
                path = [string]$aliasPath
                sizeBytes = [long]$canonicalEntry.sizeBytes
                sha256 = [string]$canonicalEntry.sha256
                aliasOf = $canonicalPath
            })
        }
    }
    if ($manifestFiles.Count -gt 100000) { throw 'Direct package manifest contains more than 100000 game paths.' }
    $packageFormat = if ($null -ne $duplicateResources -and $duplicateResources.AliasCount -gt 0) { 3 } else { 2 }
    [long]$logicalTotalSize = 0
    foreach ($manifestFile in $manifestFiles) {
        if ([long]$manifestFile.sizeBytes -gt [long]::MaxValue - $logicalTotalSize) {
            throw 'Packed game logical size exceeds Int64.'
        }
        $logicalTotalSize += [long]$manifestFile.sizeBytes
    }
    $previousGameManifest = if (-not [string]::IsNullOrWhiteSpace($PreviousGameManifestJson)) {
        Read-PreviousGameManifest -Path $PreviousGameManifestJson -Title $GameName -StartFile $startRelative
    }
    # An explicit upgrade keeps the installed application identity when the payload size changes.
    $identitySize = if ($null -ne $previousGameManifest) { $previousGameManifest.IdentitySizeBytes } else { $logicalTotalSize }
    $idBytes = [Security.Cryptography.SHA256]::HashData([Text.Encoding]::UTF8.GetBytes("$ApplicationId|$GameName|$startRelative|$identitySize"))
    $gameId = [BitConverter]::ToInt32($idBytes, 0) -band 0x7fffffff
    if ($gameId -eq 0) { $gameId = 1 }
    if ($null -ne $previousGameManifest -and $previousGameManifest.GameId -ne $gameId) {
        throw 'PreviousGameManifestJson belongs to a different application or game identity.'
    }
    $manifest = [ordered]@{
        packageFormat = $packageFormat
        title = $GameName
        safeName = $GameName
        gameId = $gameId
        startFile = $startRelative
        gameAssetRoot = 'gamelaucher_packed_game/game'
        totalSizeBytes = $logicalTotalSize
        files = $manifestFiles
        gameAssetCompression = $gameAssetCompressionPolicy
        runtime = $runtime
    }
    if ($null -ne $previousGameManifest) {
        $manifest['gameIdentitySizeBytes'] = $identitySize
    }
    if ($null -ne $gameClosure) {
        $manifest['gameClosure'] = [ordered]@{
            schema = 'gamelaucher.windows-game-closure/v1'
            manifestSha256 = $gameClosure.Sha256
            selectionMode = 'exact-allow-list'
            sourceFiles = $sourceFileCount
            sourceBytes = $sourceGameBytes
            packedFiles = $manifestFiles.Count
            packedBytes = $logicalTotalSize
            physicalPackedBytes = $totalSize
            prunedFiles = $prunedGameEntries.Count
            prunedBytes = $prunedGameBytes
        }
    }
    if ($null -ne $launcherPackageMetadata) {
        $manifest['launcherPackageMetadata'] = $launcherPackageMetadata
        if ($launcherPackageMetadata.Contains('launcherOwnedWineCapabilities') -and
            $null -ne $launcherPackageMetadata['launcherOwnedWineCapabilities']) {
            $manifest['launcherOwnedWineCapabilities'] =
                $launcherPackageMetadata['launcherOwnedWineCapabilities']
        }
    }
    $manifestPath = Join-Path $gameAssetsRoot 'gamelaucher_packed_game\manifest.json'
    New-Item -ItemType Directory -Force -Path (Split-Path -Parent $manifestPath) | Out-Null
    $manifest | ConvertTo-Json -Depth 12 | Set-Content -LiteralPath $manifestPath -Encoding utf8
    $previousManifestAsset = ''
    if ($null -ne $previousGameManifest) {
        $previousManifestAsset = Join-Path $gameAssetsRoot 'gamelaucher_packed_game\previous-manifest.json'
        [IO.File]::WriteAllBytes($previousManifestAsset, $previousGameManifest.Bytes)
    }
    # AGP rewrites .gz assets and buffers entire compressed PE files in heap.
    # Stage them separately and stream them into the APK before alignment/signing.
    if ($StreamGamePayload) {
        $deferredFiles = @($stagedGameFiles)
    } else {
        $deferredFiles = @($stagedGameFiles | Where-Object {
            $_.Extension -ieq '.gz' -or
                ($GameAssetCompression -eq 'Deflate' -and $_.Extension -in @('.exe', '.dll'))
        })
        foreach ($file in $deferredFiles) {
            $relative = Get-RelativePath -Root $gameStage -Path $file.FullName
            $destination = Join-Path $deferredStage $relative
            New-Item -ItemType Directory -Force -Path (Split-Path -Parent $destination) | Out-Null
            Move-Item -LiteralPath $file.FullName -Destination $destination -ErrorAction Stop
        }
    }
    if ($TemplateMode) {
        # The launcher-owned template chain binds identity through the selected
        # ABI plus graphics route and the runtime closure, not through hashes.
        $templateGraphicsRoute = if ($isArm64) {
            'modern-wrapper'
        } elseif ([string]$runtime.graphicsDriver -eq 'system-vulkan') {
            'system-vulkan'
        } else {
            'virgl'
        }
        [ordered]@{
            schema = 'gamelaucher.launcher-owned-windows-template/v1'
            result = 'pass'
            androidAbi = $abi
            graphicsRoute = $templateGraphicsRoute
            runtimeDelivery = [string]$runtime.runtimeDelivery
            runtimeEmulator = [string]$runtime.emulator
            runtimeWineVersion = [string]$runtime.wineVersion
            modernRuntimeKind = if ($isArm64) { [string]$runtimeContract.Kind } else { 'not-applicable' }
            nativeClosureSchema = if ($isArm64) { 'not-applicable' } else { 'gamelaucher.legacy-armv7-native-closure/v1' }
            nativeClosureLibraries = if ($isArm64) { @() } else {
                @(Get-RequiredLegacyArmv7NativeLibraryNames `
                    -DisplayRenderer ([string]$runtime.displayRenderer) `
                    -GraphicsDriver ([string]$runtime.graphicsDriver) `
                    -AudioDriver ([string]$runtime.audioDriver))
            }
            templateGamePayload = 'empty'
        } | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath (Join-Path $gameAssetsRoot 'gamelaucher_packed_game\launcher-owned-template.json') -Encoding utf8
    }

    $gradleSourceRoot = $gameNativeRoot
    if ([IO.Path]::GetPathRoot($gameNativeRoot) -ine [IO.Path]::GetPathRoot($gradleBuildRoot)) {
        # KSP requires source and generated files on the same logical volume.
        # Keep all source discovery on the real project path; only Gradle's
        # wrapper and working directory use the same-volume junction.
        $gradleSourceRoot = Join-Path $packageBuildRoot 'source-junction'
        if (-not (Test-Path -LiteralPath $gradleSourceRoot)) {
            New-Item -ItemType Junction -Path $gradleSourceRoot -Target $gameNativeRoot -ErrorAction Stop | Out-Null
        }
        $sourceJunction = Get-Item -LiteralPath $gradleSourceRoot -Force
        if ($sourceJunction.LinkType -ne 'Junction' -or
            [IO.Path]::GetFullPath([string]$sourceJunction.Target).TrimEnd('\', '/') -ine
            [IO.Path]::GetFullPath($gameNativeRoot).TrimEnd('\', '/')) {
            throw "Gradle source junction does not point to the project: $gradleSourceRoot"
        }
        Write-Host "gradle_source_junction=$gradleSourceRoot"
    }
    $gradle = Join-Path $gradleSourceRoot 'gradlew.bat'
    if (-not (Test-Path -LiteralPath $gradle -PathType Leaf)) { throw "Gradle wrapper missing: $gradle" }
    $excludedNativeLibraryNames = @(
        Get-DirectApkExcludedNativeLibraryNames `
            -Runtime $runtime `
            -IsArm64 $isArm64 `
            -IsModernX64 $isModernX64
    )
    $nativeDependencyClosureEvidence = @()
    if ($excludedNativeLibraryNames.Count -gt 0) {
        $jniSourceSet = if ($isModernX64) { 'modernX64' } elseif ($isArm64) { 'modern' } else { 'legacy' }
        $jniRoots = if ($isModernX64) { @((Join-Path $extraJniStage $abi)) } else { @(
            Join-Path $gameNativeRoot "app\src\main\jniLibs\$abi"
            Join-Path $gameNativeRoot "app\src\$jniSourceSet\jniLibs\$abi"
        ) }
        $nativeDependencyClosureEvidence = @(
            Assert-DirectApkExcludedNativeDependencyClosure `
                -JniRoots $jniRoots `
                -ExcludedLibraryNames $excludedNativeLibraryNames `
                -ReadElfPath (Get-DirectApkLlvmReadElfPath -GameNativeRoot $gameNativeRoot)
        )
    }
    if ($isModernX64) {
        Assert-ModernX64NativeClosure -JniRoot (Join-Path $extraJniStage $abi)
    } elseif (-not $isArm64) {
        $legacyJniRoot = Join-Path $gameNativeRoot "app\src\legacy\jniLibs\$abi"
        foreach ($libraryName in @(
            Get-RequiredLegacyArmv7NativeLibraryNames `
                -DisplayRenderer ([string]$runtime.displayRenderer) `
                -GraphicsDriver ([string]$runtime.graphicsDriver) `
                -AudioDriver ([string]$runtime.audioDriver)
        )) {
            $libraryPath = Join-Path $legacyJniRoot $libraryName
            if (-not (Test-Path -LiteralPath $libraryPath -PathType Leaf)) {
                throw "Legacy ARMv7 native closure is incomplete before Gradle: $libraryName"
            }
            $elfHeader = [IO.File]::ReadAllBytes($libraryPath)
            if ($elfHeader.Length -lt 20 -or $elfHeader[0] -ne 0x7f -or $elfHeader[1] -ne 0x45 -or
                $elfHeader[2] -ne 0x4c -or $elfHeader[3] -ne 0x46 -or $elfHeader[4] -ne 1 -or
                $elfHeader[18] -ne 0x28 -or $elfHeader[19] -ne 0x00) {
                throw "Legacy ARMv7 native closure contains a non-ELF32 ARM library: $libraryName"
            }
        }
    }
    $task = ":app:assemble${gradleFlavor}${BuildType}"
    $gradleArguments = @(
        $task,
        "-PPACKED_GAME_ASSETS_DIR=$gameAssetsRoot",
        "-PPACKED_RUNTIME_ASSETS_DIR=$runtimeStage",
        "-PPACKED_DEFAULT_ASSETS_DIR=$defaultAssetsStage",
        "-PPACKED_ICON_RES_DIR=$iconStage",
        "-PPACKED_APPLICATION_ID=$ApplicationId",
        "-PPACKED_GAME_NAME=$GameName",
        "-PPACKED_VERSION_NAME=$VersionName",
        "-PPACKED_VERSION_CODE=$VersionCode",
        "-PPACKED_MIN_SDK=$MinSdk",
        "-PPACKED_TARGET_SDK=$TargetSdk",
        "-PPACKED_TARGET_ABI=$abi",
        "-PPACKED_ORIENTATION=$Orientation",
        "-PPACKED_RUNTIME_PROFILE=$RuntimeProfile",
        "-PPACKED_GAME_ASSET_COMPRESSION=$GameAssetCompression",
        "-PPACKED_NO_COMPRESS_EXTENSIONS=$($noCompressExtensions -join ',')",
                "-PPACKED_EXCLUDED_JNI_LIBRARIES=$($excludedNativeLibraryNames -join ',')",
        '-Dorg.gradle.jvmargs=-Xmx3072m -XX:HeapBaseMinAddress=32g -XX:MaxMetaspaceSize=384m -XX:CompressedClassSpaceSize=256m -XX:ReservedCodeCacheSize=192m -XX:+UseSerialGC -XX:ActiveProcessorCount=2 -XX:TieredStopAtLevel=1 -XX:CICompilerCount=1 -Dfile.encoding=UTF-8',
        '--project-cache-dir', $gradleProjectCacheRoot,
        '--init-script', $gradleLayoutInitScript,
        '--no-daemon',
        '--stacktrace'
    )
        if ($extraJniStage) {
        $gradleArguments += "-PPACKED_EXTRA_JNI_LIBS_DIR=$extraJniStage"
    }
    if (-not [string]::IsNullOrWhiteSpace($GradleInitScript)) {
        $resolvedGradleInitScript = (Resolve-Path -LiteralPath $GradleInitScript).Path
        $gradleArguments += @('--init-script', $resolvedGradleInitScript)
    }
    if ($RuntimeProfile -eq 'DdlcSlim') {
        # This fully bundled package must never download missing Gradle dependencies.
        $gradleArguments += '--offline'
    }
    foreach ($property in $AdditionalGradleProperty) {
        if ($property -notmatch '^[A-Za-z0-9_.-]+=.+' -or $property.StartsWith('PACKED_', [StringComparison]::OrdinalIgnoreCase)) {
            throw "Invalid or reserved AdditionalGradleProperty: $property"
        }
        $gradleArguments += "-P$property"
    }
    $buildTypeLeaf = $BuildType.ToLowerInvariant()
    $builtApkRoot = Join-Path $gradleBuildRoot "app\outputs\apk\$($gradleFlavor.ToLowerInvariant())\$buildTypeLeaf"
    $replaceReusedManifest = $false
    if ([string]::IsNullOrWhiteSpace($ReuseBuiltApkPath)) {
        $previousAndroidBuildRoot = $env:GAMELAUCHER_ANDROID_BUILD_ROOT
        Push-Location $gradleSourceRoot
        try {
            $env:GAMELAUCHER_ANDROID_BUILD_ROOT = $gradleBuildRoot
            $gradleResult = Invoke-CapturedAndroidTool -FilePath $gradle -Arguments $gradleArguments
            foreach ($line in @($gradleResult.Lines)) { Write-Host $line }
            if ($gradleResult.ExitCode -ne 0) { throw "Gradle direct APK build failed with exit code $($gradleResult.ExitCode)" }
        } finally {
            $env:GAMELAUCHER_ANDROID_BUILD_ROOT = $previousAndroidBuildRoot
            Pop-Location
        }
        $builtApk = Get-ChildItem -LiteralPath $builtApkRoot -Filter '*.apk' -File |
            Sort-Object LastWriteTime -Descending | Select-Object -First 1
    } else {
        $resolvedReuse = (Resolve-Path -LiteralPath $ReuseBuiltApkPath).Path
        $allowedReuseRoot = [IO.Path]::GetFullPath($builtApkRoot).TrimEnd('\', '/') + [IO.Path]::DirectorySeparatorChar
        if (-not $resolvedReuse.StartsWith($allowedReuseRoot, [StringComparison]::OrdinalIgnoreCase) -or
            [IO.Path]::GetExtension($resolvedReuse) -cne '.apk') {
            throw "Reusable APK must be an APK under the exact Gradle variant output: $allowedReuseRoot"
        }
        $metadataPath = Join-Path (Split-Path -Parent $resolvedReuse) 'output-metadata.json'
        if (-not (Test-Path -LiteralPath $metadataPath -PathType Leaf)) {
            throw "Reusable APK output metadata is missing: $metadataPath"
        }
        $metadata = Get-Content -LiteralPath $metadataPath -Raw -Encoding utf8 | ConvertFrom-Json
        $element = @($metadata.elements | Where-Object { [string]$_.outputFile -ceq (Split-Path -Leaf $resolvedReuse) })
        $expectedVariantName = $gradleFlavor.Substring(0, 1).ToLowerInvariant() + $gradleFlavor.Substring(1) + $BuildType
        if ($element.Count -ne 1 -or [string]$metadata.applicationId -cne $ApplicationId -or
            [string]$metadata.variantName -cne $expectedVariantName -or
            [int]$element[0].versionCode -ne $VersionCode -or
            [string]$element[0].versionName -cne $VersionName) {
            throw 'Reusable APK output metadata does not match the requested application, variant, or version.'
        }
        $replaceReusedManifest = Test-ReusableDirectApkManifest -ApkPath $resolvedReuse -ManifestPath $manifestPath `
            -PreviousManifestPath $previousManifestAsset -StreamGamePayload:$StreamGamePayload
        $builtApk = Get-Item -LiteralPath $resolvedReuse
        Write-Host "reused-built-apk=$resolvedReuse"
    }
    if (-not $builtApk) { throw 'Gradle reported success but no APK was found.' }
    # Direct packages intentionally disable R8/resource shrinking in app/build.gradle.kts.
    # The runtime bridge contains optional surfaces selected after packaging, so static
    # whole-program optimization cannot safely prove them reachable. Record the real
    # optimizer state instead of requiring mapping files that AGP correctly does not emit.
    $releaseOptimization = [ordered]@{
        buildType = $BuildType
        packedDirectBuild = $true
        r8MinifyEnabled = $false
        resourceShrinkEnabled = $false
        reason = if ($BuildType -eq 'Release') {
            'disabled-for-packed-direct-runtime-bridge'
        } else {
            'debug-build'
        }
        evidence = @()
    }
    $buildInputApk = $builtApk.FullName
    $nativePayloadOptimization = [ordered]@{
        schema = 'gamelaucher.non-xr-native-pruning/v1'
        removedEntries = @()
        removedUncompressedBytes = 0L
        reason = 'not-applicable'
    }
    if ($isArm64) {
        $buildInputApk = Join-Path $stagingRoot 'modern-nonxr-pruned.apk'
        $patchedBox64 = ''
        if ($runtimeContract.Kind -eq 'Box64X86_64Glibc') {
            $patchedBox64 = Join-Path $stagingRoot 'glibc-box64.so'
            Write-GlibcBox64ForApplication -Box64Executable $GlibcBox64Executable -ApplicationId $ApplicationId -OutputPath $patchedBox64
        }
        $nativePayloadOptimization = Remove-NonXrNativePayload -InputApk $builtApk.FullName -OutputApk $buildInputApk -PatchedBox64 $patchedBox64
    }
    $centralSdkRoots = [Collections.Generic.List[string]]::new()
    if (-not [string]::IsNullOrWhiteSpace($env:VIBECODING_SDK_ROOT)) {
        $centralSdkRoots.Add([IO.Path]::GetFullPath($env:VIBECODING_SDK_ROOT))
    }
    foreach ($candidateRoot in @('D:\vibecoding\sdk', 'H:\vibecoding\sdk')) {
        if (-not $centralSdkRoots.Contains($candidateRoot)) { $centralSdkRoots.Add($candidateRoot) }
    }
    $pythonPath = $null
    foreach ($sdkRoot in $centralSdkRoots) {
        $candidate = Join-Path $sdkRoot 'python312\python.exe'
        if (Test-Path -LiteralPath $candidate -PathType Leaf) {
            $pythonPath = $candidate
            break
        }
    }
        if ([string]::IsNullOrWhiteSpace($pythonPath)) {
        $pythonCommand = Get-Command python.exe -ErrorAction SilentlyContinue
        if ($null -eq $pythonCommand) { $pythonCommand = Get-Command python -ErrorAction SilentlyContinue }
        if ($null -eq $pythonCommand) {
            throw 'Python 3.12 is required for direct APK ZIP normalization but was not found under D:/vibecoding/sdk, H:/vibecoding/sdk, or PATH.'
        }
        $pythonPath = if ($pythonCommand.Source) { $pythonCommand.Source } else { $pythonCommand.Path }
    }
    $zstdPath = $null
    foreach ($sdkRoot in $centralSdkRoots) {
        $candidate = Join-Path $sdkRoot 'msys64\usr\bin\zstd.exe'
        if (Test-Path -LiteralPath $candidate -PathType Leaf) {
            $zstdPath = $candidate
            break
        }
    }
    if ([string]::IsNullOrWhiteSpace($zstdPath)) {
        $zstdCommand = Get-Command zstd.exe -ErrorAction SilentlyContinue
        if ($null -eq $zstdCommand) { $zstdCommand = Get-Command zstd -ErrorAction SilentlyContinue }
        if ($null -eq $zstdCommand) {
            throw 'Zstandard is required for in-memory Wine32 prefix verification but was not found under D:/vibecoding/sdk, H:/vibecoding/sdk, or PATH.'
        }
        $zstdPath = if ($zstdCommand.Source) { $zstdCommand.Source } else { $zstdCommand.Path }
    }
    $zipNameModule = Join-Path $PSScriptRoot 'direct_apk_zip_names.py'
    if (-not (Test-Path -LiteralPath $zipNameModule -PathType Leaf)) {
        throw "Direct APK ZIP-name module is missing: $zipNameModule"
    }
    if ($deferredFiles.Count -gt 0 -or $replaceReusedManifest) {
        # Keep the reusable Gradle output intact while repairing the ZIP.
        $deferredInputApk = Join-Path $stagingRoot 'deferred-restored.apk'
        Copy-Item -LiteralPath $buildInputApk -Destination $deferredInputApk -ErrorAction Stop
        $buildInputApk = $deferredInputApk
    }
    if ($replaceReusedManifest) {
        Update-DirectApkPackedManifest -ApkPath $buildInputApk -ManifestPath $manifestPath
        if (Test-ReusableDirectApkManifest -ApkPath $buildInputApk -ManifestPath $manifestPath `
                -PreviousManifestPath $previousManifestAsset -StreamGamePayload) {
            throw 'Reusable APK manifest replacement did not match the staged manifest.'
        }
    }
    $zipNameModuleSource = Get-Content -LiteralPath $zipNameModule -Raw -Encoding UTF8
    $repairScript = $zipNameModuleSource + [Environment]::NewLine + @'
import json, re, sys, zipfile

repaired = repair_utf8_name_flags(sys.argv[1])
with zipfile.ZipFile(sys.argv[1]) as archive:
    dex_entries = [i for i in archive.infolist() if re.fullmatch(r'classes(?:[1-9][0-9]*)?\.dex', i.filename)]
    if sys.argv[2] == 'Deflate' and any(i.compress_type != zipfile.ZIP_DEFLATED for i in dex_entries):
        raise SystemExit('Deflate policy requires compressed APK DEX entries')
print(json.dumps({
    'schema': 'gamelaucher.apk-utf8-name-flags/v1',
    'repairedCount': len(repaired),
    'sampleNames': repaired[:8],
}))
'@
    $repairResult = Invoke-CapturedAndroidTool `
        -FilePath $pythonPath `
        -Arguments @('-', $buildInputApk, $GameAssetCompression) `
        -StandardInput $repairScript
    if ($repairResult.ExitCode -ne 0) {
        throw "APK UTF-8 filename flag repair failed (exit=$($repairResult.ExitCode)).`n$($repairResult.StdErr)"
    }
    $zipUnicodeNameRepair = $repairResult.StdOut | ConvertFrom-Json
    $payloadRestoreEvidence = [ordered]@{
        schema = 'gamelaucher.game-asset-stored-fallback/v1'
        fallbackStoredEntries = 0
        fallbackRawBytes = 0L
        fallbackDeflatedBytes = 0L
        avoidedDeflateBytes = 0L
    }
    if ($deferredFiles.Count -gt 0) {
        $payloadModule = Join-Path $PSScriptRoot 'direct_apk_payload.py'
        if (-not (Test-Path -LiteralPath $payloadModule -PathType Leaf)) { throw "Direct APK payload module is missing: $payloadModule" }
        $fallbackList = Join-Path $stagingRoot 'stored-fallback-assets.txt'
        $payloadArguments = @($payloadModule, $deferredInputApk, $deferredStage, $GameAssetCompression,
            $StreamGamePayload.IsPresent.ToString().ToLowerInvariant(), ($mandatoryStoredGameAssetExtensions -join ','), $fallbackList)
        $deferredRepairResult = Invoke-CapturedAndroidTool -FilePath $pythonPath -Arguments $payloadArguments
        if ($deferredRepairResult.ExitCode -ne 0) {
            throw "APK deferred asset restoration failed (exit=$($deferredRepairResult.ExitCode)).`n$($deferredRepairResult.StdErr)"
        }
        $payloadRestoreEvidence = $deferredRepairResult.StdOut | ConvertFrom-Json
        if ([int]$payloadRestoreEvidence.fallbackStoredEntries -gt 0) {
            Invoke-DirectApkZipflinger -Arguments @('--store-expanding-assets', $deferredInputApk, $deferredStage, $fallbackList)
            $fallbackRepairResult = Invoke-CapturedAndroidTool -FilePath $pythonPath -Arguments @('-', $deferredInputApk, $GameAssetCompression) -StandardInput $repairScript
            if ($fallbackRepairResult.ExitCode -ne 0) {
                throw "APK stored-asset UTF-8 filename repair failed (exit=$($fallbackRepairResult.ExitCode)). $($fallbackRepairResult.StdErr)"
            }
            $fallbackNameRepair = $fallbackRepairResult.StdOut | ConvertFrom-Json
            $zipUnicodeNameRepair.repairedCount += [int]$fallbackNameRepair.repairedCount
            $zipUnicodeNameRepair.sampleNames = @(@($zipUnicodeNameRepair.sampleNames) + @($fallbackNameRepair.sampleNames) | Select-Object -First 8)
        }
        Write-Host "game_payload_stored_fallback=$($payloadRestoreEvidence.fallbackStoredEntries) avoided_deflate_bytes=$($payloadRestoreEvidence.avoidedDeflateBytes)"
    }
    $abiLabel = if ($isModernX64) { 'x86_64' } elseif ($isArm64) { 'arm64' } else { 'armv7' }
    $outputApk = if ($TemplateMode) {
        Join-Path $OutputDirectory 'launcher-owned-windows-template.apk'
    } else {
        Join-Path $OutputDirectory "$artifactSlug-launcher-owned-$abiLabel-$buildTypeLeaf.apk"
    }
    $outputManifest = if ($TemplateMode) {
        Join-Path $OutputDirectory 'launcher-owned-windows-template-manifest.json'
    } else {
        Join-Path $OutputDirectory "$artifactSlug-launcher-owned-$abiLabel-$buildTypeLeaf-manifest.json"
    }
    $authorityPath = if ($TemplateMode) {
        Join-Path $OutputDirectory 'launcher-owned-windows-template-authority.json'
    } else {
        Join-Path $OutputDirectory "$artifactSlug-launcher-owned-$abiLabel-$buildTypeLeaf-authority.json"
    }

    $sdkRootLine = Get-Content -LiteralPath (Join-Path $gameNativeRoot 'local.properties') -ErrorAction Stop |
        Where-Object { $_ -match '^sdk\.dir=' } | Select-Object -First 1
    if (-not $sdkRootLine) { throw 'sdk.dir is missing from local.properties.' }
    $sdkRoot = (($sdkRootLine -replace '^sdk\.dir=', '') -replace '\\:', ':' -replace '\\\\', '\')
    $apksigner = Get-ChildItem -LiteralPath (Join-Path $sdkRoot 'build-tools') -Directory |
        Sort-Object { [version]$_.Name } -Descending |
        ForEach-Object { Join-Path $_.FullName 'apksigner.bat' } |
        Where-Object { Test-Path -LiteralPath $_ -PathType Leaf } | Select-Object -First 1
    if (-not $apksigner) { throw 'apksigner.bat was not found in Android build-tools.' }
    $zipalign = Get-ChildItem -LiteralPath (Join-Path $sdkRoot 'build-tools') -Directory |
        Sort-Object { [version]$_.Name } -Descending |
        ForEach-Object { Join-Path $_.FullName 'zipalign.exe' } |
        Where-Object { Test-Path -LiteralPath $_ -PathType Leaf } | Select-Object -First 1
    if (-not $zipalign) { throw 'zipalign.exe was not found in Android build-tools.' }
    $aapt = Get-ChildItem -LiteralPath (Join-Path $sdkRoot 'build-tools') -Directory |
        Sort-Object { [version]$_.Name } -Descending |
        ForEach-Object { Join-Path $_.FullName 'aapt.exe' } |
        Where-Object { Test-Path -LiteralPath $_ -PathType Leaf } | Select-Object -First 1
    if (-not $aapt) { throw 'aapt.exe was not found in Android build-tools.' }

    $effectiveMinSdk = Get-AndroidApkMinSdk -AaptPath $aapt -ApkPath $buildInputApk
    if ($effectiveMinSdk -ne $expectedEffectiveMinSdk) {
        throw "Built APK effective minSdk drifted from the selected flavor contract: expected $expectedEffectiveMinSdk, actual $effectiveMinSdk."
    }

    # The packed game may itself contain uncompressed .so files, and Android 15's
    # verifier applies the 16 KiB page-alignment rule to every stored .so entry,
    # not only lib/<abi>.  Gradle aligns its own native libraries but does not
    # page-align arbitrary game assets.  Build, align, sign, and verify only in a
    # private same-volume transaction directory; the public targets are replaced
    # only after every signature and ZIP/runtime check passes.
    $publicationRoot = Join-Path $OutputDirectory (".direct-apk-publish-{0}" -f [guid]::NewGuid().ToString('N'))
    New-Item -ItemType Directory -Path $publicationRoot -ErrorAction Stop | Out-Null
    $alignedApk = Join-Path $publicationRoot 'aligned.apk'
    $candidateApk = Join-Path $publicationRoot 'validated.apk'
    $candidateManifest = Join-Path $publicationRoot 'manifest.json'
    $candidateAuthority = Join-Path $publicationRoot 'authority.json'
    Copy-Item -LiteralPath $manifestPath -Destination $candidateManifest -ErrorAction Stop

    $alignmentResult = Invoke-CapturedAndroidTool -FilePath $zipalign -Arguments @(
        '-f', '-P', '16', '4', $buildInputApk, $alignedApk
    )
    if ($alignmentResult.ExitCode -ne 0) {
        $tail = @($alignmentResult.Lines | Select-Object -Last 6) -join [Environment]::NewLine
        throw "APK 16 KiB zip alignment failed ($($alignmentResult.ExitCode)).`n$tail"
    }

    if ($BuildType -eq 'Release') {
        $signingMode = 'release-keystore'
        $signingKeystore = $releaseSigningConfiguration.KeystorePath
        $signingKeyAlias = $releaseSigningConfiguration.KeyAlias
        $storePasswordEnvironmentVariable = $releaseSigningConfiguration.StorePasswordEnvironmentVariable
        $keyPasswordEnvironmentVariable = $releaseSigningConfiguration.KeyPasswordEnvironmentVariable
        $previousDebugStorePassword = $null
    } else {
        $signingMode = 'debug-certificate'
        $signingKeystore = Join-Path ([Environment]::GetFolderPath('UserProfile')) '.android\debug.keystore'
        if (-not (Test-Path -LiteralPath $signingKeystore -PathType Leaf)) {
            throw "Android debug keystore is unavailable: $signingKeystore"
        }
        $signingKeyAlias = 'androiddebugkey'
        $storePasswordEnvironmentVariable = 'GAMELAUCHER_DEBUG_KEYSTORE_PASSWORD'
        $keyPasswordEnvironmentVariable = 'GAMELAUCHER_DEBUG_KEYSTORE_PASSWORD'
        $previousDebugStorePassword = $env:GAMELAUCHER_DEBUG_KEYSTORE_PASSWORD
    }
    try {
        if ($BuildType -ne 'Release') {
            $env:GAMELAUCHER_DEBUG_KEYSTORE_PASSWORD = 'android'
        }
        $signingPolicy = Invoke-DirectApkSigning `
            -ApkSignerPath $apksigner `
            -InputApkPath $alignedApk `
            -OutputApkPath $candidateApk `
            -KeystorePath $signingKeystore `
            -KeyAlias $signingKeyAlias `
            -StorePasswordEnvironmentVariable $storePasswordEnvironmentVariable `
            -KeyPasswordEnvironmentVariable $keyPasswordEnvironmentVariable `
            -EffectiveMinSdk $effectiveMinSdk
    } finally {
        if ($BuildType -ne 'Release') {
            $env:GAMELAUCHER_DEBUG_KEYSTORE_PASSWORD = $previousDebugStorePassword
        }
    }
    $alignmentVerification = Invoke-CapturedAndroidTool -FilePath $zipalign -Arguments @('-c', '-P', '16', '4', $candidateApk)
    if ($alignmentVerification.ExitCode -ne 0) { throw 'APK 16 KiB zip alignment verification failed.' }
    $signatureEvidence = Assert-DirectApkSignatureContract `
        -ApkSignerPath $apksigner `
        -ApkPath $candidateApk `
        -EffectiveMinSdk $effectiveMinSdk
    if ($isArm64 -and $runtimeContract.Kind -eq 'Box64X86_64Glibc') {
        Assert-DirectApkGlibcBox64 -ApkPath $candidateApk -ApplicationId $ApplicationId
    }
    $candidateApkSize = [long](Get-Item -LiteralPath $candidateApk).Length
    if ($MaximumApkSizeBytes -gt 0 -and $candidateApkSize -gt $MaximumApkSizeBytes) {
        throw "Direct APK exceeds the requested size budget: actual=$candidateApkSize max=$MaximumApkSizeBytes"
    }

    $verifyModule = Join-Path $PSScriptRoot 'direct_apk_verifier.py'
    $verifyScript = $zipNameModuleSource + [Environment]::NewLine + (Get-Content -LiteralPath $verifyModule -Raw -Encoding UTF8)
    $verifyScriptPath = Join-Path $stagingRoot 'verify-apk-runtime.py'
    [IO.File]::WriteAllText($verifyScriptPath, $verifyScript, [Text.UTF8Encoding]::new($false))
    $verifyArguments = @($verifyScriptPath, $candidateApk, $abi, $startRelative, $RuntimeProfile, $TemplateMode.IsPresent.ToString().ToLowerInvariant(), $zstdPath)
    if ($previousManifestAsset) { $verifyArguments += $previousManifestAsset }
    $zipVerifyResult = Invoke-CapturedAndroidTool `
        -FilePath $pythonPath `
        -Arguments $verifyArguments
    if ($zipVerifyResult.ExitCode -ne 0) {
        throw "APK ZIP/runtime chain verification failed (exit=$($zipVerifyResult.ExitCode)).`n$($zipVerifyResult.StdErr)"
    }
    $zipEvidence = $zipVerifyResult.StdOut.Trim()
    $zipEvidenceObject = $zipEvidence | ConvertFrom-Json
    $gameAssetCompressionEvidence = $zipEvidenceObject.gameAssetCompression
    if ($null -eq $gameAssetCompressionEvidence -or
        [string]$gameAssetCompressionEvidence.policy -ne $GameAssetCompression) {
        throw 'APK compression evidence does not match the requested game asset policy.'
    }

    $duplicateResourceEvidence = if ($null -eq $duplicateResources) {
        [ordered]@{
            schema = 'gamelaucher.duplicate-resource-package/v1'
            enabled = $false
            groupCount = 0
            originalPathCount = 0
            canonicalPathCount = 0
            aliasPathCount = 0
            aliases = @()
        }
    } else {
        [ordered]@{
            schema = 'gamelaucher.duplicate-resource-package/v1'
            enabled = $duplicateResources.AliasCount -gt 0
            manifestPath = $duplicateResources.Path
            groupCount = $duplicateResources.Groups.Count
            originalPathCount = $duplicateResources.OriginalPaths.Count
            canonicalPathCount = $duplicateResources.Groups.Count
            aliasPathCount = $duplicateResources.AliasCount
            aliases = @(
                $duplicateResources.AliasByPath.Keys |
                    Sort-Object |
                    ForEach-Object {
                        [ordered]@{ path = [string]$_; aliasOf = [string]$duplicateResources.AliasByPath[$_] }
                    }
            )
        }
    }
    $authority = [ordered]@{
        schema = if ($TemplateMode) { 'gamelaucher.launcher-owned-windows-template/v1' } else { 'gamelaucher.launcher-owned-windows-package/v1' }
        schemaVersion = 1
        result = 'pass'
        artifact = [IO.Path]::GetFullPath($outputApk)
        artifactSizeBytes = $candidateApkSize
        artifactSha256 = (Get-FileHash -LiteralPath $candidateApk -Algorithm SHA256).Hash
        packagedManifest = [IO.Path]::GetFullPath($outputManifest)
        applicationId = $ApplicationId
        gameName = $GameName
        startFile = $startRelative
        flavor = $Flavor
        androidApiFlavor = $gradleFlavor.ToLowerInvariant()
        buildType = $BuildType
        androidBuildRoot = $androidBuildRoot
        gradleBuildRoot = $gradleBuildRoot
        signing = [ordered]@{
            mode = $signingMode
            passwordSource = 'process-environment'
            propertiesEnvironmentVariable = if ($BuildType -eq 'Release') { 'GAMELAUCHER_PACKED_ANDROID_SIGNING_PROPERTIES' } else { 'not-applicable' }
            storePasswordEnvironmentVariable = $storePasswordEnvironmentVariable
            keyPasswordEnvironmentVariable = $keyPasswordEnvironmentVariable
            gradleAndRepairSignerShareConfiguration = $true
            reSignAfterZipRepair = $true
        }
        runtimeProfile = $RuntimeProfile
        gameAssetCompression = $gameAssetCompressionEvidence
        gameAssetStoredFallback = $payloadRestoreEvidence
        maximumApkSizeBytes = $MaximumApkSizeBytes
        apkSizeBudgetResult = if ($MaximumApkSizeBytes -eq 0 -or $candidateApkSize -le $MaximumApkSizeBytes) { 'pass' } else { 'fail' }
        androidAbi = $abi
        minSdk = $effectiveMinSdk
        requestedMinSdk = $requestedMinSdk
        targetSdk = $TargetSdk
        orientation = $Orientation
        sourceGameFiles = if ($TemplateMode) { 0 } else { $sourceFileCount }
        sourceGameBytes = if ($TemplateMode) { 0L } else { $sourceGameBytes }
        packedGameFiles = $manifestFiles.Count
        physicalGameFiles = $physicalManifestByPath.Count
        packedGameBytes = $logicalTotalSize
        physicalGameBytes = $totalSize
        packageFormat = $packageFormat
        duplicateResources = $duplicateResourceEvidence
        gameClosure = if ($null -eq $gameClosure) {
            [ordered]@{ schema = 'none'; selectionMode = 'complete-source-tree' }
        } else {
            [ordered]@{
                schema = 'gamelaucher.windows-game-closure/v1'
                manifestSha256 = $gameClosure.Sha256
                selectionMode = 'exact-allow-list'
                includeFiles = @($gameClosure.Document.includeFiles)
                includeDirectories = @($gameClosure.Document.includeDirectories)
                prunedFiles = $prunedGameEntries.Count
                prunedBytes = $prunedGameBytes
                prunedEntries = @($prunedGameEntries)
            }
        }
        templateContainsGamePayload = -not $TemplateMode.IsPresent
        templateMode = $TemplateMode.IsPresent
        zipUnicodeNameRepair = $zipUnicodeNameRepair
        nativePayloadOptimization = $nativePayloadOptimization
        releaseOptimization = $releaseOptimization
        installAndLaunchPerformanceContract = [ordered]@{
            maximumColdInstallAndPrefixSeconds = 60
            maximumPreservedDataLaunchToInteractiveSeconds = 60
            requiredPreservedDataRuns = 5
            gameAssetZipMethod = "policy=$($gameAssetCompressionEvidence.policy); stored=$($gameAssetCompressionEvidence.storedEntries); deflated=$($gameAssetCompressionEvidence.deflatedEntries)"
            runtimeArchiveAlgorithms = @('xz-level-6', 'zstd-level-19')
            compressionTradeoff = 'runtime algorithms unchanged from the verified generic Full bundle; no slower maximum compression mode'
            physicalTimingVerified = $false
        }
        runtimeDelivery = [string]$runtime.runtimeDelivery
        runtimeEmulator = [string]$runtime.emulator
        runtimeWineVersion = [string]$runtime.wineVersion
        glibcBox64ExecutableAuthority = $glibcBox64Authority
        modernRuntimeKind = if ($isArm64) { [string]$runtimeContract.Kind } else { 'not-applicable' }
        nativeClosureSchema = if ($isModernX64) { 'gamelaucher.modern-x64-native-closure/v1' } elseif ($isArm64) { 'not-applicable' } else { 'gamelaucher.legacy-armv7-native-closure/v1' }
        nativeClosureLibraries = if ($isModernX64) { @(Get-ModernX64NativeLibraryNames) } elseif ($isArm64) { @() } else {
            @(Get-RequiredLegacyArmv7NativeLibraryNames `
                -DisplayRenderer ([string]$runtime.displayRenderer) `
                -GraphicsDriver ([string]$runtime.graphicsDriver) `
                -AudioDriver ([string]$runtime.audioDriver))
        }
        excludedNativeLibraries = @($excludedNativeLibraryNames)
        nativeDependencyClosure = @($nativeDependencyClosureEvidence)
        runtimeChain = if ($isModernX64) {
            'Windows x86/i386 -> x86_64 Proton/Wine WoW64 -> native x86_64 Android Bionic'
        } elseif ($isArm64) {
            "Windows x86/i386 -> x86_64 Proton/Wine WoW64 -> Box64 $($runtime.containerVariant) -> arm64 Android"
        } else {
            'Windows i386 -> Wine32 -> Box86 ARM dynarec -> armeabi-v7a Android'
        }
        firstInstall = 'streaming AssetManager copy with per-file SHA-256 and atomic swap'
        signatureVerified = $true
        signatureSchemes = [ordered]@{
            v1Required = [bool]$signingPolicy.V1Enabled
            v1Verified = [bool]$signatureEvidence.V1Verified
            v2Verified = [bool]$signatureEvidence.V2Verified
            v3Verified = [bool]$signatureEvidence.V3Verified
        }
        publication = 'private-same-volume-transaction; validate-before-atomic-replace; rollback-on-failure'
        zipStaticEvidence = ($zipEvidence | Out-String).Trim()
        physicalRuntimeVerified = $false
        physicalRuntimeClaim = 'not performed by this build script; separate ADB/UI verification is mandatory'
        builtAt = (Get-Date).ToString('o')
    }
    if ($TemplateMode) {
        $authority['sourceApkSha256'] = [string]$authority.artifactSha256
        $authority['templateReplacementContract'] = 'replace manifest.json and the complete game/ subtree; keep signed bundled runtime and single ABI'
        $authority['templateContainsGamePayload'] = $false
    }
    $authorityJson = $authority | ConvertTo-Json -Depth 8
    $authorityJson | Set-Content -LiteralPath $candidateAuthority -Encoding utf8
    Publish-ValidatedArtifactSet -TransactionDirectory $publicationRoot -Artifacts @(
        [pscustomobject]@{ CandidatePath = $candidateManifest; TargetPath = $outputManifest },
        [pscustomobject]@{ CandidatePath = $candidateAuthority; TargetPath = $authorityPath },
        [pscustomobject]@{ CandidatePath = $candidateApk; TargetPath = $outputApk }
    )
    $publicationCommitted = $true
    $authorityJson
    Write-Host "artifact=$outputApk"
    Write-Host "manifest=$outputManifest"
    Write-Host "authority=$authorityPath"
} finally {
    if (-not [string]::IsNullOrWhiteSpace($publicationRoot) -and (Test-Path -LiteralPath $publicationRoot -PathType Container)) {
        $resolvedPublication = (Resolve-Path -LiteralPath $publicationRoot).Path
        $outputPrefix = [IO.Path]::GetFullPath($OutputDirectory).TrimEnd('\', '/') + [IO.Path]::DirectorySeparatorChar
        if (-not ($resolvedPublication + [IO.Path]::DirectorySeparatorChar).StartsWith($outputPrefix, [StringComparison]::OrdinalIgnoreCase)) {
            throw "Refusing to remove unexpected publication transaction path: $resolvedPublication"
        }
        $rollbackBackups = @(Get-ChildItem -LiteralPath $resolvedPublication -Filter 'rollback-*.bak' -File -ErrorAction SilentlyContinue)
        if (-not $publicationCommitted -and $rollbackBackups.Count -gt 0) {
            Get-ChildItem -LiteralPath $resolvedPublication -Force |
                Where-Object { $_.Name -notlike 'rollback-*.bak' } |
                Remove-Item -Recurse -Force -ErrorAction SilentlyContinue
            Write-Warning "Publication rollback recovery files were preserved after an incomplete rollback: $resolvedPublication"
        } else {
            Remove-Item -LiteralPath $resolvedPublication -Recurse -Force
        }
    }
    if ($KeepStaging) {
        Write-Host "staging=$stagingRoot"
        Write-Host "gradle_build_root=$gradleBuildRoot"
    } elseif (Test-Path -LiteralPath $stagingRoot) {
        $resolvedStaging = (Resolve-Path -LiteralPath $stagingRoot).Path
        $allowedRoot = [IO.Path]::GetFullPath($packageBuildRoot).TrimEnd('\', '/') + [IO.Path]::DirectorySeparatorChar
        if (-not ($resolvedStaging + [IO.Path]::DirectorySeparatorChar).StartsWith($allowedRoot, [StringComparison]::OrdinalIgnoreCase)) {
            throw "Refusing to remove unexpected staging path: $resolvedStaging"
        }
        Remove-Item -LiteralPath $resolvedStaging -Recurse -Force
    }
}
