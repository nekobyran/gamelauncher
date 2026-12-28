function Get-ExcludedGamePaths {
    param([AllowEmptyCollection()][string[]]$Values, [Parameter(Mandatory)][string]$StartFile)
    $paths = [Collections.Generic.HashSet[string]]::new([StringComparer]::OrdinalIgnoreCase)
    foreach ($value in $Values) {
        $relative = Get-NormalizedRelativePath -Value $value
        if (@($relative.Split('/') | Where-Object { $_ -in @('', '.', '..') }).Count -ne 0) {
            throw "Unsafe excluded game path: $value"
        }
        if ([string]::Equals($relative, $StartFile, [StringComparison]::OrdinalIgnoreCase)) {
            throw 'StartFile cannot be excluded from the game payload.'
        }
        [void]$paths.Add($relative)
    }
    return ,$paths
}

function Test-FilesByteEqual {
    param(
        [Parameter(Mandatory)][string]$Left,
        [Parameter(Mandatory)][string]$Right
    )
    $leftInfo = Get-Item -LiteralPath $Left
    $rightInfo = Get-Item -LiteralPath $Right
    if ([long]$leftInfo.Length -ne [long]$rightInfo.Length) { return $false }
    $bufferSize = 4MB
    $leftBuffer = [byte[]]::new($bufferSize)
    $rightBuffer = [byte[]]::new($bufferSize)
    $leftStream = [IO.File]::Open($Left, [IO.FileMode]::Open, [IO.FileAccess]::Read, [IO.FileShare]::Read)
    $rightStream = [IO.File]::Open($Right, [IO.FileMode]::Open, [IO.FileAccess]::Read, [IO.FileShare]::Read)
    try {
        while ($true) {
            $leftRead = 0
            while ($leftRead -lt $bufferSize) {
                $read = $leftStream.Read($leftBuffer, $leftRead, $bufferSize - $leftRead)
                if ($read -eq 0) { break }
                $leftRead += $read
            }
            $rightRead = 0
            while ($rightRead -lt $bufferSize) {
                $read = $rightStream.Read($rightBuffer, $rightRead, $bufferSize - $rightRead)
                if ($read -eq 0) { break }
                $rightRead += $read
            }
            if ($leftRead -ne $rightRead) { return $false }
            if ($leftRead -eq 0) { return $true }
            if (-not [Linq.Enumerable]::SequenceEqual($leftBuffer, $rightBuffer)) { return $false }
        }
    } finally {
        $leftStream.Dispose()
        $rightStream.Dispose()
    }
}

