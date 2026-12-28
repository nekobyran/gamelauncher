#requires -Version 7.0
[CmdletBinding()]
param([Parameter(Mandatory)][string]$OutputDirectory)
$ErrorActionPreference='Stop'
$root=Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$runtime=Join-Path $root 'support/mustyou/rustui'
$licenses=@(
    (Get-Item -LiteralPath "$runtime/NOTICE.txt"),
    (Get-Item -LiteralPath "$runtime/LICENSE"),
    (Get-Item -LiteralPath "$root/resource/code/krkr/KrKr2-Next/LICENSE")
)
$licenses+=@(Get-ChildItem -LiteralPath "$runtime/crates" -Recurse -File -Filter '*.txt' |
    Where-Object Name -Match '(NOTICE|LICENSE)[.]txt$' | Sort-Object FullName)
$sections=foreach($item in $licenses) {
    $relative=[IO.Path]::GetRelativePath($root,$item.FullName).Replace('\','/')
    "=== $relative ==="
    [IO.File]::ReadAllText($item.FullName, [Text.Encoding]::UTF8)
}
[IO.File]::WriteAllLines((Join-Path $OutputDirectory 'RUNTIME-NOTICES.txt'), [string[]]$sections, [Text.UTF8Encoding]::new($false))