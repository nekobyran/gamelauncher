# Use the Go build marker rather than a title or path. Keep full flag
# preservation for Go startup, while using large blocks and direct call/return
# linkage for throughput. StrongMem is intentionally off in this aggressive
# profile; Box64 atomics remain locked, plain shared accesses do not get the
# extra x86 memory-ordering barriers.
function Resolve-Box64GameEnvironment {
    param([string]$Executable, [string]$Environment, [string]$Driver)
    $stream = [IO.File]::OpenRead($Executable)
    try {
        if ($stream.Length -lt 64) { return $Environment }
        $reader = [IO.BinaryReader]::new($stream)
        if ($reader.ReadUInt16() -ne 0x5A4D) { return $Environment }
        $stream.Position = 60
        $offset = $reader.ReadUInt32()
        if ($offset + 6 -gt $stream.Length) { return $Environment }
        $stream.Position = $offset
        if ($reader.ReadUInt32() -ne 0x4550 -or $reader.ReadUInt16() -ne 0x8664) { return $Environment }
        $stream.Position = 0
        $go = $false
        $gl = $false
        $carry = ''
        while ($stream.Position -lt $stream.Length) {
            $chunk = $carry + [Text.Encoding]::Latin1.GetString($reader.ReadBytes(1048576))
            $go = $go -or $chunk.Contains("ÿ Go buildinf:") -or $chunk.Contains('Go build ID:')
            $gl = $gl -or $chunk.Contains('opengl32.dll', [StringComparison]::OrdinalIgnoreCase)
            if ($go -and ($gl -or $Driver -ne 'virgl')) { break }
            $carry = $chunk.Substring([Math]::Max(0, $chunk.Length - 16))
        }
    } finally { $stream.Dispose() }
    if (!$go) { return $Environment }
    $defaults = 'BOX64_DYNAREC_NATIVEFLAGS=0 BOX64_DYNAREC_SAFEFLAGS=2 BOX64_DYNAREC_BIGBLOCK=3 BOX64_DYNAREC_CALLRET=1 BOX64_DYNAREC_STRONGMEM=0 BOX64_DYNAREC_DF=1 BOX64_DYNAREC_PAUSE=0 GOMAXPROCS=4 GODEBUG=asyncpreemptoff=1 BOX64_AVX=0 BOX64_MMAP32=1'
    if ($gl -and $Driver -eq 'virgl') {
        $defaults += ' MESA_GL_VERSION_OVERRIDE=3.3 MESA_GLSL_VERSION_OVERRIDE=330'
    }
    $missing = foreach ($pair in $defaults.Split(' ')) {
        $key = $pair.Split('=')[0]
        if ($Environment -notmatch "(?:^|\s)$key=") { $pair }
    }
    return ($Environment.Trim() + ' ' + ($missing -join ' ')).Trim()
}
