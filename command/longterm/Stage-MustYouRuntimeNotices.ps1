#requires -Version 7.0
[CmdletBinding()]
param([Parameter(Mandatory)][string]$OutputDirectory)
$ErrorActionPreference='Stop'
$root=Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$runtime=(Resolve-Path -LiteralPath (Join-Path $root '../material-design/project/rustui-rust')).Path
$licenses=@(
    (Get-Item -LiteralPath "$runtime/LICENSE"),
    (Get-Item -LiteralPath "$root/resource/code/krkr/KrKr2-Next/LICENSE"),
    (Get-Item -LiteralPath "$runtime/crates/ui-flutterdesign/assets/toast/MaterialIcons-NOTICE.txt")
)
foreach ($crate in 'ui-flutterdesign','ui-material3','ui-render') {
    $licenses+=@(Get-ChildItem -LiteralPath "$runtime/crates/$crate/assets" -File -Filter '*.txt' |
        Where-Object Name -Match '(NOTICE|LICENSE)[.]txt$' | Sort-Object FullName)
}
$sections=foreach($item in $licenses) {
    $relative=[IO.Path]::GetRelativePath((Split-Path -Parent $root),$item.FullName).Replace('\','/')
    "=== $relative ==="
    [IO.File]::ReadAllText($item.FullName, [Text.Encoding]::UTF8)
}
[IO.File]::WriteAllLines((Join-Path $OutputDirectory 'RUNTIME-NOTICES.txt'), [string[]]$sections, [Text.UTF8Encoding]::new($false))