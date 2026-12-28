# Centralize the build toolchain and writable caches for GameLauncher command
# entry points. This file is dot-sourced by project command scripts and only
# mutates the current process environment.
#
# Two authoritative modes:
#   * Local Windows development resolves the centralized D: SDK layout named by
#     VIBECODING_SDK_ROOT (default D:\vibecoding\sdk). The D:/H: SDK policy
#     applies and a missing root is a hard failure.
#   * CI and non-Windows hosts resolve the toolchain from the host environment,
#     so the same entry points run on windows-latest, ubuntu-latest and
#     macos-latest without a D: drive. Host mismatches still fail explicitly.

$gamelaucherHostOs = if ([System.Runtime.InteropServices.RuntimeInformation]::IsOSPlatform([System.Runtime.InteropServices.OSPlatform]::Windows)) {
    'windows'
} elseif ([System.Runtime.InteropServices.RuntimeInformation]::IsOSPlatform([System.Runtime.InteropServices.OSPlatform]::Linux)) {
    'linux'
} elseif ([System.Runtime.InteropServices.RuntimeInformation]::IsOSPlatform([System.Runtime.InteropServices.OSPlatform]::OSX)) {
    'macos'
} else {
    'unknown'
}
$gamelaucherIsCiHost = ($env:CI -eq 'true') -or ($env:GITHUB_ACTIONS -eq 'true')

