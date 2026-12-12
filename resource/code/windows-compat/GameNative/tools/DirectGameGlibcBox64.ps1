# Box64's NOLOADADDR / PIE build is provided by ptitSeb/box64 (MIT license).
# A direct APK needs its own interpreter alias because native library inodes are read-only.

function Get-GlibcBox64Authority {
    param([Parameter(Mandatory)][string]$Box64Executable)
    $path = Join-Path (Split-Path -Parent $Box64Executable) 'box64-pie-authority.json'
    if (-not (Test-Path -LiteralPath $path -PathType Leaf)) { return $null }
    try {
        $record = Get-Content -LiteralPath $path -Raw -Encoding UTF8 | ConvertFrom-Json
        if ($null -eq $record.PSObject.Properties['artifact'] -or
            [string]::IsNullOrWhiteSpace([string]$record.artifact) -or
            [IO.Path]::GetFullPath([string]$record.artifact) -ine [IO.Path]::GetFullPath($Box64Executable)) {
            Write-Warning "Ignoring Box64 build record that does not identify the selected artifact: $path"
            return $null
        }
        # A sidecar is a declaration of origin, not proof that the bytes were built from that source.
        return [ordered]@{ verification = 'unverified-declaration'; record = $record }
    } catch {
        Write-Warning "Ignoring unreadable Box64 build record at $path : $($_.Exception.Message)"
        return $null
    }
}

function Get-GlibcBox64Layout {
    param([Parameter(Mandatory)][byte[]]$Bytes)
    if ($Bytes.Length -lt 64 -or $Bytes[0] -ne 0x7f -or $Bytes[1] -ne 0x45 -or
        $Bytes[2] -ne 0x4c -or $Bytes[3] -ne 0x46 -or $Bytes[4] -ne 2 -or
        $Bytes[5] -ne 1 -or $Bytes[6] -ne 1 -or
        [BitConverter]::ToUInt16($Bytes, 16) -ne 3 -or
        [BitConverter]::ToUInt16($Bytes, 18) -ne 183 -or
        [BitConverter]::ToUInt64($Bytes, 24) -eq 0) {
        throw 'glibc Box64 must be an executable, little-endian AArch64 ELF64 PIE (ET_DYN).'
    }
    $table = [BitConverter]::ToUInt64($Bytes, 32)
    $entrySize = [BitConverter]::ToUInt16($Bytes, 54)
    $entryCount = [BitConverter]::ToUInt16($Bytes, 56)
    $tableSize = [uint64]$entrySize * [uint64]$entryCount
    if ($entrySize -lt 56 -or $entryCount -eq 0 -or $table -gt [uint64]$Bytes.Length -or
        $tableSize -gt ([uint64]$Bytes.Length - $table)) {
        throw 'glibc Box64 ELF program-header table is invalid.'
    }
    $interpreter = $null
    $hasLoad = $false
    for ($index = 0; $index -lt $entryCount; $index++) {
        $header = [int]($table + [uint64]$index * $entrySize)
        $kind = [BitConverter]::ToUInt32($Bytes, $header)
        if ($kind -eq 1) { $hasLoad = $true }
        if ($kind -ne 3) { continue }
        if ($null -ne $interpreter) { throw 'glibc Box64 contains multiple PT_INTERP segments.' }
        $offset = [BitConverter]::ToUInt64($Bytes, $header + 8)
        $size = [BitConverter]::ToUInt64($Bytes, $header + 32)
        if ($size -eq 0 -or $offset -gt [uint64]$Bytes.Length -or
            $size -gt ([uint64]$Bytes.Length - $offset)) {
            throw 'glibc Box64 PT_INTERP is outside the ELF file.'
        }
        $interpreter = [pscustomobject]@{ Offset = [int]$offset; Size = [int]$size }
    }
    if (-not $hasLoad -or $null -eq $interpreter) {
        throw 'glibc Box64 PIE requires PT_LOAD and PT_INTERP segments.'
    }
    return $interpreter
}

function ConvertTo-GlibcBox64ForApplication {
    param(
        [Parameter(Mandatory)][byte[]]$Bytes,
        [Parameter(Mandatory)][string]$ApplicationId
    )
    if ($ApplicationId.Length -gt 60 -or
        $ApplicationId -cnotmatch '^[A-Za-z][A-Za-z0-9_]*(\.[A-Za-z][A-Za-z0-9_]*)+$') {
        throw 'glibc Box64 applicationId is invalid or exceeds 60 ASCII bytes.'
    }
    $layout = Get-GlibcBox64Layout -Bytes $Bytes
    $path = "/data/data/$ApplicationId/files/ld.so"
    $pathBytes = [Text.Encoding]::ASCII.GetBytes($path)
    if ($pathBytes.Length + 1 -gt $layout.Size) {
        throw "glibc Box64 PT_INTERP is too small for the applicationId: capacity=$($layout.Size), required=$($pathBytes.Length + 1)."
    }
    $result = [byte[]]$Bytes.Clone()
    [Array]::Clear($result, $layout.Offset, $layout.Size)
    [Array]::Copy($pathBytes, 0, $result, $layout.Offset, $pathBytes.Length)
    return ,$result
}

function Write-GlibcBox64ForApplication {
    param(
        [Parameter(Mandatory)][string]$Box64Executable,
        [Parameter(Mandatory)][string]$ApplicationId,
        [Parameter(Mandatory)][string]$OutputPath
    )
    if (-not (Test-Path -LiteralPath $Box64Executable -PathType Leaf)) {
        throw "glibc Box64 PIE build input is unavailable: $Box64Executable"
    }
    $sourceBytes = [IO.File]::ReadAllBytes($Box64Executable)
    $patchedBytes = ConvertTo-GlibcBox64ForApplication -Bytes $sourceBytes -ApplicationId $ApplicationId
    [IO.File]::WriteAllBytes($OutputPath, $patchedBytes)
}

function Assert-DirectApkGlibcBox64 {
    param(
        [Parameter(Mandatory)][string]$ApkPath,
        [Parameter(Mandatory)][string]$ApplicationId
    )
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $archive = [IO.Compression.ZipFile]::OpenRead($ApkPath)
    try {
        $entryName = 'lib/arm64-v8a/libbox64.so'
        $entries = @($archive.Entries | Where-Object { $_.FullName -ceq $entryName })
        if ($entries.Count -ne 1) { throw "Direct APK must contain exactly one $entryName entry." }
        $license = $archive.GetEntry('assets/licenses/Box64-MIT.txt')
        if ($null -eq $license -or $license.Length -le 0) { throw 'Direct APK is missing the Box64 MIT license.' }
        $stream = $entries[0].Open()
        $memory = [IO.MemoryStream]::new()
        try { $stream.CopyTo($memory); $bytes = $memory.ToArray() } finally { $stream.Dispose(); $memory.Dispose() }
        $layout = Get-GlibcBox64Layout -Bytes $bytes
        $terminator = [Array]::IndexOf($bytes, [byte]0, $layout.Offset, $layout.Size)
        if ($terminator -lt 0) { throw 'Packaged glibc Box64 PT_INTERP is not terminated.' }
        $interpreter = [Text.Encoding]::ASCII.GetString($bytes, $layout.Offset, $terminator - $layout.Offset)
        if ($interpreter -cne "/data/data/$ApplicationId/files/ld.so") {
            throw 'Packaged glibc Box64 PT_INTERP does not match the applicationId.'
        }
    } finally {
        $archive.Dispose()
    }
}
