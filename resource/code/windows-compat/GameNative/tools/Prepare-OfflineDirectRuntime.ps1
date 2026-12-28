[CmdletBinding()]
param(
    [Parameter(Mandatory)][ValidateSet('ModernArm64', 'LegacyArmv7')][string]$Flavor,
    [ValidateSet('Box64X86_64')][string]$ModernRuntimeKind = 'Box64X86_64',
        [ValidateSet('Bionic', 'Glibc')][string]$ModernContainerVariant = 'Bionic',
    [ValidateSet('All', 'Virgl', 'SystemVulkan')][string]$LegacyGraphicsProfile = 'All',

    [string]$OutputDirectory = '',
    [string]$CacheDirectory = '',
    [string]$LockPath = '',
    [switch]$OfflineOnly,
    [switch]$WriteLock,
    [switch]$RequireLock
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

$gameNativeRoot = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..')).Path
$workspaceRoot = (Resolve-Path -LiteralPath (Join-Path $gameNativeRoot '..\..\..\..')).Path
$mainAssets = Join-Path $gameNativeRoot 'app\src\main\assets'
$legacyAssets = Join-Path $gameNativeRoot 'app\src\legacy\assets'

if ([string]::IsNullOrWhiteSpace($CacheDirectory)) {
    $CacheDirectory = Join-Path $workspaceRoot 'release\gamenative_runtime\offline-cache'
}
if ([string]::IsNullOrWhiteSpace($OutputDirectory)) {
    $bundleName = if ($Flavor -eq 'ModernArm64') {
        if ($ModernContainerVariant -eq 'Glibc') {
            'modernarm64-box64-x86_64-glibc'
        } else {
            'modernarm64-box64-x86_64'
        }
    } else {
        $Flavor.ToLowerInvariant()
    }
    $OutputDirectory = Join-Path $workspaceRoot "release\gamenative_runtime\offline-bundles\$bundleName"
}
if ([string]::IsNullOrWhiteSpace($LockPath)) {
    $LockPath = Join-Path $PSScriptRoot 'offline-direct-runtime-lock.json'
}
New-Item -ItemType Directory -Force -Path $CacheDirectory, $OutputDirectory | Out-Null
$CacheDirectory = (Resolve-Path -LiteralPath $CacheDirectory).Path
$OutputDirectory = (Resolve-Path -LiteralPath $OutputDirectory).Path

function New-LocalSpec {
    param(
        [Parameter(Mandatory)][string]$AssetPath,
        [Parameter(Mandatory)][string]$Source,
        [string]$LockAssetPath = ''
    )
    [pscustomobject]@{
        AssetPath = $AssetPath
        LockAssetPath = if ($LockAssetPath) { $LockAssetPath } else { $AssetPath }
        Source = $Source
        Urls = @()
    }
}

function New-RemoteSpec {
    param([Parameter(Mandatory)][string]$AssetPath, [Parameter(Mandatory)][string]$RemoteName)
    [pscustomobject]@{
        AssetPath = $AssetPath
        LockAssetPath = $AssetPath
        Source = ''
        Urls = @(
            "https://downloads.gamenative.app/$RemoteName",
            "https://pub-9fcd5294bd0d4b85a9d73615bf98f3b5.r2.dev/$RemoteName"
        )
    }
}

function Get-CommonSpecs {
    @(
        (New-LocalSpec 'container_files_download.json' (Join-Path $mainAssets 'container_files_download.json')),
        (New-LocalSpec 'graphics_driver_download.json' (Join-Path $mainAssets 'graphics_driver_download.json')),
        (New-LocalSpec 'dxwrapper_download.json' (Join-Path $mainAssets 'dxwrapper_download.json')),
        (New-LocalSpec 'wincomponents_download.json' (Join-Path $mainAssets 'wincomponents_download.json')),
        (New-LocalSpec 'common_dlls.json' (Join-Path $mainAssets 'common_dlls.json')),
        (New-LocalSpec 'gpu_cards.json' (Join-Path $mainAssets 'gpu_cards.json')),
        (New-LocalSpec 'wine_debug_channels.json' (Join-Path $mainAssets 'wine_debug_channels.json')),
        (New-LocalSpec 'wine_startmenu.json' (Join-Path $mainAssets 'wine_startmenu.json')),
        (New-LocalSpec 'redirect.tzst' (Join-Path $mainAssets 'redirect.tzst')),
        (New-LocalSpec 'pulseaudio-gamenative-20260612.tzst' (Join-Path $mainAssets 'pulseaudio-gamenative-20260612.tzst')),
        (New-LocalSpec 'container_pattern_common.tzst' (Join-Path $legacyAssets 'container_pattern_common.tzst')),
        (New-LocalSpec 'extras.tzst' (Join-Path $legacyAssets 'extras.tzst')),
        (New-LocalSpec 'wincomponents/direct3d.tzst' (Join-Path $legacyAssets 'wincomponents\direct3d.tzst')),
        (New-LocalSpec 'wincomponents/directsound.tzst' (Join-Path $legacyAssets 'wincomponents\directsound.tzst')),
        (New-LocalSpec 'wincomponents/directmusic.tzst' (Join-Path $legacyAssets 'wincomponents\directmusic.tzst')),
        (New-LocalSpec 'wincomponents/directshow.tzst' (Join-Path $legacyAssets 'wincomponents\directshow.tzst')),
        (New-LocalSpec 'wincomponents/directplay.tzst' (Join-Path $legacyAssets 'wincomponents\directplay.tzst')),
        (New-LocalSpec 'wincomponents/opengl.tzst' (Join-Path $legacyAssets 'wincomponents\opengl.tzst')),
        (New-LocalSpec 'wincomponents/xaudio.tzst' (Join-Path $legacyAssets 'wincomponents\xaudio.tzst')),
        (New-LocalSpec 'wincomponents/vcrun2010.tzst' (Join-Path $legacyAssets 'wincomponents\vcrun2010.tzst')),
        (New-LocalSpec 'wincomponents/wmdecoder.tzst' (Join-Path $legacyAssets 'wincomponents\wmdecoder.tzst')),
        (New-RemoteSpec 'experimental-drm-20260116.tzst' 'experimental-drm-20260116.tzst')
    )
}

function Get-LegacyDxWrapperSpecs {
    $catalogPath = Join-Path $mainAssets 'dxwrapper_download.json'
    if (-not (Test-Path -LiteralPath $catalogPath -PathType Leaf)) {
        throw "Legacy DX wrapper catalog is missing: $catalogPath"
    }
    try {
        $catalog = Get-Content -LiteralPath $catalogPath -Raw -Encoding utf8 | ConvertFrom-Json
    } catch {
        throw "Legacy DX wrapper catalog is invalid JSON: $catalogPath"
    }
    $specs = [Collections.Generic.List[object]]::new()
    $seen = [Collections.Generic.HashSet[string]]::new([StringComparer]::OrdinalIgnoreCase)
    foreach ($component in @($catalog.components)) {
        $name = [string]$component.name
        if ($name -notmatch '^[A-Za-z0-9][A-Za-z0-9._-]{0,95}\.tzst$' -or -not $seen.Add($name)) {
            throw "Legacy DX wrapper catalog contains an invalid or duplicate archive name: $name"
        }
        $assetPath = "dxwrapper/$name"
        $legacySource = Join-Path $legacyAssets ("dxwrapper\" + $name)
        $mainSource = Join-Path $mainAssets ("dxwrapper\" + $name)
        if (Test-Path -LiteralPath $legacySource -PathType Leaf) {
            $specs.Add((New-LocalSpec $assetPath $legacySource))
        } elseif (Test-Path -LiteralPath $mainSource -PathType Leaf) {
            $specs.Add((New-LocalSpec $assetPath $mainSource))
        } else {
            $specs.Add((New-RemoteSpec $assetPath $assetPath))
        }
    }
    if ($specs.Count -lt 1) {
        throw 'Legacy DX wrapper catalog contains no components.'
    }
    return @($specs)
}

function Get-FlavorSpecs {

    if ($Flavor -eq 'ModernArm64') {
        $imageFsSpec = if ($ModernContainerVariant -eq 'Glibc') {
            New-RemoteSpec 'imagefs_gamenative.txz' 'imagefs_gamenative.txz'
        } else {
            New-RemoteSpec 'imagefs_bionic.txz' 'imagefs_bionic.txz'
        }
        $box64Spec = if ($ModernContainerVariant -eq 'Glibc') {
            New-LocalSpec 'box86_64/box64-0.3.6.tzst' (Join-Path $mainAssets 'box86_64\box64-0.3.6.tzst')
        } else {
            New-LocalSpec 'box86_64/box64-0.4.3-bionic.tzst' (Join-Path $mainAssets 'box86_64\box64-0.4.3-bionic.tzst')
        }
        $specs = @(
            $imageFsSpec,
            (New-LocalSpec 'box64_env_vars.json' (Join-Path $mainAssets 'box64_env_vars.json')),
            $box64Spec,
            (New-LocalSpec 'graphics_driver/wrapper-v2.tzst' (Join-Path $legacyAssets 'graphics_driver\wrapper-v2.tzst')),
            (New-LocalSpec 'graphics_driver/wrapper-leegao.tzst' (Join-Path $legacyAssets 'graphics_driver\wrapper-leegao.tzst')),
            (New-LocalSpec 'graphics_driver/extra_libs.tzst' (Join-Path $legacyAssets 'graphics_driver\extra_libs.tzst')),
            (New-LocalSpec 'graphics_driver/zink_dlls.tzst' (Join-Path $legacyAssets 'graphics_driver\zink_dlls.tzst')),
            (New-LocalSpec 'graphics_driver/virgl-23.1.9-arm64.tzst' (Join-Path $gameNativeRoot 'app\src\modern\assets\graphics_driver\virgl-23.1.9-arm64.tzst')),
            (New-LocalSpec 'graphics_driver/virgl-23.1.9-arm64-provenance.json' (Join-Path $gameNativeRoot 'app\src\modern\assets\graphics_driver\virgl-23.1.9-arm64-provenance.json')),
            (New-LocalSpec 'licenses/Mesa-23.1.9-license.rst' (Join-Path $legacyAssets 'licenses\Mesa-23.1.9-license.rst')),
            (New-RemoteSpec 'dxwrapper/dxvk-2.7.1.tzst' 'dxwrapper/dxvk-2.7.1.tzst'),
            (New-LocalSpec 'dxwrapper/d8vk-1.0.tzst' (Join-Path $legacyAssets 'dxwrapper\d8vk-1.0.tzst'))
        )
        if ($ModernContainerVariant -ne 'Glibc') {
            $specs += @(
                (New-RemoteSpec 'proton-10.0-gamelauncher-modern-x86_64.txz' 'proton-10.0-gamelauncher-modern-x86_64.txz'),
                (New-LocalSpec 'proton-10.0-gamelauncher-modern-x86_64_container_pattern.tzst' (Join-Path $legacyAssets 'proton-10.0-gamelauncher-modern-x86_64_container_pattern.tzst')),
                (New-LocalSpec 'x86_64_input_dlls.tzst' (Join-Path $mainAssets 'x86_64_input_dlls.tzst'))
            )
        } else {
            $specs += New-LocalSpec `
                'container_pattern_gamenative.tzst' `
                (Join-Path $legacyAssets 'container_pattern_gamenative.tzst') `
                'container_pattern_gamenative_x86_64.tzst'
        }
        return $specs
    }
    $wine32Archive = Join-Path $workspaceRoot 'release\gamenative_runtime\download-cache\wine-9.2-x86.tar.xz'
    $legacySpecs = @(
        (New-RemoteSpec 'imagefs_gamenative.txz' 'imagefs_gamenative.txz'),
        (New-RemoteSpec 'imagefs_patches_gamenative.tzst' 'imagefs_patches_gamenative.tzst'),
        (New-LocalSpec 'wine/wine-9.2-x86.txz' $wine32Archive),
                (New-LocalSpec 'container_pattern_gamenative_win32.tzst' (Join-Path $legacyAssets 'container_pattern_gamenative_win32.tzst')),
        (New-LocalSpec 'x86_64_input_dlls.tzst' (Join-Path $mainAssets 'x86_64_input_dlls.tzst')),
        (New-LocalSpec 'box86_env_vars.json' (Join-Path $mainAssets 'box86_env_vars.json')),
        (New-LocalSpec 'box86_64/box86-0.3.9.tzst' (Join-Path $mainAssets 'box86_64\box86-0.3.9.tzst')),
        (New-LocalSpec 'graphics_driver/virgl-23.1.9.tzst' (Join-Path $legacyAssets 'graphics_driver\virgl-23.1.9.tzst')),
        (New-LocalSpec 'graphics_driver/virgl-23.1.9-provenance.json' (Join-Path $legacyAssets 'graphics_driver\virgl-23.1.9-provenance.json')),
        (New-LocalSpec 'licenses/Mesa-23.1.9-license.rst' (Join-Path $legacyAssets 'licenses\Mesa-23.1.9-license.rst')),
        (New-LocalSpec 'licenses/ARMv7-XFont-Closure-Licenses.txt' (Join-Path $legacyAssets 'licenses\ARMv7-XFont-Closure-Licenses.txt')),
        (New-LocalSpec 'licenses/ARMv7-Audio-XRandR-Closure-Licenses.txt' (Join-Path $legacyAssets 'licenses\ARMv7-Audio-XRandR-Closure-Licenses.txt'))
    )
        if ($LegacyGraphicsProfile -eq 'SystemVulkan') {
        $legacySpecs = @($legacySpecs | Where-Object {
                [string]$_.AssetPath -notin @(
                    'graphics_driver/virgl-23.1.9.tzst',
                    'graphics_driver/virgl-23.1.9-provenance.json',
                    'licenses/Mesa-23.1.9-license.rst'
                )
            })
    }
    return @($legacySpecs) + @(Get-LegacyDxWrapperSpecs)

}

function Get-LockEntries {
    if (-not (Test-Path -LiteralPath $LockPath -PathType Leaf)) { return @{} }
    $document = Get-Content -LiteralPath $LockPath -Raw -Encoding utf8 | ConvertFrom-Json
    $result = @{}
    foreach ($entry in @($document.artifacts)) {
        $result[[string]$entry.assetPath] = $entry
    }
    return $result
}

function Get-NativeLockEntries {
    if (-not (Test-Path -LiteralPath $LockPath -PathType Leaf)) { return @{} }
    $document = Get-Content -LiteralPath $LockPath -Raw -Encoding utf8 | ConvertFrom-Json
    $result = @{}
    if ($null -eq $document.PSObject.Properties['nativeArtifacts']) { return $result }
    foreach ($entry in @($document.nativeArtifacts)) {
        $result[[string]$entry.path] = $entry
    }
    return $result
}

function Invoke-NativeCapture {
    param(
        [Parameter(Mandatory)][string]$FilePath,
        [string[]]$ArgumentList = @()
    )
    $command = Get-Command $FilePath -ErrorAction Stop
    $resolved = if ($command.Source) { $command.Source } else { $command.Path }
    if ([string]::IsNullOrWhiteSpace($resolved)) { throw "Unable to resolve native executable: $FilePath" }
    $startInfo = [Diagnostics.ProcessStartInfo]::new()
    $startInfo.FileName = $resolved
    $startInfo.WorkingDirectory = (Get-Location).Path
    $startInfo.UseShellExecute = $false
    $startInfo.CreateNoWindow = $true
    $startInfo.RedirectStandardOutput = $true
    $startInfo.RedirectStandardError = $true
    foreach ($argument in @($ArgumentList)) { [void]$startInfo.ArgumentList.Add([string]$argument) }
    $process = [Diagnostics.Process]::new()
    $process.StartInfo = $startInfo
    try {
        if (-not $process.Start()) { throw "Unable to start native executable: $FilePath" }
        $stdoutTask = $process.StandardOutput.ReadToEndAsync()
        $stderrTask = $process.StandardError.ReadToEndAsync()
        $process.WaitForExit()
        return [pscustomobject]@{
            ExitCode = $process.ExitCode
            StdOut = $stdoutTask.GetAwaiter().GetResult()
            StdErr = $stderrTask.GetAwaiter().GetResult()
        }
    } finally {
        $process.Dispose()
    }
}

function Get-NativeOutputLines {
    param([Parameter(Mandatory)]$Result)
    return @($Result.StdOut -split "`r?`n" | Where-Object { $_ -ne '' })
}

function Get-CachePath {
    param([Parameter(Mandatory)][string]$AssetPath)
    Join-Path $CacheDirectory ($AssetPath -replace '/', [IO.Path]::DirectorySeparatorChar)
}

function Invoke-AtomicDownload {
    param([Parameter(Mandatory)][object]$Spec, [Parameter(Mandatory)][string]$Destination)
    if ($OfflineOnly) { throw "Offline cache miss: $($Spec.AssetPath)" }
    $curl = Get-Command curl.exe -ErrorAction Stop
    New-Item -ItemType Directory -Force -Path (Split-Path -Parent $Destination) | Out-Null
    $partial = "$Destination.part"
    $errors = [Collections.Generic.List[string]]::new()
    foreach ($url in @($Spec.Urls)) {
        $downloadResult = Invoke-NativeCapture -FilePath $curl.Source -ArgumentList @(
            '--fail', '--location', '--retry', '4', '--retry-delay', '2',
            '--connect-timeout', '20', '--continue-at', '-', '--output', $partial, $url
        )
        if ($downloadResult.ExitCode -eq 0 -and (Test-Path -LiteralPath $partial -PathType Leaf) -and (Get-Item -LiteralPath $partial).Length -gt 0) {
            Move-Item -LiteralPath $partial -Destination $Destination -Force
            return $url
        }
        $errors.Add("$url exit=$($downloadResult.ExitCode)")
    }
    if (Test-Path -LiteralPath $partial) { Remove-Item -LiteralPath $partial -Force }
    throw "Runtime download failed for $($Spec.AssetPath): $($errors -join '; ')"
}

function Copy-OrLink {
    param([Parameter(Mandatory)][string]$Source, [Parameter(Mandatory)][string]$Destination)
    New-Item -ItemType Directory -Force -Path (Split-Path -Parent $Destination) | Out-Null
    if (Test-Path -LiteralPath $Destination) { Remove-Item -LiteralPath $Destination -Force }
    try {
        New-Item -ItemType HardLink -Path $Destination -Target $Source -ErrorAction Stop | Out-Null
    } catch {
        Copy-Item -LiteralPath $Source -Destination $Destination -Force
    }
}

function Assert-ArchiveReadable {
    param([Parameter(Mandatory)][string]$Path)
    $extension = [IO.Path]::GetExtension($Path).ToLowerInvariant()
    if ($extension -notin @('.txz', '.tzst')) { return 0 }
    $tar = Get-TarExecutable
    $result = Invoke-NativeCapture -FilePath $tar -ArgumentList @('-tf', $Path)
    $count = @(Get-NativeOutputLines -Result $result).Count
    if ($result.ExitCode -ne 0 -or $count -le 0) { throw "Archive integrity/listing failed: $Path" }
    return $count
}

function Test-SameDirectoryIdentity {
    param(
        [Parameter(Mandatory)][string]$ExpectedDirectory,
        [Parameter(Mandatory)][string]$CandidateDirectory
    )

    $expected = [IO.Path]::GetFullPath($ExpectedDirectory).TrimEnd('\', '/')
    $candidate = [IO.Path]::GetFullPath($CandidateDirectory).TrimEnd('\', '/')
    if ($expected.Equals($candidate, [StringComparison]::OrdinalIgnoreCase)) { return $true }
    if (-not (Test-Path -LiteralPath $expected -PathType Container) -or
        -not (Test-Path -LiteralPath $candidate -PathType Container)) { return $false }

    # Windows tools may surface the same directory through an 8.3 alias. Prove physical
    # identity with an unpredictable sentinel instead of weakening the deletion boundary to a
    # string prefix that could accept a sibling path.
    $sentinelName = '.gamelaucher-directory-identity-' + [guid]::NewGuid().ToString('N') + '.tmp'
    $expectedSentinel = Join-Path $expected $sentinelName
    $candidateSentinel = Join-Path $candidate $sentinelName
    try {
        [IO.File]::WriteAllText($expectedSentinel, $sentinelName, [Text.Encoding]::ASCII)
        return (Test-Path -LiteralPath $candidateSentinel -PathType Leaf) -and
            [IO.File]::ReadAllText($candidateSentinel, [Text.Encoding]::ASCII).Equals(
                $sentinelName,
                [StringComparison]::Ordinal
            )
    } finally {
        if (Test-Path -LiteralPath $expectedSentinel -PathType Leaf) {
            Remove-Item -LiteralPath $expectedSentinel -Force
        }
    }
}

function Get-ElfIdentityFromArchive {
    param(
        [Parameter(Mandatory)][string]$ArchivePath,
        [Parameter(Mandatory)][string]$EntryPath
    )
    $tar = Get-TarExecutable
    $probeRoot = Join-Path $env:TEMP ('gamelaucher-elf-probe-' + [guid]::NewGuid().ToString('N'))
    New-Item -ItemType Directory -Force -Path $probeRoot | Out-Null
    try {
        $extractResult = Invoke-NativeCapture -FilePath $tar -ArgumentList @('-xf', $ArchivePath, '-C', $probeRoot, $EntryPath)
        if ($extractResult.ExitCode -ne 0) { throw "Archive entry extraction failed: $EntryPath" }
        $probe = Join-Path $probeRoot ($EntryPath -replace '/', [IO.Path]::DirectorySeparatorChar)
        if (-not (Test-Path -LiteralPath $probe -PathType Leaf)) { throw "Archive entry missing: $EntryPath" }
        $stream = [IO.File]::OpenRead($probe)
        try {
            $header = [byte[]]::new(20)
            if ($stream.Read($header, 0, $header.Length) -ne $header.Length -or
                $header[0] -ne 0x7f -or $header[1] -ne 0x45 -or $header[2] -ne 0x4c -or $header[3] -ne 0x46) {
                throw "Archive entry is not ELF: $EntryPath"
            }
            $littleEndian = $header[5] -eq 1
            $machine = if ($littleEndian) {
                [int]$header[18] -bor ([int]$header[19] -shl 8)
            } else {
                ([int]$header[18] -shl 8) -bor [int]$header[19]
            }
            return [ordered]@{ entryPath = $EntryPath; elfClass = [int]$header[4]; machine = $machine }
        } finally {
            $stream.Dispose()
        }
    } finally {
        if (Test-Path -LiteralPath $probeRoot -PathType Container) {
            $resolvedProbe = (Resolve-Path -LiteralPath $probeRoot).Path
            $probeItem = Get-Item -LiteralPath $resolvedProbe
            if ($probeItem.Name -notmatch '^gamelaucher-elf-probe-[0-9a-f]{32}$' -or
                -not (Test-SameDirectoryIdentity -ExpectedDirectory $env:TEMP -CandidateDirectory $probeItem.Parent.FullName)) {
                throw "Refusing to remove unexpected ELF probe directory: $resolvedProbe"
            }
            Remove-Item -LiteralPath $resolvedProbe -Recurse -Force
        }
    }
}

function Get-ElfIdentityFromFile {
    param([Parameter(Mandatory)][string]$Path)

    if (-not (Test-Path -LiteralPath $Path -PathType Leaf)) {
        throw "ELF input is missing: $Path"
    }
    $stream = [IO.File]::OpenRead((Resolve-Path -LiteralPath $Path).Path)
    try {
        $header = [byte[]]::new(20)
        if ($stream.Read($header, 0, $header.Length) -ne $header.Length -or
            $header[0] -ne 0x7f -or $header[1] -ne 0x45 -or
            $header[2] -ne 0x4c -or $header[3] -ne 0x46) {
            throw "ELF input is corrupt: $Path"
        }
        $machine = if ($header[5] -eq 1) {
            [int]$header[18] -bor ([int]$header[19] -shl 8)
        } elseif ($header[5] -eq 2) {
            ([int]$header[18] -shl 8) -bor [int]$header[19]
        } else {
            throw "ELF input has an unsupported data encoding: $Path"
        }
    } finally {
        $stream.Dispose()
    }

    $resolvedPath = (Resolve-Path -LiteralPath $Path).Path
    $workspaceDrive = [IO.Path]::GetPathRoot($gameNativeRoot).TrimEnd('\', '/')
    $sdkRoot = if ([string]::IsNullOrWhiteSpace($env:VIBECODING_SDK_ROOT)) {
        Join-Path $workspaceDrive 'vibecoding\sdk'
    } else {
        [IO.Path]::GetFullPath($env:VIBECODING_SDK_ROOT)
    }
    $readElf = $null
    foreach ($ndkVersion in @('29.0.14206865', '28.2.13676358', '27.0.12077973', '26.3.11579264')) {
        $candidate = Join-Path $sdkRoot "android\ndk\$ndkVersion\toolchains\llvm\prebuilt\windows-x86_64\bin\llvm-readelf.exe"
        if (Test-Path -LiteralPath $candidate -PathType Leaf) {
            $readElf = $candidate
            break
        }
    }
    if ($null -eq $readElf) {
        throw "LLVM readelf is missing for complete ELF authority inspection: sdkRoot=$sdkRoot"
    }

    $dynamicResult = Invoke-NativeCapture -FilePath $readElf -ArgumentList @('--dynamic', '--wide', $resolvedPath)
    if ($dynamicResult.ExitCode -ne 0) { throw "LLVM dynamic ELF inspection failed: path=$resolvedPath" }
    $dynamicOutput = @(Get-NativeOutputLines -Result $dynamicResult)
    $programResult = Invoke-NativeCapture -FilePath $readElf -ArgumentList @('--program-headers', '--wide', $resolvedPath)
    if ($programResult.ExitCode -ne 0) { throw "LLVM program-header ELF inspection failed: path=$resolvedPath" }
    $programOutput = @(Get-NativeOutputLines -Result $programResult)
    $notesResult = Invoke-NativeCapture -FilePath $readElf -ArgumentList @('--notes', '--wide', $resolvedPath)
    if ($notesResult.ExitCode -ne 0) { throw "LLVM note ELF inspection failed: path=$resolvedPath" }
    $notesOutput = @(Get-NativeOutputLines -Result $notesResult)
    $notesText = $notesOutput -join "`n"
    $gnuBuildIdMatches = @([regex]::Matches($notesText, '(?im)^\s*Build ID:\s*(?<id>[0-9a-f]+)\s*$'))
    if ($gnuBuildIdMatches.Count -gt 1) {
        throw "ELF contains multiple GNU build IDs: path=$resolvedPath"
    }
    $gnuBuildId = if ($gnuBuildIdMatches.Count -eq 1) {
        $gnuBuildIdMatches[0].Groups['id'].Value.ToLowerInvariant()
    } else { '' }
    $programHeaderTypes = @(
        $programOutput | Where-Object { $_ -match '^\s*(?<type>[A-Z][A-Z0-9_]*)\s+0x' } | ForEach-Object {
            if ($_ -notmatch '^\s*(?<type>[A-Z][A-Z0-9_]*)\s+0x') {
                throw "Unable to parse ELF program-header type: path=$resolvedPath line=$_"
            }
            $Matches['type']
        }
    )
    $gnuBuildIdInPtNote = $false
    if (-not [string]::IsNullOrWhiteSpace($gnuBuildId)) {
        for ($segmentIndex = 0; $segmentIndex -lt $programHeaderTypes.Count; $segmentIndex++) {
            if ([string]$programHeaderTypes[$segmentIndex] -ne 'NOTE') { continue }
            $mappingPattern = '^\s*' + $segmentIndex.ToString('00') + '\s+.*\.note\.gnu\.build-id(?:\s|$)'
            if (@($programOutput | Where-Object { $_ -match $mappingPattern }).Count -gt 0) {
                $gnuBuildIdInPtNote = $true
                break
            }
        }
    }

    $dynamicText = $dynamicOutput -join "`n"
    $sonameMatches = @([regex]::Matches($dynamicText, 'Library soname: \[(?<name>[^\]]+)\]'))
    if ($sonameMatches.Count -ne 1) { throw "ELF must declare exactly one SONAME: path=$resolvedPath" }
    $dtNeeded = @(
        [regex]::Matches($dynamicText, 'Shared library: \[(?<name>[^\]]+)\]') |
            ForEach-Object { $_.Groups['name'].Value }
    )
    if ($dtNeeded.Count -ne @($dtNeeded | Sort-Object -Unique).Count) {
        throw "ELF contains duplicate DT_NEEDED entries: path=$resolvedPath"
    }
    $hasRuntimeSearchPath = $dynamicText.Contains('(RPATH)', [StringComparison]::Ordinal) -or
        $dynamicText.Contains('(RUNPATH)', [StringComparison]::Ordinal)

    $loadAlignments = @(
        $programOutput | Where-Object { $_ -match '^\s*LOAD\s+' } | ForEach-Object {
            if ($_ -notmatch '(?<alignment>0x[0-9a-fA-F]+)\s*$') {
                throw "Unable to parse PT_LOAD alignment: path=$resolvedPath line=$_"
            }
            [Convert]::ToInt64($Matches['alignment'].Substring(2), 16)
        }
    )
    if ($loadAlignments.Count -eq 0) { throw "ELF contains no PT_LOAD segments: path=$resolvedPath" }

    $androidDescription = @($notesOutput | Where-Object { $_ -match '^\s*description data:' } | Select-Object -First 1)
    if ($androidDescription.Count -ne 1 -or
        $androidDescription[0] -notmatch 'description data:\s+(?<b0>[0-9a-fA-F]{2})\s+(?<b1>[0-9a-fA-F]{2})\s+(?<b2>[0-9a-fA-F]{2})\s+(?<b3>[0-9a-fA-F]{2})') {
        throw "ELF Android API note is missing or malformed: path=$resolvedPath"
    }
    $androidApiBytes = [byte[]]@(
        [Convert]::ToByte($Matches['b0'], 16),
        [Convert]::ToByte($Matches['b1'], 16),
        [Convert]::ToByte($Matches['b2'], 16),
        [Convert]::ToByte($Matches['b3'], 16)
    )
    $androidApi = [BitConverter]::ToUInt32($androidApiBytes, 0)
    $maximumLoadAlignment = [long]($loadAlignments | Measure-Object -Maximum).Maximum
    $item = Get-Item -LiteralPath $resolvedPath
    return [ordered]@{
        name = $item.Name
        path = $resolvedPath
        sizeBytes = [long]$item.Length
        sha256 = (Get-FileHash -LiteralPath $resolvedPath -Algorithm SHA256).Hash.ToUpperInvariant()
        elfClass = [int]$header[4]
        machine = $machine
        androidApi = [int]$androidApi
        soname = $sonameMatches[0].Groups['name'].Value
        dtNeeded = $dtNeeded
        loadAlignmentsBytes = $loadAlignments
        maximumLoadAlignmentBytes = $maximumLoadAlignment
        hasRuntimeSearchPath = $hasRuntimeSearchPath
        gnuBuildId = $gnuBuildId
        gnuBuildIdInPtNote = $gnuBuildIdInPtNote
    }
}

function Assert-LegacyArmv7GraphicsDriverArchives {
    param(
        [string]$GraphicsDriverDirectory = (Join-Path $legacyAssets 'graphics_driver')
    )

    if (-not (Test-Path -LiteralPath $GraphicsDriverDirectory -PathType Container)) {
        throw "LegacyArmv7 graphics driver directory is missing: path=$GraphicsDriverDirectory member=<none> class=invalid machine=invalid"
    }
    $archives = @(Get-ChildItem -LiteralPath $GraphicsDriverDirectory -File -Filter 'virgl-*.tzst' |
        Sort-Object FullName)
    if ($archives.Count -eq 0) {
        throw "LegacyArmv7 graphics driver archive is missing: path=$GraphicsDriverDirectory member=virgl-*.tzst class=invalid machine=invalid"
    }

    $tar = Get-TarExecutable
    $identities = [Collections.Generic.List[object]]::new()
    foreach ($archive in $archives) {
        $archivePath = $archive.FullName
        $listingResult = Invoke-NativeCapture -FilePath $tar -ArgumentList @('-tf', $archivePath)
        $listing = @(Get-NativeOutputLines -Result $listingResult)
        $listingExit = $listingResult.ExitCode
        if ($listingExit -ne 0) {
            throw "LegacyArmv7 graphics driver archive listing failed: path=$archivePath member=<archive> class=invalid machine=invalid exit=$listingExit"
        }
        $sharedObjects = @($listing |
            ForEach-Object { $_.Trim().Replace('\', '/') } |
            Where-Object { $_ -match '(?i)\.so(?:\.[^/]+)*$' })
        if ($sharedObjects.Count -eq 0) {
            throw "LegacyArmv7 graphics driver archive contains no shared objects: path=$archivePath member=<none> class=invalid machine=invalid"
        }
        foreach ($member in $sharedObjects) {
            if ($member.StartsWith('/', [StringComparison]::Ordinal) -or
                @($member.Split('/')).Contains('..')) {
                throw "LegacyArmv7 graphics driver archive member path is unsafe: path=$archivePath member=$member class=invalid machine=invalid"
            }
            try {
                $identity = Get-ElfIdentityFromArchive -ArchivePath $archivePath -EntryPath $member
            } catch {
                throw "LegacyArmv7 graphics driver shared object is corrupt: path=$archivePath member=$member class=invalid machine=invalid detail=$($_.Exception.Message)"
            }
            if ([int]$identity.elfClass -ne 1 -or [int]$identity.machine -ne 40) {
                throw "LegacyArmv7 graphics driver architecture mismatch: path=$archivePath member=$member class=$($identity.elfClass) machine=$($identity.machine) expectedClass=1 expectedMachine=40 requiredDelivery=jniLibs/armeabi-v7a requiredRuntimeBinding=BOX86_LIBGL"
            }
            $identities.Add([ordered]@{
                archivePath = $archivePath
                memberPath = $member
                elfClass = [int]$identity.elfClass
                machine = [int]$identity.machine
            })
        }
    }

    return [ordered]@{
        schema = 'gamelaucher.legacy-armv7-graphics-driver-archive-authority/v1'
        archiveCount = $archives.Count
        sharedObjectCount = $identities.Count
        requiredElfClass = 1
        requiredMachine = 40
        archiveIsRuntimeAuthority = $false
        sharedObjects = @($identities)
    }
}

function Assert-LegacyArmv7BionicGraphicsRuntime {
    param(
        [string]$GraphicsDriverDirectory = (Join-Path $legacyAssets 'graphics_driver'),
        [string]$NativeLibraryDirectory = (Join-Path $gameNativeRoot 'app\src\legacy\jniLibs\armeabi-v7a'),
        [string]$RuntimeContractPath = (Join-Path $gameNativeRoot 'app\src\main\java\com\winlator\xenvironment\components\LegacyWine32LaunchContract.java'),
        [string]$VirglHostGlPath = (Join-Path $gameNativeRoot 'app\src\main\java\app\gamenative\ui\screen\xserver\LegacyArmv7VirglHostGl.kt'),
        [string]$XServerScreenPath = (Join-Path $gameNativeRoot 'app\src\main\java\app\gamenative\ui\screen\xserver\XServerScreen.kt'),
        [string]$ProvenancePath = (Join-Path $gameNativeRoot 'app\src\legacy\assets\graphics_driver\virgl-23.1.9-provenance.json'),
        [string]$LicensePath = (Join-Path $gameNativeRoot 'app\src\legacy\assets\licenses\Mesa-23.1.9-license.rst')
    )

    # The archive is inspected to reject stale AArch64/corrupt payloads, but it
    # is not host-driver authority: Box86 is an APK ARMv7 Bionic process.
    $archiveAuthority = Assert-LegacyArmv7GraphicsDriverArchives -GraphicsDriverDirectory $GraphicsDriverDirectory
    $nativeLibraryPaths = [ordered]@{}
    foreach ($libraryName in @('libGL.so', 'libglapi.so')) {
        $libraryPath = Join-Path $NativeLibraryDirectory $libraryName
        if (-not (Test-Path -LiteralPath $libraryPath -PathType Leaf)) {
            throw "LegacyArmv7 Bionic graphics library is missing: path=$libraryPath member=$libraryName class=invalid machine=invalid requiredRuntimeBinding=BOX86_LIBGL"
        }
        $nativeLibraryPaths[$libraryName] = $libraryPath
    }

    $expectedArchiveDependencies = [ordered]@{
        './usr/lib/libGL.so.1' = [string[]]@(
            'libglapi.so.0', 'libX11.so', 'libz.so', 'libm.so', 'libXext.so', 'libdl.so', 'libc.so'
        )
        './usr/lib/libglapi.so.0' = [string[]]@('libc.so')
    }
    $expectedArchiveSonames = [ordered]@{
        './usr/lib/libGL.so.1' = 'libGL.so.1'
        './usr/lib/libglapi.so.0' = 'libglapi.so.0'
    }
    $archivePath = Join-Path $GraphicsDriverDirectory 'virgl-23.1.9.tzst'
    if (-not (Test-Path -LiteralPath $archivePath -PathType Leaf)) {
        throw "LegacyArmv7 VirGL runtime archive is missing: path=$archivePath"
    }
    $tar = Get-TarExecutable
    $archiveListingResult = Invoke-NativeCapture -FilePath $tar -ArgumentList @('-tf', $archivePath)
    $archiveListing = @(Get-NativeOutputLines -Result $archiveListingResult | ForEach-Object { ([string]$_).Trim().Replace('\', '/') })
    if ($archiveListingResult.ExitCode -ne 0 -or $archiveListing.Count -eq 0) {
        throw "LegacyArmv7 VirGL runtime archive listing failed: path=$archivePath exit=$($archiveListingResult.ExitCode)"
    }
    $archiveFiles = @($archiveListing | Where-Object {
            -not [string]::IsNullOrWhiteSpace($_) -and $_ -ne '.' -and -not $_.EndsWith('/', [StringComparison]::Ordinal)
        })
    if (@(Compare-Object -ReferenceObject @($expectedArchiveDependencies.Keys) -DifferenceObject $archiveFiles).Count -gt 0) {
        throw "LegacyArmv7 VirGL runtime archive file set mismatch: path=$archivePath actual=$($archiveFiles -join ',') expected=$($expectedArchiveDependencies.Keys -join ',')"
    }

    $archiveLibraries = [Collections.Generic.List[object]]::new()
    $archiveProbeRoot = Join-Path $env:TEMP ('gamelaucher-virgl-runtime-probe-' + [guid]::NewGuid().ToString('N'))
    New-Item -ItemType Directory -Force -Path $archiveProbeRoot | Out-Null
    try {
        foreach ($memberPath in $expectedArchiveDependencies.Keys) {
            $extractResult = Invoke-NativeCapture -FilePath $tar -ArgumentList @('-xf', $archivePath, '-C', $archiveProbeRoot, $memberPath)
            if ($extractResult.ExitCode -ne 0) {
                throw "LegacyArmv7 VirGL archive extraction failed: path=$archivePath member=$memberPath exit=$($extractResult.ExitCode)"
            }
            $probePath = Join-Path $archiveProbeRoot ($memberPath.TrimStart('.', '/') -replace '/', [IO.Path]::DirectorySeparatorChar)
            try {
                $identity = Get-ElfIdentityFromFile -Path $probePath
            } catch {
                throw "LegacyArmv7 VirGL archive ELF inspection failed: path=$archivePath member=$memberPath detail=$($_.Exception.Message)"
            }
            $expectedNeeded = [string[]]$expectedArchiveDependencies[$memberPath]
            # A GNU build-id is deliberately NOT a gate for the shipped ARMv7
            # Mesa closure. The released VirGL members carry only the
            # .note.android.ident note, and Box86/Bionic address-to-build-id
            # lookup is unreliable (see virgl-23.1.9-provenance.json). The ELF
            # class, machine, Android API, PT_LOAD alignment, SONAME, DT_NEEDED
            # closure, and runtime-search-path checks remain authoritative; the
            # observed build-id is only recorded as provenance.
            if ([int]$identity.elfClass -ne 1 -or [int]$identity.machine -ne 40 -or
                [int]$identity.androidApi -ne 31 -or
                @($identity.loadAlignmentsBytes | Where-Object { [long]$_ -lt 16384 -or ([long]$_ % 16384) -ne 0 }).Count -gt 0 -or
                [long]$identity.maximumLoadAlignmentBytes -ne 16384 -or
                [bool]$identity.hasRuntimeSearchPath -or
                -not [string]::Equals([string]$identity.soname, [string]$expectedArchiveSonames[$memberPath], [StringComparison]::Ordinal) -or
                @(Compare-Object -ReferenceObject $expectedNeeded -DifferenceObject @($identity.dtNeeded)).Count -gt 0) {
                throw "LegacyArmv7 VirGL archive ELF contract mismatch: path=$archivePath member=$memberPath class=$($identity.elfClass) machine=$($identity.machine) androidApi=$($identity.androidApi) soname=$($identity.soname) needed=$($identity.dtNeeded -join ',') maximumLoadAlignment=$($identity.maximumLoadAlignmentBytes) hasRuntimeSearchPath=$($identity.hasRuntimeSearchPath) gnuBuildId=$($identity.gnuBuildId) gnuBuildIdInPtNote=$($identity.gnuBuildIdInPtNote)"
            }
            $archiveLibraries.Add([ordered]@{
                archivePath = (Resolve-Path -LiteralPath $archivePath).Path
                memberPath = $memberPath
                name = [IO.Path]::GetFileName($memberPath)
                sizeBytes = [long]$identity.sizeBytes
                sha256 = [string]$identity.sha256
                elfClass = [int]$identity.elfClass
                machine = [int]$identity.machine
                androidApi = [int]$identity.androidApi
                soname = [string]$identity.soname
                dtNeeded = @($identity.dtNeeded)
                loadAlignmentsBytes = @($identity.loadAlignmentsBytes)
                maximumLoadAlignmentBytes = [long]$identity.maximumLoadAlignmentBytes
                hasRuntimeSearchPath = [bool]$identity.hasRuntimeSearchPath
                gnuBuildId = [string]$identity.gnuBuildId
                gnuBuildIdInPtNote = [bool]$identity.gnuBuildIdInPtNote
            })
        }
    } finally {
        if (Test-Path -LiteralPath $archiveProbeRoot -PathType Container) {
            $resolvedProbe = (Resolve-Path -LiteralPath $archiveProbeRoot).Path
            $probeItem = Get-Item -LiteralPath $resolvedProbe
            if ($probeItem.Name -notmatch '^gamelaucher-virgl-runtime-probe-[0-9a-f]{32}$' -or
                -not (Test-SameDirectoryIdentity -ExpectedDirectory $env:TEMP -CandidateDirectory $probeItem.Parent.FullName)) {
                throw "Refusing to remove unexpected VirGL runtime probe directory: $resolvedProbe"
            }
            Remove-Item -LiteralPath $resolvedProbe -Recurse -Force
        }
    }
    $archiveAuthority.sharedObjectCount = $archiveLibraries.Count
    $archiveAuthority.sharedObjects = @($archiveLibraries)

    $expectedNativeDependencies = [ordered]@{
        'libGL.so' = [string[]]@('libglapi.so', 'libX11.so', 'libz.so', 'libm.so', 'libXext.so', 'libdl.so', 'libc.so')
        'libglapi.so' = [string[]]@('libc.so')
    }
    $nativeLibraries = [Collections.Generic.List[object]]::new()
    foreach ($libraryName in $expectedNativeDependencies.Keys) {
        $libraryPath = [string]$nativeLibraryPaths[$libraryName]
        try {
            $identity = Get-ElfIdentityFromFile -Path $libraryPath
        } catch {
            throw "LegacyArmv7 Bionic graphics library is corrupt: path=$libraryPath member=$libraryName class=invalid machine=invalid detail=$($_.Exception.Message)"
        }
        $expectedNeeded = [string[]]$expectedNativeDependencies[$libraryName]
        # Same reasoning as the archive member check: the APK-native Bionic Mesa
        # closure ships without a GNU build-id, so only the structural ELF
        # contract below is enforced.
        if ([int]$identity.elfClass -ne 1 -or [int]$identity.machine -ne 40 -or
            [int]$identity.androidApi -ne 31 -or
            @($identity.loadAlignmentsBytes | Where-Object { [long]$_ -lt 16384 -or ([long]$_ % 16384) -ne 0 }).Count -gt 0 -or
            [long]$identity.maximumLoadAlignmentBytes -ne 16384 -or
            [bool]$identity.hasRuntimeSearchPath -or
            -not [string]::Equals([string]$identity.soname, $libraryName, [StringComparison]::Ordinal) -or
            @(Compare-Object -ReferenceObject $expectedNeeded -DifferenceObject @($identity.dtNeeded)).Count -gt 0) {
            throw "LegacyArmv7 Bionic graphics library contract mismatch: path=$libraryPath member=$libraryName class=$($identity.elfClass) machine=$($identity.machine) androidApi=$($identity.androidApi) soname=$($identity.soname) needed=$($identity.dtNeeded -join ',') maximumLoadAlignment=$($identity.maximumLoadAlignmentBytes) hasRuntimeSearchPath=$($identity.hasRuntimeSearchPath) gnuBuildId=$($identity.gnuBuildId) gnuBuildIdInPtNote=$($identity.gnuBuildIdInPtNote)"
        }
        $nativeLibraries.Add($identity)
    }

    if (-not (Test-Path -LiteralPath $RuntimeContractPath -PathType Leaf)) {
        throw "LegacyArmv7 Wine32 runtime contract is missing: path=$RuntimeContractPath"
    }
    $runtimeContract = Get-Content -LiteralPath $RuntimeContractPath -Raw -Encoding UTF8
    if ($runtimeContract -match 'BOX86_LIBGL') {
        throw "LegacyArmv7 Wine32 runtime must not force BOX86_LIBGL globally: path=$RuntimeContractPath"
    }

    if (-not (Test-Path -LiteralPath $VirglHostGlPath -PathType Leaf)) {
        throw "LegacyArmv7 VirGL private host GL binding is missing: path=$VirglHostGlPath"
    }
    $virglHostGl = Get-Content -LiteralPath $VirglHostGlPath -Raw -Encoding UTF8
    $requiredVirglHostGlPatterns = @(
        'runtime/legacy-armv7-virgl-host-gl',
        'LIB_GL\s*=\s*"libGL\.so\.1"',
        'LIB_GLAPI\s*=\s*"libglapi\.so\.0"',
        'File\(rootDir,\s*"usr/lib"\)',
        'envVars\.put\("BOX86_LIBGL",\s*File\(hostDirectory,\s*LIB_GL\)\.absolutePath\)',
        'hostDirectory\.absolutePath\s*\+\s*":"\s*\+\s*context\.applicationInfo\.nativeLibraryDir'
    )
    foreach ($pattern in $requiredVirglHostGlPatterns) {
        if ($virglHostGl -notmatch $pattern) {
            throw "LegacyArmv7 VirGL private host GL contract is incomplete: path=$VirglHostGlPath pattern=$pattern"
        }
    }

    if (-not (Test-Path -LiteralPath $XServerScreenPath -PathType Leaf)) {
        throw "LegacyArmv7 VirGL XServer binding source is missing: path=$XServerScreenPath"
    }
    $xServerScreen = Get-Content -LiteralPath $XServerScreenPath -Raw -Encoding UTF8
    if ($xServerScreen -notmatch 'if\s*\(!arm64Runtime\)' -or
        $xServerScreen -notmatch 'LegacyArmv7VirglHostGl\.bind\(context,\s*rootDir,\s*envVars\)') {
        throw "LegacyArmv7 VirGL private host GL binding is not wired only to the ARMv7 VirGL path: path=$XServerScreenPath"
    }

    if (-not (Test-Path -LiteralPath $ProvenancePath -PathType Leaf)) {
        throw "LegacyArmv7 VirGL provenance is missing: path=$ProvenancePath"
    }
    if (-not (Test-Path -LiteralPath $LicensePath -PathType Leaf) -or (Get-Item -LiteralPath $LicensePath).Length -le 0) {
        throw "LegacyArmv7 Mesa license is missing or empty: path=$LicensePath"
    }
    try {
        $provenance = Get-Content -LiteralPath $ProvenancePath -Raw -Encoding UTF8 | ConvertFrom-Json
    } catch {
        throw "LegacyArmv7 VirGL provenance is not valid UTF-8 JSON: path=$ProvenancePath detail=$($_.Exception.Message)"
    }
    if ([string]$provenance.schema -ne 'gamenative.virgl-armv7-provenance/v1' -or
        [string]$provenance.result -ne 'pass' -or
        [string]$provenance.component.name -ne 'Mesa VirGL OpenGL client' -or
        [string]$provenance.component.version -ne '23.1.9' -or
        [string]$provenance.component.license -ne 'MIT/X11 (Mesa aggregate)' -or
        [string]$provenance.source.repository -ne 'https://github.com/brunodev85/mesa3d-custom.git' -or
        [string]$provenance.source.commit -ne '71c57a2def7db3eb45cde5ee520f112de0fa6ec0' -or
        [string]$provenance.source.subtree -ne 'virgl-23.1.9' -or
        [string]$provenance.target.androidAbi -ne 'armeabi-v7a' -or
        [string]$provenance.target.elfClass -ne 'ELF32' -or
        [string]$provenance.target.elfMachine -ne 'ARM' -or
        [int]$provenance.target.androidApi -ne 31 -or
        [string]$provenance.target.ndkVersion -ne '29.0.14206865' -or
        [string]$provenance.target.ndkRelease -ne 'r29' -or
        [int]$provenance.target.maximumPageSizeBytes -ne 16384 -or
        [bool]$provenance.target.containsAArch64 -or @($provenance.outputs).Count -ne 4 -or
        @($provenance.inputs.apkNativeZip.entries).Count -ne 3) {
        throw "LegacyArmv7 VirGL provenance identity mismatch: path=$ProvenancePath"
    }
    $sourceJson = $provenance.source | ConvertTo-Json -Compress -Depth 8
    if ([string]::IsNullOrWhiteSpace($sourceJson) -or $sourceJson -in @('null', '{}', '""')) {
        throw "LegacyArmv7 VirGL provenance source is empty: path=$ProvenancePath"
    }

    $archiveItem = Get-Item -LiteralPath $archivePath
    $archiveHash = (Get-FileHash -LiteralPath $archivePath -Algorithm SHA256).Hash.ToUpperInvariant()
    $recordedArchiveOutput = @($provenance.outputs | Where-Object {
            [string]$_.path -eq 'app/src/legacy/assets/graphics_driver/virgl-23.1.9.tzst'
        })
    if ($recordedArchiveOutput.Count -ne 1 -or [string]$recordedArchiveOutput[0].format -ne 'tar+zstd' -or
        [int]$recordedArchiveOutput[0].entryCount -ne 2 -or
        [long]$recordedArchiveOutput[0].sizeBytes -ne [long]$archiveItem.Length -or
        -not [string]::Equals([string]$recordedArchiveOutput[0].sha256, $archiveHash, [StringComparison]::OrdinalIgnoreCase) -or
        @($provenance.inputs.versionedArchivePayload).Count -ne 2) {
        throw "LegacyArmv7 VirGL provenance archive hash/size identity mismatch: path=$ProvenancePath"
    }
    $recordedArchiveMembers = @{}
    foreach ($recorded in @($provenance.inputs.versionedArchivePayload)) {
        if ($recordedArchiveMembers.ContainsKey([string]$recorded.archivePath)) {
            throw "LegacyArmv7 VirGL provenance contains a duplicate archive member: $($recorded.archivePath)"
        }
        $recordedArchiveMembers[[string]$recorded.archivePath] = $recorded
    }
    foreach ($actual in $archiveLibraries) {
        $recorded = $recordedArchiveMembers[[string]$actual.memberPath]
        if ($null -eq $recorded -or [long]$recorded.sizeBytes -ne [long]$actual.sizeBytes -or
            -not [string]::Equals([string]$recorded.sha256, [string]$actual.sha256, [StringComparison]::OrdinalIgnoreCase) -or
            [string]$recorded.sourceName -ne [IO.Path]::GetFileName([string]$actual.memberPath)) {
            throw "LegacyArmv7 VirGL provenance archive member drifted: member=$($actual.memberPath)"
        }
    }

    $recordedNativeOutputs = @($provenance.outputs | Where-Object {
            [string]$_.path -like 'app/src/legacy/jniLibs/armeabi-v7a/*'
        })
    $recordedNativeInputs = @($provenance.inputs.apkNativeZip.entries | Where-Object {
            [string]$_.path -like 'armv7-bionic-api31-apk-native/*'
        })
    if ($recordedNativeOutputs.Count -ne 2 -or $recordedNativeInputs.Count -ne 2) {
        throw "LegacyArmv7 VirGL provenance must declare exactly two JNI input/output libraries: path=$ProvenancePath"
    }
    $recordedJniOutputs = @{}
    foreach ($recorded in $recordedNativeOutputs) {
        $name = [IO.Path]::GetFileName([string]$recorded.path)
        if ($recordedJniOutputs.ContainsKey($name)) {
            throw "LegacyArmv7 VirGL provenance contains a duplicate JNI output: $name"
        }
        $recordedJniOutputs[$name] = $recorded
    }
    $recordedJniInputs = @{}
    foreach ($recorded in $recordedNativeInputs) {
        $name = [IO.Path]::GetFileName([string]$recorded.path)
        if ($recordedJniInputs.ContainsKey($name)) {
            throw "LegacyArmv7 VirGL provenance contains a duplicate JNI input: $name"
        }
        $recordedJniInputs[$name] = $recorded
    }
    foreach ($actual in $nativeLibraries) {
        $recorded = $recordedJniOutputs[[string]$actual.name]
        $recordedInput = $recordedJniInputs[[string]$actual.name]
        $expectedAssetPath = "app/src/legacy/jniLibs/armeabi-v7a/$($actual.name)"
        if ($null -eq $recorded -or [string]$recorded.path -ne $expectedAssetPath -or
            [long]$recorded.sizeBytes -ne [long]$actual.sizeBytes -or
            -not [string]::Equals([string]$recorded.sha256, [string]$actual.sha256, [StringComparison]::OrdinalIgnoreCase) -or
            [string]$recorded.soname -ne [string]$actual.soname -or $null -eq $recordedInput -or
            [long]$recordedInput.sizeBytes -ne [long]$actual.sizeBytes -or
            -not [string]::Equals([string]$recordedInput.sha256, [string]$actual.sha256, [StringComparison]::OrdinalIgnoreCase)) {
            throw "LegacyArmv7 VirGL provenance JNI library drifted: library=$($actual.name)"
        }
    }

    $licenseItem = Get-Item -LiteralPath $LicensePath
    $licenseHash = (Get-FileHash -LiteralPath $LicensePath -Algorithm SHA256).Hash.ToUpperInvariant()
    $recordedLicenseOutput = @($provenance.outputs | Where-Object {
            [string]$_.path -eq 'app/src/legacy/assets/licenses/Mesa-23.1.9-license.rst'
        })
    $recordedLicenseInput = @($provenance.inputs.apkNativeZip.entries | Where-Object {
            [string]$_.path -eq 'licenses/Mesa-23.1.9-license.rst'
        })
    if ([string]$provenance.license.path -ne 'app/src/legacy/assets/licenses/Mesa-23.1.9-license.rst' -or
        [long]$provenance.license.sizeBytes -ne [long]$licenseItem.Length -or
        -not [string]::Equals([string]$provenance.license.sha256, $licenseHash, [StringComparison]::OrdinalIgnoreCase) -or
        $recordedLicenseOutput.Count -ne 1 -or $recordedLicenseInput.Count -ne 1 -or
        [long]$recordedLicenseOutput[0].sizeBytes -ne [long]$licenseItem.Length -or
        [long]$recordedLicenseInput[0].sizeBytes -ne [long]$licenseItem.Length -or
        -not [string]::Equals([string]$recordedLicenseOutput[0].sha256, $licenseHash, [StringComparison]::OrdinalIgnoreCase) -or
        -not [string]::Equals([string]$recordedLicenseInput[0].sha256, $licenseHash, [StringComparison]::OrdinalIgnoreCase) -or
        [string]$provenance.staticVerification.scope -ne 'host-side static verification only' -or
        [bool]$provenance.staticVerification.apkBuilt -or [bool]$provenance.staticVerification.runtimeExecuted -or
        [bool]$provenance.staticVerification.deviceTested) {
        throw "LegacyArmv7 VirGL provenance license hash/size identity mismatch: path=$LicensePath"
    }

    return [ordered]@{
        schema = 'gamelaucher.legacy-armv7-bionic-graphics-runtime-authority/v1'
        runtimeAbi = 'armeabi-v7a'
        runtimeLibc = 'bionic'
        androidApi = 31
        minimumApi = 29
        minimumAndroidApi = 29
        minimumResolvedApi = 29
        maximumPageSizeBytes = 16384
        box86Libgl = 'virgl-private-bionic-libGL.so.1'
        box86LibglDirectory = 'files/runtime/legacy-armv7-virgl-host-gl'
        box86LibglLinkerScope = 'virgl-host+apk-native'
        archiveAuthority = $archiveAuthority
        nativeLibraries = @($nativeLibraries)
        provenance = [ordered]@{
            path = (Resolve-Path -LiteralPath $ProvenancePath).Path
            schema = [string]$provenance.schema
            sha256 = (Get-FileHash -LiteralPath $ProvenancePath -Algorithm SHA256).Hash.ToUpperInvariant()
        }
        license = [ordered]@{
            path = (Resolve-Path -LiteralPath $LicensePath).Path
            sizeBytes = [long]$licenseItem.Length
            sha256 = $licenseHash
        }
    }
}

function Get-TarExecutable {
    # Initialize-ProjectSdkEnvironment intentionally prepends MSYS2 to PATH.
    # MSYS tar interprets an unconverted `D:\...` archive path as a remote
    # host spec (`D:`), so launcher-owned child processes must prefer the
    # native Windows bsdtar that accepts the same absolute paths as PowerShell.
    $centralSdkRoot = if ([string]::IsNullOrWhiteSpace($env:VIBECODING_SDK_ROOT)) {
        'D:\vibecoding\sdk'
    } else {
        [IO.Path]::GetFullPath($env:VIBECODING_SDK_ROOT)
    }
    $centralBsdtar = Join-Path $centralSdkRoot 'msys64\usr\bin\bsdtar.exe'
    if (Test-Path -LiteralPath $centralBsdtar -PathType Leaf) { return $centralBsdtar }
    $windowsRoot = [Environment]::GetFolderPath('Windows')
    $systemTar = Join-Path $windowsRoot 'System32\tar.exe'
    if (Test-Path -LiteralPath $systemTar -PathType Leaf) { return $systemTar }
    $tar = Get-Command tar.exe -ErrorAction SilentlyContinue
    if (-not $tar) { $tar = Get-Command tar -ErrorAction Stop }
    return $tar.Source
}

function Test-FileContainsAsciiMarker {
    param(
        [Parameter(Mandatory)][string]$Path,
        [Parameter(Mandatory)][string]$Marker
    )
    if (-not (Test-Path -LiteralPath $Path -PathType Leaf) -or [string]::IsNullOrEmpty($Marker)) { return $false }
    $needle = [Text.Encoding]::ASCII.GetBytes($Marker)
    $buffer = [byte[]]::new(65536 + $needle.Length - 1)
    $carry = 0
    $stream = [IO.File]::OpenRead($Path)
    try {
        while ($true) {
            $read = $stream.Read($buffer, $carry, $buffer.Length - $carry)
            if ($read -le 0) { return $false }
            $available = $carry + $read
            $lastStart = $available - $needle.Length
            for ($index = 0; $index -le $lastStart; $index++) {
                $matches = $true
                for ($offset = 0; $offset -lt $needle.Length; $offset++) {
                    if ($buffer[$index + $offset] -ne $needle[$offset]) { $matches = $false; break }
                }
                if ($matches) { return $true }
            }
            $carry = [Math]::Min($needle.Length - 1, $available)
            if ($carry -gt 0) { [Array]::Copy($buffer, $available - $carry, $buffer, 0, $carry) }
        }
    } finally {
        $stream.Dispose()
    }
}

function Assert-LegacyWine32ArchiveAuthority {
    param(
        [Parameter(Mandatory)][string]$ArchivePath,
        [Parameter(Mandatory)][string]$ProbeParentDirectory
    )
    $runtimeRoot = 'wine-9.2-x86'
    $requiredEntries = [string[]]@(
        'wine-9.2-x86/bin/wine',
        'wine-9.2-x86/bin/wineserver',
        'wine-9.2-x86/lib/wine/i386-unix/ntdll.so',
        'wine-9.2-x86/share/wine/wine.inf',
        'wine-9.2-x86/share/wine/nls/c_1252.nls',
        'wine-9.2-x86/share/wine/nls/l_intl.nls',
        'wine-9.2-x86/share/wine/nls/locale.nls'
    )
    $binaryMarkers = [ordered]@{
        'wine-9.2-x86/bin/wineserver' = 'GAMELAUNCHER_WINE_NLS_DIR'
        'wine-9.2-x86/lib/wine/i386-unix/ntdll.so' = 'GAMELAUNCHER_WINE_DATA_DIR'
    }
    $tar = Get-TarExecutable
    $listingResult = Invoke-NativeCapture -FilePath $tar -ArgumentList @('-tf', $ArchivePath)
    $entries = @(Get-NativeOutputLines -Result $listingResult)
    if ($listingResult.ExitCode -ne 0) { throw "Legacy Wine32 archive listing failed: $ArchivePath" }
    foreach ($entry in $requiredEntries) {
        if ($entries -cnotcontains $entry) { throw "Legacy Wine32 archive entry missing: $entry" }
    }
    $probeRoot = Join-Path $ProbeParentDirectory ('.wine32-runtime-data-probe-' + [guid]::NewGuid().ToString('N'))
    New-Item -ItemType Directory -Force -Path $probeRoot | Out-Null
    try {
        foreach ($entry in $requiredEntries) {
            $extractResult = Invoke-NativeCapture -FilePath $tar -ArgumentList @('-xf', $ArchivePath, '-C', $probeRoot, $entry)
            if ($extractResult.ExitCode -ne 0) { throw "Legacy Wine32 archive extraction failed: $entry" }
            $file = Join-Path $probeRoot ($entry -replace '/', [IO.Path]::DirectorySeparatorChar)
            if (-not (Test-Path -LiteralPath $file -PathType Leaf) -or (Get-Item -LiteralPath $file).Length -le 0) {
                throw "Legacy Wine32 archive entry is missing or empty: $entry"
            }
        }
        foreach ($entry in $binaryMarkers.Keys) {
            $file = Join-Path $probeRoot ($entry -replace '/', [IO.Path]::DirectorySeparatorChar)
            $marker = [string]$binaryMarkers[$entry]
            if (-not (Test-FileContainsAsciiMarker -Path $file -Marker $marker)) {
                throw "Legacy Wine32 runtime-path marker missing: $entry -> $marker"
            }
        }
    } finally {
        if (Test-Path -LiteralPath $probeRoot -PathType Container) { Remove-Item -LiteralPath $probeRoot -Recurse -Force }
    }
    return [ordered]@{
        runtimeRoot = $runtimeRoot
        dataDirectory = "$runtimeRoot/share/wine"
        nlsDirectory = "$runtimeRoot/share/wine/nls"
        criticalEntries = $requiredEntries
        binaryMarkerEvidence = @($binaryMarkers.GetEnumerator() | ForEach-Object {
                [ordered]@{ entryPath = [string]$_.Key; marker = [string]$_.Value; result = 'pass' }
            })
    }
}

function Assert-ModernProtonArchiveAuthority {
    param(
        [Parameter(Mandatory)][string]$ArchivePath,
        [string]$PatchedSourceRoot = '',
        [string]$PatchRoot = ''
    )

    $expectedRuntimeId = 'proton-10.0-gamelauncher-modern-x86_64'
    $provenancePath = 'share/gamelaucher/runtime-provenance.json'
    $criticalEntries = [string[]]@(
        'lib/wine/x86_64-unix/win32u.so',
        'lib/wine/x86_64-unix/winex11.so',
        'lib/wine/x86_64-windows/win32u.dll',
        'lib/wine/i386-windows/win32u.dll',
        'lib/wine/x86_64-windows/dwrite.dll',
        'lib/wine/i386-windows/dwrite.dll'
    )
    $requiredSourceFiles = [string[]]@(
        '.gitattributes',
        'dlls/win32u/Makefile.in',
        'dlls/win32u/defwnd.c',
        'dlls/win32u/gamelauncher_nc_theme.c',
        'dlls/win32u/gamelauncher_nc_theme.h',
        'dlls/dwrite/Makefile.in',
        'dlls/dwrite/main.c',
        'dlls/dwrite/gamelauncher_text_policy.h',
        'dlls/winex11.drv/bitblt.c',
        'dlls/winex11.drv/desktop.c',
        'dlls/winex11.drv/event.c',
        'dlls/winex11.drv/keyboard.c',
        'dlls/winex11.drv/mouse.c',
        'dlls/winex11.drv/opengl.c',
        'dlls/winex11.drv/window.c',
        'dlls/winex11.drv/x11drv.h',
        'dlls/winex11.drv/x11drv_main.c',
        'dlls/winex11.drv/xim.c',
        'dlls/winex11.drv/gamelaucher_android_ime_protocol.h',
        'dlls/winex11.drv/gamelauncher_x11_theme.h'
    )
    $sourceFilesRequiringWorkspaceMatch = [string[]]@(
        '.gitattributes',
        'dlls/win32u/Makefile.in',
        'dlls/win32u/defwnd.c',
        'dlls/win32u/gamelauncher_nc_theme.c',
        'dlls/win32u/gamelauncher_nc_theme.h',
        'dlls/dwrite/Makefile.in',
        'dlls/dwrite/main.c',
        'dlls/dwrite/gamelauncher_text_policy.h',
        'dlls/winex11.drv/bitblt.c',
        'dlls/winex11.drv/desktop.c',
        'dlls/winex11.drv/event.c',
        'dlls/winex11.drv/keyboard.c',
        'dlls/winex11.drv/mouse.c',
        'dlls/winex11.drv/opengl.c',
        'dlls/winex11.drv/window.c',
        'dlls/winex11.drv/x11drv.h',
        'dlls/winex11.drv/x11drv_main.c',
        'dlls/winex11.drv/xim.c',
        'dlls/winex11.drv/gamelaucher_android_ime_protocol.h',
        'dlls/winex11.drv/gamelauncher_x11_theme.h'
    )
    $requiredPatches = [ordered]@{
        'proton10-winex11-android-material-complete-20260717.patch' = '430D90E7A08D53BEF76944F569C3FCE3958398E4A9AA5F08348510B97EE809DC'
    }
    $featureEvidenceContract = [ordered]@{
        'lib/wine/x86_64-unix/win32u.so' = [string[]]@(
            'GAMELAUNCHER_WINE_NC_THEME',
            'GAMELAUNCHER_WINE_NC_RADIUS',
            'GameLauncher Material non-client theme v2',
            'GameLauncher fullscreen full-client policy v1',
            'GameLauncher Material DPI resize hit-test v1'
        )
        'lib/wine/x86_64-unix/winex11.so' = [string[]]@(
            'GAMELAUNCHER_ANDROID_IME_BRIDGE',
            '_GAMELAUNCHER_TEXT_INPUT_V1',
            '_GAMELAUNCHER_IME_TEXT_V1',
            '_GAMELAUNCHER_IME_DISPATCH_V1',
            '_GAMELAUNCHER_WINDOW_CORNER_RADIUS_V1',
            'GameLauncher Material low-resolution caption preservation v1'
        )
        'lib/wine/x86_64-windows/dwrite.dll' = [string[]]@('GAMELAUNCHER_WINE_DWRITE')
        'lib/wine/i386-windows/dwrite.dll' = [string[]]@('GAMELAUNCHER_WINE_DWRITE')
    }
    # Scan the archived binaries independently of their self-reported provenance.  DWrite's
    # complete policy surface is required even though the provenance v1 record intentionally
    # summarizes it with the stable root marker only.
    $binaryMarkerContract = [ordered]@{
        'lib/wine/x86_64-unix/win32u.so' = [string[]]@(
            'GAMELAUNCHER_WINE_NC_THEME',
            'GAMELAUNCHER_WINE_NC_RADIUS',
            'GameLauncher Material non-client theme v2',
            'GameLauncher fullscreen full-client policy v1',
            'GameLauncher Material DPI resize hit-test v1'
        )
        'lib/wine/x86_64-unix/winex11.so' = [string[]]@(
            'GAMELAUNCHER_WINE_NC_THEME',
            'GAMELAUNCHER_WINE_NC_RADIUS',
            '_GAMELAUNCHER_WINDOW_CORNER_RADIUS_V1',
            'GameLauncher Material low-resolution caption preservation v1'
        )
        'lib/wine/x86_64-windows/dwrite.dll' = [string[]]@(
            'GAMELAUNCHER_WINE_DWRITE',
            'GAMELAUNCHER_WINE_DWRITE_GAMMA',
            'GAMELAUNCHER_WINE_DWRITE_CONTRAST',
            'GAMELAUNCHER_WINE_DWRITE_GRAYSCALE_CONTRAST',
            'GAMELAUNCHER_WINE_DWRITE_DPI'
        )
        'lib/wine/i386-windows/dwrite.dll' = [string[]]@(
            'GAMELAUNCHER_WINE_DWRITE',
            'GAMELAUNCHER_WINE_DWRITE_GAMMA',
            'GAMELAUNCHER_WINE_DWRITE_CONTRAST',
            'GAMELAUNCHER_WINE_DWRITE_GRAYSCALE_CONTRAST',
            'GAMELAUNCHER_WINE_DWRITE_DPI'
        )
    }
    $requiredModuleIdentity = [ordered]@{
        'lib/wine/x86_64-unix/win32u.so' = [ordered]@{ format = 'ELF64'; machine = 'X86_64'; machineCode = '62' }
        'lib/wine/x86_64-unix/winex11.so' = [ordered]@{ format = 'ELF64'; machine = 'X86_64'; machineCode = '62' }
        'lib/wine/x86_64-windows/win32u.dll' = [ordered]@{ format = 'PE'; machine = 'AMD64'; machineCode = '0x8664' }
        'lib/wine/i386-windows/win32u.dll' = [ordered]@{ format = 'PE'; machine = 'I386'; machineCode = '0x014C' }
        'lib/wine/x86_64-windows/dwrite.dll' = [ordered]@{ format = 'PE'; machine = 'AMD64'; machineCode = '0x8664' }
        'lib/wine/i386-windows/dwrite.dll' = [ordered]@{ format = 'PE'; machine = 'I386'; machineCode = '0x014C' }
    }
    $tar = Get-TarExecutable
    $listingResult = Invoke-NativeCapture -FilePath $tar -ArgumentList @('-tf', $ArchivePath)
    $listedEntries = @(Get-NativeOutputLines -Result $listingResult | ForEach-Object { ([string]$_).Replace('\', '/').TrimStart('.', '/') })
    if ($listingResult.ExitCode -ne 0 -or $listedEntries.Count -le 0) {
        throw "Modern Proton archive listing failed: $ArchivePath"
    }
    $entrySet = [Collections.Generic.HashSet[string]]::new([StringComparer]::Ordinal)
    foreach ($entry in $listedEntries) {
        if (-not [string]::IsNullOrWhiteSpace($entry)) { [void]$entrySet.Add($entry) }
    }
    foreach ($requiredEntry in @($provenancePath) + $criticalEntries) {
        if (-not $entrySet.Contains($requiredEntry)) {
            throw "Modern Proton archive is missing a source-modified runtime authority entry: $requiredEntry"
        }
    }

    $provenanceResult = Invoke-NativeCapture -FilePath $tar -ArgumentList @('-xOf', $ArchivePath, $provenancePath)
    $provenanceText = $provenanceResult.StdOut
    if ($provenanceResult.ExitCode -ne 0 -or [string]::IsNullOrWhiteSpace($provenanceText) -or
        [Text.Encoding]::UTF8.GetByteCount($provenanceText) -gt 1MB) {
        throw "Modern Proton provenance is missing, empty, or oversized: $provenancePath"
    }
    try {
        $provenance = $provenanceText | ConvertFrom-Json
    } catch {
        throw "Modern Proton provenance is not valid UTF-8 JSON: $provenancePath"
    }
    if ([string]$provenance.schema -ne 'gamelaucher.runtime-provenance/v1' -or
        [string]$provenance.result -ne 'pass' -or
        [string]$provenance.runtimeId -ne $expectedRuntimeId) {
        throw "Modern Proton provenance identity mismatch: expected=$expectedRuntimeId"
    }
    $requiredProvenanceProperties = [string[]]@(
        'verificationScope', 'wineVersion', 'sourceCommit', 'patches', 'sourceFiles',
        'criticalModules', 'featureEvidence', 'winex11SourceReconstruction'
    )
    $missingProvenanceProperties = @($requiredProvenanceProperties | Where-Object {
        $_ -notin $provenance.PSObject.Properties.Name
    })
    if ($missingProvenanceProperties.Count -gt 0 -or
        [string]$provenance.verificationScope -ne 'source-build-and-artifact-integrity-only' -or
        [string]$provenance.wineVersion -ne '10.0' -or
        [string]$provenance.sourceCommit -notmatch '^[0-9a-fA-F]{40}$') {
        throw "Modern Proton provenance contract is incomplete: $($missingProvenanceProperties -join ', ')"
    }

    $patchByName = @{}
    foreach ($patch in @($provenance.patches)) {
        if ($null -eq $patch -or @(@('name', 'sizeBytes', 'sha256') | Where-Object {
                    $_ -notin $patch.PSObject.Properties.Name
                }).Count -gt 0) {
            throw 'Modern Proton provenance patch authority is incomplete.'
        }
        $patchName = [string]$patch.name
        if ([string]::IsNullOrWhiteSpace($patchName) -or $patchByName.ContainsKey($patchName)) {
            throw "Modern Proton provenance patch authority is unsafe or duplicated: $patchName"
        }
        $patchByName[$patchName] = $patch
    }
    foreach ($patchName in $requiredPatches.Keys) {
        if (-not $patchByName.ContainsKey($patchName) -or
            [long]$patchByName[$patchName].sizeBytes -le 0 -or
            -not [string]::Equals(
                [string]$patchByName[$patchName].sha256,
                [string]$requiredPatches[$patchName],
                [StringComparison]::OrdinalIgnoreCase
            )) {
            throw "Modern Proton provenance patch hash mismatch: $patchName"
        }
    }
    $patchFilesVerified = $false
    if (-not [string]::IsNullOrWhiteSpace($PatchRoot)) {
        $resolvedPatchRoot = (Resolve-Path -LiteralPath $PatchRoot).Path
        foreach ($patchName in $requiredPatches.Keys) {
            $patchFile = Join-Path $resolvedPatchRoot $patchName
            if (-not (Test-Path -LiteralPath $patchFile -PathType Leaf) -or
                -not [string]::Equals(
                    (Get-FileHash -LiteralPath $patchFile -Algorithm SHA256).Hash,
                    [string]$requiredPatches[$patchName],
                    [StringComparison]::OrdinalIgnoreCase
                )) {
                throw "Modern Proton workspace patch file hash mismatch: $patchName"
            }
        }
        $patchFilesVerified = $true
    }
    if ([string]$provenance.winex11SourceReconstruction.result -ne 'pass' -or
        [string]$provenance.winex11SourceReconstruction.patchSha256 -ne
            [string]$requiredPatches['proton10-winex11-android-material-complete-20260717.patch'] -or
        [string]$provenance.winex11SourceReconstruction.lineEndingPolicy -ne 'UTF-8 LF') {
        throw 'Modern Proton Winex11 clean-source reconstruction authority is invalid.'
    }

    $sourceByPath = @{}
    foreach ($sourceFile in @($provenance.sourceFiles)) {
        if ($null -eq $sourceFile -or @(@('path', 'sizeBytes', 'sha256') | Where-Object {
                    $_ -notin $sourceFile.PSObject.Properties.Name
                }).Count -gt 0) {
            throw 'Modern Proton provenance source file authority is incomplete.'
        }
        $sourcePath = ([string]$sourceFile.path).Replace('\', '/')
        if ($sourcePath -notmatch '^[A-Za-z0-9._+-]+(?:/[A-Za-z0-9._+-]+)*$' -or
            $sourceByPath.ContainsKey($sourcePath) -or [long]$sourceFile.sizeBytes -le 0 -or
            [string]$sourceFile.sha256 -notmatch '^[0-9a-fA-F]{64}$') {
            throw "Modern Proton provenance source file authority is unsafe: $sourcePath"
        }
        $sourceByPath[$sourcePath] = $sourceFile
    }
    foreach ($sourcePath in $requiredSourceFiles) {
        if (-not $sourceByPath.ContainsKey($sourcePath)) {
            throw "Modern Proton provenance source file is missing: $sourcePath"
        }
    }
    $workspaceSourceVerified = $false
    if (-not [string]::IsNullOrWhiteSpace($PatchedSourceRoot)) {
        if (-not (Test-Path -LiteralPath $PatchedSourceRoot -PathType Container)) {
            throw "Modern Proton patched source root is missing: $PatchedSourceRoot"
        }
        $resolvedSourceRoot = (Resolve-Path -LiteralPath $PatchedSourceRoot).Path
        foreach ($sourcePath in $sourceFilesRequiringWorkspaceMatch) {
            $actualSource = Join-Path $resolvedSourceRoot ($sourcePath -replace '/', [IO.Path]::DirectorySeparatorChar)
            if (-not (Test-Path -LiteralPath $actualSource -PathType Leaf)) {
                throw "Modern Proton patched source file is missing from the workspace: $sourcePath"
            }
            $actualSourceItem = Get-Item -LiteralPath $actualSource
            $actualSourceHash = (Get-FileHash -LiteralPath $actualSource -Algorithm SHA256).Hash
            $declaredSource = $sourceByPath[$sourcePath]
            if ([long]$declaredSource.sizeBytes -ne [long]$actualSourceItem.Length -or
                -not [string]::Equals(
                    [string]$declaredSource.sha256,
                    $actualSourceHash,
                    [StringComparison]::OrdinalIgnoreCase
                )) {
                throw "Modern Proton patched source hash mismatch: $sourcePath"
            }
        }
        $workspaceSourceVerified = $true
    }

    $criticalByPath = @{}
    foreach ($module in @($provenance.criticalModules)) {
        if ($null -eq $module -or @(@('path', 'sizeBytes', 'sha256', 'format', 'machine', 'machineCode') | Where-Object {
                    $_ -notin $module.PSObject.Properties.Name
                }).Count -gt 0) {
            throw 'Modern Proton provenance criticalModules authority is incomplete.'
        }
        $modulePath = ([string]$module.path).Replace('\', '/')
        if ($modulePath -notmatch '^[A-Za-z0-9._+-]+(?:/[A-Za-z0-9._+-]+)*$' -or
            $criticalByPath.ContainsKey($modulePath) -or -not $entrySet.Contains($modulePath) -or
            [long]$module.sizeBytes -le 4096 -or [string]$module.sha256 -notmatch '^[0-9a-fA-F]{64}$') {
            throw "Modern Proton provenance critical module authority is unsafe: $modulePath"
        }
        $criticalByPath[$modulePath] = $module
    }
    foreach ($criticalEntry in $criticalEntries) {
        if (-not $criticalByPath.ContainsKey($criticalEntry)) {
            throw "Modern Proton provenance critical module is missing: $criticalEntry"
        }
    }

    $featureByPath = @{}
    foreach ($feature in @($provenance.featureEvidence)) {
        if ($null -eq $feature -or @(@('path', 'requiredStrings', 'result') | Where-Object {
                    $_ -notin $feature.PSObject.Properties.Name
                }).Count -gt 0) {
            throw 'Modern Proton provenance featureEvidence contract mismatch: incomplete entry'
        }
        $featurePath = ([string]$feature.path).Replace('\', '/')
        if ($featureByPath.ContainsKey($featurePath)) {
            throw "Modern Proton provenance featureEvidence contract mismatch: duplicate $featurePath"
        }
        $featureByPath[$featurePath] = $feature
    }
    foreach ($featurePath in $featureEvidenceContract.Keys) {
        if (-not $featureByPath.ContainsKey($featurePath) -or
            [string]$featureByPath[$featurePath].result -ne 'pass') {
            throw "Modern Proton provenance featureEvidence contract mismatch: $featurePath"
        }
        $declaredMarkers = [string[]]@($featureByPath[$featurePath].requiredStrings)
        foreach ($marker in $featureEvidenceContract[$featurePath]) {
            if ($marker -notin $declaredMarkers) {
                throw "Modern Proton provenance featureEvidence contract mismatch: $featurePath marker=$marker"
            }
        }
    }

    $probeRoot = Join-Path $env:TEMP ('gamelaucher-modern-runtime-probe-' + [guid]::NewGuid().ToString('N'))
    New-Item -ItemType Directory -Force -Path $probeRoot | Out-Null
    $verifiedModules = [Collections.Generic.List[object]]::new()
    try {
        # Probe only the six source-modified modules.  The provenance also catalogs generic
        # ntdll/bin modules, but endpoint protection on the Windows build host is known to remove
        # a loose x86_64 PE ntdll immediately after extraction.  The archive lock still binds the
        # whole archive; these six entries are the independent modern-window/text proof surface.
        $modulePaths = [string[]]@($criticalEntries | Sort-Object)
        $extractArguments = @('-xf', $ArchivePath, '-C', $probeRoot) + $modulePaths
        $extractResult = Invoke-NativeCapture -FilePath $tar -ArgumentList $extractArguments
        if ($extractResult.ExitCode -ne 0) {
            throw 'Modern Proton critical module extraction failed.'
        }
        foreach ($modulePath in $modulePaths) {
            $probe = Join-Path $probeRoot ($modulePath -replace '/', [IO.Path]::DirectorySeparatorChar)
            if (-not (Test-Path -LiteralPath $probe -PathType Leaf)) {
                throw "Modern Proton critical module extraction is incomplete: $modulePath"
            }
            $actualItem = Get-Item -LiteralPath $probe
            $actualHash = (Get-FileHash -LiteralPath $probe -Algorithm SHA256).Hash
            $declared = $criticalByPath[$modulePath]
            if ([long]$actualItem.Length -ne [long]$declared.sizeBytes -or
                -not [string]::Equals($actualHash, [string]$declared.sha256, [StringComparison]::OrdinalIgnoreCase)) {
                throw "Modern Proton critical module hash mismatch: $modulePath"
            }

            $stream = [IO.File]::OpenRead($probe)
            try {
                $header = [byte[]]::new(64)
                if ($stream.Read($header, 0, $header.Length) -ne $header.Length) {
                    throw "Modern Proton critical module header is truncated: $modulePath"
                }
                if ($header[0] -eq 0x7f -and $header[1] -eq 0x45 -and $header[2] -eq 0x4c -and $header[3] -eq 0x46) {
                    $elfClass = [int]$header[4]
                    $littleEndian = $header[5] -eq 1
                    $machineCodeValue = if ($littleEndian) {
                        [int]$header[18] -bor ([int]$header[19] -shl 8)
                    } else {
                        ([int]$header[18] -shl 8) -bor [int]$header[19]
                    }
                    $actualFormat = if ($elfClass -eq 2) { 'ELF64' } elseif ($elfClass -eq 1) { 'ELF32' } else { 'ELF-UNKNOWN' }
                    $actualMachine = if ($machineCodeValue -eq 62) { 'X86_64' } elseif ($machineCodeValue -eq 3) { 'I386' } elseif ($machineCodeValue -eq 183) { 'AARCH64' } else { "ELF-$machineCodeValue" }
                    $actualMachineCode = [string]$machineCodeValue
                } elseif ($header[0] -eq 0x4d -and $header[1] -eq 0x5a) {
                    $peOffset = [BitConverter]::ToInt32($header, 0x3c)
                    if ($peOffset -lt 0x40 -or $peOffset -gt ($stream.Length - 6)) {
                        throw "Modern Proton critical PE header offset is invalid: $modulePath"
                    }
                    [void]$stream.Seek($peOffset, [IO.SeekOrigin]::Begin)
                    $peHeader = [byte[]]::new(6)
                    if ($stream.Read($peHeader, 0, $peHeader.Length) -ne $peHeader.Length -or
                        $peHeader[0] -ne 0x50 -or $peHeader[1] -ne 0x45 -or
                        $peHeader[2] -ne 0 -or $peHeader[3] -ne 0) {
                        throw "Modern Proton critical PE signature is invalid: $modulePath"
                    }
                    $machineCodeValue = [BitConverter]::ToUInt16($peHeader, 4)
                    $actualFormat = 'PE'
                    $actualMachine = if ($machineCodeValue -eq 0x8664) { 'AMD64' } elseif ($machineCodeValue -eq 0x014c) { 'I386' } else { ('PE-{0:X4}' -f $machineCodeValue) }
                    $actualMachineCode = '0x{0:X4}' -f $machineCodeValue
                } else {
                    throw "Modern Proton critical module is not an ELF/PE binary: $modulePath"
                }
            } finally {
                $stream.Dispose()
            }
            if (-not [string]::Equals($actualFormat, [string]$declared.format, [StringComparison]::OrdinalIgnoreCase) -or
                -not [string]::Equals($actualMachine, [string]$declared.machine, [StringComparison]::OrdinalIgnoreCase) -or
                -not [string]::Equals($actualMachineCode, [string]$declared.machineCode, [StringComparison]::OrdinalIgnoreCase)) {
                throw "Modern Proton critical module authority mismatch: $modulePath"
            }
            if ($requiredModuleIdentity.Contains($modulePath)) {
                $requiredIdentity = $requiredModuleIdentity[$modulePath]
                if (-not [string]::Equals($actualFormat, [string]$requiredIdentity.format, [StringComparison]::OrdinalIgnoreCase) -or
                    -not [string]::Equals($actualMachine, [string]$requiredIdentity.machine, [StringComparison]::OrdinalIgnoreCase) -or
                    -not [string]::Equals($actualMachineCode, [string]$requiredIdentity.machineCode, [StringComparison]::OrdinalIgnoreCase)) {
                    throw "Modern Proton critical module architecture mismatch: $modulePath"
                }
            }
            if ($binaryMarkerContract.Contains($modulePath)) {
                $binaryText = [Text.Encoding]::ASCII.GetString([IO.File]::ReadAllBytes($probe))
                foreach ($marker in $binaryMarkerContract[$modulePath]) {
                    if ($binaryText.IndexOf($marker, [StringComparison]::Ordinal) -lt 0) {
                        throw "Modern Proton required binary marker is missing: $modulePath marker=$marker"
                    }
                }
            }
            $verifiedModules.Add([ordered]@{
                path = $modulePath
                sizeBytes = [long]$actualItem.Length
                sha256 = $actualHash
                format = $actualFormat
                machine = $actualMachine
                machineCode = $actualMachineCode
            })
        }
    } finally {
        if (Test-Path -LiteralPath $probeRoot -PathType Container) {
            $resolvedProbe = (Resolve-Path -LiteralPath $probeRoot).Path
            $probeItem = Get-Item -LiteralPath $resolvedProbe
            if ($probeItem.Name -notmatch '^gamelaucher-modern-runtime-probe-[0-9a-f]{32}$' -or
                -not (Test-SameDirectoryIdentity -ExpectedDirectory $env:TEMP -CandidateDirectory $probeItem.Parent.FullName)) {
                throw "Refusing to remove unexpected modern runtime probe directory: $resolvedProbe"
            }
            Remove-Item -LiteralPath $resolvedProbe -Recurse -Force
        }
    }
    return [ordered]@{
        provenance = [ordered]@{
            path = $provenancePath
            schema = [string]$provenance.schema
            result = [string]$provenance.result
            runtimeId = [string]$provenance.runtimeId
            verificationScope = [string]$provenance.verificationScope
            sourceCommit = [string]$provenance.sourceCommit
            workspaceSourceVerified = $workspaceSourceVerified
            workspacePatchFilesVerified = $patchFilesVerified
            patchCount = $patchByName.Count
            sourceFileCount = $sourceByPath.Count
            sourceFiles = @($requiredSourceFiles | ForEach-Object {
                    $declaredSource = $sourceByPath[$_]
                    [ordered]@{
                        path = $_
                        sizeBytes = [long]$declaredSource.sizeBytes
                        sha256 = [string]$declaredSource.sha256
                        workspaceMatched = [bool]($workspaceSourceVerified -and $_ -in $sourceFilesRequiringWorkspaceMatch)
                    }
                })
            criticalModuleCount = $criticalByPath.Count
            featureEvidenceCount = $featureByPath.Count
        }
        criticalEntries = $criticalEntries
        criticalModules = @($verifiedModules.ToArray() | Where-Object { $_.path -in $criticalEntries })
        featureEvidence = @($featureEvidenceContract.Keys | ForEach-Object {
            [ordered]@{ path = $_; requiredStrings = @($featureEvidenceContract[$_]); result = 'pass' }
        })
        binaryMarkerEvidence = @($binaryMarkerContract.Keys | ForEach-Object {
            [ordered]@{ path = $_; requiredStrings = @($binaryMarkerContract[$_]); result = 'pass' }
        })
    }
}

function Assert-Wine32PrefixPattern {
    param([Parameter(Mandatory)][string]$ArchivePath)
    $tar = Get-TarExecutable
    foreach ($registry in @('.wine/system.reg', '.wine/user.reg', '.wine/userdef.reg')) {
        $registryResult = Invoke-NativeCapture -FilePath $tar -ArgumentList @('-xOf', $ArchivePath, $registry)
        $text = $registryResult.StdOut
        if ($registryResult.ExitCode -ne 0 -or $text -notmatch '(?m)^#arch=win32\s*$' -or $text -match '#arch=win64') {
            throw "Wine32 prefix registry identity failed: $registry"
        }
    }
    $prefixListingResult = Invoke-NativeCapture -FilePath $tar -ArgumentList @('-tf', $ArchivePath)
    $entries = @(Get-NativeOutputLines -Result $prefixListingResult)
    if ($prefixListingResult.ExitCode -ne 0 -or $entries -match '^\.wine/drive_c/windows/syswow64(?:/|$)') {
        throw 'Wine32 prefix pattern must not contain syswow64.'
    }
    $markerResult = Invoke-NativeCapture -FilePath $tar -ArgumentList @('-xOf', $ArchivePath, '.wine/.gamelaucher-win32-prefix.json')
    if ($markerResult.ExitCode -ne 0) { throw 'Wine32 prefix marker could not be read.' }
    $markerText = $markerResult.StdOut
    $marker = $markerText | ConvertFrom-Json
    if ($marker.schema -ne 'gamelaucher.wine32-prefix-contract/v1' -or
        $marker.result -ne 'pass' -or $marker.architecture -ne 'win32') {
        throw 'Wine32 prefix marker contract mismatch.'
    }
    return [ordered]@{ architecture = 'win32'; registries = 3; hasSyswow64 = $false; marker = $marker.schema }
}

$archiveTool = Get-TarExecutable
$lockEntries = Get-LockEntries
$nativeLockEntries = Get-NativeLockEntries
$specs = @((Get-CommonSpecs) + (Get-FlavorSpecs))
$legacyArmv7GraphicsDriverAuthority = $null
$legacyArmv7NativeClosureAuthority = $null
$legacyArmv7NativeLockAuthority = $null
if ($Flavor -eq 'LegacyArmv7') {
    $nativeClosureBuilder = Join-Path $gameNativeRoot 'tools\Build-LegacyArmv7NativeClosure.ps1'
    & $nativeClosureBuilder -VerifyOnly | Out-Null
    $nativeClosureAuthorityPath = Join-Path $gameNativeRoot 'app\src\legacy\jniLibs\armeabi-v7a\legacy-armv7-native-closure-authority.json'
    $legacyArmv7NativeClosureAuthority = Get-Content -LiteralPath $nativeClosureAuthorityPath -Raw -Encoding utf8 | ConvertFrom-Json
    if ([string]$legacyArmv7NativeClosureAuthority.schema -ne 'gamelaucher.legacy-armv7-native-closure/v1' -or
        [string]$legacyArmv7NativeClosureAuthority.result -ne 'pass' -or
        [bool]$legacyArmv7NativeClosureAuthority.physicalRuntimeVerified) {
        throw 'LegacyArmv7 native closure authority is stale or invalid.'
    }

    if ($LegacyGraphicsProfile -ne 'SystemVulkan') {
        $legacyArmv7GraphicsDriverAuthority = Assert-LegacyArmv7BionicGraphicsRuntime
        $virglNativePath = Join-Path $gameNativeRoot 'app\src\legacy\jniLibs\armeabi-v7a\libvirglrenderer.so'
        $virglBuildAuthorityPath = Join-Path $gameNativeRoot 'app\src\legacy\jniLibs\armeabi-v7a\virglrenderer-armv7-build-authority.json'
        $virglNativeRelativePath = 'app/src/legacy/jniLibs/armeabi-v7a/libvirglrenderer.so'
        $virglBuildAuthorityRelativePath = 'app/src/legacy/jniLibs/armeabi-v7a/virglrenderer-armv7-build-authority.json'
        $virglClosureOutputs = @($legacyArmv7NativeClosureAuthority.libraries | Where-Object { [string]$_.name -eq 'libvirglrenderer.so' })
        if ($virglClosureOutputs.Count -ne 1 -or
            -not (Test-Path -LiteralPath $virglNativePath -PathType Leaf) -or
            -not (Test-Path -LiteralPath $virglBuildAuthorityPath -PathType Leaf)) {
            throw 'LegacyArmv7 VirGL native output or source build authority is missing.'
        }
        $legacyArmv7NativeLockAuthority = [ordered]@{
            path = $virglNativeRelativePath
            sizeBytes = [long](Get-Item -LiteralPath $virglNativePath).Length
            sha256 = (Get-FileHash -LiteralPath $virglNativePath -Algorithm SHA256).Hash.ToUpperInvariant()
            sourceAuthorityPath = $virglBuildAuthorityRelativePath
            sourceAuthoritySha256 = (Get-FileHash -LiteralPath $virglBuildAuthorityPath -Algorithm SHA256).Hash.ToUpperInvariant()
        }
        $recordedNativeLock = $nativeLockEntries[$virglNativeRelativePath]
        if ($null -eq $recordedNativeLock) {
            if ($RequireLock -and -not $WriteLock) {
                throw "Runtime lock has no native artifact entry for $virglNativeRelativePath"
            }
        } elseif (-not $WriteLock -and (
            [long]$recordedNativeLock.sizeBytes -ne [long]$legacyArmv7NativeLockAuthority.sizeBytes -or
            -not [string]::Equals([string]$recordedNativeLock.sha256, [string]$legacyArmv7NativeLockAuthority.sha256, [StringComparison]::OrdinalIgnoreCase) -or
            [string]$recordedNativeLock.sourceAuthorityPath -ne $virglBuildAuthorityRelativePath -or
            -not [string]::Equals([string]$recordedNativeLock.sourceAuthoritySha256, [string]$legacyArmv7NativeLockAuthority.sourceAuthoritySha256, [StringComparison]::OrdinalIgnoreCase))) {
            throw "Runtime native lock mismatch for $virglNativeRelativePath"
        }
        if ([long]$virglClosureOutputs[0].sizeBytes -ne [long]$legacyArmv7NativeLockAuthority.sizeBytes -or
            -not [string]::Equals([string]$virglClosureOutputs[0].sha256, [string]$legacyArmv7NativeLockAuthority.sha256, [StringComparison]::OrdinalIgnoreCase)) {
            throw 'LegacyArmv7 native closure and VirGL native lock authority disagree.'
        }
    }
}
$seen = [Collections.Generic.HashSet[string]]::new([StringComparer]::OrdinalIgnoreCase)
$resultEntries = [Collections.Generic.List[object]]::new()

foreach ($spec in $specs) {
    if (-not $seen.Add([string]$spec.AssetPath)) { throw "Duplicate runtime asset spec: $($spec.AssetPath)" }
    $sourceKind = 'repository'
    $resolvedSource = [string]$spec.Source
    $sourceUrl = ''
    if ([string]::IsNullOrWhiteSpace($resolvedSource)) {
        $sourceKind = 'download-cache'
        $resolvedSource = Get-CachePath -AssetPath $spec.AssetPath
        if (-not (Test-Path -LiteralPath $resolvedSource -PathType Leaf) -or (Get-Item -LiteralPath $resolvedSource).Length -le 0) {
            $sourceUrl = Invoke-AtomicDownload -Spec $spec -Destination $resolvedSource
        }
    }
    if (-not (Test-Path -LiteralPath $resolvedSource -PathType Leaf)) {
        throw "Required runtime input missing: $resolvedSource"
    }
    $hash = (Get-FileHash -LiteralPath $resolvedSource -Algorithm SHA256).Hash.ToUpperInvariant()
    $lockAssetPath = [string]$spec.LockAssetPath
    if ($lockEntries.ContainsKey($lockAssetPath)) {
        $expected = [string]$lockEntries[$lockAssetPath].sha256
        if (-not $WriteLock -and -not [string]::IsNullOrWhiteSpace($expected) -and $hash -ne $expected.ToUpperInvariant()) {
            throw "Runtime lock hash mismatch for $($spec.AssetPath) (lock=$lockAssetPath): $hash != $expected"
        }
    } elseif ($RequireLock) {
        throw "Runtime lock has no entry for $lockAssetPath"
    }
    $archiveEntries = Assert-ArchiveReadable -Path $resolvedSource
    $destination = Join-Path $OutputDirectory ($spec.AssetPath -replace '/', [IO.Path]::DirectorySeparatorChar)
    Copy-OrLink -Source $resolvedSource -Destination $destination
    $resultEntries.Add([ordered]@{
        assetPath = [string]$spec.AssetPath
        lockAssetPath = $lockAssetPath
        sourceKind = $sourceKind
        sourceUrl = $sourceUrl
        sizeBytes = [long](Get-Item -LiteralPath $resolvedSource).Length
        sha256 = $hash
        archiveEntries = [int]$archiveEntries
    })
}

$runtimeChain = if ($Flavor -eq 'ModernArm64') {
    $isGlibc = $ModernContainerVariant -eq 'Glibc'
    $wineArchive = if ($isGlibc) {
        Join-Path $OutputDirectory 'imagefs_gamenative.txz'
    } else {
        Join-Path $OutputDirectory 'proton-10.0-gamelauncher-modern-x86_64.txz'
    }
    $wineEntry = if ($isGlibc) { './opt/wine/bin/wine' } else { 'bin/wine' }
    $ntdllEntry = if ($isGlibc) { './opt/wine/lib/wine/x86_64-unix/ntdll.so' } else { 'lib/wine/x86_64-unix/ntdll.so' }
    $expectedMachine = 62
    $wineElf = Get-ElfIdentityFromArchive -ArchivePath $wineArchive -EntryPath $wineEntry
    $ntdllElf = Get-ElfIdentityFromArchive -ArchivePath $wineArchive -EntryPath $ntdllEntry
    if ($wineElf.elfClass -ne 2 -or $wineElf.machine -ne $expectedMachine -or
        $ntdllElf.elfClass -ne 2 -or $ntdllElf.machine -ne $expectedMachine) {
        throw "Modern Wine authority failed for ${ModernRuntimeKind}: expected ELF64 machine $expectedMachine."
    }
    $archiveAuthority = if ($isGlibc) {
        [ordered]@{
            provenance = [ordered]@{
                schema = 'gamelaucher.imagefs-wine-authority/v1'
                runtimeId = 'wine-9.2-x86_64'
                archive = 'imagefs_gamenative.txz'
                archiveSha256 = (Get-FileHash -LiteralPath $wineArchive -Algorithm SHA256).Hash
                verificationScope = 'bundled-imagefs-elf-identity'
            }
            criticalEntries = @($wineEntry, $ntdllEntry)
            criticalModules = @(
                [ordered]@{ path = $wineEntry; format = 'ELF64'; machine = 'X86_64'; machineCode = 62 },
                [ordered]@{ path = $ntdllEntry; format = 'ELF64'; machine = 'X86_64'; machineCode = 62 }
            )
            featureEvidence = @()
            binaryMarkerEvidence = @()
        }
    } else {
        $patchedSourceRoot = Join-Path (Split-Path -Parent $gameNativeRoot) 'GameNative-proton-wine'
        $patchRoot = Join-Path (Split-Path -Parent $gameNativeRoot) 'patches'
        Assert-ModernProtonArchiveAuthority `
            -ArchivePath $wineArchive `
            -PatchedSourceRoot $patchedSourceRoot `
            -PatchRoot $patchRoot
    }
    $graphicsDriverElf = $null
    if ($ModernContainerVariant -eq 'Glibc') {
        $graphicsDriverArchive = Join-Path $OutputDirectory 'graphics_driver\virgl-23.1.9-arm64.tzst'
        $graphicsDriverElf = Get-ElfIdentityFromArchive `
            -ArchivePath $graphicsDriverArchive `
            -EntryPath './usr/lib/libGL.so.1.7.0'
        if ($graphicsDriverElf.elfClass -ne 2 -or $graphicsDriverElf.machine -ne 183) {
            throw 'Modern glibc VirGL authority failed: libGL.so.1.7.0 must be ELF64 AArch64.'
        }
        $graphicsDispatchElf = Get-ElfIdentityFromArchive `
            -ArchivePath $graphicsDriverArchive `
            -EntryPath './usr/lib/libglapi.so.0'
        if ($graphicsDispatchElf.elfClass -ne 2 -or $graphicsDispatchElf.machine -ne 183) {
            throw 'Modern glibc VirGL authority failed: libglapi.so.0 must be ELF64 AArch64.'
        }
    }
    [ordered]@{
        modernRuntimeKind = $ModernRuntimeKind
        translatorKind = if ($isGlibc) {
            'Box64 glibc + ImageFS Wine 9.2 x86_64/WoW64'
        } else {
            'Box64 bionic + x86_64 Proton/WoW64'
        }
        wine = $wineElf
        ntdll = $ntdllElf
        graphicsDriver = $graphicsDriverElf
        guestElf = 'PE i386 through WoW64'
        provenance = $archiveAuthority.provenance
        criticalEntries = $archiveAuthority.criticalEntries
        criticalModules = $archiveAuthority.criticalModules
        featureEvidence = $archiveAuthority.featureEvidence
        binaryMarkerEvidence = $archiveAuthority.binaryMarkerEvidence
    }
} else {
    $wine32Path = Join-Path $OutputDirectory 'wine\wine-9.2-x86.txz'
    $wine32ArchiveAuthority = Assert-LegacyWine32ArchiveAuthority -ArchivePath $wine32Path -ProbeParentDirectory $CacheDirectory
    $wineElf = Get-ElfIdentityFromArchive -ArchivePath $wine32Path -EntryPath 'wine-9.2-x86/bin/wine'
    $ntdllElf = Get-ElfIdentityFromArchive -ArchivePath $wine32Path -EntryPath 'wine-9.2-x86/lib/wine/i386-unix/ntdll.so'
    if ($wineElf.elfClass -ne 1 -or $wineElf.machine -ne 3 -or $ntdllElf.elfClass -ne 1 -or $ntdllElf.machine -ne 3) {
        throw 'Legacy Wine32 authority failed: wine and i386-unix/ntdll.so must both be ELF32 i386.'
    }
        $prefixPattern = Assert-Wine32PrefixPattern -ArchivePath (Join-Path $OutputDirectory 'container_pattern_gamenative_win32.tzst')
    [ordered]@{
        translatorKind = 'Box86 ARM dynarec'
        wine = $wineElf
        ntdll = $ntdllElf
        runtimeDataLayout = $wine32ArchiveAuthority
        prefixPattern = $prefixPattern
    }
}

[long]$totalRuntimeBytes = 0
foreach ($entry in $resultEntries) {
    $nextSize = [long]$entry.sizeBytes
    if ($nextSize -lt 0 -or $totalRuntimeBytes -gt [long]::MaxValue - $nextSize) { throw 'Runtime bundle size exceeds Int64.' }
    $totalRuntimeBytes += $nextSize
}
$manifest = [ordered]@{
    schemaVersion = 1
    result = 'pass'
    flavor = $Flavor
    modernRuntimeKind = if ($Flavor -eq 'ModernArm64') { $ModernRuntimeKind } else { '' }
    modernContainerVariant = if ($Flavor -eq 'ModernArm64') { $ModernContainerVariant.ToLowerInvariant() } else { '' }
    runtimeDelivery = 'bundled'
    archiveTool = $archiveTool
    outputDirectory = $OutputDirectory
    artifactCount = $resultEntries.Count
    totalBytes = $totalRuntimeBytes
    artifacts = $resultEntries
    runtimeChain = $runtimeChain
    legacyArmv7GraphicsDriverAuthority = $legacyArmv7GraphicsDriverAuthority
    legacyArmv7NativeClosureAuthority = $legacyArmv7NativeClosureAuthority
    legacyArmv7NativeLockAuthority = $legacyArmv7NativeLockAuthority
    runtimeClaim = 'offline asset staging only; physical game launch verification remains mandatory'
    generatedAt = (Get-Date).ToString('o')
}
$authorityPath = Join-Path $OutputDirectory 'offline-runtime-authority.json'
$manifest | ConvertTo-Json -Depth 12 | Set-Content -LiteralPath $authorityPath -Encoding utf8
if ($WriteLock) {
    $mergedLock = Get-LockEntries
    $mergedNativeLock = Get-NativeLockEntries
    foreach ($entry in $resultEntries) {
        $mergedLock[[string]$entry.lockAssetPath] = [pscustomobject]@{
            assetPath = [string]$entry.lockAssetPath
            sizeBytes = [long]$entry.sizeBytes
            sha256 = [string]$entry.sha256
        }
    }
    if ($null -ne $legacyArmv7NativeLockAuthority) {
        $mergedNativeLock[[string]$legacyArmv7NativeLockAuthority.path] = [pscustomobject]$legacyArmv7NativeLockAuthority
    }
    [ordered]@{
        schemaVersion = 1
        artifacts = @($mergedLock.Values | Sort-Object assetPath | ForEach-Object {
            [ordered]@{ assetPath = $_.assetPath; sizeBytes = $_.sizeBytes; sha256 = $_.sha256 }
        })
        nativeArtifacts = @($mergedNativeLock.Values | Sort-Object path | ForEach-Object {
            [ordered]@{
                path = $_.path
                sizeBytes = $_.sizeBytes
                sha256 = $_.sha256
                sourceAuthorityPath = $_.sourceAuthorityPath
                sourceAuthoritySha256 = $_.sourceAuthoritySha256
            }
        })
    } | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath $LockPath -Encoding utf8
}

$manifest | ConvertTo-Json -Depth 12
Write-Host "offline_runtime_directory=$OutputDirectory"
Write-Host "offline_runtime_authority=$authorityPath"
Write-Host "offline_runtime_lock=$LockPath"