if ($gamelaucherHostOs -eq 'windows') {
    if ([string]::IsNullOrWhiteSpace($env:SystemRoot)) {
        $env:SystemRoot = [Environment]::GetFolderPath('Windows')
    }
    if ([string]::IsNullOrWhiteSpace($env:SystemDrive)) {
        $env:SystemDrive = [IO.Path]::GetPathRoot($env:SystemRoot).TrimEnd('\', '/')
    }
    if ([string]::IsNullOrWhiteSpace($env:ProgramFiles)) {
        $env:ProgramFiles = [Environment]::GetFolderPath('ProgramFiles')
    }
    if ([string]::IsNullOrWhiteSpace(${env:ProgramFiles(x86)})) {
        ${env:ProgramFiles(x86)} = [Environment]::GetFolderPath('ProgramFilesX86')
    }
    if ([string]::IsNullOrWhiteSpace($env:ProgramData)) {
        $systemDriveRoot = [IO.Path]::GetPathRoot($env:SystemRoot)
        $programData = Join-Path $systemDriveRoot 'ProgramData'
        if (-not (Test-Path -LiteralPath $programData -PathType Container)) {
            throw "System ProgramData directory not found: $programData"
        }
        $env:ProgramData = $programData
    }

    $requiredPathExtensions = @('.COM', '.EXE', '.BAT', '.CMD')
    $existingPathExtensions = @(
        $env:PATHEXT -split ';' |
            ForEach-Object { $_.Trim().ToUpperInvariant() } |
            Where-Object { -not [string]::IsNullOrWhiteSpace($_) }
    )
    $env:PATHEXT = (@($requiredPathExtensions) + @(
        $existingPathExtensions | Where-Object { $_ -notin $requiredPathExtensions }
    )) -join ';'
    if ([string]::IsNullOrWhiteSpace($env:LOCALAPPDATA)) {
        $env:LOCALAPPDATA = [Environment]::GetFolderPath('LocalApplicationData')
    }
    if ([string]::IsNullOrWhiteSpace($env:APPDATA)) {
        $env:APPDATA = [Environment]::GetFolderPath('ApplicationData')
    }
    if ([string]::IsNullOrWhiteSpace($env:USERPROFILE)) {
        $env:USERPROFILE = [Environment]::GetFolderPath('UserProfile')
    }
}

$centralSdkRoot = if ([string]::IsNullOrWhiteSpace($env:VIBECODING_SDK_ROOT)) {
    'D:\vibecoding\sdk'
} else {
    $env:VIBECODING_SDK_ROOT
}
$centralSdkRoot = [IO.Path]::GetFullPath($centralSdkRoot).TrimEnd('\', '/')
$requiredRoot = [IO.Path]::GetFullPath('D:\vibecoding\sdk').TrimEnd('\', '/')
$useCentralSdk = ($gamelaucherHostOs -eq 'windows') -and (Test-Path -LiteralPath $requiredRoot -PathType Container)

if ($useCentralSdk) {
    if (-not $centralSdkRoot.Equals($requiredRoot, [StringComparison]::OrdinalIgnoreCase)) {
        throw "VIBECODING_SDK_ROOT must be the central D: SDK root: $requiredRoot"
    }

    $flutterRoot = Join-Path $centralSdkRoot 'flutter'
    $androidRoot = Join-Path $centralSdkRoot 'android'
    $javaRoot = Join-Path $centralSdkRoot 'jdk'
    $cacheRoot = Join-Path $centralSdkRoot 'cache'
    $rustRoot = Join-Path $centralSdkRoot 'rust'
    $msysRoot = Join-Path $centralSdkRoot 'msys64'
    $visualStudioRoot = Join-Path $centralSdkRoot 'visual-studio-build-tools-vs2022'
    $visualStudioToolsetVersion = $null
    $visualStudioToolsetRoot = $null
    $visualStudioCompilerBin = $null
    $visualStudioIncludePaths = @()
    $visualStudioLibraryPaths = @()
    $visualStudioToolsetVersionFile = Join-Path $visualStudioRoot 'VC/Auxiliary/Build/Microsoft.VCToolsVersion.default.txt'
    if (Test-Path -LiteralPath $visualStudioToolsetVersionFile -PathType Leaf) {
        $visualStudioToolsetVersion = (Get-Content -LiteralPath $visualStudioToolsetVersionFile -Raw).Trim()
        $visualStudioToolsetRoot = Join-Path $visualStudioRoot "VC/Tools/MSVC/$visualStudioToolsetVersion"
        if (Test-Path -LiteralPath $visualStudioToolsetRoot -PathType Container) {
            $visualStudioCompilerBin = Join-Path $visualStudioToolsetRoot 'bin/Hostx64/x64'
            $visualStudioIncludePaths = @(
                (Join-Path $visualStudioToolsetRoot 'include')
            ) | Where-Object { Test-Path -LiteralPath $_ -PathType Container }
            $visualStudioLibraryPaths = @(
                (Join-Path $visualStudioToolsetRoot 'lib/x64')
            ) | Where-Object { Test-Path -LiteralPath $_ -PathType Container }
        }
    }
    $windowsSdkRoot = Join-Path $centralSdkRoot 'windows-sdk'
    $windowsSdkVersion = $null
    $windowsSdkVersionRoot = Join-Path $windowsSdkRoot 'Include'
    if (Test-Path -LiteralPath $windowsSdkVersionRoot -PathType Container) {
        $windowsSdkVersion = Get-ChildItem -LiteralPath $windowsSdkVersionRoot -Directory -ErrorAction SilentlyContinue |
            Where-Object {
                $_.Name -match '^\d+\.\d+\.\d+\.\d+$' -and
                (Test-Path -LiteralPath (Join-Path $windowsSdkRoot "bin/$($_.Name)/x64/rc.exe") -PathType Leaf) -and
                (Test-Path -LiteralPath (Join-Path $windowsSdkRoot "Lib/$($_.Name)/ucrt/x64") -PathType Container) -and
                (Test-Path -LiteralPath (Join-Path $windowsSdkRoot "Lib/$($_.Name)/um/x64") -PathType Container)
            } |
            Sort-Object { [version]$_.Name } -Descending |
            Select-Object -First 1
    }
    $hostGit = Get-Command git.exe -ErrorAction SilentlyContinue | Select-Object -First 1
    $hostGitRoot = if ($null -ne $hostGit) {
        Split-Path -Parent $hostGit.Source
    } else {
        $null
    }

    $requiredTools = @(
        (Join-Path $flutterRoot 'bin/flutter.bat'),
        (Join-Path $androidRoot 'platform-tools/adb.exe'),
        (Join-Path $javaRoot 'bin/java.exe')
    )
    foreach ($requiredTool in $requiredTools) {
        if (-not (Test-Path -LiteralPath $requiredTool -PathType Leaf)) {
            throw "Required central SDK tool is missing: $requiredTool"
        }
    }

    $cachePaths = [ordered]@{
        LOCALAPPDATA = (Join-Path $cacheRoot 'local-app-data')
        PUB_CACHE = (Join-Path $cacheRoot 'pub')
        GRADLE_USER_HOME = (Join-Path $cacheRoot 'gradle')

        ANDROID_USER_HOME = (Join-Path $cacheRoot 'android-user')
        ANDROID_AVD_HOME = (Join-Path $cacheRoot 'android-avd')
        TEMP = (Join-Path $cacheRoot 'temp')
        TMP = (Join-Path $cacheRoot 'temp')
        NUGET_PACKAGES = (Join-Path $cacheRoot 'nuget')
        VCPKG_DEFAULT_BINARY_CACHE = (Join-Path $cacheRoot 'vcpkg/archives')
    }
    foreach ($entry in $cachePaths.GetEnumerator()) {
        New-Item -ItemType Directory -Force -Path $entry.Value | Out-Null
        [Environment]::SetEnvironmentVariable($entry.Key, $entry.Value, 'Process')
    }

    $env:VIBECODING_SDK_ROOT = $centralSdkRoot
    $env:FLUTTER_ROOT = $flutterRoot
    $env:ANDROID_HOME = $androidRoot
    $env:ANDROID_SDK_ROOT = $androidRoot
    $env:JAVA_HOME = $javaRoot
    $env:CARGO_HOME = Join-Path $rustRoot 'cargo'
    $env:RUSTUP_HOME = Join-Path $rustRoot 'rustup'
    $env:MSYS2_ROOT = $msysRoot
    $env:GAMELAUCHER_VISUAL_STUDIO_ROOT = $visualStudioRoot

    $windowsSdkBin = $null
    $windowsSdkDebugUcrtBin = $null
    $windowsSdkIncludePaths = @()
    $windowsSdkLibraryPaths = @()

    if ($null -ne $windowsSdkVersion) {
        $windowsSdkVersionName = $windowsSdkVersion.Name
        $windowsSdkRootWithSeparator = $windowsSdkRoot.TrimEnd('\', '/') + '\'
        $windowsSdkVersionWithSeparator = $windowsSdkVersionName + '\'
        $windowsSdkBin = Join-Path $windowsSdkRoot "bin/$windowsSdkVersionName/x64"
        $windowsSdkDebugUcrtBin = Join-Path $windowsSdkRoot "bin/$windowsSdkVersionName/x64/ucrt"
        if (-not (Test-Path -LiteralPath $windowsSdkDebugUcrtBin -PathType Container)) {
            $windowsSdkDebugUcrtBin = $null
        }
        $windowsSdkIncludePaths = @(

            (Join-Path $windowsSdkRoot "Include/$windowsSdkVersionName/ucrt"),
            (Join-Path $windowsSdkRoot "Include/$windowsSdkVersionName/um"),
            (Join-Path $windowsSdkRoot "Include/$windowsSdkVersionName/shared"),
            (Join-Path $windowsSdkRoot "Include/$windowsSdkVersionName/winrt"),
            (Join-Path $windowsSdkRoot "Include/$windowsSdkVersionName/cppwinrt")
        ) | Where-Object { Test-Path -LiteralPath $_ -PathType Container }
        $windowsSdkLibraryPaths = @(
            (Join-Path $windowsSdkRoot "Lib/$windowsSdkVersionName/ucrt/x64"),
            (Join-Path $windowsSdkRoot "Lib/$windowsSdkVersionName/um/x64")
        ) | Where-Object { Test-Path -LiteralPath $_ -PathType Container }

        $env:WindowsSdkDir = $windowsSdkRootWithSeparator
        $env:WindowsSDKVersion = $windowsSdkVersionWithSeparator
        $env:WindowsSDKLibVersion = $windowsSdkVersionWithSeparator
        $env:WindowsSdkVerBinPath = (Join-Path $windowsSdkRoot "bin/$windowsSdkVersionName").TrimEnd('\', '/') + '\'
        $env:UniversalCRTSdkDir = $windowsSdkRootWithSeparator
        $env:UCRTVersion = $windowsSdkVersionName

        $existingIncludePaths = @($env:INCLUDE -split ';' | Where-Object { -not [string]::IsNullOrWhiteSpace($_) })
        $env:INCLUDE = (@($windowsSdkIncludePaths) + @($existingIncludePaths | Where-Object {
            $candidate = $_
            -not ($windowsSdkIncludePaths | Where-Object { $_.Equals($candidate, [StringComparison]::OrdinalIgnoreCase) })
        })) -join ';'
        $existingLibraryPaths = @($env:LIB -split ';' | Where-Object { -not [string]::IsNullOrWhiteSpace($_) })
        $env:LIB = (@($windowsSdkLibraryPaths) + @($existingLibraryPaths | Where-Object {
            $candidate = $_
            -not ($windowsSdkLibraryPaths | Where-Object { $_.Equals($candidate, [StringComparison]::OrdinalIgnoreCase) })
        })) -join ';'
    }

    if ($null -ne $visualStudioToolsetRoot) {
        $env:VCToolsInstallDir = $visualStudioToolsetRoot.TrimEnd('\', '/') + '\'
        $env:VCToolsVersion = $visualStudioToolsetVersion
        $env:VCINSTALLDIR = (Join-Path $visualStudioRoot 'VC').TrimEnd('\', '/') + '\'

        $existingIncludePaths = @($env:INCLUDE -split ';' | Where-Object { -not [string]::IsNullOrWhiteSpace($_) })
        $env:INCLUDE = (@($visualStudioIncludePaths) + @($existingIncludePaths | Where-Object {
            $candidate = $_
            -not ($visualStudioIncludePaths | Where-Object { $_.Equals($candidate, [StringComparison]::OrdinalIgnoreCase) })
        })) -join ';'
        $existingLibraryPaths = @($env:LIB -split ';' | Where-Object { -not [string]::IsNullOrWhiteSpace($_) })
        $env:LIB = (@($visualStudioLibraryPaths) + @($existingLibraryPaths | Where-Object {
            $candidate = $_
            -not ($visualStudioLibraryPaths | Where-Object { $_.Equals($candidate, [StringComparison]::OrdinalIgnoreCase) })
        })) -join ';'
    }

    $visualStudioDebugCrt = $null
    $visualStudioRedistRoot = Join-Path $visualStudioRoot 'VC/Redist/MSVC'
    if (Test-Path -LiteralPath $visualStudioRedistRoot -PathType Container) {
        $visualStudioDebugCrtVersion = Get-ChildItem -LiteralPath $visualStudioRedistRoot -Directory -ErrorAction SilentlyContinue |
            Where-Object {
                $_.Name -match '^\d+\.\d+\.\d+$' -and
                (Test-Path -LiteralPath (Join-Path $_.FullName 'debug_nonredist/x64/Microsoft.VC143.DebugCRT') -PathType Container)
            } |
            Sort-Object { [version]$_.Name } -Descending |
            Select-Object -First 1
        if ($null -ne $visualStudioDebugCrtVersion) {
            $visualStudioDebugCrt = Join-Path $visualStudioDebugCrtVersion.FullName 'debug_nonredist/x64/Microsoft.VC143.DebugCRT'
        }
    }

    $prependPaths = @(

        [Environment]::SystemDirectory,
        $visualStudioDebugCrt,
        $visualStudioCompilerBin,
        $windowsSdkDebugUcrtBin,
        $windowsSdkBin,
        $hostGitRoot,

        (Join-Path $flutterRoot 'bin'),
        (Join-Path $androidRoot 'platform-tools'),
        (Join-Path $javaRoot 'bin'),
        (Join-Path $centralSdkRoot 'tools/nuget'),
        (Join-Path $env:CARGO_HOME 'bin'),
        (Join-Path $msysRoot 'usr/bin'),
        (Join-Path $msysRoot 'mingw64/bin')
    ) | Where-Object {
        -not [string]::IsNullOrWhiteSpace($_) -and
        (Test-Path -LiteralPath $_)
    }

    $existingPaths = @($env:PATH -split ';' | Where-Object { -not [string]::IsNullOrWhiteSpace($_) })
    $env:PATH = (@($prependPaths) + @($existingPaths | Where-Object {
        $candidate = $_
        -not ($prependPaths | Where-Object { $_.Equals($candidate, [StringComparison]::OrdinalIgnoreCase) })
    })) -join ';'
} else {
    if ($gamelaucherHostOs -eq 'windows' -and -not $gamelaucherIsCiHost) {
        throw "Local Windows builds require the centralized SDK root: $requiredRoot"
    }

    # Host toolchain mode: keep writable caches inside a scoped root and resolve
    # every tool from the host environment.
    $hostSdkRoot = if ([string]::IsNullOrWhiteSpace($env:GAMELAUCHER_HOST_SDK_ROOT)) {
        Join-Path ([IO.Path]::GetTempPath()) 'gamelaucher-host-sdk'
    } else {
        $env:GAMELAUCHER_HOST_SDK_ROOT
    }
    $hostSdkRoot = [IO.Path]::GetFullPath($hostSdkRoot).TrimEnd('\', '/')
    $hostCacheRoot = Join-Path $hostSdkRoot 'cache'
    $hostCachePaths = [ordered]@{
        PUB_CACHE = (Join-Path $hostCacheRoot 'pub')
        GRADLE_USER_HOME = (Join-Path $hostCacheRoot 'gradle')
        ANDROID_USER_HOME = (Join-Path $hostCacheRoot 'android-user')
        TEMP = (Join-Path $hostCacheRoot 'temp')
        TMP = (Join-Path $hostCacheRoot 'temp')
    }
    foreach ($hostCacheEntry in $hostCachePaths.GetEnumerator()) {
        New-Item -ItemType Directory -Force -Path $hostCacheEntry.Value | Out-Null
        [Environment]::SetEnvironmentVariable($hostCacheEntry.Key, $hostCacheEntry.Value, 'Process')
    }

    # VIBECODING_SDK_ROOT must stay a legal path: relocated Visual Studio
    # discovery compares the registered instance against it.
    $env:VIBECODING_SDK_ROOT = $hostSdkRoot

    $hostFlutterCommand = Get-Command flutter -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($hostFlutterCommand -and -not [string]::IsNullOrWhiteSpace($hostFlutterCommand.Source)) {
        $env:FLUTTER_ROOT = Split-Path -Parent (Split-Path -Parent $hostFlutterCommand.Source)
    }
    $hostJavaCommand = Get-Command java -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($hostJavaCommand -and -not [string]::IsNullOrWhiteSpace($hostJavaCommand.Source)) {
        $env:JAVA_HOME = Split-Path -Parent (Split-Path -Parent $hostJavaCommand.Source)
    }
    if ([string]::IsNullOrWhiteSpace($env:ANDROID_SDK_ROOT) -and -not [string]::IsNullOrWhiteSpace($env:ANDROID_HOME)) {
        $env:ANDROID_SDK_ROOT = $env:ANDROID_HOME
    } elseif (-not [string]::IsNullOrWhiteSpace($env:ANDROID_SDK_ROOT)) {
        $env:ANDROID_HOME = $env:ANDROID_SDK_ROOT
    }

    if ($gamelaucherHostOs -eq 'windows') {
        # Point relocated Visual Studio discovery at a non-existent placeholder
        # so Windows CI defers to the vswhere-registered host toolchain instead
        # of a D: shim.
        $env:GAMELAUCHER_VISUAL_STUDIO_ROOT = Join-Path $hostSdkRoot 'host-visual-studio'
    }
}

Remove-Variable centralSdkRoot, requiredRoot, useCentralSdk, flutterRoot, androidRoot, javaRoot, cacheRoot, rustRoot, msysRoot, visualStudioRoot, visualStudioToolsetVersion, visualStudioToolsetRoot, visualStudioCompilerBin, visualStudioIncludePaths, visualStudioLibraryPaths, visualStudioToolsetVersionFile, visualStudioRedistRoot, visualStudioDebugCrtVersion, visualStudioDebugCrt, windowsSdkRoot, windowsSdkVersion, windowsSdkVersionRoot, windowsSdkVersionName, windowsSdkRootWithSeparator, windowsSdkVersionWithSeparator, windowsSdkBin, windowsSdkDebugUcrtBin, windowsSdkIncludePaths, windowsSdkLibraryPaths, existingIncludePaths, existingLibraryPaths, hostGit, hostGitRoot, requiredTools, requiredTool, cachePaths, entry, prependPaths, existingPaths, hostSdkRoot, hostCacheRoot, hostCachePaths, hostCacheEntry, hostFlutterCommand, hostJavaCommand, gamelaucherHostOs, gamelaucherIsCiHost, requiredPathExtensions, existingPathExtensions, systemDriveRoot, programData -ErrorAction SilentlyContinue
