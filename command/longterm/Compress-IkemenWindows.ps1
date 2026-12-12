param([Parameter(Mandatory)][string]$Windows,[Parameter(Mandatory)][string]$Compact)
$ErrorActionPreference='Stop'
$zip='D:/vibecoding/sdk/7zip-extra-26.06/x64/7za.exe'
$out=Join-Path $env:CODEXMAX_RELEASE_DIR ((Split-Path $Windows -Leaf)+'.7z')
& D:/vibecoding/sdk/python312/python.exe -X utf8 "$PSScriptRoot/Compact-IkemenResources.py" $Windows $Compact
if($LASTEXITCODE){throw '资源合并失败'}
Push-Location (Split-Path $Compact -Parent)
try {
    & $zip a -t7z -mx=9 -m0=lzma2 -mfb=128 -md=256m -ms=on -mqs=on -mmt=2 -bsp0 $out (Split-Path $Compact -Leaf)
    if($LASTEXITCODE){throw '7z 压缩失败'}
    & $zip t -bsp0 $out
    if($LASTEXITCODE){throw '7z 完整性检查失败'}
} finally {
    Pop-Location
}