function Read-DuplicateResourceManifest {
    param(
        [AllowEmptyString()][string]$ManifestPath,
        [Parameter(Mandatory)][string]$SourceRoot,
        $Closure,
        [switch]$TemplateMode
    )
    if ([string]::IsNullOrWhiteSpace($ManifestPath)) { return $null }
    if ($TemplateMode) { throw 'DuplicateResourceManifest is not valid in generic template mode.' }

    $resolvedPath = (Resolve-Path -LiteralPath $ManifestPath).Path
    $document = Get-Content -LiteralPath $resolvedPath -Raw -Encoding utf8 | ConvertFrom-Json -AsHashtable
    if ($null -eq $document -or -not $document.ContainsKey('groups') -or $null -eq $document.groups) {
        throw 'Duplicate resource manifest must contain groups[].paths.'
    }

    $pathOwners = [Collections.Generic.HashSet[string]]::new([StringComparer]::OrdinalIgnoreCase)
    $aliasByPath = [Collections.Generic.Dictionary[string, string]]::new([StringComparer]::Ordinal)
    $groups = [Collections.Generic.List[object]]::new()
    $originalPaths = [Collections.Generic.List[string]]::new()
    $rootPrefix = [IO.Path]::GetFullPath($SourceRoot).TrimEnd('\', '/') + [IO.Path]::DirectorySeparatorChar
    $groupIndex = 0
    foreach ($group in @($document.groups)) {
        $groupIndex++
        if ($null -eq $group -or -not $group.ContainsKey('paths')) {
            throw "Duplicate resource group $groupIndex has no paths."
        }
        $rawPaths = @($group.paths)
        if ($rawPaths.Count -lt 2) {
            throw "Duplicate resource group $groupIndex must contain at least two paths."
        }

        $normalizedPaths = [Collections.Generic.List[string]]::new()
        $staticGroup = $true
        foreach ($rawPath in $rawPaths) {
            $relative = Get-NormalizedRelativePath -Value ([string]$rawPath)
            if ($relative -match '[\x00-\x1f:]') { throw "Unsafe duplicate resource path: $relative" }
            $extension = [IO.Path]::GetExtension($relative).ToLowerInvariant()
            if ($extension -notin @('.sff', '.snd', '.png')) {
                $staticGroup = $false
                break
            }
            $normalizedPaths.Add($relative)
        }
        if (-not $staticGroup) { continue }
        $actualPaths = [Collections.Generic.List[string]]::new()
        foreach ($relative in $normalizedPaths) {
            $actualPaths.Add((Resolve-ActualCasePath -Root $SourceRoot -RelativePath $relative).RelativePath)
        }
        $normalizedPaths = $actualPaths

        $groupPaths = [Collections.Generic.HashSet[string]]::new([StringComparer]::OrdinalIgnoreCase)
        foreach ($relative in $normalizedPaths) {
            if (Test-IgnoredGamePath $relative) { throw "Duplicate resource path is ignored by staging: $relative" }
            if (-not (Test-GamePathInClosure -RelativePath $relative -Closure $Closure)) {
                throw "Duplicate resource path is outside the selected game closure: $relative"
            }
            $absolutePath = (Resolve-ActualCasePath -Root $SourceRoot -RelativePath $relative).FullPath
            if (-not $absolutePath.StartsWith($rootPrefix, [StringComparison]::OrdinalIgnoreCase)) {
                throw "Duplicate resource path escapes GameDirectory: $relative"
            }
            if (-not $groupPaths.Add($relative) -or -not $pathOwners.Add($relative)) {
                throw "Ambiguous or duplicate case-insensitive resource path: $relative"
            }
            $originalPaths.Add($relative)
        }

        $declaredSize = $null
        if ($group.ContainsKey('sizeBytes')) {
            $declaredSize = [long]$group.sizeBytes
        } elseif ($group.ContainsKey('size')) {
            $declaredSize = [long]$group.size
        }
        if ($null -ne $declaredSize -and $declaredSize -lt 0) {
            throw "Duplicate resource group $groupIndex has a negative size."
        }
        foreach ($relative in $normalizedPaths) {
            $absolutePath = (Resolve-ActualCasePath -Root $SourceRoot -RelativePath $relative).FullPath
            if ($null -ne $declaredSize -and [long](Get-Item -LiteralPath $absolutePath).Length -ne $declaredSize) {
                throw "Duplicate resource size mismatch in group $groupIndex`: $relative"
            }
        }

        $canonicalPath = $normalizedPaths[0]
        $canonicalAbsolute = (Resolve-ActualCasePath -Root $SourceRoot -RelativePath $canonicalPath).FullPath
        for ($pathIndex = 1; $pathIndex -lt $normalizedPaths.Count; $pathIndex++) {
            $aliasPath = $normalizedPaths[$pathIndex]
            $aliasAbsolute = (Resolve-ActualCasePath -Root $SourceRoot -RelativePath $aliasPath).FullPath
            if (-not (Test-FilesByteEqual -Left $canonicalAbsolute -Right $aliasAbsolute)) {
                throw "Duplicate resource bytes differ in group $groupIndex`: $canonicalPath <> $aliasPath"
            }
            $aliasByPath.Add($aliasPath, $canonicalPath)
        }
        $groups.Add([ordered]@{
            canonicalPath = $canonicalPath
            paths = @($normalizedPaths)
            sizeBytes = if ($null -eq $declaredSize) { $null } else { $declaredSize }
        })
    }

    return [pscustomobject]@{
        Path = $resolvedPath
        Groups = @($groups)
        OriginalPaths = @($originalPaths)
        AliasByPath = $aliasByPath
        AliasCount = $aliasByPath.Count
    }
}

function Read-WindowsGameClosureManifest {
    param(
        [AllowEmptyString()][string]$ManifestPath,
        [Parameter(Mandatory)][string]$SourceRoot,
        [Parameter(Mandatory)][string]$StartRelative
    )
    if ([string]::IsNullOrWhiteSpace($ManifestPath)) { return $null }
    $resolvedPath = (Resolve-Path -LiteralPath $ManifestPath).Path
    $document = Get-Content -LiteralPath $resolvedPath -Raw -Encoding utf8 | ConvertFrom-Json -AsHashtable
    if ([string]$document.schema -ne 'gamelaucher.windows-game-closure/v1' -or
        [string]$document.selectionMode -ne 'exact-allow-list') {
        throw 'Game closure manifest must use gamelaucher.windows-game-closure/v1 exact-allow-list.'
    }
    $includeFiles = @($document.includeFiles | ForEach-Object { Get-NormalizedRelativePath ([string]$_) })
    $includeDirectories = @($document.includeDirectories | ForEach-Object {
        (Get-NormalizedRelativePath ([string]$_).TrimEnd('/'))
    })
    if ($includeFiles.Count -eq 0 -and $includeDirectories.Count -eq 0) {
        throw 'Game closure manifest contains no allowed files or directories.'
    }
    $fileSet = [Collections.Generic.HashSet[string]]::new([StringComparer]::OrdinalIgnoreCase)
    foreach ($relative in $includeFiles) {
        if (-not $fileSet.Add($relative)) { throw "Duplicate game closure file: $relative" }
        if (-not (Test-Path -LiteralPath (Join-Path $SourceRoot ($relative -replace '/', '\')) -PathType Leaf)) {
            throw "Game closure file is missing: $relative"
        }
    }
    $directorySet = [Collections.Generic.HashSet[string]]::new([StringComparer]::OrdinalIgnoreCase)
    foreach ($relative in $includeDirectories) {
        if (-not $directorySet.Add($relative)) { throw "Duplicate game closure directory: $relative" }
        if (-not (Test-Path -LiteralPath (Join-Path $SourceRoot ($relative -replace '/', '\')) -PathType Container)) {
            throw "Game closure directory is missing: $relative"
        }
    }
    $startAllowed = $fileSet.Contains($StartRelative)
    if (-not $startAllowed) {
        foreach ($directory in $directorySet) {
            if ($StartRelative.StartsWith($directory + '/', [StringComparison]::OrdinalIgnoreCase)) {
                $startAllowed = $true
                break
            }
        }
    }
    if (-not $startAllowed) { throw 'Game closure manifest does not retain StartFile.' }
    $expectedExecutableHash = [string]$document.startFileSha256
    if ($expectedExecutableHash -notmatch '^[A-Fa-f0-9]{64}$') {
        throw 'Game closure manifest startFileSha256 is invalid.'
    }
    $actualExecutableHash = (Get-FileHash -LiteralPath (Join-Path $SourceRoot ($StartRelative -replace '/', '\')) -Algorithm SHA256).Hash
    if (-not $actualExecutableHash.Equals($expectedExecutableHash, [StringComparison]::OrdinalIgnoreCase)) {
        throw 'Game closure manifest StartFile hash does not match the selected game.'
    }
    return [pscustomobject]@{
        Path = $resolvedPath
        Sha256 = (Get-FileHash -LiteralPath $resolvedPath -Algorithm SHA256).Hash.ToUpperInvariant()
        Document = $document
        IncludeFiles = $fileSet
        IncludeDirectories = $directorySet
    }
}

function Test-GamePathInClosure {
    param([Parameter(Mandatory)][string]$RelativePath, $Closure)
    if ($null -eq $Closure) { return $true }
    if ($Closure.IncludeFiles.Contains($RelativePath)) { return $true }
    foreach ($directory in $Closure.IncludeDirectories) {
        if ($RelativePath.StartsWith($directory + '/', [StringComparison]::OrdinalIgnoreCase)) { return $true }
    }
    return $false
}

function Read-DirectApkEntryBytes {
    param([Parameter(Mandatory)]$Entry)
    $stream = $Entry.Open()
    $memory = [IO.MemoryStream]::new()
    try {
        $stream.CopyTo($memory)
        return ,$memory.ToArray()
    } finally {
        $memory.Dispose()
        $stream.Dispose()
    }
}

function Test-ReusableDirectApkManifest {
    param(
        [Parameter(Mandatory)][string]$ApkPath,
        [Parameter(Mandatory)][string]$ManifestPath,
        [AllowEmptyString()][string]$PreviousManifestPath = '',
        [switch]$StreamGamePayload
    )
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $archive = [IO.Compression.ZipFile]::OpenRead($ApkPath)
    try {
        $entries = @($archive.Entries | Where-Object { $_.FullName -ceq 'assets/gamelaucher_packed_game/manifest.json' })
        if ($entries.Count -ne 1) { throw 'Reusable APK must contain exactly one packed manifest.' }
        [byte[]]$embeddedBytes = Read-DirectApkEntryBytes -Entry $entries[0]
        [byte[]]$stagedBytes = [IO.File]::ReadAllBytes($ManifestPath)
        $identical = [Linq.Enumerable]::SequenceEqual[byte]($embeddedBytes, $stagedBytes)
        if (-not $StreamGamePayload) {
            if (-not $identical) { throw 'Reusable APK packed manifest does not match the staged manifest.' }
            return $false
        }

        $gameRoot = 'assets/gamelaucher_packed_game/game'
        if (@($archive.Entries | Where-Object {
                $_.FullName -ceq $gameRoot -or $_.FullName.StartsWith($gameRoot + '/', [StringComparison]::Ordinal)
            }).Count -ne 0) {
            throw 'StreamGamePayload requires a reusable Gradle APK without embedded game payload.'
        }
        $previous = @($archive.Entries | Where-Object { $_.FullName -ceq 'assets/gamelaucher_packed_game/previous-manifest.json' })
        if ([string]::IsNullOrWhiteSpace($PreviousManifestPath)) {
            if ($previous.Count -ne 0) { throw 'Reusable APK has an unexpected previous game manifest.' }
        } else {
            if ($previous.Count -ne 1) { throw 'Reusable APK must contain the staged previous game manifest.' }
            [byte[]]$oldPrevious = Read-DirectApkEntryBytes -Entry $previous[0]
            [byte[]]$newPrevious = [IO.File]::ReadAllBytes($PreviousManifestPath)
            if (-not [Linq.Enumerable]::SequenceEqual[byte]($oldPrevious, $newPrevious)) {
                throw 'Reusable APK previous game manifest differs from the staged manifest.'
            }
        }
        if ($identical) { return $false }

        $oldJson = [Text.Encoding]::UTF8.GetString($embeddedBytes).TrimStart([char]0xFEFF)
        $newJson = [Text.Encoding]::UTF8.GetString($stagedBytes).TrimStart([char]0xFEFF)
        $oldNode = [Text.Json.Nodes.JsonNode]::Parse($oldJson)
        $newNode = [Text.Json.Nodes.JsonNode]::Parse($newJson)
        foreach ($node in @($oldNode, $newNode)) {
            $document = $node.AsObject()
            if ($document['files'] -isnot [Text.Json.Nodes.JsonArray] -or
                $null -eq $document['totalSizeBytes'] -or $null -eq $document['packageFormat'] -or
                $document['totalSizeBytes'].GetValue[long]() -lt 0 -or
                $document['packageFormat'].GetValue[int]() -notin @(2, 3)) {
                throw 'Reusable APK packed manifest has invalid payload fields.'
            }
            foreach ($field in @('files', 'totalSizeBytes', 'packageFormat')) { [void]$document.Remove($field) }
            if ($null -ne $document['gameClosure']) {
                $closure = $document['gameClosure'].AsObject()
                foreach ($field in @('sourceFiles', 'sourceBytes', 'packedFiles', 'packedBytes', 'physicalPackedBytes', 'prunedFiles', 'prunedBytes')) {
                    [void]$closure.Remove($field)
                }
            }
        }
        if (-not [Text.Json.Nodes.JsonNode]::DeepEquals($oldNode, $newNode)) {
            throw 'Reusable APK packed manifest contains identity or configuration drift.'
        }
        return $true
    } finally {
        $archive.Dispose()
    }
}
